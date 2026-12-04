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
    /// A saved collection - an M3U next to the music rather than a track.
    /// Tapping it plays the whole list.
    Collection,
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
    /// A playlist file to play. The path, not a name: a `.m3u` anywhere in
    /// the library is a row, and only the ones in `Playlists` could be found
    /// by name.
    PlayCollection(PathBuf),
    Nothing,
}

// ------------------------------------------------------- the car's media ids
//
// Android Auto names everything by a media id of our own choosing, and the
// ids are mostly plain paths. A path is always absolute, so anything that is
// not - anything with this prefix - is a command rather than a place.

/// The browsable row that carries the library-wide commands.
///
/// It exists because Android Auto will not show a *playable* child of the
/// root: it turns the root's children into tabs and drops the ones that are
/// not browsable, so "shuffle my whole library" had nowhere to live and was
/// unreachable from the car. One browsable row with the commands inside it
/// survives that, and reads better anyway than a loose button among the
/// artists.
pub const ALL_MUSIC_ID: &str = "rustamp:all";

/// "Play everything under this folder, in order."
const PLAY_PREFIX: &str = "rustamp:play:";

/// "Play everything under this folder, shuffled."
const SHUFFLE_PREFIX: &str = "rustamp:shuffle:";

/// The browsable row that lists the collections.
///
/// A sibling of [`ALL_MUSIC_ID`] at the root, so Android Auto turns it into
/// a tab, for the same reason: a playable child of the root is thrown away.
pub const LISTS_ID: &str = "rustamp:lists";

/// One collection's own row, holding what can be done with it.
const LIST_PREFIX: &str = "rustamp:list:";

/// "Play this collection."
const PLAY_LIST_PREFIX: &str = "rustamp:playlist:";

/// "Add tracks to this collection from now on."
const COLLECT_PREFIX: &str = "rustamp:collect:";

/// "Play this collection, starting at the track at this index."
///
/// `rustamp:listat:<name>/<index>`. The name cannot contain a `/` - the
/// sanitiser turns one into a `-` before it ever becomes a filename - so the
/// last `/` always separates the two.
const LIST_AT_PREFIX: &str = "rustamp:listat:";

/// What a media id from the car means.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Chosen {
    /// The virtual folder of library-wide commands.
    AllMusic,
    /// A real folder: its children when browsing, everything under it when
    /// playing.
    Folder { dir: PathBuf, shuffle: bool },
    /// One track.
    Track(PathBuf),
    /// The virtual folder listing the collections.
    Lists,
    /// One collection's virtual folder, holding what can be done with it.
    List(String),
    /// Play a collection, in its saved order.
    PlayList(String),
    /// Play a collection from the track at this index, so tapping a song in
    /// the car's listing plays the list from there rather than that one song
    /// on its own.
    PlayListAt(String, usize),
    /// Make a collection the one tracks are added to.
    CollectInto(String),
    /// An id that points outside the music root, or one we did not write.
    /// The service is exported, so this is not a theoretical case.
    Nothing,
}

/// Read a media id.
///
/// `root` is the boundary: the car supplies the id, so a path that leads out
/// of Music is refused rather than followed.
pub fn parse_media_id(root: &Path, id: &str) -> Chosen {
    // The root of the tree, which the car asks for as an empty id.
    if id.is_empty() {
        return Chosen::Folder {
            dir: root.to_path_buf(),
            shuffle: false,
        };
    }
    if id == ALL_MUSIC_ID {
        return Chosen::AllMusic;
    }
    if id == LISTS_ID {
        return Chosen::Lists;
    }
    if let Some(rest) = id.strip_prefix(LIST_AT_PREFIX) {
        // The last `/`, because the index is what comes after it and a name
        // cannot contain one.
        return match rest.rsplit_once('/') {
            Some((name, index)) => match index.parse::<usize>() {
                Ok(index) => Chosen::PlayListAt(rustamp_library::collection::sanitize(name), index),
                Err(_) => Chosen::Nothing,
            },
            None => Chosen::Nothing,
        };
    }
    // A collection is named, not pathed, so there is no root to check it
    // against - but the name still becomes a filename, and the car is not
    // the only thing that can call this. Sanitising here is what stops an
    // id of `rustamp:collect:../../etc/passwd` from meaning anything.
    for (prefix, make) in [
        (LIST_PREFIX, Chosen::List as fn(String) -> Chosen),
        (PLAY_LIST_PREFIX, Chosen::PlayList),
        (COLLECT_PREFIX, Chosen::CollectInto),
    ] {
        if let Some(rest) = id.strip_prefix(prefix) {
            let name = rustamp_library::collection::sanitize(rest);
            return make(name);
        }
    }
    for (prefix, shuffle) in [(SHUFFLE_PREFIX, true), (PLAY_PREFIX, false)] {
        if let Some(rest) = id.strip_prefix(prefix) {
            let dir = PathBuf::from(rest);
            return if dir.starts_with(root) {
                Chosen::Folder { dir, shuffle }
            } else {
                log::warn!("refusing a play-all of {rest}: outside {}", root.display());
                Chosen::Nothing
            };
        }
    }
    let path = PathBuf::from(id);
    if !path.starts_with(root) {
        log::warn!("refusing {id}: outside {}", root.display());
        return Chosen::Nothing;
    }
    if path.is_dir() {
        Chosen::Folder {
            dir: path,
            shuffle: false,
        }
    } else {
        Chosen::Track(path)
    }
}

/// The children of a media id, one line each, for the car.
///
/// The format is `"B|id|title"` for something to browse into and `"P|id|title"`
/// for something to play - a flat encoding because it crosses JNI, where one
/// string array is far less to get wrong than a parcelable.
pub fn browse_lines(root: &Path, id: &str) -> Vec<String> {
    match parse_media_id(root, id) {
        Chosen::AllMusic => {
            let root = root.to_string_lossy().into_owned();
            if root.contains('|') {
                log::warn!("the music root contains a '|'; no play-all rows");
                return Vec::new();
            }
            vec![
                // Shuffle first: it is the one most wanted from a car, and
                // the first row is the easiest to hit while driving.
                format!("P|{SHUFFLE_PREFIX}{root}|Shuffle all music"),
                format!("P|{PLAY_PREFIX}{root}|Play all music"),
            ]
        }
        Chosen::Folder { dir, .. } => folder_lines(root, &dir),
        Chosen::Lists => lists_lines(root),
        Chosen::List(name) => list_lines(root, &name),
        // Commands and tracks have no children, and nothing should ask.
        Chosen::Track(_)
        | Chosen::PlayList(_)
        | Chosen::PlayListAt(..)
        | Chosen::CollectInto(_)
        | Chosen::Nothing => Vec::new(),
    }
}

/// One collection: what can be done with it, then what is in it.
///
/// The songs are listed because a playlist you cannot see the contents of is
/// hard to trust - you have added to it blind from the car, and the only way
/// to know what landed there was to play it. Tapping one plays the list from
/// that song rather than the song alone, which is what picking a track out
/// of a list means everywhere else.
fn list_lines(root: &Path, name: &str) -> Vec<String> {
    if name.contains('|') {
        return Vec::new();
    }
    let mut lines = vec![
        format!("P|{PLAY_LIST_PREFIX}{name}|Play {name}"),
        format!("P|{COLLECT_PREFIX}{name}|Add tracks to {name}"),
    ];
    let dir = rustamp_library::collection::dir_in(root);
    let list = match rustamp_library::collection::load(&dir, name) {
        Ok(list) => list,
        Err(e) => {
            log::warn!("could not read the collection {name}: {e}");
            return lines;
        }
    };
    lines.extend(list.tracks.iter().enumerate().map(|(i, track)| {
        // The title comes out of the playlist file, so it is whatever was
        // written there - a `|` in it would split the row into the wrong
        // pieces. Only the display half can carry one; the id is ours.
        let title = track.display_title().replace('|', "-");
        format!("P|{LIST_AT_PREFIX}{name}/{i}|{title}")
    }));
    lines
}

/// The collections, one browsable row each.
///
/// Browsable rather than playable so that each can offer both of the things
/// you might want: play it, or start filling it. A head unit given a row
/// that is both decides for itself what a tap means.
fn lists_lines(root: &Path) -> Vec<String> {
    let dir = rustamp_library::collection::dir_in(root);
    let names = rustamp_library::collection::names(&dir);
    if names.is_empty() {
        // Not an empty list: the car would say "no items" and leave no way
        // to start one, which is exactly what a driver wants to do.
        return vec![format!(
            "P|{COLLECT_PREFIX}{DEFAULT_LIST}|Start a {DEFAULT_LIST} list"
        )];
    }
    names
        .into_iter()
        .filter(|name| {
            if name.contains('|') {
                log::warn!("skipping the collection {name}: a '|' would break the encoding");
                return false;
            }
            true
        })
        .map(|name| format!("B|{LIST_PREFIX}{name}|{name}"))
        .collect()
}

/// The collection offered when there are none yet. Must match the player's
/// own default, or the car would offer to start one and then fill another.
const DEFAULT_LIST: &str = "Favourites";

/// One folder's rows: what to do with the folder itself, then what is in it.
fn folder_lines(root: &Path, dir: &Path) -> Vec<String> {
    let browser = Browser::at(root, dir);
    if let Some(err) = &browser.error {
        log::warn!("browse: {err}");
    }
    let mut lines = Vec::new();

    // Explicit rows rather than marking the folder itself playable: a head
    // unit given an item that is both browsable and playable decides for
    // itself what a tap means, and an old one may well decide to play when
    // you wanted to look inside. A row that says what it does cannot be
    // misread.
    let cwd = browser.cwd().to_string_lossy().into_owned();
    if browser.cwd() == root {
        lines.push(format!("B|{ALL_MUSIC_ID}|All music"));
        lines.push(format!("B|{LISTS_ID}|Playlists"));
    } else if cwd.contains('|') {
        log::warn!("skipping the play-all rows for {cwd}: a '|' would break the encoding");
    } else {
        lines.push(format!("P|{PLAY_PREFIX}{cwd}|Play all"));
        lines.push(format!("P|{SHUFFLE_PREFIX}{cwd}|Shuffle all"));
    }

    lines.extend(
        browser
            .entries()
            .iter()
            // The car draws its own "up", so a ".." row would be a second one.
            .filter(|e| e.kind != Kind::Parent)
            // A collection reaches the car through its own tab, where it can
            // offer both playing and collecting. The folder they live in
            // would be a second way in that holds no music at all, and the
            // files in it are not something to browse past on the road.
            .filter(|e| {
                !(e.kind == Kind::Collection
                    || (e.kind == Kind::Dir
                        && browser.cwd() == root
                        && e.label == rustamp_library::collection::DIR_NAME))
            })
            .filter_map(|e| {
                let path = e.path.to_string_lossy();
                // The encoding is pipe-separated and the path has to survive
                // it intact. A pipe is legal in an Android filename but
                // vanishingly rare in a music folder, so such an entry is
                // skipped rather than silently mis-split into another path.
                if path.contains('|') {
                    log::warn!("skipping {path}: a '|' would break the browse encoding");
                    return None;
                }
                let browsable = e.kind == Kind::Dir;
                // The file stem reads better in a car than "01 Track.m4a",
                // and costs nothing - a real title would mean opening every
                // file to read its tags before the list could be shown.
                let title = if browsable {
                    e.label.clone()
                } else {
                    e.path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| e.label.clone())
                };
                Some(format!(
                    "{}|{}|{}",
                    if browsable { "B" } else { "P" },
                    path,
                    title
                ))
            }),
    );

    lines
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

/// Something to play *now*, found without walking the whole tree.
///
/// A full walk of a real library is thousands of files and takes the better
/// part of a minute on a phone, which is a long time to stand in a car park
/// after pressing "shuffle all music". This descends a single branch instead
/// and returns the first folder that has anything in it, so playback can
/// start in a moment and the full queue can replace this when the walk lands.
///
/// `pick` chooses the branch: `None` takes the first subfolder at each step,
/// which makes the result **the beginning of what [`audio_paths_under`] would
/// return** - so the track playing keeps its place when the long list arrives.
/// `Some(seed)` starts from a seeded subfolder instead, because a shuffle that
/// always opened with the same album would not look like one.
pub fn first_tracks_under(dir: &Path, pick: Option<usize>) -> Vec<PathBuf> {
    first_tracks(dir, pick, 0)
}

fn first_tracks(dir: &Path, pick: Option<usize>, depth: u32) -> Vec<PathBuf> {
    if depth > MAX_DEPTH {
        return Vec::new();
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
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
    // This folder's own tracks come first in a full walk, so they come first
    // here too.
    if !files.is_empty() {
        files.sort_by(|a, b| a.0.cmp(&b.0));
        return files.into_iter().map(|(_, p)| p).collect();
    }
    if dirs.is_empty() {
        return Vec::new();
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    let start = pick.map_or(0, |seed| seed % dirs.len());
    // A folder of artwork and nothing else is passed over, exactly as the
    // full walk passes over it.
    for step in 0..dirs.len() {
        let (_, sub) = &dirs[(start + step) % dirs.len()];
        let found = first_tracks(sub, pick, depth + 1);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Depth-first, tracks before subfolders, each sorted the case-insensitive
/// way the browser lists them - so an unshuffled queue plays an album in
/// order and the albums themselves come in a predictable one.
fn collect_audio(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        log::warn!(
            "not descending past {MAX_DEPTH} levels at {}",
            dir.display()
        );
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
        let cwd = if dir.starts_with(&root) {
            dir
        } else {
            root.clone()
        };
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
                dirs.push(Entry {
                    kind: Kind::Dir,
                    path,
                    label: name,
                    detail: "<DIR>".into(),
                });
            } else if rustamp_audio::is_supported_extension(&path) {
                // Showing the format rather than a duration keeps opening a
                // folder instant: a duration would mean reading tags out of
                // every file before the first row could be drawn.
                let detail = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_default();
                files.push(Entry {
                    kind: Kind::Audio,
                    path,
                    label: name,
                    detail,
                });
            } else if rustamp_library::is_playlist_path(&path) {
                // Collections live in a folder of their own, so this only
                // shows up where someone went looking for them - but a
                // playlist dropped anywhere in the library works the same.
                files.push(Entry {
                    kind: Kind::Collection,
                    path,
                    label: name,
                    detail: "LIST".into(),
                });
            }
        }

        let by_name = |a: &Entry, b: &Entry| {
            a.label
                .to_lowercase()
                .cmp(&b.label.to_lowercase())
                .then(a.label.cmp(&b.label))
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
            Kind::Collection => {
                self.selected = Some(index);
                Activate::PlayCollection(entry.path)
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
        let root =
            std::env::temp_dir().join(format!("rustamp-browser-{}-{tag}", std::process::id()));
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
    fn the_quick_start_list_is_the_beginning_of_the_full_walk() {
        // What makes the staged queue safe to replace later: the track that
        // started playing is in the same place in the long list, so Next
        // carries on rather than jumping.
        let root = fixture("quick-prefix");
        let deep = root.join("alpha album").join("Disc 2");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("01 first.mp3"), b"x").unwrap();

        let full = audio_paths_under(&root);
        let quick = first_tracks_under(&root, None);
        assert!(!quick.is_empty());
        assert_eq!(
            quick,
            full[..quick.len()],
            "the short list must be a prefix"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_quick_start_descends_past_folders_with_no_music_in_them() {
        // A library of artist folders has nothing loose at the top, so the
        // probe has to go down a level - and step over an artwork-only
        // folder on the way, exactly as the full walk does.
        let root =
            std::env::temp_dir().join(format!("rustamp-browser-{}-quick-deep", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("aa artwork")).unwrap();
        std::fs::write(root.join("aa artwork").join("cover.jpg"), b"x").unwrap();
        std::fs::create_dir_all(root.join("bb artist").join("album")).unwrap();
        std::fs::write(root.join("bb artist").join("album").join("01.mp3"), b"x").unwrap();

        let quick = first_tracks_under(&root, None);
        assert_eq!(quick, [root.join("bb artist").join("album").join("01.mp3")]);
        assert_eq!(
            quick,
            audio_paths_under(&root),
            "still the start of the walk"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_seeded_quick_start_can_open_on_a_different_folder() {
        // Shuffle should not always begin with the same album.
        let root =
            std::env::temp_dir().join(format!("rustamp-browser-{}-quick-seed", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["a artist", "b artist", "c artist"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("track.mp3"), b"x").unwrap();
        }
        let picked: Vec<PathBuf> = (0..3)
            .map(|seed| first_tracks_under(&root, Some(seed))[0].clone())
            .collect();
        // One per folder, each a real track.
        let mut folders: Vec<&Path> = picked.iter().map(|p| p.parent().unwrap()).collect();
        folders.sort();
        folders.dedup();
        assert_eq!(
            folders.len(),
            3,
            "a seed should reach every folder: {picked:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_quick_start_on_an_empty_library_finds_nothing() {
        let root = std::env::temp_dir().join(format!(
            "rustamp-browser-{}-quick-empty",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("artwork")).unwrap();
        std::fs::write(root.join("artwork").join("cover.jpg"), b"x").unwrap();
        assert!(first_tracks_under(&root, None).is_empty());
        assert!(first_tracks_under(&root, Some(7)).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_with_no_music_under_it_queues_nothing() {
        let root =
            std::env::temp_dir().join(format!("rustamp-browser-{}-empty", std::process::id()));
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
        assert_eq!(
            labels,
            ["alpha album", "Zebra Album", "A-track.FLAC", "b-track.mp3"]
        );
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

        let zebra = b
            .entries()
            .iter()
            .position(|e| e.label == "Zebra Album")
            .unwrap();
        assert_eq!(b.activate(zebra), Activate::Navigated);
        assert_eq!(b.entries()[0].kind, Kind::Parent);
        assert_eq!(b.entries()[0].label, "..");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn going_up_from_a_subdirectory_returns_to_the_root() {
        let root = fixture("up");
        let mut b = Browser::new(&root);
        let zebra = b
            .entries()
            .iter()
            .position(|e| e.label == "Zebra Album")
            .unwrap();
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
        let i = b
            .entries()
            .iter()
            .position(|e| e.label == "b-track.mp3")
            .unwrap();
        assert_eq!(b.activate(i), Activate::Play(root.join("b-track.mp3")));
        assert_eq!(b.selected, Some(i));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_title_is_relative_to_the_music_root() {
        let root = fixture("title");
        let mut b = Browser::new(&root);
        assert_eq!(b.title(), "Music");
        let zebra = b
            .entries()
            .iter()
            .position(|e| e.label == "Zebra Album")
            .unwrap();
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
        assert!(
            b.error.is_some(),
            "a failed read must be reported, not shown as empty"
        );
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
    fn the_root_offers_a_browsable_way_to_the_library_wide_commands() {
        // The point of the indirection: Android Auto drops playable children
        // of the root, so "shuffle everything" has to sit behind a row the
        // car will actually draw.
        let root = fixture("root-rows");
        let lines = browse_lines(&root, "");
        assert_eq!(lines[0], format!("B|{ALL_MUSIC_ID}|All music"));
        assert!(
            !lines.iter().skip(1).any(|l| l.starts_with("P|rustamp:")),
            "no loose command rows at the root: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_root_offers_the_collections_as_a_tab_of_their_own() {
        let root = fixture("lists-tab");
        let lines = browse_lines(&root, "");
        assert_eq!(lines[1], format!("B|{LISTS_ID}|Playlists"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_folder_the_collections_live_in_is_not_a_second_way_in() {
        // It holds no music, so browsing into it from the root would be a
        // dead end sitting next to the tab that actually works.
        let root = fixture("lists-folder");
        let dir = rustamp_library::collection::dir_in(&root);
        let track = rustamp_library::Track::from_path(root.join("b-track.mp3"));
        rustamp_library::collection::add(&dir, "Road trip", &track).unwrap();

        let lines = browse_lines(&root, "");
        assert!(
            !lines
                .iter()
                .any(|l| l.ends_with("|Playlists") && l.starts_with("B|/")),
            "the real folder should not be listed as well: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l == &format!("B|{LISTS_ID}|Playlists")),
            "the tab itself must still be there: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn each_collection_offers_both_playing_it_and_filling_it() {
        let root = fixture("lists-rows");
        let dir = rustamp_library::collection::dir_in(&root);
        let track = rustamp_library::Track::from_path(root.join("b-track.mp3"));
        rustamp_library::collection::add(&dir, "Road trip", &track).unwrap();

        assert_eq!(
            browse_lines(&root, LISTS_ID),
            [format!("B|{LIST_PREFIX}Road trip|Road trip")]
        );
        assert_eq!(
            browse_lines(&root, &format!("{LIST_PREFIX}Road trip")),
            [
                format!("P|{PLAY_LIST_PREFIX}Road trip|Play Road trip"),
                format!("P|{COLLECT_PREFIX}Road trip|Add tracks to Road trip"),
                // What is actually in it, which is the only way to know
                // what the car's add button has been putting there.
                format!("P|{LIST_AT_PREFIX}Road trip/0|b-track"),
            ]
        );
        assert_eq!(
            parse_media_id(&root, &format!("{LIST_AT_PREFIX}Road trip/0")),
            Chosen::PlayListAt("Road trip".into(), 0),
            "tapping a song plays the list from there, not the song alone"
        );
        assert_eq!(
            parse_media_id(&root, &format!("{PLAY_LIST_PREFIX}Road trip")),
            Chosen::PlayList("Road trip".into())
        );
        assert_eq!(
            parse_media_id(&root, &format!("{COLLECT_PREFIX}Road trip")),
            Chosen::CollectInto("Road trip".into())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn with_no_collections_the_car_is_offered_a_way_to_start_one() {
        // An empty browsable node reads as "No items" in the car, which
        // would leave a driver who wants to keep a track with nowhere to go.
        let root = fixture("lists-empty");
        assert_eq!(
            browse_lines(&root, LISTS_ID),
            [format!(
                "P|{COLLECT_PREFIX}Favourites|Start a Favourites list"
            )]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_song_row_in_a_collection_carries_a_usable_index() {
        let root = fixture("lists-index");
        let dir = rustamp_library::collection::dir_in(&root);
        for name in ["b-track.mp3", "Zebra Album/deep.ogg"] {
            let track = rustamp_library::Track::from_path(root.join(name));
            rustamp_library::collection::add(&dir, "Mix", &track).unwrap();
        }

        let lines = browse_lines(&root, &format!("{LIST_PREFIX}Mix"));
        assert_eq!(lines.len(), 4, "two commands and two songs: {lines:?}");
        assert_eq!(lines[3], format!("P|{LIST_AT_PREFIX}Mix/1|deep"));
        assert_eq!(
            parse_media_id(&root, &format!("{LIST_AT_PREFIX}Mix/1")),
            Chosen::PlayListAt("Mix".into(), 1)
        );
        // A name with a `/` in it never reaches a filename, so splitting on
        // the last one is safe - and nonsense is refused rather than played.
        assert_eq!(
            parse_media_id(&root, &format!("{LIST_AT_PREFIX}Mix/not-a-number")),
            Chosen::Nothing
        );
        assert_eq!(
            parse_media_id(&root, &format!("{LIST_AT_PREFIX}Mix")),
            Chosen::Nothing
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_collection_name_from_the_car_cannot_climb_out_of_its_folder() {
        // The service is exported, so the name in a media id is no more
        // trustworthy than a path in one.
        let root = fixture("lists-escape");
        assert_eq!(
            parse_media_id(&root, "rustamp:collect:../../etc/passwd"),
            Chosen::CollectInto("..-..-etc-passwd".into()),
            "separators are flattened, so it stays one filename"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_playlist_file_is_a_row_that_plays_the_whole_list() {
        let root = fixture("list-row");
        let dir = rustamp_library::collection::dir_in(&root);
        let track = rustamp_library::Track::from_path(root.join("b-track.mp3"));
        rustamp_library::collection::add(&dir, "Road trip", &track).unwrap();

        let mut b = Browser::at(&root, &dir);
        let row = b
            .entries()
            .iter()
            .position(|e| e.kind == Kind::Collection)
            .expect("the collection should be listed");
        assert_eq!(b.entries()[row].detail, "LIST");
        assert_eq!(
            b.activate(row),
            Activate::PlayCollection(rustamp_library::collection::path_of(&dir, "Road trip")),
            "the path, so a playlist outside the Playlists folder plays too"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_all_music_row_holds_shuffle_and_play_for_the_whole_library() {
        let root = fixture("all-music");
        let lines = browse_lines(&root, ALL_MUSIC_ID);
        let r = root.display();
        assert_eq!(
            lines,
            [
                format!("P|rustamp:shuffle:{r}|Shuffle all music"),
                format!("P|rustamp:play:{r}|Play all music"),
            ]
        );
        // And they come back as commands against the library root, not as a
        // track to open.
        assert_eq!(
            parse_media_id(&root, &format!("rustamp:shuffle:{r}")),
            Chosen::Folder {
                dir: root.clone(),
                shuffle: true
            }
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_offers_play_all_and_shuffle_all_of_itself() {
        let root = fixture("folder-rows");
        let album = root.join("Zebra Album");
        let lines = browse_lines(&root, &album.to_string_lossy());
        let a = album.display();
        assert_eq!(lines[0], format!("P|rustamp:play:{a}|Play all"));
        assert_eq!(lines[1], format!("P|rustamp:shuffle:{a}|Shuffle all"));
        // Then its contents, by stem rather than filename.
        assert_eq!(
            lines[2],
            format!("P|{}|deep", album.join("deep.ogg").display())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_track_id_is_a_track_and_a_folder_id_is_a_folder() {
        let root = fixture("ids");
        let track = root.join("b-track.mp3");
        assert_eq!(
            parse_media_id(&root, &track.to_string_lossy()),
            Chosen::Track(track)
        );
        let album = root.join("Zebra Album");
        assert_eq!(
            parse_media_id(&root, &album.to_string_lossy()),
            Chosen::Folder {
                dir: album,
                shuffle: false
            }
        );
        assert_eq!(parse_media_id(&root, ALL_MUSIC_ID), Chosen::AllMusic);
        assert_eq!(
            parse_media_id(&root, ""),
            Chosen::Folder {
                dir: root.clone(),
                shuffle: false
            },
            "an empty id is how the car asks for the top of the tree"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_id_pointing_out_of_the_music_root_is_refused() {
        // The service is exported so the car can reach it, which means the
        // id cannot be trusted - a play-all of "/" would walk the device.
        let root = fixture("refuse");
        assert_eq!(parse_media_id(&root, "/etc/passwd"), Chosen::Nothing);
        assert_eq!(parse_media_id(&root, "rustamp:shuffle:/"), Chosen::Nothing);
        assert!(browse_lines(&root, "/data/data/com.example").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rows_mark_the_track_that_is_playing() {
        let root = fixture("rows");
        let b = Browser::new(&root);
        let track = root.join("b-track.mp3");
        let rows = b.rows(Some(&track));
        let playing: Vec<&str> = rows
            .iter()
            .filter(|r| r.playing)
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(playing, ["b-track.mp3"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
