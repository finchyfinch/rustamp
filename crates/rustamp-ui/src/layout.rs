//! Where every widget sits, in the original's coordinates.
//!
//! These numbers are Winamp 2.x's own. A classic skin is authored against
//! them, so getting one wrong shows up immediately as a control that does not
//! line up with the artwork under it.

use crate::canvas::Rect;

/// The main and equalizer windows are a fixed 275x116.
pub const WINDOW_W: u32 = 275;
pub const WINDOW_H: u32 = 116;
/// Windowshade mode collapses a window to just its title bar.
pub const SHADE_H: u32 = 14;

/// The playlist's default size, and the steps it resizes in.
pub const PLAYLIST_W: u32 = 275;
pub const PLAYLIST_H: u32 = 232;
pub const PLAYLIST_STEP_W: u32 = 25;
pub const PLAYLIST_STEP_H: u32 = 29;
/// Height of one row in the track list.
pub const PLAYLIST_ROW_H: u32 = 13;

/// Distance within which windows snap to each other's edges, as in Winamp.
pub const SNAP_DISTANCE: i32 = 10;

// ------------------------------------------------------------- main window
pub mod main {
    use super::*;

    pub const TITLE_BAR: Rect = Rect::new(0, 0, WINDOW_W, 14);
    pub const BTN_OPTIONS: Rect = Rect::new(6, 3, 9, 9);
    pub const BTN_MINIMIZE: Rect = Rect::new(244, 3, 9, 9);
    pub const BTN_SHADE: Rect = Rect::new(254, 3, 9, 9);
    pub const BTN_CLOSE: Rect = Rect::new(264, 3, 9, 9);

    pub const CLUTTER_BAR: Rect = Rect::new(10, 22, 8, 43);
    pub const CLUTTER_O: Rect = Rect::new(10, 25, 8, 8);
    pub const CLUTTER_A: Rect = Rect::new(10, 33, 8, 7);
    pub const CLUTTER_I: Rect = Rect::new(10, 40, 8, 7);
    pub const CLUTTER_D: Rect = Rect::new(10, 47, 8, 8);
    pub const CLUTTER_V: Rect = Rect::new(10, 55, 8, 7);

    pub const PLAY_INDICATOR: Rect = Rect::new(26, 28, 9, 9);
    /// Clicking the time readout toggles elapsed/remaining.
    pub const TIME: Rect = Rect::new(36, 26, 62, 13);
    pub const TIME_MINUS: Rect = Rect::new(36, 32, 5, 1);
    /// Left edge of each of the four time digits. 9px glyphs on a 12px pitch,
    /// with a wider gap between minutes and seconds for the colon in the art.
    pub const TIME_DIGIT_X: [i32; 4] = [48, 60, 78, 90];
    pub const TIME_DIGIT_Y: i32 = 26;

    pub const VISUALIZER: Rect = Rect::new(24, 43, 76, 16);
    pub const MARQUEE: Rect = Rect::new(111, 24, 154, 6);
    pub const KBPS: Rect = Rect::new(111, 43, 15, 6);
    pub const KHZ: Rect = Rect::new(156, 43, 10, 6);
    pub const MONO: Rect = Rect::new(212, 41, 27, 12);
    pub const STEREO: Rect = Rect::new(239, 41, 29, 12);

    pub const VOLUME: Rect = Rect::new(107, 57, 68, 13);
    /// The slider's travel is 3px shorter than the well it sits in.
    pub const VOLUME_TRAVEL: i32 = 51;
    pub const VOLUME_THUMB_Y: i32 = 58;
    pub const BALANCE: Rect = Rect::new(177, 57, 38, 13);
    pub const BALANCE_TRAVEL: i32 = 24;
    pub const BALANCE_THUMB_Y: i32 = 58;

    pub const BTN_EQ: Rect = Rect::new(219, 58, 23, 12);
    pub const BTN_PL: Rect = Rect::new(242, 58, 23, 12);

    pub const POSITION: Rect = Rect::new(16, 72, 248, 10);
    pub const POSITION_TRAVEL: i32 = 219; // 248 - 29px thumb

    pub const BTN_PREV: Rect = Rect::new(16, 88, 23, 18);
    pub const BTN_PLAY: Rect = Rect::new(39, 88, 23, 18);
    pub const BTN_PAUSE: Rect = Rect::new(62, 88, 23, 18);
    pub const BTN_STOP: Rect = Rect::new(85, 88, 23, 18);
    pub const BTN_NEXT: Rect = Rect::new(108, 88, 23, 18);
    pub const BTN_EJECT: Rect = Rect::new(136, 89, 22, 16);
    pub const BTN_SHUFFLE: Rect = Rect::new(164, 89, 47, 15);
    pub const BTN_REPEAT: Rect = Rect::new(210, 89, 28, 15);
    pub const ABOUT: Rect = Rect::new(253, 91, 13, 15);

    // Windowshade mode.
    pub const SHADE_BTN_PREV: Rect = Rect::new(169, 2, 7, 10);
    pub const SHADE_BTN_PLAY: Rect = Rect::new(176, 2, 10, 10);
    pub const SHADE_BTN_PAUSE: Rect = Rect::new(186, 2, 9, 10);
    pub const SHADE_BTN_STOP: Rect = Rect::new(195, 2, 9, 10);
    pub const SHADE_BTN_NEXT: Rect = Rect::new(204, 2, 10, 10);
    pub const SHADE_BTN_EJECT: Rect = Rect::new(215, 2, 10, 10);
    pub const SHADE_POSITION: Rect = Rect::new(226, 4, 17, 7);
    pub const SHADE_TIME: Rect = Rect::new(127, 4, 40, 6);
}

// -------------------------------------------------------- equalizer window
pub mod eq {
    use super::*;

    pub const TITLE_BAR: Rect = Rect::new(0, 0, WINDOW_W, 14);
    pub const BTN_CLOSE: Rect = Rect::new(264, 3, 9, 9);
    pub const BTN_SHADE: Rect = Rect::new(254, 3, 9, 9);
    pub const BTN_ON: Rect = Rect::new(14, 18, 26, 12);
    pub const BTN_AUTO: Rect = Rect::new(40, 18, 32, 12);
    pub const BTN_PRESETS: Rect = Rect::new(217, 18, 44, 12);
    pub const GRAPH: Rect = Rect::new(86, 17, 113, 19);

    pub const SLIDER_W: u32 = 14;
    pub const SLIDER_H: u32 = 63;
    pub const SLIDER_Y: i32 = 38;
    /// A thumb is 11px tall, so it travels 52px inside a 63px well.
    pub const SLIDER_TRAVEL: i32 = 52;
    pub const PREAMP_X: i32 = 21;
    pub const BAND_X0: i32 = 78;
    pub const BAND_PITCH: i32 = 18;

    pub const PREAMP: Rect = Rect::new(PREAMP_X, SLIDER_Y, SLIDER_W, SLIDER_H);

    /// The well for band `i` (0..10).
    pub const fn band(i: usize) -> Rect {
        Rect::new(
            BAND_X0 + (i as i32) * BAND_PITCH,
            SLIDER_Y,
            SLIDER_W,
            SLIDER_H,
        )
    }
}

// --------------------------------------------------------- playlist window
/// The playlist resizes, so its rectangles are computed rather than constant.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PlaylistLayout {
    pub width: u32,
    pub height: u32,
}

impl Default for PlaylistLayout {
    fn default() -> Self {
        PlaylistLayout {
            width: PLAYLIST_W,
            height: PLAYLIST_H,
        }
    }
}

impl PlaylistLayout {
    /// Snap an arbitrary size to the grid Winamp resizes on, with the default
    /// size as the minimum.
    pub fn snap(width: u32, height: u32) -> PlaylistLayout {
        let w_steps = ((width as i32 - PLAYLIST_W as i32) as f32 / PLAYLIST_STEP_W as f32)
            .round()
            .max(0.0) as u32;
        let h_steps = ((height as i32 - PLAYLIST_H as i32) as f32 / PLAYLIST_STEP_H as f32)
            .round()
            .max(0.0) as u32;
        PlaylistLayout {
            width: PLAYLIST_W + w_steps * PLAYLIST_STEP_W,
            height: PLAYLIST_H + h_steps * PLAYLIST_STEP_H,
        }
    }

    pub const fn title_bar(&self) -> Rect {
        Rect::new(0, 0, self.width, 20)
    }

    pub const fn btn_close(&self) -> Rect {
        Rect::new(self.width as i32 - 11, 3, 9, 9)
    }

    pub const fn btn_shade(&self) -> Rect {
        Rect::new(self.width as i32 - 21, 3, 9, 9)
    }

    /// The area the track rows are drawn in, inside the frame.
    pub const fn list(&self) -> Rect {
        Rect::new(12, 20, self.width - 12 - 20, self.height - 20 - 38)
    }

    /// How many whole rows fit in the list area.
    pub fn visible_rows(&self) -> usize {
        (self.list().h / PLAYLIST_ROW_H) as usize
    }

    /// The row index at canvas position `y`, if it is inside the list.
    pub fn row_at(&self, x: i32, y: i32, scroll: usize) -> Option<usize> {
        let list = self.list();
        if !list.contains(x, y) {
            return None;
        }
        Some(scroll + ((y - list.y) as u32 / PLAYLIST_ROW_H) as usize)
    }

    pub const fn scrollbar(&self) -> Rect {
        Rect::new(self.width as i32 - 15, 20, 8, self.height - 20 - 38)
    }

    /// The draggable scrollbar handle for the current scroll position.
    pub fn scroll_handle(&self, scroll: usize, total: usize, visible: usize) -> Rect {
        let track = self.scrollbar();
        let travel = track.h.saturating_sub(18) as i32;
        let max_scroll = total.saturating_sub(visible);
        let y = if max_scroll == 0 {
            0
        } else {
            (scroll.min(max_scroll) as i32 * travel) / max_scroll as i32
        };
        Rect::new(track.x, track.y + y, 8, 18)
    }

    pub const fn bottom(&self) -> Rect {
        Rect::new(0, self.height as i32 - 38, self.width, 38)
    }

    pub const fn btn_add(&self) -> Rect {
        Rect::new(14, self.height as i32 - 30, 22, 18)
    }

    pub const fn btn_remove(&self) -> Rect {
        Rect::new(43, self.height as i32 - 30, 22, 18)
    }

    pub const fn btn_select(&self) -> Rect {
        Rect::new(72, self.height as i32 - 30, 22, 18)
    }

    pub const fn btn_misc(&self) -> Rect {
        Rect::new(101, self.height as i32 - 30, 22, 18)
    }

    pub const fn btn_list(&self) -> Rect {
        Rect::new(self.width as i32 - 44, self.height as i32 - 30, 22, 18)
    }

    /// The small visualiser in the bottom bar.
    pub const fn visualizer(&self) -> Rect {
        Rect::new(self.width as i32 - 225, self.height as i32 - 38, 75, 38)
    }

    /// Total running time, drawn in the bottom-right panel.
    pub const fn running_time(&self) -> Rect {
        Rect::new(self.width as i32 - 143, self.height as i32 - 28, 60, 6)
    }

    /// The five miniature transport buttons in the bottom bar.
    pub fn mini_transport(&self, i: usize) -> Rect {
        Rect::new(
            self.width as i32 - 147 + (i as i32) * 10,
            self.height as i32 - 16,
            10,
            10,
        )
    }

    /// The bottom-right corner grip.
    pub const fn resize_grip(&self) -> Rect {
        Rect::new(self.width as i32 - 20, self.height as i32 - 20, 20, 20)
    }
}

/// Map a click on a horizontal slider to a 0.0..=1.0 position.
///
/// `travel` is the distance the thumb's left edge can move, which is the
/// track width minus the thumb width.
pub fn slider_fraction(click_x: i32, track: Rect, travel: i32, thumb_w: u32) -> f32 {
    if travel <= 0 {
        return 0.0;
    }
    // Treat the click as the centre of the thumb.
    let x = click_x - track.x - (thumb_w as i32 / 2);
    (x as f32 / travel as f32).clamp(0.0, 1.0)
}

/// Map a click on a vertical slider to 0.0 (bottom) ..= 1.0 (top).
pub fn vertical_fraction(click_y: i32, track: Rect, travel: i32, thumb_h: u32) -> f32 {
    if travel <= 0 {
        return 0.5;
    }
    let y = click_y - track.y - (thumb_h as i32 / 2);
    1.0 - (y as f32 / travel as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_window_is_the_original_size() {
        assert_eq!((WINDOW_W, WINDOW_H), (275, 116));
        assert_eq!(SHADE_H, 14);
    }

    #[test]
    fn transport_buttons_are_adjacent_and_inside_the_window() {
        let row = [
            main::BTN_PREV,
            main::BTN_PLAY,
            main::BTN_PAUSE,
            main::BTN_STOP,
            main::BTN_NEXT,
        ];
        for pair in row.windows(2) {
            assert_eq!(
                pair[0].right(),
                pair[1].x,
                "transport buttons should sit flush against each other"
            );
        }
        for r in row {
            assert!(r.bottom() <= WINDOW_H as i32, "{r:?} runs off the window");
            assert!(r.right() <= WINDOW_W as i32, "{r:?} runs off the window");
        }
    }

    #[test]
    fn every_main_window_control_is_inside_the_window() {
        for r in [
            main::BTN_OPTIONS,
            main::BTN_MINIMIZE,
            main::BTN_SHADE,
            main::BTN_CLOSE,
            main::CLUTTER_BAR,
            main::VISUALIZER,
            main::MARQUEE,
            main::VOLUME,
            main::BALANCE,
            main::BTN_EQ,
            main::BTN_PL,
            main::POSITION,
            main::BTN_EJECT,
            main::BTN_SHUFFLE,
            main::BTN_REPEAT,
            main::ABOUT,
        ] {
            assert!(r.x >= 0 && r.y >= 0, "{r:?} starts outside the window");
            assert!(
                r.right() <= WINDOW_W as i32 && r.bottom() <= WINDOW_H as i32,
                "{r:?} extends past the window"
            );
        }
    }

    #[test]
    fn title_bar_buttons_do_not_overlap() {
        let buttons = [
            main::BTN_MINIMIZE,
            main::BTN_SHADE,
            main::BTN_CLOSE,
        ];
        for pair in buttons.windows(2) {
            assert!(pair[0].right() <= pair[1].x, "{pair:?} overlap");
        }
    }

    #[test]
    fn the_equalizer_has_ten_evenly_spaced_bands() {
        assert_eq!(eq::band(0).x, 78);
        assert_eq!(eq::band(9).x, 78 + 9 * 18);
        assert!(
            eq::band(9).right() <= WINDOW_W as i32,
            "the last band runs off the window"
        );
        for i in 0..9 {
            assert_eq!(eq::band(i + 1).x - eq::band(i).x, eq::BAND_PITCH);
        }
    }

    #[test]
    fn equalizer_sliders_share_one_baseline() {
        assert_eq!(eq::PREAMP.y, eq::band(0).y);
        assert_eq!(eq::PREAMP.h, eq::SLIDER_H);
        assert_eq!(eq::SLIDER_TRAVEL, eq::SLIDER_H as i32 - 11);
    }

    #[test]
    fn the_playlist_defaults_to_the_original_size() {
        let l = PlaylistLayout::default();
        assert_eq!((l.width, l.height), (275, 232));
    }

    #[test]
    fn playlist_resizing_snaps_to_the_grid() {
        assert_eq!(PlaylistLayout::snap(275, 232), PlaylistLayout::default());
        // Half a step rounds up.
        let l = PlaylistLayout::snap(275 + 13, 232 + 15);
        assert_eq!((l.width, l.height), (300, 261));
        // Below the minimum clamps back to it.
        let small = PlaylistLayout::snap(100, 100);
        assert_eq!((small.width, small.height), (275, 232));
    }

    #[test]
    fn the_playlist_list_area_sits_inside_the_frame() {
        let l = PlaylistLayout::default();
        let list = l.list();
        assert_eq!(list.x, 12, "left frame edge");
        assert_eq!(list.y, 20, "below the title bar");
        assert_eq!(list.right(), 255, "20px right frame edge");
        assert_eq!(list.bottom(), 194, "38px bottom bar");
    }

    #[test]
    fn the_default_playlist_shows_thirteen_rows() {
        assert_eq!(PlaylistLayout::default().visible_rows(), 13);
        // Each vertical step adds exactly enough for two more rows plus change.
        let taller = PlaylistLayout::snap(275, 232 + PLAYLIST_STEP_H);
        assert_eq!(taller.visible_rows(), 15);
    }

    #[test]
    fn clicking_the_list_maps_to_the_right_row() {
        let l = PlaylistLayout::default();
        assert_eq!(l.row_at(50, 20, 0), Some(0));
        assert_eq!(l.row_at(50, 32, 0), Some(0), "still within the first row");
        assert_eq!(l.row_at(50, 33, 0), Some(1));
        assert_eq!(l.row_at(50, 33, 10), Some(11), "scroll offset is applied");
        assert_eq!(l.row_at(5, 33, 0), None, "left frame is not the list");
        assert_eq!(l.row_at(50, 5, 0), None, "title bar is not the list");
    }

    #[test]
    fn the_scroll_handle_spans_the_track_as_the_list_scrolls() {
        let l = PlaylistLayout::default();
        let track = l.scrollbar();
        let top = l.scroll_handle(0, 100, 13);
        assert_eq!(top.y, track.y, "at the top of the track");
        let bottom = l.scroll_handle(87, 100, 13);
        assert_eq!(
            bottom.bottom(),
            track.bottom(),
            "fully scrolled should reach the end of the track"
        );
    }

    #[test]
    fn the_scroll_handle_stays_at_the_top_when_nothing_scrolls() {
        let l = PlaylistLayout::default();
        let handle = l.scroll_handle(0, 5, 13);
        assert_eq!(handle.y, l.scrollbar().y);
    }

    #[test]
    fn playlist_controls_track_the_window_size() {
        let wide = PlaylistLayout::snap(275 + 4 * PLAYLIST_STEP_W, 232);
        assert_eq!(wide.width, 375);
        assert_eq!(wide.btn_close().right(), 375 - 2);
        assert_eq!(wide.btn_add().x, 14, "the left buttons stay put");
        assert!(
            wide.btn_list().right() <= wide.width as i32,
            "the list button ran off the window"
        );
        assert!(wide.resize_grip().right() <= wide.width as i32);
    }

    #[test]
    fn horizontal_slider_maps_clicks_to_a_fraction() {
        let track = main::VOLUME;
        // Clicking at the far left with the thumb centred gives zero.
        assert_eq!(slider_fraction(track.x, track, main::VOLUME_TRAVEL, 14), 0.0);
        // Clicking past the right end clamps to one.
        assert_eq!(
            slider_fraction(track.right(), track, main::VOLUME_TRAVEL, 14),
            1.0
        );
        let mid = slider_fraction(track.x + 7 + 25, track, main::VOLUME_TRAVEL, 14);
        assert!((mid - 0.49).abs() < 0.05, "midpoint mapped to {mid}");
    }

    #[test]
    fn vertical_slider_is_inverted_so_up_is_more() {
        let track = eq::band(0);
        let top = vertical_fraction(track.y, track, eq::SLIDER_TRAVEL, 11);
        let bottom = vertical_fraction(track.bottom(), track, eq::SLIDER_TRAVEL, 11);
        assert_eq!(top, 1.0, "the top of the well is maximum gain");
        assert_eq!(bottom, 0.0, "the bottom is minimum gain");
    }

    #[test]
    fn a_zero_travel_slider_does_not_divide_by_zero() {
        assert_eq!(slider_fraction(5, main::VOLUME, 0, 14), 0.0);
        assert_eq!(vertical_fraction(5, eq::band(0), 0, 11), 0.5);
    }
}
