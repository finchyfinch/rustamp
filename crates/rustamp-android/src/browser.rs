//! A file browser drawn with the skin's own playlist sprites.
//!
//! `rfd` has no Android backend, and Android's own document picker hands back
//! `content://` URIs that `walkdir` and `File::open` cannot follow. Rather
//! than bridge that, the player browses the filesystem itself: with
//! `READ_MEDIA_AUDIO` granted, audio files in shared storage open by plain
//! path, so a list of directories and tracks is all that is needed.
//!
//! Drawing it through `draw::playlist_window` means the browser *is* the
//! classic playlist widget - same frame, same bitmap font, same row metrics -
//! rather than a second UI that has to be kept looking like the first.
//!
//! Everything here is plain filesystem code with no Android in it, so it runs
//! and is tested on the desktop.

use std::path::{Path, PathBuf};

use rustamp_ui::view::PlaylistRow;

/// What a row points at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The ".." row. Present in every directory below the root.
    Parent,
    Dir,
    Audio,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub kind: Kind,
    pub path: PathBuf,
    /// What the left column shows.
    pub label: String,
    /// What the right column shows, where the playlist puts a duration.
    pub detail: String,
}

/// The result of tapping a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activate {
    /// Moved into a directory, or back up to the parent.
    Navigated,
    /// A track to hand to the engine.
    Play(PathBuf),
    Nothing,
}

/// How deep a folder tree is followed.
///
/// Artist/Album/Disc is three; the limit only stops a symlink loop or a
/// pathological tree from walking forever while the user waits.
const MAX_DEPTH: u32 = 8;

/// Every track under `dir`, however deep, in the order the browser would show
/// them folder by folder.
///
/// This is what "play this folder" has to mean for a collection organised as
/// Artist/Album/track: choosing the artist should play the lot, not the
/// handful of loose files that happen to sit at the top.
pub fn audio_paths_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_audio(dir, 0, &mut out);
    out
}

/// Depth-first, tracks before subfolders, each sorted the case-insensitive
/// way the browser lists them - so an unshuffled queue plays an album in
/// order and the albums themselves come in a predictable one.
fn collect_audio(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        log::warn!("not descending past {MAX_DEPTH} levels at {}", dir.display());
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        // One unreadable folder in the middle of a tree should cost its own
        // tracks, not the whole queue.
        return;
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for item in read.flatten() {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if item.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            dirs.push((name.to_lowercase(), path));
        } else if rustamp_audio::is_supported_extension(&path) {
            files.push((name.to_lowercase(), path));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    out.extend(files.into_iter().map(|(_, p)| p));
    for (_, sub) in dirs {
        collect_audio(&sub, depth + 1, out);
    }
}

pub struct Browser {
    /// The highest directory the browser will go. Keeps a stray ".." from
    /// walking out of Music and into the rest of the filesystem, most of
    /// which is unreadable anyway.
    root: PathBuf,
    cwd: PathBuf,
    entries: Vec<Entry>,
    pub selected: Option<usize>,
    pub scroll: usize,
    /// Set when the directory could not be read, so the UI can say why
    /// instead of showing an empty list that looks like an empty folder.
    pub error: Option<String>,
}

impl Browser {
    pub fn new(root: impl Into<PathBuf>) -> Browser {
        let root = root.into();
        Browser::at(root.clone(), root)
    }

    /// Open `dir`, with `root` as the boundary.
    ///
    /// The on-screen browser walks down from the root a directory at a time,
    /// but Android Auto jumps straight to whatever media id the car asks for,
    /// so that id has to be checked rather than trusted: anything outside
    /// Music lands on the root instead.
    pub fn at(root: impl Into<PathBuf>, dir: impl Into<PathBuf>) -> Browser {
        let root = root.into();
        let dir = dir.into();
        let cwd = if dir.starts_with(&root) { dir } else { root.clone() };
        let mut b = Browser {
            root,
            cwd,
            entries: Vec::new(),
            selected: None,
            scroll: 0,
            error: None,
        };
        b.refresh();
        b
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The title bar text: the path relative to the root, so a deep folder
    /// does not push the useful part off the end of a 275-pixel window.
    pub fn title(&self) -> String {
        match self.cwd.strip_prefix(&self.root) {
            Ok(rel) if rel.as_os_str().is_empty() => "Music".to_string(),
            Ok(rel) => format!("Music/{}", rel.display()),
            Err(_) => self.cwd.display().to_string(),
        }
    }

    /// Re-read the current directory.
    pub fn refresh(&mut self) {
        self.entries.clear();
        self.error = None;
        self.selected = None;
        self.scroll = 0;

        if self.cwd != self.root {
            if let Some(parent) = self.cwd.parent() {
                self.entries.push(Entry {
                    kind: Kind::Parent,
                    path: parent.to_path_buf(),
                    label: "..".into(),
                    detail: "UP".into(),
                });
            }
        }

        let read = match std::fs::read_dir(&self.cwd) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(format!("{}: {e}", self.cwd.display()));
                return;
            }
        };

        let mut dirs: Vec<Entry> = Vec::new();
        let mut files: Vec<Entry> = Vec::new();
        for item in read.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            // Dot files are noise in a music folder, and on Android the
            // media scanner leaves several behind.
            if name.starts_with('.') {
                continue;
            }
            let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                dirs.push(Entry { kind: Kind::Dir, path, label: name, detail: "<DIR>".into() });
            } else if rustamp_audio::is_supported_extension(&path) {
                // Showing the format rather than a duration keeps opening a
                // folder instant: a duration would mean reading tags out of
                // every file before the first row could be drawn.
                let detail = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_default();
                files.push(Entry { kind: Kind::Audio, path, label: name, detail });
            }
        }

        let by_name = |a: &Entry, b: &Entry| {
            a.label.to_lowercase().cmp(&b.label.to_lowercase()).then(a.label.cmp(&b.label))
        };
        dirs.sort_by(by_name);
        files.sort_by(by_name);
        self.entries.extend(dirs);
        self.entries.extend(files);
    }

    /// Tap a row.
    pub fn activate(&mut self, index: usize) -> Activate {
        let Some(entry) = self.entries.get(index).cloned() else {
            return Activate::Nothing;
        };
        match entry.kind {
            Kind::Parent | Kind::Dir => {
                // Never above the root, whatever the path says.
                if entry.path.starts_with(&self.root) {
                    self.cwd = entry.path;
                    self.refresh();
                    Activate::Navigated
                } else {
                    Activate::Nothing
                }
            }
            Kind::Audio => {
                self.selected = Some(index);
                Activate::Play(entry.path)
            }
        }
    }

    /// Every playable track in this directory, in the order shown, so playing
    /// one can queue the rest.
    pub fn audio_paths(&self) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| e.kind == Kind::Audio)
            .map(|e| e.path.clone())
            .collect()
    }

    /// Scroll by whole rows, clamped so the list cannot be scrolled past its
    /// end or above its start.
    pub fn scroll_by(&mut self, rows: i32, visible: usize) {
        let max = self.entries.len().saturating_sub(visible);
        let next = self.scroll as i32 + rows;
        self.scroll = next.clamp(0, max as i32) as usize;
    }

    /// Rows for `draw::playlist_window`, with `playing` marked.
    pub fn rows(&self, playing: Option<&Path>) -> Vec<PlaylistRow> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, e)| PlaylistRow {
                title: e.label.clone(),
                duration: e.detail.clone(),
                selected: self.selected == Some(i),
                playing: e.kind == Kind::Audio && playing == Some(e.path.as_path()),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a small music tree in a temp directory.
    fn fixture(tag: &str) -> PathBuf {
        let root = std::env::temp_dir()
            .join(format!("rustamp-browser-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Zebra Album")).unwrap();
        std::fs::create_dir_all(root.join("alpha album")).unwrap();
        std::fs::write(root.join("b-track.mp3"), b"not really an mp3").unwrap();
        std::fs::write(root.join("A-track.FLAC"), b"not really a flac").unwrap();
        std::fs::write(root.join("notes.txt"), b"not audio").unwrap();
        std::fs::write(root.join(".hidden.mp3"), b"dot file").unwrap();
        std::fs::write(root.join("Zebra Album").join("deep.ogg"), b"x").unwrap();
        root
    }

    #[test]
    fn playing_a_folder_reaches_every_track_below_it() {
        let root = fixture("recursive");
        // Two levels down, which is where an Artist/Album/Disc layout puts
        // the actual files.
        let deep = root.join("alpha album").join("Disc 2");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("02 second.mp3"), b"x").unwrap();
        std::fs::write(deep.join("01 first.mp3"), b"x").unwrap();

        let found = audio_paths_under(&root);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                // This folder's own tracks first, then the subfolders in
                // order, each with its tracks in order.
                "A-track.FLAC",
                "b-track.mp3",
                "01 first.mp3",
                "02 second.mp3",
                "deep.ogg",
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_recursive_walk_skips_what_the_listing_skips() {
        let root = fixture("recursive-filters");
        let found = audio_paths_under(&root);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n == "notes.txt"), "{names:?}");
        assert!(!names.iter().any(|n| n == ".hidden.mp3"), "{names:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_with_no_music_under_it_queues_nothing() {
        let root = std::env::temp_dir()
            .join(format!("rustamp-browser-{}-empty", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("artwork")).unwrap();
        std::fs::write(root.join("artwork").join("cover.jpg"), b"x").unwrap();
        assert!(audio_paths_under(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn directories_sort_before_tracks_and_both_sort_case_insensitively() {
        let root = fixture("sort");
        let b = Browser::new(&root);
        let labels: Vec<&str> = b.entries().iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["alpha album", "Zebra Album", "A-track.FLAC", "b-track.mp3"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unplayable_and_hidden_files_are_left_out() {
        let root = fixture("filter");
        let b = Browser::new(&root);
        let labels: Vec<&str> = b.entries().iter().map(|e| e.label.as_str()).collect();
        assert!(!labels.contains(&"notes.txt"), "a text file is not a track");
        assert!(!labels.contains(&".hidden.mp3"), "dot files are noise");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_root_has_no_parent_row_but_a_subdirectory_does() {
        let root = fixture("parent");
        let mut b = Browser::new(&root);
        assert!(
            b.entries().iter().all(|e| e.kind != Kind::Parent),
            "the root must not offer a way out of Music"
        );

        let zebra = b.entries().iter().position(|e| e.label == "Zebra Album").unwrap();
        assert_eq!(b.activate(zebra), Activate::Navigated);
        assert_eq!(b.entries()[0].kind, Kind::Parent);
        assert_eq!(b.entries()[0].label, "..");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn going_up_from_a_subdirectory_returns_to_the_root() {
        let root = fixture("up");
        let mut b = Browser::new(&root);
        let zebra = b.entries().iter().position(|e| e.label == "Zebra Album").unwrap();
        b.activate(zebra);
        assert_eq!(b.cwd(), root.join("Zebra Album"));
        assert_eq!(b.activate(0), Activate::Navigated);
        assert_eq!(b.cwd(), root, "'..' should land back on the root");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tapping_a_track_asks_for_it_to_play() {
        let root = fixture("play");
        let mut b = Browser::new(&root);
        let i = b.entries().iter().position(|e| e.label == "b-track.mp3").unwrap();
        assert_eq!(b.activate(i), Activate::Play(root.join("b-track.mp3")));
        assert_eq!(b.selected, Some(i));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_title_is_relative_to_the_music_root() {
        let root = fixture("title");
        let mut b = Browser::new(&root);
        assert_eq!(b.title(), "Music");
        let zebra = b.entries().iter().position(|e| e.label == "Zebra Album").unwrap();
        b.activate(zebra);
        assert_eq!(b.title(), "Music/Zebra Album");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_directory_reports_instead_of_looking_empty() {
        // The case that matters on Android: Music exists in the path sense
        // but the permission has not been granted, so read_dir fails.
        let missing = std::env::temp_dir().join("rustamp-browser-does-not-exist-at-all");
        let _ = std::fs::remove_dir_all(&missing);
        let b = Browser::new(&missing);
        assert!(b.entries().is_empty());
        assert!(b.error.is_some(), "a failed read must be reported, not shown as empty");
    }

    #[test]
    fn opening_a_directory_outside_the_root_falls_back_to_it() {
        // The car supplies the media id, so it cannot be trusted to stay
        // inside Music.
        let root = fixture("escape");
        let b = Browser::at(&root, std::env::temp_dir());
        assert_eq!(b.cwd(), root, "a path outside Music must land on the root");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn opening_a_subdirectory_directly_works() {
        let root = fixture("direct");
        let b = Browser::at(&root, root.join("Zebra Album"));
        assert_eq!(b.cwd(), root.join("Zebra Album"));
        let labels: Vec<&str> = b.entries().iter().map(|e| e.label.as_str()).collect();
        assert!(labels.contains(&"deep.ogg"), "got {labels:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scrolling_clamps_at_both_ends() {
        let root = fixture("scroll");
        let mut b = Browser::new(&root);
        // 4 entries, 2 visible: the furthest down the list can go is 2.
        b.scroll_by(99, 2);
        assert_eq!(b.scroll, 2);
        b.scroll_by(-99, 2);
        assert_eq!(b.scroll, 0);
        // A list shorter than the window never scrolls at all.
        b.scroll_by(99, 100);
        assert_eq!(b.scroll, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rows_mark_the_track_that_is_playing() {
        let root = fixture("rows");
        let b = Browser::new(&root);
        let track = root.join("b-track.mp3");
        let rows = b.rows(Some(&track));
        let playing: Vec<&str> =
            rows.iter().filter(|r| r.playing).map(|r| r.title.as_str()).collect();
        assert_eq!(playing, ["b-track.mp3"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
