//! A generated test tone, so the audio spike has something real to decode.
//!
//! Reading music off the phone needs `READ_MEDIA_AUDIO` and a file browser to
//! replace `rfd`, which is a later piece of work. Writing a WAV into the app's
//! own data directory needs no permission at all, so the audio path can be
//! tested on its own: file on disk, through Symphonia, through the resampler
//! and equalizer, out of cpal.
//!
//! It is a logarithmic sweep rather than a steady 440 Hz, because a sweep
//! walks across the spectrum analyser's bands and makes it obvious at a glance
//! that the visualiser is being driven by the audio actually playing.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Write a stereo 16-bit PCM sweep from `from_hz` to `to_hz`.
///
/// The right channel trails the left slightly in amplitude so the VU meter and
/// balance show two different levels rather than one doubled one.
pub fn write_sweep(
    path: &Path,
    sample_rate: u32,
    seconds: f32,
    from_hz: f32,
    to_hz: f32,
) -> std::io::Result<()> {
    const CHANNELS: u16 = 2;
    const BITS: u16 = 16;

    let frames = (sample_rate as f32 * seconds) as usize;
    let bytes_per_frame = CHANNELS as usize * (BITS as usize / 8);
    let data_len = (frames * bytes_per_frame) as u32;

    let mut f = BufWriter::new(File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&1u16.to_le_bytes())?; // format: PCM
    f.write_all(&CHANNELS.to_le_bytes())?;
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&(sample_rate * bytes_per_frame as u32).to_le_bytes())?;
    f.write_all(&(bytes_per_frame as u16).to_le_bytes())?;
    f.write_all(&BITS.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;

    // Sweeping the frequency means integrating it, not just multiplying: the
    // phase has to run continuously or the waveform clicks on every sample.
    let ratio = (to_hz / from_hz).max(1.0e-6);
    let mut phase = 0.0f64;
    for i in 0..frames {
        let t = i as f32 / frames.max(1) as f32;
        let freq = from_hz * ratio.powf(t);
        phase += core::f64::consts::TAU * freq as f64 / sample_rate as f64;
        if phase > core::f64::consts::TAU {
            phase -= core::f64::consts::TAU;
        }
        // A short fade at each end, so the file does not begin or end on a
        // step that would show up as a click and a wall of broadband noise.
        let fade = (t / 0.02).min(1.0).min((1.0 - t) / 0.02).clamp(0.0, 1.0);
        let v = (phase.sin() as f32) * 0.6 * fade;
        let left = (v * i16::MAX as f32) as i16;
        let right = (v * 0.7 * i16::MAX as f32) as i16;
        f.write_all(&left.to_le_bytes())?;
        f.write_all(&right.to_le_bytes())?;
    }
    f.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_is_a_wav_of_the_right_length() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("rustamp-sweep-test-{}.wav", std::process::id()));
        write_sweep(&path, 44_100, 1.0, 100.0, 4_000.0).expect("sweep should write");

        let bytes = std::fs::read(&path).expect("written file should read back");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        // 44 bytes of header, then one second of stereo 16-bit frames.
        assert_eq!(bytes.len(), 44 + 44_100 * 4);

        // The samples must actually move; a silent file would "play" and prove
        // nothing about the output path.
        let loudest = bytes[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(
            loudest > 10_000,
            "sweep is too quiet to hear: peak {loudest}"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_sweep_starts_and_ends_near_silence() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("rustamp-fade-test-{}.wav", std::process::id()));
        write_sweep(&path, 44_100, 1.0, 100.0, 4_000.0).expect("sweep should write");
        let bytes = std::fs::read(&path).expect("written file should read back");

        let first = i16::from_le_bytes([bytes[44], bytes[45]]);
        let last_at = bytes.len() - 4;
        let last = i16::from_le_bytes([bytes[last_at], bytes[last_at + 1]]);
        assert!(first.abs() < 2_000, "starts on a click: {first}");
        assert!(last.abs() < 2_000, "ends on a click: {last}");

        let _ = std::fs::remove_file(&path);
    }
}
