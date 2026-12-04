//! Playback that belongs to the process, not to the window.
//!
//! The spike began with the engine inside the winit event loop, which was
//! fine while the player's own screen was the only way in. Android Auto binds
//! [`PlayerService`] directly and never opens that window, so a track the car
//! asked for was queued and then sat there: nothing was running to take it,
//! and the car gave up with "could not load your selection".
//!
//! So the engine, the folder being browsed and the rest of what playback
//! needs live here behind one lock, and a pump thread drives them whether or
//! not there is a window. The event loop became a reader - it draws what this
//! reports, and a tap on the skin arrives here like any other command.
//!
//! [`PlayerService`]: ../../packaging/android/java/com/rustamp/spike/PlayerService.java

use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use rustamp_audio::{Engine, EqSettings, PlaybackState};
use rustamp_library::{Added, PlayQueue, RepeatMode};

use crate::browser::{self, Browser};
use crate::platform::{self, Action, Focus};
use crate::shuffle;
use crate::state::{self, Saved};

/// How often the pump looks at playback. Fast enough that the end of a track
/// is not audible as a gap, slow enough to be nothing on a phone's battery
/// next to decoding the audio itself.
const PUMP_INTERVAL: Duration = Duration::from_millis(150);

/// How often the MediaSession is reminded where the track is up to, even when
/// nothing has changed. The system extrapolates the position from the last
/// state it was given, so without this the car's scrubber drifts after a seek.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// How often the position is written down while something is playing.
/// Everything else is written the moment it changes, so this only decides how
/// much of a track can be lost if the process is killed - a few seconds.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);

/// How long the car's add button shows a tick after a track goes in.
///
/// Long enough to catch out of the corner of an eye at the wheel, short
/// enough that the button is back to offering the next track before the
/// song has got going.
const COLLECTED_FOR: Duration = Duration::from_secs(4);

/// How many places to dip into while the library is being walked again, and
/// how many tracks are enough to stop dipping.
///
/// Only a bridge: the real queue replaces this within the minute. Enough
/// that pressing Next twice in that minute does not come back to the same
/// song, cheap enough that it costs nothing to do on the way past.
const STAGE_PROBES: usize = 6;
const STAGE_ENOUGH: usize = 20;

/// The collection a track goes into when none has been chosen.
///
/// Pressing the car's button should keep the track, not start a conversation
/// about naming. The phone and the desktop can rename or move it afterwards.
const DEFAULT_COLLECTION: &str = "Favourites";

/// Where collections live on this device: a `Playlists` folder inside the
/// music library, which is the folder that also exists on the desktop.
///
/// `None` only before the music root is known, which on the phone is the
/// moment before the first browse.
pub fn collections_dir() -> Option<std::path::PathBuf> {
    platform::music_root().map(|root| rustamp_library::collection::dir_in(&root))
}

/// How far down to turn while something else wants to be heard over the top.
/// A navigation prompt should win comfortably without the music disappearing.
const DUCK_LEVEL: f32 = 0.25;

/// How long to hold back the car's update after a new track is asked for,
/// waiting for the engine to open it.
///
/// The engine loads on its own thread, so for a moment after `play_file` it
/// still reports the old track's position and length. Pushing then told the
/// car the new song was already minutes in, and the car counted on from
/// there until the five-second heartbeat corrected it. Opening a file takes
/// milliseconds, so this is only a ceiling for one that will not open.
const LOAD_GRACE: Duration = Duration::from_secs(1);

/// How many missing files in a row Next will step over before giving up.
///
/// A saved shuffle names files that may since have been moved or deleted;
/// passing over the odd one is right, but a list that has gone entirely
/// should not spin through thousands of names on the pump thread.
const MAX_MISSING: usize = 50;

/// Everything that keeps playing when the window is gone.
pub struct Player {
    pub engine: Engine,
    pub browser: Option<Browser>,
    /// The track handed to the engine, so the browser can mark it.
    pub playing: Option<PathBuf>,
    /// The generated sweep, for a device with no music on it. Absent in a
    /// process the car started, which never ran `android_main` to write it.
    pub tone: Option<PathBuf>,
    /// Where pause left off, because resuming has to reopen the file.
    pub paused_at: Option<Duration>,
    /// "Artist - Title", as the skin's title bar wants it.
    pub title: String,
    /// The title and artist apart, as a car wants them.
    pub track_title: String,
    pub artist: String,
    pub album: String,
    pub shuffle: bool,
    pub repeat: bool,
    pub volume: f32,
    pub balance: i32,
    pub eq: EqSettings,
    /// The collection tracks are added to, by name. The collection itself
    /// lives with the music - see [`rustamp_library::collection`] - so this
    /// is only which of them is being filled.
    pub collect_into: Option<String>,
    /// Whether the Settings page for "All files access" has been opened
    /// once already, so it is offered rather than pressed on the user.
    pub asked_all_files: bool,

    /// Whether the system has given us audio focus. Asked for before play
    /// and given back on stop, so another player is not talked over.
    holds_focus: bool,
    /// Paused because focus went away, not because anyone asked - the
    /// difference decides whether playback comes back by itself.
    paused_by_focus: bool,
    /// Turned down for something else. The slider does not move: `volume`
    /// stays what the user set, and this is applied on top of it.
    ducked: bool,

    /// Something to show in the title bar, and when it was said. Here rather
    /// than in the window so a background scan can report from its own
    /// thread.
    pub message: Option<(String, Instant)>,

    /// What Next, Previous and shuffle move through.
    ///
    /// Held apart from the browser so that playing an artist keeps playing
    /// their albums while the list on screen is somewhere else entirely -
    /// which is the whole point of choosing a folder rather than a track.
    /// Empty means "whatever folder is open", the behaviour from before
    /// there was a queue.
    queue: Vec<PathBuf>,
    /// What the queue was built from, for the log and for knowing whether a
    /// folder is already playing.
    queue_root: Option<PathBuf>,
    /// The order Next and Previous move through, which under shuffle is a
    /// permutation rather than a dice roll per press.
    ///
    /// The desktop's own queue, so both players shuffle the same way: every
    /// track once before any repeats, and Previous replays what you just
    /// heard. Holds indices into [`Self::tracks`], kept in step by
    /// [`Self::sync_order`].
    order: PlayQueue,
    /// The shuffled order being played, when shuffle is on.
    ///
    /// Made only when someone asks for shuffle - pressing the button,
    /// "Shuffle all music", choosing something new to play with shuffle on
    /// - and kept on disk beside the state, so the next drive carries on
    /// down the same list rather than rolling a new one. See [`shuffle`].
    shuffled: Vec<PathBuf>,
    /// Bumped each time a new order is made, so a slow check for repeated
    /// songs knows when the list it read has been replaced.
    shuffle_id: u64,
    /// Whether the order was made from only part of what was asked for -
    /// the handful staged while the library is walked - and should be made
    /// again from the whole list once it lands.
    shuffle_partial: bool,
    /// Whether the order has been checked for repeated songs. Saved with
    /// it, so a check the process did not live to finish is done again.
    shuffle_checked: bool,
    /// The engine's generation when a track was last asked for, and when.
    /// See [`LOAD_GRACE`].
    pending_load: Option<(u64, Instant)>,

    /// What the MediaSession was last told, so it is only spoken to when it
    /// would hear something different.
    last_pushed: Option<(bool, String, bool, String, bool)>,
    next_state_push: Instant,
    /// The track whose cover the service already holds.
    art_for: Option<PathBuf>,
    /// Whether the service has been asked to go foreground for this run of
    /// playback, so it is asked once rather than every pump.
    foreground: bool,

    /// Whether the last run's state has been picked up. Both the activity
    /// and the service ask for it, and whichever gets there first wins.
    restored: bool,
    /// What is on disk, so it is only written when it would say something
    /// different.
    last_saved: Option<Saved>,
    next_save: Instant,
    /// Whether the queue the last run was playing from is being walked
    /// again, so it is asked for once rather than on every transport.
    queue_rebuilding: bool,

    /// How long to keep telling the car a track was just collected.
    ///
    /// A head unit draws a custom action as an icon with no label, so the
    /// only confirmation available to a driver is the button itself
    /// changing - the plus becomes a tick for a moment. There is nowhere
    /// else to put a message: the car owns the screen, and an app toast
    /// goes to the phone in your pocket.
    collected_until: Option<Instant>,
}

impl Player {
    fn new() -> Player {
        let engine = Engine::new();
        let volume = 0.75;
        engine.set_volume(volume);
        Player {
            engine,
            browser: None,
            playing: None,
            tone: None,
            paused_at: None,
            title: "RustAmp".into(),
            track_title: String::new(),
            artist: String::new(),
            album: String::new(),
            shuffle: false,
            repeat: false,
            volume,
            balance: 0,
            eq: EqSettings::default(),
            collect_into: None,
            asked_all_files: false,
            holds_focus: false,
            paused_by_focus: false,
            ducked: false,
            queue: Vec::new(),
            queue_root: None,
            order: PlayQueue::new(),
            shuffled: Vec::new(),
            shuffle_id: 0,
            shuffle_partial: false,
            shuffle_checked: false,
            pending_load: None,
            message: None,
            last_pushed: None,
            next_state_push: Instant::now(),
            art_for: None,
            foreground: false,
            restored: false,
            last_saved: None,
            next_save: Instant::now(),
            queue_rebuilding: false,
            collected_until: None,
        }
    }

    /// Pick up where the last run left off.
    ///
    /// Settings come back at once; the track comes back loaded but stopped,
    /// so the player opens showing what was playing and Play carries on from
    /// where it stopped rather than starting the test sweep. The queue is
    /// not rebuilt here - see [`ensure_queue`] - because walking a library
    /// takes half a minute and opening the app to look at it should not.
    ///
    /// [`ensure_queue`]: Player::ensure_queue
    fn restore(&mut self, dir: &Path) {
        if self.restored {
            return;
        }
        self.restored = true;
        let saved = Saved::load(&dir.join(state::FILE));

        self.set_volume(saved.volume);
        self.set_balance(saved.balance);
        self.eq = saved.eq();
        self.apply_eq();
        self.shuffle = saved.shuffle;
        self.repeat = saved.repeat;
        self.queue_root = saved.queue_root.clone();
        self.collect_into = saved.collect_into.clone();
        self.asked_all_files = saved.asked_all_files;
        if self.shuffle {
            // The order the last run was walking through, so this drive
            // carries on down it rather than starting a new one.
            let (order, checked) = shuffle::load(&dir.join(shuffle::FILE));
            self.shuffled = order;
            self.shuffle_checked = checked;
            log::info!(
                "restored a shuffle of {} tracks (checked for repeats: {checked})",
                self.shuffled.len()
            );
            if !checked {
                self.find_repeated_songs();
            }
        }

        // `sanitized` has already dropped a track that is no longer there.
        if let Some(track) = saved.track.clone() {
            let meta = rustamp_library::read_metadata(&track);
            self.title = meta.display_title();
            self.track_title = meta.title.clone().unwrap_or_else(|| meta.file_stem());
            self.artist = meta
                .artist
                .clone()
                .or_else(|| meta.album_artist.clone())
                .unwrap_or_default();
            self.album = meta.album.clone().unwrap_or_default();
            // Loaded but not started, so the position and length show and
            // Play has something to resume.
            self.engine.load(&track, false);
            self.paused_at = Some(Duration::from_secs_f64(saved.position_secs));
            self.playing = Some(track);
            log::info!(
                "restored {} at {:.0}s (shuffle {}, queue from {:?})",
                self.title,
                saved.position_secs,
                self.shuffle,
                self.queue_root,
            );
        }
        self.last_saved = Some(saved);
    }

    /// Rebuild the queue the last run was playing from.
    ///
    /// Only when something actually needs it - pressing play, or reaching
    /// the end of a track - because the library walk is half a minute and
    /// opening the app is not a reason to spend it. Returns at once; the
    /// walk is on its own thread, and the queue appears when it lands.
    fn ensure_queue(&mut self) {
        if !self.queue.is_empty() || self.queue_rebuilding {
            return;
        }
        // A whole shuffle came back from disk, and that is what plays. The
        // folder it was made from is only needed again if shuffle goes off.
        if self.shuffle && !self.shuffled.is_empty() && !self.shuffle_partial {
            return;
        }
        let Some(root) = self.queue_root.clone() else {
            return;
        };
        self.queue_rebuilding = true;
        log::info!("rebuilding the queue from {}", root.display());

        // Walking six thousand files takes the better part of a minute, and
        // until it lands `tracks` falls back to the folder on screen - which
        // after a resume is the album the restored track came from. The
        // first Next of a drive would step through that album instead of
        // carrying on with the shuffle. Staging a handful now, the same way
        // a cold tap in the car does, gives the transport somewhere from the
        // right place to go; the walk widens it a moment later.
        let quick = if self.shuffle {
            // One probe lands on one album, and an album of one track makes
            // a Next that replays the same song. A few probes into
            // different parts of the library give the half minute something
            // to move through.
            let mut staged: Vec<PathBuf> = Vec::new();
            for probe in 0..STAGE_PROBES {
                for track in browser::first_tracks_under(&root, Some(seed().wrapping_add(probe))) {
                    if !staged.contains(&track) {
                        staged.push(track);
                    }
                }
                if staged.len() >= STAGE_ENOUGH {
                    break;
                }
            }
            staged
        } else {
            // In order, this is a prefix of the full walk, so widening it
            // later changes nothing that has already played.
            browser::first_tracks_under(&root, None)
        };
        if !quick.is_empty() {
            log::info!(
                "staged {} tracks while {} is walked",
                quick.len(),
                root.display()
            );
            self.queue = quick;
        }

        let spawned = std::thread::Builder::new()
            .name("rustamp-requeue".into())
            .spawn(move || {
                let is_library = platform::music_root().as_deref() == Some(root.as_path());
                let tracks = if is_library {
                    crate::scan::library(&root).to_vec()
                } else {
                    browser::audio_paths_under(&root)
                };
                with_player(|p| p.adopt_restored_queue(tracks, &root));
            });
        if let Err(e) = spawned {
            log::error!("could not rebuild the queue: {e}");
            self.queue_rebuilding = false;
        }
    }

    /// Take the rebuilt queue, unless something was chosen while it walked.
    fn adopt_restored_queue(&mut self, tracks: Vec<PathBuf>, root: &Path) {
        self.queue_rebuilding = false;
        // Something else was chosen while the walk ran - another folder in
        // the car, a track on the phone, which clears the root - and that
        // choice wins. The queue being non-empty is no longer the test: the
        // staged handful above put tracks there on purpose.
        if self.queue_root.as_deref() != Some(root) {
            log::info!("the queue moved on while {} was walked", root.display());
            return;
        }
        if tracks.is_empty() || tracks.len() <= self.queue.len() {
            return;
        }
        log::info!(
            "queue restored: {} tracks under {}",
            tracks.len(),
            root.display()
        );
        self.queue = tracks;
        // Shuffle was on but there was no order to come back to - the first
        // run of a build that keeps one - or the order was made from the
        // staged handful. Either way it is made once, from everything.
        if self.shuffle && (self.shuffled.is_empty() || self.shuffle_partial) {
            self.make_shuffle(self.queue.clone(), self.playing.clone());
        }
    }

    /// What to write down.
    fn snapshot(&self) -> Saved {
        let position = if self.engine.state() == PlaybackState::Playing {
            self.engine.position()
        } else {
            // Paused keeps where it stopped; stopped has already cleared it.
            self.paused_at.unwrap_or_default()
        };
        let mut saved = Saved {
            queue_root: self.queue_root.clone(),
            track: self.playing.clone(),
            position_secs: position.as_secs_f64(),
            shuffle: self.shuffle,
            repeat: self.repeat,
            volume: self.volume,
            balance: self.balance,
            collect_into: self.collect_into.clone(),
            asked_all_files: self.asked_all_files,
            ..Saved::default()
        };
        saved.set_eq(&self.eq);
        saved
    }

    /// Write the state down when it has something new to say.
    ///
    /// Android kills a process without warning, so there is no moment on the
    /// way out to do this in: anything that changes is written as it
    /// happens, and the position - which changes constantly - every few
    /// seconds while something is playing.
    fn save_if_due(&mut self) {
        let Some(dir) = platform::data_dir() else {
            return;
        };
        let now = self.snapshot();
        let due = match &self.last_saved {
            Some(last) if now.differs_beyond_position(last) => true,
            Some(_) => {
                self.engine.state() == PlaybackState::Playing && Instant::now() >= self.next_save
            }
            None => true,
        };
        if !due {
            return;
        }
        if let Err(e) = now.save(&dir.join(state::FILE)) {
            log::warn!("could not write the state: {e}");
            // Try again on the next turn rather than pretending it is saved.
            return;
        }
        self.last_saved = Some(now);
        self.next_save = Instant::now() + SAVE_INTERVAL;
    }

    /// Open the Music folder if it is known and nothing is open yet.
    ///
    /// The window's own path gets here through `update_storage`, which waits
    /// on the permission dialog. In a process the car started there is no
    /// dialog and no window, but the permission was granted long ago and the
    /// browse tree has already resolved the root - so this picks it up.
    pub fn ensure_browser(&mut self) {
        if self.browser.is_some() {
            return;
        }
        let Some(root) = platform::music_root() else {
            return;
        };
        // On the folder of whatever is already playing, where there is one.
        // Opening the player's own window while the car is playing should
        // show the album coming out of the speakers, not the top of Music -
        // and it gives Next and Previous something to step through straight
        // away.
        let dir = self
            .playing
            .as_deref()
            .and_then(Path::parent)
            .filter(|d| d.starts_with(&root))
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.clone());
        log::info!("opening {} without the window", dir.display());
        self.browser = Some(Browser::at(root, dir));
    }

    /// Begin playing, or pick up from where pause left off.
    ///
    /// Resuming cannot just call `Engine::play`. cpal's AAudio backend on
    /// Android will not restart a stream that has been paused: `Stream::play`
    /// returns an error, the engine reports "could not start the output
    /// stream", and the audio never comes back. Stop followed by play works,
    /// because that opens a fresh stream, so resume reloads the file and
    /// seeks back to where it stopped.
    ///
    /// The real port should fix this in `rustamp-audio` instead - most likely
    /// by holding the stream open and feeding it silence while paused, so
    /// there is no gap and no reopen.
    pub fn start_or_resume(&mut self) {
        if !self.take_focus() {
            return;
        }
        self.paused_by_focus = false;
        // Pressing play is the moment the queue from the last run is worth
        // walking for again, so that Next has somewhere to go by the time
        // this track ends.
        self.ensure_queue();
        // Nothing chosen yet. A queue beats the sweep - pressing play after
        // queueing something up should play that, not the test tone that
        // exists for a device with no music on it - and it goes through
        // `play_file` so the track is recorded as playing. Loading it
        // directly left `playing` empty, and then nothing could say what was
        // on: not Next, not the row marker, not "show what's playing".
        if self.playing.is_none() {
            let first = if self.shuffle && !self.shuffled.is_empty() {
                self.shuffled.first()
            } else {
                self.queue.first()
            };
            if let Some(first) = first.cloned() {
                self.play_file(first);
                return;
            }
            // The top of whatever folder is open, which is what a play
            // button is expected to do.
            self.skip(1);
            if self.playing.is_some() {
                return;
            }
            // Nothing at all to play: no queue, no folder, nothing restored.
            // Only now is the test sweep the honest answer - it exists for a
            // device with no music on it, and hearing it when there *is*
            // music means something upstream went wrong.
            if let Some(tone) = self.tone.clone() {
                log::info!("nothing to play; falling back to the test sweep");
                self.engine.load(&tone, true);
            }
            return;
        }

        let at = self.paused_at.take();
        let Some(path) = self.playing.clone() else {
            return;
        };
        self.engine.load(&path, true);
        if let Some(at) = at {
            self.engine.seek(at.as_secs_f64());
            log::info!(
                "resumed by reopening the stream at {:.1}s",
                at.as_secs_f64()
            );
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.engine.state() == PlaybackState::Playing {
            self.pause_now();
            // Asked for, so it should not come back on its own when the
            // system hands focus round again.
            self.paused_by_focus = false;
        } else {
            self.start_or_resume();
        }
    }

    pub fn stop(&mut self) {
        self.paused_at = None;
        self.paused_by_focus = false;
        self.engine.stop();
        // Nothing is being played with it, so let whoever is waiting have it.
        if self.holds_focus {
            self.holds_focus = false;
            platform::abandon_audio_focus();
        }
    }

    pub fn play_file(&mut self, path: PathBuf) {
        if !self.take_focus() {
            return;
        }
        self.paused_by_focus = false;
        log::info!("playing {}", path.display());
        self.paused_at = None;
        // Tags, not the filename. Read once here rather than per frame: lofty
        // opens and parses the file to get them.
        let track = rustamp_library::read_metadata(&path);
        self.title = track.display_title();
        self.track_title = track.title.clone().unwrap_or_else(|| track.file_stem());
        self.artist = track
            .artist
            .clone()
            .or_else(|| track.album_artist.clone())
            .unwrap_or_default();
        self.album = track.album.clone().unwrap_or_default();
        // Read before the load is sent, so a change means this load landed.
        self.pending_load = Some((self.engine.generation(), Instant::now()));
        self.engine.load(&path, true);
        self.playing = Some(path);
        // The next push has a new track to announce, so do not wait for the
        // heartbeat to come round.
        self.next_state_push = Instant::now();
    }

    /// Move the browser to a track's own folder.
    ///
    /// Next and Previous walk whatever the browser is listing, so a track the
    /// car picked out of a folder the player was not looking at left them
    /// with nothing to step through - at the Music root there are no loose
    /// files at all, so both buttons did nothing. Following the track also
    /// puts the album on screen, which is what the phone should be showing
    /// while the car plays from it.
    pub fn follow_in_browser(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        self.ensure_browser();
        let root = match &self.browser {
            Some(b) if b.cwd() == dir => return,
            Some(b) => b.root().to_path_buf(),
            // No root known at all: the folder the track is in is the most
            // honest boundary available.
            None => dir.to_path_buf(),
        };
        // `at` clamps to the root, so a path from the car that points outside
        // Music lands back at the top rather than anywhere else.
        self.browser = Some(Browser::at(root, dir));
    }

    /// Put the browser on `dir`, if that is somewhere inside Music.
    ///
    /// Only cosmetic now: Next and Previous follow the queue once there is
    /// one, so this is about what the phone's list is showing rather than
    /// about what plays next.
    fn show_folder(&mut self, dir: &Path) {
        let Some(root) = platform::music_root() else {
            return;
        };
        if !dir.starts_with(&root) {
            return;
        }
        if self.browser.as_ref().is_some_and(|b| b.cwd() == dir) {
            return;
        }
        self.browser = Some(Browser::at(root, dir));
    }

    /// What Next and Previous move through: the shuffled order when shuffle
    /// is on, otherwise [`Self::base_tracks`].
    ///
    /// Shuffle on with no order yet - a new folder chosen, or the queue
    /// cleared - makes one here, from what would otherwise have played in
    /// order. That is the one place an order is made without the button
    /// being pressed, and it is still in answer to choosing something new.
    fn tracks(&mut self) -> Vec<PathBuf> {
        if !self.shuffle {
            return self.base_tracks();
        }
        if self.shuffled.is_empty() {
            let base = self.base_tracks();
            if base.is_empty() {
                return base;
            }
            self.make_shuffle(base, self.playing.clone());
        }
        self.shuffled.clone()
    }

    /// What there is to play, in order: the queue if a folder was chosen,
    /// otherwise the folder on screen.
    fn base_tracks(&mut self) -> Vec<PathBuf> {
        if !self.queue.is_empty() {
            return self.queue.clone();
        }
        // Empty, but the last run was playing from somewhere: start walking
        // it again. This returns at once, so this step falls back to the
        // folder on screen and the queue takes over once it lands.
        self.ensure_queue();
        self.ensure_browser();
        match &self.browser {
            Some(b) => b.audio_paths(),
            None => Vec::new(),
        }
    }

    /// Play everything under `dir`, however deep.
    ///
    /// With shuffle on this starts somewhere random in the folder rather than
    /// at the first track, which is what choosing an artist and pressing
    /// shuffle is asking for.
    pub fn play_folder(&mut self, dir: &Path) {
        let tracks = browser::audio_paths_under(dir);
        self.play_tracks(tracks, dir);
    }

    /// Play an already-walked list of tracks as the queue.
    ///
    /// Kept apart from the walk for the same reason [`extend_queue`] is: the
    /// whole library is thousands of files and takes long enough that it must
    /// not happen while the player's lock is held.
    ///
    /// [`extend_queue`]: Player::extend_queue
    pub fn play_tracks(&mut self, tracks: Vec<PathBuf>, dir: &Path) {
        self.play_tracks_from(tracks, dir, None);
    }

    /// As [`Self::play_tracks`], but starting at a chosen track.
    ///
    /// `start` wins over shuffle: tapping a song in a playlist asks for that
    /// song, and the shuffling applies to what comes after it.
    pub fn play_tracks_from(&mut self, tracks: Vec<PathBuf>, dir: &Path, start: Option<usize>) {
        if tracks.is_empty() {
            log::info!("nothing to play under {}", dir.display());
            self.say("no music here");
            return;
        }
        log::info!("queued {} tracks under {}", tracks.len(), dir.display());
        self.queue = tracks;
        self.queue_root = Some(dir.to_path_buf());
        // Show what was chosen. Pick an album in the car and the phone's list
        // should be on that album when you next look at it, not wherever it
        // happened to be - and for "shuffle all music" that is the top of
        // Music, which is equally honest about what is playing.
        self.show_folder(dir);
        let chosen = start.map(|i| self.queue[i.min(self.queue.len() - 1)].clone());
        if self.shuffle {
            // Choosing something to play with shuffle on is asking for a new
            // shuffle of it. A chosen song leads; otherwise the order's own
            // first track does, which is as random a start as any.
            self.make_shuffle(self.queue.clone(), chosen);
            if let Some(first) = self.shuffled.first().cloned() {
                self.play_file(first);
            }
            return;
        }
        match chosen {
            Some(chosen) => self.play_file(chosen),
            None => {
                let first = self.queue[0].clone();
                self.play_file(first);
            }
        }
    }

    /// Walk `dir` on a thread of its own, then play everything under it.
    ///
    /// This is what the car's "Play all" and "Shuffle all music" rows reach.
    /// The walk cannot happen here: the pump holds the player's lock while it
    /// runs, and a walk of the whole library would freeze the screen and
    /// leave the car waiting on a tap it had already made. The library's own
    /// walk is remembered by `scan`, so in practice that one starts at once.
    fn queue_folder(&mut self, dir: PathBuf, shuffle: bool) {
        // Set before the walk, so the car's shuffle light is right while it
        // is still going and `play_tracks` starts in the right place.
        // "Play all" is asking for order, so any shuffle is put away.
        if !shuffle {
            self.forget_shuffle();
        }
        self.shuffle = shuffle;
        self.say(if shuffle {
            "shuffling..."
        } else {
            "scanning..."
        });
        let walking = dir.clone();
        let spawned = std::thread::Builder::new()
            .name("rustamp-queue".into())
            .spawn(move || {
                // One folder is walked on the spot - it is quick, and keeps
                // playing an album from throwing away the library's own walk.
                let is_library = platform::music_root().as_deref() == Some(walking.as_path());
                if !is_library {
                    let tracks = browser::audio_paths_under(&walking);
                    with_player(|p| p.play_tracks(tracks, &walking));
                    return;
                }
                // The whole library, and it has already been walked: play it.
                if let Some(tracks) = crate::scan::library_if_ready(&walking) {
                    with_player(|p| p.play_tracks(tracks.to_vec(), &walking));
                    return;
                }
                // The walk is still going, and waiting it out is half a
                // minute of silence in a car park. Start on one folder now,
                // then take the full list when it arrives.
                let pick = shuffle.then(seed);
                let first = browser::first_tracks_under(&walking, pick);
                let started = with_player(|p| {
                    p.play_tracks(first, &walking);
                    p.queued() > 0
                });
                let full = crate::scan::library(&walking);
                with_player(|p| {
                    if started {
                        p.widen_queue(full.to_vec(), &walking);
                    } else {
                        // The probe found nothing - a branch of artwork, or
                        // a folder that would not open. The full walk is the
                        // better answer, late or not.
                        p.play_tracks(full.to_vec(), &walking);
                    }
                });
            });
        if let Err(e) = spawned {
            log::error!("could not start the walk of {}: {e}", dir.display());
            // Better a frozen moment than nothing happening at all.
            self.play_folder(&dir);
        }
    }

    /// Swap a staged queue for the full walk of the same folder, leaving the
    /// track that is playing alone.
    ///
    /// The staged queue was one folder, chosen so that playback could start
    /// before the library had been walked. For ordered play it is the start
    /// of this longer list, so the playing track keeps its place and Next
    /// simply carries on; for shuffle the order never mattered.
    pub fn widen_queue(&mut self, tracks: Vec<PathBuf>, dir: &Path) {
        // Something else was chosen while the walk ran - another album in
        // the car, a track on the phone - and that choice wins.
        if self.queue_root.as_deref() != Some(dir) {
            log::info!(
                "the walk of {} finished, but the queue has moved on",
                dir.display()
            );
            return;
        }
        if tracks.len() <= self.queue.len() {
            return;
        }
        log::info!(
            "queue widened from {} to {} tracks",
            self.queue.len(),
            tracks.len()
        );
        self.queue = tracks;
        // The same request, now with everything in it: the order made from
        // the staged handful is replaced, keeping the song already playing.
        if self.shuffle {
            self.make_shuffle(self.queue.clone(), self.playing.clone());
        }
        self.say(format!("{} tracks", self.queue.len()));
    }

    /// Append everything under `dir` to the queue, without disturbing what is
    /// playing.
    ///
    /// This is how several artists get stacked up before setting off, which
    /// is the one thing the browser alone could not do.
    ///
    /// Returns how many tracks were added.
    pub fn add_folder_to_queue(&mut self, dir: &Path) -> usize {
        let tracks = browser::audio_paths_under(dir);
        self.extend_queue(tracks, dir)
    }

    /// Put already-scanned tracks on the end of the queue.
    ///
    /// Kept apart from the walk because the walk is slow - the whole Music
    /// folder is thousands of files - and must not happen while this lock is
    /// held, or the window freezes for as long as it takes.
    pub fn extend_queue(&mut self, mut tracks: Vec<PathBuf>, dir: &Path) -> usize {
        // Adding the same folder twice should not play it twice.
        tracks.retain(|t| !self.queue.contains(t));
        let added = tracks.len();
        if added == 0 {
            log::info!("nothing new to add under {}", dir.display());
            return 0;
        }
        let was_empty = self.queue.is_empty();
        let new_tracks = tracks.clone();
        // The track playing now belongs at the front, so Next carries on into
        // what was just added rather than starting over.
        if self.queue.is_empty() {
            if let Some(playing) = self.playing.clone() {
                if !tracks.contains(&playing) {
                    self.queue.push(playing);
                }
            }
        }
        self.queue.extend(tracks);
        self.queue_root = Some(dir.to_path_buf());
        if self.shuffle {
            if was_empty || self.shuffled.is_empty() {
                // The order was of the folder on screen, which the queue has
                // just replaced.
                self.make_shuffle(self.queue.clone(), self.playing.clone());
            } else {
                // Mixed into what is still to come, rather than starting the
                // shuffle again from scratch.
                let cursor = self
                    .playing
                    .as_ref()
                    .and_then(|p| self.shuffled.iter().position(|t| t == p));
                shuffle::merge_into_tail(
                    &mut self.shuffled,
                    cursor,
                    new_tracks,
                    &mut shuffle::Rng::from_clock(),
                );
                self.shuffle_checked = false;
                self.save_shuffle();
                self.find_repeated_songs();
            }
        }
        log::info!(
            "added {added} tracks under {}; queue is {}",
            dir.display(),
            self.queue.len()
        );
        added
    }

    /// Put the browser on the folder of whatever is playing, and say which
    /// row it is so the list can be scrolled to it.
    ///
    /// With several artists queued the list on screen is usually somewhere
    /// else entirely, and 493 folders is a long way to scroll back.
    pub fn reveal_playing(&mut self) -> Option<usize> {
        let playing = self.playing.clone()?;
        self.follow_in_browser(&playing);
        let b = self.browser.as_ref()?;
        b.entries().iter().position(|e| e.path == playing)
    }

    /// Say something in the title bar for a few seconds.
    // ------------------------------------------------------- collections

    /// Add whatever is playing to the chosen collection.
    ///
    /// The one thing the car's extra button does, and the same thing MISC
    /// does on the phone. With nothing chosen yet it starts a collection
    /// called Favourites rather than refusing: a driver pressing the button
    /// means "keep this", and asking them to go and name something first
    /// would be a poor answer at 100km/h.
    pub fn collect_playing(&mut self) {
        let Some(path) = self.playing.clone() else {
            self.say("nothing is playing");
            return;
        };
        let Some(dir) = collections_dir() else {
            // The car has no way to show this - a custom action that fails
            // looks exactly like one that was not pressed - so say it loudly
            // where it can be found afterwards.
            log::error!("cannot collect: the Music folder has not been resolved");
            self.say("no music folder");
            return;
        };
        let name = self
            .collect_into
            .clone()
            .unwrap_or_else(|| DEFAULT_COLLECTION.to_string());

        // Tags, so the collection reads as titles rather than filenames in
        // whatever opens it next - very likely the desktop.
        let track = rustamp_library::read_metadata(&path);
        match rustamp_library::collection::add(&dir, &name, &track) {
            // A tick either way: the track is in the list, which is what
            // the driver wanted to know. Saying "already there" with the
            // same button would be a distinction without a difference at
            // the wheel, and the phone's own message still draws it.
            Ok(Added::AlreadyThere) => {
                self.say(format!("already in {name}"));
                self.mark_collected();
            }
            Ok(made) => {
                self.collect_into = Some(name.clone());
                self.say(format!("added to {name}"));
                self.mark_collected();
                if made == Added::Created {
                    self.show_new_collections();
                }
            }
            Err(e) => {
                log::error!("could not add to {name}: {e}");
                self.say("could not save");
            }
        }
    }

    /// Make `name` the collection that tracks are added to, creating the
    /// file so it shows up in the lists straight away.
    pub fn choose_collection(&mut self, name: &str) {
        let name = rustamp_library::collection::sanitize(name);
        let Some(dir) = collections_dir() else {
            self.say("no music folder");
            return;
        };
        if let Err(e) = rustamp_library::collection::create(&dir, &name) {
            log::error!("could not create {name}: {e}");
            self.say("could not save");
            return;
        }
        self.say(format!("collecting into {name}"));
        self.collect_into = Some(name);
        self.show_new_collections();
    }

    /// Turn the car's add button into a tick for a moment, and make sure
    /// the car hears about it now rather than at the next heartbeat.
    fn mark_collected(&mut self) {
        self.collected_until = Some(Instant::now() + COLLECTED_FOR);
        self.last_pushed = None;
    }

    /// Whether the button should still be showing a tick, clearing the
    /// deadline once it has passed so the push that changes it back happens
    /// exactly once.
    fn just_collected(&mut self) -> bool {
        match self.collected_until {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                self.collected_until = None;
                false
            }
            None => false,
        }
    }

    /// Re-read the folder on screen when a collection has just appeared in
    /// it.
    ///
    /// The browser reads a directory once and keeps the listing, so a
    /// collection created while looking at the root - or at the Playlists
    /// folder itself - would not show up until you navigated away and came
    /// back. The scroll position is kept, because losing your place in 493
    /// folders to acknowledge a new file would be a poor trade.
    fn show_new_collections(&mut self) {
        let Some(dir) = collections_dir() else { return };
        let Some(browser) = self.browser.as_mut() else {
            return;
        };
        if browser.cwd() != dir && Some(browser.cwd()) != dir.parent() {
            return;
        }
        let scroll = browser.scroll;
        browser.refresh();
        browser.scroll = scroll.min(browser.entries().len().saturating_sub(1));
    }

    /// Play the collection called `name`, from where collections are kept.
    pub fn play_collection(&mut self, name: &str) {
        self.play_collection_at(name, 0);
    }

    /// Play the collection called `name`, starting at its `index`th track -
    /// what tapping a song in the car's listing of it means.
    pub fn play_collection_at(&mut self, name: &str, index: usize) {
        let Some(dir) = collections_dir() else {
            self.say("no music folder");
            return;
        };
        self.play_playlist_file_at(&rustamp_library::collection::path_of(&dir, name), index);
    }

    /// Play a playlist file: its tracks become the queue, in their saved
    /// order.
    ///
    /// Takes a path rather than a name because the browser offers *any*
    /// `.m3u` in the library as a row, not only the ones in `Playlists` -
    /// a list that came with an album has every right to be played.
    pub fn play_playlist_file(&mut self, path: &Path) {
        self.play_playlist_file_at(path, 0);
    }

    /// As [`Self::play_playlist_file`], but starting at the `index`th entry
    /// of the file.
    ///
    /// The index counts entries in the file, not tracks that turned out to
    /// be here: the car listed the file, so that is what it is pointing at.
    pub fn play_playlist_file_at(&mut self, path: &Path, index: usize) {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "playlist".to_string());
        let list = if path.exists() {
            match rustamp_library::Playlist::load(path) {
                Ok(list) => list,
                Err(e) => {
                    log::error!("could not open {}: {e}", path.display());
                    self.say("could not open");
                    return;
                }
            }
        } else {
            // A collection chosen but not yet filled, which is not an error.
            rustamp_library::Playlist::new(name.clone())
        };
        // A collection names files that may have been moved or may belong to
        // the other machine entirely; playing the ones that are here beats
        // refusing the lot.
        let tracks: Vec<PathBuf> = list
            .tracks
            .iter()
            .map(|t| t.path.clone())
            .filter(|p| p.is_file())
            .collect();
        if tracks.is_empty() {
            self.say(format!("{name} is empty"));
            return;
        }
        let missing = list.len() - tracks.len();
        if missing > 0 {
            log::warn!("{missing} of {name}'s {} tracks are not here", list.len());
        }
        // The browser follows the first track rather than the folder the
        // list came from, which may hold no music at all and would leave the
        // window blank.
        let dir = tracks[0]
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf());
        // The index is into the file, and the tracks that are missing have
        // just been dropped, so it has to be translated: the first surviving
        // entry at or after the one asked for.
        let start = list
            .tracks
            .iter()
            .take(index)
            .filter(|t| t.path.is_file())
            .count()
            .min(tracks.len() - 1);
        let count = tracks.len();
        self.play_tracks_from(tracks, &dir, Some(start));
        self.queue_root = None;
        self.say(format!("{name}: {count} tracks"));
    }

    pub fn say(&mut self, message: impl Into<String>) {
        let message = message.into();
        log::info!("{message}");
        self.message = Some((message.to_uppercase(), Instant::now()));
    }

    /// How many tracks are queued, for the playlist window to show.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Go back to following the folder on screen.
    pub fn clear_queue(&mut self) {
        if self.queue_root.is_some() {
            log::info!("queue cleared; following the open folder again");
        }
        self.queue.clear();
        self.queue_root = None;
        // What it was a shuffle of has gone. With shuffle still on, the next
        // step makes a new order of whatever is chosen next.
        self.forget_shuffle();
    }

    /// Turn shuffle on or off: the skin's button and the car's.
    ///
    /// On makes a new order of what is playing, starting from the song
    /// playing now. Off forgets it, and Next carries on in order from the
    /// same song. Setting it to what it already is does nothing - in
    /// particular, it does not reshuffle.
    pub fn set_shuffle(&mut self, on: bool) {
        if self.shuffle == on {
            return;
        }
        self.shuffle = on;
        if on {
            let base = self.base_tracks();
            if !base.is_empty() {
                self.make_shuffle(base, self.playing.clone());
            }
        } else {
            self.forget_shuffle();
        }
    }

    /// Make a new shuffled order of `tracks`, with `first` at the front, and
    /// write it down at once.
    fn make_shuffle(&mut self, tracks: Vec<PathBuf>, first: Option<PathBuf>) {
        self.shuffled = shuffle::make(tracks, first.as_deref(), &mut shuffle::Rng::from_clock());
        self.shuffle_id = self.shuffle_id.wrapping_add(1);
        // Made from the staged handful while the library is walked again;
        // the walk landing makes it again from everything.
        self.shuffle_partial = self.queue_rebuilding;
        self.shuffle_checked = false;
        log::info!("new shuffle of {} tracks", self.shuffled.len());
        self.save_shuffle();
        self.find_repeated_songs();
    }

    fn forget_shuffle(&mut self) {
        if !self.shuffled.is_empty() {
            log::info!("shuffle of {} tracks put away", self.shuffled.len());
        }
        self.shuffled.clear();
        self.shuffle_partial = false;
        self.shuffle_id = self.shuffle_id.wrapping_add(1);
        if let Some(dir) = platform::data_dir() {
            shuffle::remove(&dir.join(shuffle::FILE));
        }
    }

    fn save_shuffle(&self) {
        let Some(dir) = platform::data_dir() else {
            return;
        };
        let file = dir.join(shuffle::FILE);
        if let Err(e) = shuffle::save(&file, &self.shuffled, self.shuffle_checked) {
            log::warn!("could not write the shuffle: {e}");
        }
    }

    /// Look for the same song more than once in the order - a single that
    /// is also on a compilation - and drop the later copies.
    ///
    /// Reading the tags of thousands of files takes a while, so it happens
    /// on a thread of its own after playback has started, and the result is
    /// only taken if the order it read is still the one playing.
    fn find_repeated_songs(&self) {
        if self.shuffled.len() < 2 {
            return;
        }
        let order = self.shuffled.clone();
        let id = self.shuffle_id;
        let spawned = std::thread::Builder::new()
            .name("rustamp-repeats".into())
            .spawn(move || {
                let started = Instant::now();
                let tracks: Vec<rustamp_library::Track> = order
                    .iter()
                    .map(|p| rustamp_library::read_metadata(p))
                    .collect();
                with_player(|p| p.drop_repeated_songs(id, &tracks, started));
            });
        if let Err(e) = spawned {
            log::warn!("could not check the shuffle for repeats: {e}");
        }
    }

    fn drop_repeated_songs(
        &mut self,
        id: u64,
        tracks: &[rustamp_library::Track],
        started: Instant,
    ) {
        if id != self.shuffle_id {
            log::info!("the shuffle changed while it was checked for repeats");
            return;
        }
        let drop = shuffle::repeated_songs(&self.shuffled, tracks, self.playing.as_deref());
        log::info!(
            "checked {} tracks for repeats in {:.0}s: {} found",
            tracks.len(),
            started.elapsed().as_secs_f32(),
            drop.len()
        );
        self.shuffle_checked = true;
        if drop.is_empty() {
            // Written anyway, so the order is marked as checked.
            self.save_shuffle();
            return;
        }
        for path in &drop {
            log::info!("same song twice; leaving out {}", path.display());
        }
        let drop: std::collections::HashSet<PathBuf> = drop.into_iter().collect();
        self.shuffled.retain(|p| !drop.contains(p));
        self.save_shuffle();
    }

    /// Bring the play order in step with the tracks there actually are.
    ///
    /// Done here rather than at every place that changes the list: the list
    /// comes from the queue *or* the folder on screen, either can change
    /// without passing through one place, and a queue that widens from 16 to
    /// 6204 mid-track would otherwise leave the order describing a list that
    /// no longer exists. The cursor is put back on whatever is playing by
    /// path, so it survives a reshuffle, a widen, or a track the car chose
    /// by media id without going through the order at all.
    fn sync_order(&mut self, tracks: &[PathBuf]) {
        self.order.set_len(tracks.len());
        // Never shuffled here: under shuffle the list itself is the
        // shuffled order, made once and kept, and this only walks it. A
        // shuffling `PlayQueue` rolled a new order whenever the list changed
        // length or came to its end.
        self.order.set_shuffle(false);
        // A shuffle that reaches its last song goes back to the top of the
        // same order, rather than stopping or rolling a new one.
        let wrap = self.repeat || (self.shuffle && !self.shuffled.is_empty());
        self.order.set_repeat(if wrap {
            RepeatMode::All
        } else {
            RepeatMode::Off
        });
        match self
            .playing
            .as_ref()
            .and_then(|p| tracks.iter().position(|t| t == p))
        {
            Some(i) => {
                self.order.jump_to(i);
            }
            // Nothing playing, or playing something outside this list: the
            // next move should start from the beginning of the order rather
            // than from wherever the cursor was left.
            None => self.order.unset(),
        }
    }

    /// Move one track along the play order - which under shuffle is a
    /// shuffled order, not a fresh roll of the dice.
    ///
    /// That is the whole point of keeping an order: Previous replays the
    /// track you just heard, and shuffle plays everything once before it
    /// comes round again.
    pub fn skip(&mut self, delta: i32) {
        self.step(delta < 0, true);
    }

    /// What happens when a track runs out.
    ///
    /// Repeat here means repeat the queue, which is what a single latching
    /// button can honestly mean. Unlike the Next button this stops at the
    /// end when repeat is off, rather than wrapping - except under shuffle,
    /// which goes round its order again.
    pub fn advance(&mut self) {
        self.step(false, false);
    }

    /// One move along the order, stepping over files that have gone.
    fn step(&mut self, back: bool, manual: bool) {
        let tracks = self.tracks();
        if tracks.is_empty() {
            return;
        }
        self.sync_order(&tracks);
        for _ in 0..tracks.len().min(MAX_MISSING) {
            let next = if back {
                self.order.previous()
            } else {
                self.order.next(manual)
            };
            let Some(path) = next.and_then(|i| tracks.get(i).cloned()) else {
                log::info!("end of the queue, and repeat is off");
                return;
            };
            if path.is_file() {
                self.play_file(path);
                return;
            }
            log::warn!("{} is not there any more; stepping over it", path.display());
        }
        log::warn!("nothing playable within {MAX_MISSING} tracks");
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.apply_volume();
    }

    /// Push the slider's volume to the engine, quieter while ducked.
    fn apply_volume(&self) {
        let level = if self.ducked {
            self.volume * DUCK_LEVEL
        } else {
            self.volume
        };
        self.engine.set_volume(level);
    }

    /// Take audio focus if we do not already hold it.
    ///
    /// A refusal means something else is unwilling to give way - a call in
    /// progress, say - and playing anyway would just talk over it.
    fn take_focus(&mut self) -> bool {
        if self.holds_focus {
            return true;
        }
        if platform::request_audio_focus() {
            self.holds_focus = true;
            true
        } else {
            log::warn!("audio focus refused; not starting playback");
            false
        }
    }

    /// Pause without forgetting why, so focus can decide about resuming.
    fn pause_now(&mut self) {
        if self.engine.state() == PlaybackState::Playing {
            self.paused_at = Some(self.engine.position());
            self.engine.pause();
        }
    }

    /// What the system did with audio focus.
    fn on_focus(&mut self, change: Focus) {
        match change {
            Focus::Duck => {
                self.ducked = true;
                self.apply_volume();
            }
            Focus::Gain => {
                self.ducked = false;
                self.apply_volume();
                self.holds_focus = true;
                if self.paused_by_focus {
                    self.paused_by_focus = false;
                    log::info!("focus back; resuming");
                    self.start_or_resume();
                }
            }
            Focus::LossTransient => {
                if self.engine.state() == PlaybackState::Playing {
                    self.pause_now();
                    self.paused_by_focus = true;
                }
            }
            Focus::Loss => {
                // Gone for good: stay down, and stop holding something we
                // are not using.
                self.pause_now();
                self.paused_by_focus = false;
                self.holds_focus = false;
                self.ducked = false;
                platform::abandon_audio_focus();
            }
        }
    }

    pub fn set_balance(&mut self, balance: i32) {
        self.balance = balance;
        self.engine.set_balance(balance);
    }

    pub fn apply_eq(&mut self) {
        self.engine.set_equalizer(self.eq.clamped());
    }

    pub fn seek(&mut self, secs: f64) {
        self.engine.seek(secs);
        // The system extrapolates the position from the last state it was
        // given, so without this the car's scrubber and the notification keep
        // counting on from where the track *was* for up to a heartbeat.
        self.next_state_push = Instant::now();
    }

    /// One turn of playback: whatever the outside world asked for, the end of
    /// a track, and telling the system where things stand.
    ///
    /// Driven by the pump thread, so it runs identically with the window up,
    /// with the window gone, and in a process that never had one.
    fn pump(&mut self) {
        // Settled before the transport commands, so a command acts on where
        // focus actually stands: a Play arriving in the same turn as a Loss
        // then re-asks for focus, and is refused if someone else still has
        // it, rather than playing over them.
        for change in platform::take_focus_changes() {
            self.on_focus(change);
        }

        // The route changed under us. The stream stays bound to the device
        // it was opened on, so without this the music plays on into a car
        // that is no longer plugged in - the position advances and nothing
        // comes out of anything.
        if platform::take_output_changed() {
            log::info!("audio route changed; reopening the output");
            self.engine.reopen_output();
        }

        for action in platform::take_actions() {
            match action {
                Action::Play => self.start_or_resume(),
                // Pause, not toggle. The skin's own Pause button toggles the
                // way Winamp's does, but a Pause from the notification, the
                // lock screen or a car means pause - and toggling there
                // turned "pause" into "play" whenever it arrived at an
                // already-paused player.
                Action::Pause => {
                    self.pause_now();
                    self.paused_by_focus = false;
                }
                Action::Stop => self.stop(),
                // The buttons wrap at the end of the queue, where a track
                // running out stops: pressing Next is asking for another
                // track, and refusing at the end of a shuffle would look
                // like a dead button.
                Action::Next => self.skip(1),
                // And Previous walks the same order backwards, so it
                // replays what you just heard rather than rolling again.
                Action::Prev => self.skip(-1),
                // The shuffle button in the car. It sets rather than flips,
                // so the skin's own button and the car's cannot end up
                // disagreeing about which way shuffle is.
                Action::Shuffle(on) => {
                    log::info!("shuffle {on} (from the system)");
                    self.set_shuffle(on);
                }
                // The car's other button: keep this track.
                Action::Collect => self.collect_playing(),
            }
        }

        // What was chosen in the car. Taking only the last avoids churning
        // through a burst of taps, and the newest is what was meant.
        if let Some(chosen) = platform::take_play_requests().pop() {
            match chosen {
                browser::Chosen::Track(path) => {
                    // Choosing one track means Next and Previous follow that
                    // folder again, not whatever was queued earlier.
                    self.clear_queue();
                    self.follow_in_browser(&path);
                    self.play_file(path);
                }
                browser::Chosen::Folder { dir, shuffle } => self.queue_folder(dir, shuffle),
                browser::Chosen::PlayList(name) => self.play_collection(&name),
                browser::Chosen::PlayListAt(name, index) => self.play_collection_at(&name, index),
                // Chosen from the car, so there is no keyboard: this picks
                // an existing collection, or starts the default one.
                browser::Chosen::CollectInto(name) => self.choose_collection(&name),
                // Browsable rows are not played, and a refused id is not
                // acted on at all.
                browser::Chosen::AllMusic
                | browser::Chosen::Lists
                | browser::Chosen::List(_)
                | browser::Chosen::Nothing => {}
            }
        }

        if let Some(err) = self.engine.take_error() {
            log::error!("engine: {err}");
        }
        if self.engine.take_track_ended() {
            log::info!("track ended");
            self.advance();
        }

        self.push_state();
        self.save_if_due();
    }

    /// Tell the MediaSession and the notification what the player is doing.
    ///
    /// Re-posting a notification several times a second would be absurd, so
    /// this only speaks up when the transport or the track changes - plus the
    /// slow heartbeat for the position.
    fn push_state(&mut self) {
        if !platform::service_attached() {
            return;
        }
        let playing = self.engine.state() == PlaybackState::Playing;

        // Audio from a process with no foreground service is stopped shortly
        // after it starts. The window asks for this itself when it opens; a
        // process the car bound has to ask for it the moment it plays.
        if playing && !self.foreground {
            platform::ensure_foreground();
            self.foreground = true;
        }

        if self.art_for.as_deref() != self.playing.as_deref() {
            let art = self
                .playing
                .as_deref()
                .and_then(rustamp_library::read_cover);
            log::info!(
                "cover for {}: {}",
                self.title,
                match &art {
                    Some(bytes) => format!("{} bytes", bytes.len()),
                    None => "none".into(),
                }
            );
            platform::set_artwork(art.as_deref());
            self.art_for = self.playing.clone();
            // The cover only reaches the car on the next metadata push, and
            // the guard below skips one that says nothing new. Two tracks
            // with the same title - a live and a studio take, the same song
            // on two compilations - would otherwise keep the first one's
            // cover until the heartbeat came round.
            self.last_pushed = None;
        }

        // A new track has been asked for but the engine has not opened it
        // yet, so its position and length are still the last track's. Wait
        // for it - see LOAD_GRACE - and then push at once.
        if let Some((generation, since)) = self.pending_load {
            if self.engine.generation() != generation {
                self.pending_load = None;
                self.last_pushed = None;
            } else if since.elapsed() < LOAD_GRACE {
                return;
            } else {
                // It would not open. Say what we can rather than nothing.
                self.pending_load = None;
            }
        }

        // Shuffle and the collection are in here so that changing either
        // pushes: the car draws both buttons from what the session was last
        // told, and without this they would wait for the track to change
        // before they caught up.
        let collection = self
            .collect_into
            .clone()
            .unwrap_or_else(|| DEFAULT_COLLECTION.to_string());
        // In the tuple so the tick both appears and goes away promptly:
        // without it the change back would wait for the heartbeat.
        let collected = self.just_collected();
        let current = (
            playing,
            self.title.clone(),
            self.shuffle,
            collection.clone(),
            collected,
        );
        // The heartbeat is only for the position, which only moves while the
        // track does. A stopped player that kept re-posting its notification
        // every few seconds would be burning battery to say nothing.
        let due = playing && Instant::now() >= self.next_state_push;
        if !due && self.last_pushed.as_ref() == Some(&current) {
            return;
        }
        platform::update_state(
            playing,
            &self.track_title,
            &self.artist,
            &self.album,
            self.engine.position().as_millis() as i64,
            self.engine.duration().unwrap_or_default().as_millis() as i64,
            self.shuffle,
            &collection,
            collected,
        );
        self.last_pushed = Some(current);
        self.next_state_push = Instant::now() + HEARTBEAT;
    }
}

/// Something unpredictable to pick with.
///
/// One random choice does not justify a dependency; the clock's nanoseconds
/// are unpredictable enough to choose a track or a folder.
fn seed() -> usize {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize)
}

/// The one player in the process.
///
/// A `Mutex` rather than a channel because the window reads it every frame to
/// draw, and a reply-per-field conversation would be far more machinery for
/// the same thing. Every critical section here is a handful of atomic reads
/// or a message to the engine's own worker thread, so holding it over a frame
/// is not contention worth avoiding.
static PLAYER: Mutex<Option<Player>> = Mutex::new(None);

/// Run `f` against the player, creating it on first use.
pub fn with_player<T>(f: impl FnOnce(&mut Player) -> T) -> T {
    let mut guard = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Player::new))
}

/// Pick up where the last run left off.
///
/// Safe to call from anywhere, as often as you like: the activity and the
/// service both do, and whichever gets there first wins. Does nothing until
/// the data directory is known, which is the one thing it needs.
pub fn restore() {
    let Some(dir) = platform::data_dir() else {
        log::warn!("no data directory yet; nothing to restore from");
        return;
    };
    with_player(|p| p.restore(&dir));
}

/// Start the thread that drives playback. Safe to call from anywhere, as
/// often as you like: the window and the service both do, and whichever comes
/// first wins.
pub fn ensure_pump() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("rustamp-pump".into())
            .spawn(|| loop {
                with_player(|p| p.pump());
                std::thread::sleep(PUMP_INTERVAL);
            });
        match spawned {
            Ok(_) => log::info!("playback pump started"),
            Err(e) => log::error!("could not start the playback pump: {e}"),
        }
    });
}
