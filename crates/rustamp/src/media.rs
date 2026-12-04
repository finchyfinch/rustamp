//! Media keys and the system's now-playing controls.
//!
//! Rather than grabbing the keyboard's media keys globally — which fails as
//! soon as another player holds them — RustAmp joins the operating system's
//! own media session, the way current players do:
//!
//! * **Windows**: the System Media Transport Controls, the overlay that
//!   appears with the volume and media keys, which also shows the title;
//! * **Linux**: MPRIS over D-Bus, where GNOME, KDE and most panels send the
//!   media keys and show what is playing;
//! * **macOS**: Now Playing and the remote command centre.
//!
//! The keys go to whichever player the system considers current — the one
//! most recently playing. Like the tray, none of this may fail loudly: a
//! session with no media service simply has no media keys.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

/// How far a plain "fast forward" or "rewind" seeks: the same as Winamp's
/// arrow keys.
const SEEK_STEP: f64 = 5.0;
/// How far the position may drift from what the system was last told before
/// it is told again. While playing, the system runs the clock on by itself.
const POSITION_SLACK: Duration = Duration::from_millis(1500);

/// What the system's media controls asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaCommand {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    /// Seek by this many seconds, forward or (negative) back.
    SeekBy(f64),
    /// Seek to this point in the track.
    SeekTo(Duration),
    /// Bring the player to the front.
    Raise,
    Quit,
}

impl MediaCommand {
    /// Translate what the platform sent. Volume and opening URIs are left to
    /// the system and the file manager.
    fn from_event(event: MediaControlEvent) -> Option<MediaCommand> {
        let step = |direction: SeekDirection, secs: f64| match direction {
            SeekDirection::Forward => secs,
            SeekDirection::Backward => -secs,
        };
        Some(match event {
            MediaControlEvent::Play => MediaCommand::Play,
            MediaControlEvent::Pause => MediaCommand::Pause,
            MediaControlEvent::Toggle => MediaCommand::PlayPause,
            MediaControlEvent::Stop => MediaCommand::Stop,
            MediaControlEvent::Next => MediaCommand::Next,
            MediaControlEvent::Previous => MediaCommand::Previous,
            MediaControlEvent::Seek(direction) => MediaCommand::SeekBy(step(direction, SEEK_STEP)),
            MediaControlEvent::SeekBy(direction, by) => {
                MediaCommand::SeekBy(step(direction, by.as_secs_f64()))
            }
            MediaControlEvent::SetPosition(MediaPosition(to)) => MediaCommand::SeekTo(to),
            MediaControlEvent::Raise => MediaCommand::Raise,
            MediaControlEvent::Quit => MediaCommand::Quit,
            MediaControlEvent::SetVolume(_) | MediaControlEvent::OpenUri(_) => return None,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Playing,
    Paused,
}

/// What the system's controls should show.
#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<Duration>,
    pub status: Status,
    pub position: Duration,
}

/// The playback state the system was last told.
struct Shown {
    status: Status,
    position: Duration,
    at: Instant,
}

impl Shown {
    /// Where the system thinks playback has got to by `now`.
    fn expected(&self, now: Instant) -> Duration {
        match self.status {
            Status::Playing => self.position + now.saturating_duration_since(self.at),
            _ => self.position,
        }
    }
}

/// True when the system needs telling about the playback state again: it
/// changed, or the position jumped — a seek — rather than just running on.
fn needs_update(shown: Option<&Shown>, status: Status, position: Duration, now: Instant) -> bool {
    match shown {
        None => true,
        Some(shown) if shown.status != status => true,
        Some(shown) => {
            let expected = shown.expected(now);
            let drift = if expected > position {
                expected - position
            } else {
                position - expected
            };
            drift > POSITION_SLACK
        }
    }
}

type TrackKey = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Duration>,
);

/// RustAmp's place in the system's media session, or a stand-in when there
/// is none.
pub struct Media {
    controls: Option<MediaControls>,
    commands: Option<Receiver<MediaCommand>>,
    unavailable: Option<String>,
    /// What the controls were last shown, so updates go only on change.
    shown_track: Option<TrackKey>,
    shown: Option<Shown>,
}

impl Media {
    /// Join the system's media session. `window` is the main window's native
    /// handle, which Windows ties the controls to; elsewhere it is unused.
    /// Never fails: without a media service the reason is kept and every
    /// method does nothing.
    pub fn new(window: Option<*mut c_void>) -> Media {
        if cfg!(target_os = "windows") && window.is_none() {
            return Media::unavailable("no window to attach the media controls to".into());
        }
        let config = PlatformConfig {
            display_name: "RustAmp",
            dbus_name: "rustamp",
            hwnd: window,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(controls) => controls,
            Err(e) => return Media::unavailable(format!("{e:?}")),
        };
        let (tx, rx) = mpsc::channel();
        // Called on the platform's own thread; the UI polls the channel.
        let attached = controls.attach(move |event| {
            if let Some(command) = MediaCommand::from_event(event) {
                let _ = tx.send(command);
            }
        });
        if let Err(e) = attached {
            return Media::unavailable(format!("{e:?}"));
        }
        Media {
            controls: Some(controls),
            commands: Some(rx),
            unavailable: None,
            shown_track: None,
            shown: None,
        }
    }

    fn unavailable(reason: String) -> Media {
        Media {
            controls: None,
            commands: None,
            unavailable: Some(reason),
            shown_track: None,
            shown: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.controls.is_some()
    }

    /// Why there are no media controls, if there are not.
    pub fn unavailable_reason(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }

    /// The next command from a media key or the system's controls.
    pub fn poll(&self) -> Option<MediaCommand> {
        self.commands.as_ref()?.try_recv().ok()
    }

    /// Keep what the system shows in step. Cheap to call every frame: it
    /// only talks to the system when something changed.
    pub fn update(&mut self, now: &NowPlaying) {
        let Some(controls) = self.controls.as_mut() else {
            return;
        };
        let track = (
            now.title.clone(),
            now.artist.clone(),
            now.album.clone(),
            now.duration,
        );
        if self.shown_track.as_ref() != Some(&track) {
            let _ = controls.set_metadata(MediaMetadata {
                title: now.title.as_deref(),
                artist: now.artist.as_deref(),
                album: now.album.as_deref(),
                cover_url: None,
                duration: now.duration,
            });
            self.shown_track = Some(track);
            // A new track: its state and position need saying too.
            self.shown = None;
        }
        let instant = Instant::now();
        if needs_update(self.shown.as_ref(), now.status, now.position, instant) {
            let progress = Some(MediaPosition(now.position));
            let playback = match now.status {
                Status::Stopped => MediaPlayback::Stopped,
                Status::Playing => MediaPlayback::Playing { progress },
                Status::Paused => MediaPlayback::Paused { progress },
            };
            let _ = controls.set_playback(playback);
            self.shown = Some(Shown {
                status: now.status,
                position: now.position,
                at: instant,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn platform_events_become_player_commands() {
        use MediaControlEvent as E;
        for (event, command) in [
            (E::Play, Some(MediaCommand::Play)),
            (E::Pause, Some(MediaCommand::Pause)),
            (E::Toggle, Some(MediaCommand::PlayPause)),
            (E::Stop, Some(MediaCommand::Stop)),
            (E::Next, Some(MediaCommand::Next)),
            (E::Previous, Some(MediaCommand::Previous)),
            (
                E::Seek(SeekDirection::Forward),
                Some(MediaCommand::SeekBy(5.0)),
            ),
            (
                E::Seek(SeekDirection::Backward),
                Some(MediaCommand::SeekBy(-5.0)),
            ),
            (
                E::SeekBy(SeekDirection::Backward, secs(10)),
                Some(MediaCommand::SeekBy(-10.0)),
            ),
            (
                E::SetPosition(MediaPosition(secs(42))),
                Some(MediaCommand::SeekTo(secs(42))),
            ),
            (E::Raise, Some(MediaCommand::Raise)),
            (E::Quit, Some(MediaCommand::Quit)),
            (E::SetVolume(0.5), None),
            (E::OpenUri("file:///x.mp3".into()), None),
        ] {
            assert_eq!(
                MediaCommand::from_event(event.clone()),
                command,
                "{event:?}"
            );
        }
    }

    #[test]
    fn the_state_is_sent_first_time_and_whenever_it_changes() {
        let t0 = Instant::now();
        assert!(needs_update(None, Status::Playing, secs(0), t0));
        let shown = Shown {
            status: Status::Playing,
            position: secs(10),
            at: t0,
        };
        assert!(
            needs_update(Some(&shown), Status::Paused, secs(10), t0),
            "paused"
        );
        assert!(
            needs_update(Some(&shown), Status::Stopped, secs(0), t0),
            "stopped"
        );
    }

    #[test]
    fn a_playing_position_is_left_to_run_until_it_jumps() {
        let t0 = Instant::now();
        let shown = Shown {
            status: Status::Playing,
            position: secs(10),
            at: t0,
        };
        let later = t0 + secs(3);
        assert!(
            !needs_update(Some(&shown), Status::Playing, secs(13), later),
            "just running on"
        );
        assert!(
            needs_update(Some(&shown), Status::Playing, secs(60), later),
            "a seek forward"
        );
        assert!(
            needs_update(Some(&shown), Status::Playing, secs(2), later),
            "a seek back"
        );
    }

    #[test]
    fn a_paused_position_stands_still() {
        let t0 = Instant::now();
        let shown = Shown {
            status: Status::Paused,
            position: secs(10),
            at: t0,
        };
        assert!(!needs_update(
            Some(&shown),
            Status::Paused,
            secs(10),
            t0 + secs(30)
        ));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn without_a_window_there_are_no_controls_and_no_panic() {
        let media = Media::new(None);
        assert!(!media.is_active());
        assert!(media.unavailable_reason().unwrap().contains("window"));
        assert_eq!(media.poll(), None);
    }
}
