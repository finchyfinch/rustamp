//! Hit testing: turning a click position into the widget under it.
//!
//! Order matters. Controls are tested before the areas they sit on, so that
//! clicking the close button does not register as a title-bar drag.

use crate::layout::{self, PlaylistLayout};
use crate::view::Widget;

/// What was clicked in the main window.
pub fn main_window(x: i32, y: i32, shaded: bool) -> Option<Widget> {
    use layout::main as L;
    if shaded {
        for (rect, widget) in [
            (L::BTN_OPTIONS, Widget::Options),
            (L::BTN_MINIMIZE, Widget::Minimize),
            (L::BTN_SHADE, Widget::Shade),
            (L::BTN_CLOSE, Widget::Close),
            (L::SHADE_BTN_PREV, Widget::Previous),
            (L::SHADE_BTN_PLAY, Widget::Play),
            (L::SHADE_BTN_PAUSE, Widget::Pause),
            (L::SHADE_BTN_STOP, Widget::Stop),
            (L::SHADE_BTN_NEXT, Widget::Next),
            (L::SHADE_BTN_EJECT, Widget::Eject),
            (L::SHADE_POSITION, Widget::Position),
        ] {
            if rect.contains(x, y) {
                return Some(widget);
            }
        }
        // Anywhere else on the shaded bar drags the window.
        return (y < layout::SHADE_H as i32).then_some(Widget::TitleBar);
    }

    for (rect, widget) in [
        (L::BTN_OPTIONS, Widget::Options),
        (L::BTN_MINIMIZE, Widget::Minimize),
        (L::BTN_SHADE, Widget::Shade),
        (L::BTN_CLOSE, Widget::Close),
        (L::BTN_PREV, Widget::Previous),
        (L::BTN_PLAY, Widget::Play),
        (L::BTN_PAUSE, Widget::Pause),
        (L::BTN_STOP, Widget::Stop),
        (L::BTN_NEXT, Widget::Next),
        (L::BTN_EJECT, Widget::Eject),
        (L::BTN_SHUFFLE, Widget::Shuffle),
        (L::BTN_REPEAT, Widget::Repeat),
        (L::BTN_EQ, Widget::EqButton),
        (L::BTN_PL, Widget::PlaylistButton),
        (L::VOLUME, Widget::Volume),
        (L::BALANCE, Widget::Balance),
        (L::POSITION, Widget::Position),
        (L::TIME, Widget::Time),
        (L::VISUALIZER, Widget::Visualizer),
        (L::MARQUEE, Widget::Marquee),
        (L::CLUTTER_O, Widget::ClutterOptions),
        (L::CLUTTER_A, Widget::ClutterAlwaysOnTop),
        (L::CLUTTER_I, Widget::ClutterInfo),
        (L::CLUTTER_D, Widget::ClutterDoubleSize),
        (L::CLUTTER_V, Widget::ClutterVis),
        (L::CLUTTER_BAR, Widget::ClutterBar),
        (L::ABOUT, Widget::About),
    ] {
        if rect.contains(x, y) {
            return Some(widget);
        }
    }
    // The title bar drags the window, but only where no button sits.
    L::TITLE_BAR.contains(x, y).then_some(Widget::TitleBar)
}

/// What was clicked in the equalizer window.
pub fn eq_window(x: i32, y: i32, shaded: bool) -> Option<Widget> {
    use layout::eq as L;
    for (rect, widget) in [
        (L::BTN_CLOSE, Widget::EqClose),
        (L::BTN_SHADE, Widget::EqShade),
    ] {
        if rect.contains(x, y) {
            return Some(widget);
        }
    }
    if shaded {
        return (y < layout::SHADE_H as i32).then_some(Widget::TitleBar);
    }
    for (rect, widget) in [
        (L::BTN_ON, Widget::EqOn),
        (L::BTN_AUTO, Widget::EqAuto),
        (L::BTN_PRESETS, Widget::EqPresets),
        (L::PREAMP, Widget::EqPreamp),
    ] {
        if rect.contains(x, y) {
            return Some(widget);
        }
    }
    for i in 0..10 {
        if L::band(i).contains(x, y) {
            return Some(Widget::EqBand(i));
        }
    }
    L::TITLE_BAR.contains(x, y).then_some(Widget::TitleBar)
}

/// What was clicked in the playlist window.
pub fn playlist_window(layout: PlaylistLayout, x: i32, y: i32, shaded: bool) -> Option<Widget> {
    if layout.btn_close().contains(x, y) {
        return Some(Widget::PlClose);
    }
    if layout.btn_shade().contains(x, y) {
        return Some(Widget::PlShade);
    }
    if shaded {
        return (y < layout::SHADE_H as i32).then_some(Widget::PlTitleBar);
    }
    // The resize grip overlaps the bottom bar, so it is tested first.
    if layout.resize_grip().contains(x, y) {
        return Some(Widget::PlResize);
    }
    for (rect, widget) in [
        (layout.btn_add(), Widget::PlAdd),
        (layout.btn_remove(), Widget::PlRemove),
        (layout.btn_select(), Widget::PlSelect),
        (layout.btn_misc(), Widget::PlMisc),
        (layout.btn_list(), Widget::PlList2),
    ] {
        if rect.contains(x, y) {
            return Some(widget);
        }
    }
    for i in 0..5 {
        if layout.mini_transport(i).contains(x, y) {
            return Some(Widget::PlMiniTransport(i));
        }
    }
    if layout.scrollbar().contains(x, y) {
        return Some(Widget::PlScrollbar);
    }
    if layout.list().contains(x, y) {
        return Some(Widget::PlList);
    }
    layout
        .title_bar()
        .contains(x, y)
        .then_some(Widget::PlTitleBar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::main as L;

    /// The centre of a rectangle, which is what a user would aim at.
    fn centre(r: crate::canvas::Rect) -> (i32, i32) {
        (r.x + r.w as i32 / 2, r.y + r.h as i32 / 2)
    }

    #[test]
    fn every_main_window_button_is_reachable_at_its_centre() {
        for (rect, expected) in [
            (L::BTN_OPTIONS, Widget::Options),
            (L::BTN_MINIMIZE, Widget::Minimize),
            (L::BTN_SHADE, Widget::Shade),
            (L::BTN_CLOSE, Widget::Close),
            (L::BTN_PREV, Widget::Previous),
            (L::BTN_PLAY, Widget::Play),
            (L::BTN_PAUSE, Widget::Pause),
            (L::BTN_STOP, Widget::Stop),
            (L::BTN_NEXT, Widget::Next),
            (L::BTN_EJECT, Widget::Eject),
            (L::BTN_SHUFFLE, Widget::Shuffle),
            (L::BTN_REPEAT, Widget::Repeat),
            (L::BTN_EQ, Widget::EqButton),
            (L::BTN_PL, Widget::PlaylistButton),
            (L::VOLUME, Widget::Volume),
            (L::BALANCE, Widget::Balance),
            (L::POSITION, Widget::Position),
        ] {
            let (x, y) = centre(rect);
            assert_eq!(
                main_window(x, y, false),
                Some(expected),
                "clicking the middle of {rect:?} should hit {expected:?}"
            );
        }
    }

    #[test]
    fn each_clutterbar_letter_is_its_own_button() {
        for (rect, expected) in [
            (L::CLUTTER_O, Widget::ClutterOptions),
            (L::CLUTTER_A, Widget::ClutterAlwaysOnTop),
            (L::CLUTTER_I, Widget::ClutterInfo),
            (L::CLUTTER_D, Widget::ClutterDoubleSize),
            (L::CLUTTER_V, Widget::ClutterVis),
        ] {
            let (x, y) = centre(rect);
            assert_eq!(main_window(x, y, false), Some(expected), "{rect:?}");
        }
        // The strip above the first letter is still the bar itself.
        assert_eq!(
            main_window(L::CLUTTER_BAR.x + 2, L::CLUTTER_BAR.y + 1, false),
            Some(Widget::ClutterBar)
        );
    }

    #[test]
    fn title_bar_buttons_win_over_the_drag_area() {
        let (x, y) = centre(L::BTN_CLOSE);
        assert_eq!(main_window(x, y, false), Some(Widget::Close));
        // A gap in the title bar drags instead.
        assert_eq!(main_window(120, 6, false), Some(Widget::TitleBar));
    }

    #[test]
    fn clicking_outside_the_window_hits_nothing() {
        assert_eq!(main_window(-5, -5, false), None);
        assert_eq!(main_window(500, 500, false), None);
    }

    #[test]
    fn empty_areas_of_the_main_window_hit_nothing() {
        // The strip under the transport row is bare background.
        assert_eq!(main_window(5, 110, false), None);
    }

    #[test]
    fn shaded_mode_exposes_the_compact_transport_row() {
        assert_eq!(
            main_window(centre(L::SHADE_BTN_PLAY).0, 6, true),
            Some(Widget::Play)
        );
        assert_eq!(
            main_window(centre(L::SHADE_BTN_EJECT).0, 6, true),
            Some(Widget::Eject)
        );
        // The full-size transport row is not reachable while shaded.
        assert_ne!(main_window(45, 95, true), Some(Widget::Play));
    }

    #[test]
    fn shaded_mode_still_drags_and_closes() {
        assert_eq!(main_window(100, 6, true), Some(Widget::TitleBar));
        assert_eq!(
            main_window(centre(L::BTN_CLOSE).0, 6, true),
            Some(Widget::Close)
        );
    }

    #[test]
    fn the_equalizer_bands_are_individually_addressable() {
        use crate::layout::eq as E;
        for i in 0..10 {
            let (x, y) = centre(E::band(i));
            assert_eq!(eq_window(x, y, false), Some(Widget::EqBand(i)));
        }
        let (x, y) = centre(E::PREAMP);
        assert_eq!(eq_window(x, y, false), Some(Widget::EqPreamp));
    }

    #[test]
    fn equalizer_buttons_are_reachable() {
        use crate::layout::eq as E;
        for (rect, expected) in [
            (E::BTN_CLOSE, Widget::EqClose),
            (E::BTN_SHADE, Widget::EqShade),
            (E::BTN_ON, Widget::EqOn),
            (E::BTN_AUTO, Widget::EqAuto),
            (E::BTN_PRESETS, Widget::EqPresets),
        ] {
            let (x, y) = centre(rect);
            assert_eq!(eq_window(x, y, false), Some(expected), "{rect:?}");
        }
    }

    #[test]
    fn a_shaded_equalizer_only_offers_its_title_bar_controls() {
        use crate::layout::eq as E;
        assert_eq!(
            eq_window(centre(E::BTN_CLOSE).0, 6, true),
            Some(Widget::EqClose)
        );
        assert_eq!(eq_window(100, 6, true), Some(Widget::TitleBar));
        // Bands are not reachable while shaded.
        assert_eq!(eq_window(centre(E::band(3)).0, 50, true), None);
    }

    #[test]
    fn playlist_controls_are_reachable_at_the_default_size() {
        let l = PlaylistLayout::default();
        for (rect, expected) in [
            (l.btn_close(), Widget::PlClose),
            (l.btn_shade(), Widget::PlShade),
            (l.btn_add(), Widget::PlAdd),
            (l.btn_remove(), Widget::PlRemove),
            (l.btn_select(), Widget::PlSelect),
            (l.btn_misc(), Widget::PlMisc),
        ] {
            let (x, y) = centre(rect);
            assert_eq!(playlist_window(l, x, y, false), Some(expected), "{rect:?}");
        }
    }

    #[test]
    fn clicking_the_playlist_body_selects_a_row() {
        let l = PlaylistLayout::default();
        assert_eq!(playlist_window(l, 100, 60, false), Some(Widget::PlList));
        assert_eq!(l.row_at(100, 60, 0), Some(3));
    }

    #[test]
    fn the_resize_grip_wins_over_the_bottom_bar() {
        let l = PlaylistLayout::default();
        let (x, y) = centre(l.resize_grip());
        assert_eq!(playlist_window(l, x, y, false), Some(Widget::PlResize));
    }

    #[test]
    fn playlist_hit_testing_follows_the_window_size() {
        let wide = PlaylistLayout::snap(275 + 3 * 25, 232 + 2 * 29);
        let (x, y) = centre(wide.btn_list());
        assert_eq!(playlist_window(wide, x, y, false), Some(Widget::PlList2));
        // A point that was the bottom bar at the default size is now the list.
        assert_eq!(playlist_window(wide, 100, 200, false), Some(Widget::PlList));
    }

    #[test]
    fn a_shaded_playlist_only_offers_its_title_bar() {
        let l = PlaylistLayout::default();
        assert_eq!(playlist_window(l, 100, 6, true), Some(Widget::PlTitleBar));
        assert_eq!(
            playlist_window(l, centre(l.btn_close()).0, 6, true),
            Some(Widget::PlClose)
        );
        assert_eq!(playlist_window(l, 100, 100, true), None);
    }

    #[test]
    fn the_scrollbar_is_distinct_from_the_list() {
        let l = PlaylistLayout::default();
        let (x, y) = centre(l.scrollbar());
        assert_eq!(playlist_window(l, x, y, false), Some(Widget::PlScrollbar));
        assert_eq!(playlist_window(l, x - 20, y, false), Some(Widget::PlList));
    }
}
