//! Plain-data descriptions of what each window should show.
//!
//! Rendering is a pure function of these, which keeps the drawing code
//! testable without an audio device, a window, or a running player.

use std::time::Duration;

/// Playback state as far as the UI is concerned.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Transport {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Which visualisation the main window is drawing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum VisKind {
    #[default]
    Spectrum,
    Oscilloscope,
    /// Stereo level meters with peak hold.
    VuMeter,
    Off,
}

/// How wide the analyser's bars are.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum BarStyle {
    /// 19 bars of three pixels — the classic look.
    #[default]
    Wide,
    /// 38 bars of one pixel.
    Thin,
}

impl BarStyle {
    /// How many bars fit across a display `width` pixels wide.
    pub fn bar_count(self, width: u32) -> usize {
        (width / self.pitch()).max(1) as usize
    }

    /// Distance from one bar's left edge to the next, including the gap.
    pub fn pitch(self) -> u32 {
        match self {
            BarStyle::Wide => 4,
            BarStyle::Thin => 2,
        }
    }

    /// Width of the drawn bar, leaving a one-pixel gap.
    pub fn width(self) -> u32 {
        self.pitch() - 1
    }
}

/// How the analyser's bars are coloured.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum SpectrumPalette {
    /// Colour by height up the display, so tall bars reach the hot colours.
    #[default]
    Normal,
    /// Colour by height up each bar, so every bar runs the full ramp.
    Fire,
    /// One flat colour per bar, chosen by how tall it is.
    Lines,
}

/// How the oscilloscope draws its trace.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum ScopeStyle {
    /// One pixel per column.
    Dot,
    /// Columns joined, so steep slopes stay continuous.
    #[default]
    Line,
    /// Filled from the centre line to the sample.
    Solid,
}

/// The visualiser's appearance options.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct VisStyle {
    pub bars: BarStyle,
    pub palette: SpectrumPalette,
    pub scope: ScopeStyle,
    /// Draw the falling peak markers above each bar.
    pub peaks: bool,
}

impl VisStyle {
    /// The default: wide bars, normal colours, peak markers on.
    pub fn classic() -> VisStyle {
        VisStyle {
            bars: BarStyle::Wide,
            palette: SpectrumPalette::Normal,
            scope: ScopeStyle::Line,
            peaks: true,
        }
    }
}

/// Bars in the spectrum analyser at the classic width.
pub const BARS: usize = 19;

/// One frame of visualiser data, already normalised to 0.0..=1.0.
#[derive(Clone, Debug, Default)]
pub struct VisFrame {
    pub kind: VisKind,
    pub style: VisStyle,
    /// Bar heights, one per band.
    pub bars: Vec<f32>,
    /// Peak markers, aligned with `bars`.
    pub peaks: Vec<f32>,
    /// Waveform for the oscilloscope, any length; it is resampled to fit.
    pub wave: Vec<f32>,
    /// Channel levels and their peak-hold markers, for the VU meter.
    pub level_left: f32,
    pub level_right: f32,
    pub peak_left: f32,
    pub peak_right: f32,
}

/// Every clickable region, used both for hit testing and to know which
/// control is currently held down so it can be drawn depressed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Widget {
    // Title bar
    Options,
    Minimize,
    Shade,
    Close,
    TitleBar,
    // Transport
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    Eject,
    // Toggles
    Shuffle,
    Repeat,
    EqButton,
    PlaylistButton,
    // Sliders
    Position,
    Volume,
    Balance,
    // Displays
    Time,
    Visualizer,
    Marquee,
    /// The strip of letters left of the display; the gaps between them.
    ClutterBar,
    /// Clutterbar O: the options menu.
    ClutterOptions,
    /// Clutterbar A: always on top.
    ClutterAlwaysOnTop,
    /// Clutterbar I: file info, which RustAmp does not have.
    ClutterInfo,
    /// Clutterbar D: double size.
    ClutterDoubleSize,
    /// Clutterbar V: the visualization menu.
    ClutterVis,
    About,
    // Equalizer window
    EqClose,
    EqShade,
    EqOn,
    EqAuto,
    EqPresets,
    EqPreamp,
    EqBand(usize),
    // Playlist window
    PlClose,
    PlShade,
    PlTitleBar,
    PlList,
    PlScrollbar,
    PlAdd,
    PlRemove,
    PlSelect,
    PlMisc,
    PlList2,
    PlResize,
    PlMiniTransport(usize),
}

/// What the main window should draw.
#[derive(Clone, Debug)]
pub struct MainView {
    /// Focused windows draw the highlighted title bar.
    pub active: bool,
    pub shaded: bool,
    pub transport: Transport,
    pub position: Duration,
    pub duration: Option<Duration>,
    /// Show time counting down instead of up.
    pub show_remaining: bool,
    /// The scrolling display line, already including any track number.
    pub title: String,
    /// How many characters the marquee has scrolled by.
    pub marquee_offset: usize,
    pub kbps: Option<u32>,
    pub khz: Option<u32>,
    pub stereo: bool,
    /// 0.0 ..= 1.0
    pub volume: f32,
    /// -100 ..= 100
    pub balance: i32,
    pub shuffle: bool,
    pub repeat: bool,
    pub eq_open: bool,
    pub playlist_open: bool,
    pub vis: VisFrame,
    /// The control currently held down, drawn depressed.
    pub pressed: Option<Widget>,
    /// Options the clutterbar shows as lit: A and D.
    pub always_on_top: bool,
    pub double_size: bool,
    /// Whether to draw the minimise and windowshade buttons.
    ///
    /// They are what a desktop window needs and a phone has no use for: there
    /// is nothing to minimise to and nothing to roll the window up against.
    /// Off, they are painted out of the title bar rather than merely left
    /// unblitted, because the bar artwork draws them too.
    pub window_buttons: bool,
}

impl Default for MainView {
    fn default() -> Self {
        MainView {
            active: true,
            shaded: false,
            transport: Transport::Stopped,
            position: Duration::ZERO,
            duration: None,
            show_remaining: false,
            title: String::new(),
            marquee_offset: 0,
            kbps: None,
            khz: None,
            stereo: true,
            volume: 1.0,
            balance: 0,
            shuffle: false,
            repeat: false,
            eq_open: false,
            playlist_open: false,
            vis: VisFrame::default(),
            pressed: None,
            always_on_top: false,
            double_size: false,
            // A desktop window by default; the phone build turns them off.
            window_buttons: true,
        }
    }
}

impl MainView {
    /// The four digits of the time readout, and whether to show a minus sign.
    ///
    /// Winamp shows elapsed time by default and remaining time (with a minus)
    /// when the readout is clicked. Anything past 99:59 wraps rather than
    /// overflowing the four digits.
    pub fn time_digits(&self) -> (bool, [u8; 4]) {
        let secs = if self.show_remaining {
            match self.duration {
                Some(d) => d.saturating_sub(self.position).as_secs(),
                // Without a duration there is nothing to count down from.
                None => self.position.as_secs(),
            }
        } else {
            self.position.as_secs()
        };
        let minus = self.show_remaining && self.duration.is_some();
        let minutes = (secs / 60) % 100;
        let seconds = secs % 60;
        (
            minus,
            [
                (minutes / 10) as u8,
                (minutes % 10) as u8,
                (seconds / 10) as u8,
                (seconds % 10) as u8,
            ],
        )
    }

    /// Progress through the track, 0.0..=1.0. Zero when the length is unknown.
    pub fn progress(&self) -> f32 {
        match self.duration {
            Some(d) if d.as_secs_f32() > 0.0 => {
                (self.position.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    /// The slice of the title to draw, scrolled by `marquee_offset`.
    ///
    /// Titles that fit are shown as-is; longer ones scroll with a separator
    /// and wrap around, the way the original does.
    pub fn marquee_text(&self, capacity: usize) -> String {
        if capacity == 0 {
            return String::new();
        }
        let chars: Vec<char> = self.title.chars().collect();
        if chars.len() <= capacity {
            return self.title.clone();
        }
        let loop_text: Vec<char> = self.title.chars().chain(" *** ".chars()).collect();
        let start = self.marquee_offset % loop_text.len();
        loop_text
            .iter()
            .cycle()
            .skip(start)
            .take(capacity)
            .collect()
    }

    /// True when the title is too long to fit and should scroll.
    pub fn marquee_scrolls(&self, capacity: usize) -> bool {
        self.title.chars().count() > capacity
    }
}

/// What the equalizer window should draw.
#[derive(Clone, Debug)]
pub struct EqView {
    pub active: bool,
    pub shaded: bool,
    pub enabled: bool,
    pub auto: bool,
    /// -12.0 ..= 12.0
    pub preamp_db: f32,
    /// -12.0 ..= 12.0 for each of the ten bands.
    pub bands_db: [f32; 10],
    pub pressed: Option<Widget>,
}

impl Default for EqView {
    fn default() -> Self {
        EqView {
            active: true,
            shaded: false,
            enabled: false,
            auto: false,
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            pressed: None,
        }
    }
}

/// One row of the playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistRow {
    pub title: String,
    pub duration: String,
    pub selected: bool,
    pub playing: bool,
}

/// What the playlist window should draw.
#[derive(Clone, Debug)]
pub struct PlaylistView {
    pub active: bool,
    pub shaded: bool,
    pub name: String,
    pub rows: Vec<PlaylistRow>,
    /// Index of the first visible row.
    pub scroll: usize,
    pub total_time: String,
    /// The open drop-up menu, if any.
    pub open_menu: Option<Widget>,
    pub pressed: Option<Widget>,
    pub vis: VisFrame,
    /// Whether to draw Select, Misc and List.
    ///
    /// Their drop-ups are desktop things - invert selection, sort, save a
    /// playlist - so the phone paints them out and keeps Add and Rem.
    pub menu_buttons: bool,
}

impl Default for PlaylistView {
    fn default() -> Self {
        PlaylistView {
            active: false,
            shaded: false,
            name: String::new(),
            rows: Vec::new(),
            scroll: 0,
            total_time: String::new(),
            open_menu: None,
            pressed: None,
            vis: VisFrame::default(),
            // A desktop window by default; the phone build turns them off.
            menu_buttons: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(position: u64, duration: Option<u64>) -> MainView {
        MainView {
            position: Duration::from_secs(position),
            duration: duration.map(Duration::from_secs),
            ..Default::default()
        }
    }

    #[test]
    fn elapsed_time_splits_into_four_digits() {
        let (minus, digits) = view(125, Some(300)).time_digits();
        assert!(!minus);
        assert_eq!(digits, [0, 2, 0, 5], "2:05");
    }

    #[test]
    fn remaining_time_counts_down_and_shows_a_minus() {
        let mut v = view(125, Some(300));
        v.show_remaining = true;
        let (minus, digits) = v.time_digits();
        assert!(minus);
        assert_eq!(digits, [0, 2, 5, 5], "2:55 remaining");
    }

    #[test]
    fn remaining_time_without_a_duration_falls_back_to_elapsed() {
        let mut v = view(65, None);
        v.show_remaining = true;
        let (minus, digits) = v.time_digits();
        assert!(!minus, "nothing to count down from, so no minus sign");
        assert_eq!(digits, [0, 1, 0, 5]);
    }

    #[test]
    fn times_past_an_hour_keep_counting_in_minutes() {
        let (_, digits) = view(3_725, Some(4_000)).time_digits();
        assert_eq!(digits, [6, 2, 0, 5], "62:05");
    }

    #[test]
    fn times_past_the_four_digit_display_wrap_rather_than_overflow() {
        let (_, digits) = view(100 * 60 + 7, Some(999_999)).time_digits();
        assert_eq!(digits, [0, 0, 0, 7], "100:07 wraps to 00:07");
    }

    #[test]
    fn progress_is_the_fraction_of_the_track_played() {
        assert!((view(150, Some(300)).progress() - 0.5).abs() < 1e-6);
        assert_eq!(view(0, Some(300)).progress(), 0.0);
        assert_eq!(view(400, Some(300)).progress(), 1.0, "clamped past the end");
    }

    #[test]
    fn progress_is_zero_when_the_length_is_unknown() {
        assert_eq!(view(150, None).progress(), 0.0);
        assert_eq!(view(150, Some(0)).progress(), 0.0);
    }

    #[test]
    fn a_short_title_is_shown_as_is_and_does_not_scroll() {
        let v = MainView {
            title: "Air - Sexy Boy".into(),
            ..Default::default()
        };
        assert_eq!(v.marquee_text(30), "Air - Sexy Boy");
        assert!(!v.marquee_scrolls(30));
    }

    #[test]
    fn a_long_title_is_truncated_to_the_display_width() {
        let v = MainView {
            title: "1. Diablo Swing Orchestra - Heroines From The Deep".into(),
            ..Default::default()
        };
        assert!(v.marquee_scrolls(30));
        assert_eq!(v.marquee_text(30).chars().count(), 30);
    }

    #[test]
    fn the_marquee_advances_by_one_character_per_step() {
        let mut v = MainView {
            title: "abcdefghijklmnopqrstuvwxyz0123456789".into(),
            ..Default::default()
        };
        let first = v.marquee_text(10);
        v.marquee_offset = 1;
        let second = v.marquee_text(10);
        assert_ne!(first, second);
        assert_eq!(second.chars().next(), first.chars().nth(1));
    }

    #[test]
    fn the_marquee_wraps_around_forever() {
        let mut v = MainView {
            title: "abcdefghijklmnopqrstuvwxyz0123456789".into(),
            ..Default::default()
        };
        // Far past the end of the string; must not panic or come back empty.
        v.marquee_offset = 100_000;
        assert_eq!(v.marquee_text(10).chars().count(), 10);
    }

    #[test]
    fn a_zero_width_marquee_draws_nothing() {
        let v = MainView {
            title: "anything".into(),
            ..Default::default()
        };
        assert_eq!(v.marquee_text(0), "");
    }
}
