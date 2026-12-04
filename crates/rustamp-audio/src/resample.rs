//! Streaming sample-rate conversion.
//!
//! Most of the time this does nothing: we ask the output device for the file's
//! own sample rate first, and only fall back to conversion when the device
//! cannot provide it. When it is needed, quality matters — 44.1 kHz content on
//! a 48 kHz device is the common case, and linear interpolation is audibly bad
//! there. This is a Kaiser-windowed sinc interpolator with a precomputed
//! polyphase table, which is well past transparent for music playback.

/// Taps either side of the interpolation point. 32 total.
const HALF_TAPS: usize = 16;
const TAPS: usize = HALF_TAPS * 2;

/// Sub-sample phases the filter is precomputed at. Intermediate positions are
/// linearly blended between neighbouring phases, which at this resolution
/// contributes far less error than the filter's own stopband.
const PHASES: usize = 512;

/// Kaiser window shape. 8.0 gives roughly -90 dB of stopband attenuation.
const KAISER_BETA: f32 = 8.0;

fn bessel_i0(x: f32) -> f32 {
    // Series expansion; converges quickly for the arguments we use.
    let mut sum = 1.0f32;
    let mut term = 1.0f32;
    let half_x_sq = (x * 0.5) * (x * 0.5);
    for k in 1..25 {
        term *= half_x_sq / (k * k) as f32;
        sum += term;
        if term < sum * 1e-9 {
            break;
        }
    }
    sum
}

fn sinc(x: f32) -> f32 {
    if x.abs() < 1e-6 {
        1.0
    } else {
        let pix = std::f32::consts::PI * x;
        pix.sin() / pix
    }
}

/// A polyphase filter bank: `table[phase][tap]`.
struct FilterBank {
    table: Vec<f32>,
}

impl FilterBank {
    fn new(cutoff: f32) -> FilterBank {
        let mut table = vec![0f32; (PHASES + 1) * TAPS];
        let i0_beta = bessel_i0(KAISER_BETA);
        for phase in 0..=PHASES {
            let frac = phase as f32 / PHASES as f32;
            let mut sum = 0f32;
            for tap in 0..TAPS {
                // Offset from the interpolation point, in input samples.
                let offset = tap as f32 - (HALF_TAPS - 1) as f32 - frac;
                let normalized = offset / HALF_TAPS as f32;
                let window = if normalized.abs() >= 1.0 {
                    0.0
                } else {
                    bessel_i0(KAISER_BETA * (1.0 - normalized * normalized).sqrt()) / i0_beta
                };
                let value = sinc(offset * cutoff) * window * cutoff;
                table[phase * TAPS + tap] = value;
                sum += value;
            }
            // Normalise each phase to unity DC gain so the output level is flat.
            if sum.abs() > 1e-6 {
                for tap in 0..TAPS {
                    table[phase * TAPS + tap] /= sum;
                }
            }
        }
        FilterBank { table }
    }

    #[inline]
    fn taps(&self, phase: usize) -> &[f32] {
        &self.table[phase * TAPS..phase * TAPS + TAPS]
    }
}

/// Converts interleaved f32 audio between two sample rates, keeping enough
/// history between calls that consecutive blocks join without a seam.
pub struct Resampler {
    input_rate: u32,
    output_rate: u32,
    channels: usize,
    bank: Option<FilterBank>,
    /// Trailing input frames from the previous call, interleaved.
    history: Vec<f32>,
    /// Position of the next output sample within `history + new input`,
    /// in input frames.
    position: f64,
    scratch: Vec<f32>,
}

impl Resampler {
    pub fn new(input_rate: u32, output_rate: u32, channels: usize) -> Resampler {
        let channels = channels.max(1);
        let mut r = Resampler {
            input_rate,
            output_rate,
            channels,
            bank: None,
            history: Vec::new(),
            position: 0.0,
            scratch: Vec::new(),
        };
        r.rebuild();
        r
    }

    /// Change the conversion, discarding any buffered history.
    pub fn reconfigure(&mut self, input_rate: u32, output_rate: u32, channels: usize) {
        let channels = channels.max(1);
        if self.input_rate == input_rate
            && self.output_rate == output_rate
            && self.channels == channels
        {
            return;
        }
        self.input_rate = input_rate;
        self.output_rate = output_rate;
        self.channels = channels;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.prime();
        self.bank = if self.is_passthrough() {
            None
        } else {
            // When downsampling, pull the cutoff below the new Nyquist so the
            // discarded band cannot alias back into the audible range.
            let cutoff = (self.output_rate as f32 / self.input_rate as f32).min(1.0) * 0.94;
            Some(FilterBank::new(cutoff))
        };
    }

    /// True when input and output rates match, so `process` is a copy.
    pub fn is_passthrough(&self) -> bool {
        self.input_rate == self.output_rate || self.input_rate == 0 || self.output_rate == 0
    }

    /// Drop buffered history, e.g. after a seek.
    pub fn reset(&mut self) {
        self.prime();
    }

    /// Start with a window's worth of silence in front of the first sample, so
    /// the very first output can be centred on input frame 0 rather than
    /// discarding the leading `HALF_TAPS` frames of every track.
    fn prime(&mut self) {
        self.history.clear();
        self.history.resize((HALF_TAPS - 1) * self.channels, 0.0);
        self.position = (HALF_TAPS - 1) as f64;
    }

    /// Frames of output a given number of input frames will produce, roughly.
    pub fn output_capacity_for(&self, input_frames: usize) -> usize {
        if self.is_passthrough() {
            input_frames
        } else {
            (input_frames as f64 * self.output_rate as f64 / self.input_rate as f64).ceil() as usize
                + 2
        }
    }

    /// Convert `input` (interleaved) and append the result to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let ch = self.channels;
        if self.is_passthrough() {
            output.extend_from_slice(input);
            return;
        }
        let Some(bank) = self.bank.as_ref() else {
            output.extend_from_slice(input);
            return;
        };

        // Work over history followed by the new input, so taps that reach back
        // before the block boundary see real samples.
        self.scratch.clear();
        self.scratch.reserve(self.history.len() + input.len());
        self.scratch.extend_from_slice(&self.history);
        self.scratch.extend_from_slice(input);
        let frames = self.scratch.len() / ch;

        // The newest frame a full tap window can be centred on.
        if frames <= TAPS {
            self.history = std::mem::take(&mut self.scratch);
            return;
        }
        let last_center = (frames - HALF_TAPS - 1) as f64;
        let step = self.input_rate as f64 / self.output_rate as f64;

        let mut pos = self.position;
        while pos <= last_center {
            let base = pos.floor() as usize;
            let frac = (pos - base as f64) as f32;
            let phase_f = frac * PHASES as f32;
            let phase = phase_f.floor() as usize;
            let blend = phase_f - phase as f32;
            let taps_a = bank.taps(phase.min(PHASES));
            let taps_b = bank.taps((phase + 1).min(PHASES));

            // The window starts HALF_TAPS - 1 frames before `base`.
            let start = base + 1 - HALF_TAPS;
            for c in 0..ch {
                let mut acc = 0f32;
                for t in 0..TAPS {
                    let sample = self.scratch[(start + t) * ch + c];
                    let coeff = taps_a[t] + (taps_b[t] - taps_a[t]) * blend;
                    acc += sample * coeff;
                }
                output.push(acc);
            }
            pos += step;
        }

        // Retain the tail the next call's taps will reach back into, and
        // rebase the position so it stays small. Dropping `keep_from` frames
        // leaves the position at `fract(pos) + HALF_TAPS - 1`, which is exactly
        // the window priming the next call needs; the clamps only matter for
        // conversion ratios far outside anything real audio uses.
        let keep_from = (pos.floor() as usize + 1)
            .saturating_sub(HALF_TAPS)
            .min(frames);
        self.position = (pos - keep_from as f64).max((HALF_TAPS - 1) as f64);
        self.history.clear();
        self.history
            .extend_from_slice(&self.scratch[keep_from * ch..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn rms(s: &[f32]) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Goertzel magnitude of `freq` in `samples`, normalised to amplitude.
    fn magnitude_at(samples: &[f32], rate: u32, freq: f32) -> f32 {
        let n = samples.len();
        let k = std::f32::consts::TAU * freq / rate as f32;
        let (mut re, mut im) = (0f32, 0f32);
        for (i, s) in samples.iter().enumerate() {
            let a = k * i as f32;
            re += s * a.cos();
            im += s * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / n as f32
    }

    #[test]
    fn equal_rates_are_a_passthrough_copy() {
        let mut r = Resampler::new(44_100, 44_100, 2);
        assert!(r.is_passthrough());
        let input = vec![0.1, 0.2, 0.3, 0.4];
        let mut out = Vec::new();
        r.process(&input, &mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn upsampling_produces_about_the_right_number_of_frames() {
        let mut r = Resampler::new(44_100, 48_000, 1);
        let input = tone(440.0, 44_100, 44_100);
        let mut out = Vec::new();
        r.process(&input, &mut out);
        let expected = 48_000f64;
        let ratio = out.len() as f64 / expected;
        assert!(
            (0.99..1.01).contains(&ratio),
            "produced {} frames, expected about {expected}",
            out.len()
        );
    }

    #[test]
    fn downsampling_produces_about_the_right_number_of_frames() {
        let mut r = Resampler::new(48_000, 44_100, 1);
        let input = tone(440.0, 48_000, 48_000);
        let mut out = Vec::new();
        r.process(&input, &mut out);
        let ratio = out.len() as f64 / 44_100f64;
        assert!(
            (0.99..1.01).contains(&ratio),
            "produced {} frames",
            out.len()
        );
    }

    #[test]
    fn a_tone_keeps_its_frequency_and_level_across_conversion() {
        let mut r = Resampler::new(44_100, 48_000, 1);
        let input = tone(1_000.0, 44_100, 44_100);
        let mut out = Vec::new();
        r.process(&input, &mut out);

        // Skip the filter's start-up region before measuring.
        let body = &out[2_000..out.len() - 2_000];
        let at_1k = magnitude_at(body, 48_000, 1_000.0);
        assert!(
            (at_1k - 0.5).abs() < 0.02,
            "amplitude drifted to {at_1k:.3}, expected 0.5"
        );
        // Nothing should have appeared an octave up.
        let at_2k = magnitude_at(body, 48_000, 2_000.0);
        assert!(at_2k < 0.005, "spurious 2 kHz content at {at_2k:.4}");
    }

    #[test]
    fn downsampling_rejects_content_above_the_new_nyquist() {
        // 20 kHz into a 32 kHz stream would alias to 12 kHz without filtering.
        let mut r = Resampler::new(48_000, 32_000, 1);
        let input = tone(20_000.0, 48_000, 48_000);
        let mut out = Vec::new();
        r.process(&input, &mut out);
        let body = &out[2_000..out.len() - 2_000];
        let alias = magnitude_at(body, 32_000, 12_000.0);
        assert!(
            alias < 0.01,
            "aliased image at {alias:.4}, expected near zero"
        );
        assert!(rms(body) < 0.05, "out-of-band tone was not attenuated");
    }

    #[test]
    fn block_boundaries_do_not_introduce_a_seam() {
        let input = tone(1_000.0, 44_100, 44_100);

        let mut whole = Resampler::new(44_100, 48_000, 1);
        let mut expected = Vec::new();
        whole.process(&input, &mut expected);

        let mut chunked = Resampler::new(44_100, 48_000, 1);
        let mut actual = Vec::new();
        for block in input.chunks(1_024) {
            chunked.process(block, &mut actual);
        }

        let n = expected.len().min(actual.len());
        assert!(
            n > 40_000,
            "chunked run produced only {} frames",
            actual.len()
        );
        let worst = (0..n)
            .map(|i| (expected[i] - actual[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "chunked output diverged by {worst:.2e}");
    }

    #[test]
    fn stereo_channels_stay_independent() {
        let mut r = Resampler::new(44_100, 48_000, 2);
        // Left carries a tone, right is silent.
        let left = tone(1_000.0, 44_100, 22_050);
        let mut input = Vec::with_capacity(left.len() * 2);
        for s in &left {
            input.push(*s);
            input.push(0.0);
        }
        let mut out = Vec::new();
        r.process(&input, &mut out);
        let right: Vec<f32> = out.iter().skip(1).step_by(2).copied().collect();
        assert!(
            rms(&right) < 1e-6,
            "signal leaked into the silent channel ({})",
            rms(&right)
        );
    }

    #[test]
    fn reconfigure_switches_rates_and_clears_history() {
        let mut r = Resampler::new(44_100, 48_000, 1);
        let mut out = Vec::new();
        r.process(&tone(1_000.0, 44_100, 4_096), &mut out);
        r.reconfigure(48_000, 48_000, 1);
        assert!(r.is_passthrough());
        let mut out2 = Vec::new();
        r.process(&[0.25, 0.5], &mut out2);
        assert_eq!(out2, vec![0.25, 0.5]);
    }

    #[test]
    fn a_short_first_block_is_buffered_rather_than_dropped() {
        let mut r = Resampler::new(44_100, 48_000, 1);
        let mut out = Vec::new();
        // Fewer frames than the tap window: nothing can be emitted yet.
        r.process(&[0.1; 8], &mut out);
        assert!(out.is_empty());
        // Once enough has arrived, output appears and includes that history.
        r.process(&tone(1_000.0, 44_100, 4_096), &mut out);
        assert!(out.len() > 4_000);
    }
}
