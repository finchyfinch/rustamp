//! Track metadata: what the playlist and library rows are built from.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// One audio file known to the player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    #[serde(default)]
    pub duration: Option<Duration>,
    /// Last-modified time as seconds since the epoch, used to spot edits on
    /// rescan without re-reading tags from every file.
    #[serde(default)]
    pub modified: Option<u64>,
}

impl Track {
    /// A track with nothing but a path, for files whose tags we cannot read.
    pub fn from_path(path: impl Into<PathBuf>) -> Track {
        Track {
            path: path.into(),
            title: None,
            artist: None,
            album: None,
            album_artist: None,
            genre: None,
            year: None,
            track_number: None,
            disc_number: None,
            duration: None,
            modified: None,
        }
    }

    /// The file name without its extension, used when there is no title tag.
    pub fn file_stem(&self) -> String {
        self.path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    /// The "Artist - Title" line shown in the playlist and title bar.
    ///
    /// Falls back through title-only and finally the file name, which is what
    /// Winamp does for untagged files.
    pub fn display_title(&self) -> String {
        match (self.artist.as_deref(), self.title.as_deref()) {
            (Some(artist), Some(title)) if !artist.is_empty() && !title.is_empty() => {
                format!("{artist} - {title}")
            }
            (_, Some(title)) if !title.is_empty() => title.to_string(),
            _ => self.file_stem(),
        }
    }

    /// `M:SS`, or `MM:SS` / `H:MM:SS` as needed. `--:--` when unknown.
    pub fn duration_text(&self) -> String {
        match self.duration {
            Some(d) => format_duration(d),
            None => "--:--".to_string(),
        }
    }
}

/// Format a duration the way the playlist column does.
pub fn format_duration(d: Duration) -> String {
    let total = d.as_secs();
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Read tags and duration from `path`.
///
/// A file whose tags cannot be read still produces a `Track` — an untagged or
/// slightly corrupt file should appear in the library under its file name
/// rather than vanish.
pub fn read_metadata(path: &Path) -> Track {
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::Accessor;

    let mut track = Track::from_path(path);
    track.modified = modified_secs(path);

    let Ok(tagged) = lofty::read_from_path(path) else {
        return track;
    };
    track.duration = Some(tagged.properties().duration());

    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return track;
    };
    track.title = non_empty(tag.title().map(|s| s.to_string()));
    track.artist = non_empty(tag.artist().map(|s| s.to_string()));
    track.album = non_empty(tag.album().map(|s| s.to_string()));
    track.genre = non_empty(tag.genre().map(|s| s.to_string()));
    track.year = tag.year();
    track.track_number = tag.track();
    track.disc_number = tag.disk();
    track.album_artist = non_empty(
        tag.get_string(&lofty::tag::ItemKey::AlbumArtist)
            .map(|s| s.to_string()),
    );
    track
}

/// The cover image for a track, as the bytes of whatever was stored.
///
/// Embedded artwork wins; failing that, the usual sidecar names are tried in
/// the track's own folder, since plenty of ripped albums keep the cover beside
/// the files rather than inside them. The bytes are returned encoded - JPEG or
/// PNG as found - because every consumer so far wants to hand them straight to
/// an image decoder.
///
/// Returns `None` rather than erroring: a missing cover is normal, not a
/// failure worth reporting.
pub fn read_cover(path: &Path) -> Option<Vec<u8>> {
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;

    if let Ok(tagged) = lofty::read_from_path(path) {
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            let pictures = tag.pictures();
            // The front cover if the file says which is which, otherwise
            // whatever came first - a single untyped picture is almost always
            // the cover.
            let picture = pictures
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| pictures.first());
            if let Some(picture) = picture {
                if !picture.data().is_empty() {
                    return Some(picture.data().to_vec());
                }
            }
        }
    }

    // The folder is read rather than a set of names being tried, because the
    // files in the wild are `Folder.jpg` and `Cover.jpg` as often as not and
    // only some filesystems would forgive the difference.
    let dir = path.parent()?;
    let mut best: Option<(usize, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let file = entry.path();
        let (Some(stem), Some(ext)) = (
            file.file_stem().and_then(|s| s.to_str()),
            file.extension().and_then(|s| s.to_str()),
        ) else {
            continue;
        };
        if !matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png") {
            continue;
        }
        let stem = stem.to_ascii_lowercase();
        let Some(rank) = COVER_FILE_NAMES.iter().position(|n| *n == stem) else {
            continue;
        };
        if best
            .as_ref()
            .map_or(true, |(best_rank, _)| rank < *best_rank)
        {
            best = Some((rank, file));
        }
    }
    let (_, file) = best?;
    std::fs::read(file).ok().filter(|bytes| !bytes.is_empty())
}

/// Sidecar cover names, in the order they are preferred, compared without
/// regard to case.
const COVER_FILE_NAMES: [&str; 4] = ["cover", "folder", "front", "album"];

/// Everything the File Info window shows about one file beyond what the
/// playlist keeps: the stream's properties and the editable tag fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileDetails {
    /// The container, named for people: "FLAC", "MPEG audio" and so on.
    /// `None` when the tag reader does not recognise the file, as for tracker
    /// modules and MIDI.
    pub format: Option<String>,
    pub size_bytes: Option<u64>,
    pub duration: Option<Duration>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    /// The tag fields, empty where the file has no value.
    pub fields: TagFields,
    /// True if RustAmp can write tags into this file: a format the tag
    /// library understands, and not marked read-only.
    pub writable: bool,
}

/// Read everything [`FileDetails`] holds.
///
/// Like [`read_metadata`] this never fails: a file the tag reader does not
/// understand just comes back with less filled in.
pub fn read_details(path: &Path) -> FileDetails {
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::{Accessor, ItemKey};

    let metadata = std::fs::metadata(path).ok();
    let mut details = FileDetails {
        size_bytes: metadata.as_ref().map(|m| m.len()),
        ..FileDetails::default()
    };
    let Ok(tagged) = lofty::read_from_path(path) else {
        return details;
    };
    details.format = Some(format_name(tagged.file_type()));
    // Whatever the tag library can read, it can also write.
    details.writable = metadata.is_some_and(|m| !m.permissions().readonly());
    let properties = tagged.properties();
    let duration = properties.duration();
    details.duration = (!duration.is_zero()).then_some(duration);
    details.bitrate_kbps = properties
        .audio_bitrate()
        .or(properties.overall_bitrate())
        .filter(|kbps| *kbps > 0);
    details.sample_rate = properties.sample_rate();
    details.channels = properties.channels();
    details.bit_depth = properties.bit_depth();

    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return details;
    };
    let text = |value: Option<String>| non_empty(value).unwrap_or_default();
    let item = |key: &ItemKey| text(tag.get_string(key).map(str::to_string));
    details.fields = TagFields {
        title: text(tag.title().map(|s| s.to_string())),
        artist: text(tag.artist().map(|s| s.to_string())),
        album: text(tag.album().map(|s| s.to_string())),
        album_artist: item(&ItemKey::AlbumArtist),
        year: tag.year().map(|y| y.to_string()).unwrap_or_default(),
        track: numbered(tag.track(), tag.track_total()).unwrap_or_default(),
        disc: numbered(tag.disk(), tag.disk_total()).unwrap_or_default(),
        genre: text(tag.genre().map(|s| s.to_string())),
        composer: item(&ItemKey::Composer),
        comment: text(tag.comment().map(|s| s.to_string())),
    };
    details
}

/// The editable tag fields, as the text a person reads and types — numbers
/// included, so a track is "3/11" when its total is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagFields {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub track: String,
    pub disc: String,
    pub genre: String,
    pub composer: String,
    pub comment: String,
}

impl TagFields {
    /// Every field's label, in display order. [`get`](Self::get) and
    /// [`get_mut`](Self::get_mut) take an index into this.
    pub const LABELS: [&'static str; 10] = [
        "Title",
        "Artist",
        "Album",
        "Album artist",
        "Year",
        "Track",
        "Disc",
        "Genre",
        "Composer",
        "Comment",
    ];

    pub fn get(&self, index: usize) -> &str {
        match index {
            0 => &self.title,
            1 => &self.artist,
            2 => &self.album,
            3 => &self.album_artist,
            4 => &self.year,
            5 => &self.track,
            6 => &self.disc,
            7 => &self.genre,
            8 => &self.composer,
            9 => &self.comment,
            _ => "",
        }
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut String> {
        Some(match index {
            0 => &mut self.title,
            1 => &mut self.artist,
            2 => &mut self.album,
            3 => &mut self.album_artist,
            4 => &mut self.year,
            5 => &mut self.track,
            6 => &mut self.disc,
            7 => &mut self.genre,
            8 => &mut self.composer,
            9 => &mut self.comment,
            _ => return None,
        })
    }

    /// The fields that have a value, labelled, for showing rather than
    /// editing.
    pub fn present(&self) -> Vec<(&'static str, String)> {
        Self::LABELS
            .iter()
            .enumerate()
            .filter_map(|(i, label)| {
                let value = self.get(i).trim();
                (!value.is_empty()).then(|| (*label, value.to_string()))
            })
            .collect()
    }

    /// Check the fields a tag stores as numbers, naming the first one that
    /// is not, and its index.
    pub fn validate(&self) -> Result<(), TagError> {
        parse_year(&self.year)?;
        parse_pair("Track", &self.track)?;
        parse_pair("Disc", &self.disc)?;
        Ok(())
    }
}

/// Why tags could not be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagError {
    /// A field holds something the tag cannot store.
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
    /// Reading or writing the file failed.
    File(String),
}

impl TagError {
    /// The index into [`TagFields::LABELS`] of the field at fault, if any.
    pub fn field_index(&self) -> Option<usize> {
        match self {
            TagError::Invalid { field, .. } => TagFields::LABELS.iter().position(|l| l == field),
            TagError::File(_) => None,
        }
    }
}

impl std::fmt::Display for TagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TagError::Invalid { field, reason } => write!(f, "{field} {reason}"),
            TagError::File(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for TagError {}

fn parse_year(text: &str) -> Result<Option<u32>, TagError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.parse::<u32>() {
        Ok(year) if text.len() <= 4 => Ok(Some(year)),
        _ => Err(TagError::Invalid {
            field: "Year",
            reason: "must be a year, like 1983",
        }),
    }
}

/// "3", "3/11" or nothing, as a number and an optional total.
fn parse_pair(field: &'static str, text: &str) -> Result<(Option<u32>, Option<u32>), TagError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok((None, None));
    }
    let invalid = TagError::Invalid {
        field,
        reason: "must be a number, or a number and total like 3/12",
    };
    let (number, total) = match text.split_once('/') {
        Some((n, t)) => (n.trim(), Some(t.trim())),
        None => (text, None),
    };
    let number = number.parse::<u32>().map_err(|_| invalid.clone())?;
    let total = match total {
        Some(t) => Some(t.parse::<u32>().map_err(|_| invalid.clone())?),
        None => None,
    };
    Ok((Some(number), total))
}

/// Write `fields` into the file's tag, replacing what was there.
///
/// Edits the same tag [`read_details`] shows. If that is not the format's
/// preferred kind — an MP3 with only an old ID3v1 tag, say — it is carried
/// over into the preferred kind, so nothing already there is lost. Empty
/// fields are removed. Numbers are checked before the file is touched.
pub fn write_tags(path: &Path, fields: &TagFields) -> Result<(), TagError> {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::tag::{Accessor, ItemKey, Tag, TagExt};

    let year = parse_year(&fields.year)?;
    let (track, track_total) = parse_pair("Track", &fields.track)?;
    let (disc, disc_total) = parse_pair("Disc", &fields.disc)?;

    let tagged = lofty::read_from_path(path).map_err(|e| TagError::File(e.to_string()))?;
    let preferred = tagged.primary_tag_type();
    let mut tag = match tagged.primary_tag().or_else(|| tagged.first_tag()) {
        Some(existing) => {
            let mut tag = existing.clone();
            if tag.tag_type() != preferred {
                tag.re_map(preferred);
            }
            tag
        }
        None => Tag::new(preferred),
    };

    let text = |value: &str| {
        Some(value.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    match text(&fields.title) {
        Some(v) => tag.set_title(v),
        None => tag.remove_title(),
    }
    match text(&fields.artist) {
        Some(v) => tag.set_artist(v),
        None => tag.remove_artist(),
    }
    match text(&fields.album) {
        Some(v) => tag.set_album(v),
        None => tag.remove_album(),
    }
    match text(&fields.genre) {
        Some(v) => tag.set_genre(v),
        None => tag.remove_genre(),
    }
    match text(&fields.comment) {
        Some(v) => tag.set_comment(v),
        None => tag.remove_comment(),
    }
    for (key, value) in [
        (ItemKey::AlbumArtist, &fields.album_artist),
        (ItemKey::Composer, &fields.composer),
    ] {
        tag.remove_key(&key);
        if let Some(v) = text(value) {
            // Refused only by tag kinds with no such field, like ID3v1.
            let _ = tag.insert_text(key, v);
        }
    }
    match year {
        Some(y) => tag.set_year(y),
        None => tag.remove_year(),
    }
    match track {
        Some(n) => tag.set_track(n),
        None => tag.remove_track(),
    }
    match track_total {
        Some(n) => tag.set_track_total(n),
        None => tag.remove_track_total(),
    }
    match disc {
        Some(n) => tag.set_disk(n),
        None => tag.remove_disk(),
    }
    match disc_total {
        Some(n) => tag.set_disk_total(n),
        None => tag.remove_disk_total(),
    }

    tag.save_to_path(path, WriteOptions::default())
        .map_err(|e| TagError::File(e.to_string()))
}

/// A readable name for a container the tag reader recognised.
fn format_name(file_type: lofty::file::FileType) -> String {
    use lofty::file::FileType;
    match file_type {
        FileType::Aac => "AAC".into(),
        FileType::Aiff => "AIFF".into(),
        FileType::Ape => "Monkey's Audio".into(),
        FileType::Flac => "FLAC".into(),
        FileType::Mpeg => "MPEG audio".into(),
        FileType::Mp4 => "MPEG-4 audio".into(),
        FileType::Mpc => "Musepack".into(),
        FileType::Opus => "Ogg Opus".into(),
        FileType::Vorbis => "Ogg Vorbis".into(),
        FileType::Speex => "Ogg Speex".into(),
        FileType::Wav => "WAV".into(),
        FileType::WavPack => "WavPack".into(),
        other => format!("{other:?}"),
    }
}

/// "3/11", or just "3" when the total is unknown.
fn numbered(number: Option<u32>, total: Option<u32>) -> Option<String> {
    match (number, total) {
        (Some(n), Some(t)) if t > 0 => Some(format!("{n}/{t}")),
        (Some(n), _) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rustamp-details-{}-{name}", std::process::id()))
    }

    /// A one-second mono 16-bit WAV, which every tag reader understands.
    fn write_wav(path: &Path) {
        let (rate, channels) = (44_100u32, 1u16);
        let data_len = rate * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.resize(bytes.len() + data_len as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn details_describe_the_stream() {
        let path = temp_path("plain.wav");
        write_wav(&path);
        let d = read_details(&path);
        let _ = std::fs::remove_file(&path);

        assert_eq!(d.format.as_deref(), Some("WAV"));
        assert_eq!(d.sample_rate, Some(44_100));
        assert_eq!(d.channels, Some(1));
        assert_eq!(d.bit_depth, Some(16));
        assert_eq!(d.size_bytes, Some(44 + 88_200));
        let secs = d.duration.expect("a WAV has a length").as_secs_f64();
        assert!((secs - 1.0).abs() < 0.01, "length {secs}");
        let kbps = d.bitrate_kbps.expect("a WAV has a bitrate");
        assert!((700..=710).contains(&kbps), "bitrate {kbps}");
        assert_eq!(
            d.fields,
            TagFields::default(),
            "an untagged file has empty fields"
        );
        assert!(d.writable, "a WAV can take tags");
    }

    #[test]
    fn details_list_tag_fields_in_order_and_skip_missing_ones() {
        use lofty::config::WriteOptions;
        use lofty::tag::{Accessor, Tag, TagExt, TagType};

        let path = temp_path("tagged.wav");
        write_wav(&path);
        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title("Teardrop".into());
        tag.set_artist("Massive Attack".into());
        tag.set_album("Mezzanine".into());
        tag.set_track(3);
        tag.set_track_total(11);
        tag.set_comment("Recorded at Christchurch Studios".into());
        tag.save_to_path(&path, WriteOptions::default()).unwrap();

        let d = read_details(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            d.fields.present(),
            vec![
                ("Title", "Teardrop".to_string()),
                ("Artist", "Massive Attack".to_string()),
                ("Album", "Mezzanine".to_string()),
                ("Track", "3/11".to_string()),
                ("Comment", "Recorded at Christchurch Studios".to_string()),
            ]
        );
    }

    #[test]
    fn a_missing_file_has_no_details() {
        let d = read_details(Path::new("definitely-not-a-real-file.flac"));
        assert_eq!(d, FileDetails::default());
    }

    fn every_field() -> TagFields {
        TagFields {
            title: "D\u{e9}j\u{e0} vu".into(),
            artist: "Caf\u{e9} Tacvba".into(),
            album: "Re".into(),
            album_artist: "Various Artists".into(),
            year: "1994".into(),
            track: "3/11".into(),
            disc: "1/2".into(),
            genre: "Rock".into(),
            composer: "Rub\u{e9}n Albarr\u{e1}n".into(),
            comment: "Remastered".into(),
        }
    }

    #[test]
    fn every_field_survives_a_write_and_a_read() {
        let path = temp_path("roundtrip.wav");
        write_wav(&path);
        write_tags(&path, &every_field()).unwrap();
        let d = read_details(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.fields, every_field(), "accents and all");
        assert_eq!(
            d.duration.map(|d| d.as_secs()),
            Some(1),
            "the audio is untouched"
        );
    }

    #[test]
    fn an_emptied_field_is_removed() {
        let path = temp_path("clear.wav");
        write_wav(&path);
        write_tags(&path, &every_field()).unwrap();
        let cleared = TagFields {
            artist: String::new(),
            track: String::new(),
            composer: "   ".into(),
            ..every_field()
        };
        write_tags(&path, &cleared).unwrap();
        let d = read_details(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.fields.artist, "");
        assert_eq!(d.fields.track, "");
        assert_eq!(d.fields.composer, "", "whitespace counts as empty");
        assert_eq!(d.fields.title, every_field().title, "the rest stays");
    }

    #[test]
    fn fields_in_a_secondary_tag_are_carried_over() {
        use lofty::config::WriteOptions;
        use lofty::tag::{Accessor, Tag, TagExt, TagType};

        // A WAV prefers ID3v2; give it only a RIFF INFO tag.
        let path = temp_path("riff.wav");
        write_wav(&path);
        let mut riff = Tag::new(TagType::RiffInfo);
        riff.set_title("From RIFF".into());
        riff.save_to_path(&path, WriteOptions::default()).unwrap();

        let mut fields = read_details(&path).fields;
        assert_eq!(fields.title, "From RIFF");
        fields.artist = "Added".into();
        write_tags(&path, &fields).unwrap();
        let d = read_details(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.fields.title, "From RIFF");
        assert_eq!(d.fields.artist, "Added");
    }

    #[test]
    fn a_bad_number_is_refused_before_the_file_is_touched() {
        let path = temp_path("bad.wav");
        write_wav(&path);
        let before = std::fs::read(&path).unwrap();
        let bad = TagFields {
            year: "nineteen".into(),
            ..every_field()
        };
        let err = write_tags(&path, &bad).unwrap_err();
        let after = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(err.field_index(), Some(4), "the year is at fault: {err}");
        assert_eq!(before, after, "the file changed");
    }

    #[test]
    fn saving_to_a_missing_file_says_why() {
        let err = write_tags(Path::new("no-such-file.wav"), &every_field()).unwrap_err();
        assert!(matches!(err, TagError::File(_)), "{err:?}");
        assert_eq!(err.field_index(), None);
    }

    #[test]
    fn numbers_are_checked_the_way_people_write_them() {
        assert_eq!(parse_pair("Track", ""), Ok((None, None)));
        assert_eq!(parse_pair("Track", "3"), Ok((Some(3), None)));
        assert_eq!(parse_pair("Track", " 3 / 11 "), Ok((Some(3), Some(11))));
        assert!(parse_pair("Track", "three").is_err());
        assert!(parse_pair("Track", "3/").is_err());
        assert!(parse_pair("Track", "/11").is_err());
        assert_eq!(parse_year(""), Ok(None));
        assert_eq!(parse_year("1983"), Ok(Some(1983)));
        assert!(parse_year("19833").is_err());
        assert!(parse_year("'83").is_err());
    }

    #[test]
    fn fields_are_addressed_by_their_label_index() {
        let mut fields = every_field();
        for (i, label) in TagFields::LABELS.iter().enumerate() {
            assert!(!fields.get(i).is_empty(), "{label}");
        }
        *fields.get_mut(9).unwrap() = "changed".into();
        assert_eq!(fields.comment, "changed");
        assert!(fields.get_mut(10).is_none());
        assert_eq!(fields.get(10), "");
    }

    #[test]
    fn track_numbers_show_their_total_when_known() {
        assert_eq!(numbered(Some(3), Some(11)).as_deref(), Some("3/11"));
        assert_eq!(numbered(Some(3), None).as_deref(), Some("3"));
        assert_eq!(
            numbered(Some(3), Some(0)).as_deref(),
            Some("3"),
            "a zero total is unset"
        );
        assert_eq!(numbered(None, Some(11)), None);
    }

    fn track(artist: Option<&str>, title: Option<&str>, path: &str) -> Track {
        Track {
            artist: artist.map(str::to_string),
            title: title.map(str::to_string),
            ..Track::from_path(path)
        }
    }

    /// A folder of its own, so the sidecar lookup is not confused by
    /// whatever else the temp directory happens to hold.
    fn cover_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustamp-cover-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_track_with_no_cover_anywhere_reports_none() {
        let dir = cover_dir("bare");
        let track = dir.join("track.wav");
        write_wav(&track);
        assert_eq!(read_cover(&track), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_untagged_track_falls_back_to_the_cover_beside_it() {
        let dir = cover_dir("sidecar");
        let track = dir.join("track.wav");
        write_wav(&track);
        std::fs::write(dir.join("cover.jpg"), b"not really a jpeg").unwrap();
        assert_eq!(
            read_cover(&track).as_deref(),
            Some(&b"not really a jpeg"[..])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capitalised_sidecar_is_found_too() {
        let dir = cover_dir("caps");
        let track = dir.join("track.wav");
        write_wav(&track);
        // How plenty of ripping tools actually name it.
        std::fs::write(dir.join("Folder.JPG"), b"capitalised").unwrap();
        assert_eq!(read_cover(&track).as_deref(), Some(&b"capitalised"[..]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cover_beats_the_other_sidecar_names() {
        let dir = cover_dir("order");
        let track = dir.join("track.wav");
        write_wav(&track);
        std::fs::write(dir.join("folder.png"), b"folder").unwrap();
        std::fs::write(dir.join("cover.png"), b"cover").unwrap();
        assert_eq!(read_cover(&track).as_deref(), Some(&b"cover"[..]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_sidecar_is_not_a_cover() {
        let dir = cover_dir("empty");
        let track = dir.join("track.wav");
        write_wav(&track);
        std::fs::write(dir.join("cover.jpg"), b"").unwrap();
        assert_eq!(read_cover(&track), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_title_prefers_artist_and_title() {
        let t = track(Some("Air"), Some("La Femme d'Argent"), "/m/01.mp3");
        assert_eq!(t.display_title(), "Air - La Femme d'Argent");
    }

    #[test]
    fn display_title_falls_back_to_title_alone() {
        let t = track(None, Some("Untitled"), "/m/01.mp3");
        assert_eq!(t.display_title(), "Untitled");
    }

    #[test]
    fn display_title_falls_back_to_the_file_name() {
        let t = track(None, None, "/music/09 - Bonus Track.mp3");
        assert_eq!(t.display_title(), "09 - Bonus Track");
    }

    #[test]
    fn blank_tags_are_treated_as_missing() {
        let t = track(Some("   "), Some(""), "/music/track.flac");
        assert_eq!(t.display_title(), "track");
    }

    #[test]
    fn durations_format_the_way_the_playlist_column_does() {
        assert_eq!(format_duration(Duration::from_secs(5)), "0:05");
        assert_eq!(format_duration(Duration::from_secs(65)), "1:05");
        assert_eq!(format_duration(Duration::from_secs(600)), "10:00");
        assert_eq!(format_duration(Duration::from_secs(3_725)), "1:02:05");
    }

    #[test]
    fn an_unknown_duration_shows_as_dashes() {
        assert_eq!(Track::from_path("/a.mp3").duration_text(), "--:--");
    }

    #[test]
    fn unreadable_files_still_produce_a_track() {
        let t = read_metadata(Path::new("definitely-not-a-real-file.mp3"));
        assert_eq!(t.path, Path::new("definitely-not-a-real-file.mp3"));
        assert_eq!(t.display_title(), "definitely-not-a-real-file");
    }
}
