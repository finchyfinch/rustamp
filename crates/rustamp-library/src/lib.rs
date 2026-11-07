pub mod collection;
pub mod library;
pub mod playlist;
pub mod queue;
pub mod track;

pub use collection::Added;
pub use library::{Library, Scan, ScanEvent, ScanResult, AUDIO_EXTENSIONS};
pub use playlist::{is_playlist_path, Playlist, PlaylistFormat};
pub use queue::{PlayQueue, RepeatMode};
pub use track::{
    format_duration, read_cover, read_details, read_metadata, write_tags, FileDetails, TagError,
    TagFields, Track,
};
