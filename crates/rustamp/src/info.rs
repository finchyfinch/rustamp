//! The File Info window — Winamp's Alt+3 and the I on the clutterbar — and
//! the tag editor inside it.
//!
//! The chrome is drawn like the menus, in the skin's bitmap font: section
//! headings, labels, buttons. Everything that comes from the file — names,
//! tags, properties — is set in the embedded TrueType font instead, drawn at
//! the screen's own resolution after the skin has been scaled up (see
//! [`rustamp_ui::text`]), so it keeps its case and accents and stays sharp at
//! any scale. For a file RustAmp can write, the tag fields are edit boxes.

use std::path::Path;
use std::time::{Duration, Instant};

use rustamp_audio::decode::TrackInfo;
use rustamp_library::{format_duration, FileDetails, TagFields};
use rustamp_skin::{sprites::CHAR_W, Skin};
use rustamp_ui::canvas::{Canvas, Rect};
use rustamp_ui::text::{PxRect, Surface, TextFont};

/// As wide as the main window, so it lines up under the title bar.
pub const WIDTH: u32 = 275;
/// Space between the border and the content.
const PAD: i32 = 5;
/// Top of the first line.
const TOP: i32 = 3;
/// Height of a heading, a value line or a note.
const ROW_H: u32 = 11;
/// Height of a line holding an edit box.
const FIELD_ROW_H: u32 = 13;
/// The label column fits the longest label, "Album artist", plus a space.
const LABEL_W: i32 = 13 * CHAR_W as i32;
/// Where values start.
const VALUE_X: i32 = PAD + LABEL_W;
/// Where an edit box starts; its text starts at `VALUE_X`.
const BOX_X: i32 = VALUE_X - 2;
const BOX_H: u32 = 11;
/// Size of the TrueType text, in skin pixels.
pub const TEXT_PX: f32 = 9.0;
/// A value wraps onto at most this many lines before being cut short.
const MAX_LINES: usize = 3;
const BUTTON_W: u32 = 44;
const BUTTON_H: u32 = 13;
/// The footer: a gap, the buttons, a margin.
const FOOTER_H: u32 = 21;
/// How long the caret stays on, and then off.
const BLINK: Duration = Duration::from_millis(530);

const BACKGROUND: u32 = 0xFF20_2020;
const DIM: u32 = 0xFF80_8080;
const BOX_EDGE: u32 = 0xFF60_6060;
const BUTTON_FACE: u32 = 0xFF30_3030;
const BUTTON_DOWN: u32 = 0xFF18_1818;
const ERROR: u32 = 0xFFFF_7070;

fn box_w() -> u32 {
    (WIDTH as i32 - PAD - BOX_X) as u32
}

/// Room for a read-only value.
fn value_w() -> f32 {
    (WIDTH as i32 - VALUE_X - PAD) as f32
}

/// Room for text inside an edit box.
fn box_inner_w() -> f32 {
    (box_w() - 4) as f32
}

/// One line of the panel.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    /// A label — on a value's first line only — and some of the value.
    Value(Option<String>, String),
    /// Dimmed text across the full width.
    Note(String),
    /// The edit box for [`TagFields::LABELS`]`[n]`.
    Field(usize),
}

#[derive(Clone, Debug, PartialEq)]
struct Placed {
    line: Line,
    top: i32,
    height: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Button {
    Save,
    Cancel,
    Close,
}

/// A key the editor understands, already translated from the platform's.
#[derive(Clone, Debug, PartialEq)]
pub enum EditKey {
    Text(String),
    /// Text from the clipboard.
    Paste(String),
    Backspace,
    Delete,
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Tab,
    Enter,
    Escape,
    SelectAll,
    Copy,
    Cut,
}

/// What the app should do after an input.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Nothing,
    Close,
    /// Write these fields into the file. Boxed: it dwarfs the other variants.
    Save(Box<TagFields>),
    /// Put this on the clipboard.
    Copy(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Error(String),
    /// Why there is nothing to edit.
    Hint(String),
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn byte_index(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// A caret and a selection in one line of text, counted in characters.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct LineEdit {
    caret: usize,
    /// The other end of the selection; equal to `caret` when there is none.
    anchor: usize,
}

impl LineEdit {
    fn at_end(text: &str) -> LineEdit {
        let end = char_len(text);
        LineEdit {
            caret: end,
            anchor: end,
        }
    }

    fn all(text: &str) -> LineEdit {
        LineEdit {
            caret: char_len(text),
            anchor: 0,
        }
    }

    fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn selected<'a>(&self, text: &'a str) -> &'a str {
        let (a, b) = self.selection();
        &text[byte_index(text, a)..byte_index(text, b)]
    }

    fn move_to(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    /// Remove the selection, if there is one.
    fn delete_selection(&mut self, text: &mut String) -> bool {
        let (a, b) = self.selection();
        if a == b {
            return false;
        }
        text.replace_range(byte_index(text, a)..byte_index(text, b), "");
        self.move_to(a, false);
        true
    }

    /// Type `typed` over the selection. A tag field is one line, so line
    /// breaks and tabs become spaces and other control characters are
    /// dropped.
    fn insert(&mut self, text: &mut String, typed: &str) {
        let clean: String = typed
            .chars()
            .map(|c| {
                if matches!(c, '\n' | '\r' | '\t') {
                    ' '
                } else {
                    c
                }
            })
            .filter(|c| !c.is_control())
            .collect();
        self.delete_selection(text);
        text.insert_str(byte_index(text, self.caret), &clean);
        self.move_to(self.caret + char_len(&clean), false);
    }

    fn backspace(&mut self, text: &mut String) {
        if self.delete_selection(text) || self.caret == 0 {
            return;
        }
        let range = byte_index(text, self.caret - 1)..byte_index(text, self.caret);
        text.replace_range(range, "");
        self.move_to(self.caret - 1, false);
    }

    fn delete(&mut self, text: &mut String) {
        if self.delete_selection(text) || self.caret >= char_len(text) {
            return;
        }
        let range = byte_index(text, self.caret)..byte_index(text, self.caret + 1);
        text.replace_range(range, "");
    }

    fn left(&mut self, extend: bool) {
        let (a, b) = self.selection();
        if !extend && a != b {
            self.move_to(a, false);
        } else {
            self.move_to(self.caret.saturating_sub(1), extend);
        }
    }

    fn right(&mut self, text: &str, extend: bool) {
        let (a, b) = self.selection();
        if !extend && a != b {
            self.move_to(b, false);
        } else {
            self.move_to((self.caret + 1).min(char_len(text)), extend);
        }
    }

    /// To the start of this word, or the previous one.
    fn word_left(&mut self, text: &str, extend: bool) {
        let chars: Vec<char> = text.chars().collect();
        let mut i = self.caret.min(chars.len());
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.move_to(i, extend);
    }

    /// To the start of the next word.
    fn word_right(&mut self, text: &str, extend: bool) {
        let chars: Vec<char> = text.chars().collect();
        let mut i = self.caret.min(chars.len());
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        self.move_to(i, extend);
    }
}

/// The tag fields being edited.
#[derive(Clone, Debug)]
struct Editor {
    fields: TagFields,
    /// What the file holds, to tell whether anything has changed.
    original: TagFields,
    focus: usize,
    edit: LineEdit,
    /// How far the focused field's text is scrolled left, in skin pixels,
    /// to keep the caret in view.
    scroll: f32,
    /// When the caret last moved; it shows solidly for a moment after.
    blink_from: Instant,
    /// A mouse drag in the focused field is selecting text.
    selecting: bool,
}

impl Editor {
    fn new(fields: TagFields) -> Editor {
        let mut editor = Editor {
            edit: LineEdit::at_end(fields.get(0)),
            original: fields.clone(),
            fields,
            focus: 0,
            scroll: 0.0,
            blink_from: Instant::now(),
            selecting: false,
        };
        editor.fit_scroll();
        editor
    }

    fn text(&self) -> &str {
        self.fields.get(self.focus)
    }

    fn touch(&mut self) {
        self.blink_from = Instant::now();
    }

    fn focus_on(&mut self, field: usize, edit: LineEdit) {
        self.focus = field;
        self.edit = edit;
        self.scroll = 0.0;
        self.touch();
        self.fit_scroll();
    }

    /// The caret position a click at skin x-coordinate `x` means.
    fn index_at(&self, x: f32) -> usize {
        TextFont::embedded().index_at(self.text(), TEXT_PX, x - VALUE_X as f32 + self.scroll)
    }

    /// Scroll the focused field just enough to keep the caret visible.
    fn fit_scroll(&mut self) {
        let bounds = TextFont::embedded().boundaries(self.text(), TEXT_PX);
        let caret = bounds[self.edit.caret.min(bounds.len() - 1)];
        let total = bounds[bounds.len() - 1];
        let room = box_inner_w() - 1.0;
        if total <= room {
            self.scroll = 0.0;
            return;
        }
        if caret - self.scroll > room {
            self.scroll = caret - room;
        }
        if caret < self.scroll {
            self.scroll = caret;
        }
        self.scroll = self.scroll.clamp(0.0, total - room);
    }

    fn caret_visible(&self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.blink_from).as_millis();
        (elapsed / BLINK.as_millis()).is_multiple_of(2)
    }
}

pub struct InfoPanel {
    lines: Vec<Placed>,
    editor: Option<Editor>,
    status: Option<Status>,
    hovered: Option<Button>,
    pressed: Option<Button>,
}

impl InfoPanel {
    #[cfg(test)]
    pub fn is_editable(&self) -> bool {
        self.editor.is_some()
    }

    /// True once a field differs from what the file holds.
    pub fn is_dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(|e| e.fields != e.original)
    }

    /// Show a message in the footer, such as why saving failed.
    pub fn set_error(&mut self, message: String) {
        self.status = Some(Status::Error(message));
    }

    fn bottom(&self) -> i32 {
        self.lines.last().map_or(TOP, |p| p.top + p.height as i32)
    }

    fn footer_top(&self) -> i32 {
        self.bottom() + 3
    }

    /// Size in skin pixels.
    pub fn size(&self) -> (u32, u32) {
        (WIDTH, self.footer_top() as u32 + FOOTER_H)
    }

    fn buttons(&self) -> Vec<(Button, Rect)> {
        let y = self.footer_top() + 4;
        let right = WIDTH as i32 - PAD;
        let at = |slot: i32| {
            Rect::new(
                right - slot * (BUTTON_W as i32 + 4) + 4,
                y,
                BUTTON_W,
                BUTTON_H,
            )
        };
        if self.editor.is_some() {
            vec![(Button::Save, at(2)), (Button::Cancel, at(1))]
        } else {
            vec![(Button::Close, at(1))]
        }
    }

    fn button_enabled(&self, button: Button) -> bool {
        button != Button::Save || self.is_dirty()
    }

    fn button_at(&self, x: f32, y: f32) -> Option<Button> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.buttons()
            .into_iter()
            .find(|(b, r)| r.contains(x, y) && self.button_enabled(*b))
            .map(|(b, _)| b)
    }

    fn box_rect(placed: &Placed) -> Rect {
        Rect::new(BOX_X, placed.top + 1, box_w(), BOX_H)
    }

    /// The edit box of tag field `field`.
    #[cfg(test)]
    pub fn field_box(&self, field: usize) -> Option<Rect> {
        self.lines
            .iter()
            .find(|p| p.line == Line::Field(field))
            .map(Self::box_rect)
    }

    fn field_at(&self, x: f32, y: f32) -> Option<usize> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.lines.iter().find_map(|p| match p.line {
            Line::Field(i) if Self::box_rect(p).contains(x, y) => Some(i),
            _ => None,
        })
    }

    // --------------------------------------------------------------- input

    /// A key press, while this window has the keyboard.
    pub fn key(&mut self, key: EditKey, shift: bool) -> Outcome {
        let Some(editor) = self.editor.as_mut() else {
            return match key {
                EditKey::Escape | EditKey::Enter => Outcome::Close,
                _ => Outcome::Nothing,
            };
        };
        match key {
            EditKey::Escape => return Outcome::Close,
            EditKey::Enter => return self.try_save(),
            EditKey::Tab => {
                // Like a dialog: the next field, with its text selected.
                let count = TagFields::LABELS.len();
                let next = if shift {
                    (editor.focus + count - 1) % count
                } else {
                    (editor.focus + 1) % count
                };
                let all = LineEdit::all(editor.fields.get(next));
                editor.focus_on(next, all);
                return Outcome::Nothing;
            }
            _ => {}
        }

        let text = editor
            .fields
            .get_mut(editor.focus)
            .expect("the focus is always a real field");
        let mut outcome = Outcome::Nothing;
        match key {
            EditKey::Text(typed) | EditKey::Paste(typed) => editor.edit.insert(text, &typed),
            EditKey::Backspace => editor.edit.backspace(text),
            EditKey::Delete => editor.edit.delete(text),
            EditKey::Left => editor.edit.left(shift),
            EditKey::Right => editor.edit.right(text, shift),
            EditKey::WordLeft => editor.edit.word_left(text, shift),
            EditKey::WordRight => editor.edit.word_right(text, shift),
            EditKey::Home => editor.edit.move_to(0, shift),
            EditKey::End => editor.edit.move_to(char_len(text), shift),
            EditKey::SelectAll => editor.edit = LineEdit::all(text),
            EditKey::Copy => {
                let selected = editor.edit.selected(text);
                if !selected.is_empty() {
                    outcome = Outcome::Copy(selected.to_string());
                }
            }
            EditKey::Cut => {
                let selected = editor.edit.selected(text).to_string();
                if !selected.is_empty() {
                    editor.edit.delete_selection(text);
                    outcome = Outcome::Copy(selected);
                }
            }
            EditKey::Escape | EditKey::Enter | EditKey::Tab => {}
        }
        editor.touch();
        editor.fit_scroll();
        // Editing again means the last complaint no longer applies.
        if matches!(self.status, Some(Status::Error(_))) {
            self.status = None;
        }
        outcome
    }

    /// Save if anything changed and every field is valid; otherwise say
    /// what is wrong and put the caret there.
    fn try_save(&mut self) -> Outcome {
        let Some(editor) = self.editor.as_mut() else {
            return Outcome::Close;
        };
        if editor.fields == editor.original {
            return Outcome::Close;
        }
        match editor.fields.validate() {
            Ok(()) => Outcome::Save(Box::new(editor.fields.clone())),
            Err(e) => {
                if let Some(field) = e.field_index() {
                    let all = LineEdit::all(editor.fields.get(field));
                    editor.focus_on(field, all);
                }
                self.status = Some(Status::Error(e.to_string()));
                Outcome::Nothing
            }
        }
    }

    /// The left button went down at skin coordinates `(x, y)`.
    pub fn press(&mut self, x: f32, y: f32) {
        if let Some(button) = self.button_at(x, y) {
            self.pressed = Some(button);
            return;
        }
        let Some(field) = self.field_at(x, y) else {
            return;
        };
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if editor.focus != field {
            editor.focus_on(field, LineEdit::default());
        }
        let caret = editor.index_at(x);
        editor.edit = LineEdit {
            caret,
            anchor: caret,
        };
        editor.selecting = true;
        editor.touch();
        editor.fit_scroll();
    }

    /// The pointer moved to `(x, y)`. Returns true over an edit box, where
    /// the pointer should become a text cursor.
    pub fn pointer_moved(&mut self, x: f32, y: f32) -> bool {
        self.hovered = self.button_at(x, y);
        if let Some(editor) = self.editor.as_mut().filter(|e| e.selecting) {
            editor.edit.caret = editor.index_at(x);
            editor.touch();
            editor.fit_scroll();
        }
        self.field_at(x, y).is_some()
    }

    /// The left button came up at `(x, y)`.
    pub fn release(&mut self, x: f32, y: f32) -> Outcome {
        if let Some(editor) = self.editor.as_mut() {
            editor.selecting = false;
        }
        match self.pressed.take() {
            Some(button) if self.button_at(x, y) == Some(button) => match button {
                Button::Save => self.try_save(),
                Button::Cancel | Button::Close => Outcome::Close,
            },
            _ => Outcome::Nothing,
        }
    }

    // ------------------------------------------------------------- drawing

    /// Draw the chrome onto a canvas sized to `size()`.
    pub fn draw(&self, canvas: &mut Canvas, skin: &Skin) {
        let (w, h) = self.size();
        let normal = skin.playlist.normal.argb();
        let current = skin.playlist.current.argb();
        let highlight = skin.playlist.selected_bg.argb();
        let field_bg = skin.playlist.normal_bg.argb();

        canvas.clear(BACKGROUND);
        canvas.stroke_rect(Rect::new(0, 0, w, h), normal);

        for placed in &self.lines {
            let top = placed.top;
            match &placed.line {
                Line::Heading(text) => {
                    canvas.fill_rect(Rect::new(1, top, w - 2, placed.height), highlight);
                    canvas.text_masked(
                        skin,
                        text,
                        Rect::new(PAD, top + 3, w - 2 * PAD as u32, 6),
                        current,
                    );
                }
                Line::Value(Some(label), _) => {
                    canvas.text_masked(
                        skin,
                        label,
                        Rect::new(PAD, top + 3, LABEL_W as u32, 6),
                        normal,
                    );
                }
                Line::Value(None, _) | Line::Note(_) => {}
                Line::Field(i) => {
                    let label = TagFields::LABELS[*i];
                    canvas.text_masked(
                        skin,
                        label,
                        Rect::new(PAD, top + 4, LABEL_W as u32, 6),
                        normal,
                    );
                    let focused = self.editor.as_ref().is_some_and(|e| e.focus == *i);
                    let rect = Self::box_rect(placed);
                    canvas.fill_rect(rect, field_bg);
                    canvas.stroke_rect(rect, if focused { normal } else { BOX_EDGE });
                }
            }
        }

        canvas.fill_rect(Rect::new(3, self.footer_top(), w - 6, 1), DIM);
        for (button, rect) in self.buttons() {
            let enabled = self.button_enabled(button);
            let hovered = enabled && self.hovered == Some(button);
            let face = match (hovered, self.pressed == Some(button)) {
                (true, true) => BUTTON_DOWN,
                (true, false) => highlight,
                _ => BUTTON_FACE,
            };
            canvas.fill_rect(rect, face);
            canvas.stroke_rect(rect, if hovered { normal } else { BOX_EDGE });
            let label = match button {
                Button::Save => "Save",
                Button::Cancel => "Cancel",
                Button::Close => "Close",
            };
            let text_w = label.len() as u32 * CHAR_W;
            let x = rect.x + (rect.w.saturating_sub(text_w) / 2) as i32;
            canvas.text_masked(
                skin,
                label,
                Rect::new(x, rect.y + 3, text_w, 6),
                if enabled { current } else { DIM },
            );
        }
    }

    /// Draw the text, at full resolution, onto the surface the chrome was
    /// scaled into at `scale`.
    pub fn draw_text(&self, surface: &mut Surface, scale: u32, skin: &Skin, now: Instant) {
        let font = TextFont::embedded();
        let s = scale.max(1) as f32;
        let px = TEXT_PX * s;
        let ink = skin.playlist.current.argb();
        let whole = PxRect::new(0, 0, surface.width as i32, surface.height as i32);
        // Centre the text's ascent and descent in a line.
        let centre = font.ascent(TEXT_PX) + font.descent(TEXT_PX);
        let baseline = |top: i32, height: u32| (top as f32 + (height as f32 + centre) / 2.0) * s;

        for placed in &self.lines {
            let base = baseline(placed.top, placed.height);
            match &placed.line {
                Line::Value(_, text) => {
                    font.draw(surface, text, px, VALUE_X as f32 * s, base, ink, whole)
                }
                Line::Note(text) => font.draw(surface, text, px, PAD as f32 * s, base, DIM, whole),
                Line::Field(i) => {
                    if let Some(editor) = &self.editor {
                        draw_field(surface, s, skin, editor, *i, Self::box_rect(placed), now);
                    }
                }
                Line::Heading(_) => {}
            }
        }

        if let Some(status) = &self.status {
            let (text, colour) = match status {
                Status::Error(text) => (text, ERROR),
                Status::Hint(text) => (text, DIM),
            };
            let buttons_left = self.buttons().first().map_or(WIDTH as i32, |(_, r)| r.x);
            let top = self.footer_top() + 4;
            let clip = scaled(
                Rect::new(PAD, top, (buttons_left - 4 - PAD).max(0) as u32, BUTTON_H),
                s,
            );
            font.draw(
                surface,
                text,
                px,
                PAD as f32 * s,
                baseline(top, BUTTON_H),
                colour,
                clip,
            );
        }
    }
}

/// A rectangle in skin pixels, in surface pixels at scale `s`.
fn scaled(rect: Rect, s: f32) -> PxRect {
    PxRect::new(
        (rect.x as f32 * s) as i32,
        (rect.y as f32 * s) as i32,
        (rect.w as f32 * s) as i32,
        (rect.h as f32 * s) as i32,
    )
}

fn intersect(a: PxRect, b: PxRect) -> PxRect {
    PxRect {
        x0: a.x0.max(b.x0),
        y0: a.y0.max(b.y0),
        x1: a.x1.min(b.x1).max(a.x0.max(b.x0)),
        y1: a.y1.min(b.y1).max(a.y0.max(b.y0)),
    }
}

/// One edit box's text, with the selection and caret when it has focus.
fn draw_field(
    surface: &mut Surface,
    s: f32,
    skin: &Skin,
    editor: &Editor,
    field: usize,
    rect: Rect,
    now: Instant,
) {
    let font = TextFont::embedded();
    let ink = skin.playlist.current.argb();
    let inner = scaled(Rect::new(rect.x + 1, rect.y + 1, rect.w - 2, rect.h - 2), s);
    let text = editor.fields.get(field);
    let focused = editor.focus == field;
    let origin = VALUE_X as f32 - if focused { editor.scroll } else { 0.0 };
    let centre = font.ascent(TEXT_PX) + font.descent(TEXT_PX);
    let baseline = (rect.y as f32 + (rect.h as f32 + centre) / 2.0) * s;

    let bounds = font.boundaries(text, TEXT_PX);
    let at = |index: usize| ((origin + bounds[index.min(bounds.len() - 1)]) * s).round() as i32;
    if focused {
        let (a, b) = editor.edit.selection();
        if a != b {
            let band = PxRect {
                x0: at(a),
                y0: inner.y0,
                x1: at(b),
                y1: inner.y1,
            };
            surface.fill(intersect(band, inner), skin.playlist.selected_bg.argb());
        }
    }
    font.draw(surface, text, TEXT_PX * s, origin * s, baseline, ink, inner);
    if focused && editor.caret_visible(now) {
        let width = ((s / 2.0).round() as i32).max(1);
        let caret = PxRect::new(
            at(editor.edit.caret),
            inner.y0 + 1,
            width,
            inner.y1 - inner.y0 - 2,
        );
        surface.fill(intersect(caret, inner), ink);
    }
}

fn push_value(rows: &mut Vec<Line>, label: &str, text: &str) {
    let parts = wrap(TextFont::embedded(), text, TEXT_PX, value_w());
    for (i, part) in parts.into_iter().enumerate() {
        rows.push(Line::Value((i == 0).then(|| label.to_string()), part));
    }
}

/// Assemble the panel for one file.
///
/// `details` is what the tag reader found. `stream` is what the decoder
/// reported, which is the only source for formats the tag reader does not
/// understand — tracker modules and MIDI, which are synthesised rather than
/// decoded.
pub fn build(path: &Path, details: &FileDetails, stream: Option<&TrackInfo>) -> InfoPanel {
    let mut rows = vec![Line::Heading("File")];
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    push_value(&mut rows, "Name", &name);
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        push_value(&mut rows, "Folder", &folder.to_string_lossy());
    }
    if let Some(size) = details.size_bytes {
        push_value(&mut rows, "Size", &format_size(size));
    }

    rows.push(Line::Heading("Tags"));
    let editor = details
        .writable
        .then(|| Editor::new(details.fields.clone()));
    if editor.is_some() {
        rows.extend((0..TagFields::LABELS.len()).map(Line::Field));
    } else {
        let present = details.fields.present();
        if present.is_empty() {
            // A module's title lives in its header rather than in a tag.
            match stream.and_then(|s| s.title.clone()) {
                Some(title) => push_value(&mut rows, "Title", &title),
                None => rows.push(Line::Note("This file has no tags".into())),
            }
        } else {
            for (label, value) in present {
                push_value(&mut rows, label, &value);
            }
        }
    }

    rows.push(Line::Heading("Audio"));
    let extension = path.extension().map(|e| e.to_string_lossy().into_owned());
    let format = details
        .format
        .clone()
        .or_else(|| stream.map(|s| describe_codec(&s.codec)))
        .or_else(|| extension.as_deref().and_then(describe_known_extension));
    match format {
        Some(format) => push_value(&mut rows, "Format", &format),
        None => rows.push(Line::Note("Not a format RustAmp can read".into())),
    }
    if let Some(length) = details.duration.or(stream.and_then(|s| s.duration)) {
        push_value(&mut rows, "Length", &format_duration(length));
    }
    if let Some(kbps) = details.bitrate_kbps.or(stream.and_then(|s| s.bitrate_kbps)) {
        push_value(&mut rows, "Bitrate", &format!("{kbps} kbps"));
    }
    match stream.filter(|_| details.format.is_none()) {
        // Only the decoder knows this file, so it is synthesised: the rate is
        // what RustAmp renders at, not a property of the file.
        Some(stream) => push_value(
            &mut rows,
            "Playback",
            &format!("Synthesised at {}", format_hz(stream.sample_rate)),
        ),
        None => {
            if let Some(rate) = details.sample_rate {
                push_value(&mut rows, "Sample rate", &format_hz(rate));
            }
            if let Some(channels) = details.channels {
                push_value(&mut rows, "Channels", &describe_channels(channels));
            }
            if let Some(bits) = details.bit_depth {
                push_value(&mut rows, "Bit depth", &format!("{bits}-bit"));
            }
        }
    }

    let status = if details.writable {
        None
    } else if details.format.is_some() {
        Some(Status::Hint("Read-only file: tags can't be changed".into()))
    } else {
        Some(Status::Hint("This format has no tags to edit".into()))
    };

    let mut lines = Vec::with_capacity(rows.len());
    let mut top = TOP;
    for line in rows {
        let height = if matches!(line, Line::Field(_)) {
            FIELD_ROW_H
        } else {
            ROW_H
        };
        lines.push(Placed { line, top, height });
        top += height as i32;
    }
    InfoPanel {
        lines,
        editor,
        status,
        hovered: None,
        pressed: None,
    }
}

/// Break `text` into lines no wider than `width` at `px`, preferring to break
/// after a path separator, then after a space or punctuation, and cutting it
/// short with an ellipsis after [`MAX_LINES`].
fn wrap(font: &TextFont, text: &str, px: f32, width: f32) -> Vec<String> {
    // Comments can span several lines; the panel shows them as one.
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let chars: Vec<char> = clean.chars().collect();
    let bounds = font.boundaries(&clean, px);
    let ellipsis = font.width("\u{2026}", px);
    let mut lines = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        // As many characters as fit, and at least one.
        let mut end = start;
        while end < chars.len() && bounds[end + 1] - bounds[start] <= width {
            end += 1;
        }
        end = end.max(start + 1);
        if end < chars.len() && lines.len() + 1 == MAX_LINES {
            // Out of lines: show what fits beside an ellipsis.
            while end > start + 1 && bounds[end] - bounds[start] + ellipsis > width {
                end -= 1;
            }
            let mut last: String = chars[start..end]
                .iter()
                .collect::<String>()
                .trim_end()
                .to_string();
            last.push('\u{2026}');
            lines.push(last);
            return lines;
        }
        if end < chars.len() {
            // Break in the second half of the line, so a path wraps between
            // folders rather than at a space inside a folder's name.
            let half = start + (end - start) / 2;
            let last = |is_break: fn(char) -> bool| (half..end).rev().find(|&i| is_break(chars[i]));
            if let Some(at) =
                last(|c| matches!(c, '\\' | '/')).or_else(|| last(|c| matches!(c, ' ' | '-' | ',')))
            {
                end = at + 1;
            }
        }
        let line: String = chars[start..end].iter().collect();
        lines.push(line.trim_end().to_string());
        start = end;
        // A continuation line does not start with the space it broke on.
        while start < chars.len() && chars[start] == ' ' {
            start += 1;
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// "4.2 MB (4,412,345 bytes)", the way a file manager shows it.
fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if b < KB * KB {
        format!("{:.1} KB ({} bytes)", b / KB, group_digits(bytes))
    } else if b < KB * KB * KB {
        format!("{:.1} MB ({} bytes)", b / (KB * KB), group_digits(bytes))
    } else {
        format!(
            "{:.2} GB ({} bytes)",
            b / (KB * KB * KB),
            group_digits(bytes)
        )
    }
}

fn format_hz(rate: u32) -> String {
    format!("{} Hz", group_digits(rate as u64))
}

/// Thousands separated with commas.
fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn describe_channels(channels: u8) -> String {
    match channels {
        1 => "Mono".into(),
        2 => "Stereo".into(),
        n => format!("{n} channels"),
    }
}

/// Name a decoder's codec for people.
fn describe_codec(codec: &str) -> String {
    describe_known_extension(codec).unwrap_or_else(|| codec.to_ascii_uppercase())
}

/// Formats known by extension alone: the synthesised ones, which the tag
/// reader has never heard of.
fn describe_known_extension(ext: &str) -> Option<String> {
    let name = match ext.to_ascii_lowercase().as_str() {
        "mod" | "nst" | "wow" => "ProTracker module",
        "s3m" => "Scream Tracker 3 module",
        "xm" => "FastTracker 2 module",
        "it" => "Impulse Tracker module",
        "ult" => "UltraTracker module",
        "mtm" => "MultiTracker module",
        "amf" => "DSMI AMF module",
        "midi" | "mid" | "rmi" => "Standard MIDI file",
        _ => return None,
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn value(panel: &InfoPanel, label: &str) -> Option<String> {
        panel.lines.iter().find_map(|p| match &p.line {
            Line::Value(Some(l), text) if l == label => Some(text.clone()),
            _ => None,
        })
    }

    fn fields() -> TagFields {
        TagFields {
            title: "Teardrop".into(),
            artist: "Massive Attack".into(),
            ..TagFields::default()
        }
    }

    fn flac_details(writable: bool) -> FileDetails {
        FileDetails {
            format: Some("FLAC".into()),
            size_bytes: Some(24_117_248),
            duration: Some(Duration::from_secs(205)),
            bitrate_kbps: Some(941),
            sample_rate: Some(44_100),
            channels: Some(2),
            bit_depth: Some(16),
            fields: fields(),
            writable,
        }
    }

    fn editable() -> InfoPanel {
        build(
            Path::new("/music/03 Teardrop.flac"),
            &flac_details(true),
            None,
        )
    }

    fn title(panel: &InfoPanel) -> &str {
        panel.editor.as_ref().unwrap().fields.get(0)
    }

    fn type_text(panel: &mut InfoPanel, text: &str) {
        panel.key(EditKey::Text(text.into()), false);
    }

    fn module_stream() -> TrackInfo {
        TrackInfo {
            sample_rate: 44_100,
            channels: 2,
            duration: Some(Duration::from_secs(192)),
            bitrate_kbps: None,
            codec: "ult".into(),
            title: Some("Dark Force".into()),
        }
    }

    // ------------------------------------------------------------- content

    #[test]
    fn a_read_only_file_shows_its_tags_and_stream_as_text() {
        let path = PathBuf::from("/music/Mezzanine/03 Teardrop.flac");
        let panel = build(&path, &flac_details(false), None);
        assert!(!panel.is_editable());
        assert_eq!(value(&panel, "Name").as_deref(), Some("03 Teardrop.flac"));
        assert_eq!(value(&panel, "Title").as_deref(), Some("Teardrop"));
        assert_eq!(value(&panel, "Artist").as_deref(), Some("Massive Attack"));
        assert_eq!(value(&panel, "Format").as_deref(), Some("FLAC"));
        assert_eq!(value(&panel, "Length").as_deref(), Some("3:25"));
        assert_eq!(value(&panel, "Bitrate").as_deref(), Some("941 kbps"));
        assert_eq!(value(&panel, "Sample rate").as_deref(), Some("44,100 Hz"));
        assert_eq!(value(&panel, "Channels").as_deref(), Some("Stereo"));
        assert_eq!(value(&panel, "Bit depth").as_deref(), Some("16-bit"));
        assert_eq!(
            value(&panel, "Size").as_deref(),
            Some("23.0 MB (24,117,248 bytes)")
        );
        assert!(matches!(&panel.status, Some(Status::Hint(h)) if h.contains("Read-only")));
    }

    #[test]
    fn a_writable_file_gets_an_edit_box_for_every_field() {
        let panel = editable();
        assert!(panel.is_editable());
        for i in 0..TagFields::LABELS.len() {
            assert!(
                panel.field_box(i).is_some(),
                "no box for {}",
                TagFields::LABELS[i]
            );
        }
        assert_eq!(value(&panel, "Title"), None, "tags are boxes, not text");
        assert_eq!(
            value(&panel, "Format").as_deref(),
            Some("FLAC"),
            "the rest is text"
        );
        assert_eq!(panel.status, None);
        assert!(!panel.is_dirty());
    }

    #[test]
    fn a_module_shows_its_header_title_and_cannot_be_edited() {
        let details = FileDetails {
            size_bytes: Some(80_000),
            ..FileDetails::default()
        };
        let panel = build(Path::new("DARKFORC.ULT"), &details, Some(&module_stream()));
        assert!(!panel.is_editable());
        assert_eq!(value(&panel, "Title").as_deref(), Some("Dark Force"));
        assert_eq!(
            value(&panel, "Format").as_deref(),
            Some("UltraTracker module")
        );
        assert_eq!(
            value(&panel, "Playback").as_deref(),
            Some("Synthesised at 44,100 Hz")
        );
        assert_eq!(
            value(&panel, "Sample rate"),
            None,
            "the file has no sample rate"
        );
        assert!(matches!(&panel.status, Some(Status::Hint(h)) if h.contains("no tags")));
    }

    #[test]
    fn a_file_with_no_tags_says_so() {
        let details = FileDetails {
            format: Some("WAV".into()),
            ..FileDetails::default()
        };
        let panel = build(Path::new("take1.wav"), &details, None);
        assert!(panel
            .lines
            .iter()
            .any(|p| p.line == Line::Note("This file has no tags".into())));
    }

    #[test]
    fn a_midi_file_is_named_even_when_it_cannot_be_opened() {
        let panel = build(Path::new("2001.mid"), &FileDetails::default(), None);
        assert_eq!(
            value(&panel, "Format").as_deref(),
            Some("Standard MIDI file")
        );
    }

    #[test]
    fn the_panel_grows_with_its_contents() {
        let short = build(Path::new("a.wav"), &FileDetails::default(), None);
        let long = editable();
        assert_eq!(short.size().0, WIDTH);
        assert!(long.size().1 > short.size().1);
    }

    // ------------------------------------------------------------- editing

    #[test]
    fn typing_goes_into_the_focused_field() {
        let mut panel = editable();
        // The caret starts at the end of the title.
        type_text(&mut panel, " (live)");
        assert_eq!(title(&panel), "Teardrop (live)");
        assert!(panel.is_dirty());
    }

    #[test]
    fn escape_closes_without_saving() {
        let mut panel = editable();
        type_text(&mut panel, "!");
        assert_eq!(panel.key(EditKey::Escape, false), Outcome::Close);
    }

    #[test]
    fn enter_saves_what_changed_and_just_closes_when_nothing_did() {
        let mut panel = editable();
        assert_eq!(panel.key(EditKey::Enter, false), Outcome::Close);
        let mut panel = editable();
        type_text(&mut panel, "!");
        let expected = TagFields {
            title: "Teardrop!".into(),
            ..fields()
        };
        assert_eq!(
            panel.key(EditKey::Enter, false),
            Outcome::Save(Box::new(expected))
        );
    }

    #[test]
    fn a_bad_year_stops_the_save_and_puts_the_caret_there() {
        let mut panel = editable();
        let year = TagFields::LABELS.iter().position(|l| *l == "Year").unwrap();
        for _ in 0..year {
            panel.key(EditKey::Tab, false);
        }
        type_text(&mut panel, "the eighties");
        panel.key(EditKey::Tab, false);
        assert_eq!(panel.key(EditKey::Enter, false), Outcome::Nothing);
        assert!(matches!(&panel.status, Some(Status::Error(e)) if e.contains("Year")));
        assert_eq!(panel.editor.as_ref().unwrap().focus, year);
        // Typing again clears the complaint, and the selection is replaced.
        type_text(&mut panel, "1998");
        assert_eq!(panel.status, None);
        assert!(matches!(panel.key(EditKey::Enter, false), Outcome::Save(f) if f.year == "1998"));
    }

    #[test]
    fn tab_moves_through_the_fields_selecting_each_and_wraps_around() {
        let mut panel = editable();
        panel.key(EditKey::Tab, false);
        let editor = panel.editor.as_ref().unwrap();
        assert_eq!(editor.focus, 1);
        assert_eq!(editor.edit.selected(editor.text()), "Massive Attack");
        panel.key(EditKey::Tab, true);
        panel.key(EditKey::Tab, true);
        assert_eq!(
            panel.editor.as_ref().unwrap().focus,
            TagFields::LABELS.len() - 1
        );
    }

    #[test]
    fn clicking_in_a_field_puts_the_caret_where_the_click_was() {
        let mut panel = editable();
        let artist = panel.field_box(1).unwrap();
        let bounds = TextFont::embedded().boundaries("Massive Attack", TEXT_PX);
        // Just past the boundary after "Massive".
        let x = VALUE_X as f32 + bounds[7] + 0.3;
        panel.press(x, (artist.y + 5) as f32);
        panel.release(x, (artist.y + 5) as f32);
        type_text(&mut panel, "!");
        assert_eq!(
            panel.editor.as_ref().unwrap().fields.artist,
            "Massive! Attack"
        );
    }

    #[test]
    fn dragging_across_a_field_selects_text() {
        let mut panel = editable();
        let b = panel.field_box(0).unwrap();
        let y = (b.y + 5) as f32;
        let bounds = TextFont::embedded().boundaries("Teardrop", TEXT_PX);
        panel.press(VALUE_X as f32, y);
        panel.pointer_moved(VALUE_X as f32 + bounds[4], y);
        panel.release(VALUE_X as f32 + bounds[4], y);
        let editor = panel.editor.as_ref().unwrap();
        assert_eq!(editor.edit.selected(editor.text()), "Tear");
    }

    #[test]
    fn the_pointer_is_over_a_field_only_inside_its_box() {
        let mut panel = editable();
        let b = panel.field_box(2).unwrap();
        assert!(panel.pointer_moved((b.x + 3) as f32, (b.y + 3) as f32));
        assert!(
            !panel.pointer_moved(2.0, (b.y + 3) as f32),
            "over the label"
        );
    }

    #[test]
    fn save_is_only_clickable_once_something_changed() {
        let mut panel = editable();
        let (_, save) = panel.buttons()[0];
        let (x, y) = ((save.x + 5) as f32, (save.y + 5) as f32);
        panel.press(x, y);
        assert_eq!(panel.release(x, y), Outcome::Nothing, "nothing to save yet");
        type_text(&mut panel, "!");
        panel.press(x, y);
        assert!(matches!(panel.release(x, y), Outcome::Save(_)));
    }

    #[test]
    fn cancel_and_close_close() {
        let mut panel = editable();
        let (button, cancel) = panel.buttons()[1];
        assert_eq!(button, Button::Cancel);
        let (x, y) = ((cancel.x + 5) as f32, (cancel.y + 5) as f32);
        panel.press(x, y);
        assert_eq!(panel.release(x, y), Outcome::Close);

        let mut panel = build(Path::new("a.ult"), &FileDetails::default(), None);
        let (button, close) = panel.buttons()[0];
        assert_eq!(button, Button::Close);
        panel.press((close.x + 5) as f32, (close.y + 5) as f32);
        assert_eq!(
            panel.release((close.x + 5) as f32, (close.y + 5) as f32),
            Outcome::Close
        );
    }

    #[test]
    fn a_click_that_slides_off_a_button_does_nothing() {
        let mut panel = editable();
        let (_, cancel) = panel.buttons()[1];
        panel.press((cancel.x + 5) as f32, (cancel.y + 5) as f32);
        assert_eq!(panel.release(1.0, 1.0), Outcome::Nothing);
    }

    #[test]
    fn copy_cut_and_paste_go_through_the_clipboard() {
        let mut panel = editable();
        panel.key(EditKey::SelectAll, false);
        assert_eq!(
            panel.key(EditKey::Copy, false),
            Outcome::Copy("Teardrop".into())
        );
        assert_eq!(
            panel.key(EditKey::Cut, false),
            Outcome::Copy("Teardrop".into())
        );
        assert_eq!(title(&panel), "");
        panel.key(EditKey::Paste("Angel\r\nMezzanine".into()), false);
        assert_eq!(title(&panel), "Angel  Mezzanine", "a field is one line");
        assert_eq!(
            panel.key(EditKey::Copy, false),
            Outcome::Nothing,
            "nothing selected"
        );
    }

    #[test]
    fn a_failed_save_can_be_reported_in_the_footer() {
        let mut panel = editable();
        panel.set_error("Access is denied".into());
        assert_eq!(panel.status, Some(Status::Error("Access is denied".into())));
    }

    #[test]
    fn a_read_only_panel_closes_on_enter_or_escape_and_ignores_typing() {
        let mut panel = build(Path::new("a.ult"), &FileDetails::default(), None);
        assert_eq!(
            panel.key(EditKey::Text("x".into()), false),
            Outcome::Nothing
        );
        assert_eq!(panel.key(EditKey::Enter, false), Outcome::Close);
        assert_eq!(panel.key(EditKey::Escape, false), Outcome::Close);
    }

    // ----------------------------------------------------- the line editor

    #[test]
    fn backspace_and_delete_stop_at_the_ends() {
        let mut text = String::from("ab");
        let mut edit = LineEdit::default();
        edit.backspace(&mut text);
        assert_eq!(text, "ab");
        edit.delete(&mut text);
        assert_eq!(text, "b");
        edit = LineEdit::at_end(&text);
        edit.delete(&mut text);
        assert_eq!(text, "b");
        edit.backspace(&mut text);
        assert_eq!(text, "");
    }

    #[test]
    fn accented_letters_are_one_character_each() {
        let mut text = String::from("Caf\u{e9}");
        let mut edit = LineEdit::at_end(&text);
        edit.backspace(&mut text);
        assert_eq!(text, "Caf");
        edit.insert(&mut text, "\u{e9} Tacvba");
        assert_eq!(text, "Caf\u{e9} Tacvba");
        edit.move_to(4, false);
        edit.move_to(3, true);
        assert_eq!(edit.selected(&text), "\u{e9}");
    }

    #[test]
    fn shift_extends_and_a_plain_arrow_collapses_the_selection() {
        let text = String::from("Teardrop");
        let mut edit = LineEdit::default();
        edit.right(&text, true);
        edit.right(&text, true);
        assert_eq!(edit.selected(&text), "Te");
        edit.left(false);
        assert_eq!(edit, LineEdit::default(), "collapses to the start");
        edit.move_to(8, false);
        edit.left(true);
        assert_eq!(edit.selected(&text), "p");
        edit.right(&text, false);
        assert_eq!(edit.caret, 8, "collapses to the end");
    }

    #[test]
    fn word_jumps_land_on_word_starts() {
        let text = "Massive Attack  Mezzanine";
        let mut edit = LineEdit::default();
        edit.word_right(text, false);
        assert_eq!(edit.caret, 8);
        edit.word_right(text, false);
        assert_eq!(edit.caret, 16);
        edit.word_left(text, false);
        assert_eq!(edit.caret, 8);
        edit.word_left(text, true);
        assert_eq!(edit.selected(text), "Massive ");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut text = String::from("Teardrop");
        let mut edit = LineEdit::all(&text);
        edit.insert(&mut text, "Angel");
        assert_eq!(text, "Angel");
        assert_eq!(edit, LineEdit::at_end(&text));
    }

    #[test]
    fn a_long_title_scrolls_to_keep_the_caret_in_view() {
        let long = "An extremely long title that will never fit in the box as it is".to_string();
        let mut editor = Editor::new(TagFields {
            title: long.clone(),
            ..TagFields::default()
        });
        assert!(editor.scroll > 0.0, "the caret at the end is out of view");
        editor.edit.move_to(0, false);
        editor.fit_scroll();
        assert_eq!(editor.scroll, 0.0);
    }

    // ------------------------------------------------------------- drawing

    fn base_skin() -> Skin {
        Skin::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/base-2.91.wsz"))
            .expect("the base skin should load")
    }

    #[test]
    fn the_text_is_drawn_inside_its_box_at_full_resolution() {
        let skin = base_skin();
        let panel = editable();
        let scale = 2;
        let (w, h) = panel.size();
        let mut canvas = Canvas::new(w, h);
        panel.draw(&mut canvas, &skin);
        let (sw, sh) = (w * scale, h * scale);
        let mut pixels = vec![0u32; (sw * sh) as usize];
        canvas.scale_into(&mut pixels, scale);
        let editor = panel.editor.as_ref().unwrap();
        let mut surface = Surface {
            pixels: &mut pixels,
            width: sw,
            height: sh,
        };
        panel.draw_text(&mut surface, scale, &skin, editor.blink_from);

        let ink = skin.playlist.current.argb();
        let title = scaled(panel.field_box(0).unwrap(), scale as f32);
        let inked = |r: PxRect| {
            (r.y0..r.y1)
                .flat_map(|y| (r.x0..r.x1).map(move |x| (x, y)))
                .filter(|&(x, y)| pixels[(y as u32 * sw + x as u32) as usize] == ink)
                .count()
        };
        assert!(inked(title) > 20, "the title's text or caret is missing");
        let empty = scaled(panel.field_box(9).unwrap(), scale as f32);
        assert_eq!(inked(empty), 0, "the empty comment box drew something");
    }

    #[test]
    fn the_caret_blinks() {
        let panel = editable();
        let editor = panel.editor.as_ref().unwrap();
        assert!(editor.caret_visible(editor.blink_from));
        assert!(!editor.caret_visible(editor.blink_from + BLINK));
        assert!(editor.caret_visible(editor.blink_from + BLINK * 2));
    }

    #[test]
    fn the_chrome_draws_labels_and_edit_boxes() {
        let skin = base_skin();
        let panel = editable();
        let (w, h) = panel.size();
        let mut canvas = Canvas::new(w, h);
        panel.draw(&mut canvas, &skin);
        let b = panel.field_box(3).unwrap();
        // The box is filled with the playlist background and edged.
        assert_eq!(
            canvas.pixel((b.x + 3) as u32, (b.y + 3) as u32),
            skin.playlist.normal_bg.argb()
        );
        assert_eq!(canvas.pixel(b.x as u32, b.y as u32), BOX_EDGE);
        let label_ink = skin.playlist.normal.argb();
        let labels = (b.y..b.y + b.h as i32)
            .flat_map(|y| (PAD..VALUE_X).map(move |x| (x, y)))
            .filter(|&(x, y)| canvas.pixel(x as u32, y as u32) == label_ink)
            .count();
        assert!(labels > 0, "the label is missing");
    }

    // ------------------------------------------------------------ wrapping

    #[test]
    fn short_text_is_one_line() {
        let font = TextFont::embedded();
        assert_eq!(wrap(font, "Teardrop", TEXT_PX, value_w()), vec!["Teardrop"]);
        assert_eq!(wrap(font, "", TEXT_PX, value_w()), vec![""]);
    }

    #[test]
    fn a_long_path_wraps_between_folders() {
        let font = TextFont::embedded();
        let path = r"Y:\Backups\Finchy\Misc Music\MODS\Some Long Folder Name\DARKFORC.ULT";
        let lines = wrap(font, path, TEXT_PX, value_w());
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(
                font.width(line, TEXT_PX) <= value_w(),
                "{line:?} is too wide"
            );
        }
        assert!(lines[0].ends_with('\\'), "broke inside a name: {lines:?}");
        assert_eq!(lines.concat(), path, "wrapping lost characters");
    }

    #[test]
    fn prose_wraps_between_words() {
        let font = TextFont::embedded();
        // Two lines' worth, so the three-line limit does not cut it short.
        let text = "the quick brown fox jumps over";
        let width = font.width("the quick brown fox", TEXT_PX);
        let lines = wrap(font, text, TEXT_PX, width);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines.join(" "), text, "a word was split");
    }

    #[test]
    fn overlong_text_is_cut_with_an_ellipsis() {
        let font = TextFont::embedded();
        let lines = wrap(font, &"x".repeat(500), TEXT_PX, value_w());
        assert_eq!(lines.len(), MAX_LINES);
        let last = lines.last().unwrap();
        assert!(last.ends_with('\u{2026}'));
        assert!(font.width(last, TEXT_PX) <= value_w());
    }

    #[test]
    fn line_breaks_in_a_comment_become_spaces() {
        let font = TextFont::embedded();
        assert_eq!(
            wrap(font, "one\r\ntwo", TEXT_PX, value_w()),
            vec!["one  two"]
        );
    }

    // ---------------------------------------------------------- formatting

    #[test]
    fn sizes_read_the_way_a_file_manager_shows_them() {
        assert_eq!(format_size(512), "512 bytes");
        assert_eq!(format_size(12_595), "12.3 KB (12,595 bytes)");
        assert_eq!(format_size(4_412_345), "4.2 MB (4,412,345 bytes)");
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_000), "1,000");
        assert_eq!(group_digits(1_234_567), "1,234,567");
    }

    #[test]
    fn channel_counts_have_names() {
        assert_eq!(describe_channels(1), "Mono");
        assert_eq!(describe_channels(2), "Stereo");
        assert_eq!(describe_channels(6), "6 channels");
    }
}
