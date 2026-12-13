//! What is drawn over (or instead of) the editors: the right-click menu,
//! the searchable pickers (the menu-shaped [`Picker`] and the reusable
//! fuzzy list [`ListPicker`]), the settings editor and the status message.

use notegraph_core::fuzzy;
use notegraph_core::grid::GroupKind;
use notegraph_core::settings::BorderTheme;
use notegraph_core::{EditCommand, Motion, TextBuffer, Theme};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Face, LineStyle, TextArea, TextLayout};
use crate::link::draw_link;
use crate::view::{border_width, draw_chars, truncate, Fonts, Metrics, Rect, DASH, PADDING};

// Logical pixels.
const MENU_MIN_WIDTH: f32 = 200.0;
const MENU_PAD_X: f32 = 12.0;
const MENU_PAD_Y: f32 = 4.0;
const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
const PICKER_WIDTH: f32 = 520.0;
pub(crate) const PICKER_TOP: f32 = 48.0;
const PICKER_PAD: f32 = 10.0;
const SCROLLBAR_WIDTH: f32 = 4.0;
const STATUS_PAD: f32 = 8.0;
/// Rows of the picker list shown at once: enough to show every
/// wallpaper column at once.
const PICKER_ROWS: usize = 15;

/// What a menu item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Cut,
    Copy,
    Paste,
    /// Show every note on the 2D canvas.
    Map,
    /// Zoom the map in one step, about the window's centre.
    ZoomIn,
    /// Zoom the map out one step, about the window's centre.
    ZoomOut,
    /// Select every note in the group under the pointer, on the map.
    SelectGroup,
    /// Make an empty note and open it.
    NewNote,
    /// Make an empty log note and open it.
    NewLogNote,
    /// Make an empty file note and open it.
    NewFileNote,
    /// Make a note titled with the selected text and open it; `linked`,
    /// linked as a whole to the selection's paragraph.
    NoteFromSelection {
        linked: bool,
    },
    /// Move the current paragraph into its own note, linked back to the
    /// source note, and open the new note.
    ExtractParagraphLinked,
    /// Move the current paragraph into its own note, unlinked, and open
    /// the new note.
    ExtractParagraphUnlinked,
    /// A new blank note linked to the current paragraph, expanded in
    /// the side panel for typing into.
    NewLinkedNote,
    /// Pick a note to open, most recently edited first.
    Index,
    /// Switch to another note: a quick tap of the command key swaps to
    /// the last note; held and pressed again, the index list over every
    /// other note opens, its highlight cycled by further presses and
    /// committed by releasing the chord (see `keymap::COMMAND_KEYS`).
    Switcher,
    /// List every checkbox in every note, to tick and open from.
    Checklist,
    /// Open the note edited most recently, besides the main one, in the
    /// main panel.
    LastEdited,
    Open,
    /// Make a new canvas file at a chosen path and link it to this one.
    NewCanvas,
    /// Link an existing canvas file to this one.
    LinkCanvas,
    /// Remove this linked canvas from the current file, then open it in
    /// another window.
    UnlinkCanvas,
    /// Open this linked canvas's file in another window, leaving it
    /// linked here.
    OpenCanvasWindow,
    /// Jot a note in the scratch pad, linked to the current note or
    /// paragraph; Esc goes back.
    Scratch,
    /// Show the scratch pad on the map as a linked canvas, or hide it,
    /// without changing the open file.
    ToggleScratchPad,
    Settings,
    /// Delete the page the menu was opened on, after confirmation.
    DeleteNote,
    /// Pin the note the map's menu was opened on where it is on screen.
    Pin,
    /// Let it move with the map again.
    Unpin,
    /// Resize the note: the pointer previews a rectangle, a click sets it.
    ResizeNote,
    /// Give a note resized by hand its regular size again.
    ResetSize,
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
    /// Pick the map's background from a list.
    Background,
    /// Make the file's notes this percent of the window wide on the map.
    NoteWidth(u8),
    /// The same for their greatest height.
    NoteHeight(u8),
    /// Draw a group's box on the overview's grid.
    AddGroup,
    /// Give the group the menu was opened in a canvas preset color, or
    /// none.
    GroupColor(Option<u8>),
    /// Pick a background for inside the group the menu was opened in.
    GroupBackground,
    /// Type a name for the group the menu was opened in.
    GroupLabel,
    /// Give the group the menu was opened in a layout kind.
    GroupKind(GroupKind),
    /// Give the note the menu was opened on its own border theme.
    NoteBorder(BorderTheme),
    /// Give the group the menu was opened in its own border theme.
    GroupBorder(BorderTheme),
    /// Remove the group the menu was opened in: its box, never its notes.
    DeleteGroup,
    /// Show every command there, one a row, to find by typing.
    Palette,
    /// Expand the menu's submenu `n` to its side.
    Submenu(usize),
}

/// What a click in a menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum Click {
    /// Runs a command, closing the menu.
    Run(MenuAction),
    /// Keeps the menu open: a heading, a gap, or a submenu expanded.
    Stay,
    /// Closes the menu: the click was outside it.
    Close,
}

/// The note the map's menu was opened on.
#[derive(Debug, Clone, Copy)]
pub struct MapNote<'a> {
    pub title: &'a str,
    /// Whether it is pinned on screen.
    pub pinned: bool,
    /// Its own border theme, if the file gives it one.
    pub border: Option<BorderTheme>,
    /// Whether it was resized by hand, so its size can be reset.
    pub resized: bool,
}

/// The note widths the map's menu offers, in percent of the window.
pub const NOTE_WIDTHS: [u8; 6] = [20, 25, 30, 40, 50, 60];
/// The greatest note heights it offers.
pub const NOTE_HEIGHTS: [u8; 6] = [50, 60, 70, 80, 90, 100];

/// A menu row choosing a note size: `label`, then each of `choices`,
/// the one equal to `current` in brackets.
/// The canvas commands row: a dim `Canvas:` heading, then `New` and
/// `Link`, sharing the same shape as a size row.
/// A scrollbar thumb in `color` on a `background` track, shaped by
/// `chrome` (menus and pickers pass square: they are always square).
fn draw_thumb(
    canvas: &mut Canvas,
    (x, y, w, h): (i32, i32, i32, i32),
    color: Rgb,
    background: Rgb,
    chrome: BorderTheme,
    m: &Metrics,
) {
    let radius = (m.px(2.0) * 2.0).max(2.0).round() as i32;
    canvas.fill_shaped_rect((x, y, w, h), radius, color, background, chrome);
}

fn canvas_row() -> Entry {
    choice_row(
        "Canvas:",
        &[
            ("New", MenuAction::NewCanvas),
            ("Link", MenuAction::LinkCanvas),
        ],
    )
}

/// A row of choices under a dim title ("Canvas:"):
/// the title, then each choice centred in the space after it, with a
/// bar between them (see [`headed_choices`]).
fn choice_row(title: &str, choices: &[(&str, MenuAction)]) -> Entry {
    let item = |label: &str, action, enabled| Item {
        label: label.to_owned(),
        hint: String::new(),
        action,
        enabled,
        swatch: None,
    };
    let mut items = vec![item(title, choices[0].1.clone(), false)];
    items.extend(
        choices
            .iter()
            .map(|(label, action)| item(label, action.clone(), true)),
    );
    Entry::Items(items)
}

fn size_row(label: &str, current: f32, choices: &[u8], action: fn(u8) -> MenuAction) -> Entry {
    let item = |label: String, action, enabled| Item {
        label,
        hint: String::new(),
        action,
        enabled,
        swatch: None,
    };
    let mut items = vec![item(label.to_owned(), action(choices[0]), false)];
    for &choice in choices {
        let label = if (f32::from(choice) - current).abs() < 0.5 {
            format!("[{choice}]")
        } else {
            choice.to_string()
        };
        items.push(item(label, action(choice), true));
    }
    Entry::Items(items)
}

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
        hint: String::new(),
        action: MenuAction::DeleteNote,
        enabled: title.is_some(),
        swatch: None,
    }])
}

/// One command in the menu.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    label: String,
    hint: String,
    action: MenuAction,
    enabled: bool,
    /// Drawn as a swatch of canvas preset color `n` (`1` to `6`) instead
    /// of its label (which only gives its width), outlined if `current`.
    swatch: Option<Swatch>,
}

/// The names of the canvas preset colors `1` to `6`, as JSON Canvas
/// suggests them; typing one finds its swatch.
const PRESET_NAMES: [&str; 6] = ["red", "orange", "yellow", "green", "cyan", "purple"];

impl Item {
    /// The words typing finds the item by.
    fn words(&self) -> String {
        match self.swatch {
            Some(swatch) => {
                let name = PRESET_NAMES[usize::from(swatch.preset) - 1];
                format!("{name} color")
            }
            None => self.label.clone(),
        }
    }
}

/// Whether every word typed in `query` is in `text`, ignoring case.
fn finds(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// A menu row choosing a group's layout kind: `Kind:`, then each of
/// [`GroupKind::ALL`], the one equal to `current` in brackets.
fn kind_row(current: GroupKind) -> Entry {
    let item = |label: String, action, enabled| Item {
        label,
        hint: String::new(),
        action,
        enabled,
        swatch: None,
    };
    let mut items = vec![item(
        "Kind:".to_owned(),
        MenuAction::GroupKind(current),
        false,
    )];
    for kind in GroupKind::ALL {
        let name = kind.name().unwrap_or("freeform");
        let label = if kind == current {
            format!("[{name}]")
        } else {
            name.to_owned()
        };
        items.push(item(label, MenuAction::GroupKind(kind), true));
    }
    Entry::Items(items)
}

/// A menu row choosing a border theme: `Border:`, then each of
/// [`BorderTheme::ALL`], the one equal to `current` in brackets.
fn border_row(current: Option<BorderTheme>, action: fn(BorderTheme) -> MenuAction) -> Entry {
    let item = |label: String, action, enabled| Item {
        label,
        hint: String::new(),
        action,
        enabled,
        swatch: None,
    };
    let mut items = vec![item(
        "Border:".to_owned(),
        action(current.unwrap_or_default()),
        false,
    )];
    for theme in BorderTheme::ALL {
        let name = theme.name();
        let label = if current == Some(theme) {
            format!("[{name}]")
        } else {
            name.to_owned()
        };
        items.push(item(label, action(theme), true));
    }
    Entry::Items(items)
}

/// A color choice drawn in a menu row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Swatch {
    preset: u8,
    current: bool,
}

/// A menu row choosing a color for a note or link: "none", then the six
/// canvas presets, `current` marked. "none" starts in the row's first
/// column, lined up with the commands of the other rows.
fn color_row(current: Option<&str>, action: fn(Option<u8>) -> MenuAction) -> Entry {
    let current = current.map(str::trim);
    let item = |label: &str, action, enabled, swatch| Item {
        label: label.to_owned(),
        hint: String::new(),
        action,
        enabled,
        swatch,
    };
    let none = if current.is_none() {
        "[no color]"
    } else {
        "no color"
    };
    let mut items = vec![item(none, action(None), true, None)];
    for preset in 1..=6u8 {
        let swatch = Swatch {
            preset,
            current: current == Some(preset.to_string().as_str()),
        };
        items.push(item("  ", action(Some(preset)), true, Some(swatch)));
    }
    Entry::Items(items)
}

/// What a submenu's row shows at its right.
const SUBMENU_HINT: &str = "\u{203a}";

/// Whether `items` is the row of a submenu.
fn is_submenu_row(items: &[Item]) -> bool {
    items
        .iter()
        .any(|i| matches!(i.action, MenuAction::Submenu(_)))
}

/// A menu command, with its key beside it if it has one.
fn command(label: &str, action: MenuAction, enabled: bool) -> Item {
    Item {
        label: label.to_owned(),
        hint: crate::keymap::key_for(&action).to_owned(),
        action,
        enabled,
        swatch: None,
    }
}

/// Whether a row's commands are separate commands sharing it (split one
/// a row in the palette), not the choices of one color or size row.
fn splits(items: &[Item]) -> bool {
    !headed_choices(items) && row_bar(items) == ROW_BAR
}

/// What typing finds `item` of row `items` by: its words, after the
/// row's heading ("Width:"), and its key.
fn item_text(items: &[Item], item: &Item) -> String {
    let heading = items
        .first()
        .filter(|i| !i.enabled && i.swatch.is_none() && !splits(items))
        .map_or("", |i| i.label.as_str());
    format!("{heading} {} {}", item.words(), item.hint)
}

/// The first enabled command of row `items` that `query` finds.
fn row_finds<'a>(items: &'a [Item], query: &str) -> Option<&'a Item> {
    items
        .iter()
        .find(|item| item.enabled && finds(query, &item_text(items, item)))
}

/// What is drawn between the commands sharing `items`' row: a bar, or a
/// space between the choices of a color or size row.
fn row_bar(items: &[Item]) -> &'static str {
    if headed_choices(items) {
        return ROW_BAR;
    }
    let heading = items
        .first()
        .is_some_and(|i| !i.enabled && i.label.trim_end().ends_with(':'));
    if heading || items.iter().any(|i| i.swatch.is_some()) {
        " "
    } else {
        ROW_BAR
    }
}

/// Whether `items` is a choice row under a dim title ("Canvas:"): a
/// disabled heading, then the choices, which are centred in the space
/// after the title, with a bar between them.
fn headed_choices(items: &[Item]) -> bool {
    match items {
        [head, rest @ ..] if rest.len() >= 2 => {
            head.label.trim_end().ends_with(':')
                && !head.enabled
                && head.swatch.is_none()
                && rest.iter().all(|i| i.enabled && i.swatch.is_none())
                && rest
                    .iter()
                    .all(|i| matches!(i.action, MenuAction::NewCanvas | MenuAction::LinkCanvas))
        }
        _ => false,
    }
}

/// Whether row `items` is spread: the new-note commands (`+Note`,
/// `+Log`, ...), each given an equal share of the menu's width, its label
/// centred in it.
fn spread(items: &[Item]) -> bool {
    if items.len() > 1 && items.iter().all(|i| i.label.starts_with('+')) {
        return true;
    }
    items.len() > 1
        && items.iter().all(|i| {
            matches!(
                i.action,
                MenuAction::Map | MenuAction::Index | MenuAction::Checklist
            )
        })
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
    pub group: Option<Option<String>>,
    /// The kind of the group the menu was opened on, for its kind row.
    pub group_kind: Option<GroupKind>,
    /// The border theme of the group the menu was opened on, if any:
    /// `Some(None)` for one with none of its own.
    pub group_border: Option<Option<BorderTheme>>,
    /// Add "Open in new window" and "Unlink canvas" items to the map's
    /// commands, for a linked canvas.
    pub unlink: bool,
    /// Whether the scratch pad is shown on the map: the scratch pad row
    /// reads "Hide scratch pad", else "Show scratch pad".
    pub scratch_shown: bool,
    /// The menu was opened on the scratch pad: its map commands offer
    /// "Open in new window" and "Hide scratch pad", never "Unlink".
    pub on_scratch: bool,
}

/// The row showing or hiding the scratch pad on the map.
fn scratch_row(shown: bool) -> Entry {
    let label = if shown {
        "Hide scratch pad"
    } else {
        "Show scratch pad"
    };
    Entry::Items(vec![command(label, MenuAction::ToggleScratchPad, true)])
}

impl ColorChoices {
    /// A color row for each of the note and link there are.
    fn rows(&self) -> Vec<Entry> {
        let mut rows = Vec::new();
        if let Some(color) = &self.note {
            rows.push(color_row(color.as_deref(), MenuAction::NoteColor));
        }
        if let Some(color) = &self.link {
            rows.push(color_row(color.as_deref(), MenuAction::LinkColor));
        }
        if let Some(color) = &self.group {
            rows.push(color_row(color.as_deref(), MenuAction::GroupColor));
        }
        rows
    }
}

/// The right-click menu: the commands for where it was opened, and every
/// other found by typing. Also the command palette.
#[derive(Debug, Clone)]
pub struct Menu {
    /// The entries shown.
    entries: Vec<Entry>,
    /// The entries offered before anything is typed.
    offered: Vec<Entry>,
    /// Entries found only by typing: those of the menus elsewhere.
    more: Vec<Entry>,
    /// What is typed to find a command.
    filter: String,
    /// Whether this is the command palette.
    palette: bool,
    /// Where it was opened, and the window's width and height.
    at: (f32, f32, f32, f32),
    rect: Rect,
    hover: Option<usize>,
    /// Where the pointer was when last followed; `None` until it is.
    pointer: Option<(f32, f32)>,
    /// Menus for what else is where this one was opened (the group a
    /// note is in, the map), each expanding beside its row.
    subs: Vec<Menu>,
    /// The submenu expanded, if any.
    open: Option<usize>,
    /// Whether the keys move through the expanded submenu.
    in_sub: bool,
    /// Columns of text the menu is wide, as laid out.
    columns: usize,
}

impl Menu {
    /// A menu with its top-left corner at the pointer (`x`, `y`), moved
    /// as needed to fit in a `width`×`height` window.
    pub fn new(spec: &MenuSpec, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> Self {
        let command = |label: &str, action, enabled| command(label, action, enabled);
        let item =
            |label: &str, action, enabled| Entry::Items(vec![command(label, action, enabled)]);
        let mut entries = vec![
            Entry::Items(vec![
                command("Map", MenuAction::Map, true),
                command("Index", MenuAction::Index, true),
                command("Checklist", MenuAction::Checklist, true),
            ]),
            Entry::Separator,
        ];
        let colors = spec.colors.rows();
        if !colors.is_empty() {
            entries.extend(colors);
            entries.push(Entry::Separator);
        }
        entries.extend([
            Entry::Items(vec![
                command("+Note", MenuAction::NewNote, true),
                command("+Log", MenuAction::NewLogNote, true),
                command("+File", MenuAction::NewFileNote, true),
            ]),
            Entry::Separator,
        ]);
        if let Some((_, columns)) = spec.table {
            entries.extend([
                item("Add row", MenuAction::AddRow, true),
                item("Delete row", MenuAction::DeleteRow, true),
                item("Add column", MenuAction::AddColumn, true),
                item("Delete column", MenuAction::DeleteColumn, columns > 1),
                Entry::Separator,
            ]);
        }
        entries.extend([
            delete_item(spec.delete.as_deref()),
            Entry::Separator,
            canvas_row(),
            scratch_row(spec.colors.scratch_shown),
            Entry::Separator,
            Entry::Items(vec![
                command("To note (linked)", MenuAction::ExtractParagraphLinked, true),
                command(
                    "To note (unlinked)",
                    MenuAction::ExtractParagraphUnlinked,
                    true,
                ),
            ]),
            item("New linked note", MenuAction::NewLinkedNote, true),
            item("Cut", MenuAction::Cut, spec.can_copy),
            item("Copy", MenuAction::Copy, spec.can_copy),
            item("Paste", MenuAction::Paste, spec.can_paste),
        ]);
        if spec.can_copy {
            entries.extend([
                Entry::Items(vec![
                    command(
                        "Create new note",
                        MenuAction::NoteFromSelection { linked: false },
                        true,
                    ),
                    command(
                        "Create new linked note",
                        MenuAction::NoteFromSelection { linked: true },
                        true,
                    ),
                ]),
                Entry::Separator,
            ]);
        }
        entries.extend([
            item("Open…", MenuAction::Open, true),
            item("Help", MenuAction::Help, true),
            item("Settings", MenuAction::Settings, true),
        ]);
        Self::place(entries, Vec::new(), x, y, width, height, m)
    }

    /// A menu of `offered` entries, and `more` found only by typing, with
    /// its top-left corner at (`x`, `y`), moved as needed to fit in a
    /// `width`×`height` window.
    fn place(
        offered: Vec<Entry>,
        more: Vec<Entry>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        m: &Metrics,
    ) -> Self {
        let mut menu = Self {
            entries: Vec::new(),
            offered,
            more,
            filter: String::new(),
            palette: false,
            at: (x, y, width, height),
            rect: Rect::default(),
            hover: None,
            pointer: None,
            subs: Vec::new(),
            open: None,
            in_sub: false,
            columns: 0,
        };
        menu.lay_out(m);
        menu
    }

    /// The command palette: every command `menu` offers or finds by
    /// typing, one a row, centred at the top of the window like a picker,
    /// with a line for what is typed.
    pub fn palette(menu: Menu, m: &Metrics) -> Self {
        let (_, _, width, height) = menu.at;
        let rows = |entries: Vec<Entry>| {
            entries.into_iter().flat_map(|entry| match entry {
                Entry::Items(items) if is_submenu_row(&items) => Vec::new(),
                Entry::Items(items) if splits(&items) => {
                    items.into_iter().map(|i| Entry::Items(vec![i])).collect()
                }
                Entry::Items(items) => vec![Entry::Items(items)],
                Entry::Separator => Vec::new(),
            })
        };
        let mut offered: Vec<Entry> = rows(menu.offered).chain(rows(menu.more)).collect();
        // A command in both lists once.
        let mut seen = Vec::new();
        offered.retain(|entry| match entry {
            Entry::Items(items) if items.len() == 1 => {
                let new = !seen.contains(&items[0].action);
                seen.push(items[0].action.clone());
                new
            }
            _ => true,
        });
        let w = m.px(PICKER_WIDTH).min(width);
        let mut palette = Self {
            palette: true,
            ..Self::place(offered, Vec::new(), 0.0, 0.0, width, height, m)
        };
        palette.at = (((width - w) / 2.0).round(), m.px(PICKER_TOP), width, height);
        palette.lay_out(m);
        palette.select_first();
        palette
    }

    /// Sets every command's key hint from the active keybindings, so the
    /// menus say what the keys do.
    pub fn set_key_hints(&mut self, keys: &notegraph_core::settings::KeyBindings) {
        fn hints(entries: &mut [Entry], keys: &notegraph_core::settings::KeyBindings) {
            for entry in entries.iter_mut() {
                if let Entry::Items(items) = entry {
                    for item in items.iter_mut() {
                        item.hint = crate::keymap::key_for_keys(&item.action, keys);
                    }
                }
            }
        }
        hints(&mut self.entries, keys);
        hints(&mut self.offered, keys);
        hints(&mut self.more, keys);
        for sub in &mut self.subs {
            sub.set_key_hints(keys);
        }
    }

    /// Shows the entries for what is typed, sized and placed to fit.
    fn lay_out(&mut self, m: &Metrics) {
        self.entries = self.shown();
        let widest = |entries: &[Entry]| {
            entries
                .iter()
                .map(|e| match e {
                    Entry::Items(items) => row_columns(items),
                    Entry::Separator => 0,
                })
                .max()
                .unwrap_or(0)
        };
        // As wide as the full menu, so typing does not narrow it.
        let columns = widest(&self.entries).max(widest(&self.offered));
        let (x, y, width, height) = self.at;
        let least = match self.palette {
            true => m.px(PICKER_WIDTH),
            false => m.px(MENU_MIN_WIDTH),
        };
        let w = (columns as f32 * m.advance() + 2.0 * m.px(MENU_PAD_X)).max(least);
        let w = w.min(width);
        self.columns = ((w - 2.0 * m.px(MENU_PAD_X)) / m.advance()).max(1.0) as usize;
        let h: f32 =
            self.entries.iter().map(|e| entry_height(e, m)).sum::<f32>() + 2.0 * m.px(MENU_PAD_Y);
        self.rect = Rect {
            x: x.min(width - w).max(0.0),
            y: y.min(height - h).max(0.0),
            w,
            h: h.min(height),
        };
        self.place_subs(m);
    }

    /// Puts each submenu beside its row: to the right, or to the left
    /// where the window has no room on the right.
    fn place_subs(&mut self, m: &Metrics) {
        let (_, _, width, height) = self.at;
        let mut top = self.rect.y + m.px(MENU_PAD_Y);
        let mut rows = Vec::new();
        for entry in &self.entries {
            if let Entry::Items(items) = entry {
                if let Some(MenuAction::Submenu(i)) = items.first().map(|i| &i.action) {
                    rows.push((*i, top));
                }
            }
            top += entry_height(entry, m);
        }
        let overlap = border_width(m);
        for (i, top) in rows {
            let parent = self.rect;
            let Some(sub) = self.subs.get_mut(i) else {
                continue;
            };
            let y = top - m.px(MENU_PAD_Y) - overlap;
            sub.at = (parent.right() - overlap, y, width, height);
            sub.lay_out(m);
            if parent.right() - overlap + sub.rect.w > width {
                sub.at.0 = (parent.x - sub.rect.w + overlap).max(0.0);
                sub.lay_out(m);
            }
        }
    }

    /// Gives the menu `subs`, expanded from rows labelled `names` at its
    /// end; typing in it finds their commands too.
    fn with_subs(mut self, subs: Vec<(&str, Menu)>, m: &Metrics) -> Self {
        if subs.is_empty() {
            return self;
        }
        self.offered.push(Entry::Separator);
        for (i, (name, sub)) in subs.into_iter().enumerate() {
            self.offered.push(Entry::Items(vec![Item {
                label: name.to_owned(),
                hint: SUBMENU_HINT.to_owned(),
                action: MenuAction::Submenu(i),
                enabled: true,
                swatch: None,
            }]));
            self.more.extend(sub.offered.iter().cloned());
            self.subs.push(sub);
        }
        self.lay_out(m);
        self
    }

    /// The expanded submenu, if the keys move through it.
    fn focused_sub(&mut self) -> Option<&mut Menu> {
        let open = self.open.filter(|_| self.in_sub)?;
        self.subs.get_mut(open)
    }

    /// Expands submenu `i`; `focus` moves the keys into it, at its first
    /// command.
    fn open_sub(&mut self, i: usize, focus: bool) {
        self.open = Some(i);
        self.in_sub = focus;
        if let Some(sub) = self.subs.get_mut(i) {
            if focus {
                sub.select_first();
            } else {
                sub.hover = None;
            }
        }
    }

    /// Folds the expanded submenu. Returns whether one was.
    pub fn close_sub(&mut self) -> bool {
        self.in_sub = false;
        self.open.take().is_some()
    }

    /// The submenu the chosen command expands, if it is one.
    fn chosen_sub(&self) -> Option<usize> {
        match self.action(self.hover?)? {
            MenuAction::Submenu(i) => Some(i),
            _ => None,
        }
    }

    /// Right: along the row, or into the submenu chosen.
    pub fn right(&mut self) {
        if let Some(sub) = self.focused_sub() {
            sub.move_items(1, false);
        } else if let Some(i) = self.chosen_sub() {
            self.open_sub(i, true);
        } else {
            self.move_items(1, false);
        }
    }

    /// Left: along the row, or out of a submenu at its row's start.
    pub fn left(&mut self) {
        if let Some(sub) = self.focused_sub() {
            if !sub.move_items(-1, false) {
                self.close_sub();
            }
        } else {
            self.move_items(-1, false);
        }
    }

    /// Enter: the command chosen to run, or, on a submenu's row, into it.
    pub fn enter(&mut self) -> Option<MenuAction> {
        if let Some(i) = self.chosen_sub().filter(|_| !self.in_sub) {
            self.open_sub(i, true);
            return None;
        }
        self.hovered()
    }

    /// What a click at (`x`, `y`) does.
    pub fn click(&mut self, x: f32, y: f32, m: &Metrics) -> Click {
        if let Some(sub) = self.open.and_then(|i| self.subs.get(i)) {
            if sub.rect.contains(x, y) {
                return match sub.item_at(x, y, m).and_then(|i| sub.action(i)) {
                    Some(action) => Click::Run(action),
                    None => Click::Stay,
                };
            }
        }
        if !self.rect.contains(x, y) {
            return Click::Close;
        }
        match self.item_at(x, y, m).and_then(|i| self.action(i)) {
            Some(MenuAction::Submenu(i)) => {
                self.open_sub(i, false);
                Click::Stay
            }
            Some(action) => Click::Run(action),
            None => Click::Stay,
        }
    }

    /// The entries shown: those offered until something is typed (always
    /// below a line for it in the palette), then the line typed and every
    /// row, offered or not, with a command it finds.
    fn shown(&self) -> Vec<Entry> {
        let line = || {
            Entry::Items(vec![Item {
                label: self.filter.clone(),
                hint: String::new(),
                action: MenuAction::Help,
                enabled: false,
                swatch: None,
            }])
        };
        if self.filter.is_empty() {
            let mut entries = self.offered.clone();
            if self.palette {
                entries.splice(0..0, [line(), Entry::Separator]);
            }
            return entries;
        }
        let found = self
            .offered
            .iter()
            .chain(&self.more)
            .filter(|entry| match entry {
                Entry::Items(items) => {
                    !is_submenu_row(items) && row_finds(items, &self.filter).is_some()
                }
                Entry::Separator => false,
            })
            .cloned();
        let mut entries = vec![line(), Entry::Separator];
        let mut actions = Vec::new();
        for entry in found {
            // A row in both lists once.
            if let Entry::Items(items) = &entry {
                let key: Vec<_> = items.iter().map(|i| i.action.clone()).collect();
                if actions.contains(&key) {
                    continue;
                }
                actions.push(key);
            }
            entries.push(entry);
        }
        entries
    }

    /// Whether a line for what is typed shows at the top.
    fn has_line(&self) -> bool {
        self.palette || !self.filter.is_empty()
    }

    /// Types `text` into what the menu finds commands by, choosing the
    /// first command found.
    pub fn type_text(&mut self, text: &str, m: &Metrics) {
        if text.chars().any(char::is_control) {
            return;
        }
        self.close_sub();
        self.filter.push_str(text);
        self.refind(m);
    }

    /// Deletes the last character typed. Returns whether there was one.
    pub fn backspace(&mut self, m: &Metrics) -> bool {
        if self.filter.pop().is_none() {
            return false;
        }
        self.refind(m);
        true
    }

    /// Forgets what was typed. Returns whether anything was.
    pub fn clear_filter(&mut self, m: &Metrics) -> bool {
        if self.filter.is_empty() {
            return false;
        }
        self.filter.clear();
        self.refind(m);
        true
    }

    fn refind(&mut self, m: &Metrics) {
        self.lay_out(m);
        self.hover = None;
        if self.filter.is_empty() {
            if self.palette {
                self.select_first();
            }
            return;
        }
        // The first command found, not just the first in its row.
        let found = self
            .commands()
            .enumerate()
            .find(|(_, (row, item, _))| {
                let Entry::Items(items) = &self.entries[*row] else {
                    return false;
                };
                item.enabled && finds(&self.filter, &item_text(items, item))
            })
            .map(|(i, _)| i);
        self.hover = found;
    }

    /// Chooses the first command, as when the menu opens from the
    /// keyboard.
    pub fn select_first(&mut self) {
        let first = self.enabled().next().map(|(i, _)| i);
        self.hover = first;
    }

    /// The enabled commands, by menu order, with their rows.
    fn enabled(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.commands()
            .enumerate()
            .filter(|(_, (_, item, _))| item.enabled)
            .map(|(i, (row, _, _))| (i, row))
    }

    /// Moves the choice `rows` rows down (up if negative), to the command
    /// as far along its row as the one chosen, or as near as there is.
    pub fn move_rows(&mut self, rows: i32) {
        if let Some(sub) = self.focused_sub() {
            sub.move_rows(rows);
            return;
        }
        let enabled: Vec<(usize, usize)> = self.enabled().collect();
        let Some(&(_, last_row)) = enabled.last() else {
            return;
        };
        let mut row_list: Vec<usize> = enabled.iter().map(|&(_, r)| r).collect();
        row_list.dedup();
        let Some(current) = self.hover.filter(|h| enabled.iter().any(|&(i, _)| i == *h)) else {
            let pick = if rows >= 0 {
                enabled.first()
            } else {
                enabled.last()
            };
            self.hover = pick.map(|&(i, _)| i);
            return;
        };
        let row = enabled
            .iter()
            .find(|&&(i, _)| i == current)
            .map_or(last_row, |&(_, r)| r);
        let in_row = |row: usize| {
            enabled
                .iter()
                .filter(move |&&(_, r)| r == row)
                .map(|&(i, _)| i)
        };
        let along = in_row(row).position(|i| i == current).unwrap_or(0);
        let at = row_list.iter().position(|&r| r == row).unwrap_or(0) as i32;
        let to = (at + rows).clamp(0, row_list.len() as i32 - 1) as usize;
        let target: Vec<usize> = in_row(row_list[to]).collect();
        self.hover = target.get(along.min(target.len() - 1)).copied();
    }

    /// Moves the choice `steps` commands along (back if negative):
    /// within its row, or, `across` rows, through every command, round
    /// from the last to the first. Returns whether the choice moved.
    pub fn move_items(&mut self, steps: i32, across: bool) -> bool {
        if let Some(sub) = self.focused_sub() {
            return sub.move_items(steps, across);
        }
        let enabled: Vec<(usize, usize)> = self.enabled().collect();
        if enabled.is_empty() {
            return false;
        }
        let Some(at) = self
            .hover
            .and_then(|h| enabled.iter().position(|&(i, _)| i == h))
        else {
            self.move_rows(steps);
            return self.hover.is_some();
        };
        let to = if across {
            (at as i32 + steps).rem_euclid(enabled.len() as i32) as usize
        } else {
            let row = enabled[at].1;
            let to = (at as i32 + steps).clamp(0, enabled.len() as i32 - 1) as usize;
            if enabled[to].1 == row {
                to
            } else {
                at
            }
        };
        self.hover = Some(enabled[to].0);
        to != at
    }

    /// Notes the pointer is at `at` as the menu opens: it chooses
    /// nothing until it moves.
    pub fn with_pointer(mut self, at: (f32, f32)) -> Self {
        self.pointer = Some(at);
        self
    }

    /// Follows the pointer to (`x`, `y`): the command under it is chosen,
    /// once it has moved, so a choice made with keys stays until then.
    /// Returns whether that changed anything.
    pub fn point(&mut self, x: f32, y: f32, m: &Metrics) -> bool {
        if self.pointer.replace((x, y)).is_none_or(|was| was == (x, y)) {
            return false;
        }
        if let Some(sub) = self.open.and_then(|i| self.subs.get_mut(i)) {
            if sub.rect.contains(x, y) {
                self.in_sub = true;
                let item = sub.item_at(x, y, m);
                return sub.set_hover(item);
            }
            if self.in_sub && !self.rect.contains(x, y) {
                // Off both: nothing chosen, the submenu kept open.
                return sub.set_hover(None);
            }
        }
        self.in_sub = false;
        let item = self.item_at(x, y, m);
        let changed = self.set_hover(item);
        match item.and_then(|i| self.action(i)) {
            Some(MenuAction::Submenu(i)) if self.open != Some(i) => {
                self.open_sub(i, false);
                true
            }
            Some(MenuAction::Submenu(_)) => changed,
            // Another command of this menu folds the submenu.
            Some(_) => self.close_sub() || changed,
            None => changed,
        }
    }

    /// The canvas view's menu, for the innermost of what is where it
    /// opened: a note or label (recolor it, `colors`; pin or unpin and
    /// delete the `note`), then the group there (recolor, name, give a
    /// background to or delete it), then the map (start a note, draw a
    /// group (`grouping`, in the overview), find a note, size the notes
    /// (given their current `sizes`, width and height in percent; no
    /// height in the overview, which ignores it), pick the background,
    /// unlink the canvas, for a linked one (`colors.unlink`), open a
    /// file, help and settings). The others are submenus at its
    /// end, "Group ›" and "Map ›", and typing finds their commands too.
    #[allow(clippy::too_many_arguments)]
    pub fn map(
        colors: &ColorChoices,
        note: Option<MapNote>,
        sizes: Option<(f32, Option<f32>)>,
        grouping: bool,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        m: &Metrics,
    ) -> Self {
        let command = |label: &str, action| command(label, action, true);
        let item = |label: &str, action| Entry::Items(vec![command(label, action)]);
        // What the background offers; elsewhere, found by typing.
        let mut new = vec![
            command("+Note", MenuAction::NewNote),
            command("+Log", MenuAction::NewLogNote),
            command("+File", MenuAction::NewFileNote),
        ];
        if grouping {
            new.push(command("+Group", MenuAction::AddGroup));
        }
        let mut background = vec![
            Entry::Items(vec![
                command("Index", MenuAction::Index),
                command("Checklist", MenuAction::Checklist),
            ]),
            Entry::Separator,
            Entry::Items(new),
            Entry::Separator,
        ];
        if let Some((width, height)) = sizes {
            background.push(size_row(
                "Width: ",
                width,
                &NOTE_WIDTHS,
                MenuAction::NoteWidth,
            ));
            if let Some(height) = height {
                background.push(size_row(
                    "Height:",
                    height,
                    &NOTE_HEIGHTS,
                    MenuAction::NoteHeight,
                ));
            }
        }
        background.extend([item("Background…", MenuAction::Background), canvas_row()]);
        if colors.on_scratch {
            background.extend([
                item("Open in new window", MenuAction::OpenCanvasWindow),
                scratch_row(true),
            ]);
        } else if colors.unlink {
            background.extend([
                item("Open in new window", MenuAction::OpenCanvasWindow),
                item("Unlink canvas", MenuAction::UnlinkCanvas),
            ]);
        }
        if !colors.on_scratch {
            background.push(scratch_row(colors.scratch_shown));
        }
        background.extend([
            item("Open…", MenuAction::Open),
            item("Help", MenuAction::Help),
            item("Settings", MenuAction::Settings),
        ]);
        // The menus for what is there, the innermost first: the note
        // or label, the group it is in, the map.
        let mut menus: Vec<(&str, Vec<Entry>)> = Vec::new();
        let mut first = Vec::new();
        if let Some(color) = &colors.note {
            first.push(color_row(color.as_deref(), MenuAction::NoteColor));
        }
        if let Some(color) = &colors.link {
            first.push(color_row(color.as_deref(), MenuAction::LinkColor));
        }
        if let Some(note) = note {
            let pin = match note.pinned {
                false => item("Pin", MenuAction::Pin),
                true => item("Unpin", MenuAction::Unpin),
            };
            first.push(border_row(note.border, MenuAction::NoteBorder));
            // "Reset" beside "Resize", once there is a size to reset.
            let mut resize = vec![command("Resize", MenuAction::ResizeNote)];
            if note.resized {
                resize.push(command("Reset", MenuAction::ResetSize));
            }
            first.extend([pin, Entry::Items(resize), delete_item(Some(note.title))]);
        }
        if !first.is_empty() {
            first.push(Entry::Separator);
            first.push(canvas_row());
            first.push(Entry::Separator);
            first.push(item("Settings", MenuAction::Settings));
            menus.push(("", first));
        }
        if let Some(color) = &colors.group {
            menus.push((
                "Group",
                vec![
                    color_row(color.as_deref(), MenuAction::GroupColor),
                    kind_row(colors.group_kind.unwrap_or_default()),
                    border_row(colors.group_border.flatten(), MenuAction::GroupBorder),
                    item("Group name…", MenuAction::GroupLabel),
                    item("Group background…", MenuAction::GroupBackground),
                    item("Delete group", MenuAction::DeleteGroup),
                ],
            ));
        }
        menus.push(("Map", background));
        // The innermost is shown; the others expand beside it.
        let mut menus = menus.into_iter();
        let (_, shown) = menus.next().expect("the map's menu is always there");
        let subs = menus
            .map(|(name, entries)| {
                (
                    name,
                    Self::place(entries, Vec::new(), x, y, width, height, m),
                )
            })
            .collect();
        Self::place(shown, Vec::new(), x, y, width, height, m).with_subs(subs, m)
    }

    /// The commands in menu order, each with the row it is in and where
    /// it sits in the row, in columns from the text's left edge.
    fn commands(&self) -> impl Iterator<Item = (usize, &Item, std::ops::Range<usize>)> {
        let mut out = Vec::new();
        for (row, e) in self.entries.iter().enumerate() {
            let Entry::Items(items) = e else {
                continue;
            };
            let bar = row_bar(items).len();
            if let Some(share) = spread(items).then(|| self.share(items)) {
                for (k, item) in items.iter().enumerate() {
                    let len = item.label.chars().count();
                    let start = (k as f32 * share + (share - len as f32) / 2.0).round();
                    let start = start.max(0.0) as usize;
                    out.push((row, item, start..start + len));
                }
                continue;
            }
            if headed_choices(items) {
                // The title, then the choices centred in the space
                // after it, bars between them.
                let title = items[0].label.chars().count();
                let n = items.len() - 1;
                let opts: usize = items[1..]
                    .iter()
                    .map(|i| i.label.chars().count())
                    .sum::<usize>()
                    + ROW_BAR.len() * (n - 1);
                let after = self.columns.saturating_sub(title + 1);
                let mut start = title + 1 + after.saturating_sub(opts) / 2;
                out.push((row, &items[0], 0..title));
                for item in &items[1..] {
                    let len = item.label.chars().count();
                    out.push((row, item, start..start + len));
                    start += len + ROW_BAR.len();
                }
                continue;
            }
            let mut start = 0;
            for item in items {
                let len = item.label.chars().count();
                out.push((row, item, start..start + len));
                start += len + bar;
            }
        }
        out.into_iter()
    }

    /// Columns each command of spread row `items` is given: an equal
    /// part of the menu's width.
    fn share(&self, items: &[Item]) -> f32 {
        let least = items
            .iter()
            .map(|i| i.label.chars().count())
            .max()
            .unwrap_or(1);
        (self.columns as f32 / items.len() as f32).max(least as f32)
    }

    /// The command (by menu order) whose part of a row is at (`x`, `y`),
    /// if it is enabled. A command sharing a row has its half of the bar
    /// beside it.
    pub fn item_at(&self, x: f32, y: f32, m: &Metrics) -> Option<usize> {
        if !self.rect.contains(x, y) {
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
        if let Entry::Items(items) = &self.entries[row] {
            if spread(items) {
                let k = ((col.max(0.0) / self.share(items)) as usize).min(items.len() - 1);
                let first = self.commands().position(|(r, _, _)| r == row)?;
                return items[k].enabled.then_some(first + k);
            }
        }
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

    /// The command chosen (under the pointer, or by keys), if it is
    /// enabled: in the expanded submenu while the choice is there.
    pub fn hovered(&self) -> Option<MenuAction> {
        if self.in_sub {
            if let Some(sub) = self.open.and_then(|i| self.subs.get(i)) {
                return sub.hovered();
            }
        }
        self.action(self.hover?)
            .filter(|a| !matches!(a, MenuAction::Submenu(_)))
    }

    pub fn action(&self, item: usize) -> Option<MenuAction> {
        let (_, item, _) = self.commands().nth(item)?;
        item.enabled.then(|| item.action.clone())
    }

    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, m: &Metrics, theme: &Theme) {
        let r = self.rect;
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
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
            // A spread row's commands each own their share of it.
            let share = match &self.entries[row] {
                Entry::Items(items) if spread(items) => Some(self.share(items)),
                _ => None,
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
            let expanded = matches!(item.action, MenuAction::Submenu(n) if self.open == Some(n));
            if self.hover == Some(i) || expanded {
                let col_x = |c: f32| r.x + pad_x + c * m.advance();
                // The edges of the share the command is in.
                let k = |end: bool| {
                    let share = share.unwrap_or(1.0);
                    ((cols.start as f32 / share).floor() + f32::from(u8::from(end))) * share
                };
                let left = if first {
                    r.x + 1.0
                } else if share.is_some() {
                    col_x(k(false))
                } else {
                    col_x(cols.start as f32 - half_bar)
                };
                let right = if last {
                    r.right() - 1.0
                } else if share.is_some() {
                    col_x(k(true))
                } else {
                    col_x(cols.end as f32 + half_bar)
                };
                let (l, rr) = (left.round() as i32, right.round() as i32);
                canvas.fill_rect(l, top as i32, rr - l, height as i32, theme.selection.0);
            }
            let typed_line = i == 0 && self.has_line();
            let color = if item.enabled || typed_line {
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
            if typed_line {
                // The text cursor, after what is typed.
                let cx = text_x + label.chars().count() as f32 * m.advance();
                let cw = m.px(2.0).round().max(1.0) as i32;
                let ch = m.line_height() as i32;
                canvas.fill_rect(cx.round() as i32, text_top as i32, cw, ch, theme.text.0);
            }
            if let (Some(share), false) = (share, last) {
                // A bar on the boundary with the next share.
                let boundary = ((cols.start as f32 / share).floor() + 1.0) * share;
                let bar_x = r.x + pad_x + (boundary - 0.5) * m.advance();
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    "|",
                    bar_x,
                    text_top,
                    theme.dim.0,
                );
            } else if !last {
                // A choice row's title is followed by a space, its choices
                // by bars.
                let bar = match &self.entries[row] {
                    Entry::Items(items) if headed_choices(items) && first => " ",
                    _ => bar,
                };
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
            // A spread row has no room for keys: the help lists them.
            let hint_room = share.is_none();
            if hint_room && !item.hint.is_empty() && ((first && last) || self.hover == Some(i)) {
                let hint_x = r.x + r.w - pad_x - item.hint.chars().count() as f32 * m.advance();
                let color = theme.dim.0;
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    &item.hint,
                    hint_x,
                    text_top,
                    color,
                );
            }
        }
        canvas.reset_clip();
        if let Some(sub) = self.open.and_then(|i| self.subs.get(i)) {
            sub.draw(canvas, fonts, m, theme);
        }
    }
}

/// Columns a row of commands takes: their labels with bars between, and
/// room for the longest key.
fn row_columns(items: &[Item]) -> usize {
    if spread(items) {
        let longest = items.iter().map(|i| i.label.chars().count()).max();
        return items.len() * (longest.unwrap_or(0) + 2);
    }
    let labels: usize = items.iter().map(|i| i.label.chars().count()).sum();
    let bars = row_bar(items).len() * items.len().saturating_sub(1);
    // A row of several shows the chosen one's key.
    let hints = items
        .iter()
        .filter(|i| !i.hint.is_empty())
        .map(|i| 4 + i.hint.chars().count())
        .max()
        .unwrap_or(0);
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
    /// The column it is listed in, in a picker [in columns](Picker::in_columns).
    pub group: &'static str,
}

impl PickItem {
    /// An item whose value is its label.
    pub fn plain(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            value: label.clone(),
            label,
            group: "",
        }
    }

    /// This item, listed in column `group`.
    pub fn in_group(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }
}

/// A one-line search field over a scrollable list, drawn at the top of
/// the window. Typing filters the list fuzzily, Up/Down select, Tab fills
/// in the top (or selected) suggestion, Enter chooses.
#[derive(Debug, Clone)]
pub struct Picker {
    /// What to type, in italics in the empty field.
    hint: &'static str,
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
    /// Before the typed text when it matches nothing: what Enter does.
    new_text: &'static str,
    /// Whether the list is laid out in columns by the items' groups,
    /// under their names, all scrolled together.
    columns: bool,
    /// A row of two choices between the field and the list, if any.
    switch: Option<Switch>,
}

/// A row of two choices under a [`Picker`]'s field ("Light | Dark"), one
/// always on, which adds its suffix to the value of every item in the
/// groups it applies to.
#[derive(Debug, Clone)]
struct Switch {
    labels: [&'static str; 2],
    suffixes: [&'static str; 2],
    groups: &'static [&'static str],
    on: usize,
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
        // A value with a suffix of the switch turns that side on.
        let mut value = value;
        if let Some(switch) = &mut self.switch {
            for (side, suffix) in switch.suffixes.iter().enumerate() {
                if let Some(base) = value.strip_suffix(suffix) {
                    if self.items.iter().any(|i| i.value == base) {
                        switch.on = side;
                        value = base;
                        break;
                    }
                }
            }
        }
        let Some(item) = self.items.iter().position(|i| i.value == value) else {
            return self;
        };
        self.input = TextBuffer::from_text(&self.items[item].label);
        self.input.apply(EditCommand::SelectAll);
        self.matches = (0..self.items.len()).collect();
        self.selected = Some(item);
        self.scroll = self.row_of(item).saturating_sub(PICKER_ROWS / 2);
        self.scroll_by(0);
        self
    }
}

impl Picker {
    pub fn new(
        hint: &'static str,
        items: Vec<PickItem>,
        free_text: bool,
        no_match: &'static str,
    ) -> Self {
        let mut picker = Self {
            hint,
            input: TextBuffer::new(),
            items,
            matches: Vec::new(),
            selected: None,
            hover: None,
            scroll: 0,
            free_text,
            no_match,
            new_text: "Enter adds",
            columns: false,
            switch: None,
        };
        picker.refilter();
        picker
    }

    /// This picker saying `text` before typed text that matches nothing.
    pub fn with_new_text(mut self, text: &'static str) -> Self {
        self.new_text = text;
        self
    }

    /// This picker with a row of two choices, `labels`, under its field,
    /// the first on: choosing an item in one of `groups` gives its value
    /// with the suffix of the side that is on, from `suffixes`. Set it
    /// before [`Picker::with_value`], which turns on the side of the
    /// value's suffix.
    pub fn with_switch(
        mut self,
        labels: [&'static str; 2],
        suffixes: [&'static str; 2],
        groups: &'static [&'static str],
    ) -> Self {
        self.switch = Some(Switch {
            labels,
            suffixes,
            groups,
            on: 0,
        });
        self
    }

    /// Which side of the switch is on, if the picker has one.
    #[cfg(test)]
    pub fn switch_on(&self) -> Option<usize> {
        self.switch.as_ref().map(|s| s.on)
    }

    /// Turns side `side` of the switch on.
    pub fn set_switch(&mut self, side: usize) {
        if let Some(switch) = &mut self.switch {
            switch.on = side.min(1);
        }
    }

    /// The value choosing `item` gives: its own, with the switch's suffix
    /// if it is in one of the switch's groups.
    fn value_of(&self, item: usize) -> String {
        let item = &self.items[item];
        match &self.switch {
            Some(switch) if switch.groups.contains(&item.group) => {
                format!("{}{}", item.value, switch.suffixes[switch.on])
            }
            _ => item.value.clone(),
        }
    }

    /// This picker with its list in columns, one per group of items in
    /// the order the groups first come, each headed by its name; the
    /// columns scroll together.
    pub fn in_columns(mut self) -> Self {
        self.columns = true;
        self
    }

    /// The list's columns: each group's name and the list positions in
    /// it, best first. One unnamed column unless the picker is in
    /// columns.
    fn column_lists(&self) -> Vec<(&'static str, Vec<usize>)> {
        if !self.columns {
            return vec![("", (0..self.matches.len()).collect())];
        }
        let mut columns: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for item in &self.items {
            if !columns.iter().any(|(name, _)| *name == item.group) {
                columns.push((item.group, Vec::new()));
            }
        }
        for (position, &item) in self.matches.iter().enumerate() {
            let group = self.items[item].group;
            if let Some((_, list)) = columns.iter_mut().find(|(name, _)| *name == group) {
                list.push(position);
            }
        }
        columns
    }

    /// The columns' names, in order.
    #[cfg(test)]
    pub fn column_names(&self) -> Vec<&'static str> {
        self.column_lists()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// The labels listed in column `name`, top to bottom.
    #[cfg(test)]
    pub fn column(&self, name: &str) -> Vec<String> {
        let columns = self.column_lists();
        let list = columns.iter().find(|(n, _)| *n == name);
        list.map(|(_, positions)| {
            let label = |p: &usize| self.items[self.matches[*p]].label.clone();
            positions.iter().map(label).collect()
        })
        .unwrap_or_default()
    }

    /// How many rows the list has: its longest column.
    fn row_count(&self) -> usize {
        self.column_lists()
            .iter()
            .map(|(_, list)| list.len())
            .max()
            .unwrap_or(0)
    }

    /// The row list position `position` is shown on.
    fn row_of(&self, position: usize) -> usize {
        self.column_lists()
            .iter()
            .find_map(|(_, list)| list.iter().position(|p| *p == position))
            .unwrap_or(position)
    }

    /// Rows above the entries: the columns' names.
    fn header_rows(&self) -> usize {
        usize::from(self.columns)
    }

    /// Width of one column, in pixels: room for the longest label or
    /// name; the whole list's for a single column.
    fn column_width(&self, m: &Metrics, list_w: f32) -> f32 {
        if !self.columns {
            return list_w;
        }
        let longest = self
            .items
            .iter()
            .map(|i| i.label.chars().count())
            .chain(self.items.iter().map(|i| i.group.chars().count()))
            .max()
            .unwrap_or(0);
        (longest + 3) as f32 * m.advance()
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
            let row = self.row_of(i);
            if row < self.scroll {
                self.scroll = row;
            } else if row >= self.scroll + PICKER_ROWS {
                self.scroll = row + 1 - PICKER_ROWS;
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
            return Some(Choice::Item(self.value_of(item)));
        }
        if !self.free_text {
            return None;
        }
        let typed = self.text().trim();
        let known = self
            .items
            .iter()
            .position(|item| !typed.is_empty() && item.label.eq_ignore_ascii_case(typed));
        Some(match known {
            Some(item) => Choice::Item(self.value_of(item)),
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
        self.matches.get(index).map(|&item| self.value_of(item))
    }

    /// Scrolls the list by `rows`, every column together.
    pub fn scroll_by(&mut self, rows: i32) {
        let max = self.row_count().saturating_sub(PICKER_ROWS);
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

    /// The height of the switch row under the field: none without one.
    fn switch_height(&self, m: &Metrics) -> f32 {
        if self.switch.is_some() {
            Self::row_height(m) + 2.0 * m.px(MENU_PAD_Y) - 1.0
        } else {
            0.0
        }
    }

    /// The switch row, if any, and where its text starts.
    fn switch_rect(&self, width: f32, height: f32, m: &Metrics) -> Option<(Rect, f32)> {
        self.switch.as_ref()?;
        let (field, _) = self.rects(width, height, m);
        let row = Rect {
            y: field.y + field.h - 1.0,
            h: self.switch_height(m) + 1.0,
            ..field
        };
        // Left aligned with the field's text.
        Some((row, row.x + m.px(PICKER_PAD)))
    }

    /// The side of the switch at (`x`, `y`): the half of its row on that
    /// side of the bar.
    pub fn switch_at(&self, x: f32, y: f32, width: f32, height: f32, m: &Metrics) -> Option<usize> {
        let (row, start) = self.switch_rect(width, height, m)?;
        if !row.contains(x, y) {
            return None;
        }
        let switch = self.switch.as_ref()?;
        let bar = start + (switch.labels[0].chars().count() as f32 + 1.5) * m.advance();
        Some(usize::from(x >= bar))
    }

    /// The input field and the list below it (below the switch, if any).
    fn rects(&self, width: f32, height: f32, m: &Metrics) -> (Rect, Rect) {
        let margin = m.px(PADDING);
        let columns = self.column_lists().len() as f32;
        let wide = 2.0 * m.px(PICKER_PAD) + columns * self.column_width(m, 0.0);
        let w = m
            .px(PICKER_WIDTH)
            .max(wide)
            .min(width - 2.0 * margin)
            .max(1.0);
        let field = Rect {
            x: ((width - w) / 2.0).floor(),
            y: m.px(PICKER_TOP),
            w,
            h: m.line_height() + 2.0 * m.px(PICKER_PAD),
        };
        let rows = self.row_count().clamp(1, PICKER_ROWS) + self.header_rows();
        let list_top = field.y + field.h - 1.0 + self.switch_height(m);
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
        let switch = self.switch_rect(width, height, m);
        field.contains(x, y) || list.contains(x, y) || switch.is_some_and(|(r, _)| r.contains(x, y))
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
        let row = (offset / Self::row_height(m)) as usize;
        let row = row.checked_sub(self.header_rows())?;
        if row >= PICKER_ROWS {
            return None;
        }
        let column_w = self.column_width(m, list.w);
        let column = ((x - list.x - m.px(PICKER_PAD)).max(0.0) / column_w) as usize;
        let columns = self.column_lists();
        let (_, list) = columns.get(column)?;
        list.get(self.scroll + row).copied()
    }

    /// Draws the switch row, if any: its two labels from the left, a bar
    /// between, the one on highlighted.
    fn draw_switch(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
    ) {
        let (Some(switch), Some((row, start))) = (&self.switch, self.switch_rect(width, height, m))
        else {
            return;
        };
        let (x, y, w, h) = (row.x as i32, row.y as i32, row.w as i32, row.h as i32);
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
        let top = row.y + (row.h - m.line_height()) / 2.0;
        let pad = m.px(MENU_PAD_Y * 2.0);
        let mut left = start;
        for (side, label) in switch.labels.iter().enumerate() {
            let label_w = label.chars().count() as f32 * m.advance();
            let color = if side == switch.on {
                canvas.fill_rect(
                    (left - pad) as i32,
                    (top - m.px(MENU_PAD_Y)) as i32,
                    (label_w + 2.0 * pad) as i32,
                    (m.line_height() + 2.0 * m.px(MENU_PAD_Y)) as i32,
                    theme.selection.0,
                );
                theme.text.0
            } else {
                theme.dim.0
            };
            draw_chars(canvas, &mut fonts.regular, m, label, left, top, color);
            left += label_w;
            if side == 0 {
                draw_chars(canvas, &mut fonts.regular, m, " | ", left, top, theme.dim.0);
                left += 3.0 * m.advance();
            }
        }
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
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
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
        let column_w = self.column_width(m, list.w);
        let headed = self.header_rows() as f32 * row_h;
        let column_chars = if self.columns {
            ((column_w / m.advance()) as usize).saturating_sub(1).max(1)
        } else {
            max_chars
        };
        for (column, (name, positions)) in self.column_lists().into_iter().enumerate() {
            let left = list.x + pad + column as f32 * column_w;
            if self.columns {
                draw_chars(
                    canvas,
                    fonts.face(Face::Italic),
                    m,
                    &truncate(name, column_chars),
                    left,
                    list_top + m.px(MENU_PAD_Y),
                    theme.dim.0,
                );
            }
            let shown = positions.iter().skip(self.scroll).take(PICKER_ROWS);
            for (row, &index) in shown.enumerate() {
                let item = self.matches[index];
                let top = list_top + headed + row as f32 * row_h;
                if self.selected == Some(index) || self.hover == Some(index) {
                    let (sx, sw) = if self.columns {
                        ((left - pad / 2.0) as i32, column_w as i32)
                    } else {
                        (x + 1, w - 2)
                    };
                    canvas.fill_rect(sx, top as i32, sw, row_h as i32, theme.selection.0);
                }
                let label = truncate(&self.items[item].label, column_chars);
                let text_top = top + m.px(MENU_PAD_Y);
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    &label,
                    left,
                    text_top,
                    theme.text.0,
                );
            }
        }
        let rows = self.row_count();
        if rows > PICKER_ROWS {
            let list_top = list_top + headed;
            let track = PICKER_ROWS as f32 * row_h;
            let thumb_h = (track * PICKER_ROWS as f32 / rows as f32).max(m.px(8.0));
            let max_scroll = (rows - PICKER_ROWS) as f32;
            let thumb_y = list_top + (track - thumb_h) * self.scroll as f32 / max_scroll;
            let bar_w = m.px(SCROLLBAR_WIDTH).max(1.0);
            let bar_x = list.x + list.w - bar_w - m.px(3.0);
            draw_thumb(
                canvas,
                (bar_x as i32, thumb_y as i32, bar_w as i32, thumb_h as i32),
                theme.border.0,
                theme.background.0,
                BorderTheme::Square,
                m,
            );
        }
        canvas.reset_clip();
        self.draw_switch(canvas, fonts, m, theme, (width, height));

        let (x, y, w, h) = (
            field.x as i32,
            field.y as i32,
            field.w as i32,
            field.h as i32,
        );
        canvas.fill_rect(x, y, w, h, theme.background.0);
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
        canvas.set_clip(x, y, w, h);
        let text_top = field.y + pad;
        let text_x = field.x + pad;
        if !self.hint.is_empty() && self.text().is_empty() {
            let max = ((field.right() - pad - text_x) / m.advance()).max(1.0) as usize;
            // Just after the cursor, so the cursor stays visible.
            draw_chars(
                canvas,
                fonts.face(Face::Italic),
                m,
                &truncate(self.hint, max),
                text_x + m.px(3.0),
                text_top,
                theme.dim.0,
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

/// One item in a [`ListPicker`]: what is listed and what choosing or
/// acting on it gives.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem<T> {
    pub label: String,
    pub payload: T,
}

impl<T> ListItem<T> {
    /// An item listed as `label`, carrying `payload`.
    pub fn new(label: impl Into<String>, payload: T) -> Self {
        Self {
            label: label.into(),
            payload,
        }
    }
}

/// A key press in a [`ListPicker`], as the app translates the window's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListKey {
    /// Enter: choose the highlighted item.
    Enter,
    /// Escape: close without choosing.
    Escape,
    /// The per-item action key, when the picker has one (see
    /// [`ListPicker::with_action`]): act on the highlighted item.
    Action,
    /// Any other key, as an editing command: into the filter field, or
    /// Up/Down to move the highlight.
    Edit(EditCommand),
}

/// What a key press did in a [`ListPicker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListOutcome<T> {
    /// Enter chose the highlighted item.
    Chosen(T),
    /// The action key acted on the highlighted item, keeping the list open.
    Action(T),
    /// Escape closed the picker.
    Closed,
    /// The key went into the filter or moved the highlight.
    Stay,
}

/// A reusable fuzzy-filtered list over the editors, for views that list
/// things (the index switcher, the global checklist): a filter field at
/// the top of the window over a scrollable single-column list. Typing
/// filters the list fuzzily ([`fuzzy`]), Up/Down move the highlight with
/// wrap-around, Enter chooses the highlighted item, Escape closes, and
/// the optional action key acts on it without closing. The items are
/// built when the picker opens and dropped when it closes: no cached
/// global list.
#[derive(Debug, Clone)]
pub struct ListPicker<T> {
    /// What to type, in italics in the empty field.
    hint: &'static str,
    /// What the action key does, shown at the right of the field; `None`
    /// when the picker has no action key.
    action_hint: Option<&'static str>,
    input: TextBuffer,
    /// The items, built on open and dropped on close.
    items: Vec<ListItem<T>>,
    /// Indices into `items` that match the input, best first.
    matches: Vec<usize>,
    /// Position in `matches` of the highlighted item.
    selected: usize,
    /// First position of `matches` shown.
    scroll: usize,
}

impl<T: Clone> ListPicker<T> {
    /// A picker listing `items`, with `hint` in the empty field.
    pub fn new(hint: &'static str, items: Vec<ListItem<T>>) -> Self {
        let mut picker = Self {
            hint,
            action_hint: None,
            input: TextBuffer::new(),
            items,
            matches: Vec::new(),
            selected: 0,
            scroll: 0,
        };
        picker.refilter();
        picker
    }

    /// This picker with a per-item action key, labelled `hint` at the
    /// right of the field (e.g. "Space toggles").
    pub fn with_action(mut self, hint: &'static str) -> Self {
        self.action_hint = Some(hint);
        self
    }

    /// The filter field's text.
    pub fn text(&self) -> &str {
        self.input.line(0)
    }

    /// The labels listed, best first.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<&str> {
        self.matches
            .iter()
            .map(|&i| self.items[i].label.as_str())
            .collect()
    }

    /// The highlighted item's label and payload.
    pub fn selected(&self) -> Option<(&str, &T)> {
        let &item = self.matches.get(self.selected)?;
        Some((&self.items[item].label, &self.items[item].payload))
    }

    fn refilter(&mut self) {
        let labels: Vec<&str> = self.items.iter().map(|i| i.label.as_str()).collect();
        self.matches = fuzzy::rank(self.text(), &labels);
        self.selected = 0;
        self.scroll = 0;
    }

    /// Handles one key: Enter chooses the highlighted item, Escape closes,
    /// the action key (if any) acts on it, Up/Down move the highlight with
    /// wrap-around, and any other editing command goes to the filter field.
    pub fn key(&mut self, key: ListKey) -> ListOutcome<T> {
        match key {
            ListKey::Escape => ListOutcome::Closed,
            ListKey::Enter => self
                .matches
                .get(self.selected)
                .map(|&i| ListOutcome::Chosen(self.items[i].payload.clone()))
                .unwrap_or(ListOutcome::Stay),
            ListKey::Action => {
                if self.action_hint.is_some() {
                    self.matches
                        .get(self.selected)
                        .map(|&i| ListOutcome::Action(self.items[i].payload.clone()))
                        .unwrap_or(ListOutcome::Stay)
                } else {
                    ListOutcome::Stay
                }
            }
            ListKey::Edit(EditCommand::Move(Motion::Up)) => {
                self.move_selection(-1);
                ListOutcome::Stay
            }
            ListKey::Edit(EditCommand::Move(Motion::Down)) => {
                self.move_selection(1);
                ListOutcome::Stay
            }
            ListKey::Edit(EditCommand::Newline) => ListOutcome::Stay,
            ListKey::Edit(command) => {
                let before = self.text().to_owned();
                self.input.apply(command);
                if self.text() != before {
                    self.refilter();
                }
                ListOutcome::Stay
            }
        }
    }

    /// Inserts the first line of `text` into the field (a one-line field
    /// keeps only the first line of a multi-line paste).
    pub fn insert(&mut self, text: &str) {
        self.input.insert(text.lines().next().unwrap_or(""));
        self.refilter();
    }

    /// Moves the highlight by `delta` positions, wrapping at both ends.
    fn move_selection(&mut self, delta: i32) {
        if self.matches.is_empty() {
            return;
        }
        let len = self.matches.len() as i64;
        let next = (self.selected as i64 + i64::from(delta)).rem_euclid(len);
        self.selected = next as usize;
        let row = self.selected;
        if row < self.scroll {
            self.scroll = row;
        } else if row >= self.scroll + PICKER_ROWS {
            self.scroll = row + 1 - PICKER_ROWS;
        }
    }

    /// Scrolls the list by `rows`.
    pub fn scroll_by(&mut self, rows: i32) {
        let max = self.matches.len().saturating_sub(PICKER_ROWS);
        self.scroll = (self.scroll as i64 + i64::from(rows)).clamp(0, max as i64) as usize;
    }

    fn row_height(m: &Metrics) -> f32 {
        m.line_height() + 2.0 * m.px(MENU_PAD_Y)
    }

    /// The filter field and the list below it.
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

    /// Whether (`x`, `y`) is over the field or the list.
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
        let row = (offset / Self::row_height(m)) as usize;
        if row >= PICKER_ROWS {
            return None;
        }
        self.matches.get(self.scroll + row).copied()
    }

    /// Highlights list entry `position`, as a click on it would.
    pub fn select(&mut self, position: usize) {
        if self.matches.get(position).is_some() {
            self.selected = position;
        }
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
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
        canvas.set_clip(x + 1, y + 1, w - 2, h - 2);
        let pad = m.px(PICKER_PAD);
        let row_h = Self::row_height(m);
        let max_chars = ((list.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        let list_top = list.y + m.px(MENU_PAD_Y);
        if self.matches.is_empty() {
            let message = truncate("No matches", max_chars);
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &message,
                list.x + pad,
                list_top + m.px(MENU_PAD_Y),
                theme.dim.0,
            );
        }
        for (row, &index) in self
            .matches
            .iter()
            .skip(self.scroll)
            .take(PICKER_ROWS)
            .enumerate()
        {
            let top = list_top + row as f32 * row_h;
            if Some(row) == self.selected.checked_sub(self.scroll) {
                canvas.fill_rect(x + 1, top as i32, w - 2, row_h as i32, theme.selection.0);
            }
            let label = truncate(&self.items[index].label, max_chars);
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &label,
                list.x + pad,
                top + m.px(MENU_PAD_Y),
                theme.text.0,
            );
        }
        if self.matches.len() > PICKER_ROWS {
            let track = PICKER_ROWS as f32 * row_h;
            let thumb_h = (track * PICKER_ROWS as f32 / self.matches.len() as f32).max(m.px(8.0));
            let max_scroll = (self.matches.len() - PICKER_ROWS) as f32;
            let thumb_y = list_top + (track - thumb_h) * self.scroll as f32 / max_scroll;
            let bar_w = m.px(SCROLLBAR_WIDTH).max(1.0);
            let bar_x = list.x + list.w - bar_w - m.px(3.0);
            draw_thumb(
                canvas,
                (bar_x as i32, thumb_y as i32, bar_w as i32, thumb_h as i32),
                theme.border.0,
                theme.background.0,
                BorderTheme::Square,
                m,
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
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
        canvas.set_clip(x, y, w, h);
        let text_top = field.y + pad;
        let text_x = field.x + pad;
        if !self.hint.is_empty() && self.text().is_empty() {
            let max = ((field.right() - pad - text_x) / m.advance()).max(1.0) as usize;
            // Just after the cursor, so the cursor stays visible.
            draw_chars(
                canvas,
                fonts.face(Face::Italic),
                m,
                &truncate(self.hint, max),
                text_x + m.px(3.0),
                text_top,
                theme.dim.0,
            );
        }
        if let Some(hint) = self.action_hint {
            let max = ((field.right() - pad - text_x) / m.advance()).max(1.0) as usize;
            let hint = truncate(hint, max);
            let hint_w = hint.chars().count() as f32 * m.advance();
            draw_chars(
                canvas,
                fonts.face(Face::Italic),
                m,
                &hint,
                (field.right() - pad - hint_w).max(text_x),
                text_top,
                theme.dim.0,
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
    /// An optional middle choice, such as "Keep mine".
    Middle,
}

/// A centred question, such as "Delete this note?", answered with links:
/// Cancel, the confirming action in the important color, and optionally a
/// middle choice between them.
#[derive(Debug, Clone)]
pub struct Confirm {
    lines: Vec<String>,
    confirm_label: &'static str,
    middle_label: Option<&'static str>,
    pub hover: Option<ConfirmButton>,
    /// Where the links were last drawn.
    links: Vec<(ConfirmButton, Rect)>,
    /// The point its box is centred on, kept in the window; else the
    /// window's middle.
    pub centre: Option<(f32, f32)>,
}

impl Confirm {
    pub fn new(lines: Vec<String>, confirm_label: &'static str) -> Self {
        Self::with_middle(lines, confirm_label, None)
    }

    /// A question with a third, middle choice, such as "Keep mine".
    pub fn with_middle(
        lines: Vec<String>,
        confirm_label: &'static str,
        middle_label: Option<&'static str>,
    ) -> Self {
        Self {
            lines,
            confirm_label,
            middle_label,
            hover: None,
            links: Vec::new(),
            centre: None,
        }
    }

    /// The dialog box, sized for its text.
    fn frame(&self, width: f32, height: f32, m: &Metrics) -> Rect {
        let pad = 2.0 * m.px(PICKER_PAD);
        let mut buttons = "Cancel  ".len() + self.confirm_label.len();
        if let Some(middle) = self.middle_label {
            buttons += middle.len() + 2;
        }
        let columns = self
            .lines
            .iter()
            .map(|l| l.chars().count())
            .chain([buttons])
            .max()
            .unwrap_or(0);
        let w = (columns as f32 * m.advance() + 2.0 * pad).min(width);
        let rows = self.lines.len() as f32 + 2.0;
        let h = rows * m.line_height() + 2.0 * pad;
        let (cx, cy) = self.centre.unwrap_or((width / 2.0, height / 2.0));
        Rect {
            x: (cx - w / 2.0).clamp(0.0, (width - w).max(0.0)).round(),
            y: (cy - h / 2.0).clamp(0.0, (height - h).max(0.0)).round(),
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
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            BorderTheme::Square,
            theme.border.0,
        );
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
        let mut links = vec![(
            ConfirmButton::Confirm,
            self.confirm_label,
            theme.important.0,
        )];
        if let Some(middle) = self.middle_label {
            links.push((ConfirmButton::Middle, middle, theme.info.0));
        }
        links.push((ConfirmButton::Cancel, "Cancel", theme.info.0));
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

/// Draws the profiling timings box (see `profile`): `lines` in the
/// window's top right corner, in the status line's colors. Only shown in
/// builds with the `profiling` feature.
pub fn draw_timings(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    lines: &[String],
    width: f32,
) {
    let Some(longest) = lines.iter().map(|l| l.chars().count()).max() else {
        return;
    };
    let pad = m.px(STATUS_PAD);
    let margin = m.px(PADDING);
    let w = (longest + 1) as f32 * m.advance() + 2.0 * pad;
    let h = lines.len() as f32 * m.line_height() + 2.0 * pad;
    let (x, y) = ((width - margin - w).max(0.0), margin);
    canvas.fill_rect(x as i32, y as i32, w as i32, h as i32, theme.text.0);
    let color = theme.background.0;
    for (i, line) in lines.iter().enumerate() {
        let line_y = y + pad + i as f32 * m.line_height();
        draw_chars(canvas, &mut fonts.regular, m, line, x + pad, line_y, color);
    }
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
        let mut picker = Picker::new("pick one", items, false, "None").with_value("b");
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
                MenuAction::Checklist,
                MenuAction::NewNote,
                MenuAction::NewLogNote,
                MenuAction::NewFileNote,
                MenuAction::DeleteNote,
                MenuAction::NewCanvas,
                MenuAction::LinkCanvas,
                MenuAction::ToggleScratchPad,
                MenuAction::ExtractParagraphLinked,
                MenuAction::ExtractParagraphUnlinked,
                MenuAction::NewLinkedNote,
                MenuAction::Cut,
                MenuAction::Copy,
                MenuAction::Paste,
                MenuAction::NoteFromSelection { linked: false },
                MenuAction::NoteFromSelection { linked: true },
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
        let start = table.iter().position(|a| *a == MenuAction::AddRow).unwrap();
        assert_eq!(
            table[start..start + 4],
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
        let copy = row_of(&menu, MenuAction::Copy);
        assert_eq!(
            menu.item_at(x, entry_y(&menu, copy, &m), &m),
            None,
            "Copy is disabled"
        );
        let paste = row_of(&menu, MenuAction::Paste);
        assert!(menu.item_at(x, entry_y(&menu, paste, &m), &m).is_some());
        let separator = menu
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Separator))
            .unwrap();
        assert_eq!(
            menu.item_at(x, entry_y(&menu, separator, &m), &m),
            None,
            "separator"
        );
        assert_eq!(menu.item_at(x, menu.rect.y + menu.rect.h + 5.0, &m), None);
    }

    #[test]
    fn selected_text_offers_new_notes_side_by_side() {
        let m = metrics();
        let menu = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        let row = menu.entries.iter().position(|e| {
            matches!(e, Entry::Items(items)
                if items[0].action == MenuAction::NoteFromSelection { linked: false })
        });
        let Some(Entry::Items(items)) = row.map(|r| &menu.entries[r]) else {
            panic!("no row of new notes");
        };
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Create new note", "Create new linked note"]);
        let plain = Menu::new(
            &MenuSpec {
                can_copy: false,
                ..spec()
            },
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let actions: Vec<_> = (0..plain.commands().count())
            .filter_map(|i| plain.action(i))
            .collect();
        assert!(!actions.contains(&MenuAction::NoteFromSelection { linked: true }));
    }

    #[test]
    fn map_and_index_share_the_top_row_and_new_notes_split_the_next() {
        let m = metrics();
        let menu = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
        let action = |row, col| {
            menu.item_at(at_col(col), entry_y(&menu, row, &m), &m)
                .and_then(|i| menu.action(i))
        };
        // "Map | Index | Checklist" now share the row evenly, each
        // centred in its third.
        let share = menu.columns as f32 / 3.0;
        assert_eq!(action(0, share * 0.5), Some(MenuAction::Map));
        assert_eq!(action(0, share * 1.5), Some(MenuAction::Index));
        assert_eq!(action(0, share * 2.5), Some(MenuAction::Checklist));
        assert!(matches!(menu.entries[1], Entry::Separator));
        // Below, a section of its own: each new note command owns a third
        // of the menu's width, its label centred in it.
        let third = menu.columns as f32 / 3.0;
        let new = [
            MenuAction::NewNote,
            MenuAction::NewLogNote,
            MenuAction::NewFileNote,
        ];
        for (k, expected) in new.iter().enumerate() {
            let k = k as f32;
            assert_eq!(action(2, k * third + 0.5).as_ref(), Some(expected));
            assert_eq!(action(2, (k + 1.0) * third - 0.5).as_ref(), Some(expected));
        }
        assert!(matches!(menu.entries[3], Entry::Separator));
        let cols: Vec<_> = menu
            .commands()
            .filter(|(row, ..)| *row == 2)
            .map(|(_, _, cols)| cols)
            .collect();
        let middle = |c: &std::ops::Range<usize>| (c.start + c.end) as f32 / 2.0;
        for (k, cols) in cols.iter().enumerate() {
            let centre = (k as f32 + 0.5) * third;
            assert!((middle(cols) - centre).abs() <= 1.0, "centred in its third");
        }
        let map = Menu::map(
            &ColorChoices::default(),
            None,
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let rows: Vec<Vec<_>> = (0..3)
            .map(|r| {
                map.commands()
                    .filter(|(row, ..)| *row == r)
                    .map(|(_, item, _)| item.action.clone())
                    .collect()
            })
            .collect();
        assert_eq!(
            rows[0],
            [MenuAction::Index, MenuAction::Checklist],
            "Index and the checklist first on the map"
        );
        assert_eq!(rows[2], new, "then the new notes, split");
    }

    #[test]
    fn the_map_menu_offers_the_file_commands_with_settings_last() {
        let m = metrics();
        let actions = |menu: &Menu| -> Vec<_> {
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect()
        };
        let on_note = Menu::map(
            &ColorChoices::default(),
            Some(MapNote {
                title: "A",
                pinned: false,
                border: None,
                resized: false,
            }),
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        // Only what is for the note: no file commands.
        assert_eq!(
            actions(&on_note),
            [
                MenuAction::NoteBorder(BorderTheme::Rounded),
                MenuAction::NoteBorder(BorderTheme::Square),
                MenuAction::NoteBorder(BorderTheme::Chamfer),
                MenuAction::Pin,
                MenuAction::ResizeNote,
                MenuAction::DeleteNote,
                MenuAction::NewCanvas,
                MenuAction::LinkCanvas,
                MenuAction::Settings,
                MenuAction::Submenu(0)
            ],
            "only what is for the note, and the map menu beside it"
        );
        let pinned = Menu::map(
            &ColorChoices::default(),
            Some(MapNote {
                title: "A",
                pinned: true,
                border: None,
                resized: false,
            }),
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert!(actions(&pinned).contains(&MenuAction::Unpin));
        assert!(!actions(&pinned).contains(&MenuAction::Pin));
        let menu = Menu::map(
            &ColorChoices::default(),
            None,
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert!(
            !actions(&menu).contains(&MenuAction::DeleteNote),
            "not on the background"
        );
        assert_eq!(
            actions(&menu),
            [
                MenuAction::Index,
                MenuAction::Checklist,
                MenuAction::NewNote,
                MenuAction::NewLogNote,
                MenuAction::NewFileNote,
                MenuAction::Background,
                MenuAction::NewCanvas,
                MenuAction::LinkCanvas,
                MenuAction::ToggleScratchPad,
                MenuAction::Open,
                MenuAction::Help,
                MenuAction::Settings,
            ]
        );
        let editor = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        assert_eq!(actions(&editor).last(), Some(&MenuAction::Settings));
    }

    #[test]
    fn a_linked_canvas_has_the_maps_menu_open_in_window_and_unlink() {
        let m = metrics();
        let actions = |menu: &Menu| -> Vec<_> {
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect()
        };
        let linked = ColorChoices {
            unlink: true,
            ..ColorChoices::default()
        };
        for grouping in [false, true] {
            let sizes = Some((100.0, (!grouping).then_some(100.0)));
            let root = Menu::map(
                &ColorChoices::default(),
                None,
                sizes,
                grouping,
                0.0,
                0.0,
                800.0,
                600.0,
                &m,
            );
            let menu = Menu::map(&linked, None, sizes, grouping, 0.0, 0.0, 800.0, 600.0, &m);
            // The root's commands, "Open in new window" and "Unlink
            // canvas" after the canvas row.
            let mut want = actions(&root);
            let at = want
                .iter()
                .position(|a| *a == MenuAction::LinkCanvas)
                .unwrap();
            want.insert(at + 1, MenuAction::OpenCanvasWindow);
            want.insert(at + 2, MenuAction::UnlinkCanvas);
            assert_eq!(actions(&menu), want, "the map's own menu, no submenu");
            assert!(menu.subs.is_empty());
        }
        // On a note there, the note's menu, with the map's beside it.
        let note = || MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized: false,
        };
        let menu = Menu::map(
            &linked,
            Some(note()),
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert!(!actions(&menu).contains(&MenuAction::UnlinkCanvas));
        assert!(!actions(&menu).contains(&MenuAction::OpenCanvasWindow));
        let map = &menu.subs[0];
        assert!(actions(map).contains(&MenuAction::UnlinkCanvas));
        assert!(actions(map).contains(&MenuAction::OpenCanvasWindow));
    }

    #[test]
    fn the_scratch_pad_shows_and_hides_from_the_menus_and_is_never_unlinked() {
        let m = metrics();
        let actions = |menu: &Menu| -> Vec<_> {
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect()
        };
        let label = |menu: &Menu| {
            menu.commands()
                .find(|(_, i, _)| i.action == MenuAction::ToggleScratchPad)
                .map(|(_, i, _)| i.label.clone())
        };
        let map = |colors: &ColorChoices| {
            Menu::map(colors, None, None, false, 0.0, 0.0, 800.0, 600.0, &m)
        };
        let hidden = map(&ColorChoices::default());
        assert_eq!(label(&hidden).as_deref(), Some("Show scratch pad"));
        let shown = ColorChoices {
            scratch_shown: true,
            ..ColorChoices::default()
        };
        assert_eq!(label(&map(&shown)).as_deref(), Some("Hide scratch pad"));
        let on = ColorChoices {
            unlink: true,
            scratch_shown: true,
            on_scratch: true,
            ..ColorChoices::default()
        };
        let menu = map(&on);
        assert!(actions(&menu).contains(&MenuAction::OpenCanvasWindow));
        assert!(!actions(&menu).contains(&MenuAction::UnlinkCanvas));
        assert_eq!(label(&menu).as_deref(), Some("Hide scratch pad"));
        let editor = Menu::new(&spec(), 0.0, 0.0, 800.0, 600.0, &m);
        assert_eq!(label(&editor).as_deref(), Some("Show scratch pad"));
    }

    #[test]
    fn the_note_and_group_menus_offer_their_own_border_theme() {
        let m = crate::view::test_metrics();
        let note = MapNote {
            title: "A",
            pinned: false,
            border: Some(BorderTheme::Square),
            resized: false,
        };
        let colors = ColorChoices {
            note: Some(None),
            ..ColorChoices::default()
        };
        let menu = Menu::map(&colors, Some(note), None, false, 0.0, 0.0, 800.0, 600.0, &m);
        let actions = shown_actions(&menu);
        for theme in BorderTheme::ALL {
            assert!(
                actions.contains(&MenuAction::NoteBorder(theme)),
                "the note menu offers {theme:?}"
            );
        }
        // The group's menu (shown when nothing else is under the
        // pointer) offers its own, with its current one marked.
        let colors = ColorChoices {
            group: Some(None),
            group_kind: Some(GroupKind::Freeform),
            group_border: Some(Some(BorderTheme::Square)),
            ..ColorChoices::default()
        };
        let menu = Menu::map(&colors, None, None, false, 0.0, 0.0, 800.0, 600.0, &m);
        let actions = shown_actions(&menu);
        for theme in BorderTheme::ALL {
            assert!(
                actions.contains(&MenuAction::GroupBorder(theme)),
                "the group menu offers {theme:?}"
            );
        }
        // The row marks the group's current theme in brackets, and offers
        // no way back to the default: a choice always sets the field.
        let Entry::Items(items) = &menu.entries[2] else {
            panic!("the third row is the border row")
        };
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Border:", "rounded", "[square]", "chamfer"]);
    }

    /// The commands `menu` shows, in order.
    fn shown_actions(menu: &Menu) -> Vec<MenuAction> {
        (0..menu.commands().count())
            .filter_map(|i| menu.action(i))
            .collect()
    }

    /// The map's menu on a note, with its color row.
    fn note_menu(m: &Metrics) -> Menu {
        let colors = ColorChoices {
            note: Some(None),
            ..ColorChoices::default()
        };
        let note = MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized: false,
        };
        let sizes = Some((30.0, Some(80.0)));
        Menu::map(&colors, Some(note), sizes, false, 0.0, 0.0, 800.0, 700.0, m)
    }

    #[test]
    fn typing_in_a_menu_finds_its_commands_and_those_of_the_background() {
        let m = metrics();
        let mut menu = note_menu(&m);
        assert!(shown_actions(&menu).contains(&MenuAction::Settings));
        menu.type_text("set", &m);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::Settings),
            "found and chosen"
        );
        assert!(!shown_actions(&menu).contains(&MenuAction::Pin));
        // The line typed comes first, then what it finds.
        assert!(matches!(&menu.entries[0], Entry::Items(items) if items[0].label == "set"));
        // A color by its name, in the row it is in.
        menu.clear_filter(&m);
        menu.type_text("purple", &m);
        assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(Some(6))));
        // Words in any order; a key finds its command.
        menu.clear_filter(&m);
        menu.type_text("width 40", &m);
        assert_eq!(menu.hovered(), Some(MenuAction::NoteWidth(40)));
        menu.clear_filter(&m);
        menu.type_text("ctrl+o", &m);
        assert_eq!(menu.hovered(), Some(MenuAction::Open));
        // Nothing found: nothing to run.
        menu.type_text("zzz", &m);
        assert_eq!(menu.hovered(), None);
        assert!(menu.backspace(&m));
        assert_eq!(menu.filter, "ctrl+ozz");
        assert!(menu.clear_filter(&m));
        assert!(!menu.clear_filter(&m), "nothing typed");
        assert!(!menu.backspace(&m));
        assert_eq!(shown_actions(&menu)[0], MenuAction::NoteColor(None));
    }

    #[test]
    fn keys_choose_by_row_and_along_it() {
        let m = metrics();
        let mut menu = note_menu(&m);
        menu.select_first();
        assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(None)));
        menu.move_items(2, false);
        assert_eq!(menu.hovered(), Some(MenuAction::NoteColor(Some(2))));
        menu.move_items(10, false);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::NoteColor(Some(2))),
            "Left and Right stay in the row"
        );
        menu.move_rows(1);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::NoteBorder(BorderTheme::Chamfer)),
            "as far along as it goes"
        );
        menu.move_rows(1);
        assert_eq!(menu.hovered(), Some(MenuAction::Pin));
        menu.move_rows(1);
        assert_eq!(menu.hovered(), Some(MenuAction::ResizeNote));
        menu.move_rows(1);
        assert_eq!(menu.hovered(), Some(MenuAction::DeleteNote));
        menu.move_rows(5);
        assert_eq!(menu.hovered(), None, "the Map row runs nothing itself");
        assert_eq!(menu.chosen_sub(), Some(0), "stops at the last");
        menu.move_items(1, true);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::NoteColor(None)),
            "Tab goes round"
        );
        menu.move_items(-1, true);
        menu.move_items(-1, true);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::Settings),
            "wraps to the settings row"
        );
        // The pointer takes over once it moves, not before.
        let x = menu.rect.x + 20.0;
        let y = entry_y(&menu, 0, &m);
        menu.point(x, y, &m);
        assert!(menu.point(x + 1.0, y, &m));
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::NoteColor(None)),
            "the pointer takes over"
        );
    }

    /// The map's menu on a note in a group.
    fn note_in_group_menu(m: &Metrics) -> Menu {
        let colors = ColorChoices {
            note: Some(None),
            group: Some(Some("4".into())),
            group_kind: Some(GroupKind::Column),
            ..ColorChoices::default()
        };
        let note = MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized: false,
        };
        Menu::map(
            &colors,
            Some(note),
            None,
            true,
            100.0,
            50.0,
            800.0,
            600.0,
            m,
        )
    }

    /// The row of `menu` running `action`.
    fn row_of(menu: &Menu, action: MenuAction) -> usize {
        menu.entries
            .iter()
            .position(|e| matches!(e, Entry::Items(i) if i.iter().any(|i| i.action == action)))
            .unwrap()
    }

    #[test]
    fn reset_sits_beside_resize_only_for_a_resized_note() {
        let m = metrics();
        let colors = ColorChoices {
            note: Some(None),
            ..ColorChoices::default()
        };
        let menu = |resized| {
            let note = MapNote {
                title: "A",
                pinned: false,
                border: None,
                resized,
            };
            Menu::map(
                &colors,
                Some(note),
                None,
                true,
                100.0,
                50.0,
                800.0,
                600.0,
                &m,
            )
        };
        let plain = menu(false);
        assert!(!shown_actions(&plain).contains(&MenuAction::ResetSize));
        let resized = menu(true);
        assert!(shown_actions(&resized).contains(&MenuAction::ResetSize));
        assert_eq!(
            row_of(&resized, MenuAction::ResetSize),
            row_of(&resized, MenuAction::ResizeNote),
            "on Resize's row"
        );
    }

    #[test]
    fn a_note_in_a_group_has_the_group_and_the_map_as_submenus_beside_it() {
        let m = metrics();
        let mut menu = note_in_group_menu(&m);
        assert_eq!(
            shown_actions(&menu),
            [
                MenuAction::NoteColor(None),
                MenuAction::NoteColor(Some(1)),
                MenuAction::NoteColor(Some(2)),
                MenuAction::NoteColor(Some(3)),
                MenuAction::NoteColor(Some(4)),
                MenuAction::NoteColor(Some(5)),
                MenuAction::NoteColor(Some(6)),
                MenuAction::NoteBorder(BorderTheme::Rounded),
                MenuAction::NoteBorder(BorderTheme::Square),
                MenuAction::NoteBorder(BorderTheme::Chamfer),
                MenuAction::Pin,
                MenuAction::ResizeNote,
                MenuAction::DeleteNote,
                MenuAction::NewCanvas,
                MenuAction::LinkCanvas,
                MenuAction::Settings,
                MenuAction::Submenu(0),
                MenuAction::Submenu(1),
            ]
        );
        let labels: Vec<_> = menu
            .commands()
            .filter(|(_, i, _)| matches!(i.action, MenuAction::Submenu(_)))
            .map(|(_, i, _)| (i.label.clone(), i.hint.clone()))
            .collect();
        assert_eq!(
            labels,
            [
                ("Group".to_owned(), "\u{203a}".to_owned()),
                ("Map".to_owned(), "\u{203a}".to_owned()),
            ]
        );
        // Hovering a submenu's row expands it beside the menu, at its row.
        let x = menu.rect.x + 20.0;
        let group_row = row_of(&menu, MenuAction::Submenu(0));
        menu.point(x, entry_y(&menu, 0, &m), &m);
        menu.point(x, entry_y(&menu, group_row, &m), &m);
        assert_eq!(menu.open, Some(0));
        let sub = menu.subs[0].rect;
        assert!((sub.x - menu.rect.right()).abs() <= border_width(&m) + 0.5);
        assert!(
            (sub.y - (entry_y(&menu, group_row, &m) - m.line_height() / 2.0)).abs()
                < m.line_height()
        );
        assert_eq!(menu.hovered(), None, "the row runs nothing");
        // Its commands are chosen and clicked there.
        let delete = row_of(&menu.subs[0], MenuAction::DeleteGroup);
        let (sx, sy) = (sub.x + 20.0, entry_y(&menu.subs[0], delete, &m));
        menu.point(sx, sy, &m);
        assert_eq!(menu.hovered(), Some(MenuAction::DeleteGroup));
        assert_eq!(menu.click(sx, sy, &m), Click::Run(MenuAction::DeleteGroup));
        // Another of the menu's own rows folds it.
        menu.point(x, entry_y(&menu, row_of(&menu, MenuAction::Pin), &m), &m);
        assert_eq!(menu.open, None);
        assert_eq!(menu.hovered(), Some(MenuAction::Pin));
        // A click on a submenu's row expands it; outside closes.
        let map_row = row_of(&menu, MenuAction::Submenu(1));
        assert_eq!(menu.click(x, entry_y(&menu, map_row, &m), &m), Click::Stay);
        assert_eq!(menu.open, Some(1));
        assert_eq!(menu.click(790.0, 590.0, &m), Click::Close);
    }

    #[test]
    fn keys_go_into_a_submenu_and_back() {
        let m = metrics();
        let mut menu = note_in_group_menu(&m);
        menu.select_first();
        // Color, border, Pin, Resize, Delete, Canvas, Settings, Group ›.
        menu.move_rows(7);
        assert_eq!(menu.chosen_sub(), Some(0));
        menu.right();
        assert_eq!((menu.open, menu.in_sub), (Some(0), true));
        assert_eq!(menu.hovered(), Some(MenuAction::GroupColor(None)));
        menu.right();
        assert_eq!(menu.hovered(), Some(MenuAction::GroupColor(Some(1))));
        menu.move_rows(1);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::GroupKind(GroupKind::Row)),
            "the kind row follows the color row, as far along"
        );
        menu.move_rows(1);
        assert_eq!(
            menu.hovered(),
            Some(MenuAction::GroupBorder(BorderTheme::Square)),
            "then the border row"
        );
        menu.move_rows(1);
        assert_eq!(menu.hovered(), Some(MenuAction::GroupLabel));
        menu.left();
        assert_eq!(menu.open, None, "Left at a row's start goes back");
        assert_eq!(menu.chosen_sub(), Some(0));
        // Enter goes in too; Esc's part is to fold it.
        assert_eq!(menu.enter(), None);
        assert!(menu.in_sub);
        menu.move_rows(5);
        assert_eq!(menu.enter(), Some(MenuAction::DeleteGroup));
        assert!(menu.close_sub());
        assert!(!menu.close_sub());
        // Typing finds every level's commands, not the submenu rows.
        menu.type_text("settings", &m);
        assert_eq!(menu.hovered(), Some(MenuAction::Settings));
        menu.clear_filter(&m);
        menu.type_text("group name", &m);
        assert_eq!(menu.hovered(), Some(MenuAction::GroupLabel));
        menu.clear_filter(&m);
        menu.type_text("map", &m);
        assert!(!shown_actions(&menu).contains(&MenuAction::Submenu(1)));
    }

    #[test]
    fn a_submenu_with_no_room_on_the_right_opens_on_the_left() {
        let m = metrics();
        let colors = ColorChoices {
            note: Some(None),
            ..ColorChoices::default()
        };
        let mut menu = Menu::map(&colors, None, None, false, 790.0, 10.0, 800.0, 600.0, &m);
        menu.open_sub(0, false);
        let sub = menu.subs[0].rect;
        assert!(
            sub.right() <= menu.rect.x + border_width(&m) + 0.5,
            "{sub:?}"
        );
        // A menu on the background has no submenus.
        let background = Menu::map(
            &ColorChoices::default(),
            None,
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert!(background.subs.is_empty());
    }

    #[test]
    fn a_choice_row_centres_its_choices_after_the_title_with_bars_between() {
        let m = metrics();
        let menu = Menu::map(
            &ColorChoices::default(),
            None,
            None,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let shrink = menu
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Items(items) if headed_choices(items) && items[0].label.starts_with("Canvas:")))
            .expect("the map menu has a Canvas: row");
        let cmds: Vec<_> = menu
            .commands()
            .filter(|(row, _, _)| *row == shrink)
            .collect();
        assert_eq!(cmds.len(), 3, "the title and the two choices");
        assert_eq!(cmds[0].2, 0..7, "the dim title first");
        let opts = 3 + ROW_BAR.len() + 4; // "New | Link"
        let after = menu.columns.saturating_sub(7 + 1);
        assert_eq!(
            cmds[1].2.start,
            7 + 1 + after.saturating_sub(opts) / 2,
            "the choices centred in the space after the title"
        );
        assert_eq!(
            cmds[2].2.start - cmds[1].2.end,
            ROW_BAR.len(),
            "a bar between the choices"
        );
    }

    #[test]
    fn the_palette_lists_every_command_a_row_with_its_key() {
        let m = metrics();
        let palette = Menu::palette(note_menu(&m), &m);
        let actions = shown_actions(&palette);
        for action in [
            MenuAction::Pin,
            MenuAction::DeleteNote,
            MenuAction::NewNote,
            MenuAction::Index,
            MenuAction::Settings,
            MenuAction::Help,
        ] {
            assert!(actions.contains(&action), "{action:?}");
        }
        assert_eq!(palette.hovered(), Some(MenuAction::NoteColor(None)));
        // Commands that shared a row have one each, and show their keys.
        let row_of = |action: MenuAction| {
            palette.entries.iter().find_map(|e| match e {
                Entry::Items(items) if items.iter().any(|i| i.action == action) => Some(items),
                _ => None,
            })
        };
        let new_note = row_of(MenuAction::NewNote).unwrap();
        assert_eq!(new_note.len(), 1);
        assert_eq!(new_note[0].hint, "Ctrl+N");
        assert_eq!(row_of(MenuAction::NoteColor(Some(3))).unwrap().len(), 7);
        // Centred at the top, with a line to type into first.
        assert_eq!(palette.rect.y, m.px(PICKER_TOP));
        assert!((palette.rect.x + palette.rect.w / 2.0 - 400.0).abs() <= 1.0);
        assert!(matches!(&palette.entries[0], Entry::Items(i) if i[0].label.is_empty()));
        let mut typed = palette;
        typed.type_text("del", &m);
        assert_eq!(typed.hovered(), Some(MenuAction::DeleteNote));
        typed.clear_filter(&m);
        assert_eq!(typed.hovered(), Some(MenuAction::NoteColor(None)));
    }

    #[test]
    fn the_map_background_menu_offers_six_note_widths_and_heights() {
        let m = metrics();
        let none = ColorChoices::default();
        let menu = Menu::map(
            &none,
            None,
            Some((30.0, Some(80.0))),
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let row = |label: &str| {
            let index = menu
                .entries
                .iter()
                .position(|e| matches!(e, Entry::Items(i) if i[0].label.trim_end() == label))
                .unwrap();
            let Entry::Items(items) = &menu.entries[index] else {
                unreachable!()
            };
            let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
            (index, labels)
        };
        let (width_row, widths) = row("Width:");
        assert_eq!(widths, ["Width: ", "20", "25", "[30]", "40", "50", "60"]);
        let (height_row, heights) = row("Height:");
        assert_eq!(heights, ["Height:", "50", "60", "70", "[80]", "90", "100"]);
        // "Height: 50 60 70 [80]": a space between choices; 80 starts at
        // column 18, its bracket at 17.
        let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
        let pick = |col: f32, row: usize| {
            let item = menu.item_at(at_col(col), entry_y(&menu, row, &m), &m);
            item.and_then(|i| menu.action(i))
        };
        assert_eq!(pick(18.5, height_row), Some(MenuAction::NoteHeight(80)));
        assert_eq!(pick(8.5, width_row), Some(MenuAction::NoteWidth(20)));
        assert_eq!(pick(2.0, width_row), None, "the label is not a command");
        let note = MapNote {
            title: "A",
            pinned: false,
            border: None,
            resized: false,
        };
        let on_note = Menu::map(&none, Some(note), None, false, 0.0, 0.0, 800.0, 600.0, &m);
        let sizes = (0..on_note.commands().count())
            .filter_map(|i| on_note.action(i))
            .any(|a| matches!(a, MenuAction::NoteWidth(_) | MenuAction::NoteHeight(_)));
        assert!(!sizes, "only on the background");
        let overview = Menu::map(
            &none,
            None,
            Some((30.0, None)),
            true,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let actions: Vec<_> = (0..overview.commands().count())
            .filter_map(|i| overview.action(i))
            .collect();
        assert!(actions.contains(&MenuAction::NoteWidth(30)));
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, MenuAction::NoteHeight(_))),
            "no height row in the overview"
        );
    }

    #[test]
    fn the_overview_menu_adds_groups_and_a_groups_background_colors_or_deletes_it() {
        let m = metrics();
        let actions = |menu: &Menu| -> Vec<_> {
            (0..menu.commands().count())
                .filter_map(|i| menu.action(i))
                .collect()
        };
        let none = ColorChoices::default();
        let overview = Menu::map(
            &none,
            None,
            Some((30.0, None)),
            true,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert_eq!(
            actions(&overview)[..6],
            [
                MenuAction::Index,
                MenuAction::Checklist,
                MenuAction::NewNote,
                MenuAction::NewLogNote,
                MenuAction::NewFileNote,
                MenuAction::AddGroup,
            ]
        );
        let full = Menu::map(
            &none,
            None,
            Some((30.0, Some(80.0))),
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        assert!(
            !actions(&full).contains(&MenuAction::AddGroup),
            "the overview only"
        );
        let in_group = ColorChoices {
            group: Some(Some("2".into())),
            group_kind: Some(GroupKind::Row),
            ..ColorChoices::default()
        };
        let menu = Menu::map(&in_group, None, None, true, 0.0, 0.0, 800.0, 600.0, &m);
        let offered = actions(&menu);
        assert!(offered.contains(&MenuAction::GroupColor(Some(2))));
        assert!(offered.contains(&MenuAction::DeleteGroup));
        assert!(offered.contains(&MenuAction::GroupBackground));
        assert!(offered.contains(&MenuAction::GroupLabel));
        for kind in GroupKind::ALL {
            assert!(
                offered.contains(&MenuAction::GroupKind(kind)),
                "the kind row offers {kind:?}"
            );
        }
        // The kind row marks the current kind in brackets.
        let kind_row = menu
            .entries
            .iter()
            .find_map(|e| match e {
                Entry::Items(items)
                    if items
                        .iter()
                        .any(|i| i.action == MenuAction::GroupKind(GroupKind::Row)) =>
                {
                    Some(items)
                }
                _ => None,
            })
            .unwrap();
        let labels: Vec<_> = kind_row.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Kind:", "freeform", "[row]", "column", "stack"]);
        assert!(!actions(&full).contains(&MenuAction::DeleteGroup));
        assert!(!actions(&full).contains(&MenuAction::GroupBackground));
    }

    #[test]
    fn color_rows_recolor_the_note_and_link_the_menu_was_opened_on() {
        let m = metrics();
        let colors = ColorChoices {
            note: Some(Some("3".into())),
            link: Some(None),
            group: None,
            group_kind: None,
            group_border: None,
            unlink: false,
            scratch_shown: false,
            on_scratch: false,
        };
        let colored = MenuSpec { colors, ..spec() };
        let menu = Menu::new(&colored, 0.0, 0.0, 800.0, 600.0, &m);
        let row = |action: &MenuAction| {
            menu.entries
                .iter()
                .position(
                    |e| matches!(e, Entry::Items(i) if i.iter().any(|item| &item.action == action)),
                )
                .unwrap()
        };
        let (note, link) = (
            row(&MenuAction::NoteColor(None)),
            row(&MenuAction::LinkColor(None)),
        );
        let Entry::Items(items) = &menu.entries[note] else {
            unreachable!()
        };
        let current: Vec<_> = items.iter().filter_map(|i| i.swatch).collect();
        assert_eq!(current.len(), 6);
        assert!(
            current[2].current && !current[0].current,
            "preset 3 is marked"
        );
        assert_eq!(items[0].label, "no color", "the note has a color");
        // "none" starts in the row's first column, lined up with the
        // commands of the other rows; then a swatch of two columns every
        // three, so the third swatch starts at column 11.
        let at_col = |col: f32| menu.rect.x + m.px(MENU_PAD_X) + col * m.advance();
        let first = menu.item_at(at_col(0.0), entry_y(&menu, note, &m), &m);
        assert_eq!(
            first.and_then(|i| menu.action(i)),
            Some(MenuAction::NoteColor(None)),
            "\"none\" is in the first column"
        );
        let third = menu.item_at(at_col(15.0), entry_y(&menu, note, &m), &m);
        assert_eq!(
            third.and_then(|i| menu.action(i)),
            Some(MenuAction::NoteColor(Some(3)))
        );
        let none = menu.item_at(at_col(1.0), entry_y(&menu, link, &m), &m);
        assert_eq!(
            none.and_then(|i| menu.action(i)),
            Some(MenuAction::LinkColor(None))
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

    /// A picker in two columns: "a" with 3 entries, "b" with 12.
    fn columns_picker() -> Picker {
        let a = (0..3).map(|i| PickItem::plain(format!("a{i}")).in_group("a"));
        // Four rows longer than the list shows, so it scrolls by four.
        let b = (0..PICKER_ROWS + 4).map(|i| PickItem::plain(format!("b{i}")).in_group("b"));
        Picker::new("", a.chain(b).collect(), true, "").in_columns()
    }

    #[test]
    fn a_picker_in_columns_lists_each_group_under_its_name() {
        let picker = columns_picker();
        let columns = picker.column_lists();
        let names: Vec<_> = columns.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(columns[0].1.len(), 3);
        assert_eq!(picker.row_count(), PICKER_ROWS + 4, "the longest column");
        assert_eq!(picker.row_of(4), 1, "b1 is on the second row");
    }

    #[test]
    fn a_pickers_switch_sits_under_the_field_and_suffixes_its_groups() {
        let m = metrics();
        let (w, h) = (1000.0, 800.0);
        let plain = columns_picker();
        let mut picker = columns_picker().with_switch(["Light", "Dark"], ["_l", "_d"], &["b"]);
        let ((field, list), (_, plain_list)) = (picker.rects(w, h, &m), plain.rects(w, h, &m));
        assert!(list.y > plain_list.y, "the list moves down for the switch");
        let (row, start) = picker.switch_rect(w, h, &m).unwrap();
        assert!(row.y >= field.y + field.h - 1.0 && row.y + row.h <= list.y + 1.0);
        let middle = row.y + row.h / 2.0;
        let text_w = "Light | Dark".len() as f32 * m.advance();
        assert_eq!(
            start,
            field.x + m.px(PICKER_PAD),
            "left aligned with the field's text"
        );
        assert_eq!(
            picker.switch_at(start + m.advance(), middle, w, h, &m),
            Some(0)
        );
        let dark = start + text_w - m.advance();
        assert_eq!(picker.switch_at(dark, middle, w, h, &m), Some(1));
        assert!(picker.contains(dark, middle, w, h, &m));
        assert_eq!(picker.switch_at(dark, field.y + 2.0, w, h, &m), None);
        assert_eq!(picker.value_at(0).as_deref(), Some("a0"), "not its group");
        assert_eq!(picker.value_at(3).as_deref(), Some("b0_l"));
        picker.set_switch(1);
        assert_eq!(picker.value_at(3).as_deref(), Some("b0_d"));
        let picker = columns_picker()
            .with_switch(["Light", "Dark"], ["_l", "_d"], &["b"])
            .with_value("b2_d");
        assert_eq!((picker.switch_on(), picker.text()), (Some(1), "b2"));
    }

    #[test]
    fn a_picker_in_columns_scrolls_them_all_and_hits_by_column() {
        let m = metrics();
        let (w, h) = (1000.0, 800.0);
        let mut picker = columns_picker();
        let (_, list) = picker.rects(w, h, &m);
        let column_w = picker.column_width(&m, list.w);
        let row_h = Picker::row_height(&m);
        // The first entry row, under the names.
        let y = list.y + m.px(MENU_PAD_Y) + row_h * 1.5;
        let in_column = |c: f32| list.x + m.px(PICKER_PAD) + column_w * (c + 0.5);
        let label = |p: &Picker, i: Option<usize>| i.and_then(|i| p.value_at(i));
        let hit = |p: &Picker, c: f32| label(p, p.item_at(in_column(c), y, w, h, &m));
        assert_eq!(hit(&picker, 0.0).as_deref(), Some("a0"));
        assert_eq!(hit(&picker, 1.0).as_deref(), Some("b0"));
        picker.scroll_by(2);
        assert_eq!(hit(&picker, 1.0).as_deref(), Some("b2"), "scrolled");
        assert_eq!(hit(&picker, 0.0).as_deref(), Some("a2"), "together");
        picker.scroll_by(100);
        assert_eq!(
            hit(&picker, 1.0).as_deref(),
            Some("b4"),
            "to the longest's end"
        );
        assert_eq!(hit(&picker, 0.0), None, "the short column has run out");
    }

    #[test]
    fn moving_down_a_picker_in_columns_keeps_the_selection_in_view() {
        let mut picker = columns_picker().with_value("b11");
        assert_eq!(picker.choice().as_deref(), Some("b11"));
        assert!(picker.scroll + PICKER_ROWS > 11, "its row shown");
        for _ in 0..14 {
            picker.apply(EditCommand::Move(Motion::Up));
        }
        assert_eq!(picker.choice().as_deref(), Some("a0"));
        assert_eq!(picker.scroll, 0);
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
        Picker::new("choose the font", items, false, "No matching fonts")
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
            group: "",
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
        let mut picker = Picker::new("pick one", items.clone(), false, "");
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
        let mut picker = Picker::new("pick one", items, false, "");
        for _ in 0..20 {
            picker.apply(EditCommand::Move(Motion::Down));
        }
        assert_eq!(picker.scroll, 20 + 1 - PICKER_ROWS);
    }

    /// A list picker over three notes, payloads 1 to 3.
    fn list_picker() -> ListPicker<u32> {
        ListPicker::new(
            "pick one",
            vec![
                ListItem::new("Rust notes", 1),
                ListItem::new("Shopping list", 2),
                ListItem::new("Rustaceans", 3),
            ],
        )
    }

    #[test]
    fn a_list_picker_filters_fuzzily_best_first_and_lists_all_when_empty() {
        let mut picker = list_picker();
        assert_eq!(
            picker.labels(),
            ["Rust notes", "Shopping list", "Rustaceans"]
        );
        assert_eq!(picker.text(), "");
        assert_eq!(
            picker.key(ListKey::Edit(EditCommand::Insert("rust".into()))),
            ListOutcome::Stay
        );
        assert_eq!(picker.labels(), ["Rust notes", "Rustaceans"]);
        assert_eq!(picker.selected(), Some(("Rust notes", &1)));
        // Refined: only one left; nothing matching: Enter chooses nothing.
        picker.key(ListKey::Edit(EditCommand::Insert("acean".into())));
        assert_eq!(picker.labels(), ["Rustaceans"]);
        picker.key(ListKey::Edit(EditCommand::Insert("zzz".into())));
        assert_eq!(picker.labels(), Vec::<&str>::new());
        assert_eq!(picker.key(ListKey::Enter), ListOutcome::Stay);
        assert_eq!(picker.selected(), None);
        // Clearing the field restores the list, highlight back at the top.
        picker.key(ListKey::Edit(EditCommand::SelectAll));
        picker.key(ListKey::Edit(EditCommand::Backspace));
        assert_eq!(picker.text(), "");
        assert_eq!(
            picker.labels(),
            ["Rust notes", "Shopping list", "Rustaceans"]
        );
        assert_eq!(picker.selected(), Some(("Rust notes", &1)));
    }

    #[test]
    fn a_list_picker_paste_keeps_only_the_first_line() {
        let mut picker = list_picker();
        picker.insert("shop\nignored");
        assert_eq!(picker.text(), "shop");
        assert_eq!(picker.labels(), ["Shopping list"]);
    }

    #[test]
    fn a_list_picker_highlight_wraps_at_both_ends() {
        let mut picker = list_picker();
        assert_eq!(picker.selected(), Some(("Rust notes", &1)));
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        assert_eq!(picker.selected(), Some(("Rustaceans", &3)));
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        assert_eq!(picker.selected(), Some(("Rust notes", &1)), "wraps down");
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Up)));
        assert_eq!(picker.selected(), Some(("Rustaceans", &3)), "wraps up");
        // With the list filtered to one entry, moving stays put.
        picker.key(ListKey::Edit(EditCommand::Insert("shop".into())));
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        assert_eq!(picker.selected(), Some(("Shopping list", &2)));
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Up)));
        assert_eq!(picker.selected(), Some(("Shopping list", &2)));
    }

    #[test]
    fn a_list_picker_chooses_on_enter_and_closes_on_escape() {
        let mut picker = list_picker();
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        assert_eq!(picker.key(ListKey::Enter), ListOutcome::Chosen(2));
        assert_eq!(picker.key(ListKey::Escape), ListOutcome::Closed);
        // Editing keys keep it open.
        let mut picker = list_picker();
        assert_eq!(
            picker.key(ListKey::Edit(EditCommand::Insert("s".into()))),
            ListOutcome::Stay
        );
        assert_eq!(
            picker.key(ListKey::Edit(EditCommand::Newline)),
            ListOutcome::Stay
        );
    }

    #[test]
    fn a_list_picker_action_key_acts_on_the_highlighted_item_without_closing() {
        let mut picker = list_picker().with_action("Space toggles");
        picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        assert_eq!(picker.key(ListKey::Action), ListOutcome::Action(2));
        // Still open, still on the same entry.
        assert_eq!(picker.selected(), Some(("Shopping list", &2)));
        assert_eq!(picker.key(ListKey::Enter), ListOutcome::Chosen(2));
        // Without an action key, the key does nothing.
        let mut plain = list_picker();
        assert_eq!(plain.key(ListKey::Action), ListOutcome::Stay);
    }

    #[test]
    fn a_list_picker_lists_entries_are_clickable_and_scroll_with_the_highlight() {
        let m = crate::view::test_metrics();
        let items: Vec<_> = (0..30)
            .map(|i| ListItem::new(format!("item {i:02}"), i))
            .collect();
        let mut picker = ListPicker::new("pick one", items);
        let (w, h) = (800.0, 600.0);
        let (_, list) = picker.rects(w, h, &m);
        let first_row = list.y + m.px(MENU_PAD_Y) + 1.0;
        let x = list.x + 10.0;
        assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(0));
        picker.scroll_by(5);
        assert_eq!(picker.item_at(x, first_row, w, h, &m), Some(5));
        picker.scroll_by(100);
        assert_eq!(
            picker.item_at(x, first_row, w, h, &m),
            Some(30 - PICKER_ROWS)
        );
        assert!(picker.contains(x, first_row, w, h, &m));
        assert!(!picker.contains(1.0, 1.0, w, h, &m));
        // Clicking an entry highlights it; moving the highlight keeps it in view.
        let mut picker = ListPicker::new(
            "pick one",
            (0..30)
                .map(|i| ListItem::new(format!("item {i:02}"), i))
                .collect(),
        );
        picker.select(3);
        assert_eq!(picker.selected(), Some(("item 03", &3)));
        for _ in 0..12 {
            picker.key(ListKey::Edit(EditCommand::Move(Motion::Down)));
        }
        assert_eq!(picker.selected(), Some(("item 15", &15)));
        assert_eq!(picker.scroll, 15 + 1 - PICKER_ROWS);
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
        list_picker().with_action("Space toggles").draw(
            &mut canvas,
            &mut fonts,
            &m,
            &theme,
            size.0,
            size.1,
            true,
        );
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
    fn a_confirm_dialog_may_have_a_middle_choice() {
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let mut dialog = Confirm::with_middle(
            vec!["The notes file changed on disk:".into()],
            "Reload",
            Some("Keep mine"),
        );
        let mut pixels = vec![0; 800 * 600];
        let theme = Theme::default();
        let mut canvas = Canvas::new(&mut pixels, 800, 600);
        dialog.draw(&mut canvas, &mut fonts, &m, &theme, (800.0, 600.0));
        let centre = |button| {
            let (_, r) = dialog.links.iter().find(|(b, _)| *b == button).unwrap();
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        let (rx, ry) = centre(ConfirmButton::Confirm);
        let (mx, my) = centre(ConfirmButton::Middle);
        let (kx, ky) = centre(ConfirmButton::Cancel);
        assert_eq!(dialog.button_at(rx, ry), Some(ConfirmButton::Confirm));
        assert_eq!(dialog.button_at(mx, my), Some(ConfirmButton::Middle));
        assert_eq!(dialog.button_at(kx, ky), Some(ConfirmButton::Cancel));
        assert!(kx < mx && mx < rx, "Cancel, Keep mine, Reload");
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
