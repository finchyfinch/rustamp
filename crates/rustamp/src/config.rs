//! Persisted settings: where the windows were, how loud, which skin, which
//! output device, which folders.
//!
//! Everything is optional and every field has a default, so a config written
//! by an older build — or a hand-edited one with a typo — still loads.

use std::path::{Path, PathBuf};

use rustamp_audio::eq::{EqSettings, BAND_COUNT};
use rustamp_library::RepeatMode;
use rustamp_ui::view::{BarStyle, ScopeStyle, SpectrumPalette, VisKind, VisStyle};
use serde::{Deserialize, Serialize};

/// Where a window was last seen.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub visible: bool,
    #[serde(default)]
    pub shaded: bool,
}

impl WindowPlacement {
    pub fn new(x: i32, y: i32, visible: bool) -> WindowPlacement {
        WindowPlacement {
            x,
            y,
            visible,
            shaded: false,
        }
    }
}

impl Default for WindowPlacement {
    fn default() -> Self {
        WindowPlacement::new(120, 120, true)
    }
}

/// The playlist additionally remembers its size.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaylistPlacement {
    #[serde(flatten)]
    pub placement: WindowPlacement,
    #[serde(default = "default_playlist_width")]
    pub width: u32,
    #[serde(default = "default_playlist_height")]
    pub height: u32,
}

fn default_playlist_width() -> u32 {
    rustamp_ui::layout::PLAYLIST_W
}

fn default_playlist_height() -> u32 {
    rustamp_ui::layout::PLAYLIST_H
}

impl Default for PlaylistPlacement {
    fn default() -> Self {
        PlaylistPlacement {
            placement: WindowPlacement::new(120, 352, false),
            width: default_playlist_width(),
            height: default_playlist_height(),
        }
    }
}

/// Where the visualiser window was, in physical pixels.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The equalizer's saved state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub preamp_db: f32,
    #[serde(default = "flat_bands")]
    pub bands_db: Vec<f32>,
}

fn flat_bands() -> Vec<f32> {
    vec![0.0; BAND_COUNT]
}

impl Default for EqConfig {
    fn default() -> Self {
        EqConfig {
            enabled: false,
            auto: false,
            preamp_db: 0.0,
            bands_db: flat_bands(),
        }
    }
}

impl EqConfig {
    /// Convert to the engine's settings, tolerating a wrong-length band list.
    pub fn to_settings(&self) -> EqSettings {
        let mut bands = [0.0f32; BAND_COUNT];
        for (i, slot) in bands.iter_mut().enumerate() {
            *slot = self.bands_db.get(i).copied().unwrap_or(0.0);
        }
        EqSettings {
            enabled: self.enabled,
            preamp_db: self.preamp_db,
            bands_db: bands,
        }
        .clamped()
    }

    pub fn from_settings(settings: &EqSettings, auto: bool) -> EqConfig {
        EqConfig {
            enabled: settings.enabled,
            auto,
            preamp_db: settings.preamp_db,
            bands_db: settings.bands_db.to_vec(),
        }
    }
}

/// Which visualisation the main window shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisSetting {
    #[default]
    Spectrum,
    Oscilloscope,
    #[serde(rename = "vumeter")]
    VuMeter,
    Off,
}

impl VisSetting {
    /// The order clicking the visualiser display cycles through.
    pub fn next(self) -> VisSetting {
        match self {
            VisSetting::Spectrum => VisSetting::Oscilloscope,
            VisSetting::Oscilloscope => VisSetting::VuMeter,
            VisSetting::VuMeter => VisSetting::Off,
            VisSetting::Off => VisSetting::Spectrum,
        }
    }
}

impl From<VisSetting> for VisKind {
    fn from(v: VisSetting) -> VisKind {
        match v {
            VisSetting::Spectrum => VisKind::Spectrum,
            VisSetting::Oscilloscope => VisKind::Oscilloscope,
            VisSetting::VuMeter => VisKind::VuMeter,
            VisSetting::Off => VisKind::Off,
        }
    }
}

/// Analyser bar width.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarSetting {
    #[default]
    Wide,
    Thin,
}

impl From<BarSetting> for BarStyle {
    fn from(b: BarSetting) -> BarStyle {
        match b {
            BarSetting::Wide => BarStyle::Wide,
            BarSetting::Thin => BarStyle::Thin,
        }
    }
}

/// How the analyser colours its bars.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaletteSetting {
    #[default]
    Normal,
    Fire,
    Lines,
}

impl From<PaletteSetting> for SpectrumPalette {
    fn from(p: PaletteSetting) -> SpectrumPalette {
        match p {
            PaletteSetting::Normal => SpectrumPalette::Normal,
            PaletteSetting::Fire => SpectrumPalette::Fire,
            PaletteSetting::Lines => SpectrumPalette::Lines,
        }
    }
}

/// How the oscilloscope draws its trace.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScopeSetting {
    Dot,
    #[default]
    Line,
    Solid,
}

impl From<ScopeSetting> for ScopeStyle {
    fn from(s: ScopeSetting) -> ScopeStyle {
        match s {
            ScopeSetting::Dot => ScopeStyle::Dot,
            ScopeSetting::Line => ScopeStyle::Line,
            ScopeSetting::Solid => ScopeStyle::Solid,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatSetting {
    #[default]
    Off,
    All,
    One,
}

impl From<RepeatSetting> for RepeatMode {
    fn from(r: RepeatSetting) -> RepeatMode {
        match r {
            RepeatSetting::Off => RepeatMode::Off,
            RepeatSetting::All => RepeatMode::All,
            RepeatSetting::One => RepeatMode::One,
        }
    }
}

impl From<RepeatMode> for RepeatSetting {
    fn from(r: RepeatMode) -> RepeatSetting {
        match r {
            RepeatMode::Off => RepeatSetting::Off,
            RepeatMode::All => RepeatSetting::All,
            RepeatMode::One => RepeatSetting::One,
        }
    }
}

/// The longest crossfade offered.
pub const MAX_CROSSFADE_SECS: u32 = 10;

fn default_volume() -> f32 {
    0.78
}

fn enabled_by_default() -> bool {
    true
}

/// Everything RustAmp remembers between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub main_window: WindowPlacement,
    pub eq_window: WindowPlacement,
    pub playlist_window: PlaylistPlacement,
    #[serde(default = "default_volume")]
    pub volume: f32,
    pub balance: i32,
    pub eq: EqConfig,
    pub shuffle: bool,
    pub repeat: RepeatSetting,
    pub vis: VisSetting,
    /// Analyser bar width, colouring, scope style and peak markers.
    pub vis_bars: BarSetting,
    pub vis_palette: PaletteSetting,
    pub vis_scope: ScopeSetting,
    #[serde(default = "enabled_by_default")]
    pub vis_peaks: bool,
    /// The visualiser window, when it was last open, and its preset.
    pub vis_window: Option<VisPlacement>,
    pub vis_preset: Option<String>,
    pub show_remaining: bool,
    pub always_on_top: bool,
    /// Winamp's Double Size: every window drawn at twice the display scale.
    pub double_size: bool,
    /// Seconds consecutive tracks overlap; 0 plays them back to back.
    pub crossfade_secs: u32,
    /// Show an icon in the system tray, where the platform has one.
    #[serde(default = "enabled_by_default")]
    pub tray_enabled: bool,
    /// Answer the keyboard's media keys, and show what is playing in the
    /// system's media controls.
    #[serde(default = "enabled_by_default")]
    pub media_keys: bool,
    /// Minimise hides the windows to the tray instead of the taskbar.
    /// Ignored when no tray is available, so the player can always be got back.
    pub minimize_to_tray: bool,
    /// Path to the current `.wsz`; `None` means the built-in default skin.
    pub skin: Option<PathBuf>,
    /// cpal device id, stable across restarts. `None` follows the system.
    pub output_device: Option<String>,
    /// SoundFont used to synthesise MIDI files. `None` searches the usual
    /// system locations instead.
    pub midi_soundfont: Option<PathBuf>,
    pub media_folders: Vec<PathBuf>,
    /// Where collections — the named playlists you drop single tracks into —
    /// are kept.
    ///
    /// `None` puts them in a `Playlists` folder inside the first media
    /// folder, which is what makes them shared: the music library is the
    /// thing that already exists on the phone as well, so a collection saved
    /// beside it travels with it. With no media folder to go on they fall
    /// back to the config directory, where they are at least kept.
    #[serde(default)]
    pub collections_dir: Option<PathBuf>,
    /// The collection "Add playing track" drops tracks into, by name.
    #[serde(default)]
    pub collect_into: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            main_window: WindowPlacement::new(120, 120, true),
            eq_window: WindowPlacement::new(120, 236, false),
            playlist_window: PlaylistPlacement::default(),
            volume: default_volume(),
            balance: 0,
            eq: EqConfig::default(),
            shuffle: false,
            repeat: RepeatSetting::Off,
            vis: VisSetting::Spectrum,
            vis_bars: BarSetting::Wide,
            vis_palette: PaletteSetting::Normal,
            vis_scope: ScopeSetting::Line,
            vis_peaks: true,
            vis_window: None,
            vis_preset: None,
            show_remaining: false,
            always_on_top: false,
            double_size: false,
            crossfade_secs: 0,
            tray_enabled: true,
            media_keys: true,
            minimize_to_tray: false,
            skin: None,
            output_device: None,
            midi_soundfont: None,
            media_folders: Vec::new(),
            collections_dir: None,
            collect_into: None,
        }
    }
}

impl Config {
    /// Clamp anything a hand-edited file could have put out of range.
    pub fn sanitized(mut self) -> Config {
        self.volume = self.volume.clamp(0.0, 1.0);
        self.balance = self.balance.clamp(-100, 100);
        self.crossfade_secs = self.crossfade_secs.min(MAX_CROSSFADE_SECS);
        if let Some(vis) = self.vis_window.as_mut() {
            vis.width = vis.width.clamp(200, 8_000);
            vis.height = vis.height.clamp(120, 8_000);
            vis.x = vis.x.clamp(-4_000, 16_000);
            vis.y = vis.y.clamp(-4_000, 16_000);
        }
        self.eq.preamp_db = self.eq.preamp_db.clamp(-12.0, 12.0);
        self.eq.bands_db.resize(BAND_COUNT, 0.0);
        for b in self.eq.bands_db.iter_mut() {
            *b = b.clamp(-12.0, 12.0);
        }
        let snapped = rustamp_ui::PlaylistLayout::snap(
            self.playlist_window.width,
            self.playlist_window.height,
        );
        self.playlist_window.width = snapped.width;
        self.playlist_window.height = snapped.height;
        // A window remembered entirely off-screen would be unreachable.
        for placement in [
            &mut self.main_window,
            &mut self.eq_window,
            &mut self.playlist_window.placement,
        ] {
            placement.x = placement.x.clamp(-4_000, 16_000);
            placement.y = placement.y.clamp(-4_000, 16_000);
        }
        self
    }

    /// The visualiser appearance the renderer should use.
    pub fn vis_style(&self) -> VisStyle {
        VisStyle {
            bars: self.vis_bars.into(),
            palette: self.vis_palette.into(),
            scope: self.vis_scope.into(),
            peaks: self.vis_peaks,
        }
    }

    pub fn load(path: &Path) -> Config {
        // A missing or unreadable config is normal on first run.
        let Ok(text) = std::fs::read_to_string(path) else {
            return Config::default();
        };
        serde_json::from_str::<Config>(&text)
            .unwrap_or_default()
            .sanitized()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        // Write to a temporary file and rename, so an interrupted save cannot
        // leave a truncated config behind.
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, path)
    }
}

/// Where RustAmp keeps its files.
pub struct Paths {
    pub config_dir: PathBuf,
}

impl Paths {
    /// The platform's per-user config directory, or a local folder if the
    /// platform will not tell us (which keeps a portable build working).
    pub fn discover() -> Paths {
        let config_dir = directories::ProjectDirs::from("", "", "RustAmp")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".rustamp"));
        Paths { config_dir }
    }

    pub fn config(&self) -> PathBuf {
        self.config_dir.join("config.json")
    }

    pub fn library(&self) -> PathBuf {
        self.config_dir.join("library.json")
    }

    /// The playlist restored on startup.
    pub fn session_playlist(&self) -> PathBuf {
        self.config_dir.join("session.m3u8")
    }

    /// Where saved playlists live by default.
    pub fn playlists_dir(&self) -> PathBuf {
        self.config_dir.join("playlists")
    }

    pub fn skins_dir(&self) -> PathBuf {
        self.config_dir.join("skins")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustamp-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn defaults_place_the_windows_in_a_stack() {
        let c = Config::default();
        assert!(c.main_window.visible);
        assert!(!c.eq_window.visible, "the equalizer starts closed");
        assert_eq!(c.eq_window.y, c.main_window.y + 116, "stacked under main");
        assert_eq!(c.playlist_window.width, 275);
        assert_eq!(c.playlist_window.height, 232);
    }

    #[test]
    fn a_missing_config_file_gives_the_defaults() {
        let path = temp_file("does-not-exist.json");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Config::load(&path), Config::default());
    }

    #[test]
    fn a_corrupt_config_file_gives_the_defaults_rather_than_failing() {
        let path = temp_file("corrupt.json");
        std::fs::write(&path, b"{ not json at all").unwrap();
        assert_eq!(Config::load(&path), Config::default());
    }

    #[test]
    // One assignment per field keeps "every field" checkable at a glance.
    #[allow(clippy::field_reassign_with_default)]
    fn saving_and_loading_round_trips_every_field() {
        let path = temp_file("roundtrip.json");
        let mut config = Config::default();
        config.main_window = WindowPlacement {
            x: 42,
            y: 84,
            visible: true,
            shaded: true,
        };
        config.playlist_window.width = 375;
        config.playlist_window.height = 290;
        config.volume = 0.42;
        config.balance = -30;
        config.shuffle = true;
        config.repeat = RepeatSetting::All;
        config.vis = VisSetting::Oscilloscope;
        config.show_remaining = true;
        config.double_size = true;
        config.crossfade_secs = 3;
        config.vis_window = Some(VisPlacement {
            x: 50,
            y: 60,
            width: 1280,
            height: 720,
        });
        config.vis_preset = Some("Nebula".into());
        config.tray_enabled = false;
        config.media_keys = false;
        config.minimize_to_tray = true;
        config.skin = Some(PathBuf::from("/skins/mine.wsz"));
        config.output_device = Some("wasapi:speakers".into());
        config.midi_soundfont = Some(PathBuf::from("/sf/gm.sf2"));
        config.media_folders = vec![PathBuf::from("/music")];
        config.eq = EqConfig {
            enabled: true,
            auto: true,
            preamp_db: 3.0,
            bands_db: vec![1.0, -2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 6.0],
        };

        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), config);
    }

    #[test]
    fn the_tray_is_on_by_default_but_does_not_hijack_minimise() {
        let c = Config::default();
        assert!(c.tray_enabled, "a tray icon is the expected default");
        assert!(
            !c.minimize_to_tray,
            "minimise should go to the taskbar until the user asks otherwise"
        );
    }

    #[test]
    fn the_collections_folder_can_be_set_by_hand_and_is_optional() {
        // The key is what makes collections shared rather than tucked away
        // in the config directory, and it can be written straight into the
        // file. A name that did not match the field would be swallowed by
        // `serde(default)` and silently do nothing.
        let path = temp_file("collections.json");
        std::fs::write(
            &path,
            br#"{"volume": 0.5, "collections_dir": "C:\\Music\\Playlists"}"#,
        )
        .unwrap();
        let c = Config::load(&path);
        assert_eq!(
            c.collections_dir,
            Some(PathBuf::from(r"C:\Music\Playlists"))
        );
        assert_eq!(c.collect_into, None);

        // And a file from before either key still loads.
        let older = temp_file("pre-collections.json");
        std::fs::write(&older, br#"{"volume": 0.5}"#).unwrap();
        assert_eq!(Config::load(&older).collections_dir, None);
    }

    #[test]
    fn a_config_written_before_the_tray_existed_still_gets_one() {
        // Older files have no tray keys at all; the default must be "on"
        // rather than serde's bool default of false.
        let path = temp_file("pre-tray.json");
        std::fs::write(&path, br#"{"volume": 0.5}"#).unwrap();
        let c = Config::load(&path);
        assert!(c.tray_enabled);
        assert!(!c.minimize_to_tray);
        assert!(c.media_keys, "media keys are on unless switched off");
    }

    #[test]
    fn windows_start_at_their_original_size() {
        assert!(!Config::default().double_size);
        // A file from before Double Size existed has no key for it.
        let path = temp_file("pre-double.json");
        std::fs::write(&path, br#"{"volume": 0.5}"#).unwrap();
        assert!(!Config::load(&path).double_size);
    }

    #[test]
    fn the_visualiser_defaults_to_the_classic_analyser() {
        let c = Config::default();
        assert_eq!(c.vis, VisSetting::Spectrum);
        assert_eq!(c.vis_style(), VisStyle::classic());
    }

    #[test]
    fn clicking_the_display_cycles_every_mode_and_returns_to_the_start() {
        let mut mode = VisSetting::Spectrum;
        let mut seen = vec![mode];
        for _ in 0..3 {
            mode = mode.next();
            seen.push(mode);
        }
        assert_eq!(
            seen,
            vec![
                VisSetting::Spectrum,
                VisSetting::Oscilloscope,
                VisSetting::VuMeter,
                VisSetting::Off,
            ]
        );
        assert_eq!(mode.next(), VisSetting::Spectrum);
    }

    #[test]
    fn visualiser_settings_convert_to_renderer_types() {
        let c = Config {
            vis: VisSetting::VuMeter,
            vis_bars: BarSetting::Thin,
            vis_palette: PaletteSetting::Fire,
            vis_scope: ScopeSetting::Solid,
            vis_peaks: false,
            ..Default::default()
        };

        assert_eq!(VisKind::from(c.vis), VisKind::VuMeter);
        let style = c.vis_style();
        assert_eq!(style.bars, BarStyle::Thin);
        assert_eq!(style.palette, SpectrumPalette::Fire);
        assert_eq!(style.scope, ScopeStyle::Solid);
        assert!(!style.peaks);
    }

    #[test]
    fn visualiser_settings_round_trip_through_the_file() {
        let path = temp_file("vis.json");
        let config = Config {
            vis: VisSetting::Oscilloscope,
            vis_bars: BarSetting::Thin,
            vis_palette: PaletteSetting::Lines,
            vis_scope: ScopeSetting::Dot,
            vis_peaks: false,
            ..Default::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), config);
    }

    #[test]
    fn a_config_written_before_the_new_modes_existed_still_loads() {
        let path = temp_file("old-vis.json");
        std::fs::write(&path, br#"{"vis": "oscilloscope"}"#).unwrap();
        let c = Config::load(&path);
        assert_eq!(c.vis, VisSetting::Oscilloscope);
        assert_eq!(c.vis_style(), VisStyle::classic(), "styles take defaults");
    }

    #[test]
    fn a_partial_config_fills_in_the_missing_fields() {
        let path = temp_file("partial.json");
        std::fs::write(&path, br#"{"volume": 0.5, "shuffle": true}"#).unwrap();
        let c = Config::load(&path);
        assert_eq!(c.volume, 0.5);
        assert!(c.shuffle);
        assert_eq!(c.balance, 0, "unspecified fields take their default");
        assert_eq!(c.playlist_window.width, 275);
        assert_eq!(c.eq.bands_db.len(), 10);
    }

    #[test]
    fn out_of_range_values_are_clamped_on_load() {
        let path = temp_file("silly.json");
        std::fs::write(
            &path,
            br#"{"volume": 99.0, "balance": -500,
                 "eq": {"preamp_db": 40.0, "bands_db": [99.0]},
                 "playlist_window": {"x":0,"y":0,"width": 7, "height": 7}}"#,
        )
        .unwrap();
        let c = Config::load(&path);
        assert_eq!(c.volume, 1.0);
        assert_eq!(c.balance, -100);
        assert_eq!(c.crossfade_secs, 0, "absent means off");
        assert_eq!(c.eq.preamp_db, 12.0);
        assert_eq!(c.eq.bands_db.len(), 10, "short band lists are padded");
        assert_eq!(c.eq.bands_db[0], 12.0);
        assert_eq!(c.playlist_window.width, 275, "below the minimum size");
    }

    #[test]
    fn equalizer_config_converts_to_engine_settings() {
        let config = EqConfig {
            enabled: true,
            auto: false,
            preamp_db: 6.0,
            bands_db: vec![1.0, 2.0],
        };
        let settings = config.to_settings();
        assert!(settings.enabled);
        assert_eq!(settings.preamp_db, 6.0);
        assert_eq!(settings.bands_db[0], 1.0);
        assert_eq!(settings.bands_db[1], 2.0);
        assert_eq!(settings.bands_db[9], 0.0, "missing bands default to flat");
    }

    #[test]
    fn equalizer_settings_round_trip_back_to_config() {
        let settings = EqSettings {
            enabled: true,
            preamp_db: -3.0,
            bands_db: [1.0, 2.0, 3.0, 4.0, 5.0, -1.0, -2.0, -3.0, -4.0, -5.0],
        };
        let config = EqConfig::from_settings(&settings, true);
        assert!(config.auto);
        assert_eq!(config.to_settings(), settings);
    }

    #[test]
    fn repeat_settings_map_to_the_queue_modes() {
        for (setting, mode) in [
            (RepeatSetting::Off, RepeatMode::Off),
            (RepeatSetting::All, RepeatMode::All),
            (RepeatSetting::One, RepeatMode::One),
        ] {
            assert_eq!(RepeatMode::from(setting), mode);
            assert_eq!(RepeatSetting::from(mode), setting);
        }
    }

    #[test]
    fn saving_does_not_leave_a_temporary_file_behind() {
        let path = temp_file("atomic.json");
        Config::default().save(&path).unwrap();
        assert!(path.exists());
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn every_path_lives_under_the_config_directory() {
        let paths = Paths::discover();
        for p in [
            paths.config(),
            paths.library(),
            paths.session_playlist(),
            paths.playlists_dir(),
            paths.skins_dir(),
        ] {
            assert!(
                p.starts_with(&paths.config_dir),
                "{p:?} escaped the config dir"
            );
        }
    }
}
