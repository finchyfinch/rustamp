//! Bitmap-font text has to sit on surfaces that are not the font sheet's own
//! background: menu rows, the playlist's selected-row highlight, the frame
//! artwork behind the running-time readout.
//!
//! Drawing a glyph copies its whole cell, background included, so anything
//! that recolours "every pixel that is not my background" turns a label into a
//! solid bar. These tests use the real base skin to pin that down.

use std::path::{Path, PathBuf};

use rustamp_skin::Skin;
use rustamp_ui::canvas::{Canvas, Rect};

fn base_skin() -> Skin {
    let path: PathBuf =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/base-2.91.wsz");
    Skin::load(&path).expect("the base skin should load")
}

const MENU_BG: u32 = 0xFF20_2020;
const INK: u32 = 0xFF00_FF00;

#[test]
fn the_font_background_is_detected_from_the_space_glyph() {
    let skin = base_skin();
    // The stock skin draws its font on black.
    assert_eq!(skin.font_background(), 0xFF00_0000);
}

#[test]
fn masked_text_leaves_the_surface_showing_between_the_strokes() {
    let skin = base_skin();
    let mut canvas = Canvas::new(120, 8);
    canvas.fill_rect(Rect::new(0, 0, 120, 8), MENU_BG);
    canvas.text_masked(&skin, "playback device", Rect::new(0, 1, 120, 6), INK);

    let mut background = 0;
    let mut ink = 0;
    let mut other = 0;
    for y in 0..8u32 {
        for x in 0..120u32 {
            match canvas.pixel(x, y) {
                MENU_BG => background += 1,
                INK => ink += 1,
                _ => other += 1,
            }
        }
    }
    assert_eq!(
        other, 0,
        "text drawing introduced {other} unexpected colours"
    );
    assert!(ink > 0, "nothing was drawn");
    // The give-away for the old bug: a solid bar leaves almost no background
    // inside the text run. Real glyphs are mostly empty space.
    assert!(
        background > ink * 2,
        "the label came out as a filled block ({ink} ink vs {background} background)"
    );
}

#[test]
fn masked_text_never_paints_the_font_cell_background() {
    let skin = base_skin();
    let mut canvas = Canvas::new(60, 8);
    canvas.fill_rect(Rect::new(0, 0, 60, 8), MENU_BG);
    canvas.text_masked(&skin, "skins", Rect::new(0, 1, 60, 6), INK);
    // Black is the font's own cell background; it must never reach the canvas.
    let black = (0..8u32)
        .flat_map(|y| (0..60u32).map(move |x| (x, y)))
        .filter(|(x, y)| canvas.pixel(*x, *y) == 0xFF00_0000)
        .count();
    assert_eq!(
        black, 0,
        "the glyph cell background was painted over the surface"
    );
}

#[test]
fn masked_text_draws_in_the_colour_it_is_given() {
    let skin = base_skin();
    for ink in [0xFFFF_FFFFu32, 0xFF00_00C6, 0xFF80_8080] {
        let mut canvas = Canvas::new(40, 8);
        canvas.fill_rect(Rect::new(0, 0, 40, 8), MENU_BG);
        canvas.text_masked(&skin, "exit", Rect::new(0, 1, 40, 6), ink);
        let drawn = (0..8u32)
            .flat_map(|y| (0..40u32).map(move |x| (x, y)))
            .filter(|(x, y)| canvas.pixel(*x, *y) == ink)
            .count();
        assert!(drawn > 0, "nothing drawn in {ink:08X}");
    }
}

#[test]
fn the_same_text_in_two_colours_lights_the_same_pixels() {
    let skin = base_skin();
    let render = |ink: u32| {
        let mut canvas = Canvas::new(60, 8);
        canvas.fill_rect(Rect::new(0, 0, 60, 8), MENU_BG);
        canvas.text_masked(&skin, "stop", Rect::new(0, 1, 60, 6), ink);
        (0..8u32)
            .flat_map(|y| (0..60u32).map(move |x| (x, y)))
            .filter(|(x, y)| canvas.pixel(*x, *y) != MENU_BG)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        render(0xFF00_FF00),
        render(0xFF80_8080),
        "the enabled and greyed-out versions should differ only in colour"
    );
}

#[test]
fn masked_text_is_clipped_to_its_rectangle() {
    let skin = base_skin();
    let mut canvas = Canvas::new(60, 8);
    canvas.fill_rect(Rect::new(0, 0, 60, 8), MENU_BG);
    // Room for three glyphs only.
    canvas.text_masked(&skin, "abcdefghij", Rect::new(0, 1, 15, 6), INK);
    let beyond = (0..8u32)
        .flat_map(|y| (15..60u32).map(move |x| (x, y)))
        .filter(|(x, y)| canvas.pixel(*x, *y) != MENU_BG)
        .count();
    assert_eq!(beyond, 0, "text ran past the rectangle it was given");
}

#[test]
fn masked_text_off_the_edge_of_the_canvas_does_not_panic() {
    let skin = base_skin();
    let mut canvas = Canvas::new(20, 8);
    canvas.text_masked(&skin, "overflowing", Rect::new(-10, -4, 200, 6), INK);
    canvas.text_masked(&skin, "overflowing", Rect::new(18, 6, 200, 6), INK);
}

#[test]
fn a_skin_with_no_font_sheet_draws_nothing_rather_than_panicking() {
    let mut buf = Vec::new();
    {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        w.start_file::<_, ()>("MAIN.BMP", zip::write::SimpleFileOptions::default())
            .unwrap();
        let mut bmp = vec![0u8; 14 + 40];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&1i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&[0, 0, 0, 0]);
        std::io::Write::write_all(&mut w, &bmp).unwrap();
        w.finish().unwrap();
    }
    let skin = Skin::from_archive(&buf, "no-font".into()).unwrap();
    let mut canvas = Canvas::new(40, 8);
    canvas.fill_rect(Rect::new(0, 0, 40, 8), MENU_BG);
    canvas.text_masked(&skin, "nothing", Rect::new(0, 1, 40, 6), INK);
    assert!(canvas.pixels.iter().all(|p| *p == MENU_BG));
}
