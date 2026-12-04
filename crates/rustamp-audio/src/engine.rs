//! The playback engine.
//!
//! Three threads are involved:
//!
//! * the **UI thread** holds an [`Engine`] and only ever sends commands or
//!   reads atomics, so it never blocks on audio;
//! * a **worker thread** owns the decoder, the equalizer, the resampler and
//!   the output stream, and keeps a ring buffer topped up;
//! * the **audio callback**, owned by cpal, drains that ring, applies volume
//!   and balance, and publishes samples to the visualiser tap.
//!
//! Only the callback is real-time critical, and everything it touches is
//! either the lock-free ring or a relaxed atomic.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::decode::{DecodeOptions, Decoder, TrackInfo};
use crate::eq::EqSettings;
use crate::pipeline::{Event as PipelineEvent, Flushed, Handoff, Pipeline, Source};
use crate::ring;
use crate::vis::VisTap;

/// How much decoded audio to keep buffered ahead of the output, in samples per
/// channel. About 350 ms at 48 kHz: enough to ride out a slow disk, short
/// enough that a seek feels immediate.
const RING_FRAMES: usize = 16_384;

/// How long the worker sleeps when it has nothing to do.
const IDLE_SLEEP: Duration = Duration::from_millis(4);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

impl PlaybackState {
    fn to_u8(self) -> u8 {
        match self {
            PlaybackState::Stopped => 0,
            PlaybackState::Playing => 1,
            PlaybackState::Paused => 2,
        }
    }

    fn from_u8(v: u8) -> PlaybackState {
        match v {
            1 => PlaybackState::Playing,
            2 => PlaybackState::Paused,
            _ => PlaybackState::Stopped,
        }
    }
}

/// An output device the user can pick in Options -> Playback device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Stable across restarts and reconnections, so this is what we persist.
    pub id: String,
    /// Human-readable, for the menu.
    pub name: String,
    pub is_default: bool,
}

fn device_id_string(device: &cpal::Device) -> Option<String> {
    device.id().ok().map(|id| id.to_string())
}

fn device_display_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Unknown device".to_string())
}

/// Enumerate the output devices of the default host.
///
/// Returns an empty list rather than an error when a machine has no working
/// audio output; the player stays usable and reports the problem on play.
pub fn output_devices() -> Vec<AudioDevice> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|d| device_id_string(&d));
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out: Vec<AudioDevice> = Vec::new();
    for device in devices {
        // Skip devices that cannot describe an output config; they are not
        // usable and only clutter the menu.
        if device.default_output_config().is_err() {
            continue;
        }
        let Some(id) = device_id_string(&device) else {
            continue;
        };
        if out.iter().any(|d| d.id == id) {
            continue;
        }
        let is_default = Some(&id) == default_id.as_ref();
        out.push(AudioDevice {
            id,
            name: device_display_name(&device),
            is_default,
        });
    }
    out
}

/// Resolve a persisted device id, falling back to the system default when the
/// device has been unplugged since it was chosen.
fn resolve_device(host: &cpal::Host, id: Option<&String>) -> Option<cpal::Device> {
    if let Some(id) = id {
        if let Ok(parsed) = id.parse::<cpal::DeviceId>() {
            if let Some(device) = host.device_by_id(&parsed) {
                return Some(device);
            }
        }
    }
    host.default_output_device()
}

enum Command {
    Load { path: PathBuf, autoplay: bool },
    Play,
    Pause,
    Stop,
    Seek(f64),
    SetEq(EqSettings),
    SetDevice(Option<String>),
    ReopenOutput,
    SetDecodeOptions(Box<DecodeOptions>),
    SetNext(Option<PathBuf>),
    SetCrossfade(Duration),
    FadeOut(Duration),
    Shutdown,
}

/// State shared between the UI, the worker and the audio callback.
struct Shared {
    state: AtomicU8,
    /// Linear amplitude, 0.0 ..= 1.0.
    volume: AtomicU32,
    /// -100 (hard left) ..= 100 (hard right).
    balance: AtomicI32,
    position_ms: AtomicU64,
    /// The track time the position clock counts from: the start of the
    /// track, or the point last sought to.
    base_ms: AtomicU64,
    /// Frames the output has actually played, counted in the audio callback.
    /// It only ever grows; the worker measures the position from where it
    /// stood when the clock last started.
    played_frames: AtomicU64,
    /// A fade-out in progress: its length in frames, and how many are left.
    /// The callback counts it down and raises `fade_done` at silence.
    fade_total: AtomicU64,
    fade_left: AtomicU64,
    fade_done: AtomicBool,
    /// The track playback moved on to by itself, for the UI to follow.
    moved_on: Mutex<Option<PathBuf>>,
    /// 0 means "unknown", e.g. a stream without a duration.
    duration_ms: AtomicU64,
    sample_rate: AtomicU32,
    channels: AtomicU32,
    bitrate_kbps: AtomicU32,
    /// Set when a track reaches its end on its own, so the playlist advances.
    ended: AtomicBool,
    /// Bumped on every successful load, so the UI can tell tracks apart.
    generation: AtomicU64,
    last_error: Mutex<Option<String>>,
    vis: VisTap,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            state: AtomicU8::new(PlaybackState::Stopped.to_u8()),
            volume: AtomicU32::new(1.0f32.to_bits()),
            balance: AtomicI32::new(0),
            position_ms: AtomicU64::new(0),
            base_ms: AtomicU64::new(0),
            played_frames: AtomicU64::new(0),
            fade_total: AtomicU64::new(0),
            fade_left: AtomicU64::new(0),
            fade_done: AtomicBool::new(false),
            moved_on: Mutex::new(None),
            duration_ms: AtomicU64::new(0),
            sample_rate: AtomicU32::new(0),
            channels: AtomicU32::new(2),
            bitrate_kbps: AtomicU32::new(0),
            ended: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            last_error: Mutex::new(None),
            vis: VisTap::new(),
        }
    }

    fn set_error(&self, message: String) {
        if let Ok(mut slot) = self.last_error.lock() {
            *slot = Some(message);
        }
    }
}

/// The handle the rest of the application uses to drive playback.
pub struct Engine {
    tx: Sender<Command>,
    shared: Arc<Shared>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Start the worker thread. The output stream is opened lazily on the
    /// first load, so constructing an `Engine` never fails.
    pub fn new() -> Engine {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared::new());
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("rustamp-audio".into())
            .spawn(move || Worker::new(worker_shared, rx).run())
            .ok();
        Engine { tx, shared, worker }
    }

    fn send(&self, cmd: Command) {
        // A dead worker means we are shutting down; dropping the command is
        // the right response, not a panic.
        let _ = self.tx.send(cmd);
    }

    /// Open `path`, replacing whatever is loaded.
    pub fn load(&self, path: impl AsRef<Path>, autoplay: bool) {
        self.send(Command::Load {
            path: path.as_ref().to_path_buf(),
            autoplay,
        });
    }

    pub fn play(&self) {
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Play if paused or stopped, pause if playing.
    pub fn toggle_play_pause(&self) {
        match self.state() {
            PlaybackState::Playing => self.pause(),
            _ => self.play(),
        }
    }

    pub fn seek(&self, secs: f64) {
        self.send(Command::Seek(secs.max(0.0)));
    }

    pub fn set_equalizer(&self, settings: EqSettings) {
        self.send(Command::SetEq(settings));
    }

    /// Throw away the output stream and open a new one on whatever device is
    /// current, keeping the position and whether it was playing.
    ///
    /// Needed when the route changes underneath a running stream - unplugging
    /// from a car, say. The stream stays bound to the device it was opened
    /// on, so it keeps consuming samples into a device that is no longer
    /// there and the music plays on in silence. `set_device` cannot be used
    /// for this: it does nothing when the id has not changed, and the id
    /// here is still "the default".
    pub fn reopen_output(&self) {
        self.send(Command::ReopenOutput);
    }

    /// Switch output device by name, or `None` for the system default.
    pub fn set_device(&self, name: Option<String>) {
        self.send(Command::SetDevice(name));
    }

    /// Set the options the decoders need, such as the MIDI SoundFont.
    ///
    /// Applies to the next track loaded; whatever is playing keeps the
    /// settings it was opened with.
    pub fn set_decode_options(&self, options: DecodeOptions) {
        self.send(Command::SetDecodeOptions(Box::new(options)));
    }

    pub fn state(&self) -> PlaybackState {
        PlaybackState::from_u8(self.shared.state.load(Ordering::Relaxed))
    }

    /// Linear amplitude in 0.0..=1.0.
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// -100 (hard left) ..= 100 (hard right).
    pub fn balance(&self) -> i32 {
        self.shared.balance.load(Ordering::Relaxed)
    }

    pub fn set_balance(&self, balance: i32) {
        self.shared
            .balance
            .store(balance.clamp(-100, 100), Ordering::Relaxed);
    }

    pub fn position(&self) -> Duration {
        Duration::from_millis(self.shared.position_ms.load(Ordering::Relaxed))
    }

    /// `None` when the stream has no known length.
    pub fn duration(&self) -> Option<Duration> {
        match self.shared.duration_ms.load(Ordering::Relaxed) {
            0 => None,
            ms => Some(Duration::from_millis(ms)),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.shared.sample_rate.load(Ordering::Relaxed)
    }

    pub fn channels(&self) -> u32 {
        self.shared.channels.load(Ordering::Relaxed)
    }

    pub fn bitrate_kbps(&self) -> u32 {
        self.shared.bitrate_kbps.load(Ordering::Relaxed)
    }

    /// Identifier for the currently loaded track, bumped on each load.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Relaxed)
    }

    /// The visualiser tap, for driving the spectrum analyser and meters.
    pub fn vis_tap(&self) -> &VisTap {
        &self.shared.vis
    }

    /// True exactly once per track that played through to its end, so the
    /// caller can advance the playlist.
    pub fn take_track_ended(&self) -> bool {
        self.shared.ended.swap(false, Ordering::Relaxed)
    }

    /// The most recent failure, consumed by reading it.
    pub fn take_error(&self) -> Option<String> {
        self.shared
            .last_error
            .lock()
            .ok()
            .and_then(|mut e| e.take())
    }

    /// The track to play after this one, so it can be crossfaded into or
    /// started without a gap. `None` when playback should stop at the end.
    pub fn set_next(&self, path: Option<PathBuf>) {
        self.send(Command::SetNext(path));
    }

    /// How long consecutive tracks overlap. Zero plays them back to back,
    /// still without a gap.
    pub fn set_crossfade(&self, duration: Duration) {
        self.send(Command::SetCrossfade(duration));
    }

    /// Fade to silence over `duration`, then stop.
    pub fn fade_out(&self, duration: Duration) {
        self.send(Command::FadeOut(duration));
    }

    /// The track playback moved on to by itself — the one given to
    /// [`set_next`](Self::set_next) — reported once, when it is heard.
    pub fn take_moved_on(&self) -> Option<PathBuf> {
        self.shared.moved_on.lock().ok().and_then(|mut m| m.take())
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The output half: a cpal stream plus the producer feeding it.
struct Output {
    _stream: cpal::Stream,
    producer: ring::Producer,
    sample_rate: u32,
    channels: usize,
}

struct Worker {
    shared: Arc<Shared>,
    rx: Receiver<Command>,
    output: Option<Output>,
    /// The tracks being decoded, mixed and equalized for the output.
    pipeline: Pipeline,
    eq_settings: EqSettings,
    device_id: Option<String>,
    decode_options: DecodeOptions,
    /// The track to follow this one, as the UI last said.
    next: Option<PathBuf>,
    /// How long consecutive tracks overlap; zero plays them back to back.
    crossfade: Duration,
    /// The output's frame count where the position clock last started, from
    /// the track time in `shared.base_ms`.
    mark: u64,
}

impl Worker {
    fn new(shared: Arc<Shared>, rx: Receiver<Command>) -> Worker {
        Worker {
            shared,
            rx,
            output: None,
            pipeline: Pipeline::new(44_100, 2),
            eq_settings: EqSettings::default(),
            device_id: None,
            decode_options: DecodeOptions::default(),
            next: None,
            crossfade: Duration::ZERO,
            mark: 0,
        }
    }

    fn state(&self) -> PlaybackState {
        PlaybackState::from_u8(self.shared.state.load(Ordering::Relaxed))
    }

    fn set_state(&self, state: PlaybackState) {
        self.shared.state.store(state.to_u8(), Ordering::Relaxed);
    }

    /// Frames the output has played since the engine started.
    fn played(&self) -> u64 {
        self.shared.played_frames.load(Ordering::Relaxed)
    }

    fn run(mut self) {
        loop {
            // Drain every queued command before doing any work.
            loop {
                match self.rx.try_recv() {
                    Ok(Command::Shutdown) => return,
                    Ok(cmd) => self.handle(cmd),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }

            if self.state() == PlaybackState::Playing {
                self.pump();
                self.update_position();
                // A fade-out has reached silence.
                if self.shared.fade_done.swap(false, Ordering::Relaxed) {
                    self.stop();
                }
                // Sleep only when the buffer is comfortably full, so decoding
                // keeps ahead without spinning a core.
                if self.buffer_is_healthy() {
                    std::thread::sleep(IDLE_SLEEP);
                }
            } else {
                // Idle: block until something happens rather than polling.
                match self.rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Command::Shutdown) => return,
                    Ok(cmd) => self.handle(cmd),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Load { path, autoplay } => self.load(&path, autoplay),
            Command::Play => self.play(),
            Command::Pause => {
                if self.state() == PlaybackState::Playing {
                    self.set_state(PlaybackState::Paused);
                    if let Some(out) = &self.output {
                        let _ = out._stream.pause();
                    }
                }
            }
            Command::Stop => self.stop(),
            Command::Seek(secs) => self.seek(secs),
            Command::SetEq(settings) => {
                self.eq_settings = settings.clamped();
                self.pipeline.eq_mut().set_settings(self.eq_settings);
            }
            Command::SetDecodeOptions(options) => self.decode_options = *options,
            Command::SetNext(path) => self.next = path,
            Command::SetCrossfade(duration) => self.crossfade = duration,
            Command::FadeOut(duration) => self.fade_out(duration),
            Command::SetDevice(id) => {
                if self.device_id == id {
                    return;
                }
                self.device_id = id;
                self.rebuild_output();
            }
            Command::ReopenOutput => self.rebuild_output(),
            Command::Shutdown => {}
        }
    }

    fn load(&mut self, path: &Path, autoplay: bool) {
        self.stop();
        let decoder = match Decoder::open_with(path, &self.decode_options) {
            Ok(decoder) => decoder,
            Err(e) => {
                self.shared.set_error(format!("{}: {e}", path.display()));
                self.pipeline.clear_track();
                return;
            }
        };
        let info = decoder.info().clone();
        self.publish_track(&info);

        // Reopen the output so it matches the new track's rate where the
        // device allows it, avoiding needless resampling. A track that
        // follows on by itself keeps the output as it is, so it can follow
        // without a gap.
        self.output = None;
        if let Err(message) = self.open_output(info.sample_rate, info.channels) {
            self.shared.set_error(message);
            self.pipeline.clear_track();
            return;
        }
        let (rate, channels) = self.output_format();
        self.pipeline
            .set_track(Source::new(path, decoder, rate, channels));
        self.restart_clock(0.0);
        if autoplay {
            self.play();
        }
    }

    /// Show `info` as the track playing, and bump the generation so the UI
    /// refreshes its readout.
    fn publish_track(&self, info: &TrackInfo) {
        self.shared
            .sample_rate
            .store(info.sample_rate, Ordering::Relaxed);
        self.shared
            .channels
            .store(info.channels as u32, Ordering::Relaxed);
        self.shared
            .bitrate_kbps
            .store(info.bitrate_kbps.unwrap_or(0), Ordering::Relaxed);
        self.shared.duration_ms.store(
            info.duration.map(|d| d.as_millis() as u64).unwrap_or(0),
            Ordering::Relaxed,
        );
        self.shared.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn output_format(&self) -> (u32, usize) {
        self.output
            .as_ref()
            .map_or((44_100, 2), |out| (out.sample_rate, out.channels))
    }

    /// Start the position clock again at `secs`, counting from whatever the
    /// output plays next.
    fn restart_clock(&mut self, secs: f64) {
        let ms = (secs * 1000.0) as u64;
        self.mark = self.played();
        self.shared.base_ms.store(ms, Ordering::Relaxed);
        self.shared.position_ms.store(ms, Ordering::Relaxed);
    }

    /// The output has reached a track that followed on by itself: show it,
    /// and tell the UI playback moved on without being asked.
    fn adopt(&mut self, handoff: Handoff) {
        self.publish_track(&handoff.info);
        self.mark = handoff.frame;
        self.shared.base_ms.store(0, Ordering::Relaxed);
        if let Ok(mut slot) = self.shared.moved_on.lock() {
            *slot = Some(handoff.path);
        }
    }

    /// After dropping unheard audio: a next track that was fading in is
    /// still to come, and one that had already taken over is now playing.
    fn after_flush(&mut self, flushed: Flushed) {
        if self.next.is_none() {
            self.next = flushed.next;
        }
        if let Some(handoff) = flushed.adopted {
            self.adopt(handoff);
        }
    }

    fn play(&mut self) {
        let Some(info) = self.pipeline.current_info() else {
            return;
        };
        if self.output.is_none() {
            if let Err(message) = self.open_output(info.sample_rate, info.channels) {
                self.shared.set_error(message);
                return;
            }
        }
        if let Some(out) = &self.output {
            if out._stream.play().is_err() {
                self.shared
                    .set_error("could not start the output stream".into());
                return;
            }
        }
        self.set_state(PlaybackState::Playing);
    }

    fn stop(&mut self) {
        self.set_state(PlaybackState::Stopped);
        if let Some(out) = &mut self.output {
            let _ = out._stream.pause();
            out.producer.clear();
        }
        self.cancel_fade();
        self.shared.vis.clear();
        // Everything queued went with the ring; rewind to the top of the
        // track. The stream is paused, so nothing stale is counted.
        let played = self.played();
        let (flushed, result) = self.pipeline.seek(0.0, played);
        self.after_flush(flushed);
        if let Err(e) = result {
            self.shared.set_error(e.to_string());
        }
        self.restart_clock(0.0);
    }

    fn seek(&mut self, secs: f64) {
        if !self.pipeline.has_track() {
            return;
        }
        // Drop buffered audio from before the jump. Pausing the stream first
        // keeps the callback out of the ring while it is reset — and out of
        // the position clock, which restarts at the new point before any of
        // the new audio can be counted.
        let playing = self.state() == PlaybackState::Playing;
        if let Some(out) = &mut self.output {
            if playing {
                let _ = out._stream.pause();
            }
            out.producer.clear();
        }
        self.cancel_fade();
        let played = self.played();
        let (flushed, result) = self.pipeline.seek(secs, played);
        self.after_flush(flushed);
        if let Err(e) = result {
            self.shared.set_error(e.to_string());
        }
        self.restart_clock(secs);
        if playing {
            if let Some(out) = &self.output {
                let _ = out._stream.play();
            }
        }
    }

    /// Fade to silence over `duration`, then stop. The audio callback does
    /// the fading, so it starts at once rather than after what is queued.
    fn fade_out(&mut self, duration: Duration) {
        let Some(out) = &self.output else {
            return;
        };
        if self.state() != PlaybackState::Playing {
            self.stop();
            return;
        }
        let frames = ((duration.as_secs_f64() * out.sample_rate as f64) as u64).max(1);
        self.shared.fade_left.store(frames, Ordering::Relaxed);
        self.shared.fade_total.store(frames, Ordering::Release);
    }

    fn cancel_fade(&self) {
        self.shared.fade_total.store(0, Ordering::Release);
        self.shared.fade_left.store(0, Ordering::Relaxed);
        self.shared.fade_done.store(false, Ordering::Relaxed);
    }

    /// Ring occupancy above which the worker can afford to sleep.
    fn buffer_is_healthy(&self) -> bool {
        match &self.output {
            Some(out) => out.producer.free() < out.producer.capacity() / 4,
            None => true,
        }
    }

    /// Decode, mix, equalize and queue until the ring is full.
    fn pump(&mut self) {
        let Some(out) = self.output.as_mut() else {
            return;
        };
        let events = self.pipeline.fill(
            &mut out.producer,
            self.next.as_deref(),
            self.crossfade,
            &self.decode_options,
        );
        for event in events {
            match event {
                PipelineEvent::Error(message) => self.shared.set_error(message),
                PipelineEvent::TookNext => self.next = None,
                PipelineEvent::Ended => {
                    // The track is genuinely over.
                    self.shared.ended.store(true, Ordering::Relaxed);
                    self.set_state(PlaybackState::Stopped);
                    self.shared.vis.clear();
                }
            }
        }
    }

    fn update_position(&mut self) {
        let Some(out) = self.output.as_ref() else {
            return;
        };
        let rate = out.sample_rate;
        let played = self.played();
        // The output has reached a track that followed on by itself.
        while let Some(handoff) = self.pipeline.heard(played) {
            self.adopt(handoff);
        }
        let ms = audible_ms(
            self.shared.base_ms.load(Ordering::Relaxed),
            played.saturating_sub(self.mark),
            rate,
        );
        self.shared.position_ms.store(ms, Ordering::Relaxed);
    }

    /// Throw the output stream away and open a fresh one, keeping the
    /// position and whether it was playing.
    fn rebuild_output(&mut self) {
        let was_playing = self.state() == PlaybackState::Playing;
        let position = self.shared.position_ms.load(Ordering::Relaxed) as f64 / 1000.0;
        self.output = None;
        let Some(info) = self.pipeline.current_info() else {
            // Nothing loaded: the next load opens a stream anyway.
            return;
        };
        if self.open_output(info.sample_rate, info.channels).is_ok() {
            self.seek(position);
            if was_playing {
                self.play();
            }
        }
    }

    /// Open (or reopen) the cpal stream, preferring the given rate.
    fn open_output(&mut self, wanted_rate: u32, wanted_channels: u16) -> Result<(), String> {
        let host = cpal::default_host();
        // A remembered device that is no longer present should not stop
        // playback; resolve_device falls back to the system default.
        let device = resolve_device(&host, self.device_id.as_ref())
            .ok_or_else(|| "no audio output device is available".to_string())?;

        let default_config = device
            .default_output_config()
            .map_err(|e| format!("output device has no usable configuration: {e}"))?;
        let wanted_channels = wanted_channels.clamp(1, 2);

        let config = pick_config(&device, wanted_rate, wanted_channels)
            .unwrap_or_else(|| default_config.clone());
        let sample_format = config.sample_format();
        let config: cpal::StreamConfig = config.into();
        let channels = config.channels as usize;
        let sample_rate = config.sample_rate;

        let (producer, consumer) = ring::channel(RING_FRAMES * channels);
        let shared = Arc::clone(&self.shared);
        let stream = build_stream(&device, &config, sample_format, consumer, shared, channels)
            .map_err(|e| format!("could not open the audio output: {e}"))?;

        self.output = Some(Output {
            _stream: stream,
            producer,
            sample_rate,
            channels,
        });
        // Everything after the decoders now works in the output's format.
        let played = self.played();
        let flushed = self.pipeline.reformat(sample_rate, channels, played);
        self.after_flush(flushed);
        self.pipeline.eq_mut().set_settings(self.eq_settings);
        Ok(())
    }
}

/// Find a supported configuration at `rate` with `channels`, if the device has
/// one. Falls back to any config that supports the rate.
fn pick_config(
    device: &cpal::Device,
    rate: u32,
    channels: u16,
) -> Option<cpal::SupportedStreamConfig> {
    let supported: Vec<_> = device.supported_output_configs().ok()?.collect();
    let in_range = |c: &cpal::SupportedStreamConfigRange| {
        c.min_sample_rate() <= rate && rate <= c.max_sample_rate()
    };
    // Prefer f32 at exactly the requested channel count and rate.
    let exact = supported
        .iter()
        .filter(|c| c.channels() == channels && in_range(c))
        .max_by_key(|c| (c.sample_format() == cpal::SampleFormat::F32) as u8);
    if let Some(c) = exact {
        return Some(c.clone().with_sample_rate(rate));
    }
    // Otherwise any config that covers the rate, preferring stereo.
    let any = supported.iter().filter(|c| in_range(c)).max_by_key(|c| {
        (
            c.channels().min(2),
            (c.sample_format() == cpal::SampleFormat::F32) as u8,
        )
    })?;
    Some(any.clone().with_sample_rate(rate))
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    consumer: ring::Consumer,
    shared: Arc<Shared>,
    channels: usize,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let err_shared = Arc::clone(&shared);
    let on_error = move |e: cpal::StreamError| {
        err_shared.set_error(format!("audio output error: {e}"));
    };

    // One closure body, reused for each sample format cpal might hand us.
    macro_rules! stream {
        ($sample:ty) => {{
            let mut consumer = consumer;
            let mut scratch: Vec<f32> = Vec::new();
            device.build_output_stream(
                config,
                move |out: &mut [$sample], _: &cpal::OutputCallbackInfo| {
                    scratch.resize(out.len(), 0.0);
                    pull(&mut consumer, &mut scratch, channels, &shared);
                    // The visualisers see the music before volume and fades,
                    // as Winamp's did: turning it down does not shrink them.
                    shared.vis.publish(&scratch, channels);
                    apply_gain(&mut scratch, channels, &shared);
                    apply_fade(&mut scratch, channels, &shared);
                    for (dst, src) in out.iter_mut().zip(scratch.iter()) {
                        *dst = cpal::Sample::from_sample(*src);
                    }
                },
                on_error,
                None,
            )
        }};
    }

    match format {
        cpal::SampleFormat::F32 => stream!(f32),
        cpal::SampleFormat::I16 => stream!(i16),
        cpal::SampleFormat::U16 => stream!(u16),
        cpal::SampleFormat::I32 => stream!(i32),
        cpal::SampleFormat::F64 => stream!(f64),
        _ => stream!(f32),
    }
}

/// Fill `out` from the ring for the audio callback, counting the frames that
/// were really there as played. A short ring leaves the rest silent, and
/// that silence is not counted, so a stall does not move the position on.
fn pull(consumer: &mut ring::Consumer, out: &mut [f32], channels: usize, shared: &Shared) {
    let samples = consumer.pop(out);
    shared
        .played_frames
        .fetch_add((samples / channels.max(1)) as u64, Ordering::Relaxed);
}

/// The position the listener hears: where playback last started from, plus
/// what the output has played since.
///
/// Both parts only grow until the next seek, so this never runs backwards.
/// The previous estimate — the decoder's position less what was waiting in
/// the ring — jumped a whole block ahead with every decode and then sank back
/// as the ring filled, which is what made the position slider jitter.
fn audible_ms(base_ms: u64, played_frames: u64, sample_rate: u32) -> u64 {
    base_ms + played_frames * 1000 / sample_rate.max(1) as u64
}

/// Apply a fade-out in progress. The worker sets its length; the callback
/// counts it down frame by frame, so the fade starts the moment it is asked
/// for — not after the audio already queued — and lands exactly on silence.
fn apply_fade(samples: &mut [f32], channels: usize, shared: &Shared) {
    let total = shared.fade_total.load(Ordering::Acquire);
    if total == 0 {
        return;
    }
    let mut left = shared.fade_left.load(Ordering::Relaxed);
    for frame in samples.chunks_mut(channels.max(1)) {
        // Squared, so it sounds even rather than hanging on and then
        // dropping away at the end.
        let t = left as f32 / total as f32;
        let gain = t * t;
        for sample in frame.iter_mut() {
            *sample *= gain;
        }
        left = left.saturating_sub(1);
    }
    shared.fade_left.store(left, Ordering::Relaxed);
    if left == 0 {
        shared.fade_done.store(true, Ordering::Relaxed);
    }
}

/// Apply volume and balance in place. Called from the audio callback, so it
/// only reads relaxed atomics and does no allocation.
fn apply_gain(samples: &mut [f32], channels: usize, shared: &Shared) {
    let volume = f32::from_bits(shared.volume.load(Ordering::Relaxed)).clamp(0.0, 1.0);
    let balance = shared.balance.load(Ordering::Relaxed).clamp(-100, 100);
    let (left, right) = balance_gains(balance);
    if channels >= 2 {
        for frame in samples.chunks_mut(channels) {
            frame[0] = clamp(frame[0] * volume * left);
            frame[1] = clamp(frame[1] * volume * right);
            // Any further channels (centre, surround) take the plain volume.
            for s in frame.iter_mut().skip(2) {
                *s = clamp(*s * volume);
            }
        }
    } else {
        for s in samples.iter_mut() {
            *s = clamp(*s * volume);
        }
    }
}

/// Keep samples inside full scale.
///
/// Synthesised sources can legitimately exceed unity — a MIDI file with many
/// voices, or a module with loud samples — and letting that reach the device
/// risks wrapping into loud distortion rather than merely clipping. A stray
/// NaN would do the same, so it becomes silence.
#[inline]
fn clamp(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Winamp's balance law: panning attenuates the opposite channel and leaves
/// the near one alone, so centre is unity on both sides.
fn balance_gains(balance: i32) -> (f32, f32) {
    let b = balance.clamp(-100, 100) as f32;
    if b > 0.0 {
        ((100.0 - b) / 100.0, 1.0)
    } else if b < 0.0 {
        (1.0, (100.0 + b) / 100.0)
    } else {
        (1.0, 1.0)
    }
}

/// Up- or down-mix interleaved audio to `want` channels.
pub(crate) fn match_channels(input: &[f32], have: usize, want: usize) -> Vec<f32> {
    let have = have.max(1);
    let want = want.max(1);
    if have == want {
        return input.to_vec();
    }
    let frames = input.len() / have;
    let mut out = Vec::with_capacity(frames * want);
    for frame in input.chunks_exact(have) {
        if have == 1 {
            // Mono source: copy the single channel everywhere.
            for _ in 0..want {
                out.push(frame[0]);
            }
        } else if want == 1 {
            out.push(frame.iter().sum::<f32>() / have as f32);
        } else {
            // Take the first `want` channels, padding with the front pair.
            for c in 0..want {
                out.push(frame[c.min(have - 1)]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestShared(Arc<Shared>);

    impl TestShared {
        fn new(volume: f32, balance: i32) -> TestShared {
            let s = Shared::new();
            s.volume.store(volume.to_bits(), Ordering::Relaxed);
            s.balance.store(balance, Ordering::Relaxed);
            TestShared(Arc::new(s))
        }
    }

    #[test]
    fn centre_balance_leaves_both_channels_at_unity() {
        assert_eq!(balance_gains(0), (1.0, 1.0));
    }

    #[test]
    fn panning_attenuates_only_the_far_channel() {
        let (l, r) = balance_gains(50);
        assert!((l - 0.5).abs() < 1e-6);
        assert_eq!(r, 1.0, "the near channel stays at full level");

        let (l, r) = balance_gains(-100);
        assert_eq!(l, 1.0);
        assert_eq!(r, 0.0, "hard left silences the right");
    }

    #[test]
    fn balance_is_clamped_to_its_range() {
        assert_eq!(balance_gains(500), balance_gains(100));
        assert_eq!(balance_gains(-500), balance_gains(-100));
    }

    #[test]
    fn gain_applies_volume_and_balance_per_channel() {
        let shared = TestShared::new(0.5, 50);
        let mut samples = vec![1.0f32, 1.0, 1.0, 1.0];
        apply_gain(&mut samples, 2, &shared.0);
        assert!((samples[0] - 0.25).abs() < 1e-6, "left = 0.5 vol * 0.5 pan");
        assert!((samples[1] - 0.5).abs() < 1e-6, "right = 0.5 vol");
    }

    #[test]
    fn samples_above_full_scale_are_clipped_rather_than_wrapped() {
        let shared = TestShared::new(1.0, 0);
        // A synthesised source can exceed unity; it must not reach the device.
        let mut samples = vec![1.8f32, -2.5, 0.5, -0.25];
        apply_gain(&mut samples, 2, &shared.0);
        assert_eq!(samples[0], 1.0);
        assert_eq!(samples[1], -1.0);
        assert_eq!(samples[2], 0.5, "in-range samples are untouched");
        assert_eq!(samples[3], -0.25);
    }

    #[test]
    fn a_stray_nan_becomes_silence_rather_than_noise() {
        let shared = TestShared::new(1.0, 0);
        let mut samples = vec![f32::NAN, f32::INFINITY, 0.5, 0.5];
        apply_gain(&mut samples, 2, &shared.0);
        assert_eq!(samples[0], 0.0);
        assert_eq!(samples[1], 0.0);
        assert!(samples.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn zero_volume_silences_the_output() {
        let shared = TestShared::new(0.0, 0);
        let mut samples = vec![1.0f32; 8];
        apply_gain(&mut samples, 2, &shared.0);
        assert!(samples.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn mono_output_ignores_balance() {
        let shared = TestShared::new(1.0, 100);
        let mut samples = vec![1.0f32; 4];
        apply_gain(&mut samples, 1, &shared.0);
        assert!(samples.iter().all(|s| (*s - 1.0).abs() < 1e-6));
    }

    #[test]
    fn matching_channels_is_a_passthrough() {
        let input = vec![1.0, 2.0, 3.0, 4.0];
        assert_eq!(match_channels(&input, 2, 2), input);
    }

    #[test]
    fn the_position_is_where_playback_started_plus_what_was_played() {
        assert_eq!(audible_ms(0, 0, 48_000), 0);
        assert_eq!(audible_ms(10_000, 48_000, 48_000), 11_000);
        assert_eq!(audible_ms(0, 22_050, 44_100), 500);
        assert_eq!(
            audible_ms(1_234, 100, 0),
            1_234 + 100_000,
            "a zero rate cannot divide by zero"
        );
    }

    #[test]
    fn silence_from_a_short_ring_is_not_counted_as_played() {
        let shared = Shared::new();
        let (mut producer, mut consumer) = ring::channel(1024);
        producer.push(&[0.5; 100]);
        let mut out = vec![1.0f32; 512];
        pull(&mut consumer, &mut out, 2, &shared);
        assert_eq!(
            shared.played_frames.load(Ordering::Relaxed),
            50,
            "100 stereo samples"
        );
        assert!(out[100..].iter().all(|s| *s == 0.0), "the rest is silence");
    }

    #[test]
    fn the_position_never_runs_backwards_while_the_output_drains() {
        // The decoder refills the ring in big irregular blocks while the
        // callback drains it in small steady ones — the pattern that made
        // the old estimate jump ahead and sink back.
        let shared = Shared::new();
        shared.base_ms.store(30_000, Ordering::Relaxed);
        let (mut producer, mut consumer) = ring::channel(16_384 * 2);
        let mut out = vec![0.0f32; 480 * 2];
        let mut last = 0;
        let mut pushed = 0usize;
        for step in 0..400 {
            if step % 7 == 0 {
                let block = vec![0.1f32; (2_048 + (step % 3) * 1_024) * 2];
                pushed += producer.push(&block) / 2;
            }
            pull(&mut consumer, &mut out, 2, &shared);
            let now = audible_ms(30_000, shared.played_frames.load(Ordering::Relaxed), 48_000);
            assert!(now >= last, "went back from {last} to {now} at step {step}");
            last = now;
        }
        let played = shared.played_frames.load(Ordering::Relaxed) as usize;
        assert!(played <= pushed, "counted more than was ever queued");
        assert!(played > 0);
    }

    #[test]
    fn a_fade_out_falls_to_silence_and_says_when_it_gets_there() {
        let shared = Shared::new();
        shared.fade_left.store(100, Ordering::Relaxed);
        shared.fade_total.store(100, Ordering::Release);
        let mut first = vec![1.0f32; 2 * 60];
        apply_fade(&mut first, 2, &shared);
        assert_eq!(first[0], 1.0, "starts from full volume");
        let lefts: Vec<f32> = first.chunks(2).map(|f| f[0]).collect();
        assert!(lefts.windows(2).all(|w| w[1] <= w[0]), "only ever falls");
        assert!(!shared.fade_done.load(Ordering::Relaxed), "not there yet");

        let mut second = vec![1.0f32; 2 * 60];
        apply_fade(&mut second, 2, &shared);
        assert!(shared.fade_done.load(Ordering::Relaxed));
        assert!(
            second[2 * 40..].iter().all(|s| *s == 0.0),
            "silent once it is over"
        );
    }

    #[test]
    fn with_no_fade_the_audio_is_untouched() {
        let shared = Shared::new();
        let mut samples = vec![0.5f32; 64];
        apply_fade(&mut samples, 2, &shared);
        assert!(samples.iter().all(|s| *s == 0.5));
        assert!(!shared.fade_done.load(Ordering::Relaxed));
    }

    #[test]
    fn mono_is_duplicated_to_stereo() {
        assert_eq!(match_channels(&[1.0, 2.0], 1, 2), vec![1.0, 1.0, 2.0, 2.0]);
    }

    #[test]
    fn stereo_is_averaged_down_to_mono() {
        assert_eq!(match_channels(&[1.0, 3.0, 2.0, 4.0], 2, 1), vec![2.0, 3.0]);
    }

    #[test]
    fn surround_is_truncated_to_the_front_pair() {
        // One 5.1 frame -> stereo keeps front left and right.
        let frame = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        assert_eq!(match_channels(&frame, 6, 2), vec![0.1, 0.2]);
    }

    #[test]
    fn playback_state_survives_the_atomic_round_trip() {
        for state in [
            PlaybackState::Stopped,
            PlaybackState::Playing,
            PlaybackState::Paused,
        ] {
            assert_eq!(PlaybackState::from_u8(state.to_u8()), state);
        }
        assert_eq!(PlaybackState::from_u8(99), PlaybackState::Stopped);
    }

    #[test]
    fn a_fresh_engine_is_stopped_at_full_volume_and_centred() {
        let engine = Engine::new();
        assert_eq!(engine.state(), PlaybackState::Stopped);
        assert_eq!(engine.volume(), 1.0);
        assert_eq!(engine.balance(), 0);
        assert_eq!(engine.position(), Duration::ZERO);
        assert_eq!(engine.duration(), None);
    }

    #[test]
    fn volume_and_balance_are_clamped_when_set() {
        let engine = Engine::new();
        engine.set_volume(5.0);
        assert_eq!(engine.volume(), 1.0);
        engine.set_volume(-1.0);
        assert_eq!(engine.volume(), 0.0);
        engine.set_balance(999);
        assert_eq!(engine.balance(), 100);
        engine.set_balance(-999);
        assert_eq!(engine.balance(), -100);
    }

    #[test]
    fn loading_a_missing_file_reports_an_error_and_stays_stopped() {
        let engine = Engine::new();
        engine.load("no-such-file.mp3", true);
        // Give the worker a moment to process the command.
        let mut error = None;
        for _ in 0..100 {
            if let Some(e) = engine.take_error() {
                error = Some(e);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(error.is_some(), "expected an error to be reported");
        assert_eq!(engine.state(), PlaybackState::Stopped);
    }

    #[test]
    fn track_ended_latch_reports_once() {
        let engine = Engine::new();
        engine.shared.ended.store(true, Ordering::Relaxed);
        assert!(engine.take_track_ended());
        assert!(!engine.take_track_ended(), "the latch should have cleared");
    }
}
