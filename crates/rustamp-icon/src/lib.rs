//! RustAmp's application icon.
//!
//! The icon is drawn in code rather than shipped as a file, so there is no
//! binary asset to keep in step and nothing borrowed from Winamp's artwork:
//! it is a spectrum-analyser motif in the familiar green-to-red ramp.
//!
//! This lives in its own crate because three places need it and one of them
//! is a build script: the window icon (taskbar and Alt-Tab), the system tray,
//! and the `.ico` resource compiled into the Windows executable.

/// The size the tray and window icons are generated at.
pub const DEFAULT_SIZE: u32 = 32;

/// Sizes packed into the Windows `.ico`. Windows picks whichever it needs for
/// the taskbar, Alt-Tab, Explorer's various view modes and the title bar.
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 128];

/// Draw the icon as RGBA bytes, `size` x `size`, top-down.
///
/// Fully transparent outside the rounded square, so it sits well on any
/// panel colour.
pub fn rgba(size: u32) -> Vec<u8> {
    let size = size.max(8);
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let radius = s * 0.18;

    // Five bars of differing heights, drawn bottom-up.
    const HEIGHTS: [f32; 5] = [0.45, 0.75, 0.55, 0.9, 0.35];
    let margin = s * 0.16;
    let inner = s - margin * 2.0;
    let bar_pitch = inner / HEIGHTS.len() as f32;
    let bar_w = bar_pitch * 0.62;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let i = ((y * size + x) * 4) as usize;

            // Rounded-square background.
            if !inside_rounded_rect(fx, fy, s, radius) {
                continue;
            }
            px[i] = 24;
            px[i + 1] = 26;
            px[i + 2] = 34;
            px[i + 3] = 255;

            // Which bar, if any, is this column part of?
            let rel = fx - margin;
            if rel < 0.0 || rel >= inner {
                continue;
            }
            let bar = (rel / bar_pitch) as usize;
            let within = rel - bar as f32 * bar_pitch;
            if bar >= HEIGHTS.len() || within > bar_w {
                continue;
            }
            let bar_top = s - margin - inner * HEIGHTS[bar];
            if fy < bar_top || fy > s - margin {
                continue;
            }
            // Colour by height up the bar: red at the top, green at the base.
            let t = ((s - margin - fy) / (inner * HEIGHTS[bar])).clamp(0.0, 1.0);
            let (r, g, b) = ramp(t);
            px[i] = r;
            px[i + 1] = g;
            px[i + 2] = b;
            px[i + 3] = 255;
        }
    }
    px
}

fn inside_rounded_rect(x: f32, y: f32, size: f32, radius: f32) -> bool {
    let cx = x.clamp(radius, size - radius);
    let cy = y.clamp(radius, size - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}

/// Green (0.0) through amber to red (1.0), the classic analyser ramp.
fn ramp(t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        let k = t / 0.5;
        (
            (40.0 + k * 200.0) as u8,
            (210.0 - k * 30.0) as u8,
            (30.0 - k * 20.0) as u8,
        )
    } else {
        let k = (t - 0.5) / 0.5;
        (
            (240.0 - k * 5.0) as u8,
            (180.0 - k * 140.0) as u8,
            (10.0 + k * 6.0) as u8,
        )
    }
}

/// Convert RGBA to the ARGB32 big-endian layout StatusNotifierItem wants.
pub fn rgba_to_argb32(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for chunk in rgba.chunks_exact(4) {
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
    let mask_stride = ((size as usize + 31) / 32) * 4;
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
    fn the_icon_contains_the_analyser_colour_ramp() {
        let px = rgba(DEFAULT_SIZE);
        let mut greens = 0;
        let mut reds = 0;
        for p in px.chunks_exact(4) {
            if p[3] == 0 {
                continue;
            }
            if p[1] > 150 && p[0] < 150 {
                greens += 1;
            }
            if p[0] > 200 && p[1] < 120 {
                reds += 1;
            }
        }
        assert!(greens > 0, "no green in the icon");
        assert!(reds > 0, "no red in the icon");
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
            assert_eq!(ico[entry] as u32, *size, "entry {i} width");
            assert_eq!(ico[entry + 1] as u32, *size, "entry {i} height");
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

            let mask_stride = ((*size as usize + 31) / 32) * 4;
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
