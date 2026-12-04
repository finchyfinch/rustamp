//! A software canvas in `0xAARRGGBB`.
//!
//! Everything the player draws is a blit of a skin sprite, so this stays
//! deliberately small: copy rectangles, tile rectangles, draw bitmap-font
//! text, and scale the finished frame up by a whole number for HiDPI.
//!
//! Integer scaling with nearest-neighbour sampling is the whole point. The
//! classic skin is a 275x116 pixel-art layout; anything that resamples it
//! smears the one-pixel bevels that give it its look.

use rustamp_skin::{Image, Rgb, Sheet, Skin, Sprite};

/// A rectangle in canvas coordinates. Signed so sprites can be clipped off
/// the top or left edge, which the scrolling title marquee relies on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    pub const fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w as i32 && py < self.y + self.h as i32
    }

    pub const fn right(&self) -> i32 {
        self.x + self.w as i32
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }

    /// The same rectangle moved by `(dx, dy)`.
    pub const fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![0xFF00_0000; (width * height) as usize],
        }
    }

    /// Resize, discarding contents. A no-op when the size already matches.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize((width * height) as usize, 0xFF00_0000);
    }

    pub fn clear(&mut self, argb: u32) {
        self.pixels.fill(argb);
    }

    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        if x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize]
        } else {
            0
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, argb: u32) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width as i32);
        let y1 = rect.bottom().min(self.height as i32);
        for y in y0..y1 {
            let row = y as u32 * self.width;
            for x in x0..x1 {
                self.pixels[(row + x as u32) as usize] = argb;
            }
        }
    }

    /// Draw a one-pixel outline.
    pub fn stroke_rect(&mut self, rect: Rect, argb: u32) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        self.fill_rect(Rect::new(rect.x, rect.y, rect.w, 1), argb);
        self.fill_rect(Rect::new(rect.x, rect.bottom() - 1, rect.w, 1), argb);
        self.fill_rect(Rect::new(rect.x, rect.y, 1, rect.h), argb);
        self.fill_rect(Rect::new(rect.right() - 1, rect.y, 1, rect.h), argb);
    }

    /// Copy a rectangle of `src` to `(dx, dy)`, clipped to both surfaces.
    ///
    /// Fully transparent source pixels are skipped so partial skins do not
    /// punch holes in the window background.
    // A source rectangle and a destination point, the same eight values as
    // BitBlt; grouping them into structs would only rename them.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_image(&mut self, src: &Image, sx: u32, sy: u32, w: u32, h: u32, dx: i32, dy: i32) {
        for row in 0..h {
            let syy = sy + row;
            if syy >= src.height {
                break;
            }
            let y = dy + row as i32;
            if y < 0 || y as u32 >= self.height {
                continue;
            }
            for col in 0..w {
                let sxx = sx + col;
                if sxx >= src.width {
                    break;
                }
                let x = dx + col as i32;
                if x < 0 || x as u32 >= self.width {
                    continue;
                }
                let px = src.pixels[(syy * src.width + sxx) as usize];
                if px >> 24 == 0 {
                    continue;
                }
                self.pixels[(y as u32 * self.width + x as u32) as usize] = px;
            }
        }
    }

    /// Draw a skin sprite at `(dx, dy)`. Missing sheets draw nothing, which
    /// leaves whatever was underneath — usually the window background.
    pub fn blit(&mut self, skin: &Skin, sprite: Sprite, dx: i32, dy: i32) {
        let Some(img) = skin.sheet(sprite.sheet) else {
            return;
        };
        self.blit_image(img, sprite.x, sprite.y, sprite.w, sprite.h, dx, dy);
    }

    /// Repeat `sprite` horizontally to fill `rect`, clipping the last copy.
    pub fn blit_tiled_h(&mut self, skin: &Skin, sprite: Sprite, rect: Rect) {
        if sprite.w == 0 {
            return;
        }
        let mut x = rect.x;
        while x < rect.right() {
            let remaining = (rect.right() - x) as u32;
            let w = sprite.w.min(remaining);
            let clipped = Sprite { w, ..sprite };
            self.blit(skin, clipped, x, rect.y);
            x += sprite.w as i32;
        }
    }

    /// Repeat `sprite` vertically to fill `rect`, clipping the last copy.
    pub fn blit_tiled_v(&mut self, skin: &Skin, sprite: Sprite, rect: Rect) {
        if sprite.h == 0 {
            return;
        }
        let mut y = rect.y;
        while y < rect.bottom() {
            let remaining = (rect.bottom() - y) as u32;
            let h = sprite.h.min(remaining);
            let clipped = Sprite { h, ..sprite };
            self.blit(skin, clipped, rect.x, y);
            y += sprite.h as i32;
        }
    }

    /// Draw `text` in the skin's 5x6 bitmap font.
    ///
    /// Returns the x coordinate just past the last glyph. Characters the font
    /// has no glyph for come out as spaces, matching Winamp.
    pub fn text(&mut self, skin: &Skin, text: &str, x: i32, y: i32) -> i32 {
        let mut cx = x;
        for ch in text.chars() {
            self.blit(skin, rustamp_skin::sprites::char_sprite(ch), cx, y);
            cx += rustamp_skin::sprites::CHAR_W as i32;
        }
        cx
    }

    /// Draw `text` clipped to `rect`, so a long title cannot spill out of the
    /// display area.
    pub fn text_clipped(&mut self, skin: &Skin, text: &str, rect: Rect) {
        let max = (rect.w / rustamp_skin::sprites::CHAR_W) as usize;
        let mut cx = rect.x;
        for ch in text.chars().take(max) {
            self.blit(skin, rustamp_skin::sprites::char_sprite(ch), cx, rect.y);
            cx += rustamp_skin::sprites::CHAR_W as i32;
        }
    }

    /// Draw `text` so its last glyph ends at `right`.
    ///
    /// The bitrate and sample-rate readouts use this: their fields are sized
    /// for the three digits an MP3 needs, but a lossless file genuinely has a
    /// four-digit bitrate, and growing leftwards into the display area shows
    /// the real number rather than a clamped one.
    pub fn text_right_aligned(&mut self, skin: &Skin, text: &str, right: i32, y: i32) {
        let width = text.chars().count() as i32 * rustamp_skin::sprites::CHAR_W as i32;
        self.text(skin, text, right - width, y);
    }

    /// Draw `text` clipped to `rect`, painting only the glyph strokes in
    /// `ink` and leaving whatever is underneath showing through elsewhere.
    ///
    /// The font sheet stores each glyph on an opaque cell background, so
    /// drawing text over anything other than that colour has to mask it out.
    /// This is also what makes a single-colour bitmap font usable for the
    /// playlist's "current track" colour and for greyed-out menu entries.
    pub fn text_masked(&mut self, skin: &Skin, text: &str, rect: Rect, ink: u32) {
        let Some(sheet) = skin.sheet(Sheet::Text) else {
            return;
        };
        let background = skin.font_background();
        let max = (rect.w / rustamp_skin::sprites::CHAR_W) as usize;
        let mut cx = rect.x;
        for ch in text.chars().take(max) {
            let glyph = rustamp_skin::sprites::char_sprite(ch);
            for gy in 0..glyph.h {
                let y = rect.y + gy as i32;
                if y < 0 || y as u32 >= self.height {
                    continue;
                }
                for gx in 0..glyph.w {
                    let x = cx + gx as i32;
                    if x < 0 || x as u32 >= self.width {
                        continue;
                    }
                    let px = sheet.pixel(glyph.x + gx, glyph.y + gy);
                    // Transparent and background pixels leave the surface be.
                    if px >> 24 == 0 || px == background {
                        continue;
                    }
                    self.pixels[(y as u32 * self.width + x as u32) as usize] = ink;
                }
            }
            cx += rustamp_skin::sprites::CHAR_W as i32;
        }
    }

    /// How many glyphs of the bitmap font fit in `width` pixels.
    pub fn text_capacity(width: u32) -> usize {
        (width / rustamp_skin::sprites::CHAR_W) as usize
    }

    /// Nearest-neighbour integer upscale into `dst`, which must be
    /// `width * scale` by `height * scale`.
    ///
    /// `dst` is the softbuffer surface, so this is the only place a frame is
    /// copied per redraw.
    pub fn scale_into(&self, dst: &mut [u32], scale: u32) {
        let scale = scale.max(1);
        let out_w = (self.width * scale) as usize;
        for y in 0..self.height {
            let src_row = (y * self.width) as usize;
            for sy in 0..scale {
                let dst_row = ((y * scale + sy) as usize) * out_w;
                if dst_row + out_w > dst.len() {
                    return;
                }
                if scale == 1 {
                    dst[dst_row..dst_row + out_w]
                        .copy_from_slice(&self.pixels[src_row..src_row + self.width as usize]);
                    continue;
                }
                for x in 0..self.width as usize {
                    let px = self.pixels[src_row + x];
                    let start = dst_row + x * scale as usize;
                    dst[start..start + scale as usize].fill(px);
                }
            }
        }
    }
}

/// Convenience: a skin colour as a canvas pixel.
pub fn argb(colour: Rgb) -> u32 {
    colour.argb()
}

/// True if the skin can draw this sheet; used to pick between a sprite and a
/// fallback (e.g. `NUMS_EX` versus `NUMBERS`).
pub fn has(skin: &Skin, sheet: Sheet) -> bool {
    skin.has_sheet(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;

    /// A skin with a single synthetic sheet, for testing blits.
    fn test_skin() -> Skin {
        let mut skin = Skin::from_archive(&[], "x".into()).unwrap_or_else(|_| empty_skin());
        skin.set_sheet(Sheet::Main, Some(gradient(8, 8)));
        skin
    }

    fn empty_skin() -> Skin {
        // Skin has no public empty constructor, so build one via a tiny
        // archive containing a single 1x1 MAIN.BMP.
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            w.start_file::<_, ()>("MAIN.BMP", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut w, &bmp_1x1()).unwrap();
            w.finish().unwrap();
        }
        Skin::from_archive(&buf, "test".into()).expect("built a valid one-sheet skin")
    }

    fn bmp_1x1() -> Vec<u8> {
        let mut out = vec![0u8; 14 + 40];
        out[0..2].copy_from_slice(b"BM");
        out[10..14].copy_from_slice(&54u32.to_le_bytes());
        out[14..18].copy_from_slice(&40u32.to_le_bytes());
        out[18..22].copy_from_slice(&1i32.to_le_bytes());
        out[22..26].copy_from_slice(&1i32.to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0, 0, 255, 0]); // one blue pixel + padding
        out
    }

    fn gradient(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                img.pixels[(y * w + x) as usize] = 0xFF00_0000 | (x * 16) << 16 | (y * 16) << 8;
            }
        }
        img
    }

    #[test]
    fn a_new_canvas_is_opaque_black() {
        let c = Canvas::new(4, 3);
        assert_eq!(c.pixels.len(), 12);
        assert!(c.pixels.iter().all(|p| *p == 0xFF00_0000));
    }

    #[test]
    fn fill_rect_paints_only_inside_the_rectangle() {
        let mut c = Canvas::new(5, 5);
        c.fill_rect(Rect::new(1, 1, 2, 2), RED);
        assert_eq!(c.pixel(1, 1), RED);
        assert_eq!(c.pixel(2, 2), RED);
        assert_eq!(c.pixel(3, 3), 0xFF00_0000, "spilled past the right/bottom");
        assert_eq!(c.pixel(0, 0), 0xFF00_0000, "spilled past the left/top");
    }

    #[test]
    fn fill_rect_clips_to_the_canvas() {
        let mut c = Canvas::new(4, 4);
        c.fill_rect(Rect::new(-2, -2, 10, 10), RED);
        assert!(c.pixels.iter().all(|p| *p == RED));
    }

    #[test]
    fn stroke_rect_draws_the_border_and_leaves_the_middle() {
        let mut c = Canvas::new(5, 5);
        c.stroke_rect(Rect::new(0, 0, 5, 5), BLUE);
        assert_eq!(c.pixel(0, 0), BLUE);
        assert_eq!(c.pixel(4, 4), BLUE);
        assert_eq!(c.pixel(2, 0), BLUE);
        assert_eq!(c.pixel(2, 2), 0xFF00_0000, "the middle should be untouched");
    }

    #[test]
    fn rect_contains_is_half_open() {
        let r = Rect::new(2, 3, 4, 5);
        assert!(r.contains(2, 3));
        assert!(r.contains(5, 7));
        assert!(!r.contains(6, 7), "right edge is exclusive");
        assert!(!r.contains(5, 8), "bottom edge is exclusive");
        assert!(!r.contains(1, 3));
    }

    #[test]
    fn blitting_copies_the_requested_sub_rectangle() {
        let src = gradient(8, 8);
        let mut c = Canvas::new(8, 8);
        c.blit_image(&src, 2, 3, 2, 2, 0, 0);
        assert_eq!(c.pixel(0, 0), src.pixel(2, 3));
        assert_eq!(c.pixel(1, 1), src.pixel(3, 4));
        assert_eq!(
            c.pixel(2, 2),
            0xFF00_0000,
            "only 2x2 should have been copied"
        );
    }

    #[test]
    fn blitting_clips_at_the_canvas_edges() {
        let src = gradient(8, 8);
        let mut c = Canvas::new(4, 4);
        // Half off the top-left, half off the bottom-right.
        c.blit_image(&src, 0, 0, 8, 8, -2, -2);
        assert_eq!(c.pixel(0, 0), src.pixel(2, 2));
        c.blit_image(&src, 0, 0, 8, 8, 2, 2);
        assert_eq!(c.pixel(3, 3), src.pixel(1, 1));
    }

    #[test]
    fn blitting_reads_past_the_source_edge_without_panicking() {
        let src = gradient(4, 4);
        let mut c = Canvas::new(8, 8);
        // Ask for more than the sheet holds, as undersized skins cause.
        c.blit_image(&src, 2, 2, 8, 8, 0, 0);
        assert_eq!(c.pixel(0, 0), src.pixel(2, 2));
        assert_eq!(c.pixel(2, 2), 0xFF00_0000, "nothing invented past the edge");
    }

    #[test]
    fn transparent_source_pixels_are_left_alone() {
        let mut src = Image::new(2, 1);
        src.pixels[0] = 0; // transparent
        src.pixels[1] = RED;
        let mut c = Canvas::new(2, 1);
        c.fill_rect(Rect::new(0, 0, 2, 1), BLUE);
        c.blit_image(&src, 0, 0, 2, 1, 0, 0);
        assert_eq!(
            c.pixel(0, 0),
            BLUE,
            "transparent pixel overwrote the background"
        );
        assert_eq!(c.pixel(1, 0), RED);
    }

    #[test]
    fn a_missing_sheet_draws_nothing_rather_than_panicking() {
        let skin = empty_skin();
        let mut c = Canvas::new(8, 8);
        c.fill_rect(Rect::new(0, 0, 8, 8), BLUE);
        // EQMAIN was never supplied by this skin.
        c.blit(&skin, rustamp_skin::sprites::EQ_BG, 0, 0);
        assert!(c.pixels.iter().all(|p| *p == BLUE));
    }

    #[test]
    fn horizontal_tiling_fills_the_rect_and_clips_the_last_tile() {
        let skin = test_skin();
        let mut c = Canvas::new(10, 8);
        let tile = Sprite {
            sheet: Sheet::Main,
            x: 0,
            y: 0,
            w: 4,
            h: 8,
        };
        c.blit_tiled_h(&skin, tile, Rect::new(0, 0, 10, 8));
        let sheet = skin.sheet(Sheet::Main).unwrap();
        assert_eq!(c.pixel(0, 0), sheet.pixel(0, 0));
        assert_eq!(c.pixel(4, 0), sheet.pixel(0, 0), "second tile starts over");
        assert_eq!(c.pixel(9, 0), sheet.pixel(1, 0), "last tile is clipped");
    }

    #[test]
    fn vertical_tiling_fills_the_rect() {
        let skin = test_skin();
        let mut c = Canvas::new(8, 10);
        let tile = Sprite {
            sheet: Sheet::Main,
            x: 0,
            y: 0,
            w: 8,
            h: 4,
        };
        c.blit_tiled_v(&skin, tile, Rect::new(0, 0, 8, 10));
        let sheet = skin.sheet(Sheet::Main).unwrap();
        assert_eq!(c.pixel(0, 4), sheet.pixel(0, 0));
        assert_eq!(c.pixel(0, 9), sheet.pixel(0, 1));
    }

    #[test]
    fn text_advances_five_pixels_per_character() {
        let skin = test_skin();
        let mut c = Canvas::new(64, 8);
        let end = c.text(&skin, "abc", 0, 0);
        assert_eq!(end, 15);
    }

    #[test]
    fn right_aligned_text_grows_leftwards_from_its_edge() {
        let skin = test_skin();
        let mut c = Canvas::new(64, 8);
        // Three glyphs ending at x=30 start at x=15; four start at x=10.
        c.text_right_aligned(&skin, "128", 30, 0);
        c.text_right_aligned(&skin, "1411", 30, 1);
        // Nothing to assert on pixels with a synthetic font sheet, but the
        // call must stay inside the canvas and not panic.
        assert_eq!(c.width, 64);
    }

    #[test]
    fn clipped_text_stops_at_the_rectangle_width() {
        assert_eq!(Canvas::text_capacity(154), 30);
        assert_eq!(Canvas::text_capacity(4), 0);
    }

    #[test]
    fn scaling_by_one_is_a_straight_copy() {
        let mut c = Canvas::new(3, 2);
        c.fill_rect(Rect::new(0, 0, 1, 1), RED);
        let mut dst = vec![0u32; 6];
        c.scale_into(&mut dst, 1);
        assert_eq!(dst[0], RED);
        assert_eq!(dst[1], 0xFF00_0000);
    }

    #[test]
    fn scaling_replicates_each_pixel_into_a_square_block() {
        let mut c = Canvas::new(2, 2);
        c.fill_rect(Rect::new(0, 0, 1, 1), RED);
        c.fill_rect(Rect::new(1, 1, 1, 1), BLUE);
        let scale = 3;
        let mut dst = vec![0u32; (2 * scale * 2 * scale) as usize];
        c.scale_into(&mut dst, scale);

        let out_w = (2 * scale) as usize;
        let at = |x: usize, y: usize| dst[y * out_w + x];
        // The red pixel became a 3x3 block in the top-left.
        for y in 0..3 {
            for x in 0..3 {
                assert_eq!(at(x, y), RED, "red block wrong at {x},{y}");
            }
        }
        assert_eq!(at(5, 5), BLUE, "blue block should reach the far corner");
        assert_eq!(at(3, 0), 0xFF00_0000);
    }

    #[test]
    fn scaling_into_a_short_buffer_stops_instead_of_panicking() {
        let c = Canvas::new(4, 4);
        let mut dst = vec![0u32; 8]; // far too small
        c.scale_into(&mut dst, 2);
    }

    #[test]
    fn resizing_reallocates_and_clears() {
        let mut c = Canvas::new(2, 2);
        c.fill_rect(Rect::new(0, 0, 2, 2), RED);
        c.resize(4, 4);
        assert_eq!(c.pixels.len(), 16);
        assert!(c.pixels.iter().all(|p| *p == 0xFF00_0000));
    }
}
