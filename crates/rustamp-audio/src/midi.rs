//! MIDI playback.
//!
//! A MIDI file holds no audio at all, only instructions — so it has to be
//! synthesised, and a synthesiser needs a set of instrument samples. RustAmp
//! uses [`rustysynth`], which is pure Rust and reads standard SoundFont
//! (`.sf2`) files.
//!
//! RustAmp ships the TimGM6mb General MIDI SoundFont beside the binary so
//! `.mid` files play with no setup. It is GPL-licensed data distributed
//! alongside an MIT-licensed program, not linked into it. A SoundFont chosen
//! in the options takes precedence, then the bundled one, then whatever the
//! system provides; with none of those, opening a MIDI file says what to do.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};

use crate::decode::{DecodeError, TrackInfo};

/// Rate MIDI is synthesised at; the engine resamples to the device rate.
const RENDER_RATE: u32 = 44_100;

/// Frames produced per call to `next_block`.
const BLOCK_FRAMES: usize = 2048;

/// Extensions handled here.
pub const EXTENSIONS: &[&str] = &["mid", "midi", "rmi"];

/// True if `path` names a MIDI file.
pub fn handles(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// The SoundFont shipped alongside the player, and the places a system one is
/// commonly installed, checked in that order.
///
/// RustAmp bundles TimGM6mb so MIDI works out of the box; a distribution's own
/// SoundFont is used if the bundled one is missing, and Linux installs
/// frequently already have one from FluidSynth or TiMidity.
fn well_known_soundfonts() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Where the build scripts stage it, and a plain drop-in name.
            paths.push(dir.join("soundfont/TimGM6mb.sf2"));
            paths.push(dir.join("soundfont.sf2"));
            // Running from a target directory during development.
            paths.push(dir.join("../../assets/soundfont/TimGM6mb.sf2"));
        }
    }
    // Running from a checkout, e.g. `cargo run`.
    paths.push(PathBuf::from("assets/soundfont/TimGM6mb.sf2"));
    for path in [
        "/usr/share/soundfonts/default.sf2",
        "/usr/share/soundfonts/FluidR3_GM.sf2",
        "/usr/share/sounds/sf2/FluidR3_GM.sf2",
        "/usr/share/sounds/sf2/default-GM.sf2",
        "/usr/share/sounds/sf2/TimGM6mb.sf2",
        "/usr/share/soundfonts/freepats-general-midi.sf2",
    ] {
        paths.push(PathBuf::from(path));
    }
    paths
}

/// Find a usable SoundFont: the configured one if given, else the first of the
/// well-known locations that exists.
pub fn find_soundfont(configured: Option<&Path>, extra: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path) = configured {
        // An explicitly chosen file is used even if it later turns out to be
        // unreadable, so the user gets an error about *their* choice.
        if path.is_file() {
            return Some(path.to_path_buf());
        }
    }
    extra
        .iter()
        .cloned()
        .chain(well_known_soundfonts())
        .find(|p| p.is_file())
}

/// The message shown when a MIDI file is opened with no SoundFont available.
pub fn missing_soundfont_message() -> String {
    "MIDI needs a SoundFont: choose one under Options -> MIDI SoundFont".to_string()
}

/// A MIDI file, synthesised a block at a time.
pub struct MidiDecoder {
    sequencer: MidiFileSequencer,
    midi: Arc<MidiFile>,
    left: Vec<f32>,
    right: Vec<f32>,
    buffer: Vec<f32>,
    info: TrackInfo,
    finished: bool,
}

impl MidiDecoder {
    /// Open `path`, synthesising with the SoundFont at `soundfont`.
    pub fn open(path: &Path, soundfont: &Path) -> Result<MidiDecoder, DecodeError> {
        let mut sf_file = File::open(soundfont).map_err(|e| {
            DecodeError::Unsupported(format!("could not open {}: {e}", soundfont.display()))
        })?;
        let sound_font = Arc::new(SoundFont::new(&mut sf_file).map_err(|e| {
            DecodeError::Unsupported(format!("{} is not a SoundFont: {e}", soundfont.display()))
        })?);

        let mut midi_file = File::open(path)?;
        let midi = Arc::new(
            MidiFile::new(&mut midi_file)
                .map_err(|e| DecodeError::Unsupported(format!("not a MIDI file: {e}")))?,
        );

        let settings = SynthesizerSettings::new(RENDER_RATE as i32);
        let synthesizer = Synthesizer::new(&sound_font, &settings)
            .map_err(|e| DecodeError::Codec(format!("{e}")))?;
        let mut sequencer = MidiFileSequencer::new(synthesizer);
        sequencer.play(&midi, false);

        let length = midi.get_length();
        let info = TrackInfo {
            sample_rate: RENDER_RATE,
            channels: 2,
            duration: (length > 0.0).then(|| Duration::from_secs_f64(length)),
            // Synthesised, so there is no bitrate to report.
            bitrate_kbps: None,
            codec: "midi".to_string(),
            title: None,
        };

        Ok(MidiDecoder {
            sequencer,
            midi,
            left: vec![0.0; BLOCK_FRAMES],
            right: vec![0.0; BLOCK_FRAMES],
            buffer: Vec::with_capacity(BLOCK_FRAMES * 2),
            info,
            finished: false,
        })
    }

    pub fn info(&self) -> &TrackInfo {
        &self.info
    }

    pub fn position_secs(&self) -> f64 {
        self.sequencer.get_position()
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Synthesise the next block as interleaved stereo `f32`.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, DecodeError> {
        if self.finished {
            return Ok(None);
        }
        // `end_of_sequence` goes true once the last event has been played, but
        // notes are still ringing; render one more block so releases are heard.
        let ending = self.sequencer.end_of_sequence();
        self.sequencer.render(&mut self.left, &mut self.right);
        if ending {
            self.finished = true;
        }

        self.buffer.clear();
        for (l, r) in self.left.iter().zip(self.right.iter()) {
            self.buffer.push(*l);
            self.buffer.push(*r);
        }
        Ok(Some(&self.buffer))
    }

    /// Seek by rendering forward, or by restarting when going backwards.
    ///
    /// A sequencer has no random access: the sound at any moment depends on
    /// every event before it. Rendering ahead is far faster than real time, so
    /// a forward seek is quick; a backward one restarts and renders forward
    /// from the beginning.
    pub fn seek(&mut self, secs: f64) -> Result<(), DecodeError> {
        let target = secs.max(0.0);
        if target < self.position_secs() {
            self.sequencer.play(&self.midi, false);
        }
        self.finished = false;

        // Discard rendered audio until the position catches up.
        let block_secs = BLOCK_FRAMES as f64 / RENDER_RATE as f64;
        while self.position_secs() + block_secs <= target {
            if self.sequencer.end_of_sequence() {
                self.finished = true;
                break;
            }
            self.sequencer.render(&mut self.left, &mut self.right);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_midi_extensions() {
        for name in ["song.mid", "SONG.MIDI", "a.rmi"] {
            assert!(handles(Path::new(name)), "{name} should be handled");
        }
    }

    #[test]
    fn leaves_other_formats_alone() {
        for name in ["song.mp3", "song.mod", "song.s3m", "noext"] {
            assert!(!handles(Path::new(name)));
        }
    }

    #[test]
    fn a_configured_soundfont_is_preferred_when_it_exists() {
        let dir = std::env::temp_dir();
        let chosen = dir.join(format!("rustamp-sf-{}.sf2", std::process::id()));
        std::fs::write(&chosen, b"not really a soundfont").unwrap();
        let found = find_soundfont(Some(&chosen), &[]);
        assert_eq!(found.as_deref(), Some(chosen.as_path()));
        let _ = std::fs::remove_file(&chosen);
    }

    #[test]
    fn a_configured_path_that_is_gone_falls_back_to_the_search() {
        let dir = std::env::temp_dir();
        let missing = dir.join("rustamp-no-such-soundfont.sf2");
        let fallback = dir.join(format!("rustamp-fallback-{}.sf2", std::process::id()));
        std::fs::write(&fallback, b"x").unwrap();

        let found = find_soundfont(Some(&missing), std::slice::from_ref(&fallback));
        assert_eq!(found.as_deref(), Some(fallback.as_path()));
        let _ = std::fs::remove_file(&fallback);
    }

    #[test]
    fn no_soundfont_anywhere_reports_none() {
        let nowhere = PathBuf::from("/definitely/not/here.sf2");
        // The well-known list is checked too, and on a machine that happens to
        // have one this would find it; assert only that it never panics and
        // that a bogus explicit path is not returned.
        let found = find_soundfont(Some(&nowhere), &[]);
        assert_ne!(found.as_deref(), Some(nowhere.as_path()));
    }

    #[test]
    fn the_bundled_soundfont_is_looked_for_before_any_system_one() {
        let paths = well_known_soundfonts();
        let bundled = paths
            .iter()
            .position(|p| p.to_string_lossy().contains("TimGM6mb"))
            .expect("the bundled SoundFont should be searched for");
        let system = paths
            .iter()
            .position(|p| p.starts_with("/usr/share"))
            .unwrap_or(usize::MAX);
        assert!(bundled < system, "the bundled SoundFont should come first");
    }

    #[test]
    fn the_missing_soundfont_message_says_where_to_look() {
        let message = missing_soundfont_message();
        assert!(message.contains("SoundFont"));
        assert!(message.contains("Options"), "should point at the setting");
    }

    #[test]
    fn opening_midi_without_a_real_soundfont_fails_clearly() {
        let dir = std::env::temp_dir();
        let sf = dir.join(format!("rustamp-bogus-{}.sf2", std::process::id()));
        let mid = dir.join(format!("rustamp-bogus-{}.mid", std::process::id()));
        std::fs::write(&sf, b"definitely not a soundfont").unwrap();
        std::fs::write(&mid, b"MThd").unwrap();

        match MidiDecoder::open(&mid, &sf) {
            Err(DecodeError::Unsupported(message)) => {
                assert!(
                    message.contains("SoundFont"),
                    "unhelpful message: {message}"
                );
            }
            Err(other) => panic!("expected an unsupported-format error, got {other}"),
            Ok(_) => panic!("a junk SoundFont was accepted"),
        }
        let _ = std::fs::remove_file(&sf);
        let _ = std::fs::remove_file(&mid);
    }
}
