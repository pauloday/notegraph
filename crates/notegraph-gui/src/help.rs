//! The help page: what the mouse and keys do, over the window until a
//! click or a key closes it. The document is `docs/help.md`, in Markdown:
//! sections of tables with name, shortcut and description columns. The
//! `{{command-keys}}` placeholder is filled in with the active command
//! chords and the script shortcuts, so the page always says what the keys
//! do now; a shortcut cell naming an action (in backticks) resolves to
//! its active chord the same way.

use notegraph_core::settings::{KeyBindings, Scripts};
use notegraph_core::Theme;

use crate::canvas::Canvas;
use crate::keymap::{action_name, key_for_command, COMMAND_KEYS, MENU_KEYS};
use crate::view::{border_width, draw_chars, truncate, Fonts, Metrics, Rect};

/// Space around the text, in pixels before scaling.
const PAD: f32 = 16.0;
/// The widest the page gets, in columns.
const MAX_COLUMNS: usize = 76;

/// The help document, in Markdown. Edit `docs/help.md`.
const HELP_MD: &str = include_str!("../../../docs/help.md");

/// The placeholder in the document the active command keys and script
/// shortcuts are put into.
const KEYS_PLACEHOLDER: &str = "{{command-keys}}";

/// A parsed block of the help document.
enum Block {
    /// A Markdown heading.
    Heading(String),
    /// A Markdown table's rows, each name / shortcut / description.
    Table(Vec<[String; 3]>),
    /// A plain paragraph line.
    Line(String),
}

/// The help document parsed into blocks, with the `{{command-keys}}`
/// placeholder replaced by the command keys' table: each command's action
/// name, its active chord and what it does, then the menu keys and the
/// script shortcuts.
fn document(keys: &KeyBindings, scripts: &Scripts) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut table: Vec<[String; 3]> = Vec::new();
    let mut skip = 0usize; // the table's header and separator rows
    let flush = |table: &mut Vec<[String; 3]>, blocks: &mut Vec<Block>| {
        if !table.is_empty() {
            blocks.push(Block::Table(std::mem::take(table)));
        }
    };
    for raw in HELP_MD.lines() {
        let line = raw.trim();
        if line.starts_with('|') {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            let mut row = [String::new(), String::new(), String::new()];
            for (i, cell) in cells.iter().take(3).enumerate() {
                row[i] = (*cell).to_owned();
            }
            table.push(row);
            continue;
        }
        if !line.is_empty() && table.is_empty() {
            skip = 0;
        } else {
            flush(&mut table, &mut blocks);
            skip = 2; // a new table's header and separator
        }
        if line.is_empty() {
            continue;
        }
        if line == KEYS_PLACEHOLDER {
            blocks.push(Block::Table(command_keys_table(keys, scripts)));
            continue;
        }
        if let Some(heading) = line.strip_prefix('#') {
            blocks.push(Block::Heading(
                heading.trim_start_matches('#').trim().to_owned(),
            ));
            continue;
        }
        blocks.push(Block::Line(line.to_owned()));
    }
    flush(&mut table, &mut blocks);
    blocks
}

/// The command keys' table: each command's action name, its active chord
/// and what it does, then the menu keys and the script shortcuts.
fn command_keys_table(keys: &KeyBindings, scripts: &Scripts) -> Vec<[String; 3]> {
    let mut rows: Vec<[String; 3]> = COMMAND_KEYS
        .iter()
        .map(|command| {
            [
                action_name(&command.action).unwrap_or("command").to_owned(),
                key_for_command(&command.action, keys),
                command.does.to_owned(),
            ]
        })
        .collect();
    rows.push([
        "menu".to_owned(),
        MENU_KEYS.to_owned(),
        "the menu for the cursor's place or the selected note.".to_owned(),
    ]);
    for script in scripts.iter() {
        rows.push([
            "script".to_owned(),
            script.chord.clone(),
            format!(
                "run {} with sh, the notes file's path as its argument.",
                script.command
            ),
        ]);
    }
    rows
}

/// A shortcut cell resolved: an action name (in backticks or plain)
/// becomes that command's active chord; anything else is literal.
fn resolve_shortcut(cell: &str, keys: &KeyBindings) -> String {
    let name = cell.trim_matches('`');
    COMMAND_KEYS
        .iter()
        .find(|c| action_name(&c.action) == Some(name))
        .map_or_else(|| cell.to_owned(), |c| key_for_command(&c.action, keys))
}

/// The help document's rows wrapped at `columns`, each with whether it
/// is a heading. Tables render as three columns — name, shortcut,
/// description — with a wrapped description hanging under itself.
pub fn wrapped(columns: usize, keys: &KeyBindings, scripts: &Scripts) -> Vec<(bool, String)> {
    let columns = columns.max(8);
    let mut rows: Vec<(bool, String)> = Vec::new();
    for block in document(keys, scripts) {
        match block {
            Block::Heading(heading) => rows.push((true, heading)),
            Block::Line(line) => wrap_text(&mut rows, &line, columns),
            Block::Table(table) => {
                let table: Vec<[String; 3]> = table
                    .into_iter()
                    .map(|[name, shortcut, desc]| [name, resolve_shortcut(&shortcut, keys), desc])
                    .collect();
                let w1 = table
                    .iter()
                    .map(|r| r[0].chars().count())
                    .max()
                    .unwrap_or(0)
                    .min(columns / 3);
                let w2 = table
                    .iter()
                    .map(|r| r[1].chars().count())
                    .max()
                    .unwrap_or(0)
                    .min(columns / 3);
                let header = format!("  {:<w1$}  {:<w2$}  ", "Name", "Shortcut");
                let mut header_rows = Vec::new();
                wrap_words(&mut header_rows, &header, "Description", columns);
                for (i, (_, row)) in header_rows.into_iter().enumerate() {
                    rows.push((i == 0, row));
                }
                for [name, shortcut, desc] in &table {
                    let prefix = format!("  {name:<w1$}  {shortcut:<w2$}  ");
                    wrap_words(&mut rows, &prefix, desc, columns);
                }
            }
        }
    }
    rows
}

/// Wraps `text` at `columns` into `rows`, further rows hanging under its
/// text.
fn wrap_text(rows: &mut Vec<(bool, String)>, text: &str, columns: usize) {
    if text.chars().count() <= columns {
        rows.push((false, text.to_owned()));
        return;
    }
    let indent = text.len() - text.trim_start().len();
    let hang = " ".repeat(indent + 2);
    let mut row = " ".repeat(indent);
    let mut empty = true;
    for word in text.split_whitespace() {
        let fits = row.chars().count() + 1 + word.chars().count() <= columns;
        if !empty && !fits {
            rows.push((false, std::mem::replace(&mut row, hang.clone())));
            empty = true;
        }
        if !empty {
            row.push(' ');
        }
        row.push_str(word);
        empty = false;
    }
    rows.push((false, row));
}

/// Wraps a table row's description at `columns`: the first line starts
/// with `prefix` (the padded name and shortcut columns), further lines
/// hang under the description. Too narrow for columns, the row wraps as
/// plain text.
fn wrap_words(rows: &mut Vec<(bool, String)>, prefix: &str, desc: &str, columns: usize) {
    // Too narrow for the columns plus the row's longest word: wrap the
    // row as plain text instead.
    let longest = desc
        .split_whitespace()
        .map(|w| w.chars().count())
        .max()
        .unwrap_or(0);
    if prefix.chars().count() + longest + 1 > columns {
        wrap_text(rows, &format!("{} {}", prefix.trim_end(), desc), columns);
        return;
    }
    let hang = " ".repeat(prefix.chars().count());
    let mut row = prefix.to_owned();
    let mut empty = true;
    for word in desc.split_whitespace() {
        let fits = row.chars().count() + 1 + word.chars().count() <= columns;
        if !empty && !fits {
            rows.push((false, std::mem::replace(&mut row, hang.clone())));
            empty = true;
        }
        if !empty {
            row.push(' ');
        }
        row.push_str(word);
        empty = false;
    }
    rows.push((false, row));
}

/// The help page, scrolled `scroll` lines down, listing the keys with
/// their active chords and the script shortcuts.
#[derive(Debug, Clone, Default)]
pub struct Help {
    scroll: usize,
    keys: KeyBindings,
    scripts: Scripts,
}

impl Help {
    /// The page with the active keybindings `keys`.
    pub fn with_keys(mut self, keys: KeyBindings) -> Self {
        self.keys = keys;
        self
    }

    /// The page with the script shortcuts `scripts`.
    pub fn with_scripts(mut self, scripts: Scripts) -> Self {
        self.scripts = scripts;
        self
    }

    /// The rows shown in a page as wide as the window allows.
    fn rows(&self, width: f32, m: &Metrics) -> Vec<(bool, String)> {
        let fit = ((width - 2.0 * m.px(PAD)) / m.advance()).max(1.0) as usize;
        wrapped(fit.min(MAX_COLUMNS), &self.keys, &self.scripts)
    }

    /// The page's box in a `width`×`height` window: centred, as large as
    /// the text or the window allows.
    pub fn frame(&self, width: f32, height: f32, m: &Metrics) -> Rect {
        let pad = m.px(PAD);
        let rows = self.rows(width, m);
        let columns = rows
            .iter()
            .map(|(_, r)| r.chars().count())
            .max()
            .unwrap_or(0);
        let w = (columns as f32 * m.advance() + 2.0 * pad).min(width);
        let h = (rows.len() as f32 * m.line_height() + 2.0 * pad).min(height);
        Rect {
            x: ((width - w) / 2.0).round(),
            y: ((height - h) / 2.0).round(),
            w,
            h,
        }
    }

    /// Scrolls by `lines` (negative up), within the page as shown in a
    /// `width`×`height` window.
    pub fn scroll(&mut self, lines: isize, (width, height): (f32, f32), m: &Metrics) {
        let frame = self.frame(width, height, m);
        let shown = ((frame.h - 2.0 * m.px(PAD)) / m.line_height()).max(1.0) as usize;
        let most = self.rows(width, m).len().saturating_sub(shown);
        self.scroll = self.scroll.saturating_add_signed(lines).min(most);
    }

    pub fn draw(
        &self,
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
            notegraph_core::settings::BorderTheme::Square,
            theme.border.0,
        );
        let pad = m.px(PAD);
        let max = ((r.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        let inner = Rect {
            x: r.x + pad,
            y: r.y + pad,
            w: r.w - 2.0 * pad,
            h: r.h - 2.0 * pad,
        };
        inner.clip(canvas);
        for (i, (heading, line)) in self
            .rows(width, m)
            .into_iter()
            .skip(self.scroll)
            .enumerate()
        {
            let top = inner.y + i as f32 * m.line_height();
            if top > inner.bottom() {
                break;
            }
            let (font, color) = if heading {
                (fonts.title(), theme.info.0)
            } else {
                (&mut fonts.regular, theme.text.0)
            };
            draw_chars(canvas, font, m, &truncate(&line, max), inner.x, top, color);
        }
        canvas.reset_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_fits_its_text_or_the_window_and_scrolls_within_it() {
        let m = crate::view::test_metrics();
        let keys = KeyBindings::default();
        let scripts = Scripts::default();
        let help = Help::default();
        let big = help.frame(2000.0, 6000.0, &m);
        let rows = wrapped(MAX_COLUMNS, &keys, &scripts).len() as f32;
        assert!((big.h - rows * m.line_height() - 2.0 * m.px(PAD)).abs() < 0.5);
        assert!(big.w <= MAX_COLUMNS as f32 * m.advance() + 2.0 * m.px(PAD) + 0.5);
        let small = help.frame(300.0, 200.0, &m);
        assert!(small.w <= 300.0 && small.h <= 200.0);
        assert!(small.x < m.advance() && small.y == 0.0, "wrapped to fit");
        let mut help = Help::default();
        help.scroll(1000, (300.0, 200.0), &m);
        let shown = ((200.0 - 2.0 * m.px(PAD)) / m.line_height()) as usize;
        let rows = help.rows(300.0, &m).len();
        assert_eq!(help.scroll, rows - shown, "stops at the end");
        help.scroll(-1000, (300.0, 200.0), &m);
        assert_eq!(help.scroll, 0);
    }

    #[test]
    fn the_document_renders_as_three_column_tables() {
        let keys = KeyBindings::default();
        let scripts = Scripts::default();
        let rows = wrapped(MAX_COLUMNS, &keys, &scripts);
        assert!(rows.iter().all(|(_, r)| r.chars().count() <= MAX_COLUMNS));
        assert!(
            rows.iter().any(|(h, r)| *h && r == "notegraph help"),
            "the document's title: {rows:?}"
        );
        // Every table has a Name / Shortcut / Description header row.
        let headers = rows
            .iter()
            .filter(|(h, r)| {
                *h && r.starts_with("  Name") && r.contains("Shortcut") && r.contains("Description")
            })
            .count();
        assert!(headers >= 7, "a header per section: {headers}");
        // A table row under a header keeps the column layout.
        let at = rows
            .iter()
            .position(|(h, r)| *h && r.starts_with("  Name"))
            .unwrap();
        let row = &rows[at + 1].1;
        assert!(row.starts_with("  ") && !row.starts_with("   "), "{row:?}");
        assert!(row.contains("  "), "columns apart: {row:?}");
    }

    /// `rows` as one string with all whitespace run together, so a
    /// phrase split over wrapped lines still matches.
    fn compact(rows: &[(bool, String)]) -> String {
        rows.iter()
            .flat_map(|(_, r)| r.chars())
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    #[test]
    fn shortcut_cells_resolve_to_the_active_chords() {
        let mut keys = KeyBindings::default();
        assert!(keys.set("help", "ctrl+h"));
        let rows = wrapped(MAX_COLUMNS, &keys, &Scripts::default());
        let page = compact(&rows);
        assert!(page.contains("helpCtrl+Hthishelp"), "{page}");
        assert!(!page.contains("helpF1"), "{page}");
        // An action name in the document's shortcut cell resolves too.
        let rows = wrapped(MAX_COLUMNS, &KeyBindings::default(), &Scripts::default());
        let page = compact(&rows);
        assert!(page.contains("ChecklistCtrl+GEverycheckbox"), "{page}");
    }

    #[test]
    fn the_command_keys_the_menu_keys_and_the_scripts_are_listed() {
        let keys = KeyBindings::default();
        let mut scripts = Scripts::default();
        scripts.set("backup", "Ctrl+Alt+B", "./b.sh").unwrap();
        let rows = wrapped(MAX_COLUMNS, &keys, &scripts);
        let page = compact(&rows);
        for command in COMMAND_KEYS {
            let does: String = command
                .does
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            assert!(page.contains(&does), "{}", command.does);
        }
        let menu_keys: String = MENU_KEYS.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(page.contains(&menu_keys));
        assert!(page.contains("Ctrl+Alt+B"), "the script's chord");
        assert!(page.contains("./b.sh"), "the script's command");
        assert!(page.contains("keys.*"), "mentions remapping");
        assert!(page.contains("yourownpermissions"), "the security note");
    }

    #[test]
    fn narrow_columns_still_wrap_without_losing_words() {
        let keys = KeyBindings::default();
        let scripts = Scripts::default();
        for columns in [MAX_COLUMNS, 40, 30] {
            let rows = wrapped(columns, &keys, &scripts);
            assert!(
                rows.iter().all(|(_, r)| r.chars().count() <= columns),
                "{columns}: {rows:?}"
            );
            let words = |rows: &[(bool, String)]| {
                rows.iter()
                    .flat_map(|(_, r)| r.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            };
            let wide = words(&wrapped(MAX_COLUMNS, &keys, &scripts));
            let narrow = words(&rows);
            // Wrapping only adds the column padding; no word is lost.
            let stripped = |ws: Vec<String>| {
                ws.into_iter()
                    .filter(|w| !w.chars().all(|c| c == ' '))
                    .collect::<Vec<_>>()
            };
            assert_eq!(stripped(narrow.clone()), stripped(wide), "{columns}");
        }
    }
}
