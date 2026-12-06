//! What is drawn over (or instead of) the editors: the right-click menu,
//! the one-line prompt, the settings editor and the status message.

use std::path::{Path, PathBuf};

use notegraph_core::{Cursor, EditCommand, NodeId, TextBuffer, Viewport};

use crate::canvas::{rgb, Canvas, Rgb};
use crate::view::{
    draw_chars, truncate, Fonts, Metrics, Rect, BACKGROUND, BLOCK_BORDER, HOVER_BLOCK, MUTED_TEXT,
    PADDING, SEPARATOR, TEXT,
};

// Logical pixels.
const MENU_MIN_WIDTH: f32 = 200.0;
const MENU_PAD_X: f32 = 12.0;
const MENU_PAD_Y: f32 = 4.0;
const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
const PROMPT_WIDTH: f32 = 520.0;
const PROMPT_TOP: f32 = 48.0;
const PROMPT_PAD: f32 = 10.0;
const STATUS_PAD: f32 = 8.0;

const STATUS_BACKGROUND: Rgb = rgb(0x30, 0x30, 0x30);
const STATUS_TEXT: Rgb = rgb(0xf4, 0xf4, 0xf4);

/// What a menu item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Copy,
    Paste,
    AddSubject,
    Open,
    Settings,
    /// Open the page for this subject (creating it if needed).
    OpenSubject(String),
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
    /// Whether there is a paragraph (or title) under the pointer to copy.
    pub can_copy: bool,
    /// Whether there is a page to paste into.
    pub can_paste: bool,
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
            item("Copy", "", MenuAction::Copy, spec.can_copy),
            item("Paste", "Ctrl+V", MenuAction::Paste, spec.can_paste),
            Entry::Separator,
            item("Add subject…", "", MenuAction::AddSubject, spec.can_paste),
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

    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, m: &Metrics) {
        let r = self.rect;
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, BACKGROUND);
        canvas.stroke_rect(x, y, w, h, BLOCK_BORDER);
        canvas.set_clip(x, y, w, h);
        let pad_x = m.px(MENU_PAD_X);
        let pad_y = m.px(MENU_PAD_Y);
        let max_chars = ((r.w - 2.0 * pad_x) / m.advance()).max(1.0) as usize;
        let mut top = r.y + pad_y;
        for (i, entry) in self.entries.iter().enumerate() {
            let height = entry_height(entry, m);
            match entry {
                Entry::Separator => {
                    let mid = (top + height / 2.0) as i32;
                    canvas.fill_rect(x + 1, mid, w - 2, 1, SEPARATOR);
                }
                Entry::Heading(text) => {
                    let text = truncate(text, max_chars);
                    draw_chars(
                        canvas,
                        &mut fonts.regular,
                        m,
                        &text,
                        r.x + pad_x,
                        top + pad_y,
                        MUTED_TEXT,
                    );
                }
                Entry::Item {
                    label,
                    hint,
                    enabled,
                    ..
                } => {
                    if self.hover == Some(i) {
                        canvas.fill_rect(x + 1, top as i32, w - 2, height as i32, HOVER_BLOCK);
                    }
                    let color = if *enabled { TEXT } else { MUTED_TEXT };
                    let label = truncate(label, max_chars);
                    draw_chars(
                        canvas,
                        &mut fonts.regular,
                        m,
                        &label,
                        r.x + pad_x,
                        top + pad_y,
                        color,
                    );
                    if !hint.is_empty() {
                        let hint_x = r.x + r.w - pad_x - hint.chars().count() as f32 * m.advance();
                        draw_chars(
                            canvas,
                            &mut fonts.regular,
                            m,
                            hint,
                            hint_x,
                            top + pad_y,
                            MUTED_TEXT,
                        );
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

/// A one-line text prompt drawn at the top of the window.
#[derive(Debug, Clone)]
pub struct Prompt {
    label: &'static str,
    buffer: TextBuffer,
    /// The page the answer applies to.
    pub target: NodeId,
}

impl Prompt {
    pub fn new(label: &'static str, target: NodeId) -> Self {
        Self {
            label,
            buffer: TextBuffer::new(),
            target,
        }
    }

    /// Applies an editing command. Commands that would add a line are
    /// ignored; the caller handles Enter as "submit".
    pub fn apply(&mut self, command: EditCommand) {
        if !matches!(
            command,
            EditCommand::Newline | EditCommand::Up | EditCommand::Down
        ) {
            self.buffer.apply(command);
        }
    }

    /// Inserts the first line of `text` (pasting multi-line text into a
    /// one-line field keeps only the first line).
    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text.lines().next().unwrap_or(""));
    }

    pub fn text(&self) -> &str {
        self.buffer.line(0)
    }

    fn rect(width: f32, m: &Metrics) -> Rect {
        let margin = m.px(PADDING);
        let w = m.px(PROMPT_WIDTH).min(width - 2.0 * margin).max(1.0);
        Rect {
            x: ((width - w) / 2.0).floor(),
            y: m.px(PROMPT_TOP),
            w,
            h: m.line_height() + 2.0 * m.px(PROMPT_PAD),
        }
    }

    pub fn contains(&self, x: f32, y: f32, width: f32, m: &Metrics) -> bool {
        Self::rect(width, m).contains(x, y)
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        width: f32,
        cursor: bool,
    ) {
        let r = Self::rect(width, m);
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, BACKGROUND);
        canvas.stroke_rect(x, y, w, h, BLOCK_BORDER);
        canvas.set_clip(x, y, w, h);
        let pad = m.px(PROMPT_PAD);
        let text_top = r.y + pad;
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            self.label,
            r.x + pad,
            text_top,
            MUTED_TEXT,
        );
        let text_x = r.x + pad + (self.label.chars().count() + 1) as f32 * m.advance();
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            self.text(),
            text_x,
            text_top,
            TEXT,
        );
        if cursor {
            let cx = text_x + self.buffer.cursor().col as f32 * m.advance();
            let cw = m.px(2.0).max(1.0) as i32;
            canvas.fill_rect(cx as i32, text_top as i32, cw, m.line_height() as i32, TEXT);
        }
        canvas.reset_clip();
    }
}

/// A plain text editor for the settings file, filling the window.
#[derive(Debug, Clone)]
pub struct SettingsEditor {
    path: PathBuf,
    buffer: TextBuffer,
    viewport: Viewport,
}

impl SettingsEditor {
    pub fn new(path: PathBuf, text: &str) -> Self {
        Self {
            path,
            buffer: TextBuffer::from_text(text),
            viewport: Viewport::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn apply(&mut self, command: EditCommand) {
        self.buffer.apply(command);
    }

    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text);
    }

    /// Top of the first text row and the left edge of the text.
    fn origin(m: &Metrics) -> (f32, f32) {
        let pad = m.px(PADDING);
        (pad + m.line_height() + m.px(12.0), pad + m.px(8.0))
    }

    /// Places the cursor at the pointer position (`x`, `y`).
    pub fn click(&mut self, x: f32, y: f32, m: &Metrics) {
        let (top, left) = Self::origin(m);
        let row = ((y - top) / m.line_height()).floor().max(0.0) as usize;
        let col = ((x - left) / m.advance()).round().max(0.0) as usize;
        self.buffer.set_cursor(Cursor {
            line: self.viewport.top + row,
            col,
        });
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        height: f32,
        cursor_visible: bool,
    ) {
        canvas.clear(BACKGROUND);
        let pad = m.px(PADDING);
        let (top, left) = Self::origin(m);
        let header = format!("Settings · {} · Esc to close", self.path.display());
        draw_chars(canvas, &mut fonts.regular, m, &header, pad, pad, MUTED_TEXT);
        let rule_y = (pad + m.line_height() + m.px(6.0)) as i32;
        canvas.fill_rect(0, rule_y, i32::MAX / 2, 1, SEPARATOR);

        let rows = ((height - top - pad) / m.line_height()).max(1.0) as usize;
        self.viewport.scroll_to(self.buffer.cursor().line, rows);
        let lines = self
            .buffer
            .lines()
            .iter()
            .enumerate()
            .skip(self.viewport.top)
            .take(rows + 1);
        for (row, (_, line)) in lines.enumerate() {
            let row_top = top + row as f32 * m.line_height();
            let color = if line.trim_start().starts_with('#') {
                MUTED_TEXT
            } else {
                TEXT
            };
            draw_chars(canvas, &mut fonts.regular, m, line, left, row_top, color);
        }
        if cursor_visible {
            let cursor = self.buffer.cursor();
            let x = left + cursor.col as f32 * m.advance();
            let y = top + (cursor.line - self.viewport.top) as f32 * m.line_height();
            let w = m.px(2.0).max(1.0) as i32;
            canvas.fill_rect(x as i32, y as i32, w, m.line_height() as i32, TEXT);
        }
    }
}

/// Draws a short message in the bottom-left corner.
pub fn draw_status(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    text: &str,
    width: f32,
    height: f32,
) {
    let pad = m.px(STATUS_PAD);
    let margin = m.px(PADDING);
    let max_chars = ((width - 2.0 * margin - 2.0 * pad) / m.advance()).max(1.0) as usize;
    let text = truncate(text, max_chars);
    let w = text.chars().count() as f32 * m.advance() + 2.0 * pad;
    let h = m.line_height() + 2.0 * pad;
    let (x, y) = (margin, height - margin - h);
    canvas.fill_rect(x as i32, y as i32, w as i32, h as i32, STATUS_BACKGROUND);
    draw_chars(
        canvas,
        &mut fonts.regular,
        m,
        &text,
        x + pad,
        y + pad,
        STATUS_TEXT,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::FONT_SIZE;

    fn metrics() -> Metrics {
        let mut fonts = Fonts::load(FONT_SIZE).expect("a monospace font must be installed");
        Metrics::new(&mut fonts, 1.0)
    }

    fn spec() -> MenuSpec {
        MenuSpec {
            can_copy: true,
            can_paste: true,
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
                MenuAction::Copy,
                MenuAction::Paste,
                MenuAction::AddSubject,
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
            menu.item_at(x, entry_y(&menu, 0, &m), &m),
            None,
            "Copy is disabled"
        );
        assert_eq!(menu.item_at(x, entry_y(&menu, 1, &m), &m), Some(1));
        assert_eq!(
            menu.item_at(x, entry_y(&menu, 2, &m), &m),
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

    #[test]
    fn prompt_is_one_line() {
        let mut prompt = Prompt::new("Add subject:", NodeId::from("p"));
        prompt.insert("rust\nsecond line");
        prompt.apply(EditCommand::Newline);
        prompt.apply(EditCommand::Insert("!".into()));
        assert_eq!(prompt.text(), "rust!");
    }

    #[test]
    fn settings_editor_edits_and_places_cursor() {
        let m = metrics();
        let mut editor = SettingsEditor::new(PathBuf::from("s.toml"), "a = 1\nfont_size = 16");
        let (top, left) = SettingsEditor::origin(&m);
        editor.click(left + 12.0 * m.advance(), top + 1.5 * m.line_height(), &m);
        editor.apply(EditCommand::Delete);
        editor.apply(EditCommand::Delete);
        editor.insert("24");
        assert_eq!(editor.text(), "a = 1\nfont_size = 24");
    }

    #[test]
    fn overlays_draw_without_panicking_at_small_sizes() {
        let mut fonts = Fonts::load(FONT_SIZE).unwrap();
        let m = Metrics::new(&mut fonts, 1.0);
        let (w, h) = (120, 80);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        Menu::new(&spec(), 50.0, 50.0, w as f32, h as f32, &m).draw(&mut canvas, &mut fonts, &m);
        Prompt::new("Add subject:", NodeId::from("p")).draw(
            &mut canvas,
            &mut fonts,
            &m,
            w as f32,
            true,
        );
        draw_status(
            &mut canvas,
            &mut fonts,
            &m,
            "a long status message",
            w as f32,
            h as f32,
        );
        let mut editor = SettingsEditor::new(PathBuf::from("s"), "x");
        editor.draw(&mut canvas, &mut fonts, &m, h as f32, true);
        assert!(pixels.contains(&BACKGROUND));
    }
}
