//! The ten-band graphic equalizer.
//!
//! Winamp's equalizer is ten peaking filters on fixed centre frequencies plus
//! a wideband preamp, each adjustable over ±12 dB. We implement it as a chain
//! of RBJ peaking biquads in Direct Form I, one chain per channel.

/// Centre frequencies of the ten bands, in hertz. These are the frequencies
/// printed under the sliders in every classic skin.
pub const BAND_FREQUENCIES: [f32; 10] = [
    60.0, 170.0, 310.0, 600.0, 1_000.0, 3_000.0, 6_000.0, 12_000.0, 14_000.0, 16_000.0,
];

pub const BAND_COUNT: usize = 10;

/// Gain limit shared by the preamp and every band, in decibels.
pub const GAIN_LIMIT_DB: f32 = 12.0;

/// Q of each peaking filter. The bands are not octave-spaced, so this is a
/// compromise: wide enough that adjacent bands overlap smoothly, narrow enough
/// that a single slider still has a clearly audible effect.
const BAND_Q: f32 = 1.0;

/// A biquad in Direct Form I.
#[derive(Copy, Clone, Debug, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    /// RBJ cookbook peaking EQ.
    fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Biquad {
        // Above Nyquist the filter is meaningless; pass the signal through.
        if freq >= sample_rate * 0.5 || sample_rate <= 0.0 {
            return Biquad {
                b0: 1.0,
                ..Biquad::default()
            };
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = std::f32::consts::TAU * freq / sample_rate;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    /// Magnitude response at `freq`, used to draw the equalizer curve.
    fn magnitude_at(&self, sample_rate: f32, freq: f32) -> f32 {
        let w = std::f32::consts::TAU * freq / sample_rate;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let num_re = self.b0 + self.b1 * c1 + self.b2 * c2;
        let num_im = -(self.b1 * s1 + self.b2 * s2);
        let den_re = 1.0 + self.a1 * c1 + self.a2 * c2;
        let den_im = -(self.a1 * s1 + self.a2 * s2);
        let num = (num_re * num_re + num_im * num_im).sqrt();
        let den = (den_re * den_re + den_im * den_im).sqrt();
        if den == 0.0 {
            1.0
        } else {
            num / den
        }
    }
}

/// The equalizer's user-facing settings: enabled flag, preamp and band gains,
/// all in decibels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EqSettings {
    pub enabled: bool,
    pub preamp_db: f32,
    pub bands_db: [f32; BAND_COUNT],
}

impl Default for EqSettings {
    fn default() -> Self {
        EqSettings {
            enabled: false,
            preamp_db: 0.0,
            bands_db: [0.0; BAND_COUNT],
        }
    }
}

impl EqSettings {
    /// Clamp every gain into the ±12 dB the UI can represent.
    pub fn clamped(mut self) -> Self {
        self.preamp_db = self.preamp_db.clamp(-GAIN_LIMIT_DB, GAIN_LIMIT_DB);
        for b in self.bands_db.iter_mut() {
            *b = b.clamp(-GAIN_LIMIT_DB, GAIN_LIMIT_DB);
        }
        self
    }

    pub fn is_flat(&self) -> bool {
        self.preamp_db == 0.0 && self.bands_db.iter().all(|b| *b == 0.0)
    }
}

/// A configured equalizer, holding per-channel filter state.
#[derive(Clone, Debug)]
pub struct Equalizer {
    sample_rate: f32,
    settings: EqSettings,
    preamp_gain: f32,
    /// `chains[channel][band]`
    chains: Vec<[Biquad; BAND_COUNT]>,
}

impl Equalizer {
    pub fn new(sample_rate: u32, channels: usize) -> Equalizer {
        let mut eq = Equalizer {
            sample_rate: sample_rate as f32,
            settings: EqSettings::default(),
            preamp_gain: 1.0,
            chains: vec![[Biquad::default(); BAND_COUNT]; channels.max(1)],
        };
        eq.rebuild();
        eq
    }

    /// Reconfigure for a new stream format, discarding filter state.
    pub fn reconfigure(&mut self, sample_rate: u32, channels: usize) {
        if self.sample_rate == sample_rate as f32 && self.chains.len() == channels.max(1) {
            return;
        }
        self.sample_rate = sample_rate as f32;
        self.chains = vec![[Biquad::default(); BAND_COUNT]; channels.max(1)];
        self.rebuild();
    }

    pub fn settings(&self) -> EqSettings {
        self.settings
    }

    /// Apply new settings, recomputing coefficients but preserving the filter
    /// history so a slider move does not click.
    pub fn set_settings(&mut self, settings: EqSettings) {
        let settings = settings.clamped();
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.preamp_gain = 10f32.powf(self.settings.preamp_db / 20.0);
        for chain in self.chains.iter_mut() {
            for (i, filter) in chain.iter_mut().enumerate() {
                let coeffs = Biquad::peaking(
                    self.sample_rate,
                    BAND_FREQUENCIES[i],
                    BAND_Q,
                    self.settings.bands_db[i],
                );
                // Copy coefficients only; the delay line keeps running.
                filter.b0 = coeffs.b0;
                filter.b1 = coeffs.b1;
                filter.b2 = coeffs.b2;
                filter.a1 = coeffs.a1;
                filter.a2 = coeffs.a2;
            }
        }
    }

    pub fn reset(&mut self) {
        for chain in self.chains.iter_mut() {
            for filter in chain.iter_mut() {
                filter.reset();
            }
        }
    }

    /// Process an interleaved buffer in place.
    pub fn process(&mut self, interleaved: &mut [f32]) {
        if !self.settings.enabled {
            return;
        }
        let channels = self.chains.len();
        // A flat curve is a no-op apart from the preamp; skip 10 biquads.
        let bands_flat = self.settings.bands_db.iter().all(|b| *b == 0.0);
        for (i, sample) in interleaved.iter_mut().enumerate() {
            let ch = i % channels;
            let mut x = *sample * self.preamp_gain;
            if !bands_flat {
                for filter in self.chains[ch].iter_mut() {
                    x = filter.process(x);
                }
            }
            // Hard-clip rather than let a boosted band wrap the DAC.
            *sample = x.clamp(-1.0, 1.0);
        }
    }

    /// Combined magnitude response in dB at `freq`, including the preamp.
    /// Used to draw the curve across the top of the equalizer window.
    pub fn response_db(&self, freq: f32) -> f32 {
        let mut mag = self.preamp_gain;
        for filter in self.chains[0].iter() {
            mag *= filter.magnitude_at(self.sample_rate, freq);
        }
        20.0 * mag.max(1e-6).log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn tone(freq: f32, sample_rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / sample_rate as f32).sin() * 0.25)
            .collect()
    }

    #[test]
    fn disabled_equalizer_leaves_the_signal_untouched() {
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(EqSettings {
            enabled: false,
            preamp_db: 12.0,
            bands_db: [12.0; BAND_COUNT],
        });
        let original = tone(1_000.0, 44_100, 512);
        let mut buf = original.clone();
        eq.process(&mut buf);
        assert_eq!(buf, original);
    }

    #[test]
    fn flat_settings_pass_the_signal_through_at_unity() {
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(EqSettings {
            enabled: true,
            ..Default::default()
        });
        let original = tone(1_000.0, 44_100, 4_096);
        let mut buf = original.clone();
        eq.process(&mut buf);
        assert!((rms(&buf) / rms(&original) - 1.0).abs() < 0.01);
    }

    #[test]
    fn boosting_a_band_raises_a_tone_at_its_centre_frequency() {
        let mut settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        settings.bands_db[4] = 12.0; // the 1 kHz band
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(settings);

        let original = tone(1_000.0, 44_100, 16_384);
        let mut buf = original.clone();
        eq.process(&mut buf);
        // Skip the filter's settling transient before measuring.
        let gain_db = 20.0 * (rms(&buf[4_096..]) / rms(&original[4_096..])).log10();
        assert!(
            gain_db > 8.0,
            "expected a clear boost at 1 kHz, measured {gain_db:.1} dB"
        );
    }

    #[test]
    fn boosting_one_band_barely_touches_a_distant_one() {
        let mut settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        settings.bands_db[0] = 12.0; // 60 Hz
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(settings);

        let original = tone(6_000.0, 44_100, 16_384);
        let mut buf = original.clone();
        eq.process(&mut buf);
        let gain_db = 20.0 * (rms(&buf[4_096..]) / rms(&original[4_096..])).log10();
        assert!(
            gain_db.abs() < 1.0,
            "60 Hz boost leaked {gain_db:.1} dB into 6 kHz"
        );
    }

    #[test]
    fn cutting_a_band_attenuates_its_centre_frequency() {
        let mut settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        settings.bands_db[4] = -12.0;
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(settings);

        let original = tone(1_000.0, 44_100, 16_384);
        let mut buf = original.clone();
        eq.process(&mut buf);
        let gain_db = 20.0 * (rms(&buf[4_096..]) / rms(&original[4_096..])).log10();
        assert!(gain_db < -8.0, "expected a cut, measured {gain_db:.1} dB");
    }

    #[test]
    fn preamp_alone_scales_the_whole_signal() {
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(EqSettings {
            enabled: true,
            preamp_db: 6.0,
            bands_db: [0.0; BAND_COUNT],
        });
        let original = tone(1_000.0, 44_100, 4_096);
        let mut buf = original.clone();
        eq.process(&mut buf);
        let gain_db = 20.0 * (rms(&buf) / rms(&original)).log10();
        assert!((gain_db - 6.0).abs() < 0.2, "measured {gain_db:.2} dB");
    }

    #[test]
    fn channels_are_filtered_independently() {
        let mut settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        settings.bands_db[4] = 12.0;
        let mut eq = Equalizer::new(44_100, 2);
        eq.set_settings(settings);

        // Left carries a tone, right is silent; the right must stay silent.
        let left = tone(1_000.0, 44_100, 8_192);
        let mut interleaved = Vec::with_capacity(left.len() * 2);
        for s in &left {
            interleaved.push(*s);
            interleaved.push(0.0);
        }
        eq.process(&mut interleaved);
        let right: Vec<f32> = interleaved.iter().skip(1).step_by(2).copied().collect();
        assert!(
            right.iter().all(|s| *s == 0.0),
            "silence leaked between channels"
        );
    }

    #[test]
    fn output_is_clipped_rather_than_allowed_to_wrap() {
        let mut eq = Equalizer::new(44_100, 1);
        eq.set_settings(EqSettings {
            enabled: true,
            preamp_db: 12.0,
            bands_db: [12.0; BAND_COUNT],
        });
        let mut buf = vec![0.99f32; 4_096];
        eq.process(&mut buf);
        assert!(buf.iter().all(|s| (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn settings_are_clamped_to_the_uis_range() {
        let s = EqSettings {
            enabled: true,
            preamp_db: 40.0,
            bands_db: [-40.0; BAND_COUNT],
        }
        .clamped();
        assert_eq!(s.preamp_db, GAIN_LIMIT_DB);
        assert_eq!(s.bands_db[0], -GAIN_LIMIT_DB);
    }

    #[test]
    fn response_curve_tracks_the_band_gains() {
        let mut settings = EqSettings {
            enabled: true,
            ..Default::default()
        };
        settings.bands_db[4] = 10.0;
        let mut eq = Equalizer::new(44_100, 2);
        eq.set_settings(settings);
        assert!(eq.response_db(1_000.0) > 8.0);
        assert!(eq.response_db(60.0).abs() < 2.0);
    }

    #[test]
    fn bands_above_nyquist_degrade_to_a_pass_through() {
        // At 8 kHz the top three bands sit above Nyquist and must not blow up.
        let mut eq = Equalizer::new(8_000, 1);
        eq.set_settings(EqSettings {
            enabled: true,
            preamp_db: 0.0,
            bands_db: [12.0; BAND_COUNT],
        });
        let mut buf = tone(500.0, 8_000, 4_096);
        eq.process(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite()));
    }
}
