//! RustAmp's application icon.
//!
//! The icon is drawn in code rather than shipped as a file, so there is no
//! binary asset to keep in step and nothing borrowed from Winamp's artwork:
//! a cream lightning bolt on a rounded tile that runs from orange to rust.
//! The Android launcher icon is the same drawing as a vector, in
//! `packaging/android/res/drawable/ic_launcher_*.xml`; [`BOLT`] and the
//! colours below are the source both follow.
//!
//! This lives in its own crate because three places need it and one of them
//! is a build script: the window icon (taskbar and Alt-Tab), the system tray,
//! and the `.ico` resource compiled into the Windows executable.

/// The size the tray and window icons are generated at.
pub const DEFAULT_SIZE: u32 = 32;

/// Sizes packed into the Windows `.ico`. Windows picks whichever it needs for
/// the taskbar, Alt-Tab, Explorer's various view modes and the title bar; 256
/// is what large desktop icons use on a scaled display.
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The bolt's outline as fractions of the tile, clockwise from the top left.
pub const BOLT: [(f32, f32); 7] = [
    (0.60, 0.08),
    (0.27, 0.54),
    (0.47, 0.54),
    (0.36, 0.92),
    (0.75, 0.42),
    (0.55, 0.42),
    (0.68, 0.08),
];

/// The tile's colour at its top and bottom edges.
pub const TILE_TOP: [u8; 3] = [240, 128, 52];
pub const TILE_BOTTOM: [u8; 3] = [138, 40, 18];
/// The bolt, its outline, and the shadow it casts down and to the right.
pub const BOLT_FILL: [u8; 3] = [255, 240, 205];
pub const BOLT_EDGE: [u8; 3] = [110, 30, 10];
const SHADOW: [u8; 3] = [40, 10, 0];
const SHADOW_ALPHA: f32 = 0.59;
const SHADOW_OFFSET: (f32, f32) = (0.025, 0.03);
/// Outline width and shadow softness, as fractions of the tile.
const EDGE_WIDTH: f32 = 1.0 / 64.0;
const SHADOW_SOFTNESS: f32 = 0.03;
const CORNER_RADIUS: f32 = 0.2;

/// Draw the icon as RGBA bytes, `size` x `size`, top-down.
///
/// Fully transparent outside the rounded square, so it sits well on any
/// panel colour. Each pixel is the average of a 4x4 grid of samples, which
/// keeps the bolt's diagonals smooth down to 16 pixels.
pub fn rgba(size: u32) -> Vec<u8> {
    const GRID: u32 = 4;
    let size = size.max(8);
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let mut sum = [0f32; 4];
            for sy in 0..GRID {
                for sx in 0..GRID {
                    // Sample position as a fraction of the tile.
                    let u = (x as f32 + (sx as f32 + 0.5) / GRID as f32) / s;
                    let v = (y as f32 + (sy as f32 + 0.5) / GRID as f32) / s;
                    if let Some(rgb) = sample(u, v, s) {
                        for c in 0..3 {
                            sum[c] += rgb[c];
                        }
                        sum[3] += 1.0;
                    }
                }
            }
            let i = ((y * size + x) * 4) as usize;
            if sum[3] > 0.0 {
                for c in 0..3 {
                    px[i + c] = (sum[c] / sum[3]).round() as u8;
                }
                px[i + 3] = (sum[3] / (GRID * GRID) as f32 * 255.0).round() as u8;
            }
        }
    }
    px
}

/// The colour at one point of the tile, or `None` outside it.
fn sample(u: f32, v: f32, size_px: f32) -> Option<[f32; 3]> {
    if !inside_rounded_rect(u, v, CORNER_RADIUS) {
        return None;
    }
    let mix = |a: [u8; 3], b: [u8; 3], t: f32| -> [f32; 3] {
        [0, 1, 2].map(|c| a[c] as f32 + (b[c] as f32 - a[c] as f32) * t)
    };
    let mut rgb = mix(TILE_TOP, TILE_BOTTOM, v);

    // The shadow: the bolt shifted down and right, softened by averaging a
    // few offsets around it.
    let mut shade = 0.0;
    const TAPS: [f32; 3] = [-1.0, 0.0, 1.0];
    for dy in TAPS {
        for dx in TAPS {
            let su = u - SHADOW_OFFSET.0 + dx * SHADOW_SOFTNESS / 2.0;
            let sv = v - SHADOW_OFFSET.1 + dy * SHADOW_SOFTNESS / 2.0;
            if inside_polygon(su, sv, &BOLT) {
                shade += 1.0;
            }
        }
    }
    let shade = shade / 9.0 * SHADOW_ALPHA;
    rgb = [0, 1, 2].map(|c| rgb[c] + (SHADOW[c] as f32 - rgb[c]) * shade);

    if inside_polygon(u, v, &BOLT) {
        // Keep the outline at least a third of a pixel so it never vanishes.
        let edge = EDGE_WIDTH.max(0.35 / size_px);
        let colour = if distance_to_outline(u, v, &BOLT) < edge {
            BOLT_EDGE
        } else {
            BOLT_FILL
        };
        rgb = colour.map(|c| c as f32);
    }
    Some(rgb)
}

fn inside_rounded_rect(x: f32, y: f32, radius: f32) -> bool {
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return false;
    }
    let cx = x.clamp(radius, 1.0 - radius);
    let cy = y.clamp(radius, 1.0 - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}

/// Even-odd point-in-polygon test.
fn inside_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn distance_to_outline(x: f32, y: f32, points: &[(f32, f32)]) -> f32 {
    let mut best = f32::MAX;
    for i in 0..points.len() {
        let (ax, ay) = points[i];
        let (bx, by) = points[(i + 1) % points.len()];
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (px, py) = (ax + t * dx - x, ay + t * dy - y);
        best = best.min((px * px + py * py).sqrt());
    }
    best
}

/// Convert RGBA to the ARGB32 big-endian layout StatusNotifierItem wants.
pub fn rgba_to_argb32(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for chunk in rgba.as_chunks::<4>().0 {
        out.push(chunk[3]); // A
        out.push(chunk[0]); // R
        out.push(chunk[1]); // G
        out.push(chunk[2]); // B
    }
    out
}

/// Encode the icon as a Windows `.ico` containing [`ICO_SIZES`].
///
/// Each entry is a 32-bit BGRA DIB rather than a PNG, which every version of
/// Windows understands without needing a PNG encoder in the build.
pub fn ico() -> Vec<u8> {
    ico_with_sizes(&ICO_SIZES)
}

/// Encode an `.ico` containing exactly the sizes given.
pub fn ico_with_sizes(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|s| (*s, dib(*s))).collect();

    const DIR_HEADER: usize = 6;
    const DIR_ENTRY: usize = 16;
    let mut out = Vec::new();

    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // 1 = icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());

    // ICONDIRENTRY for each image, then the image data.
    let mut offset = DIR_HEADER + DIR_ENTRY * images.len();
    for (size, data) in &images {
        // 256 is stored as 0; we never go that large, but be correct anyway.
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // palette size (0 = no palette)
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    out
}

/// One icon image: a BITMAPINFOHEADER with doubled height, BGRA rows bottom
/// up, then the 1-bit AND mask that the format still requires.
fn dib(size: u32) -> Vec<u8> {
    let px = rgba(size);
    let mut out = Vec::new();

    out.extend_from_slice(&40u32.to_le_bytes()); // header size
    out.extend_from_slice(&(size as i32).to_le_bytes()); // width
                                                         // Height covers the colour data *and* the mask, so it is doubled.
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&0u32.to_le_bytes()); // image size (0 is fine)
    out.extend_from_slice(&0i32.to_le_bytes()); // x pixels per metre
    out.extend_from_slice(&0i32.to_le_bytes()); // y pixels per metre
    out.extend_from_slice(&0u32.to_le_bytes()); // colours used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colours

    // BGRA, bottom-up.
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.push(px[i + 2]); // B
            out.push(px[i + 1]); // G
            out.push(px[i]); // R
            out.push(px[i + 3]); // A
        }
    }

    // The AND mask is ignored for 32-bit icons but must be present and
    // correctly sized; zeroed means "use the alpha channel".
    let mask_stride = (size as usize).div_ceil(32) * 4;
    out.extend(std::iter::repeat_n(0u8, mask_stride * size as usize));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(b: &[u8], o: usize) -> u16 {
        u16::from_le_bytes([b[o], b[o + 1]])
    }

    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    }

    #[test]
    fn the_icon_is_the_size_asked_for() {
        for size in [8u32, 16, 22, 32, 48, 64, 128, 256] {
            assert_eq!(rgba(size).len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn the_icon_centre_is_opaque_and_the_corners_are_not() {
        let size = DEFAULT_SIZE;
        let px = rgba(size);
        let centre = (((size / 2) * size + size / 2) * 4) as usize;
        assert_eq!(px[centre + 3], 255, "the centre should be opaque");
        assert_eq!(px[3], 0, "top-left corner should be transparent");
        let top_right = ((size - 1) * 4 + 3) as usize;
        assert_eq!(px[top_right], 0, "top-right corner should be transparent");
    }

    #[test]
    fn the_icon_is_an_orange_tile_with_a_cream_bolt() {
        let size = 128;
        let px = rgba(size);
        let at = |u: f32, v: f32| {
            let i = (((v * size as f32) as u32 * size + (u * size as f32) as u32) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        // Middle of the bolt's upper stroke.
        let bolt = at(0.58, 0.2);
        assert!(bolt[0] > 240 && bolt[1] > 220 && bolt[2] > 180, "{bolt:?}");
        // Plain tile near the top left: orange.
        let tile = at(0.15, 0.3);
        assert!(tile[0] > 200 && tile[1] < 140 && tile[2] < 80, "{tile:?}");
    }

    #[test]
    fn argb_conversion_reorders_channels_and_keeps_the_length() {
        assert_eq!(rgba_to_argb32(&[255, 0, 0, 255]), vec![255, 255, 0, 0]);
        let px = rgba(16);
        assert_eq!(rgba_to_argb32(&px).len(), px.len());
    }

    #[test]
    fn the_ico_header_declares_every_image() {
        let ico = ico();
        assert_eq!(u16_at(&ico, 0), 0, "reserved field");
        assert_eq!(u16_at(&ico, 2), 1, "type 1 = icon");
        assert_eq!(u16_at(&ico, 4) as usize, ICO_SIZES.len());
    }

    #[test]
    fn every_ico_entry_points_at_data_inside_the_file() {
        let ico = ico();
        let count = u16_at(&ico, 4) as usize;
        for i in 0..count {
            let entry = 6 + i * 16;
            let length = u32_at(&ico, entry + 8) as usize;
            let offset = u32_at(&ico, entry + 12) as usize;
            assert!(
                offset + length <= ico.len(),
                "entry {i} runs past the end of the file"
            );
            assert!(offset >= 6 + count * 16, "entry {i} overlaps the directory");
        }
    }

    #[test]
    fn ico_entries_record_the_sizes_they_contain() {
        let ico = ico();
        for (i, size) in ICO_SIZES.iter().enumerate() {
            let entry = 6 + i * 16;
            // The directory stores 256 as 0.
            let stored = if *size >= 256 { 0 } else { *size };
            assert_eq!(ico[entry] as u32, stored, "entry {i} width");
            assert_eq!(ico[entry + 1] as u32, stored, "entry {i} height");
            assert_eq!(u16_at(&ico, entry + 6), 32, "entry {i} should be 32-bit");
        }
    }

    #[test]
    fn each_ico_image_is_a_dib_with_doubled_height_and_a_mask() {
        let ico = ico();
        for (i, size) in ICO_SIZES.iter().enumerate() {
            let entry = 6 + i * 16;
            let offset = u32_at(&ico, entry + 12) as usize;
            let length = u32_at(&ico, entry + 8) as usize;

            assert_eq!(u32_at(&ico, offset), 40, "BITMAPINFOHEADER size");
            assert_eq!(u32_at(&ico, offset + 4), *size, "width");
            assert_eq!(u32_at(&ico, offset + 8), size * 2, "doubled height");

            let mask_stride = (*size as usize).div_ceil(32) * 4;
            let expected = 40 + (size * size * 4) as usize + mask_stride * *size as usize;
            assert_eq!(length, expected, "size {size} image length");
        }
    }

    #[test]
    fn ico_pixels_are_bgra_and_stored_bottom_up() {
        // A single 16px image is enough to check the byte order.
        let ico = ico_with_sizes(&[16]);
        let offset = u32_at(&ico, 6 + 12) as usize;
        let px = rgba(16);
        // The first stored row is the image's bottom row.
        let bottom_row = (15 * 16 * 4) as usize;
        let first = offset + 40;
        assert_eq!(ico[first], px[bottom_row + 2], "B");
        assert_eq!(ico[first + 1], px[bottom_row + 1], "G");
        assert_eq!(ico[first + 2], px[bottom_row], "R");
        assert_eq!(ico[first + 3], px[bottom_row + 3], "A");
    }

    #[test]
    fn an_ico_can_be_built_with_a_single_size() {
        let ico = ico_with_sizes(&[48]);
        assert_eq!(u16_at(&ico, 4), 1);
        assert_eq!(ico[6], 48);
    }
}
