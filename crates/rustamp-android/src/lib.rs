//! Spike: RustAmp's existing skin renderer, drawing to an Android surface.
//!
//! The point of this crate is to answer one question — does the pixel-exact
//! classic-skin renderer in `rustamp-ui` reach a phone screen unchanged? —
//! without porting the player. There is no audio, no library scan and no
//! input handling beyond a tap, and the skin is compiled in rather than read
//! from storage, so nothing here depends on permissions or asset plumbing.
//!
//! What it does prove: `winit` + `softbuffer` give us a linear `0xAARRGGBB`
//! surface on Android, `Canvas::scale_into` fills it at a whole-number zoom,
//! and `hit.rs` turns a touch into the same `Widget` a mouse would have hit.
//!
//! The layout logic in [`stack_for`] is the real design decision this spike
//! exists to test, so it is plain portable code with tests, not Android code.

pub mod browser;
pub mod tone;

#[cfg(target_os = "android")]
mod platform;

use core::time::Duration;

use rustamp_skin::Skin;
use rustamp_ui::canvas::Canvas;
use rustamp_ui::layout::{PlaylistLayout, PLAYLIST_H, PLAYLIST_STEP_H, WINDOW_H, WINDOW_W};
use rustamp_ui::view::{
    EqView, MainView, PlaylistRow, PlaylistView, Transport, VisFrame, VisKind, BARS,
};
use rustamp_ui::{draw, hit};

/// The stock skin, compiled in. A real build reads skins from storage; for the
/// spike this keeps the APK self-contained and the test honest about the
/// renderer rather than about file access.
pub const BUILTIN_SKIN: &[u8] = include_bytes!("../../../assets/skins/base-2.91.wsz");

/// How the three windows share one phone surface.
///
/// Desktop RustAmp gives main, equalizer and playlist their own OS windows and
/// lets them snap together. A phone has one surface, so they are composited
/// into a single tall canvas in the order they dock by default — which is how
/// the original looked docked anyway.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    /// The whole-number zoom the skin is drawn at.
    pub scale: u32,
    /// The playlist's size, snapped to Winamp's own resize grid.
    pub playlist: PlaylistLayout,
    /// The composited canvas size, in skin pixels.
    pub logical: (u32, u32),
    /// Where the scaled canvas sits on the surface, in physical pixels.
    /// Negative means the stack is taller than the surface and is clipped.
    pub origin: (i32, i32),
}

/// The shortest the stack can be: main and equalizer at their fixed 116 rows
/// each, plus a playlist at its 232-row default minimum.
pub const MIN_STACK_H: u32 = WINDOW_H * 2 + PLAYLIST_H;

/// Choose a zoom and a playlist height for a surface of this size.
///
/// The zoom is always a whole number — a fractional scale would smear the
/// one-pixel bevels the whole renderer is built to preserve — and it is the
/// largest that fits the layout *both* ways: 275 columns across, and the
/// 464-row minimum stack down. Width alone is not enough, because in
/// landscape a 2400-pixel surface would pick 8x and push most of the playlist
/// off the bottom.
///
/// Whatever vertical space is left once main and equalizer have taken their
/// 116 rows each goes to the playlist, rounded down onto Winamp's 29-pixel
/// resize step so its frame sprites still tile exactly.
pub fn stack_for(surface_w: u32, surface_h: u32) -> Stack {
    let by_width = surface_w / WINDOW_W;
    let by_height = surface_h / MIN_STACK_H;
    let scale = by_width.min(by_height).clamp(1, 8);

    // Rows of skin available at this zoom, and what is left for the playlist
    // once the two fixed-height windows have taken theirs.
    let rows = surface_h / scale;
    let spare = rows.saturating_sub(WINDOW_H * 2);

    // Round *down* onto the 29-pixel step. `PlaylistLayout::snap` rounds to
    // the nearest, which on a 1080x2400 phone picks a playlist 29 rows taller
    // than the screen can show and pushes the bottom frame off the surface.
    // Below the 232-row default there is nothing left to give, so a surface
    // too short even at 1x clips - there is no honest alternative.
    let steps = spare.saturating_sub(PLAYLIST_H) / PLAYLIST_STEP_H;
    let playlist = PlaylistLayout::snap(WINDOW_W, PLAYLIST_H + steps * PLAYLIST_STEP_H);

    let logical = (WINDOW_W, WINDOW_H * 2 + playlist.height);
    let origin = (
        (surface_w as i32 - (logical.0 * scale) as i32) / 2,
        (surface_h as i32 - (logical.1 * scale) as i32) / 2,
    );

    Stack { scale, playlist, logical, origin }
}

/// Everything the composited frame needs to know about the player.
///
/// The spike draws from this rather than reaching into the engine, so the
/// layout and drawing can be tested on a desktop with no audio device.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub transport: Transport,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub title: String,
    pub kbps: Option<u32>,
    pub khz: Option<u32>,
    pub stereo: bool,
    pub vis: VisFrame,
    /// The browser's title bar text, where the playlist shows its name.
    pub list_title: String,
    /// The browser's rows, drawn by the playlist window.
    pub rows: Vec<PlaylistRow>,
    /// What the playlist's total-time corner says. Used for the permission
    /// state and for errors, which are the two things a user needs told.
    pub status: String,
    pub scroll: usize,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            transport: Transport::Stopped,
            position: Duration::ZERO,
            duration: None,
            title: String::new(),
            kbps: None,
            khz: None,
            stereo: true,
            vis: VisFrame { kind: VisKind::Spectrum, ..Default::default() },
            list_title: "Music".into(),
            rows: Vec::new(),
            status: String::new(),
            scroll: 0,
        }
    }
}

/// A plausible-looking spectrum, so the analyser is visible while nothing is
/// actually playing.
fn demo_vis() -> VisFrame {
    // `bars` and `peaks` are Vecs that default to empty, so they have to be
    // built to length rather than indexed into.
    let bars: Vec<f32> = (0..BARS)
        .map(|i| {
            let t = i as f32 / BARS as f32;
            (1.0 - t).powf(1.6) * 0.9 + 0.05
        })
        .collect();
    let peaks = bars.iter().map(|b| (b + 0.12).min(1.0)).collect();
    VisFrame { kind: VisKind::Spectrum, bars, peaks, ..Default::default() }
}

/// A snapshot with nothing playing, for drawing before the engine has loaded
/// anything and for tests that only care about layout.
pub fn demo_snapshot() -> Snapshot {
    let entries = [
        ("alpha album", "<DIR>"),
        ("Zebra Album", "<DIR>"),
        ("01 - Llama Whippin' Intro.mp3", "MP3"),
        ("02 - Heroines.flac", "FLAC"),
        ("03 - Thin Ice.ogg", "OGG"),
    ];
    Snapshot {
        transport: Transport::Playing,
        position: Duration::from_secs(260),
        duration: Some(Duration::from_secs(600)),
        title: "1. DJ Mike Llama - Llama Whippin' Intro".into(),
        kbps: Some(128),
        khz: Some(44),
        stereo: true,
        vis: demo_vis(),
        list_title: "Music".into(),
        rows: entries
            .iter()
            .enumerate()
            .map(|(i, (title, detail))| PlaylistRow {
                title: (*title).into(),
                duration: (*detail).into(),
                selected: i == 2,
                playing: i == 2,
            })
            .collect(),
        status: "5 items".into(),
        scroll: 0,
    }
}

/// Draw main, equalizer and playlist into one canvas of `stack.logical` size.
pub fn compose(skin: &Skin, stack: Stack, now: &Snapshot) -> Canvas {
    let main_view = MainView {
        transport: now.transport,
        position: now.position,
        duration: now.duration,
        title: now.title.clone(),
        kbps: now.kbps,
        khz: now.khz,
        stereo: now.stereo,
        volume: 0.74,
        balance: 0,
        shuffle: true,
        repeat: false,
        eq_open: true,
        playlist_open: true,
        vis: now.vis.clone(),
        ..Default::default()
    };
    let eq_view = EqView {
        enabled: true,
        preamp_db: 2.0,
        bands_db: [0.0, 3.0, 6.0, 4.0, 0.0, -2.0, -4.0, -1.0, 3.0, 6.0],
        ..Default::default()
    };
    let pl_view = PlaylistView {
        active: true,
        name: now.list_title.clone(),
        rows: now.rows.clone(),
        scroll: now.scroll,
        total_time: now.status.clone(),
        vis: now.vis.clone(),
        ..Default::default()
    };

    let mut stacked = Canvas::new(stack.logical.0, stack.logical.1);

    let mut part = Canvas::new(WINDOW_W, WINDOW_H);
    draw::main_window(&mut part, skin, &main_view);
    blit_canvas(&mut stacked, &part, 0, 0);

    draw::eq_window(&mut part, skin, &eq_view);
    blit_canvas(&mut stacked, &part, 0, WINDOW_H as i32);

    let mut pl = Canvas::new(stack.playlist.width, stack.playlist.height);
    draw::playlist_window(&mut pl, skin, stack.playlist, &pl_view);
    blit_canvas(&mut stacked, &pl, 0, (WINDOW_H * 2) as i32);

    stacked
}

fn blit_canvas(dst: &mut Canvas, src: &Canvas, dx: i32, dy: i32) {
    for y in 0..src.height {
        let ty = dy + y as i32;
        if ty < 0 || ty as u32 >= dst.height {
            continue;
        }
        for x in 0..src.width {
            let tx = dx + x as i32;
            if tx < 0 || tx as u32 >= dst.width {
                continue;
            }
            dst.pixels[(ty as u32 * dst.width + tx as u32) as usize] =
                src.pixels[(y * src.width + x) as usize];
        }
    }
}

/// Turn a touch on the surface into the widget under it, if any.
///
/// This is the whole of touch input for the spike: the same `hit.rs` the
/// desktop build uses, with the surface offset and zoom undone first. Note
/// what it does *not* do - enlarge the targets. Winamp's transport buttons are
/// 23x18 skin pixels, about 25dp at 3x on a 440dpi phone, roughly half
/// Android's 48dp guidance, so a real build wants padded hit rectangles.
pub fn widget_at(stack: Stack, touch_x: f64, touch_y: f64) -> Option<rustamp_ui::view::Widget> {
    match target_at(stack, touch_x, touch_y, 0) {
        Target::Main(w) | Target::Eq(w) | Target::Playlist(w) => Some(w),
        _ => None,
    }
}

/// What a touch landed on, across all three stacked windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Main(rustamp_ui::view::Widget),
    Eq(rustamp_ui::view::Widget),
    /// A row of the browser list, as an index into its entries.
    Row(usize),
    /// A playlist-window control that is not the list itself.
    Playlist(rustamp_ui::view::Widget),
    None,
}

/// Map a touch to the control under it.
///
/// `scroll` is the browser's first visible row, needed to turn a y position
/// inside the list into an entry index.
pub fn target_at(stack: Stack, touch_x: f64, touch_y: f64, scroll: usize) -> Target {
    let lx = (touch_x as i32 - stack.origin.0) / stack.scale as i32;
    let ly = (touch_y as i32 - stack.origin.1) / stack.scale as i32;
    if lx < 0 || ly < 0 || lx >= stack.logical.0 as i32 {
        return Target::None;
    }

    if ly < WINDOW_H as i32 {
        return hit::main_window(lx, ly, false).map_or(Target::None, Target::Main);
    }
    if ly < (WINDOW_H * 2) as i32 {
        return hit::eq_window(lx, ly - WINDOW_H as i32, false)
            .map_or(Target::None, Target::Eq);
    }

    // The playlist's own coordinate space starts below the other two windows.
    let py = ly - (WINDOW_H * 2) as i32;
    // Rows are tested before the window's controls, because `hit` reports the
    // whole list area as one widget and the row index is what we actually act
    // on.
    if let Some(row) = stack.playlist.row_at(lx, py, scroll) {
        return Target::Row(row);
    }
    hit::playlist_window(stack.playlist, lx, py, false).map_or(Target::None, Target::Playlist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_1080p_phone_gets_a_3x_stack_that_fits() {
        // 1080x2340 is the common portrait phone. 275*4 would be 1100, wider
        // than the screen, so width has to pick 3.
        let s = stack_for(1080, 2200);
        assert_eq!(s.scale, 3, "275*3=825 fits in 1080, 275*4=1100 does not");
        assert_eq!(s.logical.0, WINDOW_W);
        assert!(
            s.logical.1 * s.scale <= 2200,
            "stack {} at {}x must fit 2200 rows",
            s.logical.1,
            s.scale
        );
        assert!(s.origin.0 > 0 && s.origin.1 >= 0, "centred, not clipped: {:?}", s.origin);
    }

    #[test]
    fn a_1440p_phone_gets_a_5x_stack() {
        let s = stack_for(1440, 3000);
        assert_eq!(s.scale, 5, "275*5=1375 fits in 1440");
    }

    #[test]
    fn the_playlist_takes_the_spare_height_on_the_resize_grid() {
        let s = stack_for(1080, 2200);
        assert!(
            s.playlist.height > PLAYLIST_H,
            "a tall phone should grow the playlist past its {PLAYLIST_H} default, got {}",
            s.playlist.height
        );
        assert_eq!(
            (s.playlist.height - PLAYLIST_H) % 29,
            0,
            "playlist height {} must sit on Winamp's 29px step",
            s.playlist.height
        );
    }

    #[test]
    fn a_narrow_surface_still_gets_a_usable_scale() {
        let s = stack_for(200, 400);
        assert_eq!(s.scale, 1, "never below 1x");
    }

    #[test]
    fn the_pixel_6_surface_is_not_clipped() {
        // The AVD this spike was first checked on. Rounding the playlist to
        // the *nearest* 29-row step put 2436 rows on a 2400-row screen here,
        // so the playlist's bottom frame fell off the surface.
        let s = stack_for(1080, 2400);
        assert_eq!(s.scale, 3);
        assert!(
            s.logical.1 * s.scale <= 2400,
            "stack {}x{} = {} rows must fit 2400",
            s.logical.1,
            s.scale,
            s.logical.1 * s.scale
        );
        assert!(s.origin.1 >= 0, "should be centred, not clipped: {:?}", s.origin);
    }

    #[test]
    fn the_stack_fits_every_surface_that_can_hold_it() {
        // Portrait and landscape, across every plausible phone and tablet
        // surface. The only size allowed to overflow is one too small for the
        // 464-row minimum stack even at 1x, where nothing would fit.
        for w in [480u32, 720, 1080, 1170, 1200, 1440, 1600, 2400, 2560] {
            for h in (480u32..=3200).step_by(7) {
                let s = stack_for(w, h);
                let used = s.logical.1 * s.scale;
                if h >= MIN_STACK_H {
                    assert!(
                        used <= h,
                        "{w}x{h}: stack of {} rows at {}x needs {used} > {h}",
                        s.logical.1,
                        s.scale
                    );
                    assert!(
                        s.origin.1 >= 0,
                        "{w}x{h}: should be centred, not clipped: {:?}",
                        s.origin
                    );
                } else {
                    assert_eq!(s.scale, 1, "{w}x{h}: too short for the stack, so 1x");
                }
                assert!(
                    (1..=8).contains(&s.scale),
                    "{w}x{h}: scale {} out of range",
                    s.scale
                );
                assert_eq!(
                    (s.playlist.height - PLAYLIST_H) % PLAYLIST_STEP_H,
                    0,
                    "{w}x{h}: playlist {} is off the resize grid",
                    s.playlist.height
                );
            }
        }
    }

    #[test]
    fn landscape_does_not_pick_a_zoom_the_height_cannot_hold() {
        // Width alone would choose 8x here (2400/275), leaving 135 rows for a
        // 464-row stack.
        let s = stack_for(2400, 1080);
        assert!(s.scale < 8, "height must cap the zoom, got {}x", s.scale);
        assert!(s.logical.1 * s.scale <= 1080);
        assert!(s.origin.1 >= 0);
    }

    #[test]
    fn the_builtin_skin_loads_and_composes() {
        let skin = Skin::from_archive(BUILTIN_SKIN, "base-2.91".into())
            .expect("the compiled-in skin must load");
        let stack = stack_for(1080, 2200);
        let canvas = compose(&skin, stack, &demo_snapshot());
        assert_eq!((canvas.width, canvas.height), stack.logical);
        assert!(
            canvas.pixels.iter().any(|&p| p & 0x00ff_ffff != 0),
            "the composed stack must not be blank"
        );
    }

    #[test]
    fn a_touch_in_the_browser_list_resolves_to_a_row() {
        let stack = stack_for(1080, 2400);
        let list = stack.playlist.list();
        // Third visible row, in the playlist's own coordinates.
        let py = list.y + (rustamp_ui::layout::PLAYLIST_ROW_H as i32 * 2) + 2;
        let ly = py + (WINDOW_H * 2) as i32;
        let tx = (stack.origin.0 + (list.x + 4) * stack.scale as i32) as f64;
        let ty = (stack.origin.1 + ly * stack.scale as i32) as f64;

        assert_eq!(target_at(stack, tx, ty, 0), Target::Row(2));
        // The same touch with the list scrolled down points further in.
        assert_eq!(target_at(stack, tx, ty, 10), Target::Row(12));
    }

    #[test]
    fn a_touch_on_the_playlist_frame_is_not_a_row() {
        let stack = stack_for(1080, 2400);
        // The playlist title bar, well above the list area.
        let ly = (WINDOW_H * 2) as i32 + 5;
        let tx = (stack.origin.0 + 40 * stack.scale as i32) as f64;
        let ty = (stack.origin.1 + ly * stack.scale as i32) as f64;
        assert!(
            !matches!(target_at(stack, tx, ty, 0), Target::Row(_)),
            "the title bar must not select a track"
        );
    }

    #[test]
    fn a_touch_on_the_play_button_hits_play() {
        let stack = stack_for(1080, 2200);
        // Centre of the main window's play button, in skin pixels, mapped out
        // to where a finger would land on the surface.
        let r = rustamp_ui::layout::main::BTN_PLAY;
        let cx = r.x + r.w as i32 / 2;
        let cy = r.y + r.h as i32 / 2;
        let tx = (stack.origin.0 + cx * stack.scale as i32) as f64;
        let ty = (stack.origin.1 + cy * stack.scale as i32) as f64;
        assert_eq!(widget_at(stack, tx, ty), Some(rustamp_ui::view::Widget::Play));
    }
}

// ----------------------------------------------------------------- Android
#[cfg(target_os = "android")]
mod android {
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use winit::application::ApplicationHandler;
    use winit::event::{TouchPhase, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::platform::android::activity::AndroidApp;
    use winit::platform::android::EventLoopBuilderExtAndroid;
    use winit::window::{Window, WindowId};

    use rustamp_audio::vis::Analyzer;
    use rustamp_audio::{output_devices, Engine, PlaybackState};
    use rustamp_skin::Skin;
    use rustamp_ui::layout::{self, PLAYLIST_ROW_H};
    use rustamp_ui::view::{PlaylistRow, Transport, Widget};

    use super::browser::{Activate, Browser};
    use super::platform::{self, Action, Permission};
    use super::{compose, stack_for, target_at, tone, Snapshot, Stack, Target, BUILTIN_SKIN};

    /// Redraw pace while playing. The desktop build uses the same 33ms.
    const FRAME: Duration = Duration::from_millis(33);
    /// How often to re-ask Java whether the permission has been granted.
    /// `NativeActivity` gives us no callback, so this is a poll - but at 30fps
    /// it would attach to the JVM thirty times a second for nothing.
    const PERMISSION_POLL: Duration = Duration::from_millis(400);

    struct Spike {
        skin: Skin,
        engine: Engine,
        analyzer: Analyzer,
        now: Snapshot,
        /// Kept for the JNI calls, which need the VM and activity pointers.
        app: AndroidApp,
        browser: Option<Browser>,
        perm: Permission,
        /// When the dialog was raised, or `None` if it has not been. The
        /// dialog is only ever raised once, and the time is kept because
        /// there is no callback to say whether it has been answered yet.
        asked_at: Option<Instant>,
        next_perm_check: Instant,
        /// The track handed to the engine, so the browser can mark it.
        playing: Option<PathBuf>,
        /// The generated sweep, played when there is nothing on the device.
        tone: PathBuf,
        /// Where pause left off, because resuming has to reopen the file.
        paused_at: Option<Duration>,
        /// Touch tracking, to tell a tap from a scroll.
        touch_start: Option<(f64, f64)>,
        touch_last_y: f64,
        dragged: bool,
        /// The foreground service is started once the activity is up, not
        /// from `android_main`, which runs before there is anything on screen.
        service_started: bool,
        /// What the notification was last told, so it is only re-posted when
        /// it would actually say something different.
        last_pushed: Option<(bool, String)>,
        next_state_push: Instant,
        window: Option<Arc<Window>>,
        surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
        stack: Option<Stack>,
    }

    impl Spike {
        /// Pull the engine's current state into the snapshot the frame draws
        /// from, and advance the spectrum analyser.
        fn tick(&mut self) {
            // Anything the lock screen, notification or a headset asked for
            // since the last frame. Handled here rather than on the Java
            // thread that raised it, so the engine is only ever driven from
            // this one.
            for action in platform::take_actions() {
                match action {
                    Action::Play => self.start_or_resume(),
                    Action::Pause => {
                        if self.engine.state() == PlaybackState::Playing {
                            self.paused_at = Some(self.engine.position());
                            self.engine.pause();
                        } else {
                            self.start_or_resume();
                        }
                    }
                    Action::Stop => {
                        self.paused_at = None;
                        self.engine.stop();
                    }
                    Action::Next => self.skip(1),
                    Action::Prev => self.skip(-1),
                }
            }

            let state = self.engine.state();
            self.now.transport = match state {
                PlaybackState::Playing => Transport::Playing,
                PlaybackState::Paused => Transport::Paused,
                _ => Transport::Stopped,
            };
            self.now.position = self.engine.position();
            self.now.duration = self.engine.duration();

            let rate = self.engine.sample_rate();
            self.now.khz = (rate > 0).then(|| rate / 1000);
            let kbps = self.engine.bitrate_kbps();
            self.now.kbps = (kbps > 0).then_some(kbps);
            self.now.stereo = self.engine.channels() >= 2;

            // The analyser reads the same tap the desktop build does, so the
            // bars are driven by the audio actually leaving the device.
            self.analyzer
                .set_bands(self.now.vis.style.bars.bar_count(layout::main::VISUALIZER.w));
            if state == PlaybackState::Playing {
                self.analyzer
                    .update(self.engine.vis_tap(), rate.max(44_100), FRAME.as_secs_f32());
            } else {
                self.analyzer.reset();
            }

            let vis = &mut self.now.vis;
            vis.bars.clear();
            vis.bars.extend_from_slice(self.analyzer.bars());
            vis.peaks.clear();
            vis.peaks.extend_from_slice(self.analyzer.peaks());
            vis.level_left = self.analyzer.level_left;
            vis.level_right = self.analyzer.level_right;
            vis.peak_left = self.analyzer.peak_left;
            vis.peak_right = self.analyzer.peak_right;

            if let Some(err) = self.engine.take_error() {
                log::error!("engine: {err}");
            }
            if self.engine.take_track_ended() {
                log::info!("track ended");
            }

            self.update_storage();
            self.push_state();
        }

        /// Tell the MediaSession and notification what the player is doing.
        ///
        /// Re-posting a notification thirty times a second would be absurd, so
        /// this only speaks up when the transport or the track changes - plus
        /// a slow heartbeat, because the system extrapolates the position from
        /// the last state it was given and will drift from a seek otherwise.
        fn push_state(&mut self) {
            if !self.service_started {
                return;
            }
            let playing = self.now.transport == Transport::Playing;
            let current = (playing, self.now.title.clone());
            let due = Instant::now() >= self.next_state_push;
            if !due && self.last_pushed.as_ref() == Some(&current) {
                return;
            }
            platform::update_state(
                &self.app,
                playing,
                &current.1,
                self.now.position.as_millis() as i64,
                self.now.duration.unwrap_or_default().as_millis() as i64,
            );
            self.last_pushed = Some(current);
            self.next_state_push = Instant::now() + Duration::from_secs(5);
        }

        /// Move to the next or previous track in the folder being browsed.
        fn skip(&mut self, delta: i32) {
            let tracks = match &self.browser {
                Some(b) => b.audio_paths(),
                None => return,
            };
            if tracks.is_empty() {
                return;
            }
            // Without a current track, Next starts at the top and Previous at
            // the bottom, which is what a transport button is expected to do.
            let next = match self.playing.as_ref().and_then(|p| {
                tracks.iter().position(|t| t == p)
            }) {
                Some(i) => i as i32 + delta,
                None if delta > 0 => 0,
                None => tracks.len() as i32 - 1,
            };
            if next < 0 || next >= tracks.len() as i32 {
                log::info!("no track {} of {}", next, tracks.len());
                return;
            }
            self.play_file(tracks[next as usize].clone());
        }

        /// Get the audio-read permission, then open the Music folder.
        ///
        /// `NativeActivity` never delivers `onRequestPermissionsResult` to
        /// native code, so the only way to learn what the user chose is to ask
        /// Java again on a later frame - hence the poll rather than a
        /// callback. It stops as soon as the browser exists.
        fn update_storage(&mut self) {
            if self.browser.is_none() && Instant::now() >= self.next_perm_check {
                self.next_perm_check = Instant::now() + PERMISSION_POLL;
                let before = self.perm;
                self.perm = platform::permission_state(&self.app, platform::audio_permission_name());
                if self.perm != before {
                    log::info!("permission {:?} -> {:?}", before, self.perm);
                }
                match self.perm {
                    Permission::Granted => {
                        let dir = platform::music_dir(&self.app);
                        let b = Browser::new(dir);
                        log::info!(
                            "opened {} with {} entries (error: {:?})",
                            b.cwd().display(),
                            b.entries().len(),
                            b.error
                        );
                        self.browser = Some(b);
                    }
                    Permission::Denied if self.asked_at.is_none() => {
                        self.asked_at = Some(Instant::now());
                        platform::request_permission(
                            &self.app,
                            platform::audio_permission_name(),
                        );
                    }
                    _ => {}
                }
            }

            let note = |text: &str| PlaylistRow {
                title: text.into(),
                duration: String::new(),
                selected: false,
                playing: false,
            };

            match &self.browser {
                Some(b) => {
                    self.now.list_title = b.title();
                    self.now.scroll = b.scroll;
                    match &b.error {
                        // Saying why beats an empty list that looks like an
                        // empty folder.
                        Some(e) => {
                            self.now.rows = vec![note(e)];
                            self.now.status = "error".into();
                        }
                        None if b.entries().is_empty() => {
                            self.now.rows = vec![note("No audio files here")];
                            self.now.status = "0".into();
                        }
                        None => {
                            self.now.rows = b.rows(self.playing.as_deref());
                            self.now.status = b.entries().len().to_string();
                        }
                    }
                }
                None => {
                    self.now.list_title = "Music".into();
                    self.now.scroll = 0;
                    // `checkSelfPermission` reads "denied" the whole time the
                    // dialog is still on screen, and there is no callback to
                    // say it has been answered. Calling it denied straight
                    // away told the user to go to Settings while the dialog
                    // was still in front of them, so saying so waits until
                    // the dialog has plainly had time to be answered.
                    const DIALOG_GRACE: Duration = Duration::from_secs(8);
                    let (row, status) = match self.perm {
                        Permission::Granted => ("Opening Music...", "wait"),
                        Permission::Denied => match self.asked_at {
                            Some(t) if t.elapsed() > DIALOG_GRACE => {
                                ("Permission denied - allow it in Settings", "denied")
                            }
                            Some(_) => ("Waiting for permission...", "ask"),
                            None => ("Checking permission...", "?"),
                        },
                        Permission::Unknown => ("Checking permission...", "?"),
                    };
                    self.now.rows = vec![note(row)];
                    self.now.status = status.into();
                }
            }
        }

        /// Begin playing, or pick up from where pause left off.
        ///
        /// Resuming cannot just call `Engine::play`. cpal's AAudio backend on
        /// Android will not restart a stream that has been paused:
        /// `Stream::play` returns an error, the engine reports "could not
        /// start the output stream", and the audio never comes back. Stop
        /// followed by play works, because that opens a fresh stream, so
        /// resume reloads the file and seeks back to where it stopped.
        ///
        /// The real port should fix this in `rustamp-audio` instead - most
        /// likely by holding the stream open and feeding it silence while
        /// paused, so there is no gap and no reopen.
        fn start_or_resume(&mut self) {
            let at = self.paused_at.take();
            // Whatever was last chosen in the browser, or the generated sweep
            // when nothing has been picked yet.
            let path = self.playing.clone().unwrap_or_else(|| self.tone.clone());
            self.engine.load(&path, true);
            if let Some(at) = at {
                self.engine.seek(at.as_secs_f64());
                log::info!("resumed by reopening the stream at {:.1}s", at.as_secs_f64());
            }
        }

        fn play_file(&mut self, path: PathBuf) {
            log::info!("playing {}", path.display());
            self.paused_at = None;
            self.now.title = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.engine.load(&path, true);
            self.playing = Some(path);
        }

        /// A touch is a tap or a scroll, and which it is only becomes clear
        /// once the finger moves - so the decision is made on release.
        fn on_touch(&mut self, touch: winit::event::Touch) {
            let Some(stack) = self.stack else { return };
            let row_px = (PLAYLIST_ROW_H * stack.scale) as f64;
            match touch.phase {
                TouchPhase::Started => {
                    self.touch_start = Some((touch.location.x, touch.location.y));
                    self.touch_last_y = touch.location.y;
                    self.dragged = false;
                }
                TouchPhase::Moved => {
                    let dy = touch.location.y - self.touch_last_y;
                    if dy.abs() < row_px {
                        return;
                    }
                    let rows = (dy / row_px).trunc() as i32;
                    self.touch_last_y += rows as f64 * row_px;
                    self.dragged = true;
                    let visible = stack.playlist.visible_rows();
                    if let Some(b) = &mut self.browser {
                        // Dragging down pulls earlier rows into view, so the
                        // index of the first visible row goes *down*.
                        b.scroll_by(-rows, visible);
                    }
                    self.tick();
                    self.redraw();
                }
                TouchPhase::Ended => {
                    let Some((sx, sy)) = self.touch_start.take() else {
                        return;
                    };
                    // A drag that scrolled the list must not also open
                    // whatever happened to be under the finger.
                    if !self.dragged {
                        self.on_tap(stack, sx, sy);
                    }
                }
                TouchPhase::Cancelled => self.touch_start = None,
            }
        }

        fn on_tap(&mut self, stack: Stack, x: f64, y: f64) {
            let scroll = self.browser.as_ref().map_or(0, |b| b.scroll);
            let target = target_at(stack, x, y, scroll);
            log::info!("tap at ({x:.0}, {y:.0}) -> {target:?}");
            match target {
                Target::Main(Widget::Play) => self.start_or_resume(),
                Target::Main(Widget::Pause) => {
                    if self.engine.state() == PlaybackState::Playing {
                        self.paused_at = Some(self.engine.position());
                        self.engine.pause();
                    } else {
                        self.start_or_resume();
                    }
                }
                Target::Main(Widget::Stop) => {
                    self.paused_at = None;
                    self.engine.stop();
                }
                Target::Row(i) => {
                    // The browser borrow has to end before `play_file` can
                    // touch the rest of `self`.
                    let action = self.browser.as_mut().map(|b| b.activate(i));
                    match action {
                        Some(Activate::Play(path)) => self.play_file(path),
                        Some(Activate::Navigated) => {
                            if let Some(b) = &self.browser {
                                log::info!("entered {}", b.cwd().display());
                            }
                        }
                        _ => return,
                    }
                }
                _ => return,
            }
            self.tick();
            self.redraw();
        }
    }

    impl Spike {
        fn redraw(&mut self) {
            let (Some(window), Some(surface)) = (self.window.clone(), self.surface.as_mut())
            else {
                return;
            };
            let size = window.inner_size();
            let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            else {
                return;
            };
            if let Err(e) = surface.resize(w, h) {
                log::error!("surface resize failed: {e}");
                return;
            }

            let stack = stack_for(size.width, size.height);
            if self.stack != Some(stack) {
                log::info!(
                    "surface {}x{} -> {}x skin, stack {}x{} logical, playlist {}x{}, origin {:?}",
                    size.width,
                    size.height,
                    stack.scale,
                    stack.logical.0,
                    stack.logical.1,
                    stack.playlist.width,
                    stack.playlist.height,
                    stack.origin,
                );
                self.stack = Some(stack);
            }

            let canvas = compose(&self.skin, stack, &self.now);

            // Scale the composed skin up by a whole number, then drop it onto
            // the surface at the centred origin. Everything outside is black,
            // the way the original's desktop showed through.
            let scaled_w = canvas.width * stack.scale;
            let scaled_h = canvas.height * stack.scale;
            let mut scaled = vec![0u32; (scaled_w * scaled_h) as usize];
            canvas.scale_into(&mut scaled, stack.scale);

            let mut buffer = match surface.buffer_mut() {
                Ok(b) => b,
                Err(e) => {
                    log::error!("could not lock the surface buffer: {e}");
                    return;
                }
            };
            buffer.fill(0xff00_0000);
            for sy in 0..scaled_h {
                let dy = stack.origin.1 + sy as i32;
                if dy < 0 || dy as u32 >= size.height {
                    continue;
                }
                for sx in 0..scaled_w {
                    let dx = stack.origin.0 + sx as i32;
                    if dx < 0 || dx as u32 >= size.width {
                        continue;
                    }
                    buffer[(dy as u32 * size.width + dx as u32) as usize] =
                        scaled[(sy * scaled_w + sx) as usize];
                }
            }
            if let Err(e) = buffer.present() {
                log::error!("present failed: {e}");
            }
        }
    }

    impl ApplicationHandler for Spike {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let attrs = Window::default_attributes().with_title("RustAmp");
            let window = match event_loop.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => {
                    log::error!("could not create a window: {e}");
                    return;
                }
            };
            match softbuffer::Context::new(window.clone())
                .and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()))
            {
                Ok(surface) => {
                    log::info!("surface created, {:?}", window.inner_size());
                    self.surface = Some(surface);
                    self.window = Some(window);

                    // Started here, not in `android_main`: a foreground
                    // service wants an app that is actually on screen.
                    if !self.service_started {
                        // Without POST_NOTIFICATIONS the service still runs,
                        // but its notification is silently dropped - so ask
                        // before starting rather than after.
                        if let Some(name) = platform::notification_permission_name() {
                            if platform::permission_state(&self.app, name) != Permission::Granted {
                                platform::request_permission(&self.app, name);
                            }
                        }
                        platform::start_service(&self.app);
                        self.service_started = true;
                    }

                    self.tick();
                    self.redraw();
                }
                Err(e) => log::error!("could not create a drawing surface: {e}"),
            }
        }

        fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
            // The service exists to outlive the window, so it has to be told
            // when the player is really going away - otherwise its
            // notification sits there with nothing behind it.
            log::info!("exiting; stopping the foreground service");
            self.engine.stop();
            platform::stop_service(&self.app);
        }

        fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
            // The surface goes away with the activity, so drop it rather than
            // drawing into something that no longer exists.
            log::info!("suspended; dropping the surface");
            self.surface = None;
            self.window = None;
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::Resized(_) | WindowEvent::RedrawRequested => self.redraw(),
                WindowEvent::Touch(touch) => self.on_touch(touch),
                _ => {}
            }
        }

        /// Keep a steady frame so the position counter and spectrum analyser
        /// move.
        ///
        /// This timer runs whatever the transport is doing, which looks
        /// wasteful but is the only correct choice: `Engine::load` hands the
        /// work to its worker thread, so playback starts *after* this returns.
        /// Gating the timer on `Playing` meant the loop set `Wait` while the
        /// engine was still opening the file, then blocked forever with no
        /// event left to wake it - audio ran on, and the UI never redrew.
        ///
        /// A real build should idle this down when stopped and in the
        /// background; at 30fps forever it would be a battery problem.
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            self.tick();
            self.redraw();
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + FRAME));
        }
    }

    pub fn main(app: AndroidApp) {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("RustAmp"),
        );
        log::info!("RustAmp spike starting");

        let skin = match Skin::from_archive(BUILTIN_SKIN, "base-2.91".into()) {
            Ok(s) => s,
            Err(e) => {
                log::error!("the compiled-in skin failed to load: {e}");
                return;
            }
        };
        log::info!("skin loaded");

        // The app's own data directory needs no permission, which keeps this
        // phase about the audio path rather than about scoped storage.
        let data_dir = app
            .internal_data_path()
            .unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
        if let Err(e) = std::fs::create_dir_all(&data_dir) {
            log::warn!("could not create {}: {e}", data_dir.display());
        }
        let tone_path = data_dir.join("rustamp-sweep.wav");
        match tone::write_sweep(&tone_path, 44_100, 30.0, 80.0, 8_000.0) {
            Ok(()) => log::info!("wrote test sweep to {}", tone_path.display()),
            Err(e) => {
                log::error!("could not write the test sweep: {e}");
                return;
            }
        }

        // Enumerating devices is the part most likely to behave differently
        // here, so say what cpal found before anything tries to open one.
        let devices = output_devices();
        if devices.is_empty() {
            log::warn!("cpal reported no output devices; the default may still open");
        }
        for d in &devices {
            log::info!("output device: {:?} default={}", d.name, d.is_default);
        }

        let engine = Engine::new();
        engine.set_volume(0.8);
        // Loaded but not started: the browser is the way in now, and the
        // sweep is only the fallback for a device with no music on it.
        engine.load(&tone_path, false);
        log::info!("engine started");

        // The event loop takes the app, and the JNI calls need it too.
        let app_for_jni = app.clone();
        log::info!("android sdk {}", AndroidApp::sdk_version());

        let event_loop = match EventLoop::builder().with_android_app(app).build() {
            Ok(el) => el,
            Err(e) => {
                log::error!("could not build the event loop: {e}");
                return;
            }
        };
        event_loop.set_control_flow(ControlFlow::Wait);

        let mut spike = Spike {
            skin,
            engine,
            analyzer: Analyzer::new(),
            now: Snapshot {
                title: "RustAmp Android spike".into(),
                ..Default::default()
            },
            app: app_for_jni,
            browser: None,
            perm: Permission::Unknown,
            asked_at: None,
            // Check straight away rather than after the first poll interval.
            next_perm_check: Instant::now(),
            playing: None,
            tone: tone_path,
            paused_at: None,
            touch_start: None,
            touch_last_y: 0.0,
            dragged: false,
            service_started: false,
            last_pushed: None,
            next_state_push: Instant::now(),
            window: None,
            surface: None,
            stack: None,
        };
        if let Err(e) = event_loop.run_app(&mut spike) {
            log::error!("event loop stopped: {e}");
        }
    }
}

/// NativeActivity's entry point. `android-activity` generates the C glue that
/// calls this, so there is no Java or Kotlin in the APK at all.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android::main(app);
}
