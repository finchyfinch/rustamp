//! Visualisation taps: the shared sample window the audio thread publishes,
//! and the analysis the UI runs over it to draw the spectrum analyser,
//! oscilloscope and channel level meters.
//!
//! The tap is deliberately lock-free and lossy. The audio callback must never
//! block, and a visualiser that occasionally reads a sample from one buffer
//! period and its neighbour from the next is indistinguishable from one that
//! does not.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Samples retained in the shared window. Comfortably more than the 576 the
/// analyser consumes, so the UI can fall behind a frame without tearing.
pub const TAP_LEN: usize = 2048;

/// Samples fed to one analysis pass, matching Winamp's own window size.
pub const WINDOW_LEN: usize = 576;

/// Bars in the classic spectrum analyser: the 76px display divides into 19
/// bars of three pixels plus a one-pixel gap.
pub const BAR_COUNT: usize = 19;

/// The most bars the analyser will compute. "Thin bars" mode uses 38; the
/// arrays are sized for the maximum so changing modes never reallocates.
pub const MAX_BARS: usize = 76;

/// Height in pixels of the visualiser area in the main window.
pub const VIS_HEIGHT: usize = 16;

/// A lock-free window of the most recent mono-mixed samples, plus per-channel
/// peak levels, written by the audio callback and read by the UI.
pub struct VisTap {
    samples: Box<[AtomicU32]>,
    write: AtomicUsize,
    peak_left: AtomicU32,
    peak_right: AtomicU32,
}

impl Default for VisTap {
    fn default() -> Self {
        VisTap::new()
    }
}

impl VisTap {
    pub fn new() -> VisTap {
        VisTap {
            samples: (0..TAP_LEN).map(|_| AtomicU32::new(0)).collect(),
            write: AtomicUsize::new(0),
            peak_left: AtomicU32::new(0),
            peak_right: AtomicU32::new(0),
        }
    }

    /// Publish one interleaved buffer. Called from the audio callback, so this
    /// only ever does relaxed atomic stores.
    pub fn publish(&self, interleaved: &[f32], channels: usize) {
        let channels = channels.max(1);
        let mut idx = self.write.load(Ordering::Relaxed);
        let mut peak_l = 0f32;
        let mut peak_r = 0f32;

        for frame in interleaved.chunks_exact(channels) {
            let left = frame[0];
            let right = if channels > 1 { frame[1] } else { left };
            peak_l = peak_l.max(left.abs());
            peak_r = peak_r.max(right.abs());

            let mono = (left + right) * 0.5;
            self.samples[idx % TAP_LEN].store(mono.to_bits(), Ordering::Relaxed);
            idx = idx.wrapping_add(1);
        }

        self.write.store(idx, Ordering::Relaxed);
        // Peaks decay in the reader; here we only ever raise them, so a short
        // callback never erases a transient the UI has not drawn yet.
        raise(&self.peak_left, peak_l);
        raise(&self.peak_right, peak_r);
    }

    /// Mark the tap silent, e.g. on stop, so the visualiser settles at zero.
    pub fn clear(&self) {
        for s in self.samples.iter() {
            s.store(0, Ordering::Relaxed);
        }
        self.peak_left.store(0, Ordering::Relaxed);
        self.peak_right.store(0, Ordering::Relaxed);
    }

    /// Copy the most recent `WINDOW_LEN` samples, oldest first.
    pub fn read_window(&self, out: &mut [f32; WINDOW_LEN]) {
        let end = self.write.load(Ordering::Relaxed);
        let start = end.wrapping_sub(WINDOW_LEN);
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = start.wrapping_add(i) % TAP_LEN;
            *slot = f32::from_bits(self.samples[idx].load(Ordering::Relaxed));
        }
    }

    /// Take the peak level of each channel since the last call, resetting the
    /// stored peaks so the next call reports a fresh window.
    pub fn take_peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_left.swap(0, Ordering::Relaxed)),
            f32::from_bits(self.peak_right.swap(0, Ordering::Relaxed)),
        )
    }
}

fn raise(slot: &AtomicU32, value: f32) {
    let mut current = slot.load(Ordering::Relaxed);
    loop {
        if f32::from_bits(current) >= value {
            return;
        }
        match slot.compare_exchange_weak(
            current,
            value.to_bits(),
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return,
            Err(actual) => current = actual,
        }
    }
}

/// In-place iterative radix-2 FFT over interleaved (re, im) pairs.
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two());

    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (wl_sin, wl_cos) = angle.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1f32, 0f32);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let next_wr = wr * wl_cos - wi * wl_sin;
                wi = wr * wl_sin + wi * wl_cos;
                wr = next_wr;
            }
        }
        len <<= 1;
    }
}

const FFT_SIZE: usize = 512;

/// Which visualisation the main window is showing. Clicking the visualiser
/// area cycles through these, exactly as Winamp does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum VisMode {
    #[default]
    SpectrumAnalyzer,
    Oscilloscope,
    /// Stereo level meters with peak hold.
    VuMeter,
    Off,
}

impl VisMode {
    /// The order clicking the display cycles through.
    pub fn next(self) -> VisMode {
        match self {
            VisMode::SpectrumAnalyzer => VisMode::Oscilloscope,
            VisMode::Oscilloscope => VisMode::VuMeter,
            VisMode::VuMeter => VisMode::Off,
            VisMode::Off => VisMode::SpectrumAnalyzer,
        }
    }
}

/// Turns raw samples into the values the visualiser draws. Lives on the UI
/// thread and keeps the peak-hold and decay state between frames.
pub struct Analyzer {
    window: [f32; WINDOW_LEN],
    hann: [f32; FFT_SIZE],
    /// How many of the arrays below are in use.
    bands: usize,
    /// Bar heights in the range 0..=1.
    bars: [f32; MAX_BARS],
    /// Slowly falling peak markers above each bar.
    peaks: [f32; MAX_BARS],
    peak_velocity: [f32; MAX_BARS],
    /// Smoothed channel levels in the range 0..=1.
    pub level_left: f32,
    pub level_right: f32,
    /// Peak-hold markers for the level meters.
    pub peak_left: f32,
    pub peak_right: f32,
    peak_hold_left: f32,
    peak_hold_right: f32,
}

impl Default for Analyzer {
    fn default() -> Self {
        Analyzer::new()
    }
}

impl Analyzer {
    pub fn new() -> Analyzer {
        let mut hann = [0f32; FFT_SIZE];
        for (i, h) in hann.iter_mut().enumerate() {
            *h = 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }
        Analyzer {
            window: [0.0; WINDOW_LEN],
            hann,
            bands: BAR_COUNT,
            bars: [0.0; MAX_BARS],
            peaks: [0.0; MAX_BARS],
            peak_velocity: [0.0; MAX_BARS],
            level_left: 0.0,
            level_right: 0.0,
            peak_left: 0.0,
            peak_right: 0.0,
            peak_hold_left: 0.0,
            peak_hold_right: 0.0,
        }
    }

    /// How many bars the analyser is currently producing.
    pub fn bands(&self) -> usize {
        self.bands
    }

    /// Choose the number of bars, for switching between wide and thin modes.
    ///
    /// The band edges are recomputed on the next update, so the peak markers
    /// are cleared rather than left standing over the wrong frequencies.
    pub fn set_bands(&mut self, bands: usize) {
        let bands = bands.clamp(1, MAX_BARS);
        if bands == self.bands {
            return;
        }
        self.bands = bands;
        self.bars = [0.0; MAX_BARS];
        self.peaks = [0.0; MAX_BARS];
        self.peak_velocity = [0.0; MAX_BARS];
    }

    /// Bar heights, one per band, in the range 0..=1.
    pub fn bars(&self) -> &[f32] {
        &self.bars[..self.bands]
    }

    /// Peak markers, aligned with [`Analyzer::bars`].
    pub fn peaks(&self) -> &[f32] {
        &self.peaks[..self.bands]
    }

    /// The most recently captured waveform, for the oscilloscope.
    pub fn waveform(&self) -> &[f32; WINDOW_LEN] {
        &self.window
    }

    /// Pull a fresh window from `tap` and advance every animation by `dt`.
    pub fn update(&mut self, tap: &VisTap, sample_rate: u32, dt: f32) {
        tap.read_window(&mut self.window);
        let (peak_l, peak_r) = tap.take_peaks();
        // Fast attack, slow release, the way a level meter is expected to move.
        self.level_left = smooth(self.level_left, peak_l, dt);
        self.level_right = smooth(self.level_right, peak_r, dt);
        // Peak markers hold briefly, then fall away.
        self.peak_left = hold(
            self.peak_left,
            &mut self.peak_hold_left,
            self.level_left,
            dt,
        );
        self.peak_right = hold(
            self.peak_right,
            &mut self.peak_hold_right,
            self.level_right,
            dt,
        );

        let mut re = [0f32; FFT_SIZE];
        let mut im = [0f32; FFT_SIZE];
        for ((out, sample), weight) in re.iter_mut().zip(&self.window).zip(&self.hann) {
            *out = sample * weight;
        }
        fft_in_place(&mut re, &mut im);

        let sample_rate = if sample_rate == 0 {
            44_100
        } else {
            sample_rate
        };
        let bin_hz = sample_rate as f32 / FFT_SIZE as f32;
        // Log-spaced bands from 40 Hz to just under Nyquist, like the original.
        let low = 40f32;
        let high = (sample_rate as f32 * 0.45).max(low * 2.0);
        let ratio = (high / low).powf(1.0 / self.bands as f32);

        for bar in 0..self.bands {
            let f0 = low * ratio.powi(bar as i32);
            let f1 = f0 * ratio;
            let b0 = ((f0 / bin_hz).floor() as usize).max(1);
            let b1 = ((f1 / bin_hz).ceil() as usize)
                .min(FFT_SIZE / 2 - 1)
                .max(b0);

            let mut magnitude = 0f32;
            for b in b0..=b1 {
                magnitude = magnitude.max((re[b] * re[b] + im[b] * im[b]).sqrt());
            }
            // Map to decibels over a 60 dB window, which is roughly the range
            // the 16-pixel-tall analyser can usefully show.
            let db = 20.0 * (magnitude / (FFT_SIZE as f32 * 0.25)).max(1e-6).log10();
            let height = ((db + 60.0) / 60.0).clamp(0.0, 1.0);

            // Bars rise instantly and fall smoothly.
            self.bars[bar] = if height > self.bars[bar] {
                height
            } else {
                (self.bars[bar] - dt * 1.8).max(height).max(0.0)
            };

            if self.bars[bar] >= self.peaks[bar] {
                self.peaks[bar] = self.bars[bar];
                self.peak_velocity[bar] = 0.0;
            } else {
                // Peak markers accelerate downward under "gravity".
                self.peak_velocity[bar] += dt * 0.9;
                self.peaks[bar] = (self.peaks[bar] - self.peak_velocity[bar] * dt).max(0.0);
            }
        }
    }

    /// Reset every animation to rest, for when playback stops.
    pub fn reset(&mut self) {
        self.window = [0.0; WINDOW_LEN];
        self.bars = [0.0; MAX_BARS];
        self.peaks = [0.0; MAX_BARS];
        self.peak_velocity = [0.0; MAX_BARS];
        self.level_left = 0.0;
        self.level_right = 0.0;
        self.peak_left = 0.0;
        self.peak_right = 0.0;
        self.peak_hold_left = 0.0;
        self.peak_hold_right = 0.0;
    }
}

/// A peak marker that jumps to a new maximum, sits there for a moment, then
/// falls. `hold_time` carries the remaining hold between calls.
fn hold(current: f32, hold_time: &mut f32, level: f32, dt: f32) -> f32 {
    const HOLD_SECONDS: f32 = 0.8;
    const FALL_PER_SECOND: f32 = 0.6;
    if level >= current {
        *hold_time = HOLD_SECONDS;
        return level;
    }
    if *hold_time > 0.0 {
        *hold_time -= dt;
        return current;
    }
    (current - FALL_PER_SECOND * dt).max(level).max(0.0)
}

fn smooth(current: f32, target: f32, dt: f32) -> f32 {
    if target > current {
        target
    } else {
        (current - dt * 1.5).max(target).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, sample_rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / sample_rate as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn tap_returns_the_most_recent_samples_oldest_first() {
        let tap = VisTap::new();
        let data: Vec<f32> = (0..WINDOW_LEN).map(|i| i as f32).collect();
        tap.publish(&data, 1);
        let mut out = [0f32; WINDOW_LEN];
        tap.read_window(&mut out);
        assert_eq!(out[WINDOW_LEN - 1], (WINDOW_LEN - 1) as f32);
        assert_eq!(out[0], 0.0);
    }

    #[test]
    fn tap_wraps_without_losing_ordering() {
        let tap = VisTap::new();
        // Push more than the ring holds, then check we see the newest tail.
        let data: Vec<f32> = (0..TAP_LEN + 300).map(|i| i as f32).collect();
        tap.publish(&data, 1);
        let mut out = [0f32; WINDOW_LEN];
        tap.read_window(&mut out);
        let last = (TAP_LEN + 300 - 1) as f32;
        assert_eq!(out[WINDOW_LEN - 1], last);
        assert_eq!(out[WINDOW_LEN - 2], last - 1.0);
    }

    #[test]
    fn tap_mixes_stereo_to_mono_and_tracks_both_peaks() {
        let tap = VisTap::new();
        // Left at +0.8, right at -0.4: mono mix 0.2, peaks 0.8 and 0.4.
        tap.publish(&[0.8, -0.4, 0.8, -0.4], 2);
        let mut out = [0f32; WINDOW_LEN];
        tap.read_window(&mut out);
        assert!((out[WINDOW_LEN - 1] - 0.2).abs() < 1e-6);
        let (l, r) = tap.take_peaks();
        assert!((l - 0.8).abs() < 1e-6);
        assert!((r - 0.4).abs() < 1e-6);
    }

    #[test]
    fn taking_peaks_resets_them() {
        let tap = VisTap::new();
        tap.publish(&[0.5, 0.5], 2);
        assert!(tap.take_peaks().0 > 0.0);
        assert_eq!(tap.take_peaks(), (0.0, 0.0));
    }

    #[test]
    fn clear_silences_the_window() {
        let tap = VisTap::new();
        tap.publish(&tone(1_000.0, 44_100, WINDOW_LEN), 1);
        tap.clear();
        let mut out = [0f32; WINDOW_LEN];
        tap.read_window(&mut out);
        assert!(out.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn fft_finds_a_pure_tone_in_the_right_bin() {
        let sample_rate = 44_100u32;
        // Choose a frequency that lands exactly on bin 32.
        let freq = 32.0 * sample_rate as f32 / FFT_SIZE as f32;
        let samples = tone(freq, sample_rate, FFT_SIZE);
        let mut re: Vec<f32> = samples.clone();
        let mut im = vec![0f32; FFT_SIZE];
        fft_in_place(&mut re, &mut im);

        let mag: Vec<f32> = (0..FFT_SIZE / 2)
            .map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt())
            .collect();
        let peak_bin = mag
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        assert_eq!(peak_bin, 32);
    }

    #[test]
    fn analyzer_puts_a_low_tone_in_a_low_bar_and_a_high_tone_in_a_high_bar() {
        let sample_rate = 44_100;
        let loudest = |freq: f32| {
            let tap = VisTap::new();
            let mut analyzer = Analyzer::new();
            tap.publish(&tone(freq, sample_rate, WINDOW_LEN), 1);
            analyzer.update(&tap, sample_rate, 1.0 / 60.0);
            analyzer
                .bars()
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .unwrap()
                .0
        };
        let low = loudest(100.0);
        let high = loudest(8_000.0);
        assert!(low < 5, "100 Hz landed in bar {low}");
        assert!(high > 13, "8 kHz landed in bar {high}");
    }

    #[test]
    fn silence_produces_no_bars() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(analyzer.bars().iter().all(|b| *b == 0.0));
    }

    #[test]
    fn bars_decay_when_the_signal_stops() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&tone(1_000.0, 44_100, WINDOW_LEN), 1);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        let loud: f32 = analyzer.bars().iter().copied().fold(0.0, f32::max);
        assert!(loud > 0.2, "expected visible bars, got {loud}");

        tap.clear();
        for _ in 0..30 {
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
        }
        let quiet: f32 = analyzer.bars().iter().copied().fold(0.0, f32::max);
        assert!(quiet < loud, "bars did not decay ({loud} -> {quiet})");
    }

    #[test]
    fn peak_markers_sit_at_or_above_their_bars() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&tone(1_000.0, 44_100, WINDOW_LEN), 1);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        tap.clear();
        for _ in 0..5 {
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
        }
        for i in 0..analyzer.bands() {
            assert!(
                analyzer.peaks()[i] >= analyzer.bars()[i] - 1e-6,
                "peak {} fell below its bar",
                i
            );
        }
    }

    #[test]
    fn levels_attack_instantly_and_release_gradually() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&[1.0, 1.0], 2);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(
            (analyzer.level_left - 1.0).abs() < 1e-6,
            "attack was not instant"
        );

        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(analyzer.level_left < 1.0, "level did not start falling");
        assert!(analyzer.level_left > 0.9, "level fell far too fast");
    }

    #[test]
    fn vis_mode_cycles_through_every_mode_and_back() {
        let mut mode = VisMode::SpectrumAnalyzer;
        let mut seen = vec![mode];
        for _ in 0..3 {
            mode = mode.next();
            seen.push(mode);
        }
        assert_eq!(
            seen,
            vec![
                VisMode::SpectrumAnalyzer,
                VisMode::Oscilloscope,
                VisMode::VuMeter,
                VisMode::Off,
            ]
        );
        assert_eq!(mode.next(), VisMode::SpectrumAnalyzer, "wraps round");
    }

    #[test]
    fn the_analyser_defaults_to_the_classic_nineteen_bars() {
        let analyzer = Analyzer::new();
        assert_eq!(analyzer.bands(), BAR_COUNT);
        assert_eq!(analyzer.bars().len(), BAR_COUNT);
        assert_eq!(analyzer.peaks().len(), BAR_COUNT);
    }

    #[test]
    fn the_band_count_can_be_changed_for_thin_bar_mode() {
        let mut analyzer = Analyzer::new();
        analyzer.set_bands(38);
        assert_eq!(analyzer.bands(), 38);
        assert_eq!(analyzer.bars().len(), 38);

        let tap = VisTap::new();
        tap.publish(&tone(1_000.0, 44_100, WINDOW_LEN), 1);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(
            analyzer.bars().iter().any(|b| *b > 0.1),
            "thin mode produced no bars"
        );
    }

    #[test]
    fn the_band_count_is_clamped_to_something_drawable() {
        let mut analyzer = Analyzer::new();
        analyzer.set_bands(0);
        assert_eq!(analyzer.bands(), 1);
        analyzer.set_bands(10_000);
        assert_eq!(analyzer.bands(), MAX_BARS);
    }

    #[test]
    fn changing_the_band_count_clears_stale_peaks() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&tone(1_000.0, 44_100, WINDOW_LEN), 1);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(analyzer.peaks().iter().any(|p| *p > 0.0));

        analyzer.set_bands(38);
        assert!(
            analyzer.peaks().iter().all(|p| *p == 0.0),
            "peaks from the old band layout were left standing"
        );
    }

    #[test]
    fn more_bands_still_put_a_low_tone_low_and_a_high_tone_high() {
        let loudest = |freq: f32, bands: usize| {
            let tap = VisTap::new();
            let mut analyzer = Analyzer::new();
            analyzer.set_bands(bands);
            tap.publish(&tone(freq, 44_100, WINDOW_LEN), 1);
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
            let bars = analyzer.bars();
            bars.iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .unwrap()
                .0 as f32
                / bands as f32
        };
        // Expressed as a fraction across the display so it is comparable.
        assert!(loudest(100.0, 38) < 0.3, "100 Hz was not near the left");
        assert!(loudest(8_000.0, 38) > 0.6, "8 kHz was not near the right");
    }

    #[test]
    fn level_peak_markers_hold_then_fall() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&[1.0, 1.0], 2);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        assert!(
            (analyzer.peak_left - 1.0).abs() < 1e-6,
            "peak did not latch"
        );

        // During the hold the marker stays put even as the level falls.
        for _ in 0..10 {
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
        }
        assert!(
            analyzer.peak_left > analyzer.level_left,
            "the marker should sit above the falling level"
        );
        assert!((analyzer.peak_left - 1.0).abs() < 1e-6, "still holding");

        // Well past the hold time it comes down.
        for _ in 0..120 {
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
        }
        assert!(analyzer.peak_left < 1.0, "the marker never fell");
    }

    #[test]
    fn level_peak_markers_never_sit_below_the_level() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        for amplitude in [0.2f32, 0.9, 0.4, 1.0, 0.1] {
            tap.publish(&[amplitude, amplitude], 2);
            analyzer.update(&tap, 44_100, 1.0 / 60.0);
            assert!(
                analyzer.peak_left >= analyzer.level_left - 1e-6,
                "peak {} fell below level {}",
                analyzer.peak_left,
                analyzer.level_left
            );
        }
    }

    #[test]
    fn resetting_clears_the_level_peaks_too() {
        let tap = VisTap::new();
        let mut analyzer = Analyzer::new();
        tap.publish(&[1.0, 1.0], 2);
        analyzer.update(&tap, 44_100, 1.0 / 60.0);
        analyzer.reset();
        assert_eq!(analyzer.peak_left, 0.0);
        assert_eq!(analyzer.peak_right, 0.0);
        assert_eq!(analyzer.level_left, 0.0);
    }
}
