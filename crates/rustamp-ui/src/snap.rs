//! Window snapping.
//!
//! Winamp's windows cling to each other and to the screen edges when dragged
//! close, which is how the main / equalizer / playlist stack stays glued
//! together. This computes the snapped position for a window being dragged.

use crate::canvas::Rect;
use crate::layout::SNAP_DISTANCE;

/// Snap `moving` against `others` and, if given, the screen work area.
///
/// Returns the position to place the window at. Only the position changes;
/// the size is never adjusted.
pub fn snap(moving: Rect, others: &[Rect], screen: Option<Rect>, distance: i32) -> (i32, i32) {
    let mut x = moving.x;
    let mut y = moving.y;
    let mut best_dx = distance + 1;
    let mut best_dy = distance + 1;

    let mut consider_x = |candidate: i32, overlaps: bool| {
        if !overlaps {
            return;
        }
        let delta = (candidate - moving.x).abs();
        if delta <= distance && delta < best_dx {
            best_dx = delta;
            x = candidate;
        }
    };

    for other in others {
        // Only snap horizontally when the windows overlap vertically, so a
        // window across the screen does not tug at this one.
        let overlaps_v = ranges_overlap(
            moving.y,
            moving.bottom(),
            other.y - distance,
            other.bottom() + distance,
        );
        // Edge to edge, then edge aligned.
        consider_x(other.right(), overlaps_v);
        consider_x(other.x - moving.w as i32, overlaps_v);
        consider_x(other.x, overlaps_v);
        consider_x(other.right() - moving.w as i32, overlaps_v);
    }
    if let Some(screen) = screen {
        consider_x(screen.x, true);
        consider_x(screen.right() - moving.w as i32, true);
    }

    let mut consider_y = |candidate: i32, overlaps: bool| {
        if !overlaps {
            return;
        }
        let delta = (candidate - moving.y).abs();
        if delta <= distance && delta < best_dy {
            best_dy = delta;
            y = candidate;
        }
    };

    for other in others {
        let overlaps_h = ranges_overlap(
            moving.x,
            moving.right(),
            other.x - distance,
            other.right() + distance,
        );
        consider_y(other.bottom(), overlaps_h);
        consider_y(other.y - moving.h as i32, overlaps_h);
        consider_y(other.y, overlaps_h);
        consider_y(other.bottom() - moving.h as i32, overlaps_h);
    }
    if let Some(screen) = screen {
        consider_y(screen.y, true);
        consider_y(screen.bottom() - moving.h as i32, true);
    }

    (x, y)
}

/// Snap with the default distance.
pub fn snap_default(moving: Rect, others: &[Rect], screen: Option<Rect>) -> (i32, i32) {
    snap(moving, others, screen, SNAP_DISTANCE)
}

fn ranges_overlap(a0: i32, a1: i32, b0: i32, b1: i32) -> bool {
    a0 < b1 && b0 < a1
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Rect = Rect::new(100, 100, 275, 116);

    #[test]
    fn a_window_far_from_everything_is_left_alone() {
        let moving = Rect::new(600, 600, 275, 116);
        assert_eq!(snap_default(moving, &[MAIN], None), (600, 600));
    }

    #[test]
    fn a_window_dragged_under_another_snaps_flush_to_its_bottom() {
        // Four pixels below where it should sit, and slightly off to the side.
        let moving = Rect::new(103, 220, 275, 116);
        let (x, y) = snap_default(moving, &[MAIN], None);
        assert_eq!(y, MAIN.bottom(), "should sit flush under the main window");
        assert_eq!(x, MAIN.x, "and align to its left edge");
    }

    #[test]
    fn a_window_dragged_above_another_snaps_to_its_top() {
        let moving = Rect::new(100, 100 - 116 - 5, 275, 116);
        let (_, y) = snap_default(moving, &[MAIN], None);
        assert_eq!(y, MAIN.y - 116);
    }

    #[test]
    fn a_window_dragged_beside_another_snaps_to_its_right_edge() {
        let moving = Rect::new(MAIN.right() + 4, 100, 275, 116);
        let (x, y) = snap_default(moving, &[MAIN], None);
        assert_eq!(x, MAIN.right());
        assert_eq!(y, MAIN.y);
    }

    #[test]
    fn snapping_is_ignored_when_the_windows_do_not_line_up() {
        // Horizontally within snapping range, but far away vertically.
        let moving = Rect::new(MAIN.right() + 4, 900, 275, 116);
        let (x, _) = snap_default(moving, &[MAIN], None);
        assert_eq!(x, MAIN.right() + 4, "should not have snapped");
    }

    #[test]
    fn the_nearest_edge_wins_when_several_are_in_range() {
        let a = Rect::new(0, 0, 100, 100);
        let b = Rect::new(0, 104, 100, 100);
        // Two pixels below a's bottom, six above b's top.
        let moving = Rect::new(0, 102, 100, 100);
        let (_, y) = snap_default(moving, &[a, b], None);
        assert_eq!(y, a.bottom(), "should have taken the closer edge");
    }

    #[test]
    fn windows_snap_to_the_screen_edges() {
        let screen = Rect::new(0, 0, 1920, 1080);
        let moving = Rect::new(4, 1080 - 116 - 3, 275, 116);
        let (x, y) = snap_default(moving, &[], Some(screen));
        assert_eq!(x, 0, "left edge");
        assert_eq!(y, 1080 - 116, "bottom edge");
    }

    #[test]
    fn a_zero_distance_disables_snapping() {
        let moving = Rect::new(103, 220, 275, 116);
        assert_eq!(snap(moving, &[MAIN], None, 0), (103, 220));
    }

    #[test]
    fn an_exact_position_stays_exactly_where_it_is() {
        let moving = Rect::new(MAIN.x, MAIN.bottom(), 275, 116);
        assert_eq!(snap_default(moving, &[MAIN], None), (MAIN.x, MAIN.bottom()));
    }

    #[test]
    fn a_wider_window_can_align_by_its_right_edge() {
        let narrow = Rect::new(100, 100, 100, 50);
        // A wide window whose right edge is nearly flush with the narrow one's.
        let moving = Rect::new(0, 152, 198, 50);
        let (x, _) = snap_default(moving, &[narrow], None);
        assert_eq!(x, narrow.right() - 198, "right edges should align");
    }

    #[test]
    fn stacking_three_windows_keeps_them_glued() {
        let main = Rect::new(200, 200, 275, 116);
        let eq = Rect::new(203, 313, 275, 116);
        let (eq_x, eq_y) = snap_default(eq, &[main], None);
        assert_eq!((eq_x, eq_y), (200, 316));

        let eq_placed = Rect::new(eq_x, eq_y, 275, 116);
        let playlist = Rect::new(197, 430, 275, 232);
        let (pl_x, pl_y) = snap_default(playlist, &[main, eq_placed], None);
        assert_eq!((pl_x, pl_y), (200, 432), "playlist should join the stack");
    }
}
