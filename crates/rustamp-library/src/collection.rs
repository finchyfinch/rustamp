//! Named playlists you add tracks to one at a time, kept with the music.
//!
//! A [`Playlist`] is the list the player is working through now. A collection
//! is the other thing people mean by "playlist": a list with a name that
//! outlives the session, that you drop a track into when you like it without
//! disturbing what is playing.
//!
//! They are ordinary M3U8 files in a `Playlists` folder inside the music
//! library, written with paths relative to that folder. That is the whole
//! sharing mechanism: the library is already the thing that exists on both
//! the desktop and the phone, so a collection saved beside it travels with it
//! and resolves on either, and `../ACDC/Thunderstruck.mp3` means the same on
//! Windows and Android. Nothing here knows about a server, and MusicBee,
//! Winamp and everything else can read the files too.

use std::io;
use std::path::{Path, PathBuf};

use crate::playlist::Playlist;
use crate::track::Track;

/// The folder collections live in, inside the music library.
pub const DIR_NAME: &str = "Playlists";

/// M3U8 rather than M3U: the names in this library are not all ASCII, and
/// the `8` is what tells every other player the file is UTF-8.
pub const EXTENSION: &str = "m3u8";

/// Where collections live for a library rooted at `root`.
pub fn dir_in(root: &Path) -> PathBuf {
    root.join(DIR_NAME)
}

/// What [`add`] did, so the caller can say so.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Added {
    /// Appended to a collection that already existed.
    Appended,
    /// Appended, and the collection was created to hold it.
    Created,
    /// The track was already in the collection, which is left alone.
    AlreadyThere,
}

/// Turn whatever the user typed into something a filesystem will accept.
///
/// Both platforms have to agree, so this applies the stricter of the two
/// rules - Windows'. An empty or hopeless name becomes `Playlist` rather than
/// failing: the point is to save the track, not to argue about the name.
pub fn sanitize(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        match ch {
            // Windows forbids these outright; `/` would also make a path.
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => out.push('-'),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    // Windows drops trailing dots and spaces, so a name ending in one would
    // not round-trip: the file would come back under a different name.
    let out = out.trim_end_matches(['.', ' ']).trim().to_string();
    if out.is_empty() {
        "Playlist".to_string()
    } else {
        out
    }
}

/// The file the collection called `name` is kept in.
pub fn path_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{}.{EXTENSION}", sanitize(name)))
}

/// The collections in `dir`, by name, in the order a menu should list them.
///
/// Sorted without regard to case, because a list that puts `rock` after
/// `Zydeco` looks broken. A missing folder is simply an empty list - it is
/// made when something is first saved, not before.
pub fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("m3u8") || e.eq_ignore_ascii_case("m3u"))
                .unwrap_or(false)
        })
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by_key(|n| n.to_lowercase());
    names
}

/// Read a collection. A name with no file yet is an empty collection, not an
/// error: the car may ask for one before anything has been put in it.
pub fn load(dir: &Path, name: &str) -> io::Result<Playlist> {
    let path = path_of(dir, name);
    if !path.exists() {
        return Ok(Playlist::new(sanitize(name)));
    }
    Playlist::load(&path)
}

/// Create an empty collection, so a name can be chosen before there is
/// anything to put in it. Leaves an existing one alone.
pub fn create(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let path = path_of(dir, name);
    if path.exists() {
        return Ok(path);
    }
    std::fs::create_dir_all(dir)?;
    Playlist::new(sanitize(name)).save(&path)?;
    Ok(path)
}

/// Add `track` to the collection called `name`, creating it if need be.
///
/// Read-modify-write rather than an append, because the file is the only
/// copy: the phone and the desktop both edit it, and an append would have to
/// assume the last write ended in a newline. A track already in the
/// collection is not added twice - pressing the button again in the car is
/// far more likely to be a second press than a wish for a duplicate.
pub fn add(dir: &Path, name: &str, track: &Track) -> io::Result<Added> {
    let path = path_of(dir, name);
    let existed = path.exists();
    let mut list = if existed {
        Playlist::load(&path)?
    } else {
        Playlist::new(sanitize(name))
    };
    if list.tracks.iter().any(|t| same_file(&t.path, &track.path)) {
        return Ok(Added::AlreadyThere);
    }
    list.push(track.clone());
    std::fs::create_dir_all(dir)?;
    list.save(&path)?;
    Ok(if existed {
        Added::Appended
    } else {
        Added::Created
    })
}

/// Whether two paths name the same track.
///
/// Compared as text, after putting the separators the same way round: the
/// paths come from a directory walk on one machine and from a playlist file
/// written on another, and `canonicalize` would ask the filesystem about a
/// file that may not exist on this one.
fn same_file(a: &Path, b: &Path) -> bool {
    fn key(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "/").to_lowercase()
    }
    key(a) == key(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustamp-collection-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_name_with_awkward_characters_still_makes_a_file() {
        assert_eq!(sanitize("Road trip"), "Road trip");
        assert_eq!(sanitize(" AC/DC: live? "), "AC-DC- live-");
        assert_eq!(sanitize("trailing dots..."), "trailing dots");
        assert_eq!(sanitize("   "), "Playlist");
        assert_eq!(sanitize("\u{1}\u{2}"), "Playlist");
    }

    #[test]
    fn adding_creates_the_collection_and_says_so() {
        let root = temp();
        let dir = dir_in(&root);
        let track = Track::from_path(root.join("ACDC").join("Thunderstruck.mp3"));

        assert_eq!(add(&dir, "Road trip", &track).unwrap(), Added::Created);
        assert!(path_of(&dir, "Road trip").exists());
        assert_eq!(names(&dir), vec!["Road trip".to_string()]);

        let other = Track::from_path(root.join("Abba").join("SOS.mp3"));
        assert_eq!(add(&dir, "Road trip", &other).unwrap(), Added::Appended);
        assert_eq!(load(&dir, "Road trip").unwrap().len(), 2);
    }

    #[test]
    fn the_same_track_twice_is_not_added_twice() {
        let root = temp();
        let dir = dir_in(&root);
        let track = Track::from_path(root.join("ACDC").join("Thunderstruck.mp3"));

        assert_eq!(add(&dir, "Favourites", &track).unwrap(), Added::Created);
        assert_eq!(
            add(&dir, "Favourites", &track).unwrap(),
            Added::AlreadyThere
        );
        assert_eq!(load(&dir, "Favourites").unwrap().len(), 1);
    }

    #[test]
    fn a_collection_is_written_with_paths_relative_to_the_library() {
        let root = temp();
        let dir = dir_in(&root);
        let track = Track::from_path(root.join("ACDC").join("Thunderstruck.mp3"));
        add(&dir, "Road trip", &track).unwrap();

        let text = std::fs::read_to_string(path_of(&dir, "Road trip")).unwrap();
        assert!(
            text.contains("../ACDC/Thunderstruck.mp3"),
            "the entry should leave the Playlists folder and come back down, \
             so the same file reads correctly on a phone: {text}"
        );
        assert!(
            !text.contains(&root.to_string_lossy().replace('\\', "/").to_string()),
            "no absolute path should survive into the file: {text}"
        );
    }

    #[test]
    fn a_relative_collection_loads_back_to_the_same_tracks() {
        let root = temp();
        let dir = dir_in(&root);
        let track = Track::from_path(root.join("ACDC").join("Thunderstruck.mp3"));
        add(&dir, "Road trip", &track).unwrap();

        let back = load(&dir, "Road trip").unwrap();
        assert_eq!(back.len(), 1);
        assert!(
            same_file(&back.tracks[0].path, &track.path),
            "{:?} should resolve back to {:?}",
            back.tracks[0].path,
            track.path
        );
    }

    #[test]
    fn an_unknown_collection_reads_as_empty_rather_than_failing() {
        let dir = dir_in(&temp());
        assert_eq!(load(&dir, "nothing here").unwrap().len(), 0);
        assert!(names(&dir).is_empty());
    }

    #[test]
    fn creating_does_not_disturb_what_is_already_there() {
        let root = temp();
        let dir = dir_in(&root);
        let track = Track::from_path(root.join("Abba").join("SOS.mp3"));
        add(&dir, "Keep", &track).unwrap();
        create(&dir, "Keep").unwrap();
        assert_eq!(load(&dir, "Keep").unwrap().len(), 1);
    }
}
