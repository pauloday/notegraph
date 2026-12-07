//! What is drawn over (or instead of) the editors: the right-click menu,
//! the searchable picker, the settings editor and the status message.

use notegraph_core::fuzzy;
use notegraph_core::{EditCommand, Motion, NodeId, TextBuffer, Theme};

use crate::canvas::Canvas;
use crate::editor::{LineStyle, TextArea, TextLayout};
use crate::link::draw_link;
use crate::view::{border_width, draw_chars, truncate, Fonts, Metrics, Rect, DASH, PADDING};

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

/// What a menu item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Cut,
    Copy,
    Paste,
    /// Show every note on the 2D canvas.
    Map,
    /// Make an empty note and open it.
    NewNote,
    /// Pick a note to open, most recently edited first.
    Index,
    Open,
    Settings,
    /// Delete the page the menu was opened on, after confirmation.
    DeleteNote,
    /// Add a table row below the cursor's.
    AddRow,
    DeleteRow,
    /// Add a table column after the cursor's.
    AddColumn,
    DeleteColumn,
    /// Give the note the menu was opened on a canvas preset color, `1` to
    /// `6`, or none.
    NoteColor(Option<u8>),
    /// Show the help page.
    Help,
    /// The same for the link the menu was opened on.
    LinkColor(Option<u8>),
    /// Centre the map on a note.
    Centre(NodeId),
    /// Pick the map's background from a list.
    Background,
}

/// Notes listed in the map background's menu, most recently edited
/// first; the rest are in the index.
pub const MAP_MENU_NOTES: usize = 10;
/// Characters of a note's title shown in that list.
const MAP_MENU_TITLE: usize = 30;

/// "Delete “title”…", naming the note it deletes.
fn delete_item(title: Option<&str>) -> Entry {
    const MAX_TITLE: usize = 24;
    let label = match title.map(str::trim) {
        Some("") => "Delete untitled note…".to_owned(),
        Some(title) => format!("Delete \u{201c}{}\u{201d}…", truncate(title, MAX_TITLE)),
        None => "Delete note…".to_owned(),
    };
    Entry::Items(vec![Item {
        label,
        hint: "",
        action: MenuAction::DeleteNote,
        enabled: title.is_some(),
        swatch: None,
    }])
}

/// One command in the menu.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    label: String,
    hint: &'static str,
    action: MenuAction,
    enabled: bool,
    /// Drawn as a swatch of canvas preset color `n` (`1` to `6`) instead
    /// of its label (which only gives its width), outlined if `current`.
    swatch: Option<Swatch>,
}

/// A color choice drawn in a menu row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Swatch {
    preset: u8,
    current: bool,
}

/// A menu row choosing a color for a note or link: `label`, "none", then
/// the six canvas presets, `current` marked.
fn color_row(label: &str, current: Option<&str>, action: fn(Option<u8>) -> MenuAction) -> Entry {
    let current = current.map(str::trim);
    let item = |label: &str, action, enabled, swatch| Item {
        label: label.to_owned(),
        hint: "",
        action,
        enabled,
        swatch,
    };
    let none = if current.is_none() { "[none]" } else { "none" };
    let mut items = vec![
        item(label, action(None), false, None),
        item(none, action(None), true, None),
    ];
    for preset in 1..=6u8 {
        let swatch = Swatch {
            preset,
            current: current == Some(preset.to_string().as_str()),
        };
        items.push(item("  ", action(Some(preset)), true, Some(swatch)));
    }
    Entry::Items(items)
}

/// What is drawn between the commands sharing `items`' row: a bar, or a
/// space between color swatches.
fn row_bar(items: &[Item]) -> &'static str {
    if items.iter().any(|i| i.swatch.is_some()) {
        " "
    } else {
        ROW_BAR
    }
}

/// One row of the menu: commands side by side (most rows hold one), or a
/// separator line.
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Items(Vec<Item>),
    Separator,
}

/// What is drawn between two commands sharing a row.
const ROW_BAR: &str = " | ";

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
    /// The table cell the menu was opened on, as (column, column count):
    /// offers adding and deleting rows and columns.
    pub table: Option<(usize, usize)>,
    /// The colors of the note and link the menu was opened on.
    pub colors: ColorChoices,
}

/// The note and link a menu was opened on, if any, each with its current
/// color (`None` for uncolored): the menu offers rows to recolor them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColorChoices {
    pub note: Option<Option<String>>,
    pub link: Option<Option<String>>,
}

impl ColorChoices {
    /// A color row for each of the note and link there are.
    fn rows(&self) -> Vec<Entry> {
        let mut rows = Vec::new();
        if let Some(color) = &self.note {
            rows.push(color_row("Note:", color.as_deref(), MenuAction::NoteColor));
        }
        if let Some(color) = &self.link {
            rows.push(color_row("Link:", color.as_deref(), MenuAction::LinkColor));
        }
        rows
    }
}

/// The right-click menu: every application command.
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
        let command = |label: &str, hint, action, enabled| Item {
            label: label.to_owned(),
            hint,
            action,
            enabled,
            swatch: None,
        };
        let item = |label: &str, hint, action, enabled| {
            Entry::Items(vec![command(label, hint, action, enabled)])
        };
        let mut entries = vec![
            Entry::Items(vec![
                command("Map", "", MenuAction::Map, true),
                command("Index", "", MenuAction::Index, true),
            ]),
            Entry::Separator,
            item("Cut", "Ctrl+X", MenuAction::Cut, spec.can_copy),
            item("Copy", "Ctrl+C", MenuAction::Copy, spec.can_copy),
            item("Paste", "Ctrl+V", MenuAction::Paste, spec.can_paste),
            Entry::Separator,
        ];
        if let Some((_, columns)) = spec.table {
            entries.extend([
                item("Add row", "Enter", MenuAction::AddRow, true),
                item("Delete row", "", MenuAction::DeleteRow, true),
                item("Add column", "|", MenuAction::AddColumn, true),
                item("Delete column", "", MenuAction::DeleteColumn, columns > 1),
                Entry::Separator,
            ]);
        }
        let colors = spec.colors.rows();
        if !colors.is_empty() {
            entries.extend(colors);
            entries.push(Entry::Separator);
        }
        entries.extend([
            delete_item(spec.delete.as_deref()),
            Entry::Separator,
            item("New note", "", MenuAction::NewNote, true),
            item("Open…", "", MenuAction::Open, true),
            item("Help", "", MenuAction::Help, true),
            item("Settings", "", MenuAction::Settings, true),
        ]);
        Self::place(entries, x, y, width, height, m)
    }

    /// A menu of `entries` with its top-left corner at (`x`, `y`), moved
    /// as needed to fit in a `width`×`height` window.
    fn place(entries: Vec<Entry>, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> Self {
        let widest = entries
            .iter()
            .map(|e| match e {
                Entry::Items(items) => row_columns(items),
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

    /// The canvas view's menu on a note or label: find a note, recolor
    /// the one under the pointer, start one, open a file, pick the
    /// background or change the settings.
    pub fn map(
        colors: &ColorChoices,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        m: &Metrics,
    ) -> Self {
        let item = |label: &str, action| {
            Entry::Items(vec![Item {
                label: label.to_owned(),
                hint: "",
                action,
                enabled: true,
                swatch: None,
            }])
        };
        let mut entries = vec![item("Index", MenuAction::Index), Entry::Separator];
        let colors = colors.rows();
        if !colors.is_empty() {
            entries.extend(colors);
            entries.push(Entry::Separator);
        }
        entries.extend([
            item("New note", MenuAction::NewNote),
            item("Open…", MenuAction::Open),
            item("Background…", MenuAction::Background),
            item("Help", MenuAction::Help),
            item("Settings", MenuAction::Settings),
        ]);
        Self::place(entries, x, y, width, height, m)
    }

    /// The canvas background's menu: the most recently edited `notes`
    /// (id and title), like the index, to centre the map on, then
    /// "Index" for the rest and the file commands.
    pub fn map_background(
        notes: &[(NodeId, String)],
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        m: &Metrics,
    ) -> Self {
        let item = |label: String, action| {
            Entry::Items(vec![Item {
                label,
                hint: "",
                action,
                enabled: true,
                swatch: None,
            }])
        };
        let mut entries: Vec<Entry> = notes
            .iter()
            .take(MAP_MENU_NOTES)
            .map(|(id, title)| {
                let title = match title.trim() {
                    "" => "Untitled",
                    title => title,
                };
                item(
                    truncate(title, MAP_MENU_TITLE),
                    MenuAction::Centre(id.clone()),
                )
            })
            .collect();
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend([
            item("Index".into(), MenuAction::Index),
            item("New note".into(), MenuAction::NewNote),
            item("Open…".into(), MenuAction::Open),
            item("Background…".into(), MenuAction::Background),
            item("Help".into(), MenuAction::Help),
            item("Settings".into(), MenuAction::Settings),
        ]);
        Self::place(entries, x, y, width, height, m)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y)
    }

    /// The commands in menu order, each with the row it is in and where
    /// it sits in the row, in columns from the text's left edge.
    fn commands(&self) -> impl Iterator<Item = (usize, &Item, std::ops::Range<usize>)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(row, e)| match e {
                Entry::Items(items) => Some((row, items)),
                Entry::Separator => None,
            })
            .flat_map(|(row, items)| {
                let mut start = 0;
                let bar = row_bar(items).len();
                items.iter().map(move |item| {
                    let end = start + item.label.chars().count();
                    let cols = start..end;
                    start = end + bar;
                    (row, item, cols)
                })
            })
    }

    /// The command (by menu order) whose part of a row is at (`x`, `y`),
    /// if it is enabled. A command sharing a row has its half of the bar
    /// beside it.
    pub fn item_at(&self, x: f32, y: f32, m: &Metrics) -> Option<usize> {
        if !self.contains(x, y) {
            return None;
        }
        let mut top = self.rect.y + m.px(MENU_PAD_Y);
        let mut row = None;
        for (i, entry) in self.entries.iter().enumerate() {
            let bottom = top + entry_height(entry, m);
            if y >= top && y < bottom {
                row = Some(i);
                break;
            }
            top = bottom;
        }
        let row = row?;
        let col = (x - self.rect.x - m.px(MENU_PAD_X)) / m.advance();
        let half_bar = match &self.entries[row] {
            Entry::Items(items) => row_bar(items).len() as f32 / 2.0,
            Entry::Separator => 0.0,
        };
        let (index, (_, item, _)) = self
            .commands()
            .enumerate()
            .filter(|(_, (r, _, _))| *r == row)
            .take_while(|(_, (_, _, cols))| cols.start as f32 - half_bar <= col)
            .last()?;
        item.enabled.then_some(index)
    }

    /// Highlights item `hover`. Returns whether that changed anything.
    pub fn set_hover(&mut self, hover: Option<usize>) -> bool {
        let changed = self.hover != hover;
        self.hover = hover;
        changed
    }

    /// The action of the item under the pointer, if it is enabled.
    pub fn hovered(&self) -> Option<MenuAction> {
        self.action(self.hover?)
    }

    pub fn action(&self, item: usize) -> Option<MenuAction> {
        let (_, item, _) = self.commands().nth(item)?;
        item.enabled.then(|| item.action.clone())
    }

    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, m: &Metrics, theme: &Theme) {
        let r = self.rect;
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_rect(x, y, w, h, border_width(m) as i32, theme.border.0);
        canvas.set_clip(x, y, w, h);
        let pad_x = m.px(MENU_PAD_X);
        let pad_y = m.px(MENU_PAD_Y);
        let max_chars = ((r.w - 2.0 * pad_x) / m.advance()).max(1.0) as usize;
        let mut tops = Vec::with_capacity(self.entries.len());
        let mut top = r.y + pad_y;
        for entry in &self.entries {
            tops.push(top);
            let height = entry_height(entry, m);
            if let Entry::Separator = entry {
                let (bw, dash) = (border_width(m) as i32, m.px(DASH).max(1.0) as i32);
                let mid = (top + height / 2.0) as i32 - bw / 2;
                canvas.dashed_hline(x, x + w, mid, bw, dash, theme.border.0);
            }
            top += height;
        }
        let commands: Vec<_> = self.commands().collect();
        for (i, &(row, item, ref cols)) in commands.iter().enumerate() {
            let bar = match &self.entries[row] {
                Entry::Items(items) => row_bar(items),
                Entry::Separator => ROW_BAR,
            };
            let half_bar = bar.len() as f32 / 2.0;
            let (top, height) = (tops[row], entry_height(&self.entries[row], m));
            let text_top = top + pad_y;
            let shares = |other: Option<&(usize, &Item, std::ops::Range<usize>)>| {
                other.is_some_and(|o| o.0 == row)
            };
            let (first, last) = (
                i == 0 || !shares(commands.get(i - 1)),
                !shares(commands.get(i + 1)),
            );
            if self.hover == Some(i) {
                let col_x = |c: f32| r.x + pad_x + c * m.advance();
                let left = if first {
                    r.x + 1.0
                } else {
                    col_x(cols.start as f32 - half_bar)
                };
                let right = if last {
                    r.right() - 1.0
                } else {
                    col_x(cols.end as f32 + half_bar)
                };
                let (l, rr) = (left.round() as i32, right.round() as i32);
                canvas.fill_rect(l, top as i32, rr - l, height as i32, theme.selection.0);
            }
            let color = if item.enabled {
                theme.text.0
            } else {
                theme.dim.0
            };
            let label = truncate(&item.label, max_chars.saturating_sub(cols.start));
            let text_x = r.x + pad_x + cols.start as f32 * m.advance();
            if let Some(swatch) = item.swatch {
                let color = theme.canvas[usize::from(swatch.preset) - 1].0;
                let inset = m.px(3.0).round();
                let (sx, sy) = (text_x.round() as i32, (text_top + inset) as i32);
                let sw = (cols.len() as f32 * m.advance()).round() as i32;
                let sh = (m.line_height() - 2.0 * inset).max(1.0) as i32;
                canvas.fill_rect(sx, sy, sw, sh, color);
                if swatch.current {
                    let t = border_width(m) as i32;
                    canvas.stroke_rect(sx - t, sy - t, sw + 2 * t, sh + 2 * t, t, theme.text.0);
                }
                continue;
            }
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &label,
                text_x,
                text_top,
                color,
            );
            if !last {
                let bar_x = r.x + pad_x + cols.end as f32 * m.advance();
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    bar,
                    bar_x,
                    text_top,
                    theme.dim.0,
                );
            }
            if !item.hint.is_empty() {
                let hint_x = r.x + r.w - pad_x - item.hint.chars().count() as f32 * m.advance();
                let color = theme.dim.0;
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    item.hint,
                    hint_x,
                    text_top,
                    color,
                );
            }
        }
        canvas.reset_clip();
    }
}

/// Columns a row of commands takes: their labels with bars between, or
/// one label and its hint.
fn row_columns(items: &[Item]) -> usize {
    let labels: usize = items.iter().map(|i| i.label.chars().count()).sum();
    let bars = row_bar(items).len() * items.len().saturating_sub(1);
    let hints: usize = items
        .iter()
        .filter(|i| !i.hint.is_empty())
        .map(|i| 4 + i.hint.chars().count())
        .sum();
    labels + bars + hints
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
    /// Shown, dim in the info face, in the empty field (instead of a label).
    placeholder: Option<&'static str>,
    /// Before the typed text when it matches nothing: what Enter does.
    new_text: &'static str,
}

/// What Enter or a click chose in a [`Picker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// The value of a list entry.
    Item(String),
    /// Free text that is not in the list, as typed (possibly empty).
    New(String),
}

impl Choice {
    /// The chosen value, or the typed text.
    pub fn into_text(self) -> String {
        match self {
            Choice::Item(text) | Choice::New(text) => text,
        }
    }
}

impl Picker {
    /// This picker with `value` typed in and selected, so typing replaces
    /// it. The whole list stays shown, with `value`'s entry selected, until
    /// the text is edited.
    pub fn with_value(mut self, value: &str) -> Self {
        let Some(item) = self.items.iter().position(|i| i.value == value) else {
            return self;
        };
        self.input = TextBuffer::from_text(&self.items[item].label);
        self.input.apply(EditCommand::SelectAll);
        self.matches = (0..self.items.len()).collect();
        self.selected = Some(item);
        self.scroll = item.saturating_sub(PICKER_ROWS / 2);
        self.scroll_by(0);
        self
    }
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
            placeholder: None,
            new_text: "Enter adds",
        };
        picker.refilter();
        picker
    }

    /// This picker with `text` shown in the empty field.
    pub fn with_placeholder(mut self, text: &'static str) -> Self {
        self.placeholder = Some(text);
        self
    }

    /// This picker saying `text` before typed text that matches nothing.
    pub fn with_new_text(mut self, text: &'static str) -> Self {
        self.new_text = text;
        self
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
    #[cfg(test)]
    pub fn choice(&self) -> Option<String> {
        match self.pick()? {
            Choice::New(typed) if typed.is_empty() => None,
            choice => Some(choice.into_text()),
        }
    }

    /// What Enter chooses: the selected item, or for free text the typed
    /// text, which is an item if the list spells it the same way. Empty
    /// free text is a choice too.
    pub fn pick(&self) -> Option<Choice> {
        if let Some(&item) = self.selected.and_then(|i| self.matches.get(i)) {
            return Some(Choice::Item(self.items[item].value.clone()));
        }
        if !self.free_text {
            return None;
        }
        let typed = self.text().trim();
        let known = self
            .items
            .iter()
            .find(|item| !typed.is_empty() && item.label.eq_ignore_ascii_case(typed));
        Some(match known {
            Some(item) => Choice::Item(item.value.clone()),
            None => Choice::New(typed.to_owned()),
        })
    }

    /// The value shown as if chosen: the hovered entry's, else the
    /// selected one's.
    pub fn previewed(&self) -> Option<String> {
        let index = self.hover.or(self.selected)?;
        self.value_at(index)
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
        canvas.stroke_rect(x, y, w, h, border_width(m) as i32, theme.border.0);
        canvas.set_clip(x + 1, y + 1, w - 2, h - 2);
        let pad = m.px(PICKER_PAD);
        let row_h = Self::row_height(m);
        let max_chars = ((list.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        let list_top = list.y + m.px(MENU_PAD_Y);
        if self.matches.is_empty() {
            let typed = self.text().trim();
            let message = if self.free_text && !typed.is_empty() {
                format!("{} \u{201c}{typed}\u{201d}", self.new_text)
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
                canvas.fill_rect(x + 1, top as i32, w - 2, row_h as i32, theme.selection.0);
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
            let color = theme.border.0;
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
        canvas.stroke_rect(x, y, w, h, border_width(m) as i32, theme.border.0);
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
        let text_x = match self.label.chars().count() {
            0 => field.x + pad,
            n => field.x + pad + (n + 1) as f32 * m.advance(),
        };
        if let Some(placeholder) = self.placeholder.filter(|_| self.text().is_empty()) {
            let max = ((field.right() - pad - text_x) / m.advance()).max(1.0) as usize;
            let text = truncate(placeholder, max);
            // Just after the cursor, so the cursor stays visible.
            let x = text_x + m.px(3.0);
            draw_link(
                canvas,
                &mut fonts.info,
                m,
                &text,
                x,
                text_top,
                theme.dim.0,
                false,
            );
        }
        canvas.reset_clip();
        // The field is a one-line editor: no wrapping.
        let layout = TextLayout::new(&self.input, usize::MAX / 2, m, |_| Default::default());
        let area = TextArea {
            layout: &layout,
            x: text_x,
            origin: text_top,
            clip: field,
        };
        let style = |_| LineStyle::plain(theme.text.0);
        area.draw_text(canvas, fonts, m, &self.input, theme.selection.0, style);
        if cursor {
            area.draw_cursor(canvas, m, &self.input, theme.text.0);
        }
    }
}

/// The choices of a [`Confirm`] dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmButton {
    Cancel,
    Confirm,
}

/// A centred yes/no question, such as "Delete this note?", answered with
/// two links: Cancel, and the confirming action in the important color.
#[derive(Debug, Clone)]
pub struct Confirm {
    lines: Vec<String>,
    confirm_label: &'static str,
    pub hover: Option<ConfirmButton>,
    /// Where the links were last drawn.
    links: Vec<(ConfirmButton, Rect)>,
}

impl Confirm {
    pub fn new(lines: Vec<String>, confirm_label: &'static str) -> Self {
        Self {
            lines,
            confirm_label,
            hover: None,
            links: Vec::new(),
        }
    }

    /// The dialog box, sized for its text.
    fn frame(&self, width: f32, height: f32, m: &Metrics) -> Rect {
        let pad = 2.0 * m.px(PICKER_PAD);
        let columns = self
            .lines
            .iter()
            .map(|l| l.chars().count())
            .chain(["Cancel  ".len() + self.confirm_label.len()])
            .max()
            .unwrap_or(0);
        let w = (columns as f32 * m.advance() + 2.0 * pad).min(width);
        let rows = self.lines.len() as f32 + 2.0;
        let h = rows * m.line_height() + 2.0 * pad;
        Rect {
            x: ((width - w) / 2.0).round(),
            y: ((height - h) / 2.0).round(),
            w,
            h,
        }
    }

    /// The link at (`x`, `y`), as last drawn.
    pub fn button_at(&self, x: f32, y: f32) -> Option<ConfirmButton> {
        self.links
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(button, _)| *button)
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
    ) {
        let r = self.frame(width, height, m);
        r.fill(canvas, theme.background.0);
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.stroke_rect(x, y, w, h, border_width(m) as i32, theme.border.0);
        let pad = 2.0 * m.px(PICKER_PAD);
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
        // The links share the last row, right-aligned, confirm last.
        let top = r.bottom() - pad - m.line_height();
        let gap = 2.0 * m.advance();
        let mut right = r.right() - pad;
        self.links.clear();
        let links = [
            (
                ConfirmButton::Confirm,
                self.confirm_label,
                theme.important.0,
            ),
            (ConfirmButton::Cancel, "Cancel", theme.info.0),
        ];
        for (button, label, color) in links {
            let x = right - fonts.info.width(label);
            let hovered = self.hover == Some(button);
            let rect = draw_link(canvas, &mut fonts.info, m, label, x, top, color, hovered);
            self.links.push((button, rect));
            right = x - gap;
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
            table: None,
            colors: ColorChoices::default(),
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
    fn a_picker_previews_the_hovered_entry_else_the_selected_one() {
        let items = ["a", "b", "c"].map(PickItem::plain).to_vec();
        let mut picker = Picker::new("Pick:", items, false, "None").with_value("b");
        assert_eq!(picker.previewed().as_deref(), Some("b"));
        picker.set_hover(Some(2));
        assert_eq!(picker.previewed().as_deref(), Some("c"));
        picker.set_hover(None);
        assert_eq!(picker.previewed().as_deref(), Some("b"));
    }

    #[test]
    fn menu_lists_every_command() {
        let m = metrics();
        let menu = Menu::new(&spec(), 10.0, 10.0, 800.0, 600.0, &m);
        let actions: Vec<_> = (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect();
        assert_eq!(
            actions,
            [
                MenuAction::Map,
                MenuAction::Index,
                MenuAction::Cut,
                MenuAction::Copy,
                MenuAction::Paste,
                MenuAction::DeleteNote,
                MenuAction::NewNote,
                MenuAction::Open,
                MenuAction::Help,
                MenuAction::Settings,
            ]
        );
    }

    #[test]
    fn a_menu_opened_in_a_table_edits_it() {
        let m = metrics();
        let actions = |table| {
            let spec = MenuSpec { table, ..spec() };
            let menu = Menu::new(&spec, 10.0, 10.0, 800.0, 600.0, &m);
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect::<Vec<_>>()
        };
        let table = actions(Some((0, 2)));
        assert_eq!(
            table[5..9],
            [
                MenuAction::AddRow,
                MenuAction::DeleteRow,
                MenuAction::AddColumn,
                MenuAction::DeleteColumn,
            ]
        );
        let one_column = actions(Some((0, 1)));
        assert!(!one_column.contains(&MenuAction::DeleteColumn), "keeps one");
        assert!(!actions(None).contains(&MenuAction::AddRow));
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
            menu.item_at(x, entry_y(&menu, 3, &m), &m),
            None,
            "Copy is disabled"
        );
        assert_eq!(menu.item_at(x, entry_y(&menu, 4, &m), &m), Some(4));
        assert_eq!(
            menu.item_at(x, entry_y(&menu, 5, &m), &m),
            None,
            "separator"
        );
        assert_eq!(menu.item_at(x, menu.rect.y + menu.rect.h + 5.0, &m), None);
    }

    #[test]
    fn map_and_index_share_the_top_row() {
        let m = metrics();
        let menu = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        let y = entry_y(&menu, 0, &m);
        let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
        let map = menu.item_at(at_col(1.0), y, &m);
        assert_eq!(map.and_then(|i| menu.action(i)), Some(MenuAction::Map));
        // "Map | Index": Index starts at column 6.
        let index = menu.item_at(at_col(7.0), y, &m);
        assert_eq!(index.and_then(|i| menu.action(i)), Some(MenuAction::Index));
        let near_bar = menu.item_at(at_col(4.0), y, &m);
        assert_eq!(near_bar, map, "the bar's left half is Map's");
    }

    #[test]
    fn the_map_menu_offers_the_file_commands_with_settings_last() {
        let m = metrics();
        let actions = |menu: &Menu| -> Vec<_> {
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect()
        };
        let menu = Menu::map(&ColorChoices::default(), 0.0, 0.0, 800.0, 600.0, &m);
        assert_eq!(
            actions(&menu),
            [
                MenuAction::Index,
                MenuAction::NewNote,
                MenuAction::Open,
                MenuAction::Background,
                MenuAction::Help,
                MenuAction::Settings,
            ]
        );
        let background = Menu::map_background(&[], 0.0, 0.0, 800.0, 600.0, &m);
        assert_eq!(actions(&background), actions(&menu));
        let editor = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        assert_eq!(actions(&editor).last(), Some(&MenuAction::Settings));
    }

    #[test]
    fn the_map_backgrounds_menu_lists_recent_notes_to_centre_on() {
        let m = metrics();
        let notes: Vec<(NodeId, String)> = (0..14)
            .map(|i| (NodeId::generate(), format!("Note {i}")))
            .chain([(NodeId::generate(), "  ".into())])
            .collect();
        let menu = Menu::map_background(&notes, 0.0, 0.0, 800.0, 900.0, &m);
        let actions: Vec<_> = (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect();
        assert_eq!(actions.len(), MAP_MENU_NOTES + 6);
        assert_eq!(actions[0], MenuAction::Centre(notes[0].0.clone()));
        assert_eq!(actions[MAP_MENU_NOTES], MenuAction::Index);
        let (_, first, _) = menu.commands().next().unwrap();
        assert_eq!(first.label, "Note 0");
        let few = Menu::map_background(&notes[14..], 0.0, 0.0, 800.0, 600.0, &m);
        let (_, blank, _) = few.commands().next().unwrap();
        assert_eq!(blank.label, "Untitled");
    }

    #[test]
    fn color_rows_recolor_the_note_and_link_the_menu_was_opened_on() {
        let m = metrics();
        let colors = ColorChoices {
            note: Some(Some("3".into())),
            link: Some(None),
        };
        let colored = MenuSpec { colors, ..spec() };
        let menu = Menu::new(&colored, 0.0, 0.0, 800.0, 600.0, &m);
        let row = |label: &str| {
            menu.entries
                .iter()
                .position(|e| matches!(e, Entry::Items(i) if i[0].label == label))
                .unwrap()
        };
        let (note, link) = (row("Note:"), row("Link:"));
        let Entry::Items(items) = &menu.entries[note] else {
            unreachable!()
        };
        let current: Vec<_> = items.iter().filter_map(|i| i.swatch).collect();
        assert_eq!(current.len(), 6);
        assert!(
            current[2].current && !current[0].current,
            "preset 3 is marked"
        );
        assert_eq!(items[1].label, "none", "the note has a color");
        // "Note: none" then a swatch of two columns every three: the third
        // swatch starts at column 11 + 2 * 3.
        let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
        let third = menu.item_at(at_col(17.5), entry_y(&menu, note, &m), &m);
        assert_eq!(
            third.and_then(|i| menu.action(i)),
            Some(MenuAction::NoteColor(Some(3)))
        );
        let none = menu.item_at(at_col(7.0), entry_y(&menu, link, &m), &m);
        assert_eq!(
            none.and_then(|i| menu.action(i)),
            Some(MenuAction::LinkColor(None))
        );
        let label = menu.item_at(at_col(1.0), entry_y(&menu, note, &m), &m);
        assert_eq!(
            label.and_then(|i| menu.action(i)),
            None,
            "the label is not a command"
        );
        let plain = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        let has_colors = (0..plain.commands().count())
            .filter_map(|i| plain.action(i))
            .any(|a| matches!(a, MenuAction::NoteColor(_) | MenuAction::LinkColor(_)));
        assert!(!has_colors, "nothing to recolor, no rows");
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
        let mut picker = Picker::new("Note:", items, true, "");
        picker.insert("rus");
        assert_eq!(picker.choice().as_deref(), Some("rus"));
        picker.apply(EditCommand::Move(Motion::Down));
        assert_eq!(picker.choice().as_deref(), Some("Rust"));
        picker.apply(EditCommand::Move(Motion::Up));
        assert_eq!(picker.choice().as_deref(), Some("rus"));
        picker.insert("t");
        assert_eq!(picker.choice().as_deref(), Some("Rust"), "list's spelling");
        let mut empty = Picker::new("Note:", Vec::new(), true, "");
        assert_eq!(empty.choice(), None);
        assert_eq!(
            empty.pick(),
            Some(Choice::New(String::new())),
            "Enter alone"
        );
        empty.insert("New one\nignored");
        assert_eq!(empty.choice().as_deref(), Some("New one"));
    }

    #[test]
    fn picks_tell_list_entries_from_new_text() {
        let items = vec![PickItem {
            label: "Rust".into(),
            value: "id-1".into(),
        }];
        let mut picker = Picker::new("", items, true, "");
        picker.insert("rust");
        assert_eq!(picker.pick(), Some(Choice::Item("id-1".into())));
        picker.insert("acean");
        assert_eq!(picker.pick(), Some(Choice::New("rustacean".into())));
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
    fn a_prefilled_picker_lists_everything_and_typing_replaces_the_value() {
        let mut picker = fonts_picker().with_value("Hack");
        assert_eq!(picker.text(), "Hack");
        assert_eq!(labels(&picker).len(), 4, "not filtered yet");
        assert_eq!(picker.choice().as_deref(), Some("Hack"));
        picker.apply(EditCommand::Insert("lib".into()));
        assert_eq!(picker.text(), "lib");
        assert_eq!(labels(&picker), ["Liberation Mono"]);
        let unknown = fonts_picker().with_value("Nope");
        assert_eq!(unknown.text(), "");
    }

    #[test]
    fn menu_separators_are_dashed_border_lines_as_thick_as_the_border() {
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 2.0);
        let theme = Theme::default();
        let (w, h) = (800, 900);
        let mut pixels = vec![0; w * h];
        let menu = Menu::new(&spec(), 10.0, 10.0, w as f32, h as f32, &m);
        menu.draw(&mut Canvas::new(&mut pixels, w, h), &mut fonts, &m, &theme);
        let index = menu
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Separator))
            .unwrap();
        let mid = entry_y(&menu, index, &m) as usize;
        let bw = border_width(&m) as usize;
        let r = menu.rect;
        let row = |y: usize| &pixels[y * w + r.x as usize + bw..y * w + (r.right() as usize - bw)];
        // The line's rows: border dashes with background between them.
        let lined: Vec<usize> = (mid - 4 * bw..mid + 4 * bw)
            .filter(|&y| row(y).contains(&theme.border.0))
            .collect();
        assert_eq!(lined.len(), bw, "as thick as the border");
        let line = row(lined[0]);
        assert!(line.contains(&theme.background.0), "dashed");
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
        let mut dialog = Confirm::new(vec!["A question?".into()], "Yes");
        dialog.draw(&mut canvas, &mut fonts, &m, &theme, size);
        assert!(pixels.contains(&theme.background.0));
    }

    #[test]
    fn confirm_dialog_answers_with_links() {
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let mut dialog = Confirm::new(vec!["Delete “Notes”?".into()], "Delete");
        assert_eq!(dialog.button_at(400.0, 300.0), None, "nothing drawn yet");
        let mut pixels = vec![0; 800 * 600];
        let theme = Theme::default();
        let mut canvas = Canvas::new(&mut pixels, 800, 600);
        dialog.draw(&mut canvas, &mut fonts, &m, &theme, (800.0, 600.0));
        assert!(pixels.contains(&theme.important.0), "Delete link");
        let centre = |button| {
            let (_, r) = dialog.links.iter().find(|(b, _)| *b == button).unwrap();
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        let (cx, cy) = centre(ConfirmButton::Confirm);
        assert_eq!(dialog.button_at(cx, cy), Some(ConfirmButton::Confirm));
        let (kx, ky) = centre(ConfirmButton::Cancel);
        assert_eq!(dialog.button_at(kx, ky), Some(ConfirmButton::Cancel));
        assert!(kx < cx, "Cancel comes first");
        assert_eq!(dialog.button_at(1.0, 1.0), None);
    }

    #[test]
    fn delete_item_names_the_note() {
        let label = |title: Option<&str>| match delete_item(title) {
            Entry::Items(items) => (items[0].label.clone(), items[0].enabled),
            Entry::Separator => unreachable!(),
        };
        assert_eq!(
            label(Some("Rust")),
            ("Delete \u{201c}Rust\u{201d}…".into(), true)
        );
        assert_eq!(label(Some(" ")), ("Delete untitled note…".into(), true));
        assert_eq!(label(None), ("Delete note…".into(), false));
    }
}
