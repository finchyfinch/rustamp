//! The application: windows, input, and the wiring between the playback
//! engine, the library and the skinned UI.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustamp_audio::vis::{Analyzer, WINDOW_LEN};
use rustamp_audio::{output_devices, Engine, PlaybackState};
use rustamp_library::playlist::{is_playlist_path, PlaylistFormat};
use rustamp_library::{Library, PlayQueue, Playlist, RepeatMode, Scan, ScanEvent, Track};
use rustamp_skin::Skin;
use rustamp_ui::canvas::{Canvas, Rect};
use rustamp_ui::milk::{Audio, Visualiser};
use rustamp_ui::view::{PlaylistRow, Transport, VisKind, Widget};
use rustamp_ui::window::{FreeWindow, SkinWindow, Windowing};
use rustamp_ui::{draw, hit, layout, snap, EqView, MainView, PlaylistLayout, PlaylistView};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, WindowId};

use crate::config::{
    BarSetting, Config, PaletteSetting, Paths, RepeatSetting, ScopeSetting, VisSetting,
};
use crate::info::{self, EditKey, InfoPanel, Outcome};
use crate::instance::{Instance, Request};
use crate::media::{Media, MediaCommand, NowPlaying, Status as MediaStatus};
use crate::menu::{Action, Item, Menu, MenuId};
use crate::tray::{Tray, TrayCommand, TrayState};

/// The default skin, compiled in so the player always has something to draw
/// even before the user installs anything.
const DEFAULT_SKIN: &[u8] = include_bytes!("../../../assets/skins/base-2.91.wsz");

/// Redraw rate while something is moving.
const FRAME: Duration = Duration::from_millis(33);
/// How often the title marquee advances one character.
const MARQUEE_STEP: Duration = Duration::from_millis(220);
/// How long a status message occupies the title display before the track
/// title comes back.
const STATUS_DURATION: Duration = Duration::from_secs(4);
/// How often settings are written back to disk while running.
const SAVE_INTERVAL: Duration = Duration::from_secs(15);
/// Two clicks on the same playlist row within this window play it.
const DOUBLE_CLICK: Duration = Duration::from_millis(450);
/// While a dragged playlist row is held past the end of the list, it scrolls
/// one row this often.
const DRAG_SCROLL_STEP: Duration = Duration::from_millis(70);
/// Explorer starts one copy of the player per file when several are opened
/// at once, so their "Play" requests arrive separately. Any that arrive this
/// soon after the last join its playlist instead of replacing it.
const PLAY_BURST: Duration = Duration::from_millis(1500);
/// Redraw rate while the visualiser window is open.
const VIS_FRAME: Duration = Duration::from_millis(16);
/// How long Stop with fade-out takes.
const FADE_OUT: Duration = Duration::from_secs(3);
/// The crossfade lengths the menu offers, in seconds.
const CROSSFADE_CHOICES: [u32; 5] = [1, 2, 3, 5, 8];

/// Ten-band presets, matching the names Winamp shipped.
const EQ_PRESETS: &[(&str, [f32; 10])] = &[
    ("Flat", [0.0; 10]),
    (
        "Rock",
        [6.0, 4.0, -2.0, -4.0, -1.0, 2.0, 5.0, 7.0, 7.0, 7.0],
    ),
    (
        "Pop",
        [-1.0, 2.0, 4.0, 5.0, 3.0, 0.0, -1.0, -1.0, -1.0, -1.0],
    ),
    ("Jazz", [4.0, 3.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 3.0, 4.0]),
    (
        "Classical",
        [5.0, 4.0, 3.0, 2.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0],
    ),
    (
        "Dance",
        [7.0, 6.0, 2.0, 0.0, 0.0, -3.0, -4.0, -4.0, 0.0, 0.0],
    ),
    (
        "Bass boost",
        [9.0, 7.0, 5.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "Treble boost",
        [0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 5.0, 7.0, 8.0, 9.0],
    ),
    (
        "Vocal",
        [-2.0, -1.0, 2.0, 5.0, 6.0, 5.0, 3.0, 0.0, -1.0, -2.0],
    ),
];

/// What a mouse drag is currently doing.
#[derive(Clone, Debug)]
enum Drag {
    /// Moving a window, with the cursor's offset inside it and the other
    /// windows that are attached and should move along.
    Move {
        window: Which,
        grab: (i32, i32),
        attached: Vec<(Which, (i32, i32))>,
    },
    Position,
    Volume,
    Balance,
    EqBand(usize),
    EqPreamp,
    PlaylistScroll,
    PlaylistResize {
        grab: (i32, i32),
        origin: (u32, u32),
    },
    /// Dragging the selected playlist rows to a new place. `anchor` is the
    /// pressed row, followed as the block moves; `collapse` narrows the
    /// selection to it if the button comes up without a drag; `y` is the
    /// pointer, so holding it past the list keeps scrolling.
    PlaylistReorder {
        anchor: usize,
        moved: bool,
        collapse: bool,
        y: i32,
    },
    /// A button held down; the action fires on release if still inside.
    Button {
        window: Which,
        widget: Widget,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Which {
    Main,
    Eq,
    Playlist,
}

struct MenuWindow {
    window: SkinWindow,
    menu: Menu,
    hovered: Option<usize>,
    /// Where to put a submenu opened from this one.
    origin: (i32, i32),
}

/// The File Info window and its tag editor. Unlike a menu it stays open
/// while you click elsewhere, so edits are not lost to a stray click.
struct InfoWindow {
    window: SkinWindow,
    panel: InfoPanel,
    /// The file it describes, which is where a save goes.
    path: PathBuf,
    cursor: PhysicalPosition<f64>,
    /// Whether the pointer is over an edit box, showing a text cursor.
    text_cursor: bool,
}

/// The visualiser window — Winamp's "Start visualization plugin".
struct VisWindow {
    window: FreeWindow,
    vis: Visualiser,
    last_frame: Instant,
    /// For double-click to full screen.
    last_click: Option<Instant>,
}

impl InfoWindow {
    /// The pointer in skin pixels, kept fractional so a click lands between
    /// the right two letters even at 3x.
    fn skin_point(&self) -> (f32, f32) {
        let scale = self.window.scale().max(1) as f64;
        (
            (self.cursor.x / scale) as f32,
            (self.cursor.y / scale) as f32,
        )
    }
}

pub struct App {
    paths: Paths,
    config: Config,
    skin: Skin,
    default_skin: Skin,
    engine: Engine,
    library: Library,
    scan: Option<Scan>,
    status: Option<(String, Instant)>,
    /// The track title, kept apart from `main_view.title` so a status message
    /// can borrow the display without losing what is playing.
    now_playing: String,

    playlist: Playlist,
    queue: PlayQueue,
    selection: HashSet<usize>,
    pl_scroll: usize,
    pl_layout: PlaylistLayout,

    analyzer: Analyzer,
    main_view: MainView,
    eq_view: EqView,
    pl_view: PlaylistView,

    windowing: Windowing,
    tray: Option<Tray>,
    /// True while the windows are hidden to the tray.
    windows_hidden: bool,
    main: Option<SkinWindow>,
    eq: Option<SkinWindow>,
    pl: Option<SkinWindow>,
    menu: Option<MenuWindow>,
    info: Option<InfoWindow>,
    /// The system clipboard, opened on first use and kept: on X11, copied
    /// text lives only as long as the clipboard that owns it.
    clipboard: Option<arboard::Clipboard>,

    drag: Option<Drag>,
    cursor: PhysicalPosition<f64>,
    modifiers: winit::keyboard::ModifiersState,
    focused: Option<Which>,
    last_marquee: Instant,
    last_generation: u64,
    /// What the command line asked for, carried out once the windows exist.
    startup: Option<Request>,
    /// This copy's claim to be the one RustAmp, and the requests later
    /// copies hand over.
    instance: Option<Instance>,
    /// When the last "Play" request arrived, so a burst of them builds one
    /// playlist.
    last_play_request: Option<Instant>,
    /// Winamp's Ctrl+V: stop when this track ends instead of moving on.
    stop_after_current: bool,
    /// The track last given to the engine to follow this one.
    next_sent: Option<PathBuf>,
    /// The system's media controls: media keys and now playing.
    media: Option<Media>,
    vis_window: Option<VisWindow>,
    last_save: Instant,
    /// The last playlist row clicked, and when, for double-click detection.
    last_row_click: Option<(usize, Instant)>,
    /// When a row drag last scrolled the playlist.
    last_drag_scroll: Instant,
    quit: bool,
}

impl App {
    pub fn new() -> App {
        let paths = Paths::discover();
        let config = Config::load(&paths.config());
        let mut default_skin = Skin::from_archive(DEFAULT_SKIN, "base".into())
            .expect("the built-in skin should always load");
        rustamp_skin::rebrand::rebrand(&mut default_skin);

        let mut skin = match &config.skin {
            Some(path) => Skin::load(path).unwrap_or_else(|e| {
                eprintln!("rustamp: could not load skin {}: {e}", path.display());
                default_skin.clone()
            }),
            None => default_skin.clone(),
        };
        // Partial skins borrow whatever they left out from the default.
        skin.complete_from(&default_skin);

        let engine = Engine::new();
        engine.set_volume(config.volume);
        engine.set_balance(config.balance);
        engine.set_equalizer(config.eq.to_settings());
        if let Some(device) = &config.output_device {
            engine.set_device(Some(device.clone()));
        }
        engine.set_decode_options(decode_options(&paths, &config));
        engine.set_crossfade(Duration::from_secs(u64::from(config.crossfade_secs)));

        let mut library = Library::load(&paths.library()).unwrap_or_default();
        library.folders = config.media_folders.clone();

        // Restore the playlist from the last session.
        let playlist = Playlist::load(&paths.session_playlist()).unwrap_or_default();
        let mut queue = PlayQueue::new();
        queue.set_len(playlist.len());
        queue.set_shuffle(config.shuffle);
        queue.set_repeat(config.repeat.into());

        let pl_layout =
            PlaylistLayout::snap(config.playlist_window.width, config.playlist_window.height);

        let main_view = MainView {
            volume: config.volume,
            balance: config.balance,
            shuffle: config.shuffle,
            repeat: config.repeat != RepeatSetting::Off,
            show_remaining: config.show_remaining,
            eq_open: config.eq_window.visible,
            playlist_open: config.playlist_window.placement.visible,
            shaded: config.main_window.shaded,
            always_on_top: config.always_on_top,
            double_size: config.double_size,
            ..Default::default()
        };
        let zoom = double_size_zoom(config.double_size);
        let eq_view = EqView {
            enabled: config.eq.enabled,
            auto: config.eq.auto,
            preamp_db: config.eq.preamp_db,
            bands_db: config.eq.to_settings().bands_db,
            shaded: config.eq_window.shaded,
            ..Default::default()
        };

        App {
            paths,
            config,
            skin,
            default_skin,
            engine,
            library,
            scan: None,
            status: None,
            now_playing: "RustAmp".into(),
            playlist,
            queue,
            selection: HashSet::new(),
            pl_scroll: 0,
            pl_layout,
            analyzer: Analyzer::new(),
            main_view,
            eq_view,
            pl_view: PlaylistView::default(),
            windowing: {
                let mut windowing = Windowing::new();
                windowing.set_icon(
                    rustamp_icon::rgba(rustamp_icon::DEFAULT_SIZE),
                    rustamp_icon::DEFAULT_SIZE,
                    rustamp_icon::DEFAULT_SIZE,
                );
                windowing.set_zoom(zoom);
                windowing
            },
            tray: None,
            windows_hidden: false,
            main: None,
            eq: None,
            pl: None,
            menu: None,
            info: None,
            clipboard: None,
            drag: None,
            cursor: PhysicalPosition::new(0.0, 0.0),
            modifiers: winit::keyboard::ModifiersState::empty(),
            focused: Some(Which::Main),
            last_marquee: Instant::now(),
            last_generation: 0,
            startup: None,
            instance: None,
            last_play_request: None,
            stop_after_current: false,
            next_sent: None,
            media: None,
            vis_window: None,
            last_save: Instant::now(),
            last_row_click: None,
            last_drag_scroll: Instant::now(),
            quit: false,
        }
    }

    /// Files named on the command line, loaded once the windows exist.
    pub fn start_with(&mut self, request: Request, instance: Option<Instance>) {
        self.startup = Some(request);
        self.instance = instance;
    }

    /// Carry out a request from the command line or from another copy.
    fn open_request(&mut self, request: Request) {
        match request {
            Request::Play(paths) => {
                let tracks = self.tracks_from_paths(&paths);
                let in_burst = self
                    .last_play_request
                    .is_some_and(|at| at.elapsed() < PLAY_BURST);
                if in_burst {
                    self.add_tracks(tracks, true);
                } else {
                    let mut playlist = Playlist::new("Default");
                    playlist.tracks = tracks;
                    self.set_playlist(playlist, true);
                }
                self.last_play_request = Some(Instant::now());
            }
            // Enqueue only adds, as in Winamp; it never starts playback.
            Request::Enqueue(paths) => {
                let tracks = self.tracks_from_paths(&paths);
                self.add_tracks(tracks, false);
            }
            Request::Show => {}
        }
    }

    /// Requests other copies of RustAmp have handed over.
    fn handle_instance_requests(&mut self) {
        let mut requests = Vec::new();
        if let Some(instance) = &self.instance {
            while let Some(request) = instance.try_recv() {
                requests.push(request);
            }
        }
        for request in requests {
            self.open_request(request);
            self.bring_to_front();
        }
    }

    /// Show the player, from the tray or the taskbar, and give it focus.
    fn bring_to_front(&mut self) {
        if self.windows_hidden {
            self.set_windows_visible(true);
        }
        if let Some(main) = &self.main {
            main.window().set_minimized(false);
            main.window().focus_window();
        }
    }

    // ------------------------------------------------------------- windows

    fn window(&self, which: Which) -> Option<&SkinWindow> {
        match which {
            Which::Main => self.main.as_ref(),
            Which::Eq => self.eq.as_ref(),
            Which::Playlist => self.pl.as_ref(),
        }
    }

    fn which_of(&self, id: WindowId) -> Option<Which> {
        for (which, window) in [
            (Which::Main, &self.main),
            (Which::Eq, &self.eq),
            (Which::Playlist, &self.pl),
        ] {
            if window.as_ref().is_some_and(|w| w.id() == id) {
                return Some(which);
            }
        }
        None
    }

    fn open_windows(&mut self, event_loop: &ActiveEventLoop) {
        let on_top = self.config.always_on_top;
        if self.main.is_none() {
            let placement = self.config.main_window;
            let height = if placement.shaded {
                layout::SHADE_H
            } else {
                layout::WINDOW_H
            };
            match self.windowing.create(
                event_loop,
                "RustAmp",
                layout::WINDOW_W,
                height,
                Some((placement.x, placement.y)),
                on_top,
            ) {
                Ok(w) => self.main = Some(w),
                Err(e) => {
                    eprintln!("rustamp: {e}");
                    event_loop.exit();
                    return;
                }
            }
        }
        if self.config.eq_window.visible {
            self.open_eq(event_loop);
        }
        if self.config.playlist_window.placement.visible {
            self.open_playlist(event_loop);
        }
    }

    fn open_eq(&mut self, event_loop: &ActiveEventLoop) {
        if self.eq.is_some() {
            return;
        }
        let placement = self.config.eq_window;
        let height = if placement.shaded {
            layout::SHADE_H
        } else {
            layout::WINDOW_H
        };
        match self.windowing.create(
            event_loop,
            "RustAmp Equalizer",
            layout::WINDOW_W,
            height,
            Some((placement.x, placement.y)),
            self.config.always_on_top,
        ) {
            Ok(w) => self.eq = Some(w),
            Err(e) => self.set_status(format!("{e}")),
        }
        self.main_view.eq_open = self.eq.is_some();
    }

    fn open_playlist(&mut self, event_loop: &ActiveEventLoop) {
        if self.pl.is_some() {
            return;
        }
        let placement = self.config.playlist_window;
        let height = if placement.placement.shaded {
            layout::SHADE_H
        } else {
            self.pl_layout.height
        };
        match self.windowing.create(
            event_loop,
            "RustAmp Playlist",
            self.pl_layout.width,
            height,
            Some((placement.placement.x, placement.placement.y)),
            self.config.always_on_top,
        ) {
            Ok(w) => self.pl = Some(w),
            Err(e) => self.set_status(format!("{e}")),
        }
        self.main_view.playlist_open = self.pl.is_some();
    }

    fn close_menu(&mut self) {
        self.menu = None;
    }

    fn toggle_vis_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.vis_window.is_some() {
            self.close_vis_window();
        } else {
            self.open_vis_window(event_loop);
        }
    }

    fn open_vis_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.vis_window.is_some() {
            return;
        }
        // Where it was last time, or a comfortable size for this display.
        let (position, width, height) = match self.config.vis_window {
            Some(p) => (Some((p.x, p.y)), p.width, p.height),
            None => {
                let factor = self
                    .main
                    .as_ref()
                    .map_or(1.0, |w| w.window().scale_factor());
                (None, (640.0 * factor) as u32, (360.0 * factor) as u32)
            }
        };
        match self
            .windowing
            .create_free(event_loop, "RustAmp Visualiser", width, height, position)
        {
            Ok(window) => {
                let (w, h) = window.size();
                let mut vis = Visualiser::new(w, h);
                if let Some(name) = &self.config.vis_preset {
                    vis.set_preset_named(name);
                }
                vis.show_caption(
                    format!(
                        "{}      F full screen   \u{2190} \u{2192} presets   L hold",
                        vis.preset_name()
                    ),
                    5.0,
                );
                self.vis_window = Some(VisWindow {
                    window,
                    vis,
                    last_frame: Instant::now(),
                    last_click: None,
                });
            }
            Err(e) => self.set_status(format!("{e}")),
        }
    }

    fn close_vis_window(&mut self) {
        if let Some(vw) = self.vis_window.take() {
            self.remember_vis_window(&vw);
        }
    }

    fn remember_vis_window(&mut self, vw: &VisWindow) {
        if let Some((x, y, width, height)) = vw.window.placement() {
            self.config.vis_window = Some(crate::config::VisPlacement {
                x,
                y,
                width,
                height,
            });
        }
        self.config.vis_preset = Some(vw.vis.preset_name().to_string());
    }

    fn vis_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.redraw_vis(),
            WindowEvent::CloseRequested => self.close_vis_window(),
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(vw) = self.vis_window.as_mut() else {
                    return;
                };
                let double = vw.last_click.is_some_and(|at| at.elapsed() <= DOUBLE_CLICK);
                vw.last_click = if double { None } else { Some(Instant::now()) };
                if double {
                    vw.window.toggle_fullscreen();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let alt = self.modifiers.alt_key();
                let shift = self.modifiers.shift_key();
                let Some(vw) = self.vis_window.as_mut() else {
                    return;
                };
                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Escape) => {
                        if vw.window.is_fullscreen() {
                            vw.window.toggle_fullscreen();
                        } else {
                            self.close_vis_window();
                        }
                    }
                    Key::Named(NamedKey::Enter) if alt => vw.window.toggle_fullscreen(),
                    Key::Character("f") | Key::Character("F") => vw.window.toggle_fullscreen(),
                    Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::Space) => {
                        vw.vis.next_preset()
                    }
                    Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::Backspace) => {
                        vw.vis.previous_preset()
                    }
                    Key::Character("l") | Key::Character("L") => {
                        vw.vis.toggle_hold();
                    }
                    // Winamp's transport keys still work over the picture.
                    _ => {
                        self.on_key(event_loop, event.logical_key, shift);
                    }
                }
            }
            _ => {}
        }
    }

    fn redraw_vis(&mut self) {
        let Some(vw) = self.vis_window.as_mut() else {
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(vw.last_frame);
        vw.last_frame = now;
        let (w, h) = vw.window.size();
        vw.vis.resize(w, h);
        let audio = Audio {
            wave: &self.analyzer.waveform()[..],
            bands: self.analyzer.bars(),
        };
        vw.vis.advance(&audio, dt);
        let VisWindow { window, vis, .. } = vw;
        window.present_with(|surface| vis.draw(surface));
    }

    /// Join the system's media controls if wanted and not joined already.
    /// Needs the main window, which Windows ties the controls to.
    fn ensure_media(&mut self) {
        if !self.config.media_keys || self.media.is_some() {
            return;
        }
        let window = self.main.as_ref().and_then(|w| native_window(w.window()));
        let media = Media::new(window);
        if let Some(reason) = media.unavailable_reason() {
            // Not an error: plenty of sessions have no media service.
            eprintln!("rustamp: no media keys: {reason}");
        }
        self.media = Some(media);
    }

    /// Act on media keys and the system's controls, and keep what those
    /// controls show in step with the player.
    fn handle_media(&mut self, event_loop: &ActiveEventLoop) {
        let mut commands = Vec::new();
        if let Some(media) = &self.media {
            while let Some(command) = media.poll() {
                commands.push(command);
            }
        }
        for command in commands {
            match command {
                MediaCommand::Play => self.apply_action(event_loop, Action::Play),
                MediaCommand::Pause => self.engine.pause(),
                MediaCommand::PlayPause => {
                    if self.engine.state() == PlaybackState::Stopped {
                        self.apply_action(event_loop, Action::Play);
                    } else {
                        self.engine.toggle_play_pause();
                    }
                }
                MediaCommand::Stop => self.engine.stop(),
                MediaCommand::Next => self.advance(true),
                MediaCommand::Previous => self.previous(),
                MediaCommand::SeekBy(secs) => {
                    let to = (self.engine.position().as_secs_f64() + secs).max(0.0);
                    self.engine.seek(to);
                }
                MediaCommand::SeekTo(to) => self.engine.seek(to.as_secs_f64()),
                MediaCommand::Raise => self.bring_to_front(),
                MediaCommand::Quit => {
                    self.quit = true;
                    event_loop.exit();
                    return;
                }
            }
        }
        let now = self.media_now_playing();
        if let Some(media) = self.media.as_mut() {
            media.update(&now);
        }
    }

    /// What the system's media controls should show.
    fn media_now_playing(&self) -> NowPlaying {
        let track = self
            .queue
            .current()
            .and_then(|i| self.playlist.tracks.get(i));
        NowPlaying {
            title: track.map(|t| t.title.clone().unwrap_or_else(|| t.display_title())),
            artist: track.and_then(|t| t.artist.clone()),
            album: track.and_then(|t| t.album.clone()),
            duration: self.engine.duration(),
            status: match self.engine.state() {
                PlaybackState::Playing => MediaStatus::Playing,
                PlaybackState::Paused => MediaStatus::Paused,
                PlaybackState::Stopped => MediaStatus::Stopped,
            },
            position: self.engine.position(),
        }
    }

    /// Create the tray icon if it is wanted and not already there.
    ///
    /// Deliberately called after the event loop is running: on Windows the
    /// tray needs a message pump to exist before the icon is registered.
    fn ensure_tray(&mut self) {
        if !self.config.tray_enabled {
            return;
        }
        if self.tray.is_some() {
            return;
        }
        let tray = Tray::new(self.tray_state());
        if let Some(reason) = tray.unavailable_reason() {
            // Not an error: plenty of sessions simply have no tray.
            self.set_status(format!("No system tray: {reason}"));
        }
        self.tray = Some(tray);
    }

    fn tray_state(&self) -> TrayState {
        let state = self.engine.state();
        TrayState {
            playing: state == PlaybackState::Playing,
            paused: state == PlaybackState::Paused,
            title: self.now_playing.clone(),
            windows_visible: !self.windows_hidden,
        }
    }

    fn tray_is_active(&self) -> bool {
        self.tray.as_ref().is_some_and(|t| t.is_active())
    }

    /// Show or hide every player window at once.
    fn set_windows_visible(&mut self, visible: bool) {
        self.windows_hidden = !visible;
        for window in [&self.main, &self.eq, &self.pl].into_iter().flatten() {
            window.set_visible(visible);
        }
        // File Info hides and comes back with the rest, edits and all, and
        // so does the visualiser.
        if let Some(info) = &self.info {
            info.window.set_visible(visible);
        }
        if let Some(vw) = &self.vis_window {
            vw.window.set_visible(visible);
        }
        if !visible {
            // A menu left open would hang around with nothing behind it.
            self.close_menu();
        }
    }

    /// What the minimise button does, which depends on whether hiding to the
    /// tray would leave the player reachable.
    fn minimize_or_hide(&mut self, which: Which) {
        if self.config.minimize_to_tray && self.tray_is_active() {
            self.set_windows_visible(false);
        } else if let Some(window) = self.window(which) {
            window.minimize();
        }
    }

    fn handle_tray(&mut self, event_loop: &ActiveEventLoop) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let mut commands = Vec::new();
        while let Some(command) = tray.poll() {
            commands.push(command);
        }
        for command in commands {
            match command {
                TrayCommand::ToggleWindows => {
                    let visible = self.windows_hidden;
                    self.set_windows_visible(visible);
                    if visible {
                        if let Some(window) = &self.main {
                            window.window().focus_window();
                        }
                    }
                }
                TrayCommand::PlayPause => self.engine.toggle_play_pause(),
                TrayCommand::Play => self.apply_action(event_loop, Action::Play),
                TrayCommand::Stop => self.engine.stop(),
                TrayCommand::Next => self.advance(true),
                TrayCommand::Previous => self.previous(),
                TrayCommand::Quit => {
                    self.quit = true;
                    event_loop.exit();
                    return;
                }
            }
        }
        let state = self.tray_state();
        if let Some(tray) = self.tray.as_mut() {
            tray.update(state);
        }
    }

    fn open_menu(&mut self, event_loop: &ActiveEventLoop, id: MenuId, at: (i32, i32)) {
        let menu = self.build_menu(id);
        let (w, h) = menu.size();
        // Keep the menu on screen when it is opened near an edge.
        let (x, y) = self.clamp_to_monitor(at, w, h);
        match self
            .windowing
            .create(event_loop, "", w, h, Some((x, y)), true)
        {
            Ok(window) => {
                self.menu = Some(MenuWindow {
                    window,
                    menu,
                    hovered: None,
                    origin: (x, y),
                })
            }
            Err(e) => self.set_status(format!("{e}")),
        }
    }

    fn clamp_to_monitor(&self, at: (i32, i32), w: u32, h: u32) -> (i32, i32) {
        let scale = self.main.as_ref().map(|w| w.scale()).unwrap_or(1);
        let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
        let Some(monitor) = self
            .main
            .as_ref()
            .and_then(|w| w.window().current_monitor())
        else {
            return at;
        };
        let position = monitor.position();
        let size = monitor.size();
        let x =
            at.0.min(position.x + size.width as i32 - pw)
                .max(position.x);
        let y =
            at.1.min(position.y + size.height as i32 - ph)
                .max(position.y);
        (x, y)
    }

    // -------------------------------------------------------------- status

    fn set_status(&mut self, message: String) {
        eprintln!("rustamp: {message}");
        self.status = Some((message, Instant::now()));
    }

    // ------------------------------------------------------------ playback

    fn play_index(&mut self, index: usize) {
        let Some(track) = self.playlist.tracks.get(index) else {
            return;
        };
        let path = track.path.clone();
        self.queue.jump_to(index);
        self.engine.load(&path, true);
        self.refresh_now_playing();
    }

    /// Tell the engine which track comes next, whenever that changes, so it
    /// can crossfade into it or start it without a gap.
    fn sync_next_track(&mut self) {
        let wanted = if self.stop_after_current {
            None
        } else {
            self.queue
                .peek_next()
                .and_then(|i| self.playlist.tracks.get(i))
                .map(|track| track.path.clone())
        };
        if wanted != self.next_sent {
            self.engine.set_next(wanted.clone());
            self.next_sent = wanted;
        }
    }

    /// The engine moved on to `path` by itself: make it the current track.
    fn follow_engine_to(&mut self, path: &Path) {
        // The track it was given, unless the playlist changed since.
        let index = self
            .queue
            .peek_next()
            .filter(|&i| self.playlist.tracks.get(i).is_some_and(|t| t.path == path))
            .or_else(|| self.playlist.tracks.iter().position(|t| t.path == path));
        if let Some(index) = index {
            self.queue.jump_to(index);
        }
        // The engine used it up; offer whatever follows now.
        self.next_sent = None;
        self.refresh_now_playing();
    }

    fn toggle_stop_after_current(&mut self) {
        self.stop_after_current = !self.stop_after_current;
        self.set_status(if self.stop_after_current {
            "Will stop after the current track".into()
        } else {
            "Will carry on after the current track".into()
        });
    }

    fn refresh_now_playing(&mut self) {
        let current = self.queue.current();
        self.now_playing = match current.and_then(|i| self.playlist.tracks.get(i)) {
            Some(track) => format!("{}. {}", current.unwrap() + 1, track.display_title()),
            None => "RustAmp".into(),
        };
    }

    /// What the title display should show: a recent status message if there is
    /// one, otherwise the track.
    fn display_title(&self) -> &str {
        match &self.status {
            Some((message, at)) if at.elapsed() < STATUS_DURATION => message,
            _ => &self.now_playing,
        }
    }

    fn advance(&mut self, manual: bool) {
        match self.queue.next(manual) {
            Some(index) => self.play_index(index),
            None => {
                self.engine.stop();
                self.refresh_now_playing();
            }
        }
    }

    fn previous(&mut self) {
        if let Some(index) = self.queue.previous() {
            self.play_index(index);
        }
    }

    /// Replace the playlist and start from the first track.
    fn set_playlist(&mut self, playlist: Playlist, autoplay: bool) {
        self.playlist = playlist;
        self.selection.clear();
        self.pl_scroll = 0;
        self.queue.set_len(self.playlist.len());
        self.queue.unset();
        if autoplay && !self.playlist.is_empty() {
            self.advance(true);
        } else {
            self.refresh_now_playing();
        }
    }

    fn add_tracks(&mut self, tracks: Vec<Track>, autoplay_if_idle: bool) {
        if tracks.is_empty() {
            return;
        }
        let was_empty = self.playlist.is_empty();
        let added = tracks.len();
        for track in tracks {
            self.playlist.push(track);
        }
        self.queue.set_len(self.playlist.len());
        self.set_status(format!("Added {added} track(s)"));
        if was_empty && autoplay_if_idle {
            self.advance(true);
        }
    }

    /// Turn dropped or chosen paths into playlist entries, expanding folders
    /// and playlist files.
    fn tracks_from_paths(&self, paths: &[PathBuf]) -> Vec<Track> {
        let mut out = Vec::new();
        for path in paths {
            if path.is_dir() {
                let mut library = Library::default();
                library.add_folder(path.clone());
                let scan = library.start_scan();
                while let Ok(event) = scan.events.recv() {
                    if let ScanEvent::Done(result) = event {
                        out.extend(result.tracks);
                        break;
                    }
                }
            } else if is_playlist_path(path) {
                if let Ok(list) = Playlist::load(path) {
                    out.extend(list.tracks);
                }
            } else if rustamp_audio::is_supported_extension(path) {
                out.push(rustamp_library::read_metadata(path));
            }
        }
        // Store absolute paths: a playlist restored on the next run must not
        // depend on the working directory the player happened to start in.
        for track in out.iter_mut() {
            if let Ok(absolute) = std::fs::canonicalize(&track.path) {
                track.path = strip_extended_length_prefix(absolute);
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    // ------------------------------------------------------------- actions

    fn apply_action(&mut self, event_loop: &ActiveEventLoop, action: Action) {
        match action {
            Action::Open(id) => {
                // Submenus open beside their parent, and share its direction
                // so a playlist drop-up does not spawn a menu off the bottom.
                let at = self
                    .menu
                    .as_ref()
                    .map(|m| {
                        let scale = m.window.scale() as i32;
                        let x = m.origin.0 + (m.menu.size().0 as i32) * scale;
                        let y = if m.menu.opens_upward() {
                            m.origin.1 + (m.menu.size().1 as i32) * scale
                                - (self.build_menu(id.clone()).size().1 as i32) * scale
                        } else {
                            m.origin.1
                        };
                        (x, y)
                    })
                    .unwrap_or((100, 100));
                self.open_menu(event_loop, id, at);
                return; // keep the new menu open
            }
            Action::Play => {
                if self.engine.state() == PlaybackState::Stopped && self.queue.current().is_none() {
                    self.advance(true);
                } else {
                    self.engine.play();
                }
            }
            Action::Pause => self.engine.toggle_play_pause(),
            Action::Stop => self.engine.stop(),
            Action::FadeOut => self.engine.fade_out(FADE_OUT),
            Action::ToggleStopAfterCurrent => self.toggle_stop_after_current(),
            Action::SetCrossfade(secs) => {
                self.config.crossfade_secs = secs.min(crate::config::MAX_CROSSFADE_SECS);
                self.engine
                    .set_crossfade(Duration::from_secs(u64::from(self.config.crossfade_secs)));
            }
            Action::Next => self.advance(true),
            Action::Previous => self.previous(),
            Action::OpenFiles => self.pick_files(),
            Action::OpenFolder => self.pick_folder(),
            Action::AddFolderToLibrary => self.pick_library_folder(),
            Action::RemoveLibraryFolder(path) => {
                self.library.remove_folder(&path);
                self.config.media_folders = self.library.folders.clone();
                self.set_status(format!("Removed {}", path.display()));
            }
            Action::RescanLibrary => self.start_scan(),
            Action::AddLibraryToPlaylist => {
                let mut library = self.library.clone();
                library.sort_for_display();
                self.add_tracks(library.tracks, true);
            }
            Action::SelectDevice(id) => {
                self.config.output_device = id.clone();
                self.engine.set_device(id);
                self.set_status("Output device changed".into());
            }
            Action::ChooseSoundFont => self.pick_soundfont(),
            Action::ClearSoundFont => {
                self.config.midi_soundfont = None;
                self.push_decode_options();
                self.set_status("MIDI SoundFont cleared".into());
            }
            Action::LoadSkinFile => self.pick_skin(),
            Action::SelectSkin(path) => self.load_skin(path),
            Action::SetVisualization(mode) => {
                self.config.vis = mode;
                self.analyzer.reset();
            }
            Action::SetVisBars(bars) => {
                self.config.vis_bars = bars;
                self.analyzer.reset();
            }
            Action::SetVisPalette(palette) => self.config.vis_palette = palette,
            Action::SetVisScope(scope) => self.config.vis_scope = scope,
            Action::ToggleVisPeaks => self.config.vis_peaks = !self.config.vis_peaks,
            Action::ToggleVisWindow => self.toggle_vis_window(event_loop),
            Action::SetRepeat(mode) => {
                self.config.repeat = mode;
                self.queue.set_repeat(mode.into());
                self.main_view.repeat = mode != RepeatSetting::Off;
            }
            Action::ToggleShuffle => self.toggle_shuffle(),
            Action::ToggleEqualizer => self.toggle_eq(event_loop),
            Action::TogglePlaylist => self.toggle_playlist(event_loop),
            Action::ToggleAlwaysOnTop => {
                self.config.always_on_top = !self.config.always_on_top;
                let level = if self.config.always_on_top {
                    winit::window::WindowLevel::AlwaysOnTop
                } else {
                    winit::window::WindowLevel::Normal
                };
                for w in [&self.main, &self.eq, &self.pl].into_iter().flatten() {
                    w.window().set_window_level(level);
                }
                self.main_view.always_on_top = self.config.always_on_top;
            }
            Action::ToggleDoubleSize => self.set_double_size(!self.config.double_size),
            Action::ToggleMediaKeys => {
                self.config.media_keys = !self.config.media_keys;
                if self.config.media_keys {
                    self.ensure_media();
                    if let Some(reason) = self.media.as_ref().and_then(Media::unavailable_reason) {
                        self.set_status(format!("No media keys: {reason}"));
                    }
                } else {
                    self.media = None;
                }
            }
            Action::ToggleExplorer => {
                let result = if crate::shell::is_registered() {
                    crate::shell::unregister().map(|()| "Removed from Explorer menus")
                } else {
                    std::env::current_exe()
                        .and_then(|exe| crate::shell::register(&exe))
                        .map(|()| "Added to Explorer menus")
                };
                match result {
                    Ok(message) => self.set_status(message.into()),
                    Err(e) => self.set_status(format!("Explorer menus: {e}")),
                }
            }
            Action::FileInfo => self.open_file_info(event_loop, self.info_target(true)),
            Action::ToggleTray => {
                self.config.tray_enabled = !self.config.tray_enabled;
                if self.config.tray_enabled {
                    self.ensure_tray();
                } else {
                    // Replacing the tray drops the platform icon; make sure
                    // the user is not left with hidden windows and no way back.
                    self.tray = Some(Tray::disabled(self.tray_state()));
                    if self.windows_hidden {
                        self.set_windows_visible(true);
                    }
                }
            }
            Action::ToggleMinimizeToTray => {
                self.config.minimize_to_tray = !self.config.minimize_to_tray;
            }
            Action::ToggleTimeDisplay => {
                self.config.show_remaining = !self.config.show_remaining;
                self.main_view.show_remaining = self.config.show_remaining;
            }
            Action::NewPlaylist => self.set_playlist(Playlist::new("Default"), false),
            Action::LoadPlaylist => self.pick_playlist(),
            Action::SavePlaylist => self.save_playlist_as(),
            Action::SelectCollection(name) => {
                self.config.collect_into = Some(name.clone());
                self.set_status(format!("Collecting into {name}"));
            }
            Action::NewCollection => self.new_collection(),
            Action::CollectPlaying => self.collect_playing(),
            Action::CollectSelection => self.collect_selection(),
            Action::LoadCollection(name) => self.load_collection(&name),
            Action::ChooseCollectionsFolder => self.pick_collections_folder(),
            Action::RemoveSelected => {
                let mut indices: Vec<usize> = self.selection.iter().copied().collect();
                indices.sort_unstable();
                self.playlist.remove_indices(&indices);
                self.selection.clear();
                self.queue.set_len(self.playlist.len());
            }
            Action::RemoveAll => self.set_playlist(Playlist::new("Default"), false),
            Action::CropToSelection => {
                let indices: Vec<usize> = self.selection.iter().copied().collect();
                self.playlist.crop_to(&indices);
                self.selection.clear();
                self.queue.set_len(self.playlist.len());
            }
            Action::SelectAll => {
                self.selection = (0..self.playlist.len()).collect();
            }
            Action::SelectNone => self.selection.clear(),
            Action::InvertSelection => {
                self.selection = (0..self.playlist.len())
                    .filter(|i| !self.selection.contains(i))
                    .collect();
            }
            Action::SortByTitle => {
                self.playlist.sort_by_title();
                self.selection.clear();
            }
            Action::SortByPath => {
                self.playlist.sort_by_path();
                self.selection.clear();
            }
            Action::ReversePlaylist => {
                self.playlist.reverse();
                self.selection.clear();
            }
            Action::ApplyEqPreset(name) => {
                if let Some((_, bands)) = EQ_PRESETS.iter().find(|(n, _)| *n == name) {
                    self.eq_view.bands_db = *bands;
                    self.eq_view.enabled = true;
                    self.push_eq();
                }
            }
            Action::ResetEqualizer => {
                self.eq_view.bands_db = [0.0; 10];
                self.eq_view.preamp_db = 0.0;
                self.push_eq();
            }
            Action::About => self.set_status("RustAmp — a cross-platform Winamp 2 in Rust".into()),
            Action::Exit => {
                self.quit = true;
                event_loop.exit();
            }
        }
        self.close_menu();
    }

    fn toggle_shuffle(&mut self) {
        self.config.shuffle = !self.config.shuffle;
        self.queue.set_shuffle(self.config.shuffle);
        self.main_view.shuffle = self.config.shuffle;
    }

    fn toggle_repeat(&mut self) {
        let next = RepeatMode::from(self.config.repeat).toggled();
        self.config.repeat = next.into();
        self.queue.set_repeat(next);
        self.main_view.repeat = next != RepeatMode::Off;
    }

    fn toggle_eq(&mut self, event_loop: &ActiveEventLoop) {
        if self.eq.is_some() {
            if let Some(w) = &self.eq {
                let frame = w.frame();
                self.config.eq_window.x = frame.x;
                self.config.eq_window.y = frame.y;
            }
            self.eq = None;
            self.config.eq_window.visible = false;
            self.main_view.eq_open = false;
        } else {
            self.config.eq_window.visible = true;
            self.open_eq(event_loop);
        }
    }

    fn toggle_playlist(&mut self, event_loop: &ActiveEventLoop) {
        if self.pl.is_some() {
            if let Some(w) = &self.pl {
                let frame = w.frame();
                self.config.playlist_window.placement.x = frame.x;
                self.config.playlist_window.placement.y = frame.y;
            }
            self.pl = None;
            self.config.playlist_window.placement.visible = false;
            self.main_view.playlist_open = false;
        } else {
            self.config.playlist_window.placement.visible = true;
            self.open_playlist(event_loop);
        }
    }

    fn push_eq(&mut self) {
        let settings = rustamp_audio::EqSettings {
            enabled: self.eq_view.enabled,
            preamp_db: self.eq_view.preamp_db,
            bands_db: self.eq_view.bands_db,
        }
        .clamped();
        self.engine.set_equalizer(settings);
        self.config.eq = crate::config::EqConfig::from_settings(&settings, self.eq_view.auto);
    }

    // ------------------------------------------------------------- dialogs

    fn audio_filter(dialog: rfd::FileDialog) -> rfd::FileDialog {
        // Everything the three decoders between them can open.
        dialog
            .add_filter("Audio files", &rustamp_audio::supported_extensions())
            .add_filter("Playlists", &["m3u", "m3u8", "pls"])
            .add_filter("All files", &["*"])
    }

    fn pick_files(&mut self) {
        let Some(paths) = Self::audio_filter(rfd::FileDialog::new())
            .set_title("Open files")
            .pick_files()
        else {
            return;
        };
        let tracks = self.tracks_from_paths(&paths);
        self.add_tracks(tracks, true);
    }

    fn pick_folder(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Open folder")
            .pick_folder()
        else {
            return;
        };
        let tracks = self.tracks_from_paths(&[folder]);
        self.add_tracks(tracks, true);
    }

    fn pick_library_folder(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Add a media folder")
            .pick_folder()
        else {
            return;
        };
        if self.library.add_folder(folder.clone()) {
            self.config.media_folders = self.library.folders.clone();
            self.set_status(format!("Scanning {}", folder.display()));
            self.start_scan();
        } else {
            self.set_status("That folder is already in the library".into());
        }
    }

    fn pick_playlist(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Load playlist")
            .add_filter("Playlists", &["m3u", "m3u8", "pls"])
            .pick_file()
        else {
            return;
        };
        match Playlist::load(&path) {
            Ok(list) => self.set_playlist(list, false),
            Err(e) => self.set_status(format!("Could not load playlist: {e}")),
        }
    }

    fn save_playlist_as(&mut self) {
        let _ = std::fs::create_dir_all(self.paths.playlists_dir());
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save playlist")
            .set_directory(self.paths.playlists_dir())
            .set_file_name("playlist.m3u8")
            .add_filter("M3U playlist", &["m3u8", "m3u"])
            .add_filter("PLS playlist", &["pls"])
            .save_file()
        else {
            return;
        };
        match self.playlist.save(&path) {
            Ok(()) => self.set_status(format!("Saved {}", path.display())),
            Err(e) => self.set_status(format!("Could not save playlist: {e}")),
        }
    }

    /// Where this machine keeps its collections.
    ///
    /// The default sits inside the music library rather than in the config
    /// directory, because that is the folder people already copy between a
    /// computer and a phone - see [`rustamp_library::collection`]. With no
    /// media folder configured there is nothing to sit beside, so they go
    /// where the old saved playlists go.
    fn collections_dir(&self) -> PathBuf {
        if let Some(dir) = &self.config.collections_dir {
            return dir.clone();
        }
        match self.config.media_folders.first() {
            Some(root) => rustamp_library::collection::dir_in(root),
            None => self.paths.playlists_dir(),
        }
    }

    /// Name a collection and start adding to it.
    ///
    /// A save dialog rather than a text box: the skin has no text field, and
    /// this way the folder is visible, existing collections are listed, and
    /// the usual "that name is taken" handling is the system's problem.
    fn new_collection(&mut self) {
        let dir = self.collections_dir();
        let _ = std::fs::create_dir_all(&dir);
        let Some(path) = rfd::FileDialog::new()
            .set_title("New collection")
            .set_directory(&dir)
            .set_file_name(format!(
                "Favourites.{}",
                rustamp_library::collection::EXTENSION
            ))
            .add_filter("M3U playlist", &["m3u8", "m3u"])
            .save_file()
        else {
            return;
        };
        let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
            return;
        };
        // Saved somewhere else entirely? Then that is where collections live
        // from now on, rather than silently writing to the old folder.
        if let Some(parent) = path.parent() {
            if parent != dir {
                self.config.collections_dir = Some(parent.to_path_buf());
            }
        }
        match rustamp_library::collection::create(&self.collections_dir(), &name) {
            Ok(_) => {
                self.config.collect_into = Some(name.clone());
                self.set_status(format!("Collecting into {name}"));
            }
            Err(e) => self.set_status(format!("Could not create the collection: {e}")),
        }
    }

    /// Add the track that is playing to the chosen collection.
    fn collect_playing(&mut self) {
        let Some(track) = self
            .queue
            .current()
            .and_then(|i| self.playlist.tracks.get(i))
            .cloned()
        else {
            self.set_status("Nothing is playing".to_string());
            return;
        };
        self.collect(&[track]);
    }

    /// Add the selected playlist rows to the chosen collection.
    fn collect_selection(&mut self) {
        let mut indices: Vec<usize> = self.selection.iter().copied().collect();
        indices.sort_unstable();
        let tracks: Vec<Track> = indices
            .iter()
            .filter_map(|i| self.playlist.tracks.get(*i).cloned())
            .collect();
        if tracks.is_empty() {
            self.set_status("Nothing selected".to_string());
            return;
        }
        self.collect(&tracks);
    }

    /// The shared half of the two above: add, count, and say what happened.
    fn collect(&mut self, tracks: &[Track]) {
        let Some(name) = self.config.collect_into.clone() else {
            self.set_status("Choose a collection first".to_string());
            return;
        };
        let dir = self.collections_dir();
        let mut added = 0usize;
        let mut already = 0usize;
        for track in tracks {
            match rustamp_library::collection::add(&dir, &name, track) {
                Ok(rustamp_library::Added::AlreadyThere) => already += 1,
                Ok(_) => added += 1,
                Err(e) => {
                    self.set_status(format!("Could not add to {name}: {e}"));
                    return;
                }
            }
        }
        self.set_status(match (added, already) {
            (0, _) => format!("Already in {name}"),
            (1, 0) => match tracks.first().map(|t| t.display_title()) {
                Some(title) => format!("Added {title} to {name}"),
                None => format!("Added to {name}"),
            },
            (n, 0) => format!("Added {n} tracks to {name}"),
            (n, skipped) => format!("Added {n} to {name}, {skipped} already there"),
        });
    }

    /// Open a collection in the playlist, the way Load playlist does.
    fn load_collection(&mut self, name: &str) {
        let dir = self.collections_dir();
        match rustamp_library::collection::load(&dir, name) {
            Ok(list) if list.is_empty() => {
                self.set_status(format!("{name} is empty"));
            }
            Ok(list) => {
                let count = list.len();
                self.set_playlist(list, false);
                self.set_status(format!("Opened {name} ({count} tracks)"));
            }
            Err(e) => self.set_status(format!("Could not open {name}: {e}")),
        }
    }

    /// Point collections at a folder - the music library, for a setup where
    /// the same folder reaches the phone.
    fn pick_collections_folder(&mut self) {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("Where should collections be kept?")
            .set_directory(self.collections_dir())
            .pick_folder()
        else {
            return;
        };
        self.set_status(format!("Collections: {}", dir.display()));
        self.config.collections_dir = Some(dir);
    }

    fn push_decode_options(&self) {
        self.engine
            .set_decode_options(decode_options(&self.paths, &self.config));
    }

    fn pick_soundfont(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Choose a MIDI SoundFont")
            .add_filter("SoundFont", &["sf2", "sf3"])
            .pick_file()
        else {
            return;
        };
        self.config.midi_soundfont = Some(path.clone());
        self.push_decode_options();
        self.set_status(format!(
            "MIDI SoundFont: {}",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    }

    fn pick_skin(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Load skin")
            .add_filter("Winamp skins", &["wsz", "zip"])
            .pick_file()
        else {
            return;
        };
        self.load_skin(Some(path));
    }

    fn load_skin(&mut self, path: Option<PathBuf>) {
        match &path {
            Some(path) => match Skin::load(path) {
                Ok(mut skin) => {
                    skin.complete_from(&self.default_skin);
                    self.skin = skin;
                    self.config.skin = Some(path.clone());
                    self.set_status(format!("Loaded skin {}", self.skin.name));
                }
                Err(e) => self.set_status(format!("Could not load skin: {e}")),
            },
            None => {
                self.skin = self.default_skin.clone();
                self.config.skin = None;
            }
        }
        self.render_all();
    }

    // ------------------------------------------------------------- library

    fn start_scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        self.set_status("Scanning media folders…".into());
        self.scan = Some(self.library.start_scan());
    }

    fn poll_scan(&mut self) {
        let Some(scan) = &self.scan else { return };
        let mut done = None;
        while let Ok(event) = scan.events.try_recv() {
            match event {
                ScanEvent::Folder(path) => {
                    self.status = Some((format!("Scanning {}", path.display()), Instant::now()));
                }
                ScanEvent::Progress { found, read } => {
                    self.status = Some((
                        format!("Scanning: {found} found, {read} read"),
                        Instant::now(),
                    ));
                }
                ScanEvent::Done(result) => {
                    done = Some(result);
                    break;
                }
            }
        }
        if let Some(result) = done {
            let summary = format!(
                "Library: {} tracks ({} added, {} updated, {} removed)",
                result.tracks.len(),
                result.added,
                result.updated,
                result.removed
            );
            self.library.apply(result);
            let _ = self.library.save(&self.paths.library());
            self.scan = None;
            self.set_status(summary);
        }
    }

    // --------------------------------------------------------------- menus

    fn build_menu(&self, id: MenuId) -> Menu {
        let items = match id {
            MenuId::Options => with_explorer_item(vec![
                Item::submenu("Playback", MenuId::Playback),
                Item::separator(),
                Item::new("Open files...", Action::OpenFiles),
                Item::new("Open folder...", Action::OpenFolder),
                Item::separator(),
                Item::submenu("Playback device", MenuId::PlaybackDevice),
                Item::submenu("Media folders", MenuId::MediaFolders),
                Item::submenu("MIDI SoundFont", MenuId::MidiSoundFont),
                Item::submenu("Skins", MenuId::Skins),
                Item::submenu("Visualization", MenuId::Visualization),
                Item::separator(),
                Item::new("Equalizer", Action::ToggleEqualizer).checked(self.eq.is_some()),
                Item::new("Playlist editor", Action::TogglePlaylist).checked(self.pl.is_some()),
                Item::new("Always on top", Action::ToggleAlwaysOnTop)
                    .checked(self.config.always_on_top),
                Item::new("Double size", Action::ToggleDoubleSize).checked(self.config.double_size),
                Item::new("Show tray icon", Action::ToggleTray)
                    .checked(self.config.tray_enabled && self.tray_is_active()),
                Item::new("Minimise to tray", Action::ToggleMinimizeToTray)
                    .checked(self.config.minimize_to_tray)
                    .enabled(self.tray_is_active()),
                Item::new("Media keys", Action::ToggleMediaKeys)
                    .checked(self.media.as_ref().is_some_and(Media::is_active)),
                Item::new("Show time remaining", Action::ToggleTimeDisplay)
                    .checked(self.config.show_remaining),
                Item::separator(),
                Item::new("About RustAmp", Action::About),
                Item::new("Exit", Action::Exit),
            ]),
            MenuId::Playback => vec![
                Item::new("Play", Action::Play),
                Item::new("Pause", Action::Pause),
                Item::new("Stop", Action::Stop),
                Item::new("Stop with fade-out", Action::FadeOut),
                Item::new("Stop after current", Action::ToggleStopAfterCurrent)
                    .checked(self.stop_after_current),
                Item::separator(),
                Item::new("Previous", Action::Previous),
                Item::new("Next", Action::Next),
                Item::separator(),
                Item::new("Shuffle", Action::ToggleShuffle).checked(self.config.shuffle),
                Item::submenu("Repeat", MenuId::Repeat),
                Item::submenu("Crossfade", MenuId::Crossfade),
            ],
            MenuId::Crossfade => std::iter::once(
                Item::new("Off", Action::SetCrossfade(0)).checked(self.config.crossfade_secs == 0),
            )
            .chain(CROSSFADE_CHOICES.iter().map(|&secs| {
                Item::new(format!("{secs} seconds"), Action::SetCrossfade(secs))
                    .checked(self.config.crossfade_secs == secs)
            }))
            .collect(),
            MenuId::Repeat => vec![
                Item::new("Off", Action::SetRepeat(RepeatSetting::Off))
                    .checked(self.config.repeat == RepeatSetting::Off),
                Item::new("Repeat all", Action::SetRepeat(RepeatSetting::All))
                    .checked(self.config.repeat == RepeatSetting::All),
                Item::new("Repeat one", Action::SetRepeat(RepeatSetting::One))
                    .checked(self.config.repeat == RepeatSetting::One),
            ],
            MenuId::PlaybackDevice => {
                let mut items = vec![Item::new("System default", Action::SelectDevice(None))
                    .checked(self.config.output_device.is_none())];
                let devices = output_devices();
                if devices.is_empty() {
                    items.push(Item::heading("No output devices found"));
                }
                for device in devices {
                    let label = if device.is_default {
                        format!("{} (default)", device.name)
                    } else {
                        device.name.clone()
                    };
                    let checked = self.config.output_device.as_deref() == Some(&device.id);
                    items.push(
                        Item::new(label, Action::SelectDevice(Some(device.id))).checked(checked),
                    );
                }
                items
            }
            MenuId::MediaFolders => {
                let mut items = vec![
                    Item::new("Add folder...", Action::AddFolderToLibrary),
                    Item::new("Rescan now", Action::RescanLibrary)
                        .enabled(!self.library.folders.is_empty()),
                    Item::new("Add library to playlist", Action::AddLibraryToPlaylist)
                        .enabled(!self.library.is_empty()),
                    Item::separator(),
                ];
                if self.library.folders.is_empty() {
                    items.push(Item::heading("No folders yet"));
                } else {
                    items.push(Item::heading(format!(
                        "{} tracks — click to remove",
                        self.library.len()
                    )));
                    for folder in &self.library.folders {
                        items.push(Item::new(
                            folder.display().to_string(),
                            Action::RemoveLibraryFolder(folder.clone()),
                        ));
                    }
                }
                items
            }
            MenuId::Skins => {
                let mut items = vec![
                    Item::new("Load skin file...", Action::LoadSkinFile),
                    Item::new("Default skin", Action::SelectSkin(None))
                        .checked(self.config.skin.is_none()),
                    Item::separator(),
                ];
                let mut found = false;
                for dir in skin_search_paths(&self.paths) {
                    let Ok(entries) = std::fs::read_dir(&dir) else {
                        continue;
                    };
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let is_skin = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| {
                                let e = e.to_ascii_lowercase();
                                e == "wsz" || e == "zip"
                            })
                            .unwrap_or(false);
                        if !is_skin {
                            continue;
                        }
                        let name = path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let checked = self.config.skin.as_deref() == Some(path.as_path());
                        items
                            .push(Item::new(name, Action::SelectSkin(Some(path))).checked(checked));
                        found = true;
                    }
                }
                if !found {
                    items.push(Item::heading("Drop .wsz files in the skins folder"));
                }
                items
            }
            MenuId::MidiSoundFont => {
                let found = rustamp_audio::find_soundfont(
                    self.config.midi_soundfont.as_deref(),
                    &[self.paths.config_dir.join("soundfont.sf2")],
                );
                let mut items = vec![
                    Item::new("Choose a SoundFont...", Action::ChooseSoundFont),
                    Item::new("Use the system default", Action::ClearSoundFont)
                        .checked(self.config.midi_soundfont.is_none()),
                    Item::separator(),
                ];
                match found {
                    Some(path) => items.push(Item::heading(
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string()),
                    )),
                    None => {
                        items.push(Item::heading("No SoundFont found"));
                        items.push(Item::heading("MIDI files will not play"));
                    }
                }
                items
            }
            MenuId::Visualization => vec![
                Item::new(
                    "Spectrum analyzer",
                    Action::SetVisualization(VisSetting::Spectrum),
                )
                .checked(self.config.vis == VisSetting::Spectrum),
                Item::new(
                    "Oscilloscope",
                    Action::SetVisualization(VisSetting::Oscilloscope),
                )
                .checked(self.config.vis == VisSetting::Oscilloscope),
                Item::new("VU meter", Action::SetVisualization(VisSetting::VuMeter))
                    .checked(self.config.vis == VisSetting::VuMeter),
                Item::new("Off", Action::SetVisualization(VisSetting::Off))
                    .checked(self.config.vis == VisSetting::Off),
                Item::separator(),
                Item::submenu("Analyzer style", MenuId::AnalyzerStyle),
                Item::submenu("Scope style", MenuId::ScopeStyle),
                Item::separator(),
                Item::new("Visualiser window", Action::ToggleVisWindow)
                    .checked(self.vis_window.is_some()),
            ],
            MenuId::AnalyzerStyle => vec![
                Item::heading("Bars"),
                Item::new("Wide", Action::SetVisBars(BarSetting::Wide))
                    .checked(self.config.vis_bars == BarSetting::Wide),
                Item::new("Thin", Action::SetVisBars(BarSetting::Thin))
                    .checked(self.config.vis_bars == BarSetting::Thin),
                Item::separator(),
                Item::heading("Colours"),
                Item::new("Normal", Action::SetVisPalette(PaletteSetting::Normal))
                    .checked(self.config.vis_palette == PaletteSetting::Normal),
                Item::new("Fire", Action::SetVisPalette(PaletteSetting::Fire))
                    .checked(self.config.vis_palette == PaletteSetting::Fire),
                Item::new("Lines", Action::SetVisPalette(PaletteSetting::Lines))
                    .checked(self.config.vis_palette == PaletteSetting::Lines),
                Item::separator(),
                Item::new("Peak markers", Action::ToggleVisPeaks).checked(self.config.vis_peaks),
            ],
            MenuId::ScopeStyle => vec![
                Item::new("Dot", Action::SetVisScope(ScopeSetting::Dot))
                    .checked(self.config.vis_scope == ScopeSetting::Dot),
                Item::new("Line", Action::SetVisScope(ScopeSetting::Line))
                    .checked(self.config.vis_scope == ScopeSetting::Line),
                Item::new("Solid", Action::SetVisScope(ScopeSetting::Solid))
                    .checked(self.config.vis_scope == ScopeSetting::Solid),
            ],
            MenuId::EqPresets => {
                let mut items: Vec<Item> = EQ_PRESETS
                    .iter()
                    .map(|(name, _)| Item::new(*name, Action::ApplyEqPreset(name)))
                    .collect();
                items.push(Item::separator());
                items.push(Item::new("Reset to flat", Action::ResetEqualizer));
                items
            }
            MenuId::PlaylistAdd => vec![
                Item::new("Add files...", Action::OpenFiles),
                Item::new("Add folder...", Action::OpenFolder),
                Item::new("Add library", Action::AddLibraryToPlaylist)
                    .enabled(!self.library.is_empty()),
            ],
            MenuId::PlaylistRemove => vec![
                Item::new("Remove selected", Action::RemoveSelected)
                    .enabled(!self.selection.is_empty()),
                Item::new("Crop to selection", Action::CropToSelection)
                    .enabled(!self.selection.is_empty()),
                Item::new("Remove all", Action::RemoveAll).enabled(!self.playlist.is_empty()),
            ],
            MenuId::PlaylistSelect => vec![
                Item::new("Select all", Action::SelectAll),
                Item::new("Select none", Action::SelectNone),
                Item::new("Invert selection", Action::InvertSelection),
            ],
            MenuId::PlaylistMisc => vec![
                Item::new("Sort by title", Action::SortByTitle),
                Item::new("Sort by path", Action::SortByPath),
                Item::new("Reverse order", Action::ReversePlaylist),
                Item::separator(),
                Item::new("File info...", Action::FileInfo).enabled(!self.playlist.is_empty()),
            ],
            MenuId::PlaylistList => {
                let collecting = self.config.collect_into.clone();
                let playing = self
                    .queue
                    .current()
                    .and_then(|i| self.playlist.tracks.get(i))
                    .is_some();
                vec![
                    Item::new("New playlist", Action::NewPlaylist),
                    Item::new("Load playlist...", Action::LoadPlaylist),
                    Item::new("Save playlist...", Action::SavePlaylist)
                        .enabled(!self.playlist.is_empty()),
                    Item::separator(),
                    // The label carries the target, so you can see where a
                    // track is about to go without opening the submenu.
                    Item::submenu(
                        match &collecting {
                            Some(name) => format!("Collect into {name}"),
                            None => "Collect into...".to_string(),
                        },
                        MenuId::CollectInto,
                    ),
                    Item::new("Add playing track", Action::CollectPlaying)
                        .enabled(collecting.is_some() && playing),
                    Item::new("Add selected tracks", Action::CollectSelection)
                        .enabled(collecting.is_some() && !self.selection.is_empty()),
                    Item::separator(),
                    Item::submenu("Open collection", MenuId::CollectionsLoad),
                ]
            }
            MenuId::CollectInto => {
                let dir = self.collections_dir();
                let chosen = self.config.collect_into.clone();
                let mut items: Vec<Item> = rustamp_library::collection::names(&dir)
                    .into_iter()
                    .map(|name| {
                        let checked = chosen.as_deref() == Some(name.as_str());
                        Item::new(name.clone(), Action::SelectCollection(name)).checked(checked)
                    })
                    .collect();
                if items.is_empty() {
                    items.push(Item::heading("No collections yet"));
                }
                items.push(Item::separator());
                items.push(Item::new("New collection...", Action::NewCollection));
                items.push(Item::new(
                    "Collections folder...",
                    Action::ChooseCollectionsFolder,
                ));
                items
            }
            MenuId::CollectionsLoad => {
                let dir = self.collections_dir();
                let items: Vec<Item> = rustamp_library::collection::names(&dir)
                    .into_iter()
                    .map(|name| Item::new(name.clone(), Action::LoadCollection(name)))
                    .collect();
                if items.is_empty() {
                    vec![Item::heading("No collections yet")]
                } else {
                    items
                }
            }
        };
        Menu::new(id, items)
    }

    // ---------------------------------------------------------------- tick

    /// Pull fresh state from the engine into the view models.
    fn tick(&mut self) {
        // A dragged row held still past the end of the list keeps scrolling.
        if let Some(Drag::PlaylistReorder {
            anchor,
            moved,
            collapse,
            y,
        }) = self.drag.clone()
        {
            self.drag_playlist_rows(anchor, moved, collapse, y);
        }
        self.poll_scan();

        // Persist periodically so window positions survive an unclean exit.
        if self.last_save.elapsed() >= SAVE_INTERVAL {
            self.save_settings();
        }

        if let Some(error) = self.engine.take_error() {
            self.set_status(error);
        }
        // Playback followed on into the next track by itself — crossfaded or
        // gapless — so the playlist follows it.
        if let Some(path) = self.engine.take_moved_on() {
            self.follow_engine_to(&path);
        }
        if self.engine.take_track_ended() {
            if self.stop_after_current {
                self.stop_after_current = false;
                self.set_status("Stopped after the current track".into());
            } else {
                self.advance(false);
            }
        }
        self.sync_next_track();
        // A new track started; refresh the readout.
        let generation = self.engine.generation();
        if generation != self.last_generation {
            self.last_generation = generation;
            self.refresh_now_playing();
        }

        let state = self.engine.state();
        self.main_view.transport = match state {
            PlaybackState::Playing => Transport::Playing,
            PlaybackState::Paused => Transport::Paused,
            PlaybackState::Stopped => Transport::Stopped,
        };
        self.main_view.position = self.engine.position();
        self.main_view.duration = self.engine.duration();
        let rate = self.engine.sample_rate();
        self.main_view.khz = (rate > 0).then_some(rate / 1000);
        let bitrate = self.engine.bitrate_kbps();
        self.main_view.kbps = (bitrate > 0).then_some(bitrate);
        self.main_view.stereo = self.engine.channels() >= 2;
        self.main_view.volume = self.engine.volume();
        self.main_view.balance = self.engine.balance();
        self.main_view.active = self.focused == Some(Which::Main);
        self.eq_view.active = self.focused == Some(Which::Eq);
        self.pl_view.active = self.focused == Some(Which::Playlist);

        // Visualiser.
        let kind = VisKind::from(self.config.vis);
        let style = self.config.vis_style();
        // Thin bars need twice as many bands across the same display.
        self.analyzer
            .set_bands(style.bars.bar_count(layout::main::VISUALIZER.w));

        // The visualiser window listens to the same analysis.
        let listening = kind != VisKind::Off || self.vis_window.is_some();
        if listening && state == PlaybackState::Playing {
            self.analyzer
                .update(self.engine.vis_tap(), rate.max(44_100), FRAME.as_secs_f32());
        } else if state != PlaybackState::Playing {
            self.analyzer.reset();
        }

        let vis = &mut self.main_view.vis;
        vis.kind = kind;
        vis.style = style;
        vis.bars.clear();
        vis.bars.extend_from_slice(self.analyzer.bars());
        vis.peaks.clear();
        vis.peaks.extend_from_slice(self.analyzer.peaks());
        vis.level_left = self.analyzer.level_left;
        vis.level_right = self.analyzer.level_right;
        vis.peak_left = self.analyzer.peak_left;
        vis.peak_right = self.analyzer.peak_right;
        // Only the oscilloscope needs the waveform; copying it otherwise
        // would be 576 samples a frame for nothing.
        vis.wave.clear();
        if kind == VisKind::Oscilloscope {
            vis.wave
                .extend_from_slice(&self.analyzer.waveform()[..WINDOW_LEN]);
        }
        self.pl_view.vis = self.main_view.vis.clone();

        // Title display: a status message takes it over briefly, then the
        // track comes back. Changing text restarts the scroll.
        let title = self.display_title().to_string();
        if title != self.main_view.title {
            self.main_view.title = title;
            self.main_view.marquee_offset = 0;
        }

        // Marquee.
        if self.last_marquee.elapsed() >= MARQUEE_STEP {
            self.last_marquee = Instant::now();
            let capacity = Canvas::text_capacity(layout::main::MARQUEE.w);
            if self.main_view.marquee_scrolls(capacity) {
                self.main_view.marquee_offset = self.main_view.marquee_offset.wrapping_add(1);
            }
        }

        self.sync_playlist_view();
    }

    fn sync_playlist_view(&mut self) {
        let current = self.queue.current();
        self.pl_view.name = if self.playlist.name.is_empty() {
            "Default".into()
        } else {
            self.playlist.name.clone()
        };
        self.pl_view.rows = self
            .playlist
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| PlaylistRow {
                title: track.display_title(),
                duration: track.duration_text(),
                selected: self.selection.contains(&i),
                playing: current == Some(i),
            })
            .collect();
        self.pl_view.total_time = self.playlist.total_duration_text();
        // Keep the scroll position meaningful as the list changes.
        let visible = self.pl_layout.visible_rows();
        let max = self.playlist.len().saturating_sub(visible);
        self.pl_scroll = self.pl_scroll.min(max);
        self.pl_view.scroll = self.pl_scroll;
    }

    // -------------------------------------------------------------- render

    fn redraw(&mut self, which: Which) {
        match which {
            Which::Main => {
                if let Some(window) = &mut self.main {
                    let height = if self.main_view.shaded {
                        layout::SHADE_H
                    } else {
                        layout::WINDOW_H
                    };
                    window.set_logical_size(layout::WINDOW_W, height);
                    if self.main_view.shaded {
                        draw::main_window_shade(&mut window.canvas, &self.skin, &self.main_view);
                    } else {
                        draw::main_window(&mut window.canvas, &self.skin, &self.main_view);
                    }
                    window.present();
                }
            }
            Which::Eq => {
                if let Some(window) = &mut self.eq {
                    let height = if self.eq_view.shaded {
                        layout::SHADE_H
                    } else {
                        layout::WINDOW_H
                    };
                    window.set_logical_size(layout::WINDOW_W, height);
                    if self.eq_view.shaded {
                        draw::eq_window_shade(&mut window.canvas, &self.skin, &self.eq_view);
                    } else {
                        draw::eq_window(&mut window.canvas, &self.skin, &self.eq_view);
                    }
                    window.present();
                }
            }
            Which::Playlist => {
                if let Some(window) = &mut self.pl {
                    let height = if self.pl_view.shaded {
                        layout::SHADE_H
                    } else {
                        self.pl_layout.height
                    };
                    window.set_logical_size(self.pl_layout.width, height);
                    if self.pl_view.shaded {
                        draw::playlist_window_shade(
                            &mut window.canvas,
                            &self.skin,
                            self.pl_layout,
                            &self.pl_view,
                        );
                    } else {
                        draw::playlist_window(
                            &mut window.canvas,
                            &self.skin,
                            self.pl_layout,
                            &self.pl_view,
                        );
                    }
                    window.present();
                }
            }
        }
    }

    fn redraw_menu(&mut self) {
        let Some(menu) = &mut self.menu else { return };
        menu.menu
            .draw(&mut menu.window.canvas, &self.skin, menu.hovered);
        menu.window.present();
    }

    fn redraw_info(&mut self) {
        let Some(InfoWindow { window, panel, .. }) = &mut self.info else {
            return;
        };
        panel.draw(&mut window.canvas, &self.skin);
        // The text goes on after scaling, at the screen's own resolution.
        let skin = &self.skin;
        let now = Instant::now();
        window.present_with(|surface, scale| panel.draw_text(surface, scale, skin, now));
    }

    /// Draw and present every open window.
    ///
    /// Rendering is driven from the event loop rather than through
    /// `request_redraw`: on Windows a steady stream of redraw requests starves
    /// all but one window's paint message, so the others would never update.
    fn render_all(&mut self) {
        for which in [Which::Main, Which::Eq, Which::Playlist] {
            self.redraw(which);
        }
        self.redraw_menu();
        self.redraw_info();
        self.redraw_vis();
    }

    // ------------------------------------------------------- saving on exit

    /// Snapshot window geometry into the config.
    fn capture_placements(&mut self) {
        for (which, placement) in [(Which::Main, 0usize), (Which::Eq, 1), (Which::Playlist, 2)] {
            let Some(window) = self.window(which) else {
                continue;
            };
            let frame = window.frame();
            match placement {
                0 => {
                    self.config.main_window.x = frame.x;
                    self.config.main_window.y = frame.y;
                    self.config.main_window.shaded = self.main_view.shaded;
                    self.config.main_window.visible = true;
                }
                1 => {
                    self.config.eq_window.x = frame.x;
                    self.config.eq_window.y = frame.y;
                    self.config.eq_window.shaded = self.eq_view.shaded;
                    self.config.eq_window.visible = true;
                }
                _ => {
                    self.config.playlist_window.placement.x = frame.x;
                    self.config.playlist_window.placement.y = frame.y;
                    self.config.playlist_window.placement.shaded = self.pl_view.shaded;
                    self.config.playlist_window.placement.visible = true;
                    self.config.playlist_window.width = self.pl_layout.width;
                    self.config.playlist_window.height = self.pl_layout.height;
                }
            }
        }
        if let Some(vw) = self.vis_window.take() {
            self.remember_vis_window(&vw);
            self.vis_window = Some(vw);
        }
        self.config.volume = self.engine.volume();
        self.config.balance = self.engine.balance();
        self.config.media_folders = self.library.folders.clone();
    }

    /// Write settings and the session playlist. Cheap enough to run
    /// periodically, so an unclean shutdown does not lose window positions.
    fn save_settings(&mut self) {
        self.capture_placements();
        if let Err(e) = self.config.save(&self.paths.config()) {
            eprintln!("rustamp: could not save settings: {e}");
        }
        let session = self.paths.session_playlist();
        if let Some(parent) = session.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = self.playlist.to_string_in(PlaylistFormat::M3u, None);
        let _ = std::fs::write(&session, text);
        self.last_save = Instant::now();
    }

    /// Everything, including the library index. Run on exit and after a scan.
    fn save_everything(&mut self) {
        self.save_settings();
        if let Err(e) = self.library.save(&self.paths.library()) {
            eprintln!("rustamp: could not save the library: {e}");
        }
    }
}

impl Default for App {
    fn default() -> Self {
        App::new()
    }
}

impl App {
    // ---------------------------------------------------------- interaction

    fn on_press(&mut self, event_loop: &ActiveEventLoop, which: Which, x: i32, y: i32) {
        self.focused = Some(which);
        let widget = match which {
            Which::Main => hit::main_window(x, y, self.main_view.shaded),
            Which::Eq => hit::eq_window(x, y, self.eq_view.shaded),
            Which::Playlist => hit::playlist_window(self.pl_layout, x, y, self.pl_view.shaded),
        };
        let Some(widget) = widget else { return };

        match widget {
            Widget::TitleBar | Widget::PlTitleBar => self.begin_move(which, x, y),
            Widget::Position => {
                self.drag = Some(Drag::Position);
                self.drag_position(x);
            }
            Widget::Volume => {
                self.drag = Some(Drag::Volume);
                self.main_view.pressed = Some(Widget::Volume);
                self.drag_volume(x);
            }
            Widget::Balance => {
                self.drag = Some(Drag::Balance);
                self.main_view.pressed = Some(Widget::Balance);
                self.drag_balance(x);
            }
            Widget::EqPreamp => {
                self.drag = Some(Drag::EqPreamp);
                self.eq_view.pressed = Some(Widget::EqPreamp);
                self.drag_eq_preamp(y);
            }
            Widget::EqBand(i) => {
                self.drag = Some(Drag::EqBand(i));
                self.eq_view.pressed = Some(Widget::EqBand(i));
                self.drag_eq_band(i, y);
            }
            Widget::PlScrollbar => {
                self.drag = Some(Drag::PlaylistScroll);
                self.drag_playlist_scroll(y);
            }
            Widget::PlResize => {
                self.drag = Some(Drag::PlaylistResize {
                    grab: (x, y),
                    origin: (self.pl_layout.width, self.pl_layout.height),
                });
            }
            Widget::PlList => {
                let additive = self.modifiers.control_key();
                let range = self.modifiers.shift_key();
                let row = self
                    .pl_layout
                    .row_at(x, y, self.pl_scroll)
                    .filter(|&r| r < self.playlist.len());
                // Pressing on a row that is already part of a larger selection
                // keeps it, so all of it can be dragged; if the button comes
                // up without a drag, the selection narrows to this row.
                let keep = !additive
                    && !range
                    && row.is_some_and(|r| self.selection.contains(&r) && self.selection.len() > 1);
                let played = self.click_playlist_row(x, y, additive, range, keep);
                if let Some(row) = row.filter(|_| !additive && !range && !played) {
                    self.drag = Some(Drag::PlaylistReorder {
                        anchor: row,
                        moved: false,
                        collapse: keep,
                        y,
                    });
                }
            }
            Widget::Options => {
                let at = self
                    .window(Which::Main)
                    .map(|w| {
                        let frame = w.frame();
                        (frame.x, frame.y + (14 * w.scale()) as i32)
                    })
                    .unwrap_or((100, 100));
                self.open_menu(event_loop, MenuId::Options, at);
            }
            Widget::ClutterOptions | Widget::ClutterVis => {
                let (id, rect) = if widget == Widget::ClutterOptions {
                    (MenuId::Options, layout::main::CLUTTER_O)
                } else {
                    (MenuId::Visualization, layout::main::CLUTTER_V)
                };
                // The menu opens beside the letter, as Winamp's does.
                let at = self
                    .window(Which::Main)
                    .map(|w| {
                        let frame = w.frame();
                        let scale = w.scale() as i32;
                        (frame.x + rect.right() * scale, frame.y + rect.y * scale)
                    })
                    .unwrap_or((100, 100));
                self.open_menu(event_loop, id, at);
            }
            Widget::EqPresets => {
                let at = self
                    .window(Which::Eq)
                    .map(|w| {
                        let frame = w.frame();
                        (
                            frame.x + (layout::eq::BTN_PRESETS.x * w.scale() as i32),
                            frame.y + (30 * w.scale()) as i32,
                        )
                    })
                    .unwrap_or((100, 100));
                self.open_menu(event_loop, MenuId::EqPresets, at);
            }
            Widget::PlAdd
            | Widget::PlRemove
            | Widget::PlSelect
            | Widget::PlMisc
            | Widget::PlList2 => {
                self.open_playlist_menu(event_loop, widget);
            }
            other => {
                // Everything else is a button that fires on release.
                self.drag = Some(Drag::Button {
                    window: which,
                    widget: other,
                });
                match which {
                    Which::Main => self.main_view.pressed = Some(other),
                    Which::Eq => self.eq_view.pressed = Some(other),
                    Which::Playlist => self.pl_view.pressed = Some(other),
                }
            }
        }
        self.render_all();
    }

    fn open_playlist_menu(&mut self, event_loop: &ActiveEventLoop, widget: Widget) {
        let (id, rect) = match widget {
            Widget::PlAdd => (MenuId::PlaylistAdd, self.pl_layout.btn_add()),
            Widget::PlRemove => (MenuId::PlaylistRemove, self.pl_layout.btn_remove()),
            Widget::PlSelect => (MenuId::PlaylistSelect, self.pl_layout.btn_select()),
            Widget::PlMisc => (MenuId::PlaylistMisc, self.pl_layout.btn_misc()),
            _ => (MenuId::PlaylistList, self.pl_layout.btn_list()),
        };
        let menu = self.build_menu(id.clone());
        let (_, menu_h) = menu.size();
        let at = self
            .window(Which::Playlist)
            .map(|w| {
                let scale = w.scale() as i32;
                let frame = w.frame();
                // Menus for the bottom bar open upwards.
                (
                    frame.x + rect.x * scale,
                    frame.y + rect.y * scale - (menu_h as i32) * scale,
                )
            })
            .unwrap_or((100, 100));
        self.open_menu(event_loop, id, at);
    }

    /// Which playlist row File Info should describe: the selection when it
    /// was asked for from the playlist, otherwise the current track — and
    /// failing both, whichever the other choice would have been.
    fn info_target(&self, from_playlist: bool) -> Option<usize> {
        let selected = self.selection.iter().copied().min();
        let current = self.queue.current();
        let first = (!self.playlist.is_empty()).then_some(0);
        if from_playlist {
            selected.or(current).or(first)
        } else {
            current.or(selected).or(first)
        }
    }

    /// Show File Info for playlist row `index`.
    fn open_file_info(&mut self, event_loop: &ActiveEventLoop, index: Option<usize>) {
        self.close_menu();
        self.info = None;
        let Some(track) = index.and_then(|i| self.playlist.tracks.get(i)) else {
            self.set_status("No track to show info for".into());
            return;
        };
        let path = track.path.clone();
        let details = rustamp_library::read_details(&path);
        // The tag reader knows nothing of modules and MIDI, so ask the
        // decoder that plays them. Opening one is quick, and it is only done
        // for files the tag reader could not read.
        let stream = if details.format.is_none() {
            rustamp_audio::decode::Decoder::open_with(
                &path,
                &decode_options(&self.paths, &self.config),
            )
            .ok()
            .map(|decoder| decoder.info().clone())
        } else {
            None
        };
        let panel = info::build(&path, &details, stream.as_ref());
        let (w, h) = panel.size();
        // Under the main window's title bar, where the options menu opens.
        let at = self
            .window(Which::Main)
            .map(|main| {
                let frame = main.frame();
                (frame.x, frame.y + (14 * main.scale()) as i32)
            })
            .unwrap_or((100, 100));
        let (x, y) = self.clamp_to_monitor(at, w, h);
        match self
            .windowing
            .create(event_loop, "", w, h, Some((x, y)), true)
        {
            Ok(window) => {
                self.info = Some(InfoWindow {
                    window,
                    panel,
                    path,
                    cursor: PhysicalPosition::new(0.0, 0.0),
                    text_cursor: false,
                })
            }
            Err(e) => self.set_status(format!("{e}")),
        }
    }

    /// Turn Winamp's Double Size on or off.
    ///
    /// Every window changes scale together. Windows docked to the main
    /// window move with it so the stack stays joined, and the whole group is
    /// nudged back onto the screen if growing pushed it past an edge.
    fn set_double_size(&mut self, on: bool) {
        self.config.double_size = on;
        self.main_view.double_size = on;
        let zoom = double_size_zoom(on);
        self.windowing.set_zoom(zoom);
        // A menu was laid out for the old scale, so it goes. File Info just
        // redraws at the new one, keeping any edits in progress.
        self.close_menu();
        if let Some(info) = &mut self.info {
            info.window.set_zoom(zoom);
        }

        let Some(main) = self.main.as_ref() else {
            return;
        };
        let main_frame = main.frame();
        let old_scale = main.scale();
        // Captured before anything changes size, so docking is judged on the
        // layout the user actually sees.
        let others: Vec<(Which, Rect)> = [Which::Eq, Which::Playlist]
            .into_iter()
            .filter_map(|which| self.window(which).map(|w| (which, w.frame())))
            .collect();

        for window in [&mut self.main, &mut self.eq, &mut self.pl]
            .into_iter()
            .flatten()
        {
            window.set_zoom(zoom);
        }
        let Some(main) = self.main.as_ref() else {
            return;
        };
        let new_scale = main.scale();
        if new_scale == old_scale {
            return;
        }

        let moves = rescale_docked(main_frame, &others, old_scale, new_scale);
        let size_of = |which: Which| {
            self.window(which)
                .map(|w| w.physical_size())
                .map_or((0, 0), |s| (s.width, s.height))
        };
        let (main_w, main_h) = size_of(Which::Main);
        let mut group = vec![Rect::new(main_frame.x, main_frame.y, main_w, main_h)];
        for (which, (x, y)) in &moves {
            let (w, h) = size_of(*which);
            group.push(Rect::new(*x, *y, w, h));
        }
        let screen = main.window().current_monitor().map(|m| {
            let position = m.position();
            let size = m.size();
            Rect::new(position.x, position.y, size.width, size.height)
        });
        let (dx, dy) = screen.map_or((0, 0), |screen| nudge_onto(bounding(&group), screen));

        if (dx, dy) != (0, 0) {
            main.set_position(main_frame.x + dx, main_frame.y + dy);
        }
        for (which, (x, y)) in moves {
            if let Some(window) = self.window(which) {
                window.set_position(x + dx, y + dy);
            }
        }
        self.render_all();
    }

    fn begin_move(&mut self, which: Which, x: i32, y: i32) {
        let Some(window) = self.window(which) else {
            return;
        };
        let scale = window.scale() as i32;
        let frame = window.frame();
        // Which other windows are touching this one and should travel with it.
        let mut attached = Vec::new();
        for other in [Which::Main, Which::Eq, Which::Playlist] {
            if other == which {
                continue;
            }
            let Some(other_window) = self.window(other) else {
                continue;
            };
            let other_frame = other_window.frame();
            if touching(frame, other_frame) {
                attached.push((other, (other_frame.x - frame.x, other_frame.y - frame.y)));
            }
        }
        self.drag = Some(Drag::Move {
            window: which,
            grab: (x * scale, y * scale),
            attached,
        });
    }

    fn on_motion(&mut self, which: Which, x: i32, y: i32) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        match drag {
            Drag::Move {
                window,
                grab,
                attached,
            } => self.do_move(window, grab, &attached),
            Drag::Position => self.drag_position(x),
            Drag::Volume => self.drag_volume(x),
            Drag::Balance => self.drag_balance(x),
            Drag::EqPreamp => self.drag_eq_preamp(y),
            Drag::EqBand(i) => self.drag_eq_band(i, y),
            Drag::PlaylistScroll => self.drag_playlist_scroll(y),
            Drag::PlaylistReorder {
                anchor,
                moved,
                collapse,
                ..
            } => self.drag_playlist_rows(anchor, moved, collapse, y),
            Drag::PlaylistResize { grab, origin } => {
                let dw = (x - grab.0).max(-(origin.0 as i32));
                let dh = (y - grab.1).max(-(origin.1 as i32));
                let next = PlaylistLayout::snap(
                    (origin.0 as i32 + dw).max(0) as u32,
                    (origin.1 as i32 + dh).max(0) as u32,
                );
                if next != self.pl_layout {
                    self.pl_layout = next;
                }
            }
            Drag::Button { window, widget } => {
                // Leaving the button while held un-presses it, like a real one.
                let still_over = match window {
                    Which::Main => hit::main_window(x, y, self.main_view.shaded),
                    Which::Eq => hit::eq_window(x, y, self.eq_view.shaded),
                    Which::Playlist => {
                        hit::playlist_window(self.pl_layout, x, y, self.pl_view.shaded)
                    }
                } == Some(widget);
                let pressed = still_over.then_some(widget);
                match window {
                    Which::Main => self.main_view.pressed = pressed,
                    Which::Eq => self.eq_view.pressed = pressed,
                    Which::Playlist => self.pl_view.pressed = pressed,
                }
            }
        }
        let _ = which;
        self.render_all();
    }

    fn do_move(&mut self, which: Which, grab: (i32, i32), attached: &[(Which, (i32, i32))]) {
        let Some(window) = self.window(which) else {
            return;
        };
        let frame = window.frame();
        // The cursor position is relative to the window, so the delta from the
        // grab point is how far the window should travel.
        let cursor = (self.cursor.x as i32, self.cursor.y as i32);
        let target = Rect::new(
            frame.x + cursor.0 - grab.0,
            frame.y + cursor.1 - grab.1,
            frame.w,
            frame.h,
        );

        // Snap against windows that are not moving with this one.
        let others: Vec<Rect> = [Which::Main, Which::Eq, Which::Playlist]
            .into_iter()
            .filter(|w| *w != which && !attached.iter().any(|(a, _)| a == w))
            .filter_map(|w| self.window(w).map(|w| w.frame()))
            .collect();
        let screen = window.window().current_monitor().map(|m| {
            let position = m.position();
            let size = m.size();
            Rect::new(position.x, position.y, size.width, size.height)
        });
        let (x, y) = snap::snap_default(target, &others, screen);

        window.set_position(x, y);
        for (other, offset) in attached {
            if let Some(other_window) = self.window(*other) {
                other_window.set_position(x + offset.0, y + offset.1);
            }
        }
    }

    fn on_release(&mut self, event_loop: &ActiveEventLoop, x: i32, y: i32) {
        let drag = self.drag.take();
        self.main_view.pressed = None;
        self.eq_view.pressed = None;
        self.pl_view.pressed = None;

        if let Some(Drag::PlaylistReorder {
            anchor,
            moved: false,
            collapse: true,
            ..
        }) = drag
        {
            // A click on a row inside a selection rather than a drag: now it
            // selects just that row, as any plain click does.
            self.selection.clear();
            self.selection.insert(anchor);
        }
        if let Some(Drag::Button { window, widget }) = drag {
            let still_over = match window {
                Which::Main => hit::main_window(x, y, self.main_view.shaded),
                Which::Eq => hit::eq_window(x, y, self.eq_view.shaded),
                Which::Playlist => hit::playlist_window(self.pl_layout, x, y, self.pl_view.shaded),
            } == Some(widget);
            if still_over {
                self.activate(event_loop, window, widget);
            }
        }
        self.render_all();
    }

    fn activate(&mut self, event_loop: &ActiveEventLoop, which: Which, widget: Widget) {
        match widget {
            Widget::Close | Widget::PlClose if which == Which::Playlist => {
                self.toggle_playlist(event_loop)
            }
            Widget::PlClose => self.toggle_playlist(event_loop),
            Widget::EqClose => self.toggle_eq(event_loop),
            Widget::Close => {
                self.quit = true;
                event_loop.exit();
            }
            Widget::Minimize => self.minimize_or_hide(which),
            Widget::Shade => {
                self.main_view.shaded = !self.main_view.shaded;
            }
            Widget::EqShade => {
                self.eq_view.shaded = !self.eq_view.shaded;
            }
            Widget::PlShade => {
                self.pl_view.shaded = !self.pl_view.shaded;
            }
            Widget::Play => {
                if self.queue.current().is_none() {
                    self.advance(true);
                } else if self.engine.state() == PlaybackState::Stopped {
                    if let Some(i) = self.queue.current() {
                        self.play_index(i);
                    }
                } else {
                    self.engine.play();
                }
            }
            Widget::Pause => self.engine.toggle_play_pause(),
            Widget::Stop => self.engine.stop(),
            Widget::Next => self.advance(true),
            Widget::Previous => self.previous(),
            Widget::Eject => self.pick_files(),
            Widget::Shuffle => self.toggle_shuffle(),
            Widget::Repeat => self.toggle_repeat(),
            Widget::EqButton => self.toggle_eq(event_loop),
            Widget::PlaylistButton => self.toggle_playlist(event_loop),
            Widget::EqOn => {
                self.eq_view.enabled = !self.eq_view.enabled;
                self.push_eq();
            }
            Widget::EqAuto => {
                self.eq_view.auto = !self.eq_view.auto;
                self.push_eq();
            }
            Widget::Time => {
                self.config.show_remaining = !self.config.show_remaining;
                self.main_view.show_remaining = self.config.show_remaining;
            }
            Widget::Visualizer => {
                self.config.vis = self.config.vis.next();
                self.analyzer.reset();
            }
            Widget::PlMiniTransport(i) => match i {
                0 => self.previous(),
                1 => self.engine.play(),
                2 => self.engine.toggle_play_pause(),
                3 => self.engine.stop(),
                4 => self.advance(true),
                _ => {}
            },
            Widget::ClutterAlwaysOnTop => self.apply_action(event_loop, Action::ToggleAlwaysOnTop),
            Widget::ClutterDoubleSize => self.set_double_size(!self.config.double_size),
            Widget::ClutterInfo => self.open_file_info(event_loop, self.info_target(false)),
            _ => {}
        }
    }

    fn drag_position(&mut self, x: i32) {
        let Some(duration) = self.engine.duration() else {
            return;
        };
        let fraction =
            layout::slider_fraction(x, layout::main::POSITION, layout::main::POSITION_TRAVEL, 29);
        self.engine.seek(duration.as_secs_f64() * fraction as f64);
    }

    fn drag_volume(&mut self, x: i32) {
        let fraction =
            layout::slider_fraction(x, layout::main::VOLUME, layout::main::VOLUME_TRAVEL, 14);
        self.engine.set_volume(fraction);
        self.main_view.volume = fraction;
    }

    fn drag_balance(&mut self, x: i32) {
        let fraction =
            layout::slider_fraction(x, layout::main::BALANCE, layout::main::BALANCE_TRAVEL, 14);
        // Snap to centre near the middle, as Winamp does.
        let mut balance = ((fraction * 200.0) - 100.0).round() as i32;
        if balance.abs() < 12 {
            balance = 0;
        }
        self.engine.set_balance(balance);
        self.main_view.balance = balance;
    }

    fn drag_eq_preamp(&mut self, y: i32) {
        let fraction =
            layout::vertical_fraction(y, layout::eq::PREAMP, layout::eq::SLIDER_TRAVEL, 11);
        self.eq_view.preamp_db = fraction * 24.0 - 12.0;
        self.push_eq();
    }

    fn drag_eq_band(&mut self, band: usize, y: i32) {
        let fraction =
            layout::vertical_fraction(y, layout::eq::band(band), layout::eq::SLIDER_TRAVEL, 11);
        if let Some(slot) = self.eq_view.bands_db.get_mut(band) {
            *slot = fraction * 24.0 - 12.0;
        }
        self.push_eq();
    }

    fn drag_playlist_scroll(&mut self, y: i32) {
        let track = self.pl_layout.scrollbar();
        let visible = self.pl_layout.visible_rows();
        let max = self.playlist.len().saturating_sub(visible);
        if max == 0 {
            self.pl_scroll = 0;
            return;
        }
        let travel = (track.h as i32 - 18).max(1);
        let offset = (y - track.y - 9).clamp(0, travel);
        self.pl_scroll = ((offset as f32 / travel as f32) * max as f32).round() as usize;
    }

    /// Select the row at `(x, y)`, or play it on a double-click. With
    /// `keep_selection`, a plain click leaves the selection alone so the rows
    /// already selected can be dragged together. Returns true if it played.
    fn click_playlist_row(
        &mut self,
        x: i32,
        y: i32,
        additive: bool,
        range: bool,
        keep_selection: bool,
    ) -> bool {
        let Some(row) = self.pl_layout.row_at(x, y, self.pl_scroll) else {
            return false;
        };
        if row >= self.playlist.len() {
            return false;
        }

        // A second click on the same row within the double-click window plays
        // it, which is how a playlist is expected to behave.
        let now = Instant::now();
        if let Some((previous, at)) = self.last_row_click {
            if previous == row && now.duration_since(at) <= DOUBLE_CLICK {
                self.last_row_click = None;
                self.play_index(row);
                return true;
            }
        }
        self.last_row_click = Some((row, now));

        if range {
            // Shift-click extends from the most recently clicked row.
            let anchor = self.selection.iter().copied().min().unwrap_or(row);
            let (from, to) = if anchor <= row {
                (anchor, row)
            } else {
                (row, anchor)
            };
            self.selection = (from..=to).collect();
        } else if additive {
            // Ctrl-click toggles one row without disturbing the rest.
            if !self.selection.remove(&row) {
                self.selection.insert(row);
            }
        } else if !keep_selection {
            self.selection.clear();
            self.selection.insert(row);
        }
        false
    }

    /// Move the selected rows with the pointer, a row at a time. Held past
    /// either end of the list, it scrolls, so rows can be taken anywhere.
    fn drag_playlist_rows(&mut self, anchor: usize, moved: bool, collapse: bool, y: i32) {
        let len = self.playlist.len();
        if anchor >= len {
            self.drag = None;
            return;
        }
        let list = self.pl_layout.list();
        let visible = self.pl_layout.visible_rows().max(1);
        let bottom = list.y + (visible as u32 * layout::PLAYLIST_ROW_H) as i32;
        if (y < list.y || y >= bottom) && self.last_drag_scroll.elapsed() >= DRAG_SCROLL_STEP {
            let max = len.saturating_sub(visible);
            self.pl_scroll = if y < list.y {
                self.pl_scroll.saturating_sub(1)
            } else {
                (self.pl_scroll + 1).min(max)
            };
            self.last_drag_scroll = Instant::now();
        }

        // Past the ends, the target is the first or last row showing; the
        // scrolling above brings the rest into reach.
        let (mut anchor, mut moved) = (anchor, moved);
        let target = row_under(
            self.pl_layout,
            y.clamp(list.y, bottom - 1),
            self.pl_scroll,
            len,
        );
        if let Some(target) = target {
            let rows: Vec<usize> = self.selection.iter().copied().collect();
            let delta = target as isize - anchor as isize;
            if let Some(map) = self.playlist.shift_tracks(&rows, delta) {
                self.selection = self.selection.iter().map(|&i| map[i]).collect();
                self.queue.remap(&map);
                anchor = map[anchor];
                moved = true;
                // A drag is not the first half of a double-click.
                self.last_row_click = None;
                self.refresh_now_playing();
            }
        }
        self.drag = Some(Drag::PlaylistReorder {
            anchor,
            moved,
            collapse,
            y,
        });
    }

    fn scroll_playlist(&mut self, lines: i32) {
        let visible = self.pl_layout.visible_rows();
        let max = self.playlist.len().saturating_sub(visible) as i32;
        let next = (self.pl_scroll as i32 - lines).clamp(0, max.max(0));
        self.pl_scroll = next as usize;
    }

    fn on_key(&mut self, event_loop: &ActiveEventLoop, key: Key, shift: bool) {
        match key.as_ref() {
            // Winamp's shortcut for Double Size. Checked first, so it never
            // reaches a plain-letter binding.
            Key::Character("d") | Key::Character("D") if self.modifiers.control_key() => {
                self.set_double_size(!self.config.double_size)
            }
            // Winamp's "Start visualization plugin".
            Key::Character("k") | Key::Character("K")
                if self.modifiers.control_key() && self.modifiers.shift_key() =>
            {
                self.toggle_vis_window(event_loop)
            }
            // Add to the chosen collection. Not a Winamp binding - Winamp had
            // no collections - so it takes a modifier rather than one of the
            // plain letters that row of transport keys owns. From the
            // playlist it adds the selected rows, anywhere else the track
            // that is playing, which is the same rule File Info follows.
            Key::Character("a") | Key::Character("A")
                if self.modifiers.control_key() && self.modifiers.shift_key() =>
            {
                if self.focused == Some(Which::Playlist) && !self.selection.is_empty() {
                    self.collect_selection()
                } else {
                    self.collect_playing()
                }
            }
            // Winamp's File Info shortcut. From the playlist it describes the
            // selected row; anywhere else, the current track.
            Key::Character("3") if self.modifiers.alt_key() => {
                let from_playlist = self.focused == Some(Which::Playlist);
                self.open_file_info(event_loop, self.info_target(from_playlist))
            }
            // Winamp's classic transport row along the keyboard.
            Key::Character("z") | Key::Character("Z") => self.previous(),
            Key::Character("x") | Key::Character("X") => {
                if self.queue.current().is_none() {
                    self.advance(true);
                } else {
                    self.engine.play();
                }
            }
            Key::Character("c") | Key::Character("C") => self.engine.toggle_play_pause(),
            // Winamp's Ctrl+V and Shift+V, ahead of plain V.
            Key::Character("v") | Key::Character("V") if self.modifiers.control_key() => {
                self.toggle_stop_after_current()
            }
            Key::Character("v") | Key::Character("V") if shift => self.engine.fade_out(FADE_OUT),
            Key::Character("v") | Key::Character("V") => self.engine.stop(),
            Key::Character("b") | Key::Character("B") => self.advance(true),
            Key::Character("l") | Key::Character("L") => self.pick_files(),
            Key::Character("s") | Key::Character("S") => self.toggle_shuffle(),
            Key::Character("r") | Key::Character("R") => self.toggle_repeat(),
            Key::Character("e") | Key::Character("E") => self.toggle_eq(event_loop),
            Key::Character("p") | Key::Character("P") => self.toggle_playlist(event_loop),
            Key::Named(NamedKey::Space) => self.engine.toggle_play_pause(),
            Key::Named(NamedKey::ArrowUp) => {
                let v = (self.engine.volume() + 0.05).min(1.0);
                self.engine.set_volume(v);
                self.main_view.volume = v;
            }
            Key::Named(NamedKey::ArrowDown) => {
                let v = (self.engine.volume() - 0.05).max(0.0);
                self.engine.set_volume(v);
                self.main_view.volume = v;
            }
            Key::Named(NamedKey::ArrowRight) => {
                let step = if shift { 1.0 } else { 5.0 };
                let position = self.engine.position().as_secs_f64() + step;
                self.engine.seek(position);
            }
            Key::Named(NamedKey::ArrowLeft) => {
                let step = if shift { 1.0 } else { 5.0 };
                let position = (self.engine.position().as_secs_f64() - step).max(0.0);
                self.engine.seek(position);
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(&row) = self.selection.iter().next() {
                    self.play_index(row);
                }
            }
            Key::Named(NamedKey::Delete) => {
                let mut indices: Vec<usize> = self.selection.iter().copied().collect();
                indices.sort_unstable();
                self.playlist.remove_indices(&indices);
                self.selection.clear();
                self.queue.set_len(self.playlist.len());
            }
            Key::Named(NamedKey::Escape) => self.close_menu(),
            _ => {}
        }
    }
}

/// The decoder settings that come from configuration.
///
/// The config directory is offered as a SoundFont location so dropping
/// `soundfont.sf2` in beside the settings is enough to get MIDI working.
fn decode_options(paths: &Paths, config: &Config) -> rustamp_audio::DecodeOptions {
    rustamp_audio::DecodeOptions {
        soundfont: config.midi_soundfont.clone(),
        soundfont_search: vec![paths.config_dir.join("soundfont.sf2")],
    }
}

/// Folders searched for installable skins, in priority order.
///
/// The user's own skins folder comes first, then the `skins` directory the
/// build scripts stage next to the binary, then the repository's `assets` for
/// running straight out of a checkout.
fn skin_search_paths(paths: &Paths) -> Vec<PathBuf> {
    let mut dirs = vec![paths.skins_dir()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("skins"));
        }
    }
    dirs.push(PathBuf::from("assets/skins"));
    dirs
}

/// Windows' `canonicalize` returns an extended-length path (prefixed with
/// `\\?\`), which plenty of other players and tools do not understand, and
/// which reads badly wherever a path is shown. Turn it back into the ordinary
/// spelling so saved playlists stay portable.
///
/// Network paths need this too: a mapped drive canonicalises to
/// `\\?\UNC\server\share\...`, which is only the verbatim spelling of
/// `\\server\share\...`. Rust's file functions re-add the prefix themselves
/// when a path is too long to go without it.
fn strip_extended_length_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => PathBuf::from(format!(r"\\{share}")),
            None => PathBuf::from(rest),
        },
        None => path,
    }
}

/// True if two window frames share an edge (within a pixel or two), which is
/// how a dragged window decides what to take along with it.
fn touching(a: Rect, b: Rect) -> bool {
    let slack = 2;
    let horizontally_aligned = a.x < b.right() + slack && b.x < a.right() + slack;
    let vertically_aligned = a.y < b.bottom() + slack && b.y < a.bottom() + slack;
    let vertical_touch = (a.bottom() - b.y).abs() <= slack || (b.bottom() - a.y).abs() <= slack;
    let horizontal_touch = (a.right() - b.x).abs() <= slack || (b.right() - a.x).abs() <= slack;
    (vertical_touch && horizontally_aligned) || (horizontal_touch && vertically_aligned)
}

/// The main window's native handle, which Windows' media controls attach
/// to. Other platforms do not need one.
fn native_window(window: &winit::window::Window) -> Option<*mut std::ffi::c_void> {
    #[cfg(target_os = "windows")]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut std::ffi::c_void),
            _ => None,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        None
    }
}

/// Put the Explorer integration toggle on the options menu, after the tray
/// options, on the one platform that has Explorer.
fn with_explorer_item(mut items: Vec<Item>) -> Vec<Item> {
    if crate::shell::SUPPORTED {
        let at = items
            .iter()
            .position(|item| item.action == Some(Action::ToggleMinimizeToTray))
            .map_or(items.len(), |i| i + 1);
        items.insert(
            at,
            Item::new("Add to Explorer menus", Action::ToggleExplorer)
                .checked(crate::shell::is_registered()),
        );
    }
    items
}

/// The playlist row a drag at `y` points to — the row under it, or the first
/// or last row when the pointer is above or below them all.
fn row_under(layout: PlaylistLayout, y: i32, scroll: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let list = layout.list();
    let row = scroll as i64 + (y - list.y).div_euclid(layout::PLAYLIST_ROW_H as i32) as i64;
    Some(row.clamp(0, len as i64 - 1) as usize)
}

/// The zoom Double Size stands for.
fn double_size_zoom(on: bool) -> u32 {
    if on {
        2
    } else {
        1
    }
}

/// Where the windows docked to the main window go when the scale changes
/// from `old` to `new`, keeping the main window's top-left corner fixed.
///
/// Docking is followed through chains: a playlist under an equalizer under
/// the main window moves too. Windows that are not docked are left out, so
/// they stay where they are.
fn rescale_docked(
    main: Rect,
    others: &[(Which, Rect)],
    old: u32,
    new: u32,
) -> Vec<(Which, (i32, i32))> {
    let (old, new) = (old.max(1) as i32, new as i32);
    let mut group = vec![main];
    let mut docked: Vec<(Which, Rect)> = Vec::new();
    let mut remaining = others.to_vec();
    // Grow the group outwards until a pass adds nothing.
    loop {
        let before = docked.len();
        remaining.retain(|&(which, frame)| {
            if group.iter().any(|g| touching(*g, frame)) {
                docked.push((which, frame));
                group.push(frame);
                false
            } else {
                true
            }
        });
        if docked.len() == before {
            break;
        }
    }
    let scale = |offset: i32| offset * new / old;
    docked
        .into_iter()
        .map(|(which, frame)| {
            (
                which,
                (
                    main.x + scale(frame.x - main.x),
                    main.y + scale(frame.y - main.y),
                ),
            )
        })
        .collect()
}

/// The smallest rectangle containing every one of `rects`.
fn bounding(rects: &[Rect]) -> Rect {
    let Some(first) = rects.first() else {
        return Rect::new(0, 0, 0, 0);
    };
    let (mut left, mut top) = (first.x, first.y);
    let (mut right, mut bottom) = (first.right(), first.bottom());
    for r in &rects[1..] {
        left = left.min(r.x);
        top = top.min(r.y);
        right = right.max(r.right());
        bottom = bottom.max(r.bottom());
    }
    Rect::new(left, top, (right - left) as u32, (bottom - top) as u32)
}

/// How far to move `bounds` so it lies inside `screen`. Something too big to
/// fit keeps its top-left corner on screen, where the title bar is.
fn nudge_onto(bounds: Rect, screen: Rect) -> (i32, i32) {
    let x = bounds.x.min(screen.right() - bounds.w as i32).max(screen.x);
    let y = bounds
        .y
        .min(screen.bottom() - bounds.h as i32)
        .max(screen.y);
    (x - bounds.x, y - bounds.y)
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.open_windows(event_loop);
        self.ensure_tray();
        self.ensure_media();
        // Files to play replace the restored session; files to enqueue join it.
        if let Some(request) = self.startup.take() {
            self.open_request(request);
        }
        // Explorer's menus name the executable; if RustAmp has been moved
        // since they were added, point them at where it is now.
        if let (Some(registered), Ok(exe)) =
            (crate::shell::registered_exe(), std::env::current_exe())
        {
            if registered != exe && crate::shell::register(&exe).is_err() {
                self.set_status("Could not update Explorer menus".into());
            }
        }
        self.render_all();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // The menu is a window too, and swallows its own events.
        if self
            .menu
            .as_ref()
            .is_some_and(|m| m.window.id() == window_id)
        {
            self.menu_event(event_loop, event);
            return;
        }
        if self
            .info
            .as_ref()
            .is_some_and(|i| i.window.id() == window_id)
        {
            self.info_event(event);
            return;
        }
        if self
            .vis_window
            .as_ref()
            .is_some_and(|v| v.window.id() == window_id)
        {
            self.vis_event(event_loop, event);
            return;
        }
        let Some(which) = self.which_of(window_id) else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => match which {
                Which::Main => {
                    self.quit = true;
                    event_loop.exit();
                }
                Which::Eq => self.toggle_eq(event_loop),
                Which::Playlist => self.toggle_playlist(event_loop),
            },
            // The event loop drives normal rendering; this covers repaints the
            // system asks for, such as the window being uncovered.
            WindowEvent::RedrawRequested => self.redraw(which),
            WindowEvent::Focused(focused) => {
                if focused {
                    self.focused = Some(which);
                } else if self.focused == Some(which) {
                    self.focused = None;
                }
                self.render_all();
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                let window = match which {
                    Which::Main => self.main.as_mut(),
                    Which::Eq => self.eq.as_mut(),
                    Which::Playlist => self.pl.as_mut(),
                };
                if let Some(window) = window {
                    window.set_scale_factor(scale_factor);
                    // Left alone, the system scales the old size in
                    // proportion, which is wrong whenever the whole-number
                    // scale rounds differently or Double Size is on.
                    let _ = inner_size_writer.request_inner_size(window.physical_size());
                }
                self.render_all();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                let Some(window) = self.window(which) else {
                    return;
                };
                let (x, y) = window.to_skin_space(position);
                self.on_motion(which, x, y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(window) = self.window(which) else {
                    return;
                };
                let (x, y) = window.to_skin_space(self.cursor);
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        self.close_menu();
                        self.on_press(event_loop, which, x, y);
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        self.on_release(event_loop, x, y)
                    }
                    (MouseButton::Right, ElementState::Pressed) => {
                        let frame = window.frame();
                        let scale = window.scale() as i32;
                        let at = (frame.x + x * scale, frame.y + y * scale);
                        let id = if which == Which::Playlist {
                            MenuId::PlaylistList
                        } else {
                            MenuId::Options
                        };
                        self.open_menu(event_loop, id, at);
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 20.0) as f32,
                };
                match which {
                    Which::Playlist => self.scroll_playlist(lines.round() as i32),
                    _ => {
                        let volume = (self.engine.volume() + lines * 0.03).clamp(0.0, 1.0);
                        self.engine.set_volume(volume);
                        self.main_view.volume = volume;
                    }
                }
                self.render_all();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    let shift = self.modifiers.shift_key();
                    self.on_key(event_loop, event.logical_key, shift);
                    self.render_all();
                }
            }
            WindowEvent::DoubleTapGesture { .. } => {}
            WindowEvent::DroppedFile(path) => {
                let tracks = self.tracks_from_paths(&[path]);
                self.add_tracks(tracks, true);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.quit {
            self.save_everything();
            event_loop.exit();
            return;
        }
        self.handle_tray(event_loop);
        self.handle_instance_requests();
        self.handle_media(event_loop);
        if self.quit {
            return;
        }
        self.tick();
        // Hidden windows still tick, so the position and playlist stay
        // current, but there is nothing to draw.
        if !self.windows_hidden {
            self.render_all();
        }
        let frame = if self.vis_window.is_some() {
            VIS_FRAME
        } else {
            FRAME
        };
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + frame));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_everything();
    }
}

impl App {
    fn menu_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.redraw_menu(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(menu) = &mut self.menu {
                    let (_, y) = menu.window.to_skin_space(position);
                    let hovered = menu.menu.item_at(y);
                    menu.hovered = hovered;
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let action = self
                    .menu
                    .as_ref()
                    .and_then(|m| m.hovered.and_then(|i| m.menu.action(i)));
                match action {
                    Some(action) => self.apply_action(event_loop, action),
                    None => self.close_menu(),
                }
                self.render_all();
            }
            WindowEvent::Focused(false) => {
                // Clicking elsewhere dismisses the menu.
                self.close_menu();
            }
            WindowEvent::CloseRequested => self.close_menu(),
            _ => {}
        }
    }

    fn info_event(&mut self, event: WindowEvent) {
        let outcome = match event {
            WindowEvent::RedrawRequested => {
                self.redraw_info();
                Outcome::Nothing
            }
            WindowEvent::CloseRequested => Outcome::Close,
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                Outcome::Nothing
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match self.edit_key(&event) {
                    Some(key) => {
                        let shift = self.modifiers.shift_key();
                        self.info
                            .as_mut()
                            .map_or(Outcome::Nothing, |info| info.panel.key(key, shift))
                    }
                    None => Outcome::Nothing,
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(info) = self.info.as_mut() {
                    info.cursor = position;
                    let (x, y) = info.skin_point();
                    let over_text = info.panel.pointer_moved(x, y);
                    if over_text != info.text_cursor {
                        info.text_cursor = over_text;
                        let icon = if over_text {
                            CursorIcon::Text
                        } else {
                            CursorIcon::Default
                        };
                        info.window.window().set_cursor(icon);
                    }
                }
                Outcome::Nothing
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match self.info.as_mut() {
                Some(info) => {
                    let (x, y) = info.skin_point();
                    if state == ElementState::Pressed {
                        info.panel.press(x, y);
                        Outcome::Nothing
                    } else {
                        info.panel.release(x, y)
                    }
                }
                None => Outcome::Nothing,
            },
            _ => Outcome::Nothing,
        };
        match outcome {
            Outcome::Nothing => {}
            Outcome::Close => self.info = None,
            Outcome::Save(fields) => self.save_tags(*fields),
            Outcome::Copy(text) => {
                if let Some(clipboard) = self.clipboard() {
                    let _ = clipboard.set_text(text);
                }
            }
        }
    }

    /// Translate a key press for the tag editor. Paste reads the clipboard
    /// here, so the editor itself never touches the system.
    fn edit_key(&mut self, event: &winit::event::KeyEvent) -> Option<EditKey> {
        let m = self.modifiers;
        // Ctrl, or Cmd on a Mac. AltGr arrives as Ctrl+Alt on Windows and
        // types characters, so that is not a shortcut.
        let command = if cfg!(target_os = "macos") {
            m.super_key()
        } else {
            m.control_key() && !m.alt_key()
        };
        // Word by word: Ctrl+arrow, or Option+arrow on a Mac.
        let by_word = if cfg!(target_os = "macos") {
            m.alt_key()
        } else {
            m.control_key()
        };
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::Backspace) => Some(EditKey::Backspace),
            Key::Named(NamedKey::Delete) => Some(EditKey::Delete),
            Key::Named(NamedKey::ArrowLeft) if by_word => Some(EditKey::WordLeft),
            Key::Named(NamedKey::ArrowRight) if by_word => Some(EditKey::WordRight),
            Key::Named(NamedKey::ArrowLeft) => Some(EditKey::Left),
            Key::Named(NamedKey::ArrowRight) => Some(EditKey::Right),
            Key::Named(NamedKey::Home) => Some(EditKey::Home),
            Key::Named(NamedKey::End) => Some(EditKey::End),
            Key::Named(NamedKey::Tab) => Some(EditKey::Tab),
            Key::Named(NamedKey::Enter) => Some(EditKey::Enter),
            Key::Named(NamedKey::Escape) => Some(EditKey::Escape),
            Key::Character(c) if command => match c.to_ascii_lowercase().as_str() {
                "a" => Some(EditKey::SelectAll),
                "c" => Some(EditKey::Copy),
                "x" => Some(EditKey::Cut),
                "v" => self
                    .clipboard()
                    .and_then(|clipboard| clipboard.get_text().ok())
                    .map(EditKey::Paste),
                _ => None,
            },
            // Alt on its own is for shortcuts, Alt+3 among them.
            _ if m.alt_key() && !m.control_key() => None,
            _ => event
                .text
                .as_ref()
                .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
                .map(|t| EditKey::Text(t.to_string())),
        }
    }

    /// The system clipboard, opened on first use.
    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    /// Write edited tags into the file File Info describes.
    fn save_tags(&mut self, fields: rustamp_library::TagFields) {
        let Some(path) = self.info.as_ref().map(|info| info.path.clone()) else {
            return;
        };
        // The playing file is open in the decoder, which would go on reading
        // audio at offsets a bigger or smaller tag has just moved. Release it
        // first, and pick up from the same moment afterwards.
        let state = self.engine.state();
        let resume = self
            .queue
            .current()
            .filter(|&i| self.playlist.tracks.get(i).is_some_and(|t| t.path == path))
            .filter(|_| state != PlaybackState::Stopped)
            .map(|i| (i, self.engine.position(), state == PlaybackState::Paused));
        if resume.is_some() {
            self.engine.stop();
            let deadline = Instant::now() + Duration::from_millis(500);
            while self.engine.state() != PlaybackState::Stopped && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        let result = rustamp_library::write_tags(&path, &fields);

        if let Some((index, position, paused)) = resume {
            self.play_index(index);
            self.engine.seek(position.as_secs_f64());
            if paused {
                self.engine.pause();
            }
        }
        match result {
            Ok(()) => {
                // Everything showing this file picks up the new tags.
                let fresh = rustamp_library::read_metadata(&path);
                for track in self
                    .playlist
                    .tracks
                    .iter_mut()
                    .chain(self.library.tracks.iter_mut())
                    .filter(|t| t.path == path)
                {
                    *track = fresh.clone();
                }
                self.refresh_now_playing();
                self.info = None;
                self.set_status("Tags saved".into());
            }
            Err(e) => {
                if let Some(info) = self.info.as_mut() {
                    info.panel.set_error(format!("Not saved: {e}"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_length_prefixes_are_stripped_from_canonical_paths() {
        assert_eq!(
            strip_extended_length_prefix(PathBuf::from(r"\\?\C:\music\a.mp3")),
            PathBuf::from(r"C:\music\a.mp3")
        );
        // A network path, which is what a mapped drive canonicalises to,
        // becomes the ordinary UNC spelling.
        assert_eq!(
            strip_extended_length_prefix(PathBuf::from(
                r"\\?\UNC\192.168.0.211\BackupsMaster\MODS\DARKFORC.ULT"
            )),
            PathBuf::from(r"\\192.168.0.211\BackupsMaster\MODS\DARKFORC.ULT")
        );
        // Anything already plain is untouched.
        let plain = PathBuf::from("/music/a.mp3");
        assert_eq!(strip_extended_length_prefix(plain.clone()), plain);
    }

    #[test]
    fn windows_stacked_vertically_count_as_touching() {
        let main = Rect::new(100, 100, 275, 116);
        let eq = Rect::new(100, 216, 275, 116);
        assert!(touching(main, eq));
        assert!(touching(eq, main), "touching is symmetric");
    }

    #[test]
    fn windows_side_by_side_count_as_touching() {
        let a = Rect::new(0, 0, 275, 116);
        let b = Rect::new(275, 0, 275, 116);
        assert!(touching(a, b));
    }

    #[test]
    fn a_small_gap_still_counts_as_touching() {
        let main = Rect::new(100, 100, 275, 116);
        let eq = Rect::new(100, 217, 275, 116);
        assert!(touching(main, eq), "a one-pixel gap should still attach");
    }

    #[test]
    fn distant_windows_are_not_touching() {
        let main = Rect::new(100, 100, 275, 116);
        let far = Rect::new(900, 900, 275, 116);
        assert!(!touching(main, far));
    }

    #[test]
    fn windows_that_only_share_a_row_are_not_touching() {
        let a = Rect::new(0, 0, 275, 116);
        let b = Rect::new(600, 0, 275, 116);
        assert!(!touching(a, b), "same row but far apart");
    }

    #[test]
    fn a_row_drag_points_at_the_row_under_the_pointer() {
        let layout = PlaylistLayout::default();
        let top = layout.list().y;
        let h = layout::PLAYLIST_ROW_H as i32;
        assert_eq!(row_under(layout, top, 0, 50), Some(0));
        assert_eq!(row_under(layout, top + h - 1, 0, 50), Some(0));
        assert_eq!(row_under(layout, top + h, 0, 50), Some(1));
        assert_eq!(
            row_under(layout, top + 2 * h, 10, 50),
            Some(12),
            "counts from the scroll"
        );
    }

    #[test]
    fn a_row_drag_past_either_end_points_at_the_first_or_last_row() {
        let layout = PlaylistLayout::default();
        let top = layout.list().y;
        assert_eq!(row_under(layout, top - 40, 0, 50), Some(0));
        assert_eq!(row_under(layout, 10_000, 0, 50), Some(49));
        assert_eq!(row_under(layout, top, 0, 0), None, "an empty playlist");
    }

    #[test]
    fn doubling_keeps_a_docked_stack_joined() {
        let main = Rect::new(100, 100, 275, 116);
        let eq = (Which::Eq, Rect::new(100, 216, 275, 116));
        let pl = (Which::Playlist, Rect::new(100, 332, 275, 232));
        assert_eq!(
            rescale_docked(main, &[eq, pl], 1, 2),
            vec![(Which::Eq, (100, 332)), (Which::Playlist, (100, 564))]
        );
    }

    #[test]
    fn halving_puts_a_doubled_stack_back_exactly() {
        let main = Rect::new(100, 100, 550, 232);
        let eq = (Which::Eq, Rect::new(100, 332, 550, 232));
        assert_eq!(
            rescale_docked(main, &[eq], 2, 1),
            vec![(Which::Eq, (100, 216))]
        );
    }

    #[test]
    fn docking_is_followed_through_the_middle_window() {
        // The playlist touches the equalizer but not the main window.
        let main = Rect::new(0, 0, 275, 116);
        let pl = (Which::Playlist, Rect::new(0, 232, 275, 232));
        let eq = (Which::Eq, Rect::new(0, 116, 275, 116));
        assert_eq!(
            rescale_docked(main, &[pl, eq], 1, 2),
            vec![(Which::Eq, (0, 232)), (Which::Playlist, (0, 464))]
        );
    }

    #[test]
    fn a_window_docked_to_the_left_moves_further_left() {
        let main = Rect::new(400, 300, 275, 116);
        let pl = (Which::Playlist, Rect::new(125, 300, 275, 116));
        assert_eq!(
            rescale_docked(main, &[pl], 1, 2),
            vec![(Which::Playlist, (-150, 300))]
        );
    }

    #[test]
    fn a_window_that_is_not_docked_stays_put() {
        let main = Rect::new(100, 100, 275, 116);
        let far = (Which::Eq, Rect::new(900, 600, 275, 116));
        assert!(rescale_docked(main, &[far], 1, 2).is_empty());
    }

    #[test]
    fn the_bounding_box_covers_every_window() {
        let b = bounding(&[Rect::new(10, 10, 100, 50), Rect::new(0, 60, 50, 100)]);
        assert_eq!(b, Rect::new(0, 10, 110, 150));
        assert_eq!(bounding(&[]), Rect::new(0, 0, 0, 0));
    }

    #[test]
    fn a_group_grown_past_the_screen_edge_is_nudged_back() {
        let screen = Rect::new(0, 0, 1920, 1080);
        assert_eq!(
            nudge_onto(Rect::new(1500, 900, 550, 464), screen),
            (-130, -284)
        );
        assert_eq!(
            nudge_onto(Rect::new(10, 10, 550, 464), screen),
            (0, 0),
            "already fits"
        );
        // Too wide to fit at all: keep the title bar reachable.
        assert_eq!(nudge_onto(Rect::new(-50, 20, 3000, 200), screen), (50, 0));
        // A second monitor to the left has negative coordinates; this group
        // has grown 150px past its right-hand edge, onto the main display.
        let left = Rect::new(-1920, 0, 1920, 1080);
        assert_eq!(nudge_onto(Rect::new(-400, 10, 550, 232), left), (-150, 0));
        assert_eq!(
            nudge_onto(Rect::new(-600, 10, 550, 232), left),
            (0, 0),
            "fits"
        );
    }

    #[test]
    fn double_size_means_twice_the_scale() {
        assert_eq!(double_size_zoom(false), 1);
        assert_eq!(double_size_zoom(true), 2);
    }

    #[test]
    fn every_equalizer_preset_has_ten_bands_in_range() {
        for (name, bands) in EQ_PRESETS {
            assert_eq!(bands.len(), 10, "{name}");
            for gain in bands {
                assert!(
                    (-12.0..=12.0).contains(gain),
                    "{name} has an out-of-range gain {gain}"
                );
            }
        }
    }

    #[test]
    fn the_flat_preset_is_actually_flat() {
        let (_, bands) = EQ_PRESETS.iter().find(|(n, _)| *n == "Flat").unwrap();
        assert!(bands.iter().all(|g| *g == 0.0));
    }

    #[test]
    fn skins_are_looked_for_beside_the_binary_as_well_as_in_the_config() {
        let paths = Paths::discover();
        let dirs = skin_search_paths(&paths);
        assert_eq!(dirs[0], paths.skins_dir(), "the user's folder comes first");
        assert!(
            dirs.len() >= 2,
            "the packaged skins folder beside the binary must also be searched"
        );
        if let Ok(exe) = std::env::current_exe() {
            let beside = exe.parent().unwrap().join("skins");
            assert!(dirs.contains(&beside), "missing {beside:?}");
        }
    }

    #[test]
    fn the_scanner_and_the_decoders_agree_on_what_is_playable() {
        // A library that indexes files the engine cannot open would show the
        // user tracks that fail on play; advertising fewer than we can decode
        // would hide their music. The two lists must match exactly.
        let mut scanner: Vec<&str> = rustamp_library::AUDIO_EXTENSIONS.to_vec();
        let mut decoder: Vec<&str> = rustamp_audio::supported_extensions();
        scanner.sort_unstable();
        decoder.sort_unstable();
        assert_eq!(scanner, decoder);
    }

    #[test]
    fn every_backend_contributes_to_the_supported_list() {
        let all = rustamp_audio::supported_extensions();
        for (kind, ext) in [
            ("encoded audio", "mp3"),
            ("tracker module", "mod"),
            ("tracker module", "s3m"),
            ("tracker module", "ult"),
            ("tracker module", "amf"),
            ("tracker module", "mtm"),
            ("MIDI", "mid"),
        ] {
            assert!(all.contains(&ext), "no {kind} support: .{ext} is missing");
        }
    }

    #[test]
    fn we_do_not_advertise_formats_nothing_can_decode() {
        // No backend handles these: Symphonia has no decoder, xmrs does not
        // import them, and they are not MIDI. Offering them would only produce
        // files that fail to open.
        let all = rustamp_audio::supported_extensions();
        for absent in ["opus", "wv", "ape", "mpc", "wma", "okt", "669"] {
            assert!(
                !all.contains(&absent),
                ".{absent} is advertised but nothing can decode it"
            );
        }
    }

    #[test]
    fn the_built_in_skin_loads() {
        let skin = Skin::from_archive(DEFAULT_SKIN, "base".into())
            .expect("the compiled-in skin must load");
        assert!(skin.has_sheet(rustamp_skin::Sheet::Main));
        assert!(skin.has_sheet(rustamp_skin::Sheet::Eqmain));
        assert!(skin.has_sheet(rustamp_skin::Sheet::Pledit));
    }
}
