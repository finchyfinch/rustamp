//! Tracker module playback: MOD, S3M, XM and IT.
//!
//! These are not streams of encoded audio — they are songs, holding patterns
//! of notes plus the instrument samples to play them with, which means the
//! player synthesises the audio rather than decoding it. [`xmrs`] parses the
//! formats and [`xmrsplayer`] renders them, both in pure Rust.

pub mod amf;
pub mod mtm;
pub mod reader;
pub mod song;
pub mod ult;
pub mod xm_writer;

use std::path::Path;

use xmrs::prelude::Module;
use xmrsplayer::prelude::XmrsPlayer;

use crate::decode::{DecodeError, TrackInfo};

/// Rate the module is rendered at. The engine resamples to the device rate,
/// so this only has to be a good rate to synthesise at.
const RENDER_RATE: u32 = 44_100;

/// Frames produced per call to `next_block`.
const BLOCK_FRAMES: usize = 2048;

/// Extensions handled here, with the loader each one needs.
const FORMATS: &[(&str, Loader)] = &[
    ("mod", Loader::Mod),
    ("nst", Loader::Mod),
    ("wow", Loader::Mod),
    ("s3m", Loader::S3m),
    ("xm", Loader::Xm),
    ("it", Loader::It),
    ("ult", Loader::Ult),
    ("mtm", Loader::Mtm),
    ("amf", Loader::Amf),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Loader {
    // Imported by xmrs directly.
    Mod,
    S3m,
    Xm,
    It,
    // Parsed here and converted to XM, which xmrs then imports.
    Ult,
    Mtm,
    Amf,
}

impl Loader {
    fn load(self, bytes: &[u8]) -> Result<Module, DecodeError> {
        let result = match self {
            Loader::Mod => Module::load_mod(bytes),
            Loader::S3m => Module::load_s3m(bytes),
            Loader::Xm => Module::load_xm(bytes),
            Loader::It => Module::load_it(bytes),
            // These three have no importer of their own, so they are parsed
            // into a neutral song and written back out as an XM. Doing the
            // conversion rather than adding three more players means playback
            // goes through the same path everything else uses.
            Loader::Ult | Loader::Mtm | Loader::Amf => {
                let song = match self {
                    Loader::Ult => ult::parse(bytes),
                    Loader::Mtm => mtm::parse(bytes),
                    _ => amf::parse(bytes),
                }
                .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
                Module::load_xm(&xm_writer::write(&song))
            }
        };
        result.map_err(|e| DecodeError::Unsupported(format!("{e:?}")))
    }

    fn codec_name(self) -> &'static str {
        match self {
            Loader::Mod => "mod",
            Loader::S3m => "s3m",
            Loader::Xm => "xm",
            Loader::It => "it",
            Loader::Ult => "ult",
            Loader::Mtm => "mtm",
            Loader::Amf => "amf",
        }
    }
}

/// Extensions this module can play.
pub const EXTENSIONS: &[&str] = &["mod", "nst", "wow", "s3m", "xm", "it", "ult", "mtm", "amf"];

/// True if `path` names a tracker module we can play.
pub fn handles(path: &Path) -> bool {
    loader_for(path).is_some()
}

fn loader_for(path: &Path) -> Option<Loader> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    FORMATS
        .iter()
        .find(|(name, _)| *name == ext)
        .map(|(_, loader)| *loader)
}

/// A tracker module, rendered a block at a time.
pub struct TrackerDecoder {
    // `player` borrows `module`, so it is declared first: Rust drops struct
    // fields in declaration order, which keeps the borrow valid for the whole
    // lifetime of this struct.
    player: XmrsPlayer<'static>,
    // Boxed so the module has a stable address that `player` can point into
    // even as this struct is moved around.
    _module: Box<Module>,
    buffer: Vec<f32>,
    info: TrackInfo,
    finished: bool,
}

impl TrackerDecoder {
    /// Load and prepare a module file.
    pub fn open(path: &Path) -> Result<TrackerDecoder, DecodeError> {
        let loader = loader_for(path)
            .ok_or_else(|| DecodeError::Unsupported("not a tracker module".into()))?;
        let bytes = std::fs::read(path)?;
        let module = Box::new(loader.load(&bytes)?);

        // SAFETY: `module` is boxed, so its contents keep a stable address for
        // as long as this struct lives, and the borrow below never outlives it
        // — `player` is declared before `_module`, so it is dropped first.
        let module_ref: &'static Module = unsafe { &*(module.as_ref() as *const Module) };
        let mut player = XmrsPlayer::new(module_ref, RENDER_RATE, 0);
        // Play the song through once rather than looping for ever, so the
        // playlist advances the way it does for any other track.
        player.set_max_loop_count(1);

        let duration = player.duration_seconds();
        let info = TrackInfo {
            sample_rate: RENDER_RATE,
            channels: 2,
            duration: (duration > 0.0).then(|| std::time::Duration::from_secs_f64(duration)),
            // A module has no bitrate; it is synthesised, not decoded.
            bitrate_kbps: None,
            codec: loader.codec_name().to_string(),
            // Modules carry their title in the header, often padded out
            // with spaces or NULs.
            title: Some(
                module
                    .name
                    .trim_matches(|c: char| c.is_whitespace() || c == '\0'),
            )
            .filter(|name| !name.is_empty())
            .map(str::to_string),
        };

        Ok(TrackerDecoder {
            player,
            _module: module,
            buffer: Vec::with_capacity(BLOCK_FRAMES * 2),
            info,
            finished: false,
        })
    }

    pub fn info(&self) -> &TrackInfo {
        &self.info
    }

    pub fn position_secs(&self) -> f64 {
        self.player.position_seconds()
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Render the next block as interleaved stereo `f32`.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, DecodeError> {
        if self.finished {
            return Ok(None);
        }
        self.buffer.clear();
        // The player yields interleaved left/right 16-bit samples and stops
        // by returning None once the song has run its course.
        for _ in 0..BLOCK_FRAMES * 2 {
            match self.player.next() {
                Some(sample) => self.buffer.push(sample as f32 / 32_768.0),
                None => {
                    self.finished = true;
                    break;
                }
            }
        }
        if self.buffer.is_empty() {
            return Ok(None);
        }
        // A partial block at the end must still be a whole number of frames.
        if !self.buffer.len().is_multiple_of(2) {
            self.buffer.pop();
        }
        Ok(Some(&self.buffer))
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), DecodeError> {
        if self.player.seek_seconds(secs.max(0.0)) {
            self.finished = false;
            Ok(())
        } else {
            Err(DecodeError::Unsupported(
                "this module could not be seeked".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_module_extensions_it_handles() {
        for name in ["song.mod", "SONG.MOD", "tune.s3m", "x.xm", "y.it", "a.nst"] {
            assert!(handles(Path::new(name)), "{name} should be handled");
        }
    }

    #[test]
    fn leaves_everything_else_to_the_other_decoders() {
        for name in ["song.mp3", "song.flac", "song.mid", "noext"] {
            assert!(!handles(Path::new(name)), "{name} should not be handled");
        }
    }

    #[test]
    fn the_formats_we_parse_ourselves_are_handled_too() {
        for name in ["song.ult", "SONG.ULT", "song.mtm", "song.amf"] {
            assert!(handles(Path::new(name)), "{name} should be handled");
        }
    }

    #[test]
    fn each_converted_format_reports_its_own_name() {
        assert_eq!(Loader::Ult.codec_name(), "ult");
        assert_eq!(Loader::Mtm.codec_name(), "mtm");
        assert_eq!(Loader::Amf.codec_name(), "amf");
    }

    #[test]
    fn every_advertised_extension_maps_to_a_loader() {
        for ext in EXTENSIONS {
            let path = format!("song.{ext}");
            assert!(
                loader_for(Path::new(&path)).is_some(),
                "{ext} is advertised but has no loader"
            );
        }
    }

    #[test]
    fn extensions_pick_the_right_loader() {
        assert_eq!(loader_for(Path::new("a.mod")), Some(Loader::Mod));
        assert_eq!(loader_for(Path::new("a.s3m")), Some(Loader::S3m));
        assert_eq!(loader_for(Path::new("a.xm")), Some(Loader::Xm));
        assert_eq!(loader_for(Path::new("a.it")), Some(Loader::It));
    }

    #[test]
    fn a_missing_file_is_an_io_error() {
        match TrackerDecoder::open(Path::new("definitely-not-here.mod")) {
            Err(DecodeError::Io(_)) => {}
            Err(other) => panic!("expected an IO error, got {other}"),
            Ok(_) => panic!("opened a module that does not exist"),
        }
    }

    #[test]
    fn a_file_that_is_not_a_module_is_rejected() {
        let mut path = std::env::temp_dir();
        path.push(format!("rustamp-not-a-module-{}.mod", std::process::id()));
        std::fs::write(&path, vec![0u8; 4096]).unwrap();
        assert!(TrackerDecoder::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
