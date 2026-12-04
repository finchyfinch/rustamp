//! A self-contained Windows BMP decoder.
//!
//! Winamp skins predate any notion of a well-behaved encoder. In the wild you
//! will find 1/4/8/16/24/32-bit files, both bottom-up and top-down, run-length
//! encoded with `BI_RLE8` / `BI_RLE4`, `BI_BITFIELDS` with arbitrary masks, and
//! a fair number that are simply truncated a few rows early. General-purpose
//! image crates reject several of those, so we decode them ourselves and treat
//! missing pixel data as transparent rather than as an error.

use crate::Image;

#[derive(Debug)]
pub enum BmpError {
    TooSmall,
    BadMagic,
    UnsupportedHeader(u32),
    UnsupportedDepth(u16),
    UnsupportedCompression(u32),
    ImplausibleDimensions(i32, i32),
}

impl std::fmt::Display for BmpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BmpError::TooSmall => write!(f, "file is too small to be a BMP"),
            BmpError::BadMagic => write!(f, "missing 'BM' signature"),
            BmpError::UnsupportedHeader(n) => write!(f, "unsupported DIB header size {n}"),
            BmpError::UnsupportedDepth(n) => write!(f, "unsupported bit depth {n}"),
            BmpError::UnsupportedCompression(n) => write!(f, "unsupported compression {n}"),
            BmpError::ImplausibleDimensions(w, h) => write!(f, "implausible dimensions {w}x{h}"),
        }
    }
}

impl std::error::Error for BmpError {}

/// No legitimate skin sheet is anywhere near this large; the cap stops a
/// corrupt header from turning into a multi-gigabyte allocation.
const MAX_DIM: i32 = 8192;

const BI_RGB: u32 = 0;
const BI_RLE8: u32 = 1;
const BI_RLE4: u32 = 2;
const BI_BITFIELDS: u32 = 3;

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn i32_at(b: &[u8], o: usize) -> i32 {
    u32_at(b, o) as i32
}

struct Header {
    width: i32,
    height: i32,
    top_down: bool,
    bpp: u16,
    compression: u32,
    palette_offset: usize,
    palette_entry: usize,
    palette_len: usize,
    masks: Option<[u32; 4]>,
}

fn parse_header(b: &[u8]) -> Result<Header, BmpError> {
    if b.len() < 26 {
        return Err(BmpError::TooSmall);
    }
    if &b[0..2] != b"BM" {
        return Err(BmpError::BadMagic);
    }
    let dib = u32_at(b, 14);
    let (width, height, bpp, compression, clr_used, entry) = match dib {
        // BITMAPCOREHEADER: 16-bit dimensions, 3-byte palette entries.
        12 => (
            u16_at(b, 18) as i32,
            u16_at(b, 20) as i32,
            u16_at(b, 24),
            BI_RGB,
            0u32,
            3usize,
        ),
        // BITMAPINFOHEADER and every later extension share this prefix.
        40 | 52 | 56 | 64 | 108 | 124 => {
            if b.len() < 14 + 40 {
                return Err(BmpError::TooSmall);
            }
            (
                i32_at(b, 18),
                i32_at(b, 22),
                u16_at(b, 28),
                u32_at(b, 30),
                u32_at(b, 46),
                4usize,
            )
        }
        other => return Err(BmpError::UnsupportedHeader(other)),
    };

    let top_down = height < 0;
    let height = height.abs();
    if width <= 0 || height <= 0 || width > MAX_DIM || height > MAX_DIM {
        return Err(BmpError::ImplausibleDimensions(width, height));
    }

    let masks = if compression == BI_BITFIELDS {
        // v1 headers store the masks immediately after the header; v4/v5 carry
        // them inside it (at a fixed offset) along with an alpha mask.
        let base = if dib >= 52 {
            14 + 40
        } else {
            14 + dib as usize
        };
        if b.len() < base + 12 {
            return Err(BmpError::TooSmall);
        }
        let alpha = if dib >= 56 && b.len() >= base + 16 {
            u32_at(b, base + 12)
        } else {
            0
        };
        Some([
            u32_at(b, base),
            u32_at(b, base + 4),
            u32_at(b, base + 8),
            alpha,
        ])
    } else {
        None
    };

    // BI_BITFIELDS v1 stores its masks between the header and the palette.
    let mask_bytes = if compression == BI_BITFIELDS && dib < 52 {
        12
    } else {
        0
    };
    let palette_offset = 14 + dib as usize + mask_bytes;
    let palette_len = if bpp <= 8 {
        let declared = clr_used as usize;
        if declared == 0 {
            1usize << bpp
        } else {
            declared.min(1usize << bpp)
        }
    } else {
        0
    };

    match compression {
        BI_RGB | BI_RLE8 | BI_RLE4 | BI_BITFIELDS => {}
        other => return Err(BmpError::UnsupportedCompression(other)),
    }
    match bpp {
        1 | 2 | 4 | 8 | 16 | 24 | 32 => {}
        other => return Err(BmpError::UnsupportedDepth(other)),
    }

    Ok(Header {
        width,
        height,
        top_down,
        bpp,
        compression,
        palette_offset,
        palette_entry: entry,
        palette_len,
        masks,
    })
}

fn read_palette(b: &[u8], h: &Header) -> Vec<u32> {
    let mut pal = Vec::with_capacity(h.palette_len.max(2));
    for i in 0..h.palette_len {
        let o = h.palette_offset + i * h.palette_entry;
        if o + 2 >= b.len() {
            break;
        }
        // Palette entries are stored BGR(A); the reserved byte is not alpha.
        pal.push(0xFF00_0000 | (b[o + 2] as u32) << 16 | (b[o + 1] as u32) << 8 | b[o] as u32);
    }
    // A short or absent palette is survivable: pad with opaque black so index
    // lookups stay in bounds instead of failing the whole sheet.
    while pal.len() < h.palette_len.max(2) {
        pal.push(0xFF00_0000);
    }
    pal
}

/// Number of bits to shift right, and the maximum value, for a channel mask.
fn mask_info(mask: u32) -> (u32, u32) {
    if mask == 0 {
        return (0, 0);
    }
    let shift = mask.trailing_zeros();
    (shift, mask >> shift)
}

fn scale_channel(value: u32, max: u32) -> u32 {
    if max == 0 {
        return 0;
    }
    // Widen to 8 bits with rounding, e.g. 5-bit 31 -> 255.
    ((value * 255 + max / 2) / max).min(255)
}

/// Decode a BMP into top-down ARGB pixels.
///
/// Pixel data that runs off the end of the buffer is left transparent, which
/// keeps truncated skin sheets usable instead of failing the whole skin.
pub fn decode(bytes: &[u8]) -> Result<Image, BmpError> {
    let h = parse_header(bytes)?;
    let palette = read_palette(bytes, &h);
    let w = h.width as usize;
    let ht = h.height as usize;
    let mut px = vec![0u32; w * ht];

    let data_start = if bytes.len() >= 14 {
        let declared = u32_at(bytes, 10) as usize;
        // Some skins carry a bogus pixel offset; fall back to just past the
        // palette when the declared value is obviously wrong.
        if declared >= h.palette_offset && declared <= bytes.len() {
            declared
        } else {
            (h.palette_offset + h.palette_len * h.palette_entry).min(bytes.len())
        }
    } else {
        return Err(BmpError::TooSmall);
    };
    let data = &bytes[data_start..];

    // Maps a source row to a destination row, honouring bottom-up storage.
    let row_of = |y: usize| if h.top_down { y } else { ht - 1 - y };

    match h.compression {
        BI_RLE8 | BI_RLE4 => decode_rle(data, &h, &palette, &mut px, row_of),
        _ => decode_raw(data, &h, &palette, &mut px, row_of),
    }

    Ok(Image {
        width: h.width as u32,
        height: h.height as u32,
        pixels: px,
    })
}

fn decode_raw(
    data: &[u8],
    h: &Header,
    palette: &[u32],
    px: &mut [u32],
    row_of: impl Fn(usize) -> usize,
) {
    let w = h.width as usize;
    let bpp = h.bpp as usize;
    let stride = (w * bpp).div_ceil(32) * 4;
    let (rs, rm, gs, gm, bs, bm, as_, am) = match h.masks {
        Some([r, g, b, a]) => {
            let (rs, rm) = mask_info(r);
            let (gs, gm) = mask_info(g);
            let (bs, bm) = mask_info(b);
            let (as_, am) = mask_info(a);
            (rs, rm, gs, gm, bs, bm, as_, am)
        }
        // Default channel layout for uncompressed 16-bit is X1R5G5B5.
        None if bpp == 16 => (10, 31, 5, 31, 0, 31, 0, 0),
        None => (16, 255, 8, 255, 0, 255, 24, 255),
    };

    for y in 0..h.height as usize {
        let row = y * stride;
        if row >= data.len() {
            break; // truncated file: leave the remaining rows transparent
        }
        let dst = row_of(y) * w;
        for x in 0..w {
            let argb = match bpp {
                1 | 2 | 4 | 8 => {
                    let per_byte = 8 / bpp;
                    let o = row + x / per_byte;
                    if o >= data.len() {
                        break;
                    }
                    let shift = 8 - bpp * (x % per_byte + 1);
                    let idx = (data[o] >> shift) as usize & ((1 << bpp) - 1);
                    palette.get(idx).copied().unwrap_or(0xFF00_0000)
                }
                16 => {
                    let o = row + x * 2;
                    if o + 1 >= data.len() {
                        break;
                    }
                    let v = u16_at(data, o) as u32;
                    let a = if am == 0 {
                        255
                    } else {
                        scale_channel((v >> as_) & am, am)
                    };
                    a << 24
                        | scale_channel((v >> rs) & rm, rm) << 16
                        | scale_channel((v >> gs) & gm, gm) << 8
                        | scale_channel((v >> bs) & bm, bm)
                }
                24 => {
                    let o = row + x * 3;
                    if o + 2 >= data.len() {
                        break;
                    }
                    0xFF00_0000
                        | (data[o + 2] as u32) << 16
                        | (data[o + 1] as u32) << 8
                        | data[o] as u32
                }
                32 => {
                    let o = row + x * 4;
                    if o + 3 >= data.len() {
                        break;
                    }
                    let v = u32_at(data, o);
                    // Plenty of 32-bit BMPs leave the top byte at zero. Treat a
                    // fully zero alpha channel as opaque rather than invisible.
                    let a = if am == 0 {
                        255
                    } else {
                        scale_channel((v >> as_) & am, am)
                    };
                    a << 24
                        | scale_channel((v >> rs) & rm, rm) << 16
                        | scale_channel((v >> gs) & gm, gm) << 8
                        | scale_channel((v >> bs) & bm, bm)
                }
                _ => 0,
            };
            px[dst + x] = argb;
        }
    }

    // A 32-bit sheet whose alpha channel is uniformly zero is opaque in every
    // real viewer; honour that rather than rendering nothing.
    if h.bpp == 32 && px.iter().all(|p| p >> 24 == 0) {
        for p in px.iter_mut() {
            *p |= 0xFF00_0000;
        }
    }
}

fn decode_rle(
    data: &[u8],
    h: &Header,
    palette: &[u32],
    px: &mut [u32],
    row_of: impl Fn(usize) -> usize,
) {
    let w = h.width as usize;
    let ht = h.height as usize;
    let nibble = h.compression == BI_RLE4;
    let mut p = 0usize;
    let mut x = 0usize;
    let mut y = 0usize;

    let put = |x: usize, y: usize, idx: usize, px: &mut [u32]| {
        if x < w && y < ht {
            px[row_of(y) * w + x] = palette.get(idx).copied().unwrap_or(0xFF00_0000);
        }
    };

    while p + 1 < data.len() && y < ht {
        let count = data[p] as usize;
        let value = data[p + 1];
        p += 2;
        if count > 0 {
            // Encoded run: `count` pixels of one colour (RLE4 alternates nibbles).
            for i in 0..count {
                let idx = if nibble {
                    if i % 2 == 0 {
                        (value >> 4) as usize
                    } else {
                        (value & 0x0F) as usize
                    }
                } else {
                    value as usize
                };
                put(x, y, idx, px);
                x += 1;
            }
            continue;
        }
        match value {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break, // end of bitmap
            2 => {
                // Delta: skip right and down, leaving the skipped run untouched.
                if p + 1 < data.len() {
                    x += data[p] as usize;
                    y += data[p + 1] as usize;
                }
                p += 2;
            }
            n => {
                // Absolute run of `n` literal pixels, padded to a word boundary.
                let n = n as usize;
                let consumed = if nibble {
                    for i in 0..n {
                        let byte = data.get(p + i / 2).copied().unwrap_or(0);
                        let idx = if i % 2 == 0 {
                            (byte >> 4) as usize
                        } else {
                            (byte & 0x0F) as usize
                        };
                        put(x, y, idx, px);
                        x += 1;
                    }
                    n.div_ceil(2)
                } else {
                    for i in 0..n {
                        put(x, y, data.get(p + i).copied().unwrap_or(0) as usize, px);
                        x += 1;
                    }
                    n
                };
                p += consumed + (consumed & 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal 24-bit BOTTOM-UP BMP with the given rows of RGB triples.
    fn bmp24(w: i32, h: i32, rows_bottom_up: &[&[(u8, u8, u8)]]) -> Vec<u8> {
        let stride = (w as usize * 24).div_ceil(32) * 4;
        let mut out = vec![0u8; 14 + 40];
        out[0..2].copy_from_slice(b"BM");
        out[10..14].copy_from_slice(&(54u32).to_le_bytes());
        out[14..18].copy_from_slice(&(40u32).to_le_bytes());
        out[18..22].copy_from_slice(&w.to_le_bytes());
        out[22..26].copy_from_slice(&h.to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&24u16.to_le_bytes());
        for row in rows_bottom_up {
            let mut line = Vec::with_capacity(stride);
            for (r, g, b) in row.iter() {
                line.extend_from_slice(&[*b, *g, *r]);
            }
            line.resize(stride, 0);
            out.extend_from_slice(&line);
        }
        let len = out.len() as u32;
        out[2..6].copy_from_slice(&len.to_le_bytes());
        out
    }

    #[test]
    fn decodes_bottom_up_24bit_in_top_down_order() {
        // Stored bottom-up: first stored row is the image's *last* row.
        let bytes = bmp24(2, 2, &[&[(1, 2, 3), (4, 5, 6)], &[(7, 8, 9), (10, 11, 12)]]);
        let img = decode(&bytes).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(img.pixels[0], 0xFF07_0809); // top-left comes from the last stored row
        assert_eq!(img.pixels[3], 0xFF04_0506); // bottom-right from the first stored row
    }

    #[test]
    fn negative_height_means_top_down() {
        let bytes = bmp24(
            2,
            -2,
            &[&[(1, 2, 3), (4, 5, 6)], &[(7, 8, 9), (10, 11, 12)]],
        );
        let img = decode(&bytes).unwrap();
        assert_eq!(img.pixels[0], 0xFF01_0203);
    }

    #[test]
    fn truncated_pixel_data_leaves_transparent_rows() {
        let mut bytes = bmp24(2, 2, &[&[(1, 2, 3), (4, 5, 6)], &[(7, 8, 9), (10, 11, 12)]]);
        bytes.truncate(54 + 8); // keep only part of the first stored row
        let img = decode(&bytes).unwrap();
        assert_eq!(img.pixels.len(), 4);
        assert_eq!(img.pixels[0], 0); // untouched row stayed transparent
    }

    #[test]
    fn rejects_non_bmp_input() {
        assert!(matches!(
            decode(
                b"PNG

 and then some more bytes so it is long enough"
            ),
            Err(BmpError::BadMagic)
        ));
        assert!(matches!(decode(b"BM"), Err(BmpError::TooSmall)));
    }

    #[test]
    fn rejects_implausible_dimensions() {
        let mut bytes = bmp24(2, 2, &[&[(1, 2, 3), (4, 5, 6)], &[(7, 8, 9), (1, 1, 1)]]);
        bytes[18..22].copy_from_slice(&999_999i32.to_le_bytes());
        assert!(matches!(
            decode(&bytes),
            Err(BmpError::ImplausibleDimensions(..))
        ));
    }

    #[test]
    fn decodes_rle8_runs_and_absolute_mode() {
        // 4x2, 8bpp RLE8, palette: 0=black 1=red 2=green
        let mut out = vec![0u8; 14 + 40];
        out[0..2].copy_from_slice(b"BM");
        out[14..18].copy_from_slice(&40u32.to_le_bytes());
        out[18..22].copy_from_slice(&4i32.to_le_bytes());
        out[22..26].copy_from_slice(&2i32.to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&8u16.to_le_bytes());
        out[30..34].copy_from_slice(&BI_RLE8.to_le_bytes());
        out[46..50].copy_from_slice(&3u32.to_le_bytes());
        for (b, g, r) in [(0u8, 0u8, 0u8), (0, 0, 255), (0, 255, 0)] {
            out.extend_from_slice(&[b, g, r, 0]);
        }
        let pixel_off = out.len() as u32;
        out[10..14].copy_from_slice(&pixel_off.to_le_bytes());
        out.extend_from_slice(&[
            4, 1, // run of 4 red -> bottom row
            0, 0, // end of line
            0, 4, 2, 2, 2, 2, // absolute run of 4 green -> top row
            0, 1, // end of bitmap
        ]);
        let img = decode(&out).unwrap();
        assert_eq!(img.pixels[0], 0xFF00_FF00, "top row is the absolute run");
        assert_eq!(img.pixels[4], 0xFFFF_0000, "bottom row is the encoded run");
    }
}
