//! Pop-up menus.
//!
//! Winamp uses native menus; we draw our own with the skin's bitmap font so
//! the menus look like they belong to the skin and behave identically on
//! Windows, macOS and Linux. Each menu is a small borderless window.

use std::path::PathBuf;

use rustamp_skin::{sprites, Skin};
use rustamp_ui::canvas::{Canvas, Rect};

/// Height of one menu row.
pub const ITEM_H: u32 = 12;
/// Height of a separator row.
pub const SEPARATOR_H: u32 = 5;
/// Padding around the label.
const PAD_X: u32 = 8;
/// Space reserved on the left for the check mark.
const CHECK_W: u32 = 10;
/// Space reserved on the right for a submenu arrow.
const ARROW_W: u32 = 10;

/// Which menu to build. The app turns these into concrete item lists so the
/// menu code stays free of application state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuId {
    /// The main options menu, from the title bar button.
    Options,
    PlaybackDevice,
    MediaFolders,
    MidiSoundFont,
    Skins,
    Visualization,
    AnalyzerStyle,
    ScopeStyle,
    Repeat,
    Crossfade,
    Playback,
    PlaylistAdd,
    PlaylistRemove,
    PlaylistSelect,
    PlaylistMisc,
    PlaylistList,
    /// Which collection "Add playing track" drops tracks into.
    CollectInto,
    /// A saved collection to open in the playlist.
    CollectionsLoad,
    EqPresets,
}

/// What choosing an item does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(MenuId),
    Play,
    Pause,
    Stop,
    FadeOut,
    ToggleStopAfterCurrent,
    SetCrossfade(u32),
    Next,
    Previous,
    OpenFiles,
    OpenFolder,
    AddFolderToLibrary,
    RemoveLibraryFolder(PathBuf),
    RescanLibrary,
    AddLibraryToPlaylist,
    SelectDevice(Option<String>),
    ChooseSoundFont,
    ClearSoundFont,
    LoadSkinFile,
    SelectSkin(Option<PathBuf>),
    SetVisualization(crate::config::VisSetting),
    SetVisBars(crate::config::BarSetting),
    SetVisPalette(crate::config::PaletteSetting),
    SetVisScope(crate::config::ScopeSetting),
    ToggleVisPeaks,
    ToggleVisWindow,
    SetRepeat(crate::config::RepeatSetting),
    ToggleShuffle,
    ToggleEqualizer,
    TogglePlaylist,
    ToggleAlwaysOnTop,
    ToggleDoubleSize,
    ToggleExplorer,
    ToggleMediaKeys,
    ToggleTray,
    ToggleMinimizeToTray,
    ToggleTimeDisplay,
    NewPlaylist,
    LoadPlaylist,
    SavePlaylist,
    /// Make this collection the one tracks are added to.
    SelectCollection(String),
    /// Name a new collection and start adding to it.
    NewCollection,
    /// Add the playing track to the chosen collection.
    CollectPlaying,
    /// Add the selected playlist rows to the chosen collection.
    CollectSelection,
    /// Open a collection in the playlist.
    LoadCollection(String),
    /// Choose where collections are kept, so they can sit with the music.
    ChooseCollectionsFolder,
    RemoveSelected,
    RemoveAll,
    CropToSelection,
    SelectAll,
    SelectNone,
    InvertSelection,
    SortByTitle,
    SortByPath,
    ReversePlaylist,
    ApplyEqPreset(&'static str),
    ResetEqualizer,
    FileInfo,
    About,
    Exit,
}

/// One row of a menu.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub action: Option<Action>,
    pub checked: bool,
    pub enabled: bool,
    pub separator: bool,
    /// Draws a submenu arrow.
    pub submenu: bool,
}

impl Item {
    pub fn new(label: impl Into<String>, action: Action) -> Item {
        Item {
            label: label.into(),
            action: Some(action),
            checked: false,
            enabled: true,
            separator: false,
            submenu: false,
        }
    }

    pub fn submenu(label: impl Into<String>, id: MenuId) -> Item {
        Item {
            submenu: true,
            ..Item::new(label, Action::Open(id))
        }
    }

    pub fn separator() -> Item {
        Item {
            label: String::new(),
            action: None,
            checked: false,
            enabled: false,
            separator: true,
            submenu: false,
        }
    }

    pub fn checked(mut self, checked: bool) -> Item {
        self.checked = checked;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Item {
        self.enabled = enabled;
        self
    }

    /// A row that only labels the section below it.
    pub fn heading(label: impl Into<String>) -> Item {
        Item {
            label: label.into(),
            action: None,
            checked: false,
            enabled: false,
            separator: false,
            submenu: false,
        }
    }
}

/// A built menu, ready to size, draw and hit test.
#[derive(Clone, Debug)]
pub struct Menu {
    /// Which menu this is, so the app can rebuild it after state changes.
    pub id: MenuId,
    pub items: Vec<Item>,
}

impl Menu {
    pub fn new(id: MenuId, items: Vec<Item>) -> Menu {
        Menu { id, items }
    }

    /// True for menus anchored to the playlist's bottom bar, which have to
    /// open upwards and place their submenus above the anchor too.
    pub fn opens_upward(&self) -> bool {
        matches!(
            self.id,
            MenuId::PlaylistAdd
                | MenuId::PlaylistRemove
                | MenuId::PlaylistSelect
                | MenuId::PlaylistMisc
                | MenuId::PlaylistList
                // Submenus of the list menu, so they follow it upwards.
                | MenuId::CollectInto
                | MenuId::CollectionsLoad
        )
    }

    /// Size in skin pixels.
    pub fn size(&self) -> (u32, u32) {
        let longest = self
            .items
            .iter()
            .map(|i| i.label.chars().count() as u32)
            .max()
            .unwrap_or(0);
        let width = (CHECK_W + longest * sprites::CHAR_W + ARROW_W + PAD_X).max(70);
        let height: u32 = self
            .items
            .iter()
            .map(|i| if i.separator { SEPARATOR_H } else { ITEM_H })
            .sum::<u32>()
            + 2;
        (width, height.max(ITEM_H + 2))
    }

    /// Top edge of row `index`, relative to the menu.
    fn item_top(&self, index: usize) -> u32 {
        1 + self
            .items
            .iter()
            .take(index)
            .map(|i| if i.separator { SEPARATOR_H } else { ITEM_H })
            .sum::<u32>()
    }

    /// The selectable item at `y`, if any. Separators and disabled rows do
    /// not respond.
    pub fn item_at(&self, y: i32) -> Option<usize> {
        if y < 0 {
            return None;
        }
        for (i, item) in self.items.iter().enumerate() {
            let top = self.item_top(i) as i32;
            let h = if item.separator { SEPARATOR_H } else { ITEM_H } as i32;
            if y >= top && y < top + h {
                return (!item.separator && item.enabled && item.action.is_some()).then_some(i);
            }
        }
        None
    }

    /// The action of row `index`, if it has one.
    pub fn action(&self, index: usize) -> Option<Action> {
        self.items.get(index).and_then(|i| i.action.clone())
    }

    /// Draw onto a canvas sized to `size()`.
    pub fn draw(&self, canvas: &mut Canvas, skin: &Skin, hovered: Option<usize>) {
        let (w, h) = self.size();
        let background = 0xFF20_2020;
        let border = skin.playlist.normal.argb();
        let highlight = skin.playlist.selected_bg.argb();
        let text = skin.playlist.normal.argb();
        let dim = 0xFF80_8080;

        canvas.clear(background);
        canvas.stroke_rect(Rect::new(0, 0, w, h), border);

        for (i, item) in self.items.iter().enumerate() {
            let top = self.item_top(i) as i32;
            if item.separator {
                canvas.fill_rect(Rect::new(3, top + 2, w - 6, 1), dim);
                continue;
            }
            let row = Rect::new(1, top, w - 2, ITEM_H);
            if hovered == Some(i) && item.enabled {
                canvas.fill_rect(row, highlight);
            }
            // Glyphs are 6px tall in a 12px row.
            let ty = top + 3;
            // The font sheet is a single colour on an opaque cell background,
            // so draw it masked: only the strokes land, in the colour this row
            // wants. Disabled rows come out dimmed for free.
            let ink = if item.enabled { text } else { dim };
            if item.checked {
                canvas.text_masked(skin, "*", Rect::new(3, ty, CHECK_W, 6), ink);
            }
            canvas.text_masked(
                skin,
                &item.label,
                Rect::new(CHECK_W as i32, ty, w - CHECK_W - ARROW_W, 6),
                ink,
            );
            if item.submenu {
                // The 5x6 font has no arrow glyph — Winamp's native menus drew
                // their own — so draw a small triangle rather than borrowing
                // the square bracket the font substitutes for '>'.
                submenu_arrow(canvas, (w - ARROW_W + 3) as i32, ty, ink);
            }
        }
    }
}

/// A small right-pointing triangle, five pixels tall, drawn from `(x, y)`.
fn submenu_arrow(canvas: &mut Canvas, x: i32, y: i32, ink: u32) {
    const ROWS: [u32; 5] = [1, 2, 3, 2, 1];
    for (row, width) in ROWS.iter().enumerate() {
        canvas.fill_rect(Rect::new(x, y + row as i32, *width, 1), ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Menu {
        Menu::new(
            MenuId::Options,
            vec![
                Item::new("Play", Action::Play),
                Item::new("Pause", Action::Pause).enabled(false),
                Item::separator(),
                Item::submenu("Playback device", MenuId::PlaybackDevice),
                Item::new("Shuffle", Action::ToggleShuffle).checked(true),
                Item::separator(),
                Item::new("Exit", Action::Exit),
            ],
        )
    }

    #[test]
    fn the_menu_is_wide_enough_for_its_longest_label() {
        let (w, _) = sample().size();
        let longest = "Playback device".chars().count() as u32 * sprites::CHAR_W;
        assert!(w > longest, "width {w} does not fit a {longest}px label");
    }

    #[test]
    fn the_menu_height_accounts_for_separators() {
        let (_, h) = sample().size();
        // 5 items + 2 separators + 1px border top and bottom.
        assert_eq!(h, 5 * ITEM_H + 2 * SEPARATOR_H + 2);
    }

    #[test]
    fn an_empty_menu_still_has_a_usable_size() {
        let (w, h) = Menu::new(MenuId::Options, vec![]).size();
        assert!(w >= 70 && h >= ITEM_H);
    }

    #[test]
    fn clicking_a_row_returns_its_action() {
        let menu = sample();
        // First row starts 1px in for the border.
        assert_eq!(
            menu.item_at(1).and_then(|i| menu.action(i)),
            Some(Action::Play)
        );
        let disabled = ITEM_H as i32 + 1 + 1;
        assert_eq!(menu.item_at(disabled), None, "disabled row");
    }

    #[test]
    fn separators_are_not_selectable() {
        let menu = sample();
        let separator_y = menu.item_top(2) as i32 + 1;
        assert_eq!(menu.item_at(separator_y), None);
    }

    #[test]
    fn submenu_rows_open_their_submenu() {
        let menu = sample();
        let y = menu.item_top(3) as i32 + 2;
        assert_eq!(
            menu.item_at(y).and_then(|i| menu.action(i)),
            Some(Action::Open(MenuId::PlaybackDevice))
        );
    }

    #[test]
    fn every_row_maps_back_to_the_item_that_drew_it() {
        let menu = sample();
        for (i, item) in menu.items.iter().enumerate() {
            if item.separator || !item.enabled {
                continue;
            }
            let y = menu.item_top(i) as i32 + 2;
            assert_eq!(menu.item_at(y), Some(i), "row {i} ({})", item.label);
        }
    }

    #[test]
    fn clicks_outside_the_menu_select_nothing() {
        let menu = sample();
        assert_eq!(menu.item_at(-5), None);
        assert_eq!(menu.item_at(10_000), None);
    }

    #[test]
    fn the_submenu_arrow_is_a_triangle_that_points_right() {
        let mut canvas = Canvas::new(8, 8);
        submenu_arrow(&mut canvas, 1, 1, 0xFFFF_FFFF);
        let width_of = |row: u32| {
            (0..8u32)
                .filter(|x| canvas.pixel(*x, row) == 0xFFFF_FFFF)
                .count()
        };
        // Widest in the middle, tapering to a point at both ends.
        assert_eq!(width_of(1), 1);
        assert_eq!(width_of(3), 3);
        assert_eq!(width_of(5), 1);
        assert_eq!(width_of(6), 0, "the arrow is five rows tall");
    }

    #[test]
    fn playlist_menus_open_upward_and_others_do_not() {
        assert!(Menu::new(MenuId::PlaylistAdd, vec![]).opens_upward());
        assert!(Menu::new(MenuId::PlaylistList, vec![]).opens_upward());
        assert!(!Menu::new(MenuId::Options, vec![]).opens_upward());
        assert!(!Menu::new(MenuId::Skins, vec![]).opens_upward());
    }

    #[test]
    fn headings_are_labels_rather_than_choices() {
        let menu = Menu::new(MenuId::Skins, vec![Item::heading("Installed skins")]);
        assert_eq!(menu.item_at(2), None);
    }
}
