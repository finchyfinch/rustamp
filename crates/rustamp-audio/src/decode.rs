//! File decoding.
//!
//! Three kinds of file need three quite different treatments, and this module
//! hides all of them behind one "give me the next block of interleaved f32"
//! interface:
//!
//! * **Encoded audio** — MP3, AAC, ALAC, FLAC, Vorbis, WAV, AIFF, MP4, MKV,
//!   OGG, CAF — decoded by Symphonia.
//! * **Tracker modules** — MOD, S3M, XM, IT — which hold patterns and
//!   instrument samples, and are synthesised by [`crate::tracker`].
//! * **MIDI** — which holds no audio at all, and is synthesised from a
//!   SoundFont by [`crate::midi`].
//!
//! All three are pure Rust, so there is still nothing to install.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder as SymDecoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

#[derive(Debug)]
pub enum DecodeError {
    Io(std::io::Error),
    /// The container was read but holds no track we can decode.
    NoAudioTrack,
    Unsupported(String),
    Codec(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Io(e) => write!(f, "{e}"),
            DecodeError::NoAudioTrack => write!(f, "file contains no decodable audio track"),
            DecodeError::Unsupported(s) => write!(f, "unsupported format: {s}"),
            DecodeError::Codec(s) => write!(f, "decoder error: {s}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<std::io::Error> for DecodeError {
    fn from(e: std::io::Error) -> Self {
        DecodeError::Io(e)
    }
}

/// What the player needs to know about the open stream, mirroring the readout
/// across the top of the main window.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub duration: Option<Duration>,
    /// Average bitrate in kbps, derived from file size and duration.
    pub bitrate_kbps: Option<u32>,
    pub codec: String,
    /// The song's own name, for formats that carry one outside any tag — a
    /// tracker module's title, say.
    pub title: Option<String>,
}

impl TrackInfo {
    pub fn is_stereo(&self) -> bool {
        self.channels >= 2
    }
}

/// Extensions Symphonia decodes.
///
/// Deliberately limited to what it can actually handle — MPEG audio, AAC,
/// ALAC, FLAC, Vorbis, PCM and ADPCM — rather than everything that looks like
/// audio. Opus, Musepack, Monkey's Audio and WavPack are absent because
/// Symphonia has no decoder for them; listing them would only offer the user
/// files that fail to open.
pub const PCM_EXTENSIONS: &[&str] = &[
    "mp3", "mp2", "mp1", "m4a", "m4b", "mp4", "aac", "adts", "flac", "ogg", "oga", "wav", "wave",
    "aiff", "aif", "aifc", "mka", "webm", "caf",
];

/// Every extension the player will open, across all three backends.
///
/// MIDI is included even when no SoundFont is installed: the file is genuinely
/// playable once one is chosen, and hiding it would make the setting
/// undiscoverable.
pub fn supported_extensions() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = PCM_EXTENSIONS.to_vec();
    all.extend_from_slice(crate::tracker::EXTENSIONS);
    all.extend_from_slice(crate::midi::EXTENSIONS);
    all
}

/// True if the path's extension is one we expect to be able to play.
pub fn is_supported_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    supported_extensions().contains(&ext.as_str())
}

/// An open audio file, decoded a block at a time by Symphonia.
struct PcmDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    info: TrackInfo,
    sample_buf: Option<SampleBuffer<f32>>,
    /// Timestamp of the most recently decoded packet, in track time base units.
    position_ts: u64,
    finished: bool,
}

impl PcmDecoder {
    /// Open `path` and prepare its first decodable audio track.
    fn open(path: &Path) -> Result<PcmDecoder, DecodeError> {
        let file = File::open(path)?;
        let file_len = file.metadata().ok().map(|m| m.len());
        let stream = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions {
                    // Honour encoder padding/delay so gapless albums stay gapless.
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;

        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or(DecodeError::NoAudioTrack)?;
        let track_id = track.id;
        let params = track.codec_params.clone();

        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| DecodeError::Codec(e.to_string()))?;

        let sample_rate = params.sample_rate.unwrap_or(44_100);
        let channels = params.channels.map(|c| c.count() as u16).unwrap_or(2);
        let time_base = params.time_base;
        let duration = match (params.n_frames, time_base) {
            (Some(frames), Some(tb)) => {
                let t = tb.calc_time(frames);
                Some(Duration::from_secs_f64(t.seconds as f64 + t.frac))
            }
            // Without a frame count, fall back to the rate we do know.
            (Some(frames), None) => Some(Duration::from_secs_f64(
                frames as f64 / sample_rate.max(1) as f64,
            )),
            _ => None,
        };
        let bitrate_kbps = match (file_len, duration) {
            (Some(bytes), Some(d)) if d.as_secs_f64() > 0.5 => {
                Some(((bytes as f64 * 8.0) / d.as_secs_f64() / 1000.0).round() as u32)
            }
            _ => None,
        };

        Ok(PcmDecoder {
            format,
            decoder,
            track_id,
            time_base,
            info: TrackInfo {
                sample_rate,
                channels,
                duration,
                bitrate_kbps,
                codec: codec_name(params.codec),
                // Tags are read separately, by the library.
                title: None,
            },
            sample_buf: None,
            position_ts: 0,
            finished: false,
        })
    }

    fn info(&self) -> &TrackInfo {
        &self.info
    }

    /// Playback position of the last decoded block, in seconds.
    fn position_secs(&self) -> f64 {
        match self.time_base {
            Some(tb) => {
                let t = tb.calc_time(self.position_ts);
                t.seconds as f64 + t.frac
            }
            None => self.position_ts as f64 / self.info.sample_rate.max(1) as f64,
        }
    }

    fn is_finished(&self) -> bool {
        self.finished
    }

    /// Decode the next packet into interleaved `f32`.
    ///
    /// Returns `Ok(None)` at end of stream. Packets that fail to decode are
    /// skipped rather than ending playback: a single corrupt frame in the
    /// middle of an MP3 should cause a glitch, not stop the track.
    fn next_block(&mut self) -> Result<Option<&[f32]>, DecodeError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.finished = true;
                    return Ok(None);
                }
                Err(SymError::ResetRequired) => {
                    // A chained stream started; rebuild the decoder and go on.
                    self.rebuild_decoder()?;
                    continue;
                }
                Err(e) => {
                    self.finished = true;
                    return Err(DecodeError::Codec(e.to_string()));
                }
            };

            if packet.track_id() != self.track_id {
                continue;
            }
            self.position_ts = packet.ts();

            match self.decoder.decode(&packet) {
                Ok(audio) => {
                    let spec = *audio.spec();
                    let capacity = audio.capacity() as u64;
                    // Reallocate only when the format or block size changes.
                    let needs_new = match &self.sample_buf {
                        Some(b) => (b.capacity() as u64) < capacity * spec.channels.count() as u64,
                        None => true,
                    };
                    if needs_new {
                        self.sample_buf = Some(SampleBuffer::<f32>::new(capacity, spec));
                    }
                    self.info.sample_rate = spec.rate;
                    self.info.channels = spec.channels.count() as u16;

                    let buf = self.sample_buf.as_mut().expect("just allocated");
                    buf.copy_interleaved_ref(audio);
                    // Empty blocks are legal (e.g. fully trimmed by gapless
                    // padding); keep pulling packets rather than reporting EOF.
                    if buf.len() == 0 {
                        continue;
                    }
                    return Ok(Some(self.sample_buf.as_ref().unwrap().samples()));
                }
                Err(SymError::DecodeError(_)) => continue, // skip a bad frame
                Err(SymError::ResetRequired) => {
                    self.rebuild_decoder()?;
                    continue;
                }
                Err(e) => {
                    self.finished = true;
                    return Err(DecodeError::Codec(e.to_string()));
                }
            }
        }
    }

    fn rebuild_decoder(&mut self) -> Result<(), DecodeError> {
        let params = self
            .format
            .tracks()
            .iter()
            .find(|t| t.id == self.track_id)
            .map(|t| t.codec_params.clone())
            .ok_or(DecodeError::NoAudioTrack)?;
        self.decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| DecodeError::Codec(e.to_string()))?;
        self.sample_buf = None;
        Ok(())
    }

    /// Seek to `secs` from the start of the track.
    fn seek(&mut self, secs: f64) -> Result<(), DecodeError> {
        let secs = secs.max(0.0);
        let time = Time::new(secs as u64, secs.fract());
        match self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track_id),
            },
        ) {
            Ok(seeked) => {
                self.position_ts = seeked.actual_ts;
                self.finished = false;
                // The decoder's inter-frame state is meaningless after a jump.
                self.decoder.reset();
                Ok(())
            }
            Err(SymError::Unsupported(_)) | Err(SymError::SeekError(_)) => {
                Err(DecodeError::Unsupported("stream is not seekable".into()))
            }
            Err(e) => Err(DecodeError::Codec(e.to_string())),
        }
    }
}

/// Settings the decoders need that come from the player's configuration.
#[derive(Clone, Debug, Default)]
pub struct DecodeOptions {
    /// SoundFont for MIDI playback. When `None`, the well-known locations are
    /// searched instead.
    pub soundfont: Option<PathBuf>,
    /// Extra directories to look in for a SoundFont, such as the player's own
    /// configuration folder.
    pub soundfont_search: Vec<PathBuf>,
}

enum Backend {
    Pcm(Box<PcmDecoder>),
    Tracker(Box<crate::tracker::TrackerDecoder>),
    Midi(Box<crate::midi::MidiDecoder>),
}

/// An open file of any supported kind, decoded a block at a time.
pub struct Decoder {
    backend: Backend,
}

impl Decoder {
    /// Open `path`, choosing a backend from its extension.
    pub fn open(path: &Path) -> Result<Decoder, DecodeError> {
        Decoder::open_with(path, &DecodeOptions::default())
    }

    /// Open `path` with explicit options, which MIDI needs for its SoundFont.
    pub fn open_with(path: &Path, options: &DecodeOptions) -> Result<Decoder, DecodeError> {
        let backend = if crate::tracker::handles(path) {
            Backend::Tracker(Box::new(crate::tracker::TrackerDecoder::open(path)?))
        } else if crate::midi::handles(path) {
            let soundfont = crate::midi::find_soundfont(
                options.soundfont.as_deref(),
                &options.soundfont_search,
            )
            .ok_or_else(|| DecodeError::Unsupported(crate::midi::missing_soundfont_message()))?;
            Backend::Midi(Box::new(crate::midi::MidiDecoder::open(path, &soundfont)?))
        } else {
            Backend::Pcm(Box::new(PcmDecoder::open(path)?))
        };
        Ok(Decoder { backend })
    }

    pub fn info(&self) -> &TrackInfo {
        match &self.backend {
            Backend::Pcm(d) => d.info(),
            Backend::Tracker(d) => d.info(),
            Backend::Midi(d) => d.info(),
        }
    }

    /// Playback position of the last decoded block, in seconds.
    pub fn position_secs(&self) -> f64 {
        match &self.backend {
            Backend::Pcm(d) => d.position_secs(),
            Backend::Tracker(d) => d.position_secs(),
            Backend::Midi(d) => d.position_secs(),
        }
    }

    pub fn is_finished(&self) -> bool {
        match &self.backend {
            Backend::Pcm(d) => d.is_finished(),
            Backend::Tracker(d) => d.is_finished(),
            Backend::Midi(d) => d.is_finished(),
        }
    }

    /// The next block of interleaved `f32`, or `None` at end of stream.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, DecodeError> {
        match &mut self.backend {
            Backend::Pcm(d) => d.next_block(),
            Backend::Tracker(d) => d.next_block(),
            Backend::Midi(d) => d.next_block(),
        }
    }

    /// Seek to `secs` from the start of the track.
    pub fn seek(&mut self, secs: f64) -> Result<(), DecodeError> {
        match &mut self.backend {
            Backend::Pcm(d) => d.seek(secs),
            Backend::Tracker(d) => d.seek(secs),
            Backend::Midi(d) => d.seek(secs),
        }
    }
}

fn codec_name(codec: symphonia::core::codecs::CodecType) -> String {
    symphonia::default::get_codecs()
        .get_codec(codec)
        .map(|d| d.short_name.to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Write a 16-bit PCM WAV so the decoder has something real to open.
    fn write_wav(path: &Path, sample_rate: u32, channels: u16, frames: usize) {
        let bytes_per_frame = channels as usize * 2;
        let data_len = (frames * bytes_per_frame) as u32;
        let mut f = File::create(path).unwrap();
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&sample_rate.to_le_bytes()).unwrap();
        f.write_all(&(sample_rate * bytes_per_frame as u32).to_le_bytes())
            .unwrap();
        f.write_all(&(bytes_per_frame as u16).to_le_bytes())
            .unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for i in 0..frames {
            let v = ((std::f32::consts::TAU * 440.0 * i as f32 / sample_rate as f32).sin()
                * 16_000.0) as i16;
            for _ in 0..channels {
                f.write_all(&v.to_le_bytes()).unwrap();
            }
        }
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("rustamp-test-{}-{name}", std::process::id()));
        p
    }

    #[test]
    fn recognises_the_extensions_we_advertise() {
        assert!(is_supported_extension(Path::new("song.mp3")));
        assert!(is_supported_extension(Path::new("song.FLAC")));
        assert!(is_supported_extension(Path::new("/a/b/track.m4a")));
        assert!(!is_supported_extension(Path::new("cover.jpg")));
        assert!(!is_supported_extension(Path::new("no-extension")));
    }

    #[test]
    fn tracker_modules_and_midi_are_supported_too() {
        for name in ["song.mod", "song.s3m", "song.xm", "song.it", "song.mid"] {
            assert!(is_supported_extension(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_backends_do_not_claim_each_others_extensions() {
        for ext in PCM_EXTENSIONS {
            let path = PathBuf::from(format!("song.{ext}"));
            assert!(!crate::tracker::handles(&path), "tracker claimed .{ext}");
            assert!(!crate::midi::handles(&path), "midi claimed .{ext}");
        }
        for ext in crate::tracker::EXTENSIONS {
            assert!(
                !PCM_EXTENSIONS.contains(ext),
                "Symphonia and the tracker both claim .{ext}"
            );
        }
    }

    #[test]
    fn the_supported_list_covers_every_backend_without_duplicates() {
        let all = supported_extensions();
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len(), "an extension is listed twice");
        for ext in ["mp3", "flac", "mod", "s3m", "xm", "it", "mid"] {
            assert!(all.contains(&ext), "{ext} missing from the supported list");
        }
    }

    #[test]
    fn opening_midi_without_a_soundfont_explains_what_to_do() {
        let mut path = std::env::temp_dir();
        path.push(format!("rustamp-nosf-{}.mid", std::process::id()));
        std::fs::write(&path, b"MThd").unwrap();
        // Point the search somewhere that certainly holds no SoundFont.
        let options = DecodeOptions {
            soundfont: Some(PathBuf::from("/definitely/not/here.sf2")),
            soundfont_search: vec![PathBuf::from("/definitely/not/a/directory")],
        };
        // On a machine that happens to have a system SoundFont this opens far
        // enough to reject the junk MIDI instead; either way it must not
        // succeed, and must not panic.
        assert!(Decoder::open_with(&path, &options).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn opens_a_wav_and_reports_its_format() {
        let path = temp_path("format.wav");
        write_wav(&path, 44_100, 2, 44_100);
        let dec = Decoder::open(&path).unwrap();
        let info = dec.info().clone();
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.channels, 2);
        assert!(info.is_stereo());
        let secs = info.duration.unwrap().as_secs_f64();
        assert!((secs - 1.0).abs() < 0.05, "duration was {secs}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decodes_every_frame_and_then_reports_end_of_stream() {
        let path = temp_path("decode.wav");
        write_wav(&path, 44_100, 2, 10_000);
        let mut dec = Decoder::open(&path).unwrap();
        let mut total = 0usize;
        while let Some(block) = dec.next_block().unwrap() {
            total += block.len();
        }
        assert_eq!(total, 10_000 * 2, "expected every interleaved sample");
        assert!(dec.is_finished());
        assert!(
            dec.next_block().unwrap().is_none(),
            "stays at end of stream"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decoded_audio_is_normalised_to_plus_minus_one() {
        let path = temp_path("range.wav");
        write_wav(&path, 44_100, 1, 4_000);
        let mut dec = Decoder::open(&path).unwrap();
        let mut peak = 0f32;
        while let Some(block) = dec.next_block().unwrap() {
            for s in block {
                peak = peak.max(s.abs());
            }
        }
        // 16000/32768 of full scale.
        assert!((peak - 0.488).abs() < 0.02, "peak was {peak}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn seeking_moves_the_reported_position() {
        let path = temp_path("seek.wav");
        write_wav(&path, 44_100, 2, 44_100 * 5);
        let mut dec = Decoder::open(&path).unwrap();
        dec.next_block().unwrap();
        assert!(dec.position_secs() < 0.5);
        dec.seek(3.0).unwrap();
        dec.next_block().unwrap();
        let pos = dec.position_secs();
        assert!((pos - 3.0).abs() < 0.2, "landed at {pos}s, expected 3s");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn seeking_back_to_zero_replays_the_track() {
        let path = temp_path("rewind.wav");
        write_wav(&path, 44_100, 1, 20_000);
        let mut dec = Decoder::open(&path).unwrap();
        while dec.next_block().unwrap().is_some() {}
        assert!(dec.is_finished());
        dec.seek(0.0).unwrap();
        assert!(
            !dec.is_finished(),
            "seek should clear the end-of-stream flag"
        );
        assert!(dec.next_block().unwrap().is_some());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_file_is_an_io_error() {
        match Decoder::open(Path::new("definitely-not-here.mp3")) {
            Err(DecodeError::Io(_)) => {}
            Err(other) => panic!("expected an IO error, got {other}"),
            Ok(_) => panic!("opened a file that does not exist"),
        }
    }

    #[test]
    fn a_non_audio_file_is_rejected_rather_than_played_as_noise() {
        let path = temp_path("junk.mp3");
        std::fs::write(&path, vec![0u8; 4096]).unwrap();
        assert!(Decoder::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
