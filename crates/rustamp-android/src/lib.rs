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
pub mod scan;
pub mod shuffle;
pub mod state;
pub mod tone;

#[cfg(target_os = "android")]
mod platform;
#[cfg(target_os = "android")]
pub mod player;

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

/// Edges of the surface something else is already using: the camera cutout at
/// the top, the navigation bar at the bottom.
///
/// Only the two that matter here. The player is locked to portrait, where the
/// sides are clear, and a skin drawn under a cutout is not a layout problem
/// to solve so much as a row of pixels nobody can see.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Insets {
    pub top: u32,
    pub bottom: u32,
}

impl Insets {
    pub const NONE: Insets = Insets { top: 0, bottom: 0 };
}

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
pub fn stack_for(surface_w: u32, surface_h: u32, insets: Insets) -> Stack {
    // Everything is measured against what is actually ours to draw in. The
    // surface runs edge to edge under the cutout and the navigation bar, and
    // a stack centred in *that* put its title bar behind the camera and its
    // playlist buttons behind the gesture handle.
    let usable_h = surface_h.saturating_sub(insets.top + insets.bottom);

    let by_width = surface_w / WINDOW_W;
    let by_height = usable_h / MIN_STACK_H;
    let scale = by_width.min(by_height).clamp(1, 8);

    // Rows of skin available at this zoom, and what is left for the playlist
    // once the two fixed-height windows have taken theirs.
    let rows = usable_h / scale;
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
        insets.top as i32 + (usable_h as i32 - (logical.1 * scale) as i32) / 2,
    );

    Stack {
        scale,
        playlist,
        logical,
        origin,
    }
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
    /// 0.0 ..= 1.0, as the volume slider shows it.
    pub volume: f32,
    /// -100 ..= 100, left to right.
    pub balance: i32,
    pub shuffle: bool,
    pub repeat: bool,
    pub eq_enabled: bool,
    pub eq_auto: bool,
    /// -12.0 ..= 12.0
    pub eq_preamp_db: f32,
    /// -12.0 ..= 12.0 per band.
    pub eq_bands_db: [f32; 10],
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
            vis: VisFrame {
                kind: VisKind::Spectrum,
                ..Default::default()
            },
            volume: 0.75,
            balance: 0,
            shuffle: false,
            repeat: false,
            eq_enabled: false,
            eq_auto: false,
            eq_preamp_db: 0.0,
            eq_bands_db: [0.0; 10],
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
    VisFrame {
        kind: VisKind::Spectrum,
        bars,
        peaks,
        ..Default::default()
    }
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
        ..Default::default()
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
        volume: now.volume,
        balance: now.balance,
        shuffle: now.shuffle,
        repeat: now.repeat,
        // All three windows are always on screen in the stack, so these are
        // lit permanently rather than toggling anything.
        eq_open: true,
        playlist_open: true,
        // Minimise and windowshade are desktop ideas. On a phone there is
        // nothing to minimise to, and the three windows are one fixed stack.
        window_buttons: false,
        vis: now.vis.clone(),
        ..Default::default()
    };
    let eq_view = EqView {
        enabled: now.eq_enabled,
        auto: now.eq_auto,
        preamp_db: now.eq_preamp_db,
        bands_db: now.eq_bands_db,
        ..Default::default()
    };
    let pl_view = PlaylistView {
        active: true,
        // All five do something now: Add and Rem work the queue, List finds
        // what is playing, and Select and Misc are the collection - choose
        // one, then add the playing track to it.
        menu_buttons: true,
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
/// A touch position in the stack's own pixel space.
///
/// Deliberately unclamped: a slider drag has to keep tracking when the finger
/// wanders off the window, which is how the desktop build behaves too.
/// `div_euclid` rather than `/` so a position above or left of the stack
/// floors instead of truncating toward zero, which would make the first pixel
/// outside read as the first pixel inside.
pub fn logical_point(stack: Stack, touch_x: f64, touch_y: f64) -> (i32, i32) {
    let scale = stack.scale.max(1) as i32;
    (
        (touch_x as i32 - stack.origin.0).div_euclid(scale),
        (touch_y as i32 - stack.origin.1).div_euclid(scale),
    )
}

pub fn target_at(stack: Stack, touch_x: f64, touch_y: f64, scroll: usize) -> Target {
    let (lx, ly) = logical_point(stack, touch_x, touch_y);
    if lx < 0 || ly < 0 || lx >= stack.logical.0 as i32 {
        return Target::None;
    }

    if ly < WINDOW_H as i32 {
        return hit::main_window(lx, ly, false).map_or(Target::None, Target::Main);
    }
    if ly < (WINDOW_H * 2) as i32 {
        return hit::eq_window(lx, ly - WINDOW_H as i32, false).map_or(Target::None, Target::Eq);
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
        let s = stack_for(1080, 2200, Insets::NONE);
        assert_eq!(s.scale, 3, "275*3=825 fits in 1080, 275*4=1100 does not");
        assert_eq!(s.logical.0, WINDOW_W);
        assert!(
            s.logical.1 * s.scale <= 2200,
            "stack {} at {}x must fit 2200 rows",
            s.logical.1,
            s.scale
        );
        assert!(
            s.origin.0 > 0 && s.origin.1 >= 0,
            "centred, not clipped: {:?}",
            s.origin
        );
    }

    #[test]
    fn a_1440p_phone_gets_a_5x_stack() {
        let s = stack_for(1440, 3000, Insets::NONE);
        assert_eq!(s.scale, 5, "275*5=1375 fits in 1440");
    }

    #[test]
    fn the_playlist_takes_the_spare_height_on_the_resize_grid() {
        let s = stack_for(1080, 2200, Insets::NONE);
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
        let s = stack_for(200, 400, Insets::NONE);
        assert_eq!(s.scale, 1, "never below 1x");
    }

    #[test]
    fn the_pixel_6_surface_is_not_clipped() {
        // The AVD this spike was first checked on. Rounding the playlist to
        // the *nearest* 29-row step put 2436 rows on a 2400-row screen here,
        // so the playlist's bottom frame fell off the surface.
        let s = stack_for(1080, 2400, Insets::NONE);
        assert_eq!(s.scale, 3);
        assert!(
            s.logical.1 * s.scale <= 2400,
            "stack {}x{} = {} rows must fit 2400",
            s.logical.1,
            s.scale,
            s.logical.1 * s.scale
        );
        assert!(
            s.origin.1 >= 0,
            "should be centred, not clipped: {:?}",
            s.origin
        );
    }

    #[test]
    fn insets_keep_the_stack_clear_of_the_cutout_and_the_navigation_bar() {
        // A Galaxy-sized surface with a camera cutout above and gesture
        // navigation below.
        let insets = Insets {
            top: 120,
            bottom: 95,
        };
        let s = stack_for(1440, 3120, insets);
        assert!(
            s.origin.1 >= insets.top as i32,
            "title bar is under the cutout: origin {:?}",
            s.origin
        );
        let bottom = s.origin.1 + (s.logical.1 * s.scale) as i32;
        assert!(
            bottom <= (3120 - insets.bottom) as i32,
            "playlist buttons are under the navigation bar: ends at {bottom}"
        );
    }

    #[test]
    fn the_stack_stays_inside_the_safe_area_whatever_the_insets() {
        // The inset pairs a phone actually reports, against every surface
        // that can still hold the minimum stack once they are taken out.
        for (top, bottom) in [(0u32, 0u32), (40, 48), (120, 95), (180, 130), (250, 200)] {
            for h in (480u32..=3200).step_by(11) {
                let s = stack_for(1440, h, Insets { top, bottom });
                let usable = h.saturating_sub(top + bottom);
                if usable < MIN_STACK_H {
                    // Nothing fits; clipping is the only honest answer.
                    continue;
                }
                let used = (s.logical.1 * s.scale) as i32;
                assert!(
                    s.origin.1 >= top as i32,
                    "1440x{h} insets {top}/{bottom}: starts at {} above the safe area",
                    s.origin.1
                );
                assert!(
                    s.origin.1 + used <= (h - bottom) as i32,
                    "1440x{h} insets {top}/{bottom}: ends at {} past the safe area",
                    s.origin.1 + used
                );
            }
        }
    }

    #[test]
    fn a_taller_inset_can_cost_a_whole_zoom_step() {
        // Worth stating plainly: the insets are taken off before the zoom is
        // chosen, so a tall cutout can drop the skin a whole step rather than
        // quietly pushing it off the screen.
        let roomy = stack_for(1440, 1000, Insets::NONE);
        let tight = stack_for(
            1440,
            1000,
            Insets {
                top: 300,
                bottom: 300,
            },
        );
        assert!(
            tight.scale <= roomy.scale,
            "insets should never buy a bigger zoom: {} vs {}",
            tight.scale,
            roomy.scale
        );
    }

    #[test]
    fn the_stack_fits_every_surface_that_can_hold_it() {
        // Portrait and landscape, across every plausible phone and tablet
        // surface. The only size allowed to overflow is one too small for the
        // 464-row minimum stack even at 1x, where nothing would fit.
        for w in [480u32, 720, 1080, 1170, 1200, 1440, 1600, 2400, 2560] {
            for h in (480u32..=3200).step_by(7) {
                let s = stack_for(w, h, Insets::NONE);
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
        let s = stack_for(2400, 1080, Insets::NONE);
        assert!(s.scale < 8, "height must cap the zoom, got {}x", s.scale);
        assert!(s.logical.1 * s.scale <= 1080);
        assert!(s.origin.1 >= 0);
    }

    #[test]
    fn the_builtin_skin_loads_and_composes() {
        let skin = Skin::from_archive(BUILTIN_SKIN, "base-2.91".into())
            .expect("the compiled-in skin must load");
        let stack = stack_for(1080, 2200, Insets::NONE);
        let canvas = compose(&skin, stack, &demo_snapshot());
        assert_eq!((canvas.width, canvas.height), stack.logical);
        assert!(
            canvas.pixels.iter().any(|&p| p & 0x00ff_ffff != 0),
            "the composed stack must not be blank"
        );
    }

    #[test]
    fn every_playlist_button_the_phone_draws_is_one_that_works() {
        use rustamp_ui::view::PlaylistView;

        let skin = Skin::from_archive(BUILTIN_SKIN, "base-2.91".into()).unwrap();
        let stack = stack_for(1080, 2400, Insets::NONE);
        let layout = stack.playlist;

        // What `compose` draws, against the same window with the two menu
        // buttons painted over - which is what the phone used to do, before
        // Select and Misc became "choose a collection" and "add this track".
        let painted_out = {
            let view = PlaylistView {
                active: true,
                menu_buttons: false,
                ..Default::default()
            };
            let mut canvas = rustamp_ui::canvas::Canvas::new(layout.width, layout.height);
            rustamp_ui::draw::playlist_window(&mut canvas, &skin, layout, &view);
            canvas
        };
        let phone = {
            let canvas = compose(&skin, stack, &Snapshot::default());
            // The playlist sits below the two windows in the composed stack.
            let mut only_playlist = rustamp_ui::canvas::Canvas::new(layout.width, layout.height);
            for y in 0..layout.height {
                for x in 0..layout.width {
                    let px = canvas.pixel(x, y + WINDOW_H * 2);
                    only_playlist.pixels[(y * layout.width + x) as usize] = px;
                }
            }
            only_playlist
        };

        let differs = |rect: rustamp_ui::canvas::Rect| {
            (0..rect.h as i32).any(|dy| {
                (0..rect.w as i32).any(|dx| {
                    let (x, y) = ((rect.x + dx) as u32, (rect.y + dy) as u32);
                    phone.pixel(x, y) != painted_out.pixel(x, y)
                })
            })
        };

        for (name, rect) in [("select", layout.btn_select()), ("misc", layout.btn_misc())] {
            assert!(
                differs(rect),
                "{name} does something now, so the phone must draw it rather \
                 than paint over it"
            );
        }
    }

    #[test]
    fn a_touch_in_the_browser_list_resolves_to_a_row() {
        let stack = stack_for(1080, 2400, Insets::NONE);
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
    fn logical_point_maps_the_surface_back_to_skin_pixels() {
        let stack = stack_for(1080, 2400, Insets::NONE);
        let (ox, oy) = (stack.origin.0 as f64, stack.origin.1 as f64);

        assert_eq!(
            logical_point(stack, ox, oy),
            (0, 0),
            "the stack's own corner"
        );
        assert_eq!(
            logical_point(stack, ox + stack.scale as f64, oy),
            (1, 0),
            "one skin pixel is `scale` physical pixels"
        );
        // Dragging a slider off the left edge must read as negative. Plain
        // integer division truncates toward zero, which would report the
        // first pixel *outside* the window as the first pixel inside it and
        // pin the thumb instead of letting it reach 0.
        assert_eq!(
            logical_point(stack, ox - 1.0, oy).0,
            -1,
            "just outside must floor, not truncate toward zero"
        );
    }

    #[test]
    fn a_touch_on_the_playlist_frame_is_not_a_row() {
        let stack = stack_for(1080, 2400, Insets::NONE);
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
        let stack = stack_for(1080, 2200, Insets::NONE);
        // Centre of the main window's play button, in skin pixels, mapped out
        // to where a finger would land on the surface.
        let r = rustamp_ui::layout::main::BTN_PLAY;
        let cx = r.x + r.w as i32 / 2;
        let cy = r.y + r.h as i32 / 2;
        let tx = (stack.origin.0 + cx * stack.scale as i32) as f64;
        let ty = (stack.origin.1 + cy * stack.scale as i32) as f64;
        assert_eq!(
            widget_at(stack, tx, ty),
            Some(rustamp_ui::view::Widget::Play)
        );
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
    use winit::keyboard::{Key, NamedKey};
    use winit::platform::android::activity::AndroidApp;
    use winit::platform::android::EventLoopBuilderExtAndroid;
    use winit::window::{Window, WindowId};

    use rustamp_audio::vis::Analyzer;
    use rustamp_audio::{output_devices, PlaybackState};
    use rustamp_skin::Skin;
    use rustamp_ui::layout::{self, PLAYLIST_ROW_H};
    use rustamp_ui::view::{PlaylistRow, Transport, Widget};

    use super::browser::{self, Activate};
    use super::platform::{self, Permission};
    use super::player;
    use super::{
        compose, logical_point, stack_for, target_at, tone, Insets, Snapshot, Stack, Target,
        BUILTIN_SKIN,
    };

    /// Redraw pace while playing. The desktop build uses the same 33ms.
    const FRAME: Duration = Duration::from_millis(33);
    /// How often to wake while there is no surface to draw into. Only here to
    /// keep the loop alive; nothing is drawn until the window comes back.
    const IDLE_FRAME: Duration = Duration::from_millis(500);
    /// How often to re-ask Java whether the permission has been granted.
    /// `NativeActivity` gives us no callback, so this is a poll - but at 30fps
    /// it would attach to the JVM thirty times a second for nothing.
    const PERMISSION_POLL: Duration = Duration::from_millis(400);
    /// How long a finger has to stay down for a press to mean "play all of
    /// this", rather than "open it". Android's own threshold.
    const LONG_PRESS: Duration = Duration::from_millis(500);

    /// How much one press of a volume key moves the slider.
    const VOLUME_STEP: f32 = 1.0 / 15.0;

    /// A slider the finger is currently holding.
    ///
    /// Winamp's sliders track the finger until it lifts, even once it has left
    /// the window, so a press has to be remembered rather than hit-tested
    /// afresh on every move.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Drag {
        Position,
        Volume,
        Balance,
        EqPreamp,
        EqBand(usize),
    }

    /// What the playlist window needs from the browser, copied out so the
    /// player's lock is not held for the length of a frame.
    struct Listing {
        title: String,
        scroll: usize,
        error: Option<String>,
        count: usize,
        rows: Vec<PlaylistRow>,
    }

    struct Spike {
        skin: Skin,
        analyzer: Analyzer,
        now: Snapshot,
        /// Kept for the JNI calls, which need the VM and activity pointers.
        app: AndroidApp,
        perm: Permission,
        /// When the dialog was raised, or `None` if it has not been. The
        /// dialog is only ever raised once, and the time is kept because
        /// there is no callback to say whether it has been answered yet.
        asked_at: Option<Instant>,
        next_perm_check: Instant,
        /// Touch tracking, to tell a tap from a scroll - and a press from a
        /// hold, which is how a whole folder gets played.
        touch_start: Option<(f64, f64)>,
        touch_down_at: Instant,
        touch_last_y: f64,
        dragged: bool,
        /// The slider the finger is holding, if any.
        drag: Option<Drag>,
        /// The foreground service is started once the activity is up, not
        /// from `android_main`, which runs before there is anything on screen.
        service_started: bool,
        window: Option<Arc<Window>>,
        surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
        stack: Option<Stack>,
        /// What the cutout and system bars are using. Asked for when the
        /// surface appears or resizes, because winit forwards no inset
        /// events, and cached because the stack is recomputed every frame.
        insets: Insets,
    }

    impl Spike {
        /// Pull the player's current state into the snapshot the frame draws
        /// from, and advance the spectrum analyser.
        ///
        /// This reads rather than decides. Playback is driven by the pump
        /// thread, so the same frame is drawn whether the last command came
        /// from this screen, the notification or the car - and the screen can
        /// go away entirely without the music noticing.
        fn tick(&mut self) {
            let now = &mut self.now;
            let analyzer = &mut self.analyzer;
            player::with_player(|p| {
                let state = p.engine.state();
                now.transport = match state {
                    PlaybackState::Playing => Transport::Playing,
                    PlaybackState::Paused => Transport::Paused,
                    _ => Transport::Stopped,
                };
                now.position = p.engine.position();
                now.duration = p.engine.duration();
                now.title = p.title.clone();
                // A message outlives a few frames, then the title goes back
                // to saying what is playing. Four seconds is long enough to
                // read a count without covering the track for long.
                const MESSAGE_FOR: Duration = Duration::from_secs(4);
                match &p.message {
                    Some((text, at)) if at.elapsed() < MESSAGE_FOR => now.title = text.clone(),
                    Some(_) => p.message = None,
                    None => {}
                }
                now.volume = p.volume;
                now.balance = p.balance;
                now.shuffle = p.shuffle;
                now.repeat = p.repeat;
                now.eq_enabled = p.eq.enabled;
                now.eq_preamp_db = p.eq.preamp_db;
                now.eq_bands_db = p.eq.bands_db;

                let rate = p.engine.sample_rate();
                now.khz = (rate > 0).then(|| rate / 1000);
                let kbps = p.engine.bitrate_kbps();
                now.kbps = (kbps > 0).then_some(kbps);
                now.stereo = p.engine.channels() >= 2;

                // The analyser reads the same tap the desktop build does, so
                // the bars are driven by the audio actually leaving the
                // device.
                analyzer.set_bands(now.vis.style.bars.bar_count(layout::main::VISUALIZER.w));
                if state == PlaybackState::Playing {
                    analyzer.update(p.engine.vis_tap(), rate.max(44_100), FRAME.as_secs_f32());
                } else {
                    analyzer.reset();
                }
            });

            let vis = &mut self.now.vis;
            vis.bars.clear();
            vis.bars.extend_from_slice(self.analyzer.bars());
            vis.peaks.clear();
            vis.peaks.extend_from_slice(self.analyzer.peaks());
            vis.level_left = self.analyzer.level_left;
            vis.level_right = self.analyzer.level_right;
            vis.peak_left = self.analyzer.peak_left;
            vis.peak_right = self.analyzer.peak_right;

            self.update_storage();
        }

        /// Get the audio-read permission, then open the Music folder.
        ///
        /// `NativeActivity` never delivers `onRequestPermissionsResult` to
        /// native code, so the only way to learn what the user chose is to ask
        /// Java again on a later frame - hence the poll rather than a
        /// callback. It stops as soon as the browser exists.
        fn update_storage(&mut self) {
            // Asking stops when the permission is granted, not when a
            // browser exists: the car can have opened one already in this
            // process, and a listing of nothing is not a reason to leave the
            // user un-prompted.
            if self.perm != Permission::Granted && Instant::now() >= self.next_perm_check {
                self.next_perm_check = Instant::now() + PERMISSION_POLL;
                let before = self.perm;
                self.perm =
                    platform::permission_state(&self.app, platform::audio_permission_name());
                if self.perm != before {
                    log::info!("permission {:?} -> {:?}", before, self.perm);
                }
                match self.perm {
                    Permission::Granted => {
                        let dir = platform::music_dir(&self.app);
                        // The car browses on a binder thread with no access to
                        // this one, so it reads the root from there.
                        platform::set_music_root(&dir);
                        self.offer_all_files_access();
                        player::with_player(|p| {
                            p.ensure_browser();
                            if let Some(b) = &p.browser {
                                log::info!(
                                    "opened {} with {} entries (error: {:?})",
                                    b.cwd().display(),
                                    b.entries().len(),
                                    b.error
                                );
                            }
                        });
                    }
                    Permission::Denied if self.asked_at.is_none() => {
                        self.asked_at = Some(Instant::now());
                        platform::request_permission(&self.app, platform::audio_permission_name());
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

            // Copied out under the lock rather than drawn from under it: the
            // pump wants the player back, and a frame's worth of rows is
            // cheap next to holding it for the whole of one.
            let listing = player::with_player(|p| {
                p.browser.as_ref().map(|b| Listing {
                    title: b.title(),
                    scroll: b.scroll,
                    error: b.error.clone(),
                    count: b.entries().len(),
                    rows: b.rows(p.playing.as_deref()),
                })
            });

            match listing {
                Some(l) => {
                    self.now.list_title = l.title;
                    self.now.scroll = l.scroll;
                    match l.error {
                        // Saying why beats an empty list that looks like an
                        // empty folder.
                        Some(e) => {
                            self.now.rows = vec![note(&e)];
                            self.now.status = "error".into();
                        }
                        None if l.count == 0 => {
                            self.now.rows = vec![note("No audio files here")];
                            self.now.status = "0".into();
                        }
                        None => {
                            self.now.rows = l.rows;
                            self.now.status = l.count.to_string();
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

        /// Apply the held slider at the current finger position.
        fn apply_drag(&mut self, stack: Stack, x: f64, y: f64) {
            let Some(drag) = self.drag else { return };
            let (lx, ly) = logical_point(stack, x, y);
            // The equalizer's own coordinates start one window down.
            let eq_y = ly - layout::WINDOW_H as i32;

            match drag {
                Drag::Position => {
                    let f = layout::slider_fraction(
                        lx,
                        layout::main::POSITION,
                        layout::main::POSITION_TRAVEL,
                        29,
                    );
                    player::with_player(|p| {
                        // Seeking needs a length to seek within; a stream
                        // that has not reported one yet ignores the drag.
                        if let Some(duration) = p.engine.duration() {
                            p.seek(duration.as_secs_f64() * f as f64);
                        }
                    });
                }
                Drag::Volume => {
                    let f = layout::slider_fraction(
                        lx,
                        layout::main::VOLUME,
                        layout::main::VOLUME_TRAVEL,
                        14,
                    );
                    player::with_player(|p| p.set_volume(f));
                }
                Drag::Balance => {
                    let f = layout::slider_fraction(
                        lx,
                        layout::main::BALANCE,
                        layout::main::BALANCE_TRAVEL,
                        14,
                    );
                    let mut balance = ((f * 200.0) - 100.0).round() as i32;
                    // Snap to centre near the middle, as Winamp does.
                    if balance.abs() < 12 {
                        balance = 0;
                    }
                    player::with_player(|p| p.set_balance(balance));
                }
                Drag::EqPreamp => {
                    let f = layout::vertical_fraction(
                        eq_y,
                        layout::eq::PREAMP,
                        layout::eq::SLIDER_TRAVEL,
                        11,
                    );
                    player::with_player(|p| {
                        p.eq.preamp_db = f * 24.0 - 12.0;
                        p.apply_eq();
                    });
                }
                Drag::EqBand(i) => {
                    let f = layout::vertical_fraction(
                        eq_y,
                        layout::eq::band(i),
                        layout::eq::SLIDER_TRAVEL,
                        11,
                    );
                    player::with_player(|p| {
                        if let Some(slot) = p.eq.bands_db.get_mut(i) {
                            *slot = f * 24.0 - 12.0;
                        }
                        p.apply_eq();
                    });
                }
            }
        }

        /// Begin a slider drag if the touch landed on one.
        fn begin_drag(&mut self, stack: Stack, x: f64, y: f64) -> bool {
            let scroll = player::with_player(|p| p.browser.as_ref().map_or(0, |b| b.scroll));
            self.drag = match target_at(stack, x, y, scroll) {
                Target::Main(Widget::Position) => Some(Drag::Position),
                Target::Main(Widget::Volume) => Some(Drag::Volume),
                Target::Main(Widget::Balance) => Some(Drag::Balance),
                Target::Eq(Widget::EqPreamp) => Some(Drag::EqPreamp),
                Target::Eq(Widget::EqBand(i)) => Some(Drag::EqBand(i)),
                _ => None,
            };
            if self.drag.is_some() {
                // Winamp jumps the thumb to the press, so the value changes
                // before the finger has moved at all.
                self.apply_drag(stack, x, y);
                self.tick();
                self.redraw();
                return true;
            }
            false
        }

        /// A touch is a slider drag, a list scroll, or a tap. A slider is
        /// known at once from where the finger went down; the other two only
        /// become clear once it moves, so they are decided on release.
        fn on_touch(&mut self, touch: winit::event::Touch) {
            let Some(stack) = self.stack else { return };
            let row_px = (PLAYLIST_ROW_H * stack.scale) as f64;
            match touch.phase {
                TouchPhase::Started => {
                    self.touch_start = Some((touch.location.x, touch.location.y));
                    self.touch_down_at = Instant::now();
                    self.touch_last_y = touch.location.y;
                    self.dragged = false;
                    self.begin_drag(stack, touch.location.x, touch.location.y);
                }
                TouchPhase::Moved => {
                    if self.drag.is_some() {
                        self.apply_drag(stack, touch.location.x, touch.location.y);
                        self.tick();
                        self.redraw();
                        return;
                    }
                    let dy = touch.location.y - self.touch_last_y;
                    if dy.abs() < row_px {
                        return;
                    }
                    let rows = (dy / row_px).trunc() as i32;
                    self.touch_last_y += rows as f64 * row_px;
                    self.dragged = true;
                    let visible = stack.playlist.visible_rows();
                    player::with_player(|p| {
                        if let Some(b) = &mut p.browser {
                            // Dragging down pulls earlier rows into view, so the
                            // index of the first visible row goes *down*.
                            b.scroll_by(-rows, visible);
                        }
                    });
                    self.tick();
                    self.redraw();
                }
                TouchPhase::Ended => {
                    let start = self.touch_start.take();
                    if self.drag.is_some() {
                        // Android's last Moved can fall well short of where
                        // the finger actually lifted - a 200px swipe settled
                        // about 50px behind. Applying the release position
                        // before ending the drag is what makes a slider land
                        // where you let go of it.
                        self.apply_drag(stack, touch.location.x, touch.location.y);
                        self.drag = None;
                        self.tick();
                        self.redraw();
                        return;
                    }
                    let Some((sx, sy)) = start else { return };
                    // A drag that scrolled the list must not also open
                    // whatever happened to be under the finger.
                    if self.dragged {
                        return;
                    }
                    if self.touch_down_at.elapsed() >= LONG_PRESS {
                        self.on_long_press(stack, sx, sy);
                    } else {
                        self.on_tap(stack, sx, sy);
                    }
                }
                TouchPhase::Cancelled => {
                    self.touch_start = None;
                    self.drag = None;
                }
            }
        }

        /// A held press on a folder plays everything under it.
        ///
        /// Driving is the case this exists for: one deliberate press on an
        /// artist, and the whole discography is queued, shuffled if shuffle
        /// is on. A held press anywhere else is treated as an ordinary tap,
        /// so holding a button still does what pressing it does.
        fn on_long_press(&mut self, stack: Stack, x: f64, y: f64) {
            let scroll = player::with_player(|p| p.browser.as_ref().map_or(0, |b| b.scroll));
            let Target::Row(i) = target_at(stack, x, y, scroll) else {
                self.on_tap(stack, x, y);
                return;
            };
            let dir = player::with_player(|p| {
                p.browser.as_ref().and_then(|b| {
                    b.entries()
                        .get(i)
                        .filter(|e| e.kind == browser::Kind::Dir)
                        .map(|e| e.path.clone())
                })
            });
            match dir {
                Some(dir) => {
                    log::info!("long press -> play everything under {}", dir.display());
                    player::with_player(|p| p.play_folder(&dir));
                    self.tick();
                    self.redraw();
                }
                // Held on a track or the ".." row: nothing special to do, so
                // behave like the tap it also is.
                None => self.on_tap(stack, x, y),
            }
        }

        fn on_tap(&mut self, stack: Stack, x: f64, y: f64) {
            let scroll = player::with_player(|p| p.browser.as_ref().map_or(0, |b| b.scroll));
            let target = target_at(stack, x, y, scroll);
            log::info!("tap at ({x:.0}, {y:.0}) -> {target:?}");
            match target {
                Target::Main(Widget::Play) => player::with_player(|p| p.start_or_resume()),
                Target::Main(Widget::Pause) => player::with_player(|p| p.toggle_pause()),
                Target::Main(Widget::Stop) => player::with_player(|p| p.stop()),
                // Next and Previous walk the play order, which under
                // shuffle is a shuffled order rather than a fresh pick -
                // so Previous replays the track you just heard.
                Target::Main(Widget::Next) => player::with_player(|p| p.skip(1)),
                Target::Main(Widget::Previous) => player::with_player(|p| p.skip(-1)),
                Target::Main(Widget::Shuffle) => {
                    // Through `set_shuffle`, which makes the order once
                    // and keeps it, rather than flipping a flag.
                    let on = player::with_player(|p| {
                        let on = !p.shuffle;
                        p.set_shuffle(on);
                        on
                    });
                    log::info!("shuffle {on}");
                }
                Target::Main(Widget::Repeat) => {
                    let on = player::with_player(|p| {
                        p.repeat = !p.repeat;
                        p.repeat
                    });
                    log::info!("repeat {on}");
                }
                Target::Eq(Widget::EqOn) => {
                    player::with_player(|p| {
                        p.eq.enabled = !p.eq.enabled;
                        p.apply_eq();
                    });
                }
                Target::Eq(Widget::EqAuto) => {
                    // Nothing reads this yet - the desktop uses it to load a
                    // per-track preset, which needs the preset store the
                    // spike has no equivalent of. The button still latches so
                    // it is not a control that silently ignores you.
                    self.now.eq_auto = !self.now.eq_auto;
                }
                // ADD takes the folder on screen, everything under it, and
                // puts it on the end of the queue - the way several artists
                // get lined up before setting off.
                Target::Playlist(Widget::PlAdd) => {
                    let dir = player::with_player(|p| {
                        p.ensure_browser();
                        p.browser.as_ref().map(|b| b.cwd().to_path_buf())
                    });
                    let Some(dir) = dir else { return };
                    // Walking the whole Music folder is thousands of files
                    // and took twenty-odd seconds here - far too long to do
                    // on the thread that draws. The scan happens off to one
                    // side and only the result comes back under the lock.
                    player::with_player(|p| p.say("scanning..."));
                    std::thread::spawn(move || {
                        let tracks = browser::audio_paths_under(&dir);
                        player::with_player(|p| {
                            let added = p.extend_queue(tracks, &dir);
                            let queued = p.queued();
                            if added == 0 {
                                p.say("already queued");
                            } else {
                                p.say(format!("added {added} - {queued} queued"));
                            }
                        });
                    });
                }
                Target::Playlist(Widget::PlRemove) => {
                    player::with_player(|p| {
                        p.clear_queue();
                        p.say("queue cleared");
                    });
                }
                // SEL and MISC are Winamp's "select rows" and "sort, file
                // info" menus, neither of which a browser with no selection
                // and no tag editor can offer - they were painted over as
                // controls that would have done nothing. Collections give
                // them both something real, and they are the two buttons
                // nearest the list they act on.
                //
                // SEL chooses where tracks are collected, and is also how a
                // collection is created: the dialog takes a new name as
                // readily as an existing one.
                Target::Playlist(Widget::PlSelect) => {
                    let current =
                        player::with_player(|p| p.collect_into.clone().unwrap_or_default());
                    if !platform::prompt_for_collection(&self.app, &current) {
                        player::with_player(|p| p.say("cannot ask just now"));
                    }
                }
                // MISC puts the playing track into it.
                Target::Playlist(Widget::PlMisc) => {
                    player::with_player(|p| p.collect_playing());
                }
                // The five small buttons in the playlist's own bottom bar,
                // in Winamp's order.
                Target::Playlist(Widget::PlMiniTransport(i)) => {
                    player::with_player(|p| match i {
                        0 => p.skip(-1),
                        1 => p.start_or_resume(),
                        2 => p.toggle_pause(),
                        3 => p.stop(),
                        _ => p.skip(1),
                    });
                }
                // List's drop-up is playlist files, which a phone has none
                // of. It gets the one thing a long list actually needs.
                Target::Playlist(Widget::PlList2) => {
                    let found = player::with_player(|p| {
                        let row = p.reveal_playing();
                        if let (Some(row), Some(b)) = (row, p.browser.as_mut()) {
                            b.scroll = row;
                        }
                        row.is_some()
                    });
                    player::with_player(|p| {
                        p.say(if found {
                            "showing what is playing"
                        } else {
                            "nothing is playing"
                        })
                    });
                }
                Target::Row(i) => {
                    let moved = player::with_player(|p| {
                        // The browser borrow has to end before `play_file`
                        // can touch the rest of the player.
                        match p.browser.as_mut().map(|b| b.activate(i)) {
                            Some(Activate::Play(path)) => {
                                // Choosing one track means Next and Previous
                                // follow this folder again, not whatever
                                // folder was queued earlier.
                                p.clear_queue();
                                p.play_file(path);
                                true
                            }
                            Some(Activate::PlayCollection(path)) => {
                                p.play_playlist_file(&path);
                                true
                            }
                            Some(Activate::Navigated) => {
                                if let Some(b) = &p.browser {
                                    log::info!("entered {}", b.cwd().display());
                                }
                                true
                            }
                            _ => false,
                        }
                    });
                    if !moved {
                        return;
                    }
                }
                _ => return,
            }
            self.tick();
            self.redraw();
        }
    }

    impl Spike {
        /// Send the user to "All files access" once, if they are not there
        /// already.
        ///
        /// Only playlists need it. Music reads fine without it, and a
        /// collection this app wrote it can rewrite; what it cannot touch is
        /// one that arrived from the desktop, because scoped storage lets an
        /// app write only the files it owns. There is no prompt for this
        /// permission - only a Settings page - so asking means opening that
        /// page, which is far too rude to do more than once. Whether they
        /// said yes is read from the system each time; this only remembers
        /// that they were asked.
        fn offer_all_files_access(&mut self) {
            if platform::has_all_files_access(&self.app) {
                return;
            }
            let asked = player::with_player(|p| {
                let asked = p.asked_all_files;
                p.asked_all_files = true;
                if !asked {
                    p.say("allow all files to use playlists from the pc");
                }
                asked
            });
            if !asked {
                log::info!("opening the All files access screen, once");
                platform::request_all_files_access(&self.app);
            }
        }

        /// Ask Java what the cutout and system bars are using.
        ///
        /// Dropping the stack forces the next frame to recompute and log it,
        /// so a change in the insets is visible rather than silent.
        fn refresh_insets(&mut self) {
            let insets = platform::safe_insets(&self.app);
            if insets != self.insets {
                log::info!("safe insets {:?} -> {:?}", self.insets, insets);
                self.insets = insets;
                self.stack = None;
            }
        }

        fn redraw(&mut self) {
            let (Some(window), Some(surface)) = (self.window.clone(), self.surface.as_mut()) else {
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

            let stack = stack_for(size.width, size.height, self.insets);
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
                    self.refresh_insets();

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
            player::with_player(|p| p.stop());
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
                WindowEvent::Resized(_) => {
                    // A resize is the one moment the bars can have changed
                    // without the surface going away.
                    self.refresh_insets();
                    self.redraw();
                }
                WindowEvent::RedrawRequested => self.redraw(),
                WindowEvent::Touch(touch) => self.on_touch(touch),
                // The volume rocker drives RustAmp's own slider rather than
                // the system stream. This only applies while the player is in
                // front: `handle_volume_keys` on the event loop asks Android
                // to deliver the keys here instead of acting on them, so
                // elsewhere - and from the notification - they behave
                // normally again.
                WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                    let step = match &event.logical_key {
                        Key::Named(NamedKey::AudioVolumeUp) => VOLUME_STEP,
                        Key::Named(NamedKey::AudioVolumeDown) => -VOLUME_STEP,
                        _ => return,
                    };
                    let volume = player::with_player(|p| {
                        let volume = p.volume + step;
                        p.set_volume(volume);
                        p.volume
                    });
                    log::info!("volume key -> {volume:.2}");
                    self.tick();
                    self.redraw();
                }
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
            // winit never forwards Android's Destroy, so the Java side tells
            // us instead - and it is waiting on this loop to finish.
            if platform::activity_destroying() {
                event_loop.exit();
                return;
            }
            // Nothing to draw into: the activity is in the background, and
            // playback is the pump's business rather than this loop's. Now
            // that the phone is expected to be left playing - in a pocket, in
            // a car - a 30fps frame against a surface that is gone is battery
            // spent on nothing.
            if self.window.is_none() {
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + IDLE_FRAME));
                return;
            }
            self.tick();
            self.redraw();
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + FRAME));
        }
    }

    pub fn main(app: AndroidApp) {
        platform::init_logging();
        log::info!("RustAmp spike starting");

        let skin = match Skin::from_archive(BUILTIN_SKIN, "base-2.91".into()) {
            Ok(mut s) => {
                rustamp_skin::rebrand::rebrand(&mut s);
                s
            }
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
        // Before anything touches the player: this is where the state file
        // lives, and the first thing the player does is read it. In a
        // process the car started the service has already done both.
        platform::set_data_dir(&data_dir);
        player::restore();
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

        let now = Snapshot {
            title: "RustAmp Android spike".into(),
            ..Default::default()
        };

        // The player may already exist: the car can bind the service, and
        // the pump can be playing, before anyone opens the window.
        player::with_player(|p| {
            // Kept as the last resort for a device with no music on it, but
            // not loaded: the restored track, or the browser, is the way in,
            // and a sweep sitting in the engine is what used to come out of
            // the speakers when play was pressed after a restart.
            p.tone = Some(tone_path.clone());
        });
        player::ensure_pump();
        log::info!("engine started");

        // The event loop takes the app, and the JNI calls need it too.
        let app_for_jni = app.clone();
        log::info!("android sdk {}", AndroidApp::sdk_version());

        let mut builder = EventLoop::builder();
        builder.with_android_app(app);
        // Ask Android to hand us the volume rocker instead of acting on it,
        // so it moves RustAmp's slider.
        builder.handle_volume_keys();
        let event_loop = match builder.build() {
            Ok(el) => el,
            Err(e) => {
                log::error!("could not build the event loop: {e}");
                return;
            }
        };
        event_loop.set_control_flow(ControlFlow::Wait);

        let mut spike = Spike {
            skin,
            analyzer: Analyzer::new(),
            now,
            app: app_for_jni,
            perm: Permission::Unknown,
            asked_at: None,
            // Check straight away rather than after the first poll interval.
            next_perm_check: Instant::now(),
            touch_start: None,
            touch_down_at: Instant::now(),
            touch_last_y: 0.0,
            dragged: false,
            drag: None,
            service_started: false,
            window: None,
            surface: None,
            stack: None,
            insets: Insets::NONE,
        };
        if let Err(e) = event_loop.run_app(&mut spike) {
            log::error!("event loop stopped: {e}");
        }

        // The process has to go with the window.
        //
        // winit allows one EventLoop per process and will not build a second
        // one - `EVENT_LOOP_CREATED` is a process-wide flag it only clears on
        // the web - so a surviving process could never show the player again.
        // Leaving the foreground service holding an empty process up is what
        // turned a swipe-away into an app that would not start at all.
        //
        // `exiting` has already stopped playback and the service, so all
        // that is left is to go. Background playback still works the way it
        // matters: HOME and the car leave the activity alive, and only
        // actually closing the app stops the music.
        log::info!("the window is gone; ending the process");
        std::process::exit(0);
    }
}

/// NativeActivity's entry point. `android-activity` generates the C glue that
/// calls this, so there is no Java or Kotlin in the APK at all.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android::main(app);
}
