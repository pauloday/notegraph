//! What is drawn over (or instead of) the editors: the right-click menu,
//! the searchable picker, the settings editor and the status message.

use std::path::{Path, PathBuf};

use notegraph_core::fuzzy;
use notegraph_core::settings::{Kind, Line, SettingLine};
use notegraph_core::{
    Color, Cursor, EditCommand, Motion, SettingsText, TextBuffer, Theme, Viewport,
};

use crate::canvas::{Canvas, Rgb};
use crate::view::{draw_chars, truncate, Fonts, Metrics, Rect, PADDING};

// Logical pixels.
const MENU_MIN_WIDTH: f32 = 200.0;
const MENU_PAD_X: f32 = 12.0;
const MENU_PAD_Y: f32 = 4.0;
const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
const PICKER_WIDTH: f32 = 520.0;
const PICKER_TOP: f32 = 48.0;
const PICKER_PAD: f32 = 10.0;
const SCROLLBAR_WIDTH: f32 = 4.0;
const STATUS_PAD: f32 = 8.0;
/// Rows of the picker list shown at once.
const PICKER_ROWS: usize = 8;
/// Width of a color swatch, in columns.
const SWATCH_COLUMNS: usize = 4;

/// What a menu item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Cut,
    Copy,
    Paste,
    AddSubject,
    Open,
    Settings,
    /// Delete the page the menu was opened on, after confirmation.
    DeleteNote,
    /// Open the page for this subject (creating it if needed).
    OpenSubject(String),
}

/// "Delete “title”…", naming the note it deletes.
fn delete_item(title: Option<&str>) -> Entry {
    const MAX_TITLE: usize = 24;
    let label = match title.map(str::trim) {
        Some("") => "Delete untitled note…".to_owned(),
        Some(title) => format!("Delete \u{201c}{}\u{201d}…", truncate(title, MAX_TITLE)),
        None => "Delete note…".to_owned(),
    };
    Entry::Item {
        label,
        hint: "",
        action: MenuAction::DeleteNote,
        enabled: title.is_some(),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Item {
        label: String,
        hint: &'static str,
        action: MenuAction,
        enabled: bool,
    },
    Separator,
    Heading(String),
}

/// What the menu offers, from where it was opened.
#[derive(Debug, Clone, Default)]
pub struct MenuSpec {
    /// Whether there is selected text to copy or cut.
    pub can_copy: bool,
    /// Whether there is a page to paste into.
    pub can_paste: bool,
    /// The title of the page the menu was opened on, offered for
    /// deletion; `None` if there is no such page.
    pub delete: Option<String>,
    /// Subjects of the page the menu was opened on.
    pub subjects: Vec<String>,
}

/// The right-click menu: application commands and the page's subjects.
#[derive(Debug, Clone)]
pub struct Menu {
    entries: Vec<Entry>,
    rect: Rect,
    hover: Option<usize>,
}

impl Menu {
    /// A menu with its top-left corner at the pointer (`x`, `y`), moved
    /// as needed to fit in a `width`×`height` window.
    pub fn new(spec: &MenuSpec, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> Self {
        let item = |label: &str, hint, action, enabled| Entry::Item {
            label: label.to_owned(),
            hint,
            action,
            enabled,
        };
        let mut entries = vec![
            item("Cut", "Ctrl+X", MenuAction::Cut, spec.can_copy),
            item("Copy", "Ctrl+C", MenuAction::Copy, spec.can_copy),
            item("Paste", "Ctrl+V", MenuAction::Paste, spec.can_paste),
            Entry::Separator,
            item("Add subject…", "", MenuAction::AddSubject, spec.can_paste),
            delete_item(spec.delete.as_deref()),
            Entry::Separator,
            item("Open…", "", MenuAction::Open, true),
            item("Settings", "", MenuAction::Settings, true),
        ];
        if !spec.subjects.is_empty() {
            entries.push(Entry::Separator);
            entries.push(Entry::Heading("Subjects".into()));
            for subject in &spec.subjects {
                entries.push(item(
                    subject,
                    "",
                    MenuAction::OpenSubject(subject.clone()),
                    true,
                ));
            }
        }

        let widest = entries
            .iter()
            .map(|e| match e {
                Entry::Item { label, hint, .. } => {
                    let gap = if hint.is_empty() { 0 } else { 4 };
                    label.chars().count() + gap + hint.chars().count()
                }
                Entry::Heading(text) => text.chars().count(),
                Entry::Separator => 0,
            })
            .max()
            .unwrap_or(0);
        let w = (widest as f32 * m.advance() + 2.0 * m.px(MENU_PAD_X)).max(m.px(MENU_MIN_WIDTH));
        let w = w.min(width);
        let h: f32 =
            entries.iter().map(|e| entry_height(e, m)).sum::<f32>() + 2.0 * m.px(MENU_PAD_Y);
        let rect = Rect {
            x: x.min(width - w).max(0.0),
            y: y.min(height - h).max(0.0),
            w,
            h,
        };
        Self {
            entries,
            rect,
            hover: None,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y)
    }

    /// The enabled item at (`x`, `y`), if any.
    pub fn item_at(&self, x: f32, y: f32, m: &Metrics) -> Option<usize> {
        if !self.contains(x, y) {
            return None;
        }
        let mut top = self.rect.y + m.px(MENU_PAD_Y);
        for (i, entry) in self.entries.iter().enumerate() {
            let bottom = top + entry_height(entry, m);
            if y >= top && y < bottom {
                return matches!(entry, Entry::Item { enabled: true, .. }).then_some(i);
            }
            top = bottom;
        }
        None
    }

    /// Highlights item `hover`. Returns whether that changed anything.
    pub fn set_hover(&mut self, hover: Option<usize>) -> bool {
        let changed = self.hover != hover;
        self.hover = hover;
        changed
    }

    pub fn action(&self, item: usize) -> Option<MenuAction> {
        match self.entries.get(item)? {
            Entry::Item {
                action,
                enabled: true,
                ..
            } => Some(action.clone()),
            _ => None,
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, m: &Metrics, theme: &Theme) {
        let r = self.rect;
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_rect(x, y, w, h, theme.line.0);
        canvas.set_clip(x, y, w, h);
        let pad_x = m.px(MENU_PAD_X);
        let pad_y = m.px(MENU_PAD_Y);
        let max_chars = ((r.w - 2.0 * pad_x) / m.advance()).max(1.0) as usize;
        let mut top = r.y + pad_y;
        for (i, entry) in self.entries.iter().enumerate() {
            let height = entry_height(entry, m);
            let text_top = top + pad_y;
            match entry {
                Entry::Separator => {
                    let mid = (top + height / 2.0) as i32;
                    canvas.fill_rect(x + 1, mid, w - 2, 1, theme.line.0);
                }
                Entry::Heading(text) => {
                    let text = truncate(text, max_chars);
                    let color = theme.dim.0;
                    draw_chars(
                        canvas,
                        &mut fonts.regular,
                        m,
                        &text,
                        r.x + pad_x,
                        text_top,
                        color,
                    );
                }
                Entry::Item {
                    label,
                    hint,
                    enabled,
                    ..
                } => {
                    if self.hover == Some(i) {
                        canvas.fill_rect(
                            x + 1,
                            top as i32,
                            w - 2,
                            height as i32,
                            theme.highlight.0,
                        );
                    }
                    let color = if *enabled { theme.text.0 } else { theme.dim.0 };
                    let label = truncate(label, max_chars);
                    draw_chars(
                        canvas,
                        &mut fonts.regular,
                        m,
                        &label,
                        r.x + pad_x,
                        text_top,
                        color,
                    );
                    if !hint.is_empty() {
                        let hint_x = r.x + r.w - pad_x - hint.chars().count() as f32 * m.advance();
                        let color = theme.dim.0;
                        draw_chars(canvas, &mut fonts.regular, m, hint, hint_x, text_top, color);
                    }
                }
            }
            top += height;
        }
        canvas.reset_clip();
    }
}

fn entry_height(entry: &Entry, m: &Metrics) -> f32 {
    match entry {
        Entry::Separator => m.px(MENU_SEPARATOR_HEIGHT),
        _ => m.line_height() + 2.0 * m.px(MENU_PAD_Y),
    }
}

/// One choice in a [`Picker`]: what is shown and what choosing it gives.
#[derive(Debug, Clone, PartialEq)]
pub struct PickItem {
    pub label: String,
    pub value: String,
}

impl PickItem {
    /// An item whose value is its label.
    pub fn plain(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            value: label.clone(),
            label,
        }
    }
}

/// A one-line search field over a scrollable list, drawn at the top of
/// the window. Typing filters the list fuzzily, Up/Down select, Tab fills
/// in the top (or selected) suggestion, Enter chooses.
#[derive(Debug, Clone)]
pub struct Picker {
    label: &'static str,
    input: TextBuffer,
    items: Vec<PickItem>,
    /// Indices into `items` that match the input, best first.
    matches: Vec<usize>,
    /// Selected position in `matches`.
    selected: Option<usize>,
    hover: Option<usize>,
    /// First position of `matches` shown.
    scroll: usize,
    /// Whether Enter may choose text that is not in the list.
    free_text: bool,
    /// Shown instead of the list when nothing matches.
    no_match: &'static str,
}

impl Picker {
    pub fn new(
        label: &'static str,
        items: Vec<PickItem>,
        free_text: bool,
        no_match: &'static str,
    ) -> Self {
        let mut picker = Self {
            label,
            input: TextBuffer::new(),
            items,
            matches: Vec::new(),
            selected: None,
            hover: None,
            scroll: 0,
            free_text,
            no_match,
        };
        picker.refilter();
        picker
    }

    pub fn text(&self) -> &str {
        self.input.line(0)
    }

    /// The matching items, best first.
    #[cfg(test)]
    pub fn matches(&self) -> impl Iterator<Item = &PickItem> {
        self.matches.iter().map(|&i| &self.items[i])
    }

    fn refilter(&mut self) {
        let labels: Vec<&str> = self.items.iter().map(|i| i.label.as_str()).collect();
        self.matches = fuzzy::rank(self.text(), &labels);
        self.scroll = 0;
        self.hover = None;
        // Free text is chosen as typed unless a suggestion is picked.
        self.selected = (!self.free_text && !self.matches.is_empty()).then_some(0);
    }

    /// Applies an editing command to the field; Up and Down move the
    /// selection instead, and Enter is the caller's "choose".
    pub fn apply(&mut self, command: EditCommand) {
        match command {
            EditCommand::Move(Motion::Up) => self.move_selection(-1),
            EditCommand::Move(Motion::Down) => self.move_selection(1),
            EditCommand::Newline => {}
            command => {
                let before = self.text().to_owned();
                self.input.apply(command);
                if self.text() != before {
                    self.refilter();
                }
            }
        }
    }

    /// Inserts the first line of `text` (a one-line field keeps only the
    /// first line of a multi-line paste).
    pub fn insert(&mut self, text: &str) {
        self.input.insert(text.lines().next().unwrap_or(""));
        self.refilter();
    }

    fn move_selection(&mut self, delta: i32) {
        if self.matches.is_empty() {
            return;
        }
        let last = self.matches.len() - 1;
        self.selected = match (self.selected, delta < 0) {
            (None, false) => Some(0),
            (None, true) => None,
            (Some(0), true) if self.free_text => None,
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) => Some((i + 1).min(last)),
        };
        if let Some(i) = self.selected {
            if i < self.scroll {
                self.scroll = i;
            } else if i >= self.scroll + PICKER_ROWS {
                self.scroll = i + 1 - PICKER_ROWS;
            }
        }
    }

    /// Tab: replaces the input with the selected suggestion, or the top
    /// one if none is selected.
    pub fn complete(&mut self) {
        let Some(&item) = self.matches.get(self.selected.unwrap_or(0)) else {
            return;
        };
        let label = self.items[item].label.clone();
        self.input = TextBuffer::from_text(&label);
        self.input.apply(EditCommand::Move(Motion::LineEnd));
        self.refilter();
    }

    /// What Enter chooses: the selected item, or for free text the typed
    /// text (as the list spells it if it is in the list).
    pub fn choice(&self) -> Option<String> {
        if let Some(&item) = self.selected.and_then(|i| self.matches.get(i)) {
            return Some(self.items[item].value.clone());
        }
        let typed = self.text().trim();
        if !self.free_text || typed.is_empty() {
            return None;
        }
        let known = self
            .items
            .iter()
            .find(|item| item.label.eq_ignore_ascii_case(typed));
        Some(known.map_or_else(|| typed.to_owned(), |item| item.value.clone()))
    }

    /// The value of the list entry at `index` (a position in the list).
    pub fn value_at(&self, index: usize) -> Option<String> {
        self.matches
            .get(index)
            .map(|&item| self.items[item].value.clone())
    }

    /// Scrolls the list by `rows`.
    pub fn scroll_by(&mut self, rows: i32) {
        let max = self.matches.len().saturating_sub(PICKER_ROWS);
        self.scroll = (self.scroll as i64 + i64::from(rows)).clamp(0, max as i64) as usize;
    }

    /// Highlights list entry `hover`. Returns whether that changed anything.
    pub fn set_hover(&mut self, hover: Option<usize>) -> bool {
        let changed = self.hover != hover;
        self.hover = hover;
        changed
    }

    fn row_height(m: &Metrics) -> f32 {
        m.line_height() + 2.0 * m.px(MENU_PAD_Y)
    }

    /// The input field and the list below it.
    fn rects(&self, width: f32, height: f32, m: &Metrics) -> (Rect, Rect) {
        let margin = m.px(PADDING);
        let w = m.px(PICKER_WIDTH).min(width - 2.0 * margin).max(1.0);
        let field = Rect {
            x: ((width - w) / 2.0).floor(),
            y: m.px(PICKER_TOP),
            w,
            h: m.line_height() + 2.0 * m.px(PICKER_PAD),
        };
        let rows = self.matches.len().clamp(1, PICKER_ROWS);
        let list_top = field.y + field.h - 1.0;
        let list_h = (rows as f32 * Self::row_height(m) + 2.0 * m.px(MENU_PAD_Y))
            .min(height - list_top - margin)
            .max(0.0);
        let list = Rect {
            y: list_top,
            h: list_h,
            ..field
        };
        (field, list)
    }

    pub fn contains(&self, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> bool {
        let (field, list) = self.rects(width, height, m);
        field.contains(x, y) || list.contains(x, y)
    }

    /// The list position at (`x`, `y`), if it is over an entry.
    pub fn item_at(&self, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> Option<usize> {
        let (_, list) = self.rects(width, height, m);
        if !list.contains(x, y) {
            return None;
        }
        let offset = y - list.y - m.px(MENU_PAD_Y);
        if offset < 0.0 {
            return None;
        }
        let index = self.scroll + (offset / Self::row_height(m)) as usize;
        (index < self.matches.len() && index < self.scroll + PICKER_ROWS).then_some(index)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        width: f32,
        height: f32,
        cursor: bool,
    ) {
        let (field, list) = self.rects(width, height, m);
        // The list first, so the field's border is drawn over its top.
        let (x, y, w, h) = (list.x as i32, list.y as i32, list.w as i32, list.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_rect(x, y, w, h, theme.line.0);
        canvas.set_clip(x + 1, y + 1, w - 2, h - 2);
        let pad = m.px(PICKER_PAD);
        let row_h = Self::row_height(m);
        let max_chars = ((list.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        let list_top = list.y + m.px(MENU_PAD_Y);
        if self.matches.is_empty() {
            let typed = self.text().trim();
            let message = if self.free_text && !typed.is_empty() {
                format!("Enter adds \u{201c}{typed}\u{201d}")
            } else {
                self.no_match.to_owned()
            };
            let message = truncate(&message, max_chars);
            let top = list_top + m.px(MENU_PAD_Y);
            let color = theme.dim.0;
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &message,
                list.x + pad,
                top,
                color,
            );
        }
        let shown = self.matches.iter().enumerate().skip(self.scroll);
        for (row, (index, &item)) in shown.take(PICKER_ROWS).enumerate() {
            let top = list_top + row as f32 * row_h;
            if self.selected == Some(index) || self.hover == Some(index) {
                canvas.fill_rect(x + 1, top as i32, w - 2, row_h as i32, theme.highlight.0);
            }
            let label = truncate(&self.items[item].label, max_chars);
            let text_top = top + m.px(MENU_PAD_Y);
            let color = theme.text.0;
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &label,
                list.x + pad,
                text_top,
                color,
            );
        }
        if self.matches.len() > PICKER_ROWS {
            let track = PICKER_ROWS as f32 * row_h;
            let thumb_h = (track * PICKER_ROWS as f32 / self.matches.len() as f32).max(m.px(8.0));
            let max_scroll = (self.matches.len() - PICKER_ROWS) as f32;
            let thumb_y = list_top + (track - thumb_h) * self.scroll as f32 / max_scroll;
            let bar_w = m.px(SCROLLBAR_WIDTH).max(1.0);
            let bar_x = list.x + list.w - bar_w - m.px(3.0);
            let color = theme.line.0;
            canvas.fill_rect(
                bar_x as i32,
                thumb_y as i32,
                bar_w as i32,
                thumb_h as i32,
                color,
            );
        }
        canvas.reset_clip();

        let (x, y, w, h) = (
            field.x as i32,
            field.y as i32,
            field.w as i32,
            field.h as i32,
        );
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_rect(x, y, w, h, theme.line.0);
        canvas.set_clip(x, y, w, h);
        let text_top = field.y + pad;
        let color = theme.dim.0;
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            self.label,
            field.x + pad,
            text_top,
            color,
        );
        let text_x = field.x + pad + (self.label.chars().count() + 1) as f32 * m.advance();
        let color = theme.text.0;
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            self.text(),
            text_x,
            text_top,
            color,
        );
        if cursor {
            let cx = text_x + self.input.cursor().col as f32 * m.advance();
            let cw = m.px(2.0).max(1.0) as i32;
            let (cy, ch) = (text_top as i32, m.line_height() as i32);
            canvas.fill_rect(cx as i32, cy, cw, ch, theme.text.0);
        }
        canvas.reset_clip();
    }
}

/// What a click in the settings editor hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsClick {
    /// The text: the cursor moved there.
    Text,
    /// The button that picks a font.
    FontButton,
}

/// The settings file in a full-window editor: setting names are dimmed
/// and cannot be deleted, colors show a swatch, and the font setting has a
/// button that opens a font picker.
#[derive(Debug, Clone)]
pub struct SettingsEditor {
    path: PathBuf,
    text: SettingsText,
    viewport: Viewport,
    /// The font picker, while open.
    pub picker: Option<Picker>,
}

impl SettingsEditor {
    pub fn new(path: PathBuf, text: &str) -> Self {
        Self {
            path,
            text: SettingsText::new(text),
            viewport: Viewport::default(),
            picker: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn text(&self) -> String {
        self.text.text()
    }

    pub fn apply(&mut self, command: EditCommand) {
        self.text.apply(command);
    }

    pub fn insert(&mut self, text: &str) {
        self.text.insert(text);
    }

    /// The selected text, empty if nothing is selected.
    pub fn selected_text(&self) -> String {
        self.text.buffer().selected_text().unwrap_or_default()
    }

    /// Sets the value of setting `name`, as if typed.
    pub fn set_value(&mut self, name: &str, value: &str) {
        self.text.set_value(name, value);
    }

    /// Top of the first text row and the left edge of the text.
    fn origin(m: &Metrics) -> (f32, f32) {
        let pad = m.px(PADDING);
        (pad + m.line_height() + m.px(12.0), pad + m.px(8.0))
    }

    /// Where line `line` of the file is drawn, if it is on screen.
    fn row_top(&self, line: usize, m: &Metrics) -> Option<f32> {
        let (top, _) = Self::origin(m);
        let row = line.checked_sub(self.viewport.top)?;
        Some(top + row as f32 * m.line_height())
    }

    /// Text shown in place of an empty font value.
    fn font_placeholder(system_font: &str) -> String {
        format!("system ({system_font})")
    }

    /// The font button: square, after the font line's text.
    fn font_button(&self, m: &Metrics, system_font: &str) -> Option<Rect> {
        let lines = self.text.lines();
        let (line, setting) = lines.iter().enumerate().find_map(|(i, l)| match l {
            Line::Setting(s) if s.kind == Kind::Font => Some((i, *s)),
            _ => None,
        })?;
        let top = self.row_top(line, m)?;
        let (_, left) = Self::origin(m);
        let mut columns = self.text.buffer().line_len(line);
        if setting.value.is_empty() {
            columns = setting.value_start + Self::font_placeholder(system_font).chars().count();
        }
        let size = m.line_height();
        Some(Rect {
            x: left + (columns + 2) as f32 * m.advance(),
            y: top,
            w: size,
            h: size,
        })
    }

    /// Handles a click at (`x`, `y`): presses the font button or moves the
    /// cursor.
    pub fn click(&mut self, x: f32, y: f32, m: &Metrics, system_font: &str) -> SettingsClick {
        if self.over_button(x, y, m, system_font) {
            return SettingsClick::FontButton;
        }
        let (top, left) = Self::origin(m);
        let row = ((y - top) / m.line_height()).floor().max(0.0) as usize;
        let col = ((x - left) / m.advance()).round().max(0.0) as usize;
        self.text.set_cursor(Cursor {
            line: self.viewport.top + row,
            col,
        });
        SettingsClick::Text
    }

    /// Whether (`x`, `y`) is over the font button.
    pub fn over_button(&self, x: f32, y: f32, m: &Metrics, system_font: &str) -> bool {
        self.font_button(m, system_font)
            .is_some_and(|r| r.contains(x, y))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        height: f32,
        cursor_visible: bool,
        system_font: &str,
    ) {
        canvas.clear(theme.background.0);
        let pad = m.px(PADDING);
        let (top, left) = Self::origin(m);
        let header = format!("Settings · {} · Esc to close", self.path.display());
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            &header,
            pad,
            pad,
            theme.dim.0,
        );
        let rule_y = (pad + m.line_height() + m.px(6.0)) as i32;
        canvas.fill_rect(0, rule_y, i32::MAX / 2, 1, theme.line.0);

        let rows = ((height - top - pad) / m.line_height()).max(1.0) as usize;
        self.viewport
            .scroll_to(self.text.buffer().cursor().line, rows);
        let lines = self.text.lines();
        // Color swatches line up two columns past the longest color line.
        let swatch_column = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(l, Line::Setting(s) if s.kind == Kind::Color))
            .map(|(i, _)| self.text.buffer().line_len(i))
            .max()
            .unwrap_or(0)
            + 2;
        let selection = self.text.buffer().selection();
        let shown = self.text.buffer().lines().iter().zip(&lines).enumerate();
        for (line, (content, kind)) in shown.skip(self.viewport.top).take(rows + 1) {
            let Some(row_top) = self.row_top(line, m) else {
                continue;
            };
            if let Some((start, end)) = selection.filter(|(s, e)| (s.line..=e.line).contains(&line))
            {
                let from = if line == start.line { start.col } else { 0 };
                // A selected line break shows as one extra column.
                let len = content.chars().count();
                let to = if line == end.line { end.col } else { len + 1 };
                if to > from {
                    let x = left + from as f32 * m.advance();
                    let w = ((to - from) as f32 * m.advance()).ceil() as i32;
                    let h = m.line_height() as i32;
                    canvas.fill_rect(x as i32, row_top as i32, w, h, theme.selection.0);
                }
            }
            match kind {
                Line::Comment => {
                    let color = theme.faint.0;
                    draw_chars(canvas, &mut fonts.regular, m, content, left, row_top, color);
                }
                Line::Other => {
                    let color = theme.text.0;
                    draw_chars(canvas, &mut fonts.regular, m, content, left, row_top, color);
                }
                Line::Setting(setting) => {
                    draw_setting(canvas, fonts, m, theme, content, setting, (left, row_top));
                    match setting.kind {
                        Kind::Color => {
                            let x = left + swatch_column as f32 * m.advance();
                            let color = Color::parse(setting.value);
                            draw_swatch(canvas, m, theme, color, (x, row_top));
                        }
                        Kind::Font if setting.value.is_empty() => {
                            let x = left + setting.value_start as f32 * m.advance();
                            let text = Self::font_placeholder(system_font);
                            let color = theme.faint.0;
                            draw_chars(canvas, &mut fonts.regular, m, &text, x, row_top, color);
                        }
                        Kind::Font | Kind::Number => {}
                    }
                }
            }
        }
        if let Some(button) = self.font_button(m, system_font) {
            draw_font_button(canvas, m, theme, button);
        }
        if cursor_visible && self.picker.is_none() {
            let cursor = self.text.buffer().cursor();
            if let Some(y) = self.row_top(cursor.line, m) {
                let x = left + cursor.col as f32 * m.advance();
                let w = m.px(2.0).max(1.0) as i32;
                let h = m.line_height() as i32;
                canvas.fill_rect(x as i32, y as i32, w, h, theme.text.0);
            }
        }
    }
}

/// A setting line: the protected `name = ` dimmed, the value in full text
/// color.
fn draw_setting(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    content: &str,
    setting: &SettingLine,
    (left, top): (f32, f32),
) {
    let name: String = content.chars().take(setting.value_start).collect();
    let value: String = content.chars().skip(setting.value_start).collect();
    let font = &mut fonts.regular;
    draw_chars(canvas, font, m, &name, left, top, theme.dim.0);
    let value_x = left + setting.value_start as f32 * m.advance();
    draw_chars(canvas, font, m, &value, value_x, top, theme.text.0);
}

/// A bordered box filled with `color`, or crossed out if the value is
/// not a valid color.
fn draw_swatch(
    canvas: &mut Canvas,
    m: &Metrics,
    theme: &Theme,
    color: Option<Color>,
    (x, top): (f32, f32),
) {
    let inset = m.px(2.0);
    let (x, y) = (x as i32, (top + inset) as i32);
    let w = (SWATCH_COLUMNS as f32 * m.advance()) as i32;
    let h = (m.line_height() - 2.0 * inset).max(1.0) as i32;
    match color {
        Some(color) => canvas.fill_rect(x, y, w, h, color.0),
        None => {
            canvas.fill_rect(x, y, w, h, theme.background.0);
            draw_line(canvas, x, y + h - 1, x + w - 1, y, theme.dim.0);
        }
    }
    canvas.stroke_rect(x, y, w, h, theme.line.0);
}

/// A button with a downward chevron, which opens a list.
fn draw_font_button(canvas: &mut Canvas, m: &Metrics, theme: &Theme, r: Rect) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    canvas.fill_rect(x, y, w, h, theme.surface.0);
    canvas.stroke_rect(x, y, w, h, theme.line.0);
    // A "v" of two strokes, centred.
    let half = (r.w * 0.2).round() as i32;
    let (cx, cy) = (x + w / 2, y + h / 2 + half / 2);
    let thickness = m.px(1.5).max(1.0) as i32;
    for t in 0..thickness {
        draw_line(canvas, cx - half, cy - half + t, cx, cy + t, theme.text.0);
        draw_line(canvas, cx, cy + t, cx + half, cy - half + t, theme.text.0);
    }
}

/// A one-pixel line between two points (Bresenham).
fn draw_line(canvas: &mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    loop {
        canvas.fill_rect(x, y, 1, 1, color);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}
/// The buttons of a [`Confirm`] dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmButton {
    Cancel,
    Confirm,
}

/// A centred yes/no question, such as "Delete this note?". The confirm
/// button is drawn in the theme's important color.
#[derive(Debug, Clone)]
pub struct Confirm {
    lines: Vec<String>,
    confirm_label: &'static str,
    pub hover: Option<ConfirmButton>,
}

struct ConfirmLayout {
    rect: Rect,
    cancel: Rect,
    confirm: Rect,
}

impl Confirm {
    pub fn new(lines: Vec<String>, confirm_label: &'static str) -> Self {
        Self {
            lines,
            confirm_label,
            hover: None,
        }
    }

    fn layout(&self, width: f32, height: f32, m: &Metrics) -> ConfirmLayout {
        let pad = m.px(PICKER_PAD) * 2.0;
        let button_pad = m.px(PICKER_PAD);
        let label_w = |label: &str| label.chars().count() as f32 * m.advance() + 2.0 * button_pad;
        let (cancel_w, confirm_w) = (label_w("Cancel"), label_w(self.confirm_label));
        let text_w = self
            .lines
            .iter()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0) as f32
            * m.advance();
        let w = (text_w.max(cancel_w + confirm_w + button_pad) + 2.0 * pad).min(width);
        let button_h = m.line_height() + button_pad;
        let h = self.lines.len() as f32 * m.line_height() + pad + button_h + 2.0 * pad;
        let rect = Rect {
            x: ((width - w) / 2.0).round(),
            y: ((height - h) / 2.0).round(),
            w,
            h,
        };
        let button_y = rect.y + h - pad - button_h;
        let confirm = Rect {
            x: rect.x + w - pad - confirm_w,
            y: button_y,
            w: confirm_w,
            h: button_h,
        };
        let cancel = Rect {
            x: confirm.x - button_pad - cancel_w,
            w: cancel_w,
            ..confirm
        };
        ConfirmLayout {
            rect,
            cancel,
            confirm,
        }
    }

    pub fn button_at(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        m: &Metrics,
    ) -> Option<ConfirmButton> {
        let layout = self.layout(width, height, m);
        if layout.confirm.contains(x, y) {
            Some(ConfirmButton::Confirm)
        } else if layout.cancel.contains(x, y) {
            Some(ConfirmButton::Cancel)
        } else {
            None
        }
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
    ) {
        let layout = self.layout(width, height, m);
        let r = layout.rect;
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_rect(x, y, w, h, theme.line.0);
        let pad = m.px(PICKER_PAD) * 2.0;
        let max = ((r.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        for (i, line) in self.lines.iter().enumerate() {
            let top = r.y + pad + i as f32 * m.line_height();
            let text = truncate(line, max);
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &text,
                r.x + pad,
                top,
                theme.text.0,
            );
        }
        let buttons = [
            (layout.cancel, "Cancel", ConfirmButton::Cancel),
            (layout.confirm, self.confirm_label, ConfirmButton::Confirm),
        ];
        for (b, label, button) in buttons {
            let hovered = self.hover == Some(button);
            let (fill, ink, edge) = match (button, hovered) {
                (ConfirmButton::Confirm, _) => {
                    (theme.important.0, theme.background.0, theme.important.0)
                }
                (ConfirmButton::Cancel, true) => (theme.highlight.0, theme.text.0, theme.line.0),
                (ConfirmButton::Cancel, false) => (theme.surface.0, theme.text.0, theme.line.0),
            };
            let (bx, by, bw, bh) = (b.x as i32, b.y as i32, b.w as i32, b.h as i32);
            canvas.fill_rect(bx, by, bw, bh, fill);
            canvas.stroke_rect(bx, by, bw, bh, edge);
            if hovered && button == ConfirmButton::Confirm {
                // Mark the hovered confirm button with an inner outline.
                canvas.stroke_rect(bx + 2, by + 2, bw - 4, bh - 4, theme.background.0);
            }
            let tx = b.x + m.px(PICKER_PAD);
            let ty = b.y + (b.h - m.line_height()) / 2.0;
            draw_chars(canvas, &mut fonts.regular, m, label, tx, ty, ink);
        }
    }
}

/// Draws a short message in the bottom-left corner.
pub fn draw_status(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    text: &str,
    (width, height): (f32, f32),
) {
    let pad = m.px(STATUS_PAD);
    let margin = m.px(PADDING);
    let max_chars = ((width - 2.0 * margin - 2.0 * pad) / m.advance()).max(1.0) as usize;
    let text = truncate(text, max_chars);
    let w = text.chars().count() as f32 * m.advance() + 2.0 * pad;
    let h = m.line_height() + 2.0 * pad;
    let (x, y) = (margin, height - margin - h);
    canvas.fill_rect(x as i32, y as i32, w as i32, h as i32, theme.text.0);
    let color = theme.background.0;
    draw_chars(
        canvas,
        &mut fonts.regular,
        m,
        &text,
        x + pad,
        y + pad,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::FONT_SIZE;
    use notegraph_core::settings::default_settings;

    fn fonts() -> Fonts {
        Fonts::load("", FONT_SIZE).expect("a monospace font must be installed")
    }

    fn metrics() -> Metrics {
        Metrics::new(&mut fonts(), 1.0)
    }

    fn spec() -> MenuSpec {
        MenuSpec {
            can_copy: true,
            can_paste: true,
            delete: Some("Notes".into()),
            subjects: vec!["Rust".into(), "Notes".into()],
        }
    }

    /// Centre y of entry `index` in `menu`.
    fn entry_y(menu: &Menu, index: usize, m: &Metrics) -> f32 {
        let above: f32 = menu.entries[..index]
            .iter()
            .map(|e| entry_height(e, m))
            .sum();
        menu.rect.y + m.px(MENU_PAD_Y) + above + entry_height(&menu.entries[index], m) / 2.0
    }

    #[test]
    fn menu_lists_commands_then_subjects() {
        let m = metrics();
        let menu = Menu::new(&spec(), 10.0, 10.0, 800.0, 600.0, &m);
        let actions: Vec<_> = (0..menu.entries.len())
            .filter_map(|i| menu.action(i))
            .collect();
        assert_eq!(
            actions,
            [
                MenuAction::Cut,
                MenuAction::Copy,
                MenuAction::Paste,
                MenuAction::AddSubject,
                MenuAction::DeleteNote,
                MenuAction::Open,
                MenuAction::Settings,
                MenuAction::OpenSubject("Rust".into()),
                MenuAction::OpenSubject("Notes".into()),
            ]
        );
    }

    #[test]
    fn menu_without_subjects_has_no_subject_heading() {
        let m = metrics();
        let menu = Menu::new(&MenuSpec::default(), 0.0, 0.0, 800.0, 600.0, &m);
        assert!(!menu.entries.iter().any(|e| matches!(e, Entry::Heading(_))));
    }

    #[test]
    fn disabled_items_and_separators_are_not_clickable() {
        let m = metrics();
        let spec = MenuSpec {
            can_copy: false,
            ..spec()
        };
        let menu = Menu::new(&spec, 0.0, 0.0, 800.0, 600.0, &m);
        let x = menu.rect.x + 20.0;
        assert_eq!(
            menu.item_at(x, entry_y(&menu, 1, &m), &m),
            None,
            "Copy is disabled"
        );
        assert_eq!(menu.item_at(x, entry_y(&menu, 2, &m), &m), Some(2));
        assert_eq!(
            menu.item_at(x, entry_y(&menu, 3, &m), &m),
            None,
            "separator"
        );
        assert_eq!(menu.item_at(x, menu.rect.y + menu.rect.h + 5.0, &m), None);
    }

    #[test]
    fn menu_moves_to_stay_inside_the_window() {
        let m = metrics();
        let menu = Menu::new(&spec(), 790.0, 590.0, 800.0, 600.0, &m);
        assert!(menu.rect.x + menu.rect.w <= 800.0);
        assert!(menu.rect.y + menu.rect.h <= 600.0);
        assert!(menu.rect.x >= 0.0 && menu.rect.y >= 0.0);
    }

    fn fonts_picker() -> Picker {
        let items = [
            "DejaVu Sans Mono",
            "Hack",
            "JetBrains Mono",
            "Liberation Mono",
        ]
        .into_iter()
        .map(PickItem::plain)
        .collect();
        Picker::new("Font:", items, false, "No matching fonts")
    }

    fn labels(picker: &Picker) -> Vec<String> {
        picker.matches().map(|i| i.label.clone()).collect()
    }

    #[test]
    fn picker_filters_as_you_type_and_tab_completes() {
        let mut picker = fonts_picker();
        assert_eq!(labels(&picker).len(), 4);
        picker.insert("jbm");
        assert_eq!(labels(&picker), ["JetBrains Mono"]);
        picker.complete();
        assert_eq!(picker.text(), "JetBrains Mono");
        assert_eq!(picker.choice().as_deref(), Some("JetBrains Mono"));
    }

    #[test]
    fn picker_selection_moves_and_enter_picks_it() {
        let mut picker = fonts_picker();
        picker.insert("mono");
        let ranked = labels(&picker);
        assert_eq!(picker.choice(), Some(ranked[0].clone()), "top by default");
        picker.apply(EditCommand::Move(Motion::Down));
        assert_eq!(picker.choice(), Some(ranked[1].clone()));
        picker.apply(EditCommand::Move(Motion::Up));
        picker.apply(EditCommand::Move(Motion::Up));
        assert_eq!(picker.choice(), Some(ranked[0].clone()));
        picker.insert("zzz");
        assert_eq!(picker.choice(), None, "nothing matches");
    }

    #[test]
    fn free_text_picker_takes_typed_text_unless_a_suggestion_is_picked() {
        let items = vec![PickItem::plain("Rust"), PickItem::plain("Rustaceans")];
        let mut picker = Picker::new("Subject:", items, true, "");
        picker.insert("rus");
        assert_eq!(picker.choice().as_deref(), Some("rus"));
        picker.apply(EditCommand::Move(Motion::Down));
        assert_eq!(picker.choice().as_deref(), Some("Rust"));
        picker.apply(EditCommand::Move(Motion::Up));
        assert_eq!(picker.choice().as_deref(), Some("rus"));
        picker.insert("t");
        assert_eq!(picker.choice().as_deref(), Some("Rust"), "list's spelling");
        let mut empty = Picker::new("Subject:", Vec::new(), true, "");
        assert_eq!(empty.choice(), None);
        empty.insert("New one\nignored");
        assert_eq!(empty.choice().as_deref(), Some("New one"));
    }

    #[test]
    fn picker_list_scrolls_and_entries_are_clickable() {
        let m = metrics();
        let items: Vec<_> = (0..30)
            .map(|i| PickItem::plain(format!("item {i:02}")))
            .collect();
        let mut picker = Picker::new("Pick:", items.clone(), false, "");
        let (w, h) = (800.0, 600.0);
        let (_, list) = picker.rects(w, h, &m);
        let first_row = list.y + m.px(MENU_PAD_Y) + 1.0;
        let x = list.x + 10.0;
        assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(0));
        picker.scroll_by(5);
        assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(5));
        assert_eq!(picker.value_at(5).as_deref(), Some("item 05"));
        picker.scroll_by(100);
        assert_eq!(
            picker.item_at(x, first_row, w, h, &m),
            Some(30 - PICKER_ROWS)
        );
        // Moving the selection keeps it in view.
        let mut picker = Picker::new("Pick:", items, false, "");
        for _ in 0..12 {
            picker.apply(EditCommand::Move(Motion::Down));
        }
        assert_eq!(picker.scroll, 12 + 1 - PICKER_ROWS);
    }

    #[test]
    fn settings_editor_shows_swatches_and_finds_the_font_button() {
        let m = metrics();
        let mut editor = SettingsEditor::new(PathBuf::from("s.toml"), &default_settings());
        let mut fonts = fonts();
        let (w, h) = (900, 1200);
        let mut pixels = vec![0; w * h];
        let theme = Theme::default();
        let mut canvas = Canvas::new(&mut pixels, w, h);
        editor.draw(&mut canvas, &mut fonts, &m, &theme, h as f32, true, "Mono");
        assert!(pixels.contains(&theme.important.0), "swatch drawn");
        let button = editor
            .font_button(&m, "Mono")
            .expect("font line is visible");
        let (cx, cy) = (button.x + button.w / 2.0, button.y + button.h / 2.0);
        assert_eq!(editor.click(cx, cy, &m, "Mono"), SettingsClick::FontButton);
    }

    #[test]
    fn settings_editor_edits_values_but_not_names() {
        let m = metrics();
        let mut editor = SettingsEditor::new(PathBuf::from("s.toml"), &default_settings());
        editor.set_value("font", "Hack");
        assert!(editor.text().contains("\nfont = Hack\n"));
        // Clicking on a name puts the cursor at the start of the value.
        let (top, left) = SettingsEditor::origin(&m);
        let line = editor
            .text()
            .lines()
            .position(|l| l.starts_with("font_size"))
            .unwrap();
        let y = top + (line as f32 + 0.5) * m.line_height();
        assert_eq!(editor.click(left, y, &m, "Mono"), SettingsClick::Text);
        editor.apply(EditCommand::Backspace);
        editor.apply(EditCommand::Delete);
        editor.apply(EditCommand::Delete);
        editor.insert("24");
        assert!(editor.text().contains("\nfont_size = 24\n"));
    }

    #[test]
    fn overlays_draw_without_panicking_at_small_sizes() {
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let (w, h) = (120, 80);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        let size = (w as f32, h as f32);
        let menu = Menu::new(&spec(), 50.0, 50.0, size.0, size.1, &m);
        menu.draw(&mut canvas, &mut fonts, &m, &theme);
        fonts_picker().draw(&mut canvas, &mut fonts, &m, &theme, size.0, size.1, true);
        draw_status(
            &mut canvas,
            &mut fonts,
            &m,
            &theme,
            "a long status message",
            size,
        );
        let mut editor = SettingsEditor::new(PathBuf::from("s"), &default_settings());
        editor.draw(&mut canvas, &mut fonts, &m, &theme, size.1, true, "Mono");
        assert!(pixels.contains(&theme.background.0));
    }

    #[test]
    fn confirm_dialog_finds_its_buttons() {
        let m = metrics();
        let dialog = Confirm::new(vec!["Delete “Notes”?".into()], "Delete");
        let layout = dialog.layout(800.0, 600.0, &m);
        let at = |r: Rect| dialog.button_at(r.x + 2.0, r.y + 2.0, 800.0, 600.0, &m);
        assert_eq!(at(layout.confirm), Some(ConfirmButton::Confirm));
        assert_eq!(at(layout.cancel), Some(ConfirmButton::Cancel));
        assert_eq!(dialog.button_at(1.0, 1.0, 800.0, 600.0, &m), None);
        let mut fonts = fonts();
        let mut pixels = vec![0; 800 * 600];
        let theme = Theme::default();
        let mut canvas = Canvas::new(&mut pixels, 800, 600);
        dialog.draw(&mut canvas, &mut fonts, &m, &theme, (800.0, 600.0));
        assert!(pixels.contains(&theme.important.0));
    }

    #[test]
    fn delete_item_names_the_note() {
        let label = |title: Option<&str>| match delete_item(title) {
            Entry::Item { label, enabled, .. } => (label, enabled),
            _ => unreachable!(),
        };
        assert_eq!(
            label(Some("Rust")),
            ("Delete \u{201c}Rust\u{201d}…".into(), true)
        );
        assert_eq!(label(Some(" ")), ("Delete untitled note…".into(), true));
        assert_eq!(label(None), ("Delete note…".into(), false));
    }
}
