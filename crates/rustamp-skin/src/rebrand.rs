//! Retitle the built-in skin's "WINAMP" lettering as "RUSTAMP".
//!
//! The default skin is Nullsoft's stock 2.91 skin, whose title bars have the
//! word WINAMP painted into the bitmaps: the main window (focused and not),
//! its compact "shade" bar, and the playlist and equalizer titles. This
//! repaints those spots once, at load time, so the program names itself.
//! Only the compiled-in skin is touched; any skin the user picks keeps its own
//! artwork.
//!
//! RUSTAMP is a letter longer than WINAMP, so the decorative bars beside each
//! title are pulled back a few pixels to make room. The letters are the skin's
//! own: R and U come from its EQUALIZER title, S and T from PLAYLIST, and A, M
//! and P from WINAMP, so the new word matches the rest of the lettering.
//!
//! Every coordinate here belongs to that one skin. The sheet sizes are checked
//! first, and anything unexpected leaves the skin as it was.

use crate::{Image, Sheet, Skin};

/// "RUSTAMP" as coverage, one hex digit per pixel (`.` is none, `f` is full).
/// Six rows, the height of the skin's title lettering.
const RUSTAMP: [&str; 6] = [
    "7fffd3.fb.7f.7efb34ffffb...df6..ffa.9ff.7fffd3",
    "7f4.fb.fb.7f.fa.6...7f4...3fea..fff.eff.7f4.fa",
    "7fccf8.fb.7f.fffa3..7f4...8caf..fcfbebf.7f75f9",
    "7f7dd..fb.7f.5bffa..7f4...d98f6.f7ef9bf.7fcb8.",
    "7f59f3.ff6cd.9..fa..7f4..3fbbfa.f79f5bf.7f4...",
    "8f56f8.6dfd5.affb...7f4..8a..af.f75e.bf.7f4...",
];

/// One title to repaint. `y` is the top of its 14-row strip in the sheet.
struct Title {
    y: u32,
    /// Columns rebuilt as plain background before anything is drawn on them.
    clear: (u32, u32),
    /// Runs of columns `(first, last, by)` moved sideways: bar ends, and the
    /// second word of the playlist and equalizer titles.
    moves: &'static [(u32, u32, i32)],
    /// Where RUSTAMP starts.
    text_x: u32,
    /// The row below the lettering holds a descender (the Q of EQUALIZER).
    descender: bool,
}

const MAIN: [(u32, u32, i32); 2] = [(120, 140, -3), (188, 215, 3)];
const SHADE: [(u32, u32, i32); 1] = [(90, 110, 3)];
const PLAYLIST: [(u32, u32, i32); 3] = [(28, 29, -2), (122, 123, 2), (76, 119, 2)];
const EQUALIZER: [(u32, u32, i32); 2] = [(192, 240, 5), (138, 187, 6)];

fn titles(sheet: Sheet) -> (u32, u32, Vec<Title>) {
    let t = |y, clear, moves, text_x, descender| Title {
        y,
        clear,
        moves,
        text_x,
        descender,
    };
    match sheet {
        Sheet::Titlebar => (
            344,
            87,
            vec![
                t(0, (138, 190), &MAIN[..], 141, false),
                t(15, (138, 190), &MAIN[..], 141, false),
                t(29, (44, 92), &SHADE[..], 45, false),
                t(42, (44, 92), &SHADE[..], 45, false),
            ],
        ),
        Sheet::Pledit => (
            280,
            186,
            vec![
                t(0, (28, 123), &PLAYLIST[..], 29, false),
                t(21, (28, 123), &PLAYLIST[..], 29, false),
            ],
        ),
        Sheet::Eqmain => (
            275,
            315,
            vec![
                t(134, (95, 196), &EQUALIZER[..], 95, true),
                t(149, (95, 196), &EQUALIZER[..], 95, true),
            ],
        ),
        _ => (0, 0, Vec::new()),
    }
}

/// Repaint the built-in skin's titles. A sheet that is missing or not the
/// size this was drawn for is left alone.
pub fn rebrand(skin: &mut Skin) {
    for sheet in [Sheet::Titlebar, Sheet::Pledit, Sheet::Eqmain] {
        let (w, h, list) = titles(sheet);
        let Some(img) = skin.sheet(sheet) else {
            continue;
        };
        if img.width != w || img.height != h {
            continue;
        }
        let mut img = img.clone();
        for title in &list {
            repaint(&mut img, title);
        }
        skin.set_sheet(sheet, Some(img));
    }
}

fn channels(p: u32) -> [f32; 3] {
    [
        ((p >> 16) & 0xff) as f32,
        ((p >> 8) & 0xff) as f32,
        (p & 0xff) as f32,
    ]
}

fn luma(p: u32) -> f32 {
    let [r, g, b] = channels(p);
    (r + g + b) / 3.0
}

fn mix(from: u32, to: u32, t: f32) -> u32 {
    let a = channels(from);
    let b = channels(to);
    let c = |i: usize| (a[i] + (b[i] - a[i]) * t).round().clamp(0.0, 255.0) as u32;
    (from & 0xff00_0000) | (c(0) << 16) | (c(1) << 8) | c(2)
}

fn set(img: &mut Image, x: u32, y: u32, p: u32) {
    if x < img.width && y < img.height {
        img.pixels[(y * img.width + x) as usize] = p;
    }
}

fn repaint(img: &mut Image, title: &Title) {
    let old = img.clone();
    let y = title.y;
    // Background is read from the rows just above and below the lettering,
    // column by column, which keeps the skin's curved shading intact.
    let above = y + 3;
    let below = y + 11;
    let (c0, c1) = title.clear;

    // The lettering colour: the brightest pixel of the old word. The three
    // columns at each end are bar caps, not lettering.
    let mut ink = 0u32;
    for yy in y + 5..=y + 10 {
        for x in c0 + 3..=c1 - 3 {
            let p = old.pixel(x, yy);
            if luma(p) > luma(ink) {
                ink = p;
            }
        }
    }

    let background_below = |x: u32| {
        let top = luma(old.pixel(x, above));
        let p = old.pixel(x, below);
        if luma(p) <= top + 25.0 {
            return p;
        }
        // A descender sits here; borrow background from beside it.
        let left = old.pixel(x.saturating_sub(4), below);
        if luma(left) <= top + 25.0 {
            left
        } else {
            old.pixel(x + 4, below)
        }
    };

    for x in c0..=c1 {
        let a = old.pixel(x, above);
        let b = background_below(x);
        for yy in above + 1..below {
            let t = (yy - above) as f32 / (below - above) as f32;
            set(img, x, yy, mix(a, b, t));
        }
        if title.descender {
            set(img, x, below, b);
        }
    }

    for &(first, last, by) in title.moves {
        for x in first..=last {
            let to = x as i32 + by;
            if to < 0 {
                continue;
            }
            for yy in y + 2..=y + 11 {
                set(img, to as u32, yy, old.pixel(x, yy));
            }
        }
    }

    for (row, line) in RUSTAMP.iter().enumerate() {
        for (col, digit) in line.chars().enumerate() {
            let Some(level) = digit.to_digit(16) else {
                continue;
            };
            let (x, yy) = (title.text_x + col as u32, y + 5 + row as u32);
            let under = img.pixel(x, yy);
            set(img, x, yy, mix(under, ink, level as f32 / 15.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_is_a_rectangle() {
        let width = RUSTAMP[0].len();
        assert!(RUSTAMP.iter().all(|r| r.len() == width));
        assert!(RUSTAMP
            .iter()
            .all(|r| r.chars().all(|c| c == '.' || c.is_ascii_hexdigit())));
    }

    #[test]
    fn the_built_in_skin_is_retitled() {
        let bytes = include_bytes!("../../../assets/skins/base-2.91.wsz");
        let original = Skin::from_archive(bytes, "base".into()).unwrap();
        let mut skin = original.clone();
        rebrand(&mut skin);

        // The R's stem is solid lettering colour in the focused main title.
        let main = skin.sheet(Sheet::Titlebar).unwrap();
        for y in 5..=10 {
            assert_eq!(main.pixel(142, y) & 0xff_ffff, 0xff_ffff, "row {y}");
        }
        // Each sheet with a title changed, and nothing outside the strips did.
        for sheet in [Sheet::Titlebar, Sheet::Pledit, Sheet::Eqmain] {
            let (before, after) = (original.sheet(sheet).unwrap(), skin.sheet(sheet).unwrap());
            assert_ne!(before.pixels, after.pixels, "{sheet:?}");
            let strips = titles(sheet).2;
            for y in 0..before.height {
                let inside = strips.iter().any(|t| (t.y..t.y + 14).contains(&y));
                if !inside {
                    for x in 0..before.width {
                        assert_eq!(before.pixel(x, y), after.pixel(x, y), "{sheet:?} {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_skin_of_another_shape_is_left_alone() {
        let mut skin = Skin::empty("odd".into());
        let mut odd = Image::new(300, 90);
        odd.fill(0xff12_3456);
        skin.set_sheet(Sheet::Titlebar, Some(odd.clone()));
        rebrand(&mut skin);
        assert_eq!(skin.sheet(Sheet::Titlebar).unwrap().pixels, odd.pixels);
    }

    #[test]
    fn the_word_fits_between_the_moved_bars() {
        let width = RUSTAMP[0].len() as u32;
        for sheet in [Sheet::Titlebar, Sheet::Pledit, Sheet::Eqmain] {
            for title in titles(sheet).2 {
                assert!(title.text_x >= title.clear.0);
                assert!(title.text_x + width - 1 <= title.clear.1);
            }
        }
    }
}
