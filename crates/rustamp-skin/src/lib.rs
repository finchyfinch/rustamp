//! Loading and lookup for classic Winamp 2.x skins (`.wsz`, `.zip`, or a
//! plain directory of bitmaps).
//!
//! A skin is just a zip of BMP sheets plus a couple of small text files. The
//! awkward parts are all in the details: file names vary in case, archives
//! sometimes nest everything one directory deep, sheets are frequently
//! run-length encoded or truncated, and optional sheets have to fall back to
//! other sheets in a specific order. All of that is handled here so the
//! renderer only ever sees a clean sprite lookup.

pub mod bmp;
pub mod rebrand;
pub mod sprites;

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub use sprites::{Sheet, Sprite};

/// A decoded bitmap in top-down `0xAARRGGBB` order.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Image {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        }
    }

    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        if x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize]
        } else {
            0
        }
    }

    pub fn fill(&mut self, argb: u32) {
        self.pixels.fill(argb);
    }
}

/// An 8-bit-per-channel colour, as parsed from `pledit.txt` / `viscolor.txt`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn argb(self) -> u32 {
        0xFF00_0000 | (self.0 as u32) << 16 | (self.1 as u32) << 8 | self.2 as u32
    }

    fn parse_hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_start_matches('#');
        // Some skins write 3-digit shorthand; expand it the CSS way.
        let full = if s.len() == 3 {
            s.chars().flat_map(|c| [c, c]).collect::<String>()
        } else {
            s.to_string()
        };
        if full.len() < 6 {
            return None;
        }
        let v = u32::from_str_radix(&full[..6], 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

/// Colours the playlist window draws its track list with.
#[derive(Clone, Debug)]
pub struct PlaylistColors {
    pub normal: Rgb,
    pub current: Rgb,
    pub normal_bg: Rgb,
    pub selected_bg: Rgb,
    pub mini_bg: Rgb,
    pub mini_fg: Rgb,
    pub font: String,
}

impl Default for PlaylistColors {
    fn default() -> Self {
        PlaylistColors {
            normal: Rgb(0x00, 0xFF, 0x00),
            current: Rgb(0xFF, 0xFF, 0xFF),
            normal_bg: Rgb(0x00, 0x00, 0x00),
            selected_bg: Rgb(0x00, 0x00, 0xC6),
            mini_bg: Rgb(0x00, 0x00, 0x00),
            mini_fg: Rgb(0x00, 0xFF, 0x00),
            font: "Arial".to_string(),
        }
    }
}

/// The 24-entry visualiser palette from `viscolor.txt`.
///
/// 0 background, 1 grid dots, 2..=17 spectrum bars top-to-bottom,
/// 18..=22 oscilloscope shades, 23 analyser peak dots.
#[derive(Clone, Debug)]
pub struct VisColors(pub [Rgb; 24]);

impl Default for VisColors {
    fn default() -> Self {
        // The palette shipped with the stock skin, so a skin missing
        // viscolor.txt still gets the familiar green-to-red gradient.
        const D: [(u8, u8, u8); 24] = [
            (0, 0, 0),
            (24, 33, 41),
            (239, 49, 16),
            (206, 41, 16),
            (214, 90, 0),
            (214, 102, 0),
            (214, 115, 0),
            (198, 123, 8),
            (222, 165, 24),
            (214, 181, 33),
            (189, 222, 41),
            (148, 222, 33),
            (41, 206, 16),
            (50, 190, 16),
            (57, 181, 16),
            (49, 156, 8),
            (41, 148, 0),
            (24, 132, 8),
            (255, 255, 255),
            (214, 214, 222),
            (181, 189, 189),
            (160, 170, 175),
            (148, 156, 165),
            (150, 150, 150),
        ];
        VisColors(D.map(|(r, g, b)| Rgb(r, g, b)))
    }
}

impl VisColors {
    #[inline]
    pub fn get(&self, i: usize) -> Rgb {
        self.0[i.min(23)]
    }

    /// Spectrum-analyser colour for a bar row, where 0 is the top of the bar.
    #[inline]
    pub fn spectrum(&self, row_from_top: usize) -> Rgb {
        self.0[(2 + row_from_top).min(17)]
    }

    #[inline]
    pub fn oscilloscope(&self, shade: usize) -> Rgb {
        self.0[(18 + shade).min(22)]
    }

    #[inline]
    pub fn peak(&self) -> Rgb {
        self.0[23]
    }
}

#[derive(Debug)]
pub enum SkinError {
    Io(std::io::Error),
    Zip(String),
    /// The archive contained no usable bitmap sheets at all.
    NotASkin,
}

impl std::fmt::Display for SkinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkinError::Io(e) => write!(f, "{e}"),
            SkinError::Zip(e) => write!(f, "not a readable skin archive: {e}"),
            SkinError::NotASkin => write!(f, "archive contains no Winamp skin bitmaps"),
        }
    }
}

impl std::error::Error for SkinError {}

impl From<std::io::Error> for SkinError {
    fn from(e: std::io::Error) -> Self {
        SkinError::Io(e)
    }
}

/// A loaded skin: every sheet it provided, plus its colour configuration.
#[derive(Clone, Debug)]
pub struct Skin {
    pub name: String,
    sheets: Vec<Option<Image>>,
    pub playlist: PlaylistColors,
    pub vis: VisColors,
    font_background: u32,
}

fn sheet_index(s: Sheet) -> usize {
    Sheet::ALL.iter().position(|x| *x == s).unwrap()
}

impl Skin {
    fn empty(name: String) -> Self {
        Skin {
            name,
            sheets: vec![None; Sheet::ALL.len()],
            playlist: PlaylistColors::default(),
            vis: VisColors::default(),
            font_background: 0xFF00_0000,
        }
    }

    /// Load from a `.wsz`/`.zip` archive or from a directory of loose bitmaps.
    pub fn load(path: &Path) -> Result<Skin, SkinError> {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "skin".to_string());
        if path.is_dir() {
            Skin::from_dir(path, name)
        } else {
            let bytes = std::fs::read(path)?;
            Skin::from_archive(&bytes, name)
        }
    }

    /// Load from the bytes of a `.wsz`/`.zip` archive.
    pub fn from_archive(bytes: &[u8], name: String) -> Result<Skin, SkinError> {
        let reader = std::io::Cursor::new(bytes);
        let mut zip = zip::ZipArchive::new(reader).map_err(|e| SkinError::Zip(e.to_string()))?;

        // Collect by lowercased base name so casing and nesting stop mattering.
        let mut files: HashMap<String, Vec<u8>> = HashMap::new();
        for i in 0..zip.len() {
            let Ok(mut entry) = zip.by_index(i) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            let full = entry.name().replace('\\', "/");
            let base = full.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
            if base.is_empty() || base.starts_with("__macosx") {
                continue;
            }
            let mut buf = Vec::with_capacity(entry.size().min(8 << 20) as usize);
            if entry.read_to_end(&mut buf).is_ok() {
                // Archives occasionally contain the same sheet twice; the
                // first copy wins, matching how Winamp reads them.
                files.entry(base).or_insert(buf);
            }
        }
        Skin::from_files(files, name)
    }

    /// Load from a directory containing the loose bitmaps of an unpacked skin.
    pub fn from_dir(dir: &Path, name: String) -> Result<Skin, SkinError> {
        let mut files = HashMap::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let base = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if let Ok(bytes) = std::fs::read(entry.path()) {
                files.insert(base, bytes);
            }
        }
        Skin::from_files(files, name)
    }

    fn from_files(files: HashMap<String, Vec<u8>>, name: String) -> Result<Skin, SkinError> {
        let mut skin = Skin::empty(name);
        let mut any = false;
        for sheet in Sheet::ALL {
            let key = format!("{}.bmp", sheet.file_stem().to_ascii_lowercase());
            let Some(bytes) = files.get(&key) else {
                continue;
            };
            match bmp::decode(bytes) {
                Ok(img) => {
                    skin.sheets[sheet_index(sheet)] = Some(img);
                    any = true;
                }
                // One unreadable sheet should not sink an otherwise fine skin;
                // lookups fall back to the default skin for that sheet.
                Err(_) => continue,
            }
        }
        if !any {
            return Err(SkinError::NotASkin);
        }
        if let Some(text) = files.get("pledit.txt") {
            skin.playlist = parse_pledit(&decode_text(text));
        }
        if let Some(text) = files.get("viscolor.txt") {
            skin.vis = parse_viscolor(&decode_text(text));
        }
        skin.font_background = detect_font_background(&skin);
        Ok(skin)
    }

    /// The decoded sheet, if this skin supplied one.
    pub fn sheet(&self, sheet: Sheet) -> Option<&Image> {
        self.sheets[sheet_index(sheet)].as_ref()
    }

    pub fn has_sheet(&self, sheet: Sheet) -> bool {
        self.sheets[sheet_index(sheet)].is_some()
    }

    /// Replace a sheet, used to graft defaults onto an incomplete skin.
    pub fn set_sheet(&mut self, sheet: Sheet, image: Option<Image>) {
        self.sheets[sheet_index(sheet)] = image;
    }

    /// The colour filling the empty part of every glyph cell in `TEXT.BMP`.
    ///
    /// Glyphs are stored on an opaque background, so drawing text over
    /// anything other than that colour needs the background masked out. This
    /// is what [`crate::Image`] consumers key against.
    pub fn font_background(&self) -> u32 {
        self.font_background
    }

    /// Fill in any sheet this skin omitted from `fallback`.
    ///
    /// Partial skins are common: plenty ship only the main window and expect
    /// the player to supply the equalizer and playlist sheets.
    pub fn complete_from(&mut self, fallback: &Skin) {
        let had_text = self.has_sheet(Sheet::Text);
        for sheet in Sheet::ALL {
            let i = sheet_index(sheet);
            if self.sheets[i].is_none() {
                self.sheets[i] = fallback.sheets[i].clone();
            }
        }
        // Borrowing the font means borrowing the colour it sits on.
        if !had_text {
            self.font_background = fallback.font_background;
        }
    }
}

/// Work out what colour the font sheet uses behind its glyphs.
///
/// The space character is blank by definition, so its cell is entirely
/// background. Taking the most common colour in that cell survives sheets that
/// put a stray pixel there.
fn detect_font_background(skin: &Skin) -> u32 {
    let Some(text) = skin.sheet(Sheet::Text) else {
        return 0xFF00_0000;
    };
    let space = sprites::char_sprite(' ');
    let mut counts: Vec<(u32, usize)> = Vec::new();
    for y in space.y..space.y + space.h {
        for x in space.x..space.x + space.w {
            if x >= text.width || y >= text.height {
                continue;
            }
            let px = text.pixel(x, y);
            match counts.iter_mut().find(|(c, _)| *c == px) {
                Some((_, n)) => *n += 1,
                None => counts.push((px, 1)),
            }
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(colour, _)| colour)
        .unwrap_or(0xFF00_0000)
}

/// Skin text files are Windows-era and not necessarily UTF-8; fall back to
/// Latin-1, which never fails and is right far more often than not.
fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    }
}

fn parse_pledit(text: &str) -> PlaylistColors {
    let mut c = PlaylistColors::default();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "normal" => c.normal = Rgb::parse_hex(value).unwrap_or(c.normal),
            "current" => c.current = Rgb::parse_hex(value).unwrap_or(c.current),
            "normalbg" => c.normal_bg = Rgb::parse_hex(value).unwrap_or(c.normal_bg),
            "selectedbg" => c.selected_bg = Rgb::parse_hex(value).unwrap_or(c.selected_bg),
            "mbbg" => c.mini_bg = Rgb::parse_hex(value).unwrap_or(c.mini_bg),
            "mbfg" => c.mini_fg = Rgb::parse_hex(value).unwrap_or(c.mini_fg),
            "font" => c.font = value.to_string(),
            _ => {}
        }
    }
    c
}

fn parse_viscolor(text: &str) -> VisColors {
    let mut out = VisColors::default();
    let mut i = 0;
    for line in text.lines() {
        // Entries look like `239,49,16, // color 2 = top of spec`.
        let body = line.split("//").next().unwrap_or("").trim();
        if body.is_empty() {
            continue;
        }
        let parts: Vec<u8> = body
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse::<i32>().ok())
            .map(|v| v.clamp(0, 255) as u8)
            .collect();
        if parts.len() >= 3 && i < 24 {
            out.0[i] = Rgb(parts[0], parts[1], parts[2]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pledit_colours_and_ignores_section_headers() {
        let c = parse_pledit("[Text]\nNormal=#00FF00\nCurrent=#FFFFFF\nFont=Arial\n");
        assert_eq!(c.normal, Rgb(0, 255, 0));
        assert_eq!(c.current, Rgb(255, 255, 255));
        assert_eq!(c.font, "Arial");
    }

    #[test]
    fn pledit_keys_are_case_insensitive_and_hash_optional() {
        let c = parse_pledit("normalbg=000000\nSELECTEDBG=0000C6\n");
        assert_eq!(c.normal_bg, Rgb(0, 0, 0));
        assert_eq!(c.selected_bg, Rgb(0, 0, 0xC6));
    }

    #[test]
    fn bad_pledit_values_keep_the_default() {
        let c = parse_pledit("Normal=notacolour\n");
        assert_eq!(c.normal, PlaylistColors::default().normal);
    }

    #[test]
    fn parses_viscolor_with_trailing_comments() {
        let v = parse_viscolor("0,0,0, // black\n24,33,41, // dots\n239,49,16, // spec top\n");
        assert_eq!(v.get(0), Rgb(0, 0, 0));
        assert_eq!(v.get(1), Rgb(24, 33, 41));
        assert_eq!(v.spectrum(0), Rgb(239, 49, 16));
    }

    #[test]
    fn viscolor_keeps_defaults_for_entries_the_file_omits() {
        let v = parse_viscolor("1,2,3,\n");
        assert_eq!(v.get(0), Rgb(1, 2, 3));
        assert_eq!(v.peak(), VisColors::default().peak());
    }

    #[test]
    fn latin1_text_files_decode_without_failing() {
        assert_eq!(decode_text(&[0x46, 0x6F, 0x6E, 0x74, 0x3D, 0xE9]), "Font=é");
    }

    #[test]
    fn the_font_background_defaults_to_black_without_a_text_sheet() {
        let skin = Skin::empty("bare".into());
        assert_eq!(skin.font_background(), 0xFF00_0000);
    }

    #[test]
    fn borrowing_the_font_borrows_its_background_colour() {
        let mut partial = Skin::empty("partial".into());
        let mut fallback = Skin::empty("base".into());
        fallback.set_sheet(Sheet::Text, Some(Image::new(155, 74)));
        fallback.font_background = 0xFF12_3456;

        partial.complete_from(&fallback);
        assert_eq!(partial.font_background(), 0xFF12_3456);
    }

    #[test]
    fn a_skin_with_its_own_font_keeps_its_own_background() {
        let mut own = Skin::empty("own".into());
        own.set_sheet(Sheet::Text, Some(Image::new(155, 74)));
        own.font_background = 0xFFAB_CDEF;
        let mut fallback = Skin::empty("base".into());
        fallback.set_sheet(Sheet::Text, Some(Image::new(155, 74)));
        fallback.font_background = 0xFF00_0000;

        own.complete_from(&fallback);
        assert_eq!(own.font_background(), 0xFFAB_CDEF);
    }

    #[test]
    fn complete_from_grafts_missing_sheets_only() {
        let mut partial = Skin::empty("partial".into());
        partial.set_sheet(Sheet::Main, Some(Image::new(275, 116)));
        let mut fallback = Skin::empty("base".into());
        fallback.set_sheet(Sheet::Main, Some(Image::new(1, 1)));
        fallback.set_sheet(Sheet::Eqmain, Some(Image::new(275, 315)));

        partial.complete_from(&fallback);
        assert_eq!(
            partial.sheet(Sheet::Main).unwrap().width,
            275,
            "kept its own"
        );
        assert!(partial.has_sheet(Sheet::Eqmain), "borrowed the missing one");
        assert!(
            !partial.has_sheet(Sheet::Pledit),
            "neither skin had this one"
        );
    }
}
