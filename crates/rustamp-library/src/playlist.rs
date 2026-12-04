//! Playlists, and reading/writing them as M3U or PLS.
//!
//! Both formats are what Winamp saved and what every other player still
//! understands, so a RustAmp playlist stays portable.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::track::{format_duration, Track};

/// An ordered list of tracks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Track>,
}

/// The playlist file formats we can read and write.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlaylistFormat {
    M3u,
    Pls,
}

impl PlaylistFormat {
    /// Guess from a file extension, defaulting to M3U.
    pub fn from_path(path: &Path) -> PlaylistFormat {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("pls") => PlaylistFormat::Pls,
            _ => PlaylistFormat::M3u,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            PlaylistFormat::M3u => "m3u8",
            PlaylistFormat::Pls => "pls",
        }
    }
}

/// `target` expressed as a path relative to `base`, climbing out with `..`.
///
/// `None` when the two have nothing to share but the root - a playlist on
/// `C:` and a track on `D:`, or a relative path next to an absolute one. An
/// absolute path is the honest answer there; a chain of `..` reaching back up
/// to the drive letter would be worse than useless.
fn relative_within(base: &Path, target: &Path) -> Option<PathBuf> {
    use std::path::Component;

    let mut common = 0usize;
    let base_parts: Vec<Component> = base.components().collect();
    let target_parts: Vec<Component> = target.components().collect();
    while common < base_parts.len()
        && common < target_parts.len()
        && base_parts[common] == target_parts[common]
    {
        common += 1;
    }
    // The root or drive letter alone is not a useful ancestor, and on a
    // relative path there is no root to match at all.
    let shared_a_folder = base_parts[..common]
        .iter()
        .any(|c| matches!(c, Component::Normal(_)));
    if !shared_a_folder {
        return None;
    }
    // Anything in `base` past the shared part is a level to climb out of.
    let mut rel = PathBuf::new();
    for _ in common..base_parts.len() {
        rel.push("..");
    }
    for part in &target_parts[common..] {
        rel.push(part.as_os_str());
    }
    (!rel.as_os_str().is_empty()).then_some(rel)
}

/// True if `path` looks like a playlist rather than an audio file.
pub fn is_playlist_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("m3u") | Some("m3u8") | Some("pls")
    )
}

impl Playlist {
    pub fn new(name: impl Into<String>) -> Playlist {
        Playlist {
            name: name.into(),
            tracks: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    pub fn push(&mut self, track: Track) {
        self.tracks.push(track);
    }

    /// Total playing time of the tracks with a known duration.
    pub fn total_duration(&self) -> Duration {
        self.tracks.iter().filter_map(|t| t.duration).sum()
    }

    pub fn total_duration_text(&self) -> String {
        format_duration(self.total_duration())
    }

    /// Remove the tracks at `indices`, keeping the rest in order.
    pub fn remove_indices(&mut self, indices: &[usize]) {
        let mut keep = vec![true; self.tracks.len()];
        for &i in indices {
            if i < keep.len() {
                keep[i] = false;
            }
        }
        let mut iter = keep.iter();
        self.tracks.retain(|_| *iter.next().unwrap_or(&true));
    }

    /// Keep only the tracks at `indices` — the playlist window's "crop".
    pub fn crop_to(&mut self, indices: &[usize]) {
        let mut keep = vec![false; self.tracks.len()];
        for &i in indices {
            if i < keep.len() {
                keep[i] = true;
            }
        }
        let mut iter = keep.iter();
        self.tracks.retain(|_| *iter.next().unwrap_or(&false));
    }

    /// Move the track at `from` so it sits at `to`.
    pub fn move_track(&mut self, from: usize, to: usize) {
        if from >= self.tracks.len() || to >= self.tracks.len() || from == to {
            return;
        }
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
    }

    /// Move every track at `indices` by `delta` places, keeping the gaps
    /// between them, while the other tracks close up around them in their
    /// existing order — what dragging a selection in the playlist does.
    ///
    /// `delta` is clamped so the whole block stays inside the playlist.
    /// Returns where every track went, `map[old] == new`, or `None` if
    /// nothing moved.
    pub fn shift_tracks(&mut self, indices: &[usize], delta: isize) -> Option<Vec<usize>> {
        let len = self.tracks.len();
        let mut moving: Vec<usize> = indices.iter().copied().filter(|&i| i < len).collect();
        moving.sort_unstable();
        moving.dedup();
        let (&first, &last) = (moving.first()?, moving.last()?);
        let delta = delta.clamp(-(first as isize), (len - 1 - last) as isize);
        if delta == 0 {
            return None;
        }

        // The moving tracks claim their new slots; everything else fills the
        // remaining ones in order.
        let mut map = vec![usize::MAX; len];
        let mut taken = vec![false; len];
        for &i in &moving {
            let to = (i as isize + delta) as usize;
            map[i] = to;
            taken[to] = true;
        }
        let mut free = (0..len).filter(|&slot| !taken[slot]);
        for slot in map.iter_mut().filter(|slot| **slot == usize::MAX) {
            *slot = free
                .next()
                .expect("one free slot for every track that stays");
        }

        let mut placed: Vec<Option<Track>> = (0..len).map(|_| None).collect();
        for (i, track) in std::mem::take(&mut self.tracks).into_iter().enumerate() {
            placed[map[i]] = Some(track);
        }
        self.tracks = placed
            .into_iter()
            .map(|t| t.expect("a permutation fills every slot"))
            .collect();
        Some(map)
    }

    pub fn sort_by_title(&mut self) {
        self.tracks
            .sort_by_key(|t| t.display_title().to_lowercase());
    }

    pub fn sort_by_path(&mut self) {
        self.tracks.sort_by(|a, b| a.path.cmp(&b.path));
    }

    /// Reverse the current order.
    pub fn reverse(&mut self) {
        self.tracks.reverse();
    }

    /// Serialise in `format`, with paths relative to `base` where possible so
    /// a playlist saved next to its music stays valid if the folder moves.
    pub fn to_string_in(&self, format: PlaylistFormat, base: Option<&Path>) -> String {
        let path_of = |t: &Track| -> String {
            // A track below the playlist's own folder needs no help.
            if let Some(rel) = base.and_then(|b| t.path.strip_prefix(b).ok()) {
                return rel.to_string_lossy().replace('\\', "/");
            }
            // Otherwise climb out and come back down, where that makes sense:
            // a playlist in `Music/Playlists` referring to `Music/ACDC/...`
            // is the ordinary case, and `../ACDC/...` is what makes the file
            // mean the same thing on another machine.
            if let Some(rel) = base.and_then(|b| relative_within(b, &t.path)) {
                return rel.to_string_lossy().replace('\\', "/");
            }
            t.path.to_string_lossy().replace('\\', "/")
        };
        match format {
            PlaylistFormat::M3u => {
                let mut out = String::from("#EXTM3U\n");
                for t in &self.tracks {
                    let secs = t.duration.map(|d| d.as_secs() as i64).unwrap_or(-1);
                    out.push_str(&format!("#EXTINF:{secs},{}\n", t.display_title()));
                    out.push_str(&path_of(t));
                    out.push('\n');
                }
                out
            }
            PlaylistFormat::Pls => {
                let mut out = String::from("[playlist]\n");
                for (i, t) in self.tracks.iter().enumerate() {
                    let n = i + 1;
                    out.push_str(&format!("File{n}={}\n", path_of(t)));
                    out.push_str(&format!("Title{n}={}\n", t.display_title()));
                    let secs = t.duration.map(|d| d.as_secs() as i64).unwrap_or(-1);
                    out.push_str(&format!("Length{n}={secs}\n"));
                }
                out.push_str(&format!("NumberOfEntries={}\n", self.tracks.len()));
                out.push_str("Version=2\n");
                out
            }
        }
    }

    /// Write to `path`, choosing the format from its extension.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let format = PlaylistFormat::from_path(path);
        let text = self.to_string_in(format, path.parent());
        std::fs::write(path, text)
    }

    /// Read a playlist file. Relative entries resolve against its directory.
    pub fn load(path: &Path) -> std::io::Result<Playlist> {
        let bytes = std::fs::read(path)?;
        // Playlists are frequently Latin-1; never fail on encoding.
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => e.into_bytes().iter().map(|b| *b as char).collect(),
        };
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "playlist".to_string());
        let base = path.parent().unwrap_or(Path::new("."));
        Ok(parse(&text, PlaylistFormat::from_path(path), base, name))
    }
}

fn resolve(entry: &str, base: &Path) -> Option<PathBuf> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    // Remote streams are out of scope for the file-backed library.
    if entry.contains("://") {
        return None;
    }
    let p = PathBuf::from(entry.replace('\\', std::path::MAIN_SEPARATOR_STR));
    Some(if p.is_absolute() {
        p
    } else {
        tidy(&base.join(p))
    })
}

/// Fold away the `.` and `..` an entry climbed out with.
///
/// Done on the text rather than by asking the filesystem, because a playlist
/// may well name a file that is not on this machine - and because the result
/// has to be comparable: `Playlists/../ACDC/x.mp3` and `ACDC/x.mp3` are the
/// same track, and a collection that could not see that would add it twice.
///
/// A `..` with nothing above it is kept, since dropping it would change which
/// file is meant.
fn tidy(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out: Vec<Component> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                _ => out.push(part),
            },
            other => out.push(other),
        }
    }
    out.iter().collect()
}

fn parse(text: &str, format: PlaylistFormat, base: &Path, name: String) -> Playlist {
    let mut playlist = Playlist::new(name);
    match format {
        PlaylistFormat::M3u => {
            let mut pending: Option<(Option<Duration>, Option<String>)> = None;
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Some(rest) = line.strip_prefix("#EXTINF:") {
                    let (secs, title) = match rest.split_once(',') {
                        Some((s, t)) => (s.trim(), t.trim()),
                        None => (rest.trim(), ""),
                    };
                    let duration = secs
                        .parse::<i64>()
                        .ok()
                        .filter(|s| *s >= 0)
                        .map(|s| Duration::from_secs(s as u64));
                    pending = Some((duration, (!title.is_empty()).then(|| title.to_string())));
                    continue;
                }
                if line.starts_with('#') {
                    continue;
                }
                let Some(path) = resolve(line, base) else {
                    pending = None;
                    continue;
                };
                let mut track = Track::from_path(path);
                if let Some((duration, title)) = pending.take() {
                    track.duration = duration;
                    apply_extinf_title(&mut track, title);
                }
                playlist.push(track);
            }
        }
        PlaylistFormat::Pls => {
            // Entries are numbered but not necessarily in order in the file.
            let mut entries: Vec<(usize, PathBuf, Option<String>, Option<Duration>)> = Vec::new();
            type Entry = (usize, PathBuf, Option<String>, Option<Duration>);
            fn lookup(entries: &mut Vec<Entry>, n: usize) -> usize {
                match entries.iter().position(|e| e.0 == n) {
                    Some(i) => i,
                    None => {
                        entries.push((n, PathBuf::new(), None, None));
                        entries.len() - 1
                    }
                }
            }
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let key = key.trim().to_ascii_lowercase();
                let value = value.trim();
                let split_index = |prefix: &str| -> Option<usize> {
                    key.strip_prefix(prefix)
                        .and_then(|n| n.parse::<usize>().ok())
                };
                if let Some(n) = split_index("file") {
                    if let Some(path) = resolve(value, base) {
                        let i = lookup(&mut entries, n);
                        entries[i].1 = path;
                    }
                } else if let Some(n) = split_index("title") {
                    let i = lookup(&mut entries, n);
                    entries[i].2 = (!value.is_empty()).then(|| value.to_string());
                } else if let Some(n) = split_index("length") {
                    let i = lookup(&mut entries, n);
                    entries[i].3 = value
                        .parse::<i64>()
                        .ok()
                        .filter(|s| *s >= 0)
                        .map(|s| Duration::from_secs(s as u64));
                }
            }
            entries.sort_by_key(|e| e.0);
            for (_, path, title, duration) in entries {
                if path.as_os_str().is_empty() {
                    continue;
                }
                let mut track = Track::from_path(path);
                track.duration = duration;
                apply_extinf_title(&mut track, title);
                playlist.push(track);
            }
        }
    }
    playlist
}

/// Playlist files carry a single display string. Split a leading
/// "Artist - Title" back into fields so the playlist reads correctly before
/// the real tags have been loaded.
fn apply_extinf_title(track: &mut Track, title: Option<String>) {
    let Some(title) = title else { return };
    match title.split_once(" - ") {
        Some((artist, rest)) if !artist.trim().is_empty() && !rest.trim().is_empty() => {
            track.artist = Some(artist.trim().to_string());
            track.title = Some(rest.trim().to_string());
        }
        _ => track.title = Some(title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(paths: &[&str]) -> Vec<Track> {
        paths.iter().map(Track::from_path).collect()
    }

    fn base() -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:/music" } else { "/music" })
    }

    #[test]
    fn detects_playlist_paths_case_insensitively() {
        assert!(is_playlist_path(Path::new("a.m3u")));
        assert!(is_playlist_path(Path::new("a.M3U8")));
        assert!(is_playlist_path(Path::new("a.pls")));
        assert!(!is_playlist_path(Path::new("a.mp3")));
    }

    #[test]
    fn m3u_round_trips_paths_titles_and_durations() {
        let mut pl = Playlist::new("mix");
        let mut t = Track::from_path(base().join("a.mp3"));
        t.artist = Some("Air".into());
        t.title = Some("Sexy Boy".into());
        t.duration = Some(Duration::from_secs(298));
        pl.push(t);

        let text = pl.to_string_in(PlaylistFormat::M3u, Some(&base()));
        assert!(text.contains("#EXTINF:298,Air - Sexy Boy"));
        assert!(text.contains("\na.mp3"), "path should be relative:\n{text}");

        let parsed = parse(&text, PlaylistFormat::M3u, &base(), "mix".into());
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.tracks[0].path, base().join("a.mp3"));
        assert_eq!(parsed.tracks[0].artist.as_deref(), Some("Air"));
        assert_eq!(parsed.tracks[0].title.as_deref(), Some("Sexy Boy"));
        assert_eq!(parsed.tracks[0].duration, Some(Duration::from_secs(298)));
    }

    #[test]
    fn pls_round_trips_in_entry_order() {
        let mut pl = Playlist::new("mix");
        pl.tracks = tracks(&["/music/a.mp3", "/music/b.mp3"]);
        pl.tracks[0].title = Some("First".into());
        pl.tracks[1].title = Some("Second".into());

        let text = pl.to_string_in(PlaylistFormat::Pls, None);
        assert!(text.contains("NumberOfEntries=2"));
        let parsed = parse(
            &text,
            PlaylistFormat::Pls,
            Path::new("/music"),
            "mix".into(),
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.tracks[0].title.as_deref(), Some("First"));
        assert_eq!(parsed.tracks[1].title.as_deref(), Some("Second"));
    }

    #[test]
    fn pls_entries_are_ordered_by_index_not_file_order() {
        let text = "[playlist]\nFile2=b.mp3\nFile1=a.mp3\nNumberOfEntries=2\n";
        let parsed = parse(text, PlaylistFormat::Pls, Path::new("/m"), "x".into());
        assert_eq!(parsed.tracks[0].path, Path::new("/m/a.mp3"));
        assert_eq!(parsed.tracks[1].path, Path::new("/m/b.mp3"));
    }

    #[test]
    fn m3u_without_extinf_still_loads_the_files() {
        let text = "a.mp3\n\nb.mp3\n# a comment\nc.mp3\n";
        let parsed = parse(text, PlaylistFormat::M3u, Path::new("/m"), "x".into());
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed.tracks[2].path, Path::new("/m/c.mp3"));
    }

    #[test]
    fn absolute_entries_are_left_alone() {
        let abs = if cfg!(windows) {
            "C:/other/x.mp3"
        } else {
            "/other/x.mp3"
        };
        let parsed = parse(abs, PlaylistFormat::M3u, Path::new("/m"), "x".into());
        assert_eq!(parsed.tracks[0].path, PathBuf::from(abs));
    }

    #[test]
    fn remote_stream_entries_are_skipped() {
        let text = "#EXTM3U\nhttp://example.com/stream\nlocal.mp3\n";
        let parsed = parse(text, PlaylistFormat::M3u, Path::new("/m"), "x".into());
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.tracks[0].path, Path::new("/m/local.mp3"));
    }

    #[test]
    fn a_negative_extinf_length_means_unknown() {
        let text = "#EXTM3U\n#EXTINF:-1,Live Set\na.mp3\n";
        let parsed = parse(text, PlaylistFormat::M3u, Path::new("/m"), "x".into());
        assert_eq!(parsed.tracks[0].duration, None);
        assert_eq!(parsed.tracks[0].title.as_deref(), Some("Live Set"));
    }

    #[test]
    fn total_duration_ignores_unknown_lengths() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a.mp3", "/b.mp3", "/c.mp3"]);
        pl.tracks[0].duration = Some(Duration::from_secs(60));
        pl.tracks[2].duration = Some(Duration::from_secs(30));
        assert_eq!(pl.total_duration(), Duration::from_secs(90));
        assert_eq!(pl.total_duration_text(), "1:30");
    }

    #[test]
    fn removing_indices_keeps_the_rest_in_order() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b", "/c", "/d"]);
        pl.remove_indices(&[1, 3]);
        let left: Vec<_> = pl.tracks.iter().map(|t| t.path.clone()).collect();
        assert_eq!(left, vec![PathBuf::from("/a"), PathBuf::from("/c")]);
    }

    #[test]
    fn cropping_keeps_only_the_selection() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b", "/c", "/d"]);
        pl.crop_to(&[3, 1]);
        let left: Vec<_> = pl.tracks.iter().map(|t| t.path.clone()).collect();
        assert_eq!(left, vec![PathBuf::from("/b"), PathBuf::from("/d")]);
    }

    #[test]
    fn out_of_range_indices_are_ignored() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b"]);
        pl.remove_indices(&[99]);
        assert_eq!(pl.len(), 2);
    }

    #[test]
    fn moving_a_track_reorders_the_list() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b", "/c"]);
        pl.move_track(0, 2);
        let order: Vec<_> = pl.tracks.iter().map(|t| t.file_stem()).collect();
        assert_eq!(order, vec!["b", "c", "a"]);
    }

    fn stems(pl: &Playlist) -> Vec<String> {
        pl.tracks.iter().map(|t| t.file_stem()).collect()
    }

    fn five() -> Playlist {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b", "/c", "/d", "/e"]);
        pl
    }

    #[test]
    fn a_dragged_block_moves_and_the_rest_close_up_behind_it() {
        let mut pl = five();
        let map = pl.shift_tracks(&[1, 2], 2).unwrap();
        assert_eq!(stems(&pl), vec!["a", "d", "e", "b", "c"]);
        assert_eq!(map, vec![0, 3, 4, 1, 2]);
    }

    #[test]
    fn a_scattered_selection_keeps_its_spacing() {
        // Each selected track swaps with the one below it, as in Winamp.
        let mut pl = five();
        let map = pl.shift_tracks(&[3, 1], 1).unwrap();
        assert_eq!(stems(&pl), vec!["a", "c", "b", "e", "d"]);
        assert_eq!(map, vec![0, 2, 1, 4, 3]);
    }

    #[test]
    fn a_block_stops_at_the_ends_of_the_playlist() {
        let mut pl = five();
        assert_eq!(pl.shift_tracks(&[3, 4], 5), None, "already at the bottom");
        assert_eq!(pl.shift_tracks(&[0], -3), None, "already at the top");
        pl.shift_tracks(&[1], -10).unwrap();
        assert_eq!(
            stems(&pl),
            vec!["b", "a", "c", "d", "e"],
            "clamped to the top"
        );
    }

    #[test]
    fn the_map_says_where_every_track_went() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/a", "/b", "/c", "/d", "/e", "/f"]);
        let before = pl.tracks.clone();
        let map = pl.shift_tracks(&[4, 1], -1).unwrap();
        for (old, &new) in map.iter().enumerate() {
            assert_eq!(pl.tracks[new].path, before[old].path, "track {old}");
        }
    }

    #[test]
    fn nothing_to_move_moves_nothing() {
        let mut pl = five();
        assert_eq!(pl.shift_tracks(&[], 1), None);
        assert_eq!(pl.shift_tracks(&[99], 1), None, "out of range is ignored");
        assert_eq!(stems(&pl), vec!["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn sorting_by_title_is_case_insensitive() {
        let mut pl = Playlist::new("x");
        pl.tracks = tracks(&["/zebra.mp3", "/Apple.mp3", "/mango.mp3"]);
        pl.sort_by_title();
        let order: Vec<_> = pl.tracks.iter().map(|t| t.file_stem()).collect();
        assert_eq!(order, vec!["Apple", "mango", "zebra"]);
    }

    #[test]
    fn saving_and_loading_a_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("rustamp-pl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut pl = Playlist::new("saved");
        let mut t = Track::from_path(dir.join("song.mp3"));
        t.title = Some("Song".into());
        t.duration = Some(Duration::from_secs(120));
        pl.push(t);

        let path = dir.join("saved.m3u8");
        pl.save(&path).unwrap();
        let loaded = Playlist::load(&path).unwrap();
        assert_eq!(loaded.name, "saved");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.tracks[0].path, dir.join("song.mp3"));
        assert_eq!(loaded.tracks[0].duration, Some(Duration::from_secs(120)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
