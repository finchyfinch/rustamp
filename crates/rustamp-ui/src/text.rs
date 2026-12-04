//! Text in an embedded TrueType font, drawn at the screen's full resolution.
//!
//! The skin's bitmap font — 5x6 capitals, no accents — is right for the
//! player's chrome and no good for editing a tag, where you need to see the
//! case of what you type. This draws Liberation Sans instead, which is
//! metric-compatible with Arial, the font Winamp's own dialogs used. It goes
//! straight into the window's surface after the skin has been scaled up, so
//! it is sharp at 1x, 2x or 3x rather than a small font magnified.
//!
//! Sizes are in skin pixels, multiplied by the window's scale when drawn. The
//! rasteriser does no hinting, so advance widths are exactly proportional to
//! size, and a layout measured once in skin pixels holds at every scale.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use fontdue::{Font, FontSettings, Metrics};

const FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/LiberationSans-Regular.ttf");

/// A rectangle in surface pixels, as edges: `x0..x1` by `y0..y1`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PxRect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> PxRect {
        PxRect {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

/// A window's pixels at full resolution, ready to present.
pub struct Surface<'a> {
    pub pixels: &'a mut [u32],
    pub width: u32,
    pub height: u32,
}

impl Surface<'_> {
    /// Fill `rect`, clipped to the surface.
    pub fn fill(&mut self, rect: PxRect, argb: u32) {
        let x0 = rect.x0.max(0);
        let y0 = rect.y0.max(0);
        let x1 = rect.x1.min(self.width as i32);
        let y1 = rect.y1.min(self.height as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                if let Some(px) = self
                    .pixels
                    .get_mut((y as u32 * self.width + x as u32) as usize)
                {
                    *px = argb;
                }
            }
        }
    }
}

/// Mix `src` over `dst` by `coverage` (0..=255), ignoring alpha.
fn blend(dst: u32, src: u32, coverage: u8) -> u32 {
    let a = coverage as u32;
    let channel = |shift: u32| {
        let s = (src >> shift) & 0xFF;
        let d = (dst >> shift) & 0xFF;
        (s * a + d * (255 - a) + 127) / 255
    };
    0xFF00_0000 | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Rasterised glyphs, keyed by character and size in 1/64ths of a pixel.
type GlyphCache = HashMap<(char, u32), (Metrics, Vec<u8>)>;

pub struct TextFont {
    font: Font,
    glyphs: Mutex<GlyphCache>,
}

impl TextFont {
    /// The font compiled into the binary.
    pub fn embedded() -> &'static TextFont {
        static FONT: OnceLock<TextFont> = OnceLock::new();
        FONT.get_or_init(|| {
            TextFont::from_bytes(FONT_BYTES).expect("the embedded font is a valid TrueType file")
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<TextFont> {
        let font = Font::from_bytes(bytes, FontSettings::default()).ok()?;
        Some(TextFont {
            font,
            glyphs: Mutex::new(HashMap::new()),
        })
    }

    /// How far the baseline sits below the top of a line, at `px`.
    pub fn ascent(&self, px: f32) -> f32 {
        self.font
            .horizontal_line_metrics(px)
            .map_or(px * 0.8, |m| m.ascent)
    }

    /// How far the lowest descender reaches below the baseline, at `px`, as
    /// a negative number.
    pub fn descent(&self, px: f32) -> f32 {
        self.font
            .horizontal_line_metrics(px)
            .map_or(px * -0.2, |m| m.descent)
    }

    /// The width of `text` at `px`.
    pub fn width(&self, text: &str, px: f32) -> f32 {
        text.chars()
            .map(|c| self.font.metrics(c, px).advance_width)
            .sum()
    }

    /// The x position of every character boundary in `text` at `px`: one
    /// more than there are characters, starting at zero.
    pub fn boundaries(&self, text: &str, px: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(text.len() + 1);
        let mut x = 0.0;
        out.push(x);
        for c in text.chars() {
            x += self.font.metrics(c, px).advance_width;
            out.push(x);
        }
        out
    }

    /// The character boundary nearest `x`, as a character index — where a
    /// click at `x` should put the caret.
    pub fn index_at(&self, text: &str, px: f32, x: f32) -> usize {
        let boundaries = self.boundaries(text, px);
        let mut best = 0;
        for (i, b) in boundaries.iter().enumerate() {
            if (b - x).abs() < (boundaries[best] - x).abs() {
                best = i;
            }
        }
        best
    }

    /// Draw `text` with its left edge at `x` and its baseline at `baseline`,
    /// painting only inside `clip`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        surface: &mut Surface,
        text: &str,
        px: f32,
        x: f32,
        baseline: f32,
        argb: u32,
        clip: PxRect,
    ) {
        let mut glyphs = self.glyphs.lock().unwrap_or_else(|e| e.into_inner());
        let mut pen = x;
        for c in text.chars() {
            let (metrics, coverage) = glyphs
                .entry((c, (px * 64.0) as u32))
                .or_insert_with(|| self.font.rasterize(c, px));
            // Whole-pixel placement keeps the strokes crisp.
            let left = (pen + metrics.xmin as f32).round() as i32;
            let top = (baseline - metrics.ymin as f32 - metrics.height as f32).round() as i32;
            for gy in 0..metrics.height {
                for gx in 0..metrics.width {
                    let cover = coverage[gy * metrics.width + gx];
                    let (dx, dy) = (left + gx as i32, top + gy as i32);
                    if cover == 0
                        || !clip.contains(dx, dy)
                        || dx < 0
                        || dy < 0
                        || dx >= surface.width as i32
                        || dy >= surface.height as i32
                    {
                        continue;
                    }
                    let i = (dy as u32 * surface.width + dx as u32) as usize;
                    if let Some(px) = surface.pixels.get_mut(i) {
                        *px = blend(*px, argb, cover);
                    }
                }
            }
            pen += metrics.advance_width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: u32 = 0xFF00_0000;
    const INK: u32 = 0xFFFF_FFFF;

    fn render(text: &str, w: u32, h: u32, clip: PxRect) -> Vec<u32> {
        let mut pixels = vec![BG; (w * h) as usize];
        let mut surface = Surface {
            pixels: &mut pixels,
            width: w,
            height: h,
        };
        let font = TextFont::embedded();
        font.draw(&mut surface, text, 18.0, 2.0, font.ascent(18.0), INK, clip);
        pixels
    }

    #[test]
    fn the_embedded_font_loads() {
        let font = TextFont::embedded();
        assert!(font.ascent(18.0) > 10.0 && font.ascent(18.0) < 18.0);
    }

    #[test]
    fn it_is_proportional_rather_than_monospaced() {
        let font = TextFont::embedded();
        assert!(font.width("WWWW", 18.0) > font.width("iiii", 18.0) * 2.0);
    }

    #[test]
    fn widths_scale_exactly_with_size() {
        // What lets a layout measured in skin pixels hold at every scale.
        let font = TextFont::embedded();
        let text = "Delia Derbyshire";
        let ratio = font.width(text, 27.0) / font.width(text, 9.0);
        assert!((ratio - 3.0).abs() < 1e-3, "ratio {ratio}");
    }

    #[test]
    fn boundaries_rise_from_zero_to_the_full_width() {
        let font = TextFont::embedded();
        let b = font.boundaries("Tardis", 18.0);
        assert_eq!(b.len(), 7);
        assert_eq!(b[0], 0.0);
        assert!(b.windows(2).all(|w| w[1] > w[0]));
        assert!((b[6] - font.width("Tardis", 18.0)).abs() < 1e-3);
    }

    #[test]
    fn a_click_lands_on_the_nearest_boundary() {
        let font = TextFont::embedded();
        let b = font.boundaries("abc", 18.0);
        assert_eq!(font.index_at("abc", 18.0, -5.0), 0);
        assert_eq!(font.index_at("abc", 18.0, b[1] + 0.2), 1);
        assert_eq!(font.index_at("abc", 18.0, b[2] - 0.2), 2);
        assert_eq!(font.index_at("abc", 18.0, 1_000.0), 3);
    }

    #[test]
    fn upper_and_lower_case_look_different() {
        // The whole point: the skin font draws both the same.
        let clip = PxRect::new(0, 0, 40, 24);
        assert_ne!(render("a", 40, 24, clip), render("A", 40, 24, clip));
    }

    #[test]
    fn accented_letters_are_drawn() {
        let clip = PxRect::new(0, 0, 40, 24);
        let plain = render("e", 40, 24, clip);
        let accented = render("\u{e9}", 40, 24, clip);
        assert_ne!(plain, accented, "the accent is missing");
    }

    #[test]
    fn nothing_is_painted_outside_the_clip() {
        let clip = PxRect::new(0, 0, 10, 24);
        let pixels = render("Mezzanine", 80, 24, clip);
        for y in 0..24u32 {
            for x in 10..80u32 {
                assert_eq!(pixels[(y * 80 + x) as usize], BG, "painted at ({x}, {y})");
            }
        }
        assert!(pixels.iter().any(|p| *p != BG), "nothing painted inside");
    }

    #[test]
    fn text_off_the_edge_of_the_surface_does_not_panic() {
        let mut pixels = vec![BG; 16];
        let mut surface = Surface {
            pixels: &mut pixels,
            width: 4,
            height: 4,
        };
        let big = PxRect::new(-100, -100, 1_000, 1_000);
        TextFont::embedded().draw(&mut surface, "Overflow", 30.0, -3.0, 2.0, INK, big);
    }

    #[test]
    fn blending_mixes_by_coverage() {
        assert_eq!(blend(0xFF00_0000, 0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(blend(0xFF00_0000, 0xFFFF_FFFF, 0), 0xFF00_0000);
        assert_eq!(blend(0xFF00_0000, 0xFFFF_FFFF, 128), 0xFF80_8080);
    }

    #[test]
    fn filling_is_clipped_to_the_surface() {
        let mut pixels = vec![BG; 16];
        let mut surface = Surface {
            pixels: &mut pixels,
            width: 4,
            height: 4,
        };
        surface.fill(PxRect::new(2, 2, 10, 10), INK);
        assert_eq!(pixels.iter().filter(|p| **p == INK).count(), 4);
    }
}
