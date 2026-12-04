//! What the player remembers between runs.
//!
//! A drive ends with the phone unplugged and the process killed some time
//! later; the next drive should pick up where that one left off rather than
//! starting from nothing. Android gives no warning before killing a process,
//! so this is written as playback goes along rather than on the way out.
//!
//! The *choice* is saved, not the list it produced: a queue of six thousand
//! paths is half a megabyte of JSON that goes stale the moment a file moves,
//! while the folder it was built from is one line and can be walked again.
//!
//! The one exception is a shuffle, which is kept in a file of its own beside
//! this one - see [`crate::shuffle`]. Walking the folder again gives back the
//! same tracks, but not the same order, and a new order every drive is what
//! made the same songs come round so often.
//!
//! Same shape as the desktop's `config.rs` - serde_json, every field
//! optional with a default, written through a temporary file - so a state
//! file from an older build, or one with a hand-edited typo, still loads.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use rustamp_audio::eq::{EqSettings, BAND_COUNT};

/// The file inside the app's own data directory, which needs no permission.
pub const FILE: &str = "state.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// The folder the queue was built from - an album, or Music itself for
    /// "shuffle all music". Walked again on restore rather than stored.
    pub queue_root: Option<PathBuf>,
    /// The track that was playing, so the next run opens on it.
    pub track: Option<PathBuf>,
    /// How far into that track, in seconds.
    pub position_secs: f64,
    pub shuffle: bool,
    pub repeat: bool,
    pub volume: f32,
    pub balance: i32,
    pub eq_enabled: bool,
    pub eq_preamp_db: f32,
    /// Ten bands, but stored as a list so a build with a different number of
    /// them still reads the file instead of refusing it.
    pub eq_bands_db: Vec<f32>,
    /// Whether the user has already been sent to the "All files access"
    /// screen once.
    ///
    /// Not whether they granted it - that is read from the system - but
    /// whether we have asked. There is no prompt for this permission, only
    /// a Settings page, and opening it on every launch would be a pest.
    pub asked_all_files: bool,
    /// The collection "add this track" drops tracks into, by name.
    ///
    /// The name, not a path: the collection itself lives with the music, and
    /// which one is being filled is a property of this phone.
    pub collect_into: Option<String>,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            queue_root: None,
            track: None,
            position_secs: 0.0,
            shuffle: false,
            repeat: false,
            volume: 0.75,
            balance: 0,
            eq_enabled: false,
            eq_preamp_db: 0.0,
            eq_bands_db: vec![0.0; BAND_COUNT],
            asked_all_files: false,
            collect_into: None,
        }
    }
}

impl Saved {
    /// Read the state, or defaults when there is none to read.
    ///
    /// A missing file is normal on first run, and a corrupt one is not worth
    /// refusing to start over.
    pub fn load(path: &Path) -> Saved {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Saved::default();
        };
        match serde_json::from_str::<Saved>(&text) {
            Ok(saved) => saved.sanitized(),
            Err(e) => {
                log::warn!("{} would not parse ({e}); starting fresh", path.display());
                Saved::default()
            }
        }
    }

    /// Write it, atomically.
    ///
    /// Through a temporary file and a rename, so a process killed mid-write
    /// leaves the previous state rather than half of this one.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, path)
    }

    /// Bring anything out of range back in, so a hand-edited or older file
    /// cannot put the player somewhere it cannot be.
    pub fn sanitized(mut self) -> Saved {
        self.volume = self.volume.clamp(0.0, 1.0);
        self.balance = self.balance.clamp(-100, 100);
        self.position_secs = self.position_secs.max(0.0);
        self.eq_preamp_db = self.eq_preamp_db.clamp(-12.0, 12.0);
        self.eq_bands_db.resize(BAND_COUNT, 0.0);
        for band in self.eq_bands_db.iter_mut() {
            *band = band.clamp(-12.0, 12.0);
        }
        // A track that has been deleted or moved since the last run is worse
        // than none: the player would open on a name it cannot play.
        if let Some(track) = &self.track {
            if !track.is_file() {
                log::info!("{} is gone; not restoring it", track.display());
                self.track = None;
                self.position_secs = 0.0;
            }
        }
        if let Some(root) = &self.queue_root {
            if !root.is_dir() {
                log::info!("{} is gone; not restoring the queue", root.display());
                self.queue_root = None;
            }
        }
        self
    }

    pub fn eq(&self) -> EqSettings {
        let mut eq = EqSettings {
            enabled: self.eq_enabled,
            preamp_db: self.eq_preamp_db,
            bands_db: [0.0; BAND_COUNT],
        };
        for (slot, saved) in eq.bands_db.iter_mut().zip(&self.eq_bands_db) {
            *slot = *saved;
        }
        eq
    }

    pub fn set_eq(&mut self, eq: &EqSettings) {
        self.eq_enabled = eq.enabled;
        self.eq_preamp_db = eq.preamp_db;
        self.eq_bands_db = eq.bands_db.to_vec();
    }

    /// Whether this differs from `other` in anything but how far into the
    /// track it is.
    ///
    /// The position moves constantly and is worth writing every few seconds;
    /// everything else is worth writing the moment it changes.
    pub fn differs_beyond_position(&self, other: &Saved) -> bool {
        Saved {
            position_secs: 0.0,
            ..self.clone()
        } != Saved {
            position_secs: 0.0,
            ..other.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustamp-state-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE)
    }

    #[test]
    fn what_was_saved_comes_back() {
        let path = temp("roundtrip");
        let track = path.with_file_name("track.mp3");
        std::fs::write(&track, b"x").unwrap();

        let mut saved = Saved {
            queue_root: Some(path.parent().unwrap().to_path_buf()),
            track: Some(track.clone()),
            position_secs: 91.5,
            shuffle: true,
            repeat: true,
            volume: 0.4,
            balance: -20,
            ..Saved::default()
        };
        saved.set_eq(&EqSettings {
            enabled: true,
            preamp_db: 3.0,
            bands_db: [1.5; BAND_COUNT],
        });
        saved.save(&path).unwrap();

        let read = Saved::load(&path);
        assert_eq!(read, saved);
        assert_eq!(read.eq().bands_db[0], 1.5);
        assert!(read.eq().enabled);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_missing_or_corrupt_file_gives_defaults_rather_than_an_error() {
        let path = temp("corrupt");
        assert_eq!(
            Saved::load(&path),
            Saved::default(),
            "no file is normal on first run"
        );

        std::fs::write(&path, b"{ this is not json").unwrap();
        assert_eq!(Saved::load(&path), Saved::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_from_a_build_with_fewer_fields_still_loads() {
        // What makes the format safe to add to: anything absent falls back
        // to its default rather than failing the whole read.
        let path = temp("partial");
        std::fs::write(&path, br#"{"shuffle": true, "volume": 0.25}"#).unwrap();
        let read = Saved::load(&path);
        assert!(read.shuffle);
        assert_eq!(read.volume, 0.25);
        assert_eq!(read.balance, 0, "an absent field keeps its default");
        assert_eq!(read.eq_bands_db.len(), BAND_COUNT);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_track_that_has_been_deleted_is_not_restored() {
        let path = temp("gone");
        let saved = Saved {
            track: Some(path.with_file_name("deleted.mp3")),
            position_secs: 30.0,
            queue_root: Some(path.with_file_name("no-such-folder")),
            ..Saved::default()
        };
        saved.save(&path).unwrap();

        let read = Saved::load(&path);
        assert_eq!(
            read.track, None,
            "opening on a name it cannot play is worse than none"
        );
        assert_eq!(read.position_secs, 0.0);
        assert_eq!(read.queue_root, None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn values_out_of_range_are_brought_back_in() {
        let path = temp("clamp");
        std::fs::write(
            &path,
            br#"{"volume": 9.0, "balance": -500, "position_secs": -4.0,
                 "eq_preamp_db": 99.0, "eq_bands_db": [50.0, -50.0]}"#,
        )
        .unwrap();
        let read = Saved::load(&path);
        assert_eq!(read.volume, 1.0);
        assert_eq!(read.balance, -100);
        assert_eq!(read.position_secs, 0.0);
        assert_eq!(read.eq_preamp_db, 12.0);
        assert_eq!(read.eq_bands_db[0], 12.0);
        assert_eq!(read.eq_bands_db[1], -12.0);
        assert_eq!(
            read.eq_bands_db.len(),
            BAND_COUNT,
            "a short list is filled out"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_position_alone_does_not_count_as_a_change() {
        // So a track that is simply playing is written every few seconds
        // rather than on every turn of the pump.
        let a = Saved::default();
        let b = Saved {
            position_secs: 120.0,
            ..Saved::default()
        };
        assert!(!a.differs_beyond_position(&b));

        let c = Saved {
            shuffle: true,
            position_secs: 120.0,
            ..Saved::default()
        };
        assert!(a.differs_beyond_position(&c));
    }

    #[test]
    fn an_interrupted_write_leaves_the_previous_state() {
        // The temporary file is what makes that true; this at least pins
        // that the real file is only ever replaced whole.
        let path = temp("atomic");
        Saved {
            volume: 0.2,
            ..Saved::default()
        }
        .save(&path)
        .unwrap();
        Saved {
            volume: 0.8,
            ..Saved::default()
        }
        .save(&path)
        .unwrap();
        assert_eq!(Saved::load(&path).volume, 0.8);
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temp file is renamed, not left"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
