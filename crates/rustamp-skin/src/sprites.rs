//! The classic-skin sprite atlas.
//!
//! Every constant here is a rectangle inside one of the skin's BMP sheets.
//! The coordinates are the ones Winamp 2.x itself uses, so any skin authored
//! against the original template lines up without special-casing.

/// One of the bitmap sheets a classic skin is built from.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Sheet {
    Main,
    Cbuttons,
    Titlebar,
    Shufrep,
    Posbar,
    Volume,
    Balance,
    Monoster,
    Playpaus,
    Numbers,
    NumsEx,
    Text,
    Eqmain,
    EqEx,
    Pledit,
    Gen,
}

impl Sheet {
    /// The file name (without extension) this sheet is loaded from.
    pub const fn file_stem(self) -> &'static str {
        match self {
            Sheet::Main => "MAIN",
            Sheet::Cbuttons => "CBUTTONS",
            Sheet::Titlebar => "TITLEBAR",
            Sheet::Shufrep => "SHUFREP",
            Sheet::Posbar => "POSBAR",
            Sheet::Volume => "VOLUME",
            Sheet::Balance => "BALANCE",
            Sheet::Monoster => "MONOSTER",
            Sheet::Playpaus => "PLAYPAUS",
            Sheet::Numbers => "NUMBERS",
            Sheet::NumsEx => "NUMS_EX",
            Sheet::Text => "TEXT",
            Sheet::Eqmain => "EQMAIN",
            Sheet::EqEx => "EQ_EX",
            Sheet::Pledit => "PLEDIT",
            Sheet::Gen => "GEN",
        }
    }

    pub const ALL: [Sheet; 16] = [
        Sheet::Main,
        Sheet::Cbuttons,
        Sheet::Titlebar,
        Sheet::Shufrep,
        Sheet::Posbar,
        Sheet::Volume,
        Sheet::Balance,
        Sheet::Monoster,
        Sheet::Playpaus,
        Sheet::Numbers,
        Sheet::NumsEx,
        Sheet::Text,
        Sheet::Eqmain,
        Sheet::EqEx,
        Sheet::Pledit,
        Sheet::Gen,
    ];
}

/// A rectangle within a sheet.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub sheet: Sheet,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

const fn s(sheet: Sheet, x: u32, y: u32, w: u32, h: u32) -> Sprite {
    Sprite { sheet, x, y, w, h }
}

// ---------------------------------------------------------------- main window
pub const MAIN_BG: Sprite = s(Sheet::Main, 0, 0, 275, 116);

pub const TITLE_BAR: Sprite = s(Sheet::Titlebar, 27, 15, 275, 14);
pub const TITLE_BAR_ACTIVE: Sprite = s(Sheet::Titlebar, 27, 0, 275, 14);
pub const TITLE_BAR_EASTER: Sprite = s(Sheet::Titlebar, 27, 72, 275, 14);
pub const TITLE_BAR_EASTER_ACTIVE: Sprite = s(Sheet::Titlebar, 27, 57, 275, 14);
/// Nineteen columns of plain title-bar grip, wide enough to cover the main
/// window's minimise and windowshade buttons together.
///
/// Winamp draws those buttons into the title bar artwork as well as supplying
/// them as sprites, so hiding one means painting over it - and the main bar
/// has no blank stretch to copy from. The equalizer's bar carries the same
/// grip at the same height but has no minimise button, so it does.
pub const TITLE_BAR_GRIP: Sprite = s(Sheet::Eqmain, 225, 149 + 3, 19, 9);
pub const TITLE_BAR_GRIP_ACTIVE: Sprite = s(Sheet::Eqmain, 225, 134 + 3, 19, 9);

pub const BTN_OPTIONS: Sprite = s(Sheet::Titlebar, 0, 0, 9, 9);
pub const BTN_OPTIONS_DOWN: Sprite = s(Sheet::Titlebar, 0, 9, 9, 9);
pub const BTN_MINIMIZE: Sprite = s(Sheet::Titlebar, 9, 0, 9, 9);
pub const BTN_MINIMIZE_DOWN: Sprite = s(Sheet::Titlebar, 9, 9, 9, 9);
pub const BTN_SHADE: Sprite = s(Sheet::Titlebar, 0, 18, 9, 9);
pub const BTN_SHADE_DOWN: Sprite = s(Sheet::Titlebar, 9, 18, 9, 9);
pub const BTN_CLOSE: Sprite = s(Sheet::Titlebar, 18, 0, 9, 9);
pub const BTN_CLOSE_DOWN: Sprite = s(Sheet::Titlebar, 18, 9, 9, 9);
pub const CLUTTER_BAR: Sprite = s(Sheet::Titlebar, 304, 0, 8, 43);
pub const CLUTTER_BAR_DISABLED: Sprite = s(Sheet::Titlebar, 312, 0, 8, 43);
// Each letter's lit state sits in its own column below the bar, at the same
// height it occupies within the bar.
pub const CLUTTER_O_DOWN: Sprite = s(Sheet::Titlebar, 304, 47, 8, 8);
pub const CLUTTER_A_DOWN: Sprite = s(Sheet::Titlebar, 312, 55, 8, 7);
pub const CLUTTER_I_DOWN: Sprite = s(Sheet::Titlebar, 320, 62, 8, 7);
pub const CLUTTER_D_DOWN: Sprite = s(Sheet::Titlebar, 328, 69, 8, 8);
pub const CLUTTER_V_DOWN: Sprite = s(Sheet::Titlebar, 336, 77, 8, 7);

// Main window in windowshade (275x14) mode.
pub const MAIN_SHADE_BG: Sprite = s(Sheet::Titlebar, 27, 42, 275, 14);
pub const MAIN_SHADE_BG_ACTIVE: Sprite = s(Sheet::Titlebar, 27, 29, 275, 14);
pub const BTN_UNSHADE: Sprite = s(Sheet::Titlebar, 0, 27, 9, 9);
pub const BTN_UNSHADE_DOWN: Sprite = s(Sheet::Titlebar, 9, 27, 9, 9);
pub const SHADE_POS_BG: Sprite = s(Sheet::Titlebar, 0, 36, 17, 7);
pub const SHADE_POS_THUMB: Sprite = s(Sheet::Titlebar, 20, 36, 3, 7);
pub const SHADE_POS_THUMB_LEFT: Sprite = s(Sheet::Titlebar, 17, 36, 3, 7);
pub const SHADE_POS_THUMB_RIGHT: Sprite = s(Sheet::Titlebar, 23, 36, 3, 7);

pub const BTN_PREV: Sprite = s(Sheet::Cbuttons, 0, 0, 23, 18);
pub const BTN_PREV_DOWN: Sprite = s(Sheet::Cbuttons, 0, 18, 23, 18);
pub const BTN_PLAY: Sprite = s(Sheet::Cbuttons, 23, 0, 23, 18);
pub const BTN_PLAY_DOWN: Sprite = s(Sheet::Cbuttons, 23, 18, 23, 18);
pub const BTN_PAUSE: Sprite = s(Sheet::Cbuttons, 46, 0, 23, 18);
pub const BTN_PAUSE_DOWN: Sprite = s(Sheet::Cbuttons, 46, 18, 23, 18);
pub const BTN_STOP: Sprite = s(Sheet::Cbuttons, 69, 0, 23, 18);
pub const BTN_STOP_DOWN: Sprite = s(Sheet::Cbuttons, 69, 18, 23, 18);
pub const BTN_NEXT: Sprite = s(Sheet::Cbuttons, 92, 0, 23, 18);
pub const BTN_NEXT_DOWN: Sprite = s(Sheet::Cbuttons, 92, 18, 22, 18);
pub const BTN_EJECT: Sprite = s(Sheet::Cbuttons, 114, 0, 22, 16);
pub const BTN_EJECT_DOWN: Sprite = s(Sheet::Cbuttons, 114, 16, 22, 16);

pub const BTN_SHUFFLE: Sprite = s(Sheet::Shufrep, 28, 0, 47, 15);
pub const BTN_SHUFFLE_DOWN: Sprite = s(Sheet::Shufrep, 28, 15, 47, 15);
pub const BTN_SHUFFLE_ON: Sprite = s(Sheet::Shufrep, 28, 30, 47, 15);
pub const BTN_SHUFFLE_ON_DOWN: Sprite = s(Sheet::Shufrep, 28, 45, 47, 15);
pub const BTN_REPEAT: Sprite = s(Sheet::Shufrep, 0, 0, 28, 15);
pub const BTN_REPEAT_DOWN: Sprite = s(Sheet::Shufrep, 0, 15, 28, 15);
pub const BTN_REPEAT_ON: Sprite = s(Sheet::Shufrep, 0, 30, 28, 15);
pub const BTN_REPEAT_ON_DOWN: Sprite = s(Sheet::Shufrep, 0, 45, 28, 15);
pub const BTN_EQ: Sprite = s(Sheet::Shufrep, 0, 61, 23, 12);
pub const BTN_EQ_ON: Sprite = s(Sheet::Shufrep, 0, 73, 23, 12);
pub const BTN_EQ_DOWN: Sprite = s(Sheet::Shufrep, 46, 61, 23, 12);
pub const BTN_EQ_ON_DOWN: Sprite = s(Sheet::Shufrep, 46, 73, 23, 12);
pub const BTN_PL: Sprite = s(Sheet::Shufrep, 23, 61, 23, 12);
pub const BTN_PL_ON: Sprite = s(Sheet::Shufrep, 23, 73, 23, 12);
pub const BTN_PL_DOWN: Sprite = s(Sheet::Shufrep, 69, 61, 23, 12);
pub const BTN_PL_ON_DOWN: Sprite = s(Sheet::Shufrep, 69, 73, 23, 12);

pub const POS_BG: Sprite = s(Sheet::Posbar, 0, 0, 248, 10);
pub const POS_THUMB: Sprite = s(Sheet::Posbar, 248, 0, 29, 10);
pub const POS_THUMB_DOWN: Sprite = s(Sheet::Posbar, 278, 0, 29, 10);

pub const STEREO: Sprite = s(Sheet::Monoster, 0, 12, 29, 12);
pub const STEREO_ON: Sprite = s(Sheet::Monoster, 0, 0, 29, 12);
pub const MONO: Sprite = s(Sheet::Monoster, 29, 12, 27, 12);
pub const MONO_ON: Sprite = s(Sheet::Monoster, 29, 0, 27, 12);

pub const IND_PLAYING: Sprite = s(Sheet::Playpaus, 0, 0, 9, 9);
pub const IND_PAUSED: Sprite = s(Sheet::Playpaus, 9, 0, 9, 9);
pub const IND_STOPPED: Sprite = s(Sheet::Playpaus, 18, 0, 9, 9);
pub const IND_NOT_WORKING: Sprite = s(Sheet::Playpaus, 36, 0, 9, 9);
pub const IND_WORKING: Sprite = s(Sheet::Playpaus, 39, 0, 9, 9);

/// The 9x13 time digit for `d` (0-9) from NUMBERS.BMP.
pub const fn digit(d: u8) -> Sprite {
    s(Sheet::Numbers, (d as u32) * 9, 0, 9, 13)
}

/// Same digit from the optional NUMS_EX.BMP, which adds a real minus glyph.
pub const fn digit_ex(d: u8) -> Sprite {
    s(Sheet::NumsEx, (d as u32) * 9, 0, 9, 13)
}

pub const MINUS_SIGN: Sprite = s(Sheet::Numbers, 20, 6, 5, 1);
pub const NO_MINUS_SIGN: Sprite = s(Sheet::Numbers, 9, 6, 5, 1);
pub const MINUS_SIGN_EX: Sprite = s(Sheet::NumsEx, 99, 0, 9, 13);
pub const NO_MINUS_SIGN_EX: Sprite = s(Sheet::NumsEx, 90, 0, 9, 13);

/// The volume well is a 28-frame filmstrip on a 15px vertical pitch; only the
/// top 13 rows of each frame are shown.
pub const VOLUME_FRAMES: u32 = 28;
pub const fn volume_well(frame: u32) -> Sprite {
    s(Sheet::Volume, 0, frame * 15, 68, 13)
}
pub const VOLUME_THUMB: Sprite = s(Sheet::Volume, 15, 422, 14, 11);
pub const VOLUME_THUMB_DOWN: Sprite = s(Sheet::Volume, 0, 422, 14, 11);

/// Balance uses the same filmstrip layout, inset 9px and 38px wide.
pub const fn balance_well(frame: u32) -> Sprite {
    s(Sheet::Balance, 9, frame * 15, 38, 13)
}
pub const BALANCE_THUMB: Sprite = s(Sheet::Balance, 15, 422, 14, 11);
pub const BALANCE_THUMB_DOWN: Sprite = s(Sheet::Balance, 0, 422, 14, 11);

// ----------------------------------------------------------- equalizer window
pub const EQ_BG: Sprite = s(Sheet::Eqmain, 0, 0, 275, 116);
pub const EQ_TITLE: Sprite = s(Sheet::Eqmain, 0, 149, 275, 14);
pub const EQ_TITLE_ACTIVE: Sprite = s(Sheet::Eqmain, 0, 134, 275, 14);
pub const EQ_CLOSE: Sprite = s(Sheet::Eqmain, 0, 116, 9, 9);
pub const EQ_CLOSE_DOWN: Sprite = s(Sheet::Eqmain, 0, 125, 9, 9);
pub const EQ_SHADE_BTN_FALLBACK: Sprite = s(Sheet::Eqmain, 254, 152, 9, 9);
pub const EQ_ON: Sprite = s(Sheet::Eqmain, 10, 119, 26, 12);
pub const EQ_ON_DOWN: Sprite = s(Sheet::Eqmain, 128, 119, 26, 12);
pub const EQ_ON_ACTIVE: Sprite = s(Sheet::Eqmain, 69, 119, 26, 12);
pub const EQ_ON_ACTIVE_DOWN: Sprite = s(Sheet::Eqmain, 187, 119, 26, 12);
pub const EQ_AUTO: Sprite = s(Sheet::Eqmain, 36, 119, 32, 12);
pub const EQ_AUTO_DOWN: Sprite = s(Sheet::Eqmain, 154, 119, 32, 12);
pub const EQ_AUTO_ACTIVE: Sprite = s(Sheet::Eqmain, 95, 119, 32, 12);
pub const EQ_AUTO_ACTIVE_DOWN: Sprite = s(Sheet::Eqmain, 213, 119, 32, 12);
pub const EQ_PRESETS: Sprite = s(Sheet::Eqmain, 224, 164, 44, 12);
pub const EQ_PRESETS_DOWN: Sprite = s(Sheet::Eqmain, 224, 176, 44, 12);
pub const EQ_GRAPH_BG: Sprite = s(Sheet::Eqmain, 0, 294, 113, 19);
pub const EQ_GRAPH_LINE_COLORS: Sprite = s(Sheet::Eqmain, 115, 294, 1, 19);
pub const EQ_PREAMP_LINE: Sprite = s(Sheet::Eqmain, 0, 314, 113, 1);
pub const EQ_THUMB: Sprite = s(Sheet::Eqmain, 0, 164, 11, 11);
pub const EQ_THUMB_DOWN: Sprite = s(Sheet::Eqmain, 0, 176, 11, 11);

/// The slider well is a 28-frame filmstrip laid out 14 across by 2 down,
/// on a 15x65 pitch, with each frame 14x63.
pub const EQ_SLIDER_FRAMES: u32 = 28;
pub const fn eq_slider_well(frame: u32) -> Sprite {
    let f = frame % EQ_SLIDER_FRAMES;
    s(
        Sheet::Eqmain,
        13 + (f % 14) * 15,
        164 + (f / 14) * 65,
        14,
        63,
    )
}

pub const EQ_SHADE_BG: Sprite = s(Sheet::EqEx, 0, 15, 275, 14);
pub const EQ_SHADE_BG_ACTIVE: Sprite = s(Sheet::EqEx, 0, 0, 275, 14);
pub const EQ_SHADE_CLOSE: Sprite = s(Sheet::EqEx, 11, 38, 9, 9);
pub const EQ_SHADE_CLOSE_DOWN: Sprite = s(Sheet::EqEx, 11, 47, 9, 9);
pub const EQ_MAXIMIZE_DOWN: Sprite = s(Sheet::EqEx, 1, 38, 9, 9);
pub const EQ_MINIMIZE_DOWN: Sprite = s(Sheet::EqEx, 1, 47, 9, 9);

// ------------------------------------------------------------ playlist window
pub const PL_TOP_LEFT: Sprite = s(Sheet::Pledit, 0, 21, 25, 20);
pub const PL_TOP_LEFT_ACTIVE: Sprite = s(Sheet::Pledit, 0, 0, 25, 20);
pub const PL_TOP_TILE: Sprite = s(Sheet::Pledit, 127, 21, 25, 20);
pub const PL_TOP_TILE_ACTIVE: Sprite = s(Sheet::Pledit, 127, 0, 25, 20);
pub const PL_TITLE: Sprite = s(Sheet::Pledit, 26, 21, 100, 20);
pub const PL_TITLE_ACTIVE: Sprite = s(Sheet::Pledit, 26, 0, 100, 20);
pub const PL_TOP_RIGHT: Sprite = s(Sheet::Pledit, 153, 21, 25, 20);
pub const PL_TOP_RIGHT_ACTIVE: Sprite = s(Sheet::Pledit, 153, 0, 25, 20);
pub const PL_LEFT_TILE: Sprite = s(Sheet::Pledit, 0, 42, 12, 29);
pub const PL_RIGHT_TILE: Sprite = s(Sheet::Pledit, 31, 42, 20, 29);
pub const PL_BOTTOM_LEFT: Sprite = s(Sheet::Pledit, 0, 72, 125, 38);
pub const PL_BOTTOM_RIGHT: Sprite = s(Sheet::Pledit, 126, 72, 150, 38);
pub const PL_BOTTOM_TILE: Sprite = s(Sheet::Pledit, 179, 0, 25, 38);
/// A plain slice of the playlist's bottom bar, the size of one of its
/// buttons, for covering one that does not apply.
///
/// The bar's own artwork draws ADD, REM, SEL, MISC and LIST into it, so a
/// button is hidden by painting over it. The source is the tile the bar
/// repeats when the window is widened, which is plain by construction; the
/// buttons sit eight rows down from the top of the bar.
/// Two wider and two taller than the button's hit rect: the bar draws each
/// button with a raised edge just outside it, which a patch the size of the
/// rect leaves behind as a thin line.
pub const PL_BOTTOM_BLANK: Sprite = s(Sheet::Pledit, 179, 7, 24, 20);
pub const PL_VIS_BG: Sprite = s(Sheet::Pledit, 205, 0, 75, 38);
pub const PL_SCROLL_HANDLE: Sprite = s(Sheet::Pledit, 52, 53, 8, 18);
pub const PL_SCROLL_HANDLE_DOWN: Sprite = s(Sheet::Pledit, 61, 53, 8, 18);
pub const PL_CLOSE_ACTIVE: Sprite = s(Sheet::Pledit, 52, 42, 9, 9);
pub const PL_SHADE_ACTIVE: Sprite = s(Sheet::Pledit, 62, 42, 9, 9);
pub const PL_UNSHADE_ACTIVE: Sprite = s(Sheet::Pledit, 150, 42, 9, 9);
pub const PL_SHADE_BG: Sprite = s(Sheet::Pledit, 72, 57, 25, 14);
pub const PL_SHADE_BG_LEFT: Sprite = s(Sheet::Pledit, 72, 42, 25, 14);
pub const PL_SHADE_BG_RIGHT: Sprite = s(Sheet::Pledit, 99, 57, 50, 14);
pub const PL_SHADE_BG_RIGHT_ACTIVE: Sprite = s(Sheet::Pledit, 99, 42, 50, 14);

pub const PL_ADD_URL: Sprite = s(Sheet::Pledit, 0, 111, 22, 18);
pub const PL_ADD_URL_DOWN: Sprite = s(Sheet::Pledit, 23, 111, 22, 18);
pub const PL_ADD_DIR: Sprite = s(Sheet::Pledit, 0, 130, 22, 18);
pub const PL_ADD_DIR_DOWN: Sprite = s(Sheet::Pledit, 23, 130, 22, 18);
pub const PL_ADD_FILE: Sprite = s(Sheet::Pledit, 0, 149, 22, 18);
pub const PL_ADD_FILE_DOWN: Sprite = s(Sheet::Pledit, 23, 149, 22, 18);
pub const PL_REMOVE_ALL: Sprite = s(Sheet::Pledit, 54, 111, 22, 18);
pub const PL_REMOVE_ALL_DOWN: Sprite = s(Sheet::Pledit, 77, 111, 22, 18);
pub const PL_CROP: Sprite = s(Sheet::Pledit, 54, 130, 22, 18);
pub const PL_CROP_DOWN: Sprite = s(Sheet::Pledit, 77, 130, 22, 18);
pub const PL_REMOVE_SEL: Sprite = s(Sheet::Pledit, 54, 149, 22, 18);
pub const PL_REMOVE_SEL_DOWN: Sprite = s(Sheet::Pledit, 77, 149, 22, 18);
pub const PL_REMOVE_MISC: Sprite = s(Sheet::Pledit, 54, 168, 22, 18);
pub const PL_REMOVE_MISC_DOWN: Sprite = s(Sheet::Pledit, 77, 168, 22, 18);
pub const PL_INVERT_SEL: Sprite = s(Sheet::Pledit, 104, 111, 22, 18);
pub const PL_INVERT_SEL_DOWN: Sprite = s(Sheet::Pledit, 127, 111, 22, 18);
pub const PL_SELECT_ZERO: Sprite = s(Sheet::Pledit, 104, 130, 22, 18);
pub const PL_SELECT_ZERO_DOWN: Sprite = s(Sheet::Pledit, 127, 130, 22, 18);
pub const PL_SELECT_ALL: Sprite = s(Sheet::Pledit, 104, 149, 22, 18);
pub const PL_SELECT_ALL_DOWN: Sprite = s(Sheet::Pledit, 127, 149, 22, 18);
pub const PL_SORT_LIST: Sprite = s(Sheet::Pledit, 154, 111, 22, 18);
pub const PL_SORT_LIST_DOWN: Sprite = s(Sheet::Pledit, 177, 111, 22, 18);
pub const PL_FILE_INFO: Sprite = s(Sheet::Pledit, 154, 130, 22, 18);
pub const PL_FILE_INFO_DOWN: Sprite = s(Sheet::Pledit, 177, 130, 22, 18);
pub const PL_MISC_OPTS: Sprite = s(Sheet::Pledit, 154, 149, 22, 18);
pub const PL_MISC_OPTS_DOWN: Sprite = s(Sheet::Pledit, 177, 149, 22, 18);
pub const PL_NEW_LIST: Sprite = s(Sheet::Pledit, 204, 111, 22, 18);
pub const PL_NEW_LIST_DOWN: Sprite = s(Sheet::Pledit, 227, 111, 22, 18);
pub const PL_SAVE_LIST: Sprite = s(Sheet::Pledit, 204, 130, 22, 18);
pub const PL_SAVE_LIST_DOWN: Sprite = s(Sheet::Pledit, 227, 130, 22, 18);
pub const PL_LOAD_LIST: Sprite = s(Sheet::Pledit, 204, 149, 22, 18);
pub const PL_LOAD_LIST_DOWN: Sprite = s(Sheet::Pledit, 227, 149, 22, 18);
pub const PL_ADD_MENU_BAR: Sprite = s(Sheet::Pledit, 48, 111, 3, 54);
pub const PL_REMOVE_MENU_BAR: Sprite = s(Sheet::Pledit, 100, 111, 3, 72);
pub const PL_SELECT_MENU_BAR: Sprite = s(Sheet::Pledit, 150, 111, 3, 54);
pub const PL_MISC_MENU_BAR: Sprite = s(Sheet::Pledit, 200, 111, 3, 54);
pub const PL_LIST_MENU_BAR: Sprite = s(Sheet::Pledit, 250, 111, 3, 54);

// ------------------------------------------------------------------ text font
/// Glyph cell size in TEXT.BMP.
pub const CHAR_W: u32 = 5;
pub const CHAR_H: u32 = 6;

/// TEXT.BMP holds three rows of 5x6 glyphs. Index 30 of the first row is the
/// space; positions 28 and 29 are unused filler in the original template.
const FONT_ROWS: [&str; 3] = [
    "abcdefghijklmnopqrstuvwxyz\"@\u{0}\u{1} ",
    "0123456789\u{2026}.:()-'!_+\\/[]^&%,=$#",
    "\u{c5}\u{d6}\u{c4}?*",
];

/// The nearest character the sheet has a glyph for. Beyond ASCII, Winamp's
/// font has only Å, Ö and Ä, so other accented letters are shown as their
/// base letter rather than as a gap — "Édition" reads as EDITION, not
/// " DITION" — and typographic dashes and quotes as their plain forms.
fn fold(ch: char) -> char {
    match ch {
        '\u{e5}' => '\u{c5}', // å, which the sheet has as Å
        '\u{f6}' => '\u{d6}', // ö
        '\u{e4}' => '\u{c4}', // ä
        '\u{c0}'..='\u{c3}' | '\u{e0}'..='\u{e3}' | '\u{c6}' | '\u{e6}' => 'a',
        '\u{c7}' | '\u{e7}' => 'c',
        '\u{c8}'..='\u{cb}' | '\u{e8}'..='\u{eb}' => 'e',
        '\u{cc}'..='\u{cf}' | '\u{ec}'..='\u{ef}' => 'i',
        '\u{d1}' | '\u{f1}' => 'n',
        '\u{d2}'..='\u{d5}' | '\u{d8}' | '\u{f2}'..='\u{f5}' | '\u{f8}' => 'o',
        '\u{d9}'..='\u{dc}' | '\u{f9}'..='\u{fc}' => 'u',
        '\u{dd}' | '\u{fd}' | '\u{ff}' => 'y',
        '\u{df}' => 's',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        other => other,
    }
}

/// The sprite for one character of the bitmap font, case-insensitively.
/// Accented letters the sheet lacks use their base letter; anything else it
/// has no glyph for falls back to the space.
pub fn char_sprite(ch: char) -> Sprite {
    let lower = fold(ch).to_ascii_lowercase();
    // The sheet has no glyph for angle brackets or braces; Winamp draws them
    // with the square brackets, which is what the submenu arrow relies on.
    let lower = match lower {
        '<' | '{' => '[',
        '>' | '}' => ']',
        other => other,
    };
    for (row, chars) in FONT_ROWS.iter().enumerate() {
        if let Some(col) = chars.chars().position(|c| c == lower) {
            return s(
                Sheet::Text,
                col as u32 * CHAR_W,
                row as u32 * CHAR_H,
                CHAR_W,
                CHAR_H,
            );
        }
    }
    s(Sheet::Text, 30 * CHAR_W, 0, CHAR_W, CHAR_H)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_is_glyph_thirty_of_the_first_row() {
        assert_eq!(char_sprite(' '), s(Sheet::Text, 150, 0, 5, 6));
    }

    #[test]
    fn letters_are_case_insensitive() {
        assert_eq!(char_sprite('A'), char_sprite('a'));
        assert_eq!(char_sprite('a'), s(Sheet::Text, 0, 0, 5, 6));
        assert_eq!(char_sprite('z'), s(Sheet::Text, 125, 0, 5, 6));
    }

    #[test]
    fn digits_and_punctuation_are_on_the_second_row() {
        assert_eq!(char_sprite('0'), s(Sheet::Text, 0, 6, 5, 6));
        assert_eq!(char_sprite(':'), s(Sheet::Text, 60, 6, 5, 6));
    }

    #[test]
    fn angle_brackets_and_braces_reuse_the_square_bracket_glyphs() {
        assert_eq!(char_sprite('<'), char_sprite('['));
        assert_eq!(char_sprite('>'), char_sprite(']'));
        assert_eq!(char_sprite('{'), char_sprite('['));
        assert_eq!(char_sprite('}'), char_sprite(']'));
        // And they are real glyphs, not the space fallback.
        assert_ne!(char_sprite('>'), char_sprite(' '));
    }

    #[test]
    fn accented_letters_the_sheet_lacks_use_their_base_letter() {
        assert_eq!(char_sprite('\u{e9}'), char_sprite('e')); // é
        assert_eq!(char_sprite('\u{c9}'), char_sprite('e')); // É
        assert_eq!(char_sprite('\u{f1}'), char_sprite('n')); // ñ
        assert_eq!(char_sprite('\u{fc}'), char_sprite('u')); // ü
        assert_eq!(char_sprite('\u{2013}'), char_sprite('-')); // en dash
        assert_eq!(char_sprite('\u{2019}'), char_sprite('\'')); // curly apostrophe
    }

    #[test]
    fn the_accented_letters_the_sheet_has_keep_their_own_glyphs() {
        assert_eq!(char_sprite('\u{c5}'), s(Sheet::Text, 0, 12, 5, 6)); // Å
        assert_eq!(char_sprite('\u{e5}'), char_sprite('\u{c5}'), "å uses Å");
        assert_eq!(char_sprite('\u{f6}'), char_sprite('\u{d6}'), "ö uses Ö");
        assert_eq!(char_sprite('\u{e4}'), char_sprite('\u{c4}'), "ä uses Ä");
        assert_ne!(char_sprite('\u{c5}'), char_sprite('a'));
    }

    #[test]
    fn unknown_characters_fall_back_to_space() {
        assert_eq!(char_sprite('\u{4e2d}'), char_sprite(' '));
    }

    #[test]
    fn eq_slider_filmstrip_wraps_onto_a_second_row() {
        assert_eq!(eq_slider_well(0), s(Sheet::Eqmain, 13, 164, 14, 63));
        assert_eq!(eq_slider_well(13), s(Sheet::Eqmain, 208, 164, 14, 63));
        assert_eq!(eq_slider_well(14), s(Sheet::Eqmain, 13, 229, 14, 63));
        assert_eq!(eq_slider_well(27), s(Sheet::Eqmain, 208, 229, 14, 63));
    }

    #[test]
    fn volume_filmstrip_uses_a_fifteen_pixel_pitch() {
        assert_eq!(volume_well(0), s(Sheet::Volume, 0, 0, 68, 13));
        assert_eq!(volume_well(27), s(Sheet::Volume, 0, 405, 68, 13));
    }
}
