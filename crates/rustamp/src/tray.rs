//! System tray icon.
//!
//! Three platforms, two implementations, and a fallback that does nothing:
//!
//! * **Windows** and **macOS** use `tray-icon`, which wraps `Shell_NotifyIcon`
//!   and `NSStatusItem`. Both are part of the operating system.
//! * **Linux** speaks the freedesktop StatusNotifierItem protocol over D-Bus
//!   through `ksni`, which is pure Rust. No GTK, and no libappindicator to
//!   install — the tray works on KDE, on GNOME with an AppIndicator
//!   extension, and on any panel implementing the same spec.
//! * If none of that is available — a bare window manager with no tray, a
//!   session without a StatusNotifierWatcher, a sandbox that blocks the bus —
//!   [`Tray::new`] reports why and the player carries on without one.
//!
//! Nothing here is allowed to fail loudly. A missing tray is a normal
//! configuration, not an error.

use std::sync::mpsc::Receiver;

/// What the user asked for from the tray.
// Linux's tray (ksni) wires each menu item straight to a command, so it has
// no use for the string ids or a Play item of its own.
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayCommand {
    /// Show the windows if hidden, hide them if visible.
    ToggleWindows,
    Play,
    PlayPause,
    Stop,
    Next,
    Previous,
    Quit,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl TrayCommand {
    /// The stable identifier used for platform menu items.
    pub fn id(self) -> &'static str {
        match self {
            TrayCommand::ToggleWindows => "toggle-windows",
            TrayCommand::Play => "play",
            TrayCommand::PlayPause => "play-pause",
            TrayCommand::Stop => "stop",
            TrayCommand::Next => "next",
            TrayCommand::Previous => "previous",
            TrayCommand::Quit => "quit",
        }
    }

    pub fn from_id(id: &str) -> Option<TrayCommand> {
        [
            TrayCommand::ToggleWindows,
            TrayCommand::Play,
            TrayCommand::PlayPause,
            TrayCommand::Stop,
            TrayCommand::Next,
            TrayCommand::Previous,
            TrayCommand::Quit,
        ]
        .into_iter()
        .find(|c| c.id() == id)
    }
}

/// What the tray should currently show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    pub playing: bool,
    pub paused: bool,
    /// The track title, for the tooltip.
    pub title: String,
    pub windows_visible: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        TrayState {
            playing: false,
            paused: false,
            title: "RustAmp".into(),
            windows_visible: true,
        }
    }
}

impl TrayState {
    /// Tooltip text: what is playing, or just the app name when idle.
    pub fn tooltip(&self) -> String {
        if self.title.is_empty() || self.title == "RustAmp" {
            "RustAmp".to_string()
        } else if self.paused {
            format!("RustAmp — paused: {}", self.title)
        } else if self.playing {
            format!("RustAmp — {}", self.title)
        } else {
            format!("RustAmp — stopped: {}", self.title)
        }
    }

    /// Label for the play/pause entry, which changes with the state.
    pub fn play_pause_label(&self) -> &'static str {
        if self.playing {
            "Pause"
        } else {
            "Play"
        }
    }

    pub fn show_hide_label(&self) -> &'static str {
        if self.windows_visible {
            "Hide player"
        } else {
            "Show player"
        }
    }
}

/// The tray's menu, as plain data so both backends build the same thing.
pub fn menu_entries(state: &TrayState) -> Vec<(TrayCommand, String, bool)> {
    vec![
        (
            TrayCommand::ToggleWindows,
            state.show_hide_label().to_string(),
            true,
        ),
        (
            TrayCommand::PlayPause,
            state.play_pause_label().to_string(),
            true,
        ),
        (
            TrayCommand::Stop,
            "Stop".into(),
            state.playing || state.paused,
        ),
        (TrayCommand::Previous, "Previous".into(), true),
        (TrayCommand::Next, "Next".into(), true),
        (TrayCommand::Quit, "Exit".into(), true),
    ]
}

// -------------------------------------------------------------------- icon

pub use rustamp_icon::{rgba as icon_rgba, DEFAULT_SIZE as ICON_SIZE};
// Only the StatusNotifierItem backend needs the ARGB layout.
#[cfg(target_os = "linux")]
pub use rustamp_icon::rgba_to_argb32;

// ------------------------------------------------------------- public type

/// A system tray icon, or a stand-in when the platform has no tray.
pub struct Tray {
    rx: Option<Receiver<TrayCommand>>,
    state: TrayState,
    unavailable: Option<String>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    backend: Option<desktop::Backend>,
    #[cfg(target_os = "linux")]
    backend: Option<linux::Backend>,
}

impl Tray {
    /// Try to create a tray icon. Never fails: when no tray is available the
    /// reason is recorded and every method becomes a no-op.
    pub fn new(state: TrayState) -> Tray {
        let (tx, rx) = std::sync::mpsc::channel();
        match Self::start(&state, tx) {
            Ok(backend) => Tray {
                rx: Some(rx),
                state,
                unavailable: None,
                backend: Some(backend),
            },
            Err(reason) => Tray {
                rx: None,
                state,
                unavailable: Some(reason),
                backend: None,
            },
        }
    }

    /// A tray that is deliberately switched off, for when the user disables it.
    pub fn disabled(state: TrayState) -> Tray {
        Tray {
            rx: None,
            state,
            unavailable: Some("disabled in options".into()),
            backend: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.backend.is_some()
    }

    /// Why there is no tray icon, if there is not one.
    pub fn unavailable_reason(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }

    /// Push new state to the tray. Cheap to call every frame: it returns
    /// immediately when nothing has changed.
    pub fn update(&mut self, state: TrayState) {
        if state == self.state {
            return;
        }
        self.state = state;
        if let Some(backend) = self.backend.as_mut() {
            backend.update(&self.state);
        }
    }

    /// Take the next command the user chose from the tray, if any.
    pub fn poll(&mut self) -> Option<TrayCommand> {
        // Backends that use a global event channel are drained here.
        if let Some(backend) = self.backend.as_mut() {
            if let Some(command) = backend.poll() {
                return Some(command);
            }
        }
        self.rx.as_ref().and_then(|rx| rx.try_recv().ok())
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod desktop {
    //! Windows and macOS, via `tray-icon`.

    use super::{icon_rgba, menu_entries, TrayCommand, TrayState, ICON_SIZE};
    use std::collections::HashMap;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Backend {
        // Kept alive for as long as the icon should exist.
        _icon: TrayIcon,
        items: HashMap<TrayCommand, MenuItem>,
    }

    impl Backend {
        pub fn update(&mut self, state: &TrayState) {
            for (command, label, enabled) in menu_entries(state) {
                if let Some(item) = self.items.get(&command) {
                    item.set_text(label);
                    item.set_enabled(enabled);
                }
            }
            let _ = self._icon.set_tooltip(Some(state.tooltip()));
        }

        pub fn poll(&mut self) -> Option<TrayCommand> {
            // A click on the icon itself shows or hides the player.
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::DoubleClick { .. } = event {
                    return Some(TrayCommand::ToggleWindows);
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(command) = TrayCommand::from_id(event.id().as_ref()) {
                    return Some(command);
                }
            }
            None
        }
    }

    impl super::Tray {
        pub(super) fn start(
            state: &TrayState,
            _tx: std::sync::mpsc::Sender<TrayCommand>,
        ) -> Result<Backend, String> {
            let icon = tray_icon::Icon::from_rgba(icon_rgba(ICON_SIZE), ICON_SIZE, ICON_SIZE)
                .map_err(|e| format!("could not build the tray icon: {e}"))?;

            let menu = Menu::new();
            let mut items = HashMap::new();
            for (command, label, enabled) in menu_entries(state) {
                let item = MenuItem::with_id(command.id(), label, enabled, None);
                menu.append(&item)
                    .map_err(|e| format!("could not build the tray menu: {e}"))?;
                items.insert(command, item);
            }

            let icon = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_icon(icon)
                .with_tooltip(state.tooltip())
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| format!("no system tray available: {e}"))?;

            Ok(Backend { _icon: icon, items })
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    //! Linux, via the StatusNotifierItem D-Bus protocol.

    use super::{icon_rgba, menu_entries, rgba_to_argb32, TrayCommand, TrayState, ICON_SIZE};
    use ksni::blocking::TrayMethods;
    use std::sync::mpsc::Sender;

    struct Item {
        state: TrayState,
        tx: Sender<TrayCommand>,
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "rustamp".into()
        }

        fn title(&self) -> String {
            "RustAmp".into()
        }

        fn category(&self) -> ksni::Category {
            ksni::Category::ApplicationStatus
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![ksni::Icon {
                width: ICON_SIZE as i32,
                height: ICON_SIZE as i32,
                data: rgba_to_argb32(&icon_rgba(ICON_SIZE)),
            }]
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: self.state.tooltip(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            let _ = self.tx.send(TrayCommand::ToggleWindows);
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
            for (command, label, enabled) in menu_entries(&self.state) {
                // A separator before Exit, matching the desktop convention.
                if command == TrayCommand::Quit {
                    items.push(ksni::menu::MenuItem::Separator);
                }
                items.push(
                    ksni::menu::StandardItem {
                        label,
                        enabled,
                        activate: Box::new(move |item: &mut Item| {
                            let _ = item.tx.send(command);
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            items
        }
    }

    pub struct Backend {
        handle: ksni::blocking::Handle<Item>,
    }

    impl Backend {
        pub fn update(&mut self, state: &TrayState) {
            let next = state.clone();
            // `update` reports None once the service has shut down, which is
            // not something to act on: the icon is simply gone.
            let _ = self.handle.update(move |item: &mut Item| {
                item.state = next;
            });
        }

        pub fn poll(&mut self) -> Option<TrayCommand> {
            // Commands arrive on the channel the menu callbacks write to.
            None
        }
    }

    impl super::Tray {
        pub(super) fn start(state: &TrayState, tx: Sender<TrayCommand>) -> Result<Backend, String> {
            let item = Item {
                state: state.clone(),
                tx,
            };
            // This fails when the session has no StatusNotifierWatcher, which
            // is the runtime check for "is there actually a tray here".
            let handle = item
                .spawn()
                .map_err(|e| format!("no StatusNotifierItem host on the session bus ({e})"))?;
            Ok(Backend { handle })
        }
    }
}

// Any other platform: no tray, and the player says so once.
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod fallback {
    use super::{TrayCommand, TrayState};

    pub struct Backend;

    impl Backend {
        pub fn update(&mut self, _state: &TrayState) {}
        pub fn poll(&mut self) -> Option<TrayCommand> {
            None
        }
    }

    impl super::Tray {
        pub(super) fn start(
            _state: &TrayState,
            _tx: std::sync::mpsc::Sender<TrayCommand>,
        ) -> Result<Backend, String> {
            Err("this platform has no system tray support".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_ids_round_trip() {
        for command in [
            TrayCommand::ToggleWindows,
            TrayCommand::Play,
            TrayCommand::PlayPause,
            TrayCommand::Stop,
            TrayCommand::Next,
            TrayCommand::Previous,
            TrayCommand::Quit,
        ] {
            assert_eq!(TrayCommand::from_id(command.id()), Some(command));
        }
        assert_eq!(TrayCommand::from_id("nonsense"), None);
    }

    #[test]
    fn command_ids_are_unique() {
        let ids = [
            TrayCommand::ToggleWindows,
            TrayCommand::Play,
            TrayCommand::PlayPause,
            TrayCommand::Stop,
            TrayCommand::Next,
            TrayCommand::Previous,
            TrayCommand::Quit,
        ]
        .map(|c| c.id());
        let mut unique = ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "two commands share an id");
    }

    #[test]
    fn the_play_entry_follows_the_playback_state() {
        let mut state = TrayState::default();
        assert_eq!(state.play_pause_label(), "Play");
        state.playing = true;
        assert_eq!(state.play_pause_label(), "Pause");
    }

    #[test]
    fn the_show_entry_follows_window_visibility() {
        let mut state = TrayState::default();
        assert_eq!(state.show_hide_label(), "Hide player");
        state.windows_visible = false;
        assert_eq!(state.show_hide_label(), "Show player");
    }

    #[test]
    fn the_tooltip_names_the_track_and_its_state() {
        let mut state = TrayState {
            title: "Air - Sexy Boy".into(),
            playing: true,
            ..Default::default()
        };
        assert_eq!(state.tooltip(), "RustAmp — Air - Sexy Boy");
        state.playing = false;
        state.paused = true;
        assert_eq!(state.tooltip(), "RustAmp — paused: Air - Sexy Boy");
        state.paused = false;
        assert_eq!(state.tooltip(), "RustAmp — stopped: Air - Sexy Boy");
    }

    #[test]
    fn an_idle_tooltip_is_just_the_app_name() {
        assert_eq!(TrayState::default().tooltip(), "RustAmp");
    }

    #[test]
    fn stop_is_disabled_when_nothing_is_playing() {
        let idle = menu_entries(&TrayState::default());
        let stop = idle.iter().find(|(c, ..)| *c == TrayCommand::Stop).unwrap();
        assert!(!stop.2, "Stop should be greyed out when idle");

        let playing = menu_entries(&TrayState {
            playing: true,
            ..Default::default()
        });
        let stop = playing
            .iter()
            .find(|(c, ..)| *c == TrayCommand::Stop)
            .unwrap();
        assert!(stop.2);
    }

    #[test]
    fn the_menu_offers_every_transport_action() {
        let entries = menu_entries(&TrayState::default());
        for expected in [
            TrayCommand::ToggleWindows,
            TrayCommand::PlayPause,
            TrayCommand::Stop,
            TrayCommand::Previous,
            TrayCommand::Next,
            TrayCommand::Quit,
        ] {
            assert!(
                entries.iter().any(|(c, ..)| *c == expected),
                "{expected:?} missing from the tray menu"
            );
        }
    }

    #[test]
    fn the_tray_icon_comes_from_the_shared_generator() {
        let px = icon_rgba(ICON_SIZE);
        assert_eq!(px.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(
            px.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
            "icon is all transparent"
        );
    }

    #[test]
    fn a_disabled_tray_is_inactive_and_says_why() {
        let mut tray = Tray::disabled(TrayState::default());
        assert!(!tray.is_active());
        assert_eq!(tray.unavailable_reason(), Some("disabled in options"));
        assert_eq!(tray.poll(), None);
        // Updating a disabled tray must be harmless rather than panicking.
        tray.update(TrayState {
            playing: true,
            ..Default::default()
        });
        assert!(!tray.is_active());
    }
}
