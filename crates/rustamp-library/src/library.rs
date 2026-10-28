//! The media library: watched folders, and the scan that fills it.
//!
//! Scanning happens on a background thread and reports progress, because a
//! large collection takes long enough that a frozen window would be wrong.
//! Rescans reuse cached metadata for files whose modification time has not
//! changed, so the second scan of a big library is fast.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::track::{read_metadata, Track};

/// Extensions the scanner will pick up.
///
/// Kept deliberately in step with `rustamp_audio::supported_extensions()`: a
/// library full of files the player cannot open would be worse than not
/// finding them, and the two lists are checked against each other in the
/// tests. Covers encoded audio, tracker modules and MIDI.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    // Encoded audio.
    "mp3", "mp2", "mp1", "m4a", "m4b", "mp4", "aac", "adts", "flac", "ogg", "oga", "wav",
    "wave", "aiff", "aif", "aifc", "mka", "webm", "caf",
    // Tracker modules.
    "mod", "nst", "wow", "s3m", "xm", "it", "ult", "mtm", "amf",
    // MIDI, playable once a SoundFont is configured.
    "mid", "midi", "rmi",
];

fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn modified_secs(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// The persisted library.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    /// Folders the user added under Options -> Media folders.
    #[serde(default)]
    pub folders: Vec<PathBuf>,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

/// Progress reported while a scan runs.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanEvent {
    /// A folder is being walked.
    Folder(PathBuf),
    /// `found` audio files discovered so far, `read` of them tagged.
    Progress { found: usize, read: usize },
    /// The scan finished (or was cancelled) with this result.
    Done(ScanResult),
}

/// What a completed scan produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanResult {
    pub tracks: Vec<Track>,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub cancelled: bool,
}

/// Handle to a scan running on a background thread.
pub struct Scan {
    pub events: Receiver<ScanEvent>,
    cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Scan {
    /// Ask the scan to stop; it reports `Done` with `cancelled` set.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Add a watched folder, ignoring duplicates and folders already covered
    /// by an existing entry.
    pub fn add_folder(&mut self, folder: impl Into<PathBuf>) -> bool {
        let folder = folder.into();
        if self.folders.iter().any(|f| folder.starts_with(f)) {
            return false;
        }
        // Adding a parent supersedes any child folders already listed.
        self.folders.retain(|f| !f.starts_with(&folder));
        self.folders.push(folder);
        true
    }

    pub fn remove_folder(&mut self, folder: &Path) {
        self.folders.retain(|f| f != folder);
        self.tracks.retain(|t| !t.path.starts_with(folder));
    }

    /// Start a scan of every watched folder on a background thread.
    ///
    /// Existing tracks are passed in so unchanged files keep their metadata
    /// without being re-read.
    pub fn start_scan(&self) -> Scan {
        let folders = self.folders.clone();
        let known: HashMap<PathBuf, Track> = self
            .tracks
            .iter()
            .map(|t| (t.path.clone(), t.clone()))
            .collect();
        let (tx, events) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);

        let handle = std::thread::Builder::new()
            .name("rustamp-scan".into())
            .spawn(move || {
                let result = run_scan(&folders, &known, &thread_cancel, &tx);
                let _ = tx.send(ScanEvent::Done(result));
            })
            .ok();

        Scan {
            events,
            cancel,
            handle,
        }
    }

    /// Replace the track list with a finished scan's output.
    pub fn apply(&mut self, result: ScanResult) {
        self.tracks = result.tracks;
    }

    /// Every track under `folder`.
    pub fn tracks_in(&self, folder: &Path) -> Vec<Track> {
        self.tracks
            .iter()
            .filter(|t| t.path.starts_with(folder))
            .cloned()
            .collect()
    }

    /// Case-insensitive substring search over artist, album and title.
    pub fn search(&self, query: &str) -> Vec<Track> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.tracks.clone();
        }
        self.tracks
            .iter()
            .filter(|t| {
                let haystack = format!(
                    "{} {} {} {}",
                    t.artist.as_deref().unwrap_or(""),
                    t.album.as_deref().unwrap_or(""),
                    t.title.as_deref().unwrap_or(""),
                    t.file_stem()
                )
                .to_lowercase();
                haystack.contains(&q)
            })
            .cloned()
            .collect()
    }

    /// Sort into the order a library listing wants: artist, then album, then
    /// disc and track number, then title.
    pub fn sort_for_display(&mut self) {
        self.tracks.sort_by(|a, b| {
            let key = |t: &Track| {
                (
                    t.album_artist
                        .clone()
                        .or_else(|| t.artist.clone())
                        .unwrap_or_default()
                        .to_lowercase(),
                    t.album.clone().unwrap_or_default().to_lowercase(),
                    t.disc_number.unwrap_or(0),
                    t.track_number.unwrap_or(0),
                    t.display_title().to_lowercase(),
                )
            };
            key(a).cmp(&key(b))
        });
    }

    pub fn load(path: &Path) -> std::io::Result<Library> {
        let text = std::fs::read_to_string(path)?;
        // A corrupt or older cache should cost a rescan, not a failed start.
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string(self)?;
        std::fs::write(path, text)
    }
}

fn run_scan(
    folders: &[PathBuf],
    known: &HashMap<PathBuf, Track>,
    cancel: &AtomicBool,
    tx: &std::sync::mpsc::Sender<ScanEvent>,
) -> ScanResult {
    let mut result = ScanResult::default();
    let mut found = 0usize;
    let mut read = 0usize;
    let mut seen: Vec<PathBuf> = Vec::new();

    for folder in folders {
        if cancel.load(Ordering::Relaxed) {
            result.cancelled = true;
            break;
        }
        let _ = tx.send(ScanEvent::Folder(folder.clone()));

        for entry in WalkDir::new(folder)
            .follow_links(false)
            .into_iter()
            // A folder we cannot read should be skipped, not fatal.
            .filter_map(Result::ok)
        {
            if cancel.load(Ordering::Relaxed) {
                result.cancelled = true;
                break;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.into_path();
            if !is_audio_file(&path) {
                continue;
            }
            found += 1;
            // Duplicate paths can appear if watched folders overlap.
            if seen.contains(&path) {
                continue;
            }

            let modified = modified_secs(&path);
            match known.get(&path) {
                // Unchanged since last time: reuse the cached tags.
                Some(cached) if cached.modified.is_some() && cached.modified == modified => {
                    result.tracks.push(cached.clone());
                }
                Some(_) => {
                    result.tracks.push(read_metadata(&path));
                    result.updated += 1;
                    read += 1;
                }
                None => {
                    result.tracks.push(read_metadata(&path));
                    result.added += 1;
                    read += 1;
                }
            }
            seen.push(path);

            if found % 25 == 0 {
                let _ = tx.send(ScanEvent::Progress { found, read });
            }
        }
        if result.cancelled {
            break;
        }
    }

    result.removed = known.keys().filter(|p| !seen.contains(p)).count();
    let _ = tx.send(ScanEvent::Progress { found, read });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let p = std::env::temp_dir()
                .join(format!("rustamp-lib-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// Write a real, decodable WAV so the tag reader has something valid.
        fn wav(&self, rel: &str, seconds: f32) -> PathBuf {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            let (rate, channels) = (44_100u32, 1u16);
            let frames = (rate as f32 * seconds) as usize;
            let data_len = (frames * 2) as u32;
            let mut f = std::fs::File::create(&path).unwrap();
            f.write_all(b"RIFF").unwrap();
            f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
            f.write_all(b"WAVEfmt ").unwrap();
            f.write_all(&16u32.to_le_bytes()).unwrap();
            f.write_all(&1u16.to_le_bytes()).unwrap();
            f.write_all(&channels.to_le_bytes()).unwrap();
            f.write_all(&rate.to_le_bytes()).unwrap();
            f.write_all(&(rate * 2).to_le_bytes()).unwrap();
            f.write_all(&2u16.to_le_bytes()).unwrap();
            f.write_all(&16u16.to_le_bytes()).unwrap();
            f.write_all(b"data").unwrap();
            f.write_all(&data_len.to_le_bytes()).unwrap();
            f.write_all(&vec![0u8; data_len as usize]).unwrap();
            path
        }

        fn other(&self, rel: &str) {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, b"not audio").unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scan_now(lib: &Library) -> ScanResult {
        let scan = lib.start_scan();
        loop {
            match scan.events.recv() {
                Ok(ScanEvent::Done(result)) => return result,
                Ok(_) => continue,
                Err(_) => return ScanResult::default(),
            }
        }
    }

    #[test]
    fn recognises_audio_extensions_case_insensitively() {
        assert!(is_audio_file(Path::new("a.mp3")));
        assert!(is_audio_file(Path::new("a.FLAC")));
        assert!(!is_audio_file(Path::new("cover.jpg")));
        assert!(!is_audio_file(Path::new("notes")));
    }

    #[test]
    fn scanning_finds_audio_files_recursively_and_skips_others() {
        let dir = TempDir::new("scan");
        dir.wav("one.wav", 0.2);
        dir.wav("album/two.wav", 0.2);
        dir.wav("album/disc2/three.wav", 0.2);
        dir.other("cover.jpg");
        dir.other("album/notes.txt");

        let mut lib = Library::default();
        lib.add_folder(dir.path());
        let result = scan_now(&lib);

        assert_eq!(result.tracks.len(), 3, "expected three audio files");
        assert_eq!(result.added, 3);
        assert!(!result.cancelled);
        assert!(result
            .tracks
            .iter()
            .all(|t| t.path.extension().unwrap() == "wav"));
    }

    #[test]
    fn scanning_reads_durations() {
        let dir = TempDir::new("duration");
        dir.wav("one.wav", 1.0);
        let mut lib = Library::default();
        lib.add_folder(dir.path());
        let result = scan_now(&lib);
        let secs = result.tracks[0]
            .duration
            .expect("a WAV should report a duration")
            .as_secs_f64();
        assert!((secs - 1.0).abs() < 0.1, "duration was {secs}");
    }

    #[test]
    fn rescanning_unchanged_files_reuses_cached_metadata() {
        let dir = TempDir::new("rescan");
        dir.wav("one.wav", 0.2);
        dir.wav("two.wav", 0.2);

        let mut lib = Library::default();
        lib.add_folder(dir.path());
        lib.apply(scan_now(&lib));
        assert_eq!(lib.len(), 2);

        let second = scan_now(&lib);
        assert_eq!(second.tracks.len(), 2);
        assert_eq!(second.added, 0, "nothing was new");
        assert_eq!(second.updated, 0, "nothing changed, so nothing was re-read");
    }

    #[test]
    fn rescanning_picks_up_new_and_deleted_files() {
        let dir = TempDir::new("delta");
        dir.wav("one.wav", 0.2);
        let mut lib = Library::default();
        lib.add_folder(dir.path());
        lib.apply(scan_now(&lib));

        dir.wav("two.wav", 0.2);
        std::fs::remove_file(dir.path().join("one.wav")).unwrap();
        let result = scan_now(&lib);

        assert_eq!(result.tracks.len(), 1);
        assert_eq!(result.added, 1, "two.wav is new");
        assert_eq!(result.removed, 1, "one.wav is gone");
        assert!(result.tracks[0].path.ends_with("two.wav"));
    }

    #[test]
    fn a_scan_reports_progress_before_it_finishes() {
        let dir = TempDir::new("progress");
        for i in 0..4 {
            dir.wav(&format!("t{i}.wav"), 0.1);
        }
        let mut lib = Library::default();
        lib.add_folder(dir.path());

        let scan = lib.start_scan();
        let mut saw_folder = false;
        let mut saw_progress = false;
        loop {
            match scan.events.recv() {
                Ok(ScanEvent::Folder(_)) => saw_folder = true,
                Ok(ScanEvent::Progress { .. }) => saw_progress = true,
                Ok(ScanEvent::Done(_)) | Err(_) => break,
            }
        }
        assert!(saw_folder, "no folder event was reported");
        assert!(saw_progress, "no progress event was reported");
    }

    #[test]
    fn scanning_a_missing_folder_yields_nothing_rather_than_failing() {
        let mut lib = Library::default();
        lib.add_folder("/definitely/not/a/real/folder");
        let result = scan_now(&lib);
        assert!(result.tracks.is_empty());
        assert!(!result.cancelled);
    }

    #[test]
    fn adding_a_subfolder_of_a_watched_folder_is_a_no_op() {
        let mut lib = Library::default();
        assert!(lib.add_folder("/music"));
        assert!(!lib.add_folder("/music/rock"), "already covered");
        assert_eq!(lib.folders.len(), 1);
    }

    #[test]
    fn adding_a_parent_folder_supersedes_its_children() {
        let mut lib = Library::default();
        lib.add_folder("/music/rock");
        lib.add_folder("/music/jazz");
        assert!(lib.add_folder("/music"));
        assert_eq!(lib.folders, vec![PathBuf::from("/music")]);
    }

    #[test]
    fn removing_a_folder_drops_its_tracks() {
        let mut lib = Library::default();
        lib.add_folder("/music");
        lib.tracks = vec![
            Track::from_path("/music/a.mp3"),
            Track::from_path("/other/b.mp3"),
        ];
        lib.remove_folder(Path::new("/music"));
        assert_eq!(lib.folders.len(), 0);
        assert_eq!(lib.tracks.len(), 1);
        assert_eq!(lib.tracks[0].path, Path::new("/other/b.mp3"));
    }

    #[test]
    fn search_matches_artist_album_title_and_file_name() {
        let mut lib = Library::default();
        let mut a = Track::from_path("/m/01.mp3");
        a.artist = Some("Boards of Canada".into());
        a.title = Some("Roygbiv".into());
        let mut b = Track::from_path("/m/02.mp3");
        b.album = Some("Music Has the Right".into());
        lib.tracks = vec![a, b, Track::from_path("/m/interlude.mp3")];

        assert_eq!(lib.search("boards").len(), 1);
        assert_eq!(lib.search("ROYGBIV").len(), 1);
        assert_eq!(lib.search("music has").len(), 1);
        assert_eq!(lib.search("interlude").len(), 1);
        assert_eq!(lib.search("").len(), 3, "an empty query matches everything");
        assert_eq!(lib.search("nothing here").len(), 0);
    }

    #[test]
    fn display_sort_groups_by_artist_then_album_then_track() {
        let mut lib = Library::default();
        let track = |artist: &str, album: &str, no: u32, title: &str| {
            let mut t = Track::from_path(format!("/m/{title}.mp3"));
            t.artist = Some(artist.into());
            t.album = Some(album.into());
            t.track_number = Some(no);
            t.title = Some(title.into());
            t
        };
        lib.tracks = vec![
            track("Zappa", "Hot Rats", 2, "Willie"),
            track("Air", "Moon Safari", 2, "Sexy Boy"),
            track("Air", "Moon Safari", 1, "La Femme"),
        ];
        lib.sort_for_display();
        let order: Vec<_> = lib.tracks.iter().map(|t| t.display_title()).collect();
        assert_eq!(
            order,
            vec!["Air - La Femme", "Air - Sexy Boy", "Zappa - Willie"]
        );
    }

    #[test]
    fn saving_and_loading_round_trips_folders_and_tracks() {
        let dir = TempDir::new("persist");
        let mut lib = Library::default();
        lib.add_folder("/music");
        let mut t = Track::from_path("/music/a.mp3");
        t.title = Some("A".into());
        t.duration = Some(std::time::Duration::from_secs(42));
        lib.tracks.push(t);

        let path = dir.path().join("library.json");
        lib.save(&path).unwrap();
        let loaded = Library::load(&path).unwrap();
        assert_eq!(loaded.folders, lib.folders);
        assert_eq!(loaded.tracks.len(), 1);
        assert_eq!(loaded.tracks[0].title.as_deref(), Some("A"));
        assert_eq!(
            loaded.tracks[0].duration,
            Some(std::time::Duration::from_secs(42))
        );
    }

    #[test]
    fn a_corrupt_cache_loads_as_an_empty_library() {
        let dir = TempDir::new("corrupt");
        let path = dir.path().join("library.json");
        std::fs::write(&path, b"{ this is not json").unwrap();
        let loaded = Library::load(&path).unwrap();
        assert!(loaded.is_empty());
        assert!(loaded.folders.is_empty());
    }
}
