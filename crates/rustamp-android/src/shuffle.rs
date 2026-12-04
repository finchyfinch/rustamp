//! A shuffled play order that is made once, kept, and walked straight
//! through.
//!
//! The first version shuffled in memory. Android reclaims the process after
//! every drive - `dumpsys activity exit-info` shows a LOW_MEMORY kill each
//! morning and evening - so every drive began with a brand new random order,
//! and two short drives a day sampled the library afresh each time. Over a
//! week the same songs came round far more often than a library of thousands
//! should allow.
//!
//! So the order is now a list of paths, written to the app's own data
//! directory the moment it is made, and read back on the next run. It is
//! only ever made when someone asks for shuffle; after that playback moves
//! through it in order and, at the end, starts again from the top of the
//! same list.
//!
//! Plain filesystem code with no Android in it, so it is tested on the
//! desktop.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The file inside the app's own data directory.
pub const FILE: &str = "shuffle.m3u8";

/// The line written once an order has been checked for repeated songs, so a
/// check cut short by the process being killed is done again next run, and
/// one that finished is not done on every drive.
const CHECKED: &str = "#RUSTAMP-CHECKED";

/// How far apart two takes can be and still count as the same recording.
///
/// A compilation's copy of a single often differs by a second or two of
/// silence at either end; a live or extended version differs by far more.
const SAME_LENGTH: Duration = Duration::from_secs(3);

/// A small splitmix64, seeded from the clock.
///
/// Shuffling a playlist does not need a cryptographic generator, and this
/// keeps the dependency tree as it is. Seeded from the whole nanosecond
/// count rather than only the sub-second part, so two shuffles made seconds
/// apart do not share a seed.
pub struct Rng(u64);

impl Rng {
    pub fn from_clock() -> Rng {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let local = 0u8;
        let addr = &local as *const u8 as u64;
        Rng(nanos ^ addr.rotate_left(29))
    }

    pub fn seeded(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n`, near enough: the modulo bias on a 64-bit draw
    /// against a list of thousands is far below anything audible.
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    /// Fisher-Yates, in place.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}

/// The same file listed twice - two overlapping folders added to the queue,
/// a playlist that names a track twice - is only kept the first time.
pub fn without_repeated_paths(tracks: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::with_capacity(tracks.len());
    tracks
        .into_iter()
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

/// Make a shuffled order of `tracks`.
///
/// `first`, when it is one of them, goes at the front: turning shuffle on
/// while a song plays, or tapping a song with shuffle on, should carry on
/// from that song rather than jump away from it.
pub fn make(tracks: Vec<PathBuf>, first: Option<&Path>, rng: &mut Rng) -> Vec<PathBuf> {
    let mut order = without_repeated_paths(tracks);
    rng.shuffle(&mut order);
    if let Some(first) = first {
        if let Some(i) = order.iter().position(|t| t == first) {
            let chosen = order.remove(i);
            order.insert(0, chosen);
        }
    }
    order
}

/// Fold `added` into the part of `order` that has not been played yet.
///
/// Adding an artist while a shuffle is under way should mix them in with
/// what is still to come, not tack them on after six thousand other songs.
/// Everything up to and including `cursor` stays where it is; the rest is
/// shuffled again together with the new tracks. Tracks already in the order
/// are not added twice.
pub fn merge_into_tail(
    order: &mut Vec<PathBuf>,
    cursor: Option<usize>,
    added: Vec<PathBuf>,
    rng: &mut Rng,
) -> usize {
    let present: HashSet<PathBuf> = order.iter().cloned().collect();
    let added: Vec<PathBuf> = without_repeated_paths(added)
        .into_iter()
        .filter(|t| !present.contains(t))
        .collect();
    let count = added.len();
    if count == 0 {
        return 0;
    }
    let keep = cursor.map_or(0, |c| (c + 1).min(order.len()));
    let mut tail = order.split_off(keep);
    tail.extend(added);
    rng.shuffle(&mut tail);
    order.extend(tail);
    count
}

/// What makes two files the same song: who and what, ignoring case,
/// punctuation and spacing.
///
/// Only for tracks that are tagged with both. Guessing from filenames would
/// throw away songs that merely share a name - every "Intro" in the
/// library - and a missed duplicate is a far smaller harm than a lost song.
pub fn song_key(track: &rustamp_library::Track) -> Option<(String, String)> {
    let artist = track.artist.as_deref().or(track.album_artist.as_deref())?;
    let title = track.title.as_deref()?;
    let (artist, title) = (normalise(artist), normalise(title));
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    Some((artist, title))
}

fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.extend(c.to_lowercase());
        } else {
            space = true;
        }
    }
    out
}

fn same_length(a: Option<Duration>, b: Option<Duration>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let gap = if a > b { a - b } else { b - a };
            gap <= SAME_LENGTH
        }
        // Without both lengths the tags are the only evidence there is.
        _ => true,
    }
}

/// The tracks in `order` that are another copy of a song earlier in it.
///
/// "Earlier" so the copy that stays is the one the shuffle already put
/// first, and `keep` - the song playing now - is never the one dropped. The
/// lengths must agree too, so a live take or an extended mix of a song is
/// not mistaken for the album version.
pub fn repeated_songs(
    order: &[PathBuf],
    tracks: &[rustamp_library::Track],
    keep: Option<&Path>,
) -> Vec<PathBuf> {
    use std::collections::HashMap;

    let by_path: HashMap<&Path, &rustamp_library::Track> =
        tracks.iter().map(|t| (t.path.as_path(), t)).collect();
    // Each song seen so far, with the lengths of the copies kept.
    let mut kept: HashMap<(String, String), Vec<Option<Duration>>> = HashMap::new();
    let mut drop = Vec::new();

    // The playing track is kept whatever its place, so it claims its song
    // before anything else is looked at.
    let keep_track = keep.and_then(|k| by_path.get(k).copied());
    if let Some(track) = keep_track {
        if let Some(key) = song_key(track) {
            kept.entry(key).or_default().push(track.duration);
        }
    }

    for path in order {
        if Some(path.as_path()) == keep {
            continue;
        }
        let Some(track) = by_path.get(path.as_path()) else {
            continue;
        };
        let Some(key) = song_key(track) else { continue };
        let lengths = kept.entry(key).or_default();
        if lengths.iter().any(|&l| same_length(l, track.duration)) {
            drop.push(path.clone());
        } else {
            lengths.push(track.duration);
        }
    }
    drop
}

/// Write the order down, atomically.
///
/// One path per line, which is all an M3U is: a file the desktop could open,
/// and readable by eye when someone wants to know what is coming up.
pub fn save(path: &Path, order: &[PathBuf], checked: bool) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = String::with_capacity(order.len() * 96);
    text.push_str("#EXTM3U\n");
    if checked {
        text.push_str(CHECKED);
        text.push('\n');
    }
    for track in order {
        text.push_str(&track.to_string_lossy());
        text.push('\n');
    }
    let temp = path.with_extension("m3u8.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, path)
}

/// Read a saved order back, or nothing when there is none, and whether it
/// had been checked for repeated songs.
///
/// Tracks are not checked against the disk here: six thousand stats on
/// emulated storage is time a car is waiting through, and a file that has
/// gone is simply stepped over when its turn comes.
pub fn load(path: &Path) -> (Vec<PathBuf>, bool) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (Vec::new(), false);
    };
    let checked = text.lines().any(|l| l.trim() == CHECKED);
    let order = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(PathBuf::from)
        .collect();
    (order, checked)
}

/// Forget the saved order, when shuffle is turned off.
pub fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not remove {}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustamp_library::Track;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn tagged(path: &str, artist: &str, title: &str, secs: u64) -> Track {
        let mut t = Track::from_path(Path::new(path));
        t.artist = Some(artist.into());
        t.title = Some(title.into());
        t.duration = Some(Duration::from_secs(secs));
        t
    }

    #[test]
    fn a_shuffle_holds_every_track_exactly_once() {
        let tracks: Vec<PathBuf> = (0..500)
            .map(|i| PathBuf::from(format!("{i}.mp3")))
            .collect();
        let order = make(tracks.clone(), None, &mut Rng::seeded(7));
        assert_eq!(order.len(), tracks.len());
        let set: HashSet<_> = order.iter().collect();
        assert_eq!(set.len(), tracks.len(), "no track twice");
        assert_ne!(order, tracks, "and it is actually shuffled");
    }

    #[test]
    fn the_same_file_listed_twice_is_played_once() {
        let order = make(paths(&["a", "b", "a", "c", "b"]), None, &mut Rng::seeded(1));
        assert_eq!(order.len(), 3);
    }

    #[test]
    fn the_chosen_track_goes_first() {
        let tracks: Vec<PathBuf> = (0..50).map(|i| PathBuf::from(format!("{i}"))).collect();
        let order = make(tracks, Some(Path::new("31")), &mut Rng::seeded(3));
        assert_eq!(order[0], PathBuf::from("31"));
        assert_eq!(order.len(), 50);
    }

    #[test]
    fn two_shuffles_moments_apart_differ() {
        let tracks: Vec<PathBuf> = (0..200).map(|i| PathBuf::from(format!("{i}"))).collect();
        let a = make(tracks.clone(), None, &mut Rng::seeded(100));
        let b = make(tracks, None, &mut Rng::seeded(101));
        assert_ne!(a, b);
    }

    #[test]
    fn an_order_survives_being_saved_and_read_back() {
        let dir = std::env::temp_dir().join(format!("rustamp-shuffle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(FILE);
        let order = paths(&["/sdcard/Music/A/01 One.mp3", "/sdcard/Music/B/Two, #2.flac"]);
        save(&file, &order, false).unwrap();
        assert_eq!(load(&file), (order.clone(), false));
        save(&file, &order, true).unwrap();
        assert_eq!(load(&file), (order, true), "the check is remembered");
        assert!(!file.with_extension("m3u8.tmp").exists());
        remove(&file);
        assert!(load(&file).0.is_empty(), "removed means nothing to resume");
        remove(&file); // and removing twice is not an error
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn added_tracks_are_mixed_into_what_is_still_to_come() {
        let mut order = paths(&["a", "b", "c", "d"]);
        let added = merge_into_tail(
            &mut order,
            Some(1),
            paths(&["e", "f", "a"]),
            &mut Rng::seeded(9),
        );
        assert_eq!(added, 2, "a was already there");
        assert_eq!(
            &order[..2],
            &paths(&["a", "b"])[..],
            "what has played stays put"
        );
        let rest: HashSet<_> = order[2..].iter().cloned().collect();
        assert_eq!(rest, paths(&["c", "d", "e", "f"]).into_iter().collect());
    }

    #[test]
    fn a_compilation_copy_of_a_song_is_dropped() {
        let tracks = vec![
            tagged("album/05.mp3", "The Band", "Big Song", 214),
            tagged("hits/12.mp3", "the band", "Big Song!", 215),
            tagged("live/03.mp3", "The Band", "Big Song", 290),
            tagged("other/01.mp3", "Another Band", "Big Song", 214),
        ];
        let order: Vec<PathBuf> = tracks.iter().map(|t| t.path.clone()).collect();
        let drop = repeated_songs(&order, &tracks, None);
        assert_eq!(
            drop,
            paths(&["hits/12.mp3"]),
            "the live take and the other band stay"
        );
    }

    #[test]
    fn the_playing_copy_is_the_one_kept() {
        let tracks = vec![
            tagged("album/05.mp3", "The Band", "Big Song", 214),
            tagged("hits/12.mp3", "The Band", "Big Song", 214),
        ];
        let order: Vec<PathBuf> = tracks.iter().map(|t| t.path.clone()).collect();
        let drop = repeated_songs(&order, &tracks, Some(Path::new("hits/12.mp3")));
        assert_eq!(drop, paths(&["album/05.mp3"]));
    }

    #[test]
    fn untagged_tracks_are_never_called_duplicates() {
        let tracks = vec![
            Track::from_path(Path::new("a/Intro.mp3")),
            Track::from_path(Path::new("b/Intro.mp3")),
        ];
        let order: Vec<PathBuf> = tracks.iter().map(|t| t.path.clone()).collect();
        assert!(repeated_songs(&order, &tracks, None).is_empty());
    }
}
