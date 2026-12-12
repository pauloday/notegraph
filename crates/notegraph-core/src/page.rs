//! A page: a title followed by paragraphs.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::buffer::{Cursor, EditCommand, Motion, ParagraphKey, TextBuffer};
use crate::grid::Cell;
use crate::id::NodeId;
use crate::log::{self, Kind, Log, Session};
use crate::markdown;
use crate::settings::BorderTheme;
use crate::table::{self, Spot};
use crate::wrap::{column_in_row, locate, wrap};

/// Shown before the title. It is decoration, never part of the text, so it
/// cannot be edited.
pub const TITLE_PREFIX: &str = "# ";

/// The label of a log or file note's input file link, before the path.
pub const INPUT_LABEL: &str = "input file:";
/// Between a log note's session name and its input file label.
const LINK_GAP: &str = "  ";
/// What a log note says above its links when its input file already
/// existed.
pub const CONFLICT_TEXT: &str =
    "That file already exists, so notegraph leaves it alone: choose another.";
/// What a file note says above its link when its file does not exist.
pub const MISSING_TEXT: &str = "That file does not exist: choose another.";
/// A log note's time line before its first session.
pub const NO_SESSION_TEXT: &str = "no session yet: choose an input file";

/// A line of a log or file note's header, between its title and its
/// text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLine {
    /// Only while the input file could not be used: says why.
    Conflict,
    /// A log note's `(n) session: ` and the shown session's name, then
    /// `input file: ` and the path.
    Links,
    /// A file note's `input file: ` and the path.
    Input,
    /// When a log note's shown session started.
    Time,
}

/// What a link on a header line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLink {
    /// Picks the session to show.
    Session,
    /// Picks the input file.
    Input,
}

/// The name and path typed on a log note's links line, if its labels
/// are whole.
fn parse_links(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix('(')?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let rest = rest[digits..].strip_prefix(") session: ")?;
    let gap = format!("{LINK_GAP}{INPUT_LABEL} ");
    let at = rest.find(&gap)?;
    Some((&rest[..at], &rest[at + gap.len()..]))
}

/// Paragraphs wrap at this many columns when the view is wide enough.
pub const WRAP_COLUMNS: usize = 90;

/// A page of notes. Line 0 of its buffer is the title; every later line is
/// a paragraph. Links to the title are links to the whole page.
#[derive(Debug, Clone)]
pub struct Page {
    id: NodeId,
    buffer: TextBuffer,
    /// Screen column kept while moving up and down through wrapped rows.
    preferred_column: Option<usize>,
    /// The note's color, as a canvas file gives it: a preset `"1"` to
    /// `"6"` or `#rrggbb`.
    color: Option<String>,
    /// The note's own border theme, as a canvas file gives it; `None`
    /// for the default, rounded.
    border: Option<BorderTheme>,
    /// Where the note was put on the grid by hand, if it was.
    cell: Option<Cell>,
    /// The note's own size in canvas units, when it was resized by hand
    /// (see [`crate::grid`]); `None` for the regular size the map's
    /// width and height settings give.
    dimensions: Option<(i64, i64)>,
    /// The input file and sessions of a log note.
    log: Option<Log>,
    /// Whether the last sort put completed checkbox items first, so the
    /// next one puts them last, and back again.
    completed_first: bool,
}

impl Page {
    /// An empty, untitled page.
    pub fn new(id: NodeId) -> Self {
        Self::from_parts(id, String::new(), Vec::new())
    }

    /// A page with `title` and `paragraphs`.
    pub fn from_parts(id: NodeId, title: String, paragraphs: Vec<String>) -> Self {
        let lines = std::iter::once(title).chain(paragraphs).collect();
        Self {
            id,
            buffer: TextBuffer::from_lines(lines),
            preferred_column: None,
            color: None,
            border: None,
            cell: None,
            dimensions: None,
            log: None,
            completed_first: false,
        }
    }

    /// A log note with `title` and `log`, showing its shown session.
    pub fn from_log(id: NodeId, title: String, log: Log) -> Self {
        let mut page = Self::from_parts(id, title, Vec::new());
        page.log = Some(log);
        let header = page.header().len();
        page.buffer = TextBuffer::from_lines(
            std::iter::once(page.title().to_owned())
                .chain(std::iter::repeat_n(String::new(), header))
                .chain(page.shown_text().split('\n').map(str::to_owned))
                .collect(),
        );
        page.refresh_header();
        page
    }

    /// The note's color, as a canvas file gives it: a preset `"1"` to
    /// `"6"` or `#rrggbb`.
    pub fn color(&self) -> Option<&str> {
        self.color.as_deref()
    }

    pub fn set_color(&mut self, color: Option<String>) {
        self.color = color;
    }

    /// The note's own border theme, if the file gives it one; the
    /// default (rounded) applies otherwise.
    pub fn border(&self) -> Option<BorderTheme> {
        self.border
    }

    pub fn set_border(&mut self, border: Option<BorderTheme>) {
        self.border = border;
    }

    /// Where the note was put on the grid by hand, if it was (see
    /// [`crate::grid`]).
    pub fn cell(&self) -> Option<Cell> {
        self.cell
    }

    pub fn set_cell(&mut self, cell: Option<Cell>) {
        self.cell = cell;
    }

    /// The note's own size in canvas units (width, height), when it was
    /// resized by hand; `None` for the regular size. The file keeps the
    /// size in the node's `width`/`height` and marks it with a
    /// `notegraphDimensions` flag (see [`crate::jsoncanvas`]).
    pub fn dimensions(&self) -> Option<(i64, i64)> {
        self.dimensions
    }

    pub fn set_dimensions(&mut self, dimensions: Option<(i64, i64)>) {
        self.dimensions = dimensions;
    }

    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn title(&self) -> &str {
        self.buffer.line(0)
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    pub fn cursor(&self) -> Cursor {
        self.buffer.cursor()
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.move_to(cursor, false);
    }

    /// Moves the cursor to `cursor`, extending the selection with `select`
    /// (Shift+click and dragging) or dropping it.
    pub fn move_to(&mut self, cursor: Cursor, select: bool) {
        self.buffer.move_to(cursor, select);
        self.preferred_column = None;
    }

    /// Selects the word at `cursor` (double-click).
    pub fn select_word(&mut self, cursor: Cursor) {
        self.buffer.select_word(cursor);
        self.preferred_column = None;
    }

    /// Whether the page has no text: such a page is never saved. A log
    /// note is empty without a title, an input file or a session.
    pub fn is_empty(&self) -> bool {
        match &self.log {
            Some(log) => {
                self.title().trim().is_empty() && log.input.is_empty() && log.sessions.is_empty()
            }
            None => self.buffer.lines().iter().all(|l| l.trim().is_empty()),
        }
    }

    /// Whether the page is just a title, like a tag: no paragraph has
    /// text.
    pub fn is_title_only(&self) -> bool {
        self.paragraphs().all(|p| p.trim().is_empty())
    }

    /// Paragraph texts in order: the title excluded, and a log note's
    /// header.
    pub fn paragraphs(&self) -> impl Iterator<Item = &str> {
        (self.body_start()..self.buffer.line_count()).map(|line| self.buffer.line(line))
    }

    /// The key of `line`, which links use to name it.
    pub fn key(&self, line: usize) -> ParagraphKey {
        self.buffer.key(line)
    }

    /// The line `key` names now (see [`TextBuffer::line_of`]).
    pub fn line_of(&self, key: ParagraphKey) -> Option<usize> {
        self.buffer.line_of(key)
    }

    /// The key of the paragraph the cursor is on, as the anchor to link
    /// from: `None` for the title line, a log note's header line or an
    /// empty paragraph — those are not anchors.
    pub fn link_anchor(&self) -> Option<ParagraphKey> {
        let line = self.cursor().line;
        if line < self.body_start() {
            return None;
        }
        if self.buffer.line(line).trim().is_empty() {
            return None;
        }
        Some(self.key(line))
    }

    /// Removes the paragraph `key` names and returns its text. `None`
    /// for the title line, a log note's header line, an empty paragraph
    /// or a key the page does not have: those never move. The removed
    /// line's key then resolves to the line before it, as after any
    /// deletion.
    pub fn take_paragraph(&mut self, key: ParagraphKey) -> Option<String> {
        let line = self.line_of(key)?;
        if line < self.body_start() {
            return None;
        }
        let text = self.buffer.line(line);
        if text.trim().is_empty() {
            return None;
        }
        let text = text.to_owned();
        self.buffer.remove_line(line);
        Some(text)
    }

    /// Columns taken by decoration before the text of `line`: the title
    /// prefix on line 0, nothing on paragraphs. Wrapped title rows are
    /// indented by the same amount.
    pub fn indent(line: usize) -> usize {
        if line == 0 {
            TITLE_PREFIX.chars().count()
        } else {
            0
        }
    }

    /// Wrapped rows of `line` in a view `width` columns wide. Table rows
    /// never wrap.
    pub fn rows(&self, line: usize, width: usize) -> Vec<Range<usize>> {
        if self.is_table_row(line) {
            return std::iter::once(0..self.buffer.line_len(line)).collect();
        }
        wrap(
            self.buffer.line(line),
            width.saturating_sub(Self::indent(line)).max(1),
        )
    }

    /// Applies an editing command in a view `width` columns wide: `Up` and
    /// `Down` move by wrapped rows, keeping the screen column.
    pub fn apply(&mut self, command: EditCommand, width: usize) {
        // Enter on a log note's title goes down to its session's text.
        if matches!(command, EditCommand::Newline) && self.log.is_some() && self.cursor().line == 0
        {
            let line = self.body_start();
            self.set_cursor(Cursor { line, col: 0 });
            return;
        }
        self.guarded(|page| page.apply_unguarded(command, width));
    }

    fn apply_unguarded(&mut self, command: EditCommand, width: usize) {
        match command {
            EditCommand::Move(Motion::Up) => self.move_vertical(-1, width, false),
            EditCommand::Move(Motion::Down) => self.move_vertical(1, width, false),
            EditCommand::Select(Motion::Up) => self.move_vertical(-1, width, true),
            EditCommand::Select(Motion::Down) => self.move_vertical(1, width, true),
            EditCommand::NextCell => self.next_cell(),
            EditCommand::ToggleCheck => {
                self.edit_check(self.cursor().line, true);
            }
            EditCommand::SortChecks => {
                self.sort_checks();
            }
            EditCommand::PreviousCell => self.previous_cell(),
            EditCommand::Newline if self.cell_spot().is_some_and(|s| s != Spot::Before) => {
                self.table_newline()
            }
            EditCommand::Newline if self.list_newline() => {}
            EditCommand::Backspace if self.backspace_in_table() => {}
            EditCommand::Delete if self.delete_in_table() => {}
            other => {
                self.buffer.apply_and(other, realign);
                self.preferred_column = None;
            }
        }
    }

    /// Replaces the title with `title` as one edit, the cursor after it.
    pub fn set_title(&mut self, title: &str) {
        let end = self.buffer.line_len(0);
        self.move_to(Cursor { line: 0, col: 0 }, false);
        self.move_to(Cursor { line: 0, col: end }, true);
        self.insert(title);
    }

    /// Inserts `text` at the cursor, replacing the selection.
    pub fn insert(&mut self, text: &str) {
        self.guarded(|page| {
            page.buffer.insert_and(text, realign);
            page.preferred_column = None;
        });
    }

    fn move_vertical(&mut self, delta: isize, width: usize, select: bool) {
        let Cursor { line, col } = self.buffer.cursor();
        let rows = self.rows(line, width);
        let (row, vcol) = locate(&rows, col);
        let screen_col = *self
            .preferred_column
            .get_or_insert(Self::indent(line) + vcol);

        let target = if delta < 0 {
            if row > 0 {
                Some((line, row - 1))
            } else if line > 0 {
                Some((line - 1, self.rows(line - 1, width).len() - 1))
            } else {
                None
            }
        } else if row + 1 < rows.len() {
            Some((line, row + 1))
        } else if line + 1 < self.buffer.line_count() {
            Some((line + 1, 0))
        } else {
            None
        };

        let target = target.and_then(|(line, row)| {
            if !self.is_table_separator(line) {
                return Some((line, row));
            }
            // Up and Down step over a table's separator row.
            let next = line.checked_add_signed(delta).filter(|&l| l > 0)?;
            let rows = self.rows(next, width).len();
            (next < self.buffer.line_count()).then(|| (next, if delta < 0 { rows - 1 } else { 0 }))
        });
        if let Some((line, row)) = target {
            let rows = self.rows(line, width);
            let vcol = screen_col.saturating_sub(Self::indent(line));
            let col = column_in_row(&rows, row, vcol);
            self.buffer.move_to(Cursor { line, col }, select);
        } else if !select {
            self.buffer.move_to(self.buffer.cursor(), false);
        }
    }
}

/// Tables. Rows are aligned after every edit in them, as part of the same
/// undo step; see [`crate::table`].
impl Page {
    /// Whether `line` is a table row (the title never is).
    pub fn is_table_row(&self, line: usize) -> bool {
        line > 0 && table::is_row(self.buffer.line(line))
    }

    fn is_table_separator(&self, line: usize) -> bool {
        self.is_table_row(line) && table::is_separator(self.buffer.line(line))
    }

    /// The lines of the table holding `line`, if it is a table row.
    pub fn table_at(&self, line: usize) -> Option<Range<usize>> {
        table_range(&self.buffer, line)
    }

    /// Where the cursor is in its table row, if it is in one.
    fn cell_spot(&self) -> Option<Spot> {
        let Cursor { line, col } = self.cursor();
        self.is_table_row(line)
            .then(|| table::spot(&table::cells(self.buffer.line(line)), col))
    }

    /// Tab: to the end of the next cell's text. Past the last cell of the
    /// table, adds a row (and the separator, if the table is only a
    /// header so far).
    fn next_cell(&mut self) {
        if self.cell_spot().is_none() {
            return;
        }
        self.buffer.step(|b| {
            realign(b);
            let Cursor { line, col } = b.cursor();
            let range = table_range(b, line).expect("the cursor is in a table");
            let cells = table::cells(b.line(line));
            let next = match table::spot(&cells, col) {
                _ if table::is_separator(b.line(line)) => cells.len(),
                Spot::Before => 0,
                Spot::Cell(i, _) => i + 1,
                Spot::After => cells.len(),
            };
            if next < cells.len() {
                return to_cell(b, line, next);
            }
            let below = (line + 1..range.end).find(|&l| !table::is_separator(b.line(l)));
            match below {
                Some(row) => to_cell(b, row, 0),
                None => add_row(b, range.end - 1),
            }
        });
        self.preferred_column = None;
    }

    /// Shift+Tab: to the end of the previous cell's text.
    fn previous_cell(&mut self) {
        if self.cell_spot().is_none() {
            return;
        }
        self.buffer.step(|b| {
            realign(b);
            let Cursor { line, col } = b.cursor();
            let range = table_range(b, line).expect("the cursor is in a table");
            let cells = table::cells(b.line(line));
            let previous = match table::spot(&cells, col) {
                _ if table::is_separator(b.line(line)) => None,
                Spot::Before => None,
                Spot::Cell(i, _) => i.checked_sub(1),
                Spot::After => cells.len().checked_sub(1),
            };
            if let Some(cell) = previous {
                return to_cell(b, line, cell);
            }
            let above = (range.start..line)
                .rev()
                .find(|&l| !table::is_separator(b.line(l)));
            if let Some(row) = above {
                let last = table::cells(b.line(row)).len().saturating_sub(1);
                to_cell(b, row, last);
            }
        });
        self.preferred_column = None;
    }

    /// Enter in a table row: adds a row below. On an empty last row, ends
    /// the table instead: the row becomes an empty paragraph.
    /// Enter in a list item, after its marker: an empty item ends the
    /// list, leaving an empty paragraph; otherwise the next paragraph
    /// starts a new item with the same marker (the next number, for a
    /// numbered item). Returns whether it did either.
    fn list_newline(&mut self) -> bool {
        let Cursor { line, col } = self.cursor();
        if line == 0 || self.buffer.selection().is_some() {
            return false;
        }
        let text = self.buffer.line(line);
        let Some(marker) = next_list_marker(text) else {
            return false;
        };
        let length = markdown::parse(text).hang;
        if col < length {
            return false;
        }
        let empty = text.chars().skip(length).all(char::is_whitespace);
        self.buffer.step(|b| {
            if empty {
                b.set_line(line, String::new());
                b.set_cursor(Cursor { line, col: 0 });
            } else {
                b.newline();
                b.insert(&marker);
            }
        });
        self.preferred_column = None;
        true
    }

    /// Ticks or clears the checkbox of paragraph `line`. A list item
    /// without one gets an open one after its marker, and a plain
    /// paragraph becomes an open task (`- [ ] `). Returns whether it
    /// changed anything: the title, headings and table rows have none.
    pub fn toggle_check(&mut self, line: usize) -> bool {
        let mut done = false;
        let kept = self.guarded(|page| done = page.edit_check(line, true));
        done && kept
    }

    /// Turns every paragraph in lines `from..=to` into an open task when
    /// it is not one already: a list item without a checkbox gets an open
    /// one after its marker, a plain paragraph becomes `- [ ] `, and a
    /// paragraph that is a task already keeps its tick. The title,
    /// headings and table rows are left alone. Returns whether anything
    /// changed.
    pub fn checklist_lines(&mut self, from: usize, to: usize) -> bool {
        let mut done = false;
        let last = self.buffer.line_count().saturating_sub(1);
        self.guarded(|page| {
            for line in from..=to.min(last) {
                done |= page.edit_check(line, false);
            }
        });
        done
    }

    /// Sorts the run of unordered checkbox items (`- [ ]` / `- [x] `)
    /// around the cursor: open ones first and completed ones last, or
    /// the other way round when the last sort put them first. Within
    /// each group, by text after the box. Numbered items, plain bullets,
    /// headings and table rows are left alone. Each paragraph keeps its
    /// key, so links follow it, and the cursor stays on its paragraph.
    /// One undo step either way. Returns whether anything changed.
    pub fn sort_checks(&mut self) -> bool {
        let mut done = false;
        self.guarded(|page| done = page.sort_checks_unguarded());
        done
    }

    fn sort_checks_unguarded(&mut self) -> bool {
        let line = self.cursor().line;
        if !self.is_check_item(line) {
            return false;
        }
        // The run of checkbox items around the cursor.
        let mut start = line;
        while start > self.body_start() && self.is_check_item(start - 1) {
            start -= 1;
        }
        let last = self.buffer.line_count() - 1;
        let mut end = line;
        while end < last && self.is_check_item(end + 1) {
            end += 1;
        }
        let mut pairs: Vec<(ParagraphKey, String)> = (start..=end)
            .map(|l| (self.key(l), self.buffer.line(l).to_owned()))
            .collect();
        let completed_first = self.completed_first;
        pairs.sort_by(|a, b| {
            let (ca, cb) = (is_checked(&a.1), is_checked(&b.1));
            let by_state = if completed_first {
                cb.cmp(&ca)
            } else {
                ca.cmp(&cb)
            };
            by_state
                .then_with(|| {
                    check_text(&a.1)
                        .to_lowercase()
                        .cmp(&check_text(&b.1).to_lowercase())
                })
                .then_with(|| check_text(&a.1).cmp(&check_text(&b.1)))
        });
        let cursor = self.cursor();
        let cursor_key = self.key(cursor.line);
        self.buffer.step(|b| {
            b.set_lines_with_keys(start, pairs);
            if let Some(at) = (start..=end).find(|&l| b.key(l) == cursor_key) {
                b.set_cursor(Cursor {
                    line: at,
                    col: cursor.col.min(b.line_len(at)),
                });
            }
        });
        self.preferred_column = None;
        self.completed_first = !completed_first;
        true
    }

    /// Whether `line` is an unordered checkbox item (`- [ ]` or `- [x] `).
    fn is_check_item(&self, line: usize) -> bool {
        if line < self.body_start() || line >= self.buffer.line_count() || self.is_table_row(line) {
            return false;
        }
        let paragraph = markdown::parse(self.buffer.line(line));
        paragraph.check.is_some() && matches!(paragraph.block, markdown::Block::Bullet { .. })
    }

    fn edit_check(&mut self, line: usize, toggle: bool) -> bool {
        if line < self.body_start() || line >= self.buffer.line_count() || self.is_table_row(line) {
            return false;
        }
        let text = self.buffer.line(line);
        let paragraph = markdown::parse(text);
        let mut chars: Vec<char> = text.chars().collect();
        let added = match (paragraph.check, paragraph.block) {
            (Some(check), _) if toggle => {
                chars[check.col + 1] = if check.checked { ' ' } else { 'x' };
                None
            }
            (Some(_), _) => return false,
            (None, markdown::Block::Bullet { .. } | markdown::Block::Numbered) => {
                Some((paragraph.hang, "[ ] "))
            }
            (None, markdown::Block::Plain) => Some((0, "- [ ] ")),
            (None, markdown::Block::Heading(_)) => return false,
        };
        let cursor = self.cursor();
        if let Some((at, marker)) = added {
            chars.splice(at..at, marker.chars());
        }
        let text: String = chars.into_iter().collect();
        self.buffer.step(|b| {
            b.set_line(line, text);
            if let Some((at, marker)) = added.filter(|_| cursor.line == line) {
                let shift = if cursor.col >= at { marker.len() } else { 0 };
                b.set_cursor(Cursor {
                    line,
                    col: cursor.col + shift,
                });
            }
        });
        true
    }

    fn table_newline(&mut self) {
        self.buffer.step(|b| {
            let line = b.cursor().line;
            let range = table_range(b, line).expect("the cursor is in a table");
            let empty = table::cells(b.line(line)).iter().all(|c| c.text.is_empty());
            if empty && line + 1 == range.end && range.len() > 1 {
                b.set_line(line, String::new());
                b.set_cursor(Cursor { line, col: 0 });
            } else {
                add_row(b, line);
            }
        });
        self.preferred_column = None;
    }

    /// Backspace in a table never deletes pipes or padding, nor joins
    /// rows: at the start of a cell it moves to the end of the previous
    /// cell, and at the start of a row to the end of the row above; there,
    /// an empty row is deleted. Backspacing from the end of a table so
    /// deletes it all: an empty header goes with its separator, leaving an
    /// empty paragraph. Returns whether it did any of this; before the
    /// first row, Backspace joins it to the paragraph above as usual.
    fn backspace_in_table(&mut self) -> bool {
        if self.buffer.selection().is_some() {
            return false;
        }
        let Some(spot) = self.cell_spot() else {
            return false;
        };
        let line = self.cursor().line;
        let range = self.table_at(line).expect("the cursor is in a table");
        let cells = table::cells(self.buffer.line(line));
        let col = match spot {
            Spot::Cell(i, 0) if i > 0 => cells[i - 1].text.end,
            // A lone `|` has no cells yet: it is deleted as text.
            Spot::After if cells.is_empty() => return false,
            Spot::After => cells.last().map_or(0, |c| c.text.end),
            Spot::Before if line == range.start => return false,
            Spot::Cell(0, 0) | Spot::Before => {
                self.backspace_row(line, range);
                return true;
            }
            _ => return false,
        };
        self.set_cursor(Cursor { line, col });
        true
    }

    /// Backspace at the start of row `line` of table `range`.
    fn backspace_row(&mut self, line: usize, range: Range<usize>) {
        let buffer = &self.buffer;
        let is_body = |l: usize| !table::is_separator(buffer.line(l));
        let above = (range.start..line).rev().find(|&l| is_body(l));
        let empty = table::cells(buffer.line(line))
            .iter()
            .all(|c| c.text.is_empty());
        let others = range.clone().any(|l| l != line && is_body(l));
        self.buffer.step(|b| match above {
            Some(above) => {
                if empty {
                    b.remove_line(line);
                }
                let last = table::cells(b.line(above)).len().saturating_sub(1);
                to_cell(b, above, last);
            }
            // The header, emptied last: the table goes.
            None if empty && !others => {
                // Every other line of the table goes, so the header ends
                // up on the table's first.
                let start = range.start;
                for l in range.rev().filter(|&l| l != line) {
                    b.remove_line(l);
                }
                let line = start;
                b.set_line(line, String::new());
                b.set_cursor(Cursor { line, col: 0 });
            }
            None => b.set_cursor(Cursor { line, col: 0 }),
        });
        self.preferred_column = None;
    }

    /// Delete at the end of a cell's text moves to the start of the next
    /// one rather than deleting padding or a pipe. Returns whether it did.
    fn delete_in_table(&mut self) -> bool {
        if self.buffer.selection().is_some() {
            return false;
        }
        let into = match self.cell_spot() {
            Some(Spot::Cell(i, into)) => (i, into),
            // At the end of a row: the next line is not joined to it.
            Some(Spot::After) => return true,
            _ => return false,
        };
        let (i, into) = into;
        let line = self.cursor().line;
        let cells = table::cells(self.buffer.line(line));
        if into < cells[i].text.len() {
            return false;
        }
        let col = match cells.get(i + 1) {
            Some(next) => next.text.start,
            None => self.buffer.line_len(line),
        };
        self.set_cursor(Cursor { line, col });
        true
    }

    /// The cell the cursor is in: (column index, column count), if the
    /// cursor is in a table row's cell.
    pub fn table_cell(&self) -> Option<(usize, usize)> {
        let line = self.cursor().line;
        match self.cell_spot()? {
            Spot::Cell(i, _) => Some((i, table::cells(self.buffer.line(line)).len())),
            _ => None,
        }
    }

    /// Adds an empty row below the cursor's.
    pub fn add_table_row(&mut self) {
        self.guarded(|page| page.add_table_row_unguarded());
    }

    fn add_table_row_unguarded(&mut self) {
        if self.cell_spot().is_some() {
            let line = self.cursor().line;
            self.buffer.step(|b| add_row(b, line));
        }
    }

    /// Removes the cursor's row.
    pub fn delete_table_row(&mut self) {
        self.guarded(|page| page.delete_table_row_unguarded());
    }

    fn delete_table_row_unguarded(&mut self) {
        if self.cell_spot().is_some() {
            let Cursor { line, col } = self.cursor();
            self.buffer.step(|b| {
                b.remove_line(line);
                let line = line.min(b.line_count() - 1);
                b.set_cursor(Cursor { line, col });
            });
        }
    }

    /// Adds an empty column after the cursor's cell, and moves into it.
    pub fn add_table_column(&mut self) {
        self.guarded(|page| page.add_table_column_unguarded());
    }

    fn add_table_column_unguarded(&mut self) {
        if let Some((cell, _)) = self.table_cell() {
            self.edit_columns(cell + 1, |rows| table::insert_column(rows, cell + 1));
        }
    }

    /// Removes the cursor's column, unless it is the only one.
    pub fn delete_table_column(&mut self) {
        self.guarded(|page| page.delete_table_column_unguarded());
    }

    fn delete_table_column_unguarded(&mut self) {
        if let Some((cell, count)) = self.table_cell().filter(|(_, n)| *n > 1) {
            let to = cell.min(count - 2);
            self.edit_columns(to, |rows| table::remove_column(rows, cell));
        }
    }

    /// Replaces the cursor's table with `change` of its rows, and puts
    /// the cursor at the end of cell `to` of its row.
    fn edit_columns(&mut self, to: usize, change: impl Fn(&[&str]) -> Vec<String>) {
        let line = self.cursor().line;
        let Some(range) = self.table_at(line) else {
            return;
        };
        self.buffer.step(|b| {
            let rows: Vec<&str> = range.clone().map(|l| b.line(l)).collect();
            let lines = change(&rows);
            set_lines(b, range.start, lines);
            to_cell(b, line, to);
        });
        self.preferred_column = None;
    }
}

/// The lines of the table holding `line` of a page's buffer.
fn table_range(buffer: &TextBuffer, line: usize) -> Option<Range<usize>> {
    let is_row = |l: usize| l > 0 && l < buffer.line_count() && table::is_row(buffer.line(l));
    if !is_row(line) {
        return None;
    }
    let start = (1..=line).rev().take_while(|&l| is_row(l)).last()?;
    let end = (line..buffer.line_count())
        .take_while(|&l| is_row(l))
        .last()?
        + 1;
    Some(start..end)
}

/// Aligns the table the cursor is in, keeping the cursor in its cell.
fn realign(buffer: &mut TextBuffer) {
    let cursor = buffer.cursor();
    let Some(range) = table_range(buffer, cursor.line) else {
        return;
    };
    let (lines, col) = {
        let rows: Vec<&str> = range.clone().map(|l| buffer.line(l)).collect();
        table::align(&rows, Some((cursor.line - range.start, cursor.col)))
    };
    set_lines(buffer, range.start, lines);
    buffer.set_cursor(Cursor {
        line: cursor.line,
        col: col.unwrap_or(cursor.col),
    });
}

/// Sets the lines from `start` on to `lines`, where they differ.
fn set_lines(buffer: &mut TextBuffer, start: usize, lines: Vec<String>) {
    for (i, text) in lines.into_iter().enumerate() {
        if buffer.line(start + i) != text {
            buffer.set_line(start + i, text);
        }
    }
}

/// Moves to the end of the text of cell `cell` of table row `line`.
fn to_cell(buffer: &mut TextBuffer, line: usize, cell: usize) {
    let cells = table::cells(buffer.line(line));
    if let Some(c) = cells.get(cell).or(cells.last()) {
        buffer.set_cursor(Cursor {
            line,
            col: c.text.end,
        });
    }
}

/// Adds an empty row after row `line` and moves into its first cell. A
/// row added under a lone header gets the separator first.
fn add_row(buffer: &mut TextBuffer, line: usize) {
    let range = table_range(buffer, line).expect("adding to a table");
    let mut at = line + 1;
    if line == range.start {
        if at < range.end && table::is_separator(buffer.line(at)) {
            at += 1;
        } else if range.len() == 1 {
            buffer.insert_line(at, table::SEPARATOR_ROW.to_owned());
            at += 1;
        }
    }
    buffer.insert_line(at, table::EMPTY_ROW.to_owned());
    buffer.set_cursor(Cursor { line: at, col: 1 });
    realign(buffer);
}

/// Log and file notes: a header of [`LogLine`]s below the title, then
/// the shown session's text (a file note's file). The header is the
/// page's to keep up to date, but for the name and path typed after
/// their labels; edits that would change the rest are undone before
/// anyone sees them.
impl Page {
    pub fn log(&self) -> Option<&Log> {
        self.log.as_ref()
    }

    /// A new log note with `title`, no input file yet.
    pub fn new_log(id: NodeId, title: String) -> Self {
        Self::from_log(id, title, Log::default())
    }

    /// A new file note with `title`, no file yet.
    pub fn new_file(id: NodeId, title: String) -> Self {
        Self::from_log(id, title, log::file(String::new()))
    }

    /// What an untitled log note goes by: `log: ` and its input file's
    /// name (no folders); a file note, its file's name. `None` for a note
    /// with a title or without a file.
    pub fn title_hint(&self) -> Option<String> {
        let log = self
            .log
            .as_ref()
            .filter(|_| self.title().trim().is_empty())?;
        let input = log.input.trim().trim_end_matches('/');
        let name = input.rsplit('/').next().filter(|n| !n.is_empty())?;
        Some(match log.kind {
            Kind::Log => format!("log: {name}"),
            Kind::File => name.to_owned(),
        })
    }

    /// The title, or for an untitled log or file note its
    /// [`Self::title_hint`].
    pub fn shown_title(&self) -> std::borrow::Cow<'_, str> {
        match self.title_hint() {
            Some(hint) => hint.into(),
            None => self.title().into(),
        }
    }

    fn is_file_note(&self) -> bool {
        self.log.as_ref().is_some_and(|l| l.kind == Kind::File)
    }

    /// The header's lines, in order from line 1. None on other notes.
    fn header(&self) -> Vec<LogLine> {
        let Some(log) = &self.log else {
            return Vec::new();
        };
        let lines: &[LogLine] = match log.kind {
            Kind::Log => &[LogLine::Conflict, LogLine::Links, LogLine::Time],
            Kind::File => &[LogLine::Conflict, LogLine::Input],
        };
        lines
            .iter()
            .copied()
            .filter(|l| log.conflict || *l != LogLine::Conflict)
            .collect()
    }

    /// The header line `line` is, on a log or file note.
    pub fn log_line(&self, line: usize) -> Option<LogLine> {
        self.header().get(line.checked_sub(1)?).copied()
    }

    /// The line of header line `kind`, if the note has one.
    fn header_line(&self, kind: LogLine) -> Option<usize> {
        Some(self.header().iter().position(|l| *l == kind)? + 1)
    }

    /// The first line of the text: 1, or below a log note's header.
    pub fn body_start(&self) -> usize {
        1 + self.header().len()
    }

    /// The paragraph a link end at `line` is saved as: counted from the
    /// first line of the text; `None` for the title, which stands for the
    /// whole page, and for a log note's header.
    pub fn paragraph_index(&self, line: usize) -> Option<usize> {
        line.checked_sub(self.body_start())
    }

    /// The line of saved paragraph `index` (see [`Self::paragraph_index`]).
    pub fn line_of_paragraph(&self, index: usize) -> usize {
        index + self.body_start()
    }

    /// Whether `line` is a list item (a bullet or a number).
    fn is_list_item(&self, line: usize) -> bool {
        matches!(
            markdown::parse(self.buffer.line(line)).block,
            markdown::Block::Bullet { .. } | markdown::Block::Numbered
        )
    }

    /// The leading spaces of `line`.
    fn indent_of(&self, line: usize) -> usize {
        self.buffer
            .line(line)
            .chars()
            .take_while(|&c| c == ' ')
            .count()
    }

    /// The lines paragraph `line` covers, as `(first, last)`: a non-list
    /// line directly above a list is the list's parent and covers the
    /// whole list (nested and checkbox items included, a blank line
    /// breaking it); a list item covers itself and its own nested list
    /// (items indented deeper); any other line, the title and a log
    /// note's header cover themselves alone.
    pub fn paragraph_range(&self, line: usize) -> (usize, usize) {
        let count = self.buffer.line_count();
        if line >= count || line < self.body_start() {
            return (line, line);
        }
        if self.is_list_item(line) {
            let indent = self.indent_of(line);
            let mut end = line;
            while end + 1 < count && self.is_list_item(end + 1) && self.indent_of(end + 1) > indent
            {
                end += 1;
            }
            (line, end)
        } else if !self.buffer.line(line).trim().is_empty()
            && !self.is_table_row(line)
            && line + 1 < count
            && self.is_list_item(line + 1)
        {
            let mut end = line + 1;
            while end + 1 < count && self.is_list_item(end + 1) {
                end += 1;
            }
            (line, end)
        } else {
            (line, line)
        }
    }

    /// The links on header line `line`: the columns of each label, and
    /// what it does.
    pub fn log_links(&self, line: usize) -> Vec<(Range<usize>, LogLink)> {
        let input = INPUT_LABEL.chars().count();
        match self.log_line(line) {
            Some(LogLine::Input) => vec![(0..input, LogLink::Input)],
            Some(LogLine::Links) => {
                let text = self.buffer.line(line);
                let Some((name, _)) = parse_links(text) else {
                    return Vec::new();
                };
                let session = self.session_label().chars().count();
                let at = session + 1 + name.chars().count() + LINK_GAP.len();
                vec![
                    (0..session, LogLink::Session),
                    (at..at + input, LogLink::Input),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// The link at column `col` of `line`, if one is there.
    pub fn log_link_at(&self, line: usize, col: usize) -> Option<LogLink> {
        self.log_links(line)
            .into_iter()
            .find(|(cols, _)| cols.contains(&col))
            .map(|(_, link)| link)
    }

    /// `(n) session:`, counting the sessions.
    fn session_label(&self) -> String {
        let count = self.log.as_ref().map_or(0, |l| l.sessions.len());
        format!("({count}) session:")
    }

    /// The session name typed on the links line.
    fn typed_name(&self) -> Option<&str> {
        let line = self.header_line(LogLine::Links)?;
        parse_links(self.buffer.line(line)).map(|(name, _)| name)
    }

    /// The input file path as typed (maybe not in use yet).
    pub fn typed_input(&self) -> Option<&str> {
        if let Some(line) = self.header_line(LogLine::Links) {
            return parse_links(self.buffer.line(line)).map(|(_, path)| path);
        }
        let line = self.header_line(LogLine::Input)?;
        let text = self.buffer.line(line);
        text.strip_prefix(INPUT_LABEL)
            .map(|rest| rest.strip_prefix(' ').unwrap_or(rest))
    }

    /// The text of header line `kind`, with `name` and `path` typed after
    /// their labels.
    fn header_text(&self, kind: LogLine, name: &str, path: &str) -> String {
        let log = self.log.as_ref();
        match kind {
            LogLine::Conflict if self.is_file_note() => MISSING_TEXT.to_owned(),
            LogLine::Conflict => CONFLICT_TEXT.to_owned(),
            LogLine::Input => format!("{INPUT_LABEL} {path}"),
            LogLine::Links => format!(
                "{} {name}{LINK_GAP}{INPUT_LABEL} {path}",
                self.session_label()
            ),
            LogLine::Time => match log.and_then(|l| l.shown.as_deref()) {
                Some(key) => log::display_time(key),
                None => NO_SESSION_TEXT.to_owned(),
            },
        }
    }

    /// Rewrites the header from the log, outside the history, keeping
    /// what is typed after the labels.
    fn refresh_header(&mut self) {
        self.rewrite_header(None, None);
    }

    /// Rewrites the header from the log, outside the history, with `name`
    /// and `path` after their labels (else what is typed there, else the
    /// log's).
    fn rewrite_header(&mut self, name: Option<String>, path: Option<String>) {
        let Some(log) = &self.log else {
            return;
        };
        let stored = log
            .shown
            .as_ref()
            .and_then(|k| log.sessions.get(k))
            .and_then(|s| s.name.clone());
        let input = log.input.clone();
        let name = name
            .or_else(|| self.typed_name().map(str::to_owned))
            .or(stored)
            .unwrap_or_default();
        let path = path
            .or_else(|| self.typed_input().map(str::to_owned))
            .unwrap_or(input);
        for (i, kind) in self.header().into_iter().enumerate() {
            let text = self.header_text(kind, &name, &path);
            if text != self.buffer.line(i + 1) {
                self.buffer.set_line_quietly(i + 1, text);
            }
        }
    }

    /// The shown session's text as the note has it: its lines below the
    /// header.
    fn body(&self) -> String {
        self.paragraphs().collect::<Vec<_>>().join("\n")
    }

    /// The text of the shown session, as stored.
    fn shown_text(&self) -> String {
        let Some(log) = &self.log else {
            return String::new();
        };
        log.shown
            .as_ref()
            .and_then(|k| log.sessions.get(k))
            .map(|s| s.text.clone())
            .unwrap_or_default()
    }

    /// Stores the shown session's text and typed name in the log.
    fn sync_shown(&mut self) {
        let body = self.body();
        let name = self.typed_name().map(|n| n.trim().to_owned());
        let Some(log) = &mut self.log else {
            return;
        };
        if let Some(session) = log.shown.as_ref().and_then(|k| log.sessions.get_mut(k)) {
            session.text = body;
            session.name = name.filter(|n| !n.is_empty());
        }
    }

    /// Every session of a log note, the shown one as the note has it, to
    /// save. Sessions with no text and no name are left out, but for the
    /// live one. A file note keeps none.
    pub fn log_sessions(&self) -> BTreeMap<String, Session> {
        let Some(log) = self.log.as_ref().filter(|l| l.kind == Kind::Log) else {
            return BTreeMap::new();
        };
        let name = self.typed_name().map(|n| n.trim().to_owned());
        log.sessions
            .iter()
            .map(|(key, session)| match log.shown.as_ref() == Some(key) {
                true => {
                    let name = name.clone().filter(|n| !n.is_empty());
                    let text = self.body();
                    (key.clone(), Session { name, text })
                }
                false => (key.clone(), session.clone()),
            })
            .filter(|(k, s)| log.live.as_ref() == Some(k) || !s.text.is_empty() || s.name.is_some())
            .collect()
    }

    /// The live session's text: what its input file should hold.
    pub fn live_text(&self) -> Option<String> {
        let log = self.log.as_ref()?;
        let live = log.live.as_ref()?;
        if log.shown.as_ref() == Some(live) {
            Some(self.body())
        } else {
            log.sessions.get(live).map(|s| s.text.clone())
        }
    }

    /// Puts `text`, read from the input file, in the live session.
    /// Returns whether that changed it.
    pub fn set_live_text(&mut self, text: &str) -> bool {
        if self.live_text().is_none_or(|t| t == text) {
            return false;
        }
        let start = self.body_start();
        let Some(log) = &mut self.log else {
            return false;
        };
        let live = log.live.clone();
        if log.shown == live {
            let lines = text.split('\n').map(str::to_owned).collect();
            self.buffer.replace_lines_quietly(start, lines);
        } else if let Some(session) = live.and_then(|k| log.sessions.get_mut(&k)) {
            session.text = text.to_owned();
        }
        true
    }

    /// Starts a session at `key` (a [`log::timestamp`]; a file note's is
    /// [`log::FILE_SESSION`]): the input file was just created (or
    /// opened). The note goes on showing the live session.
    /// Takes the state of `old`'s log that the notes file does not keep
    /// (its live session, the one shown, whether its input file could be
    /// used, and a file note's text), when this is `old` read again from
    /// the file while its input file stays open.
    pub fn keep_live_log(&mut self, old: &Page) {
        let Some(was) = &old.log else {
            return;
        };
        let live_text = old.live_text();
        let Some(log) = &mut self.log else {
            return;
        };
        log.live = was.live.clone();
        log.ended = was.ended.clone();
        log.conflict = was.conflict;
        if log.kind == Kind::File {
            log.sessions = was.sessions.clone();
        }
        if let (Some(live), Some(text)) = (&was.live, live_text) {
            let session = log.sessions.entry(live.clone()).or_insert(Session {
                name: None,
                text: String::new(),
            });
            session.text = text;
        }
        // Shown as it was, its text drawn afresh.
        if let Some(shown) = &was.shown {
            self.show_log_session(shown);
        }
    }

    pub fn start_log_session(&mut self, key: String) {
        self.sync_shown();
        let Some(log) = &mut self.log else {
            return;
        };
        let follow = log.shown.is_none()
            || log.shown == log.live
            || (log.live.is_none()
                && log
                    .ended
                    .as_ref()
                    .is_none_or(|e| log.shown.as_ref() == Some(e)));
        log.ended = None;
        log.sessions.entry(key.clone()).or_default();
        log.live = Some(key.clone());
        if follow {
            self.show_log_session(&key);
        } else {
            self.refresh_header();
        }
    }

    /// Ends the live session: its input file is gone. A file note keeps
    /// its last text, but it can no longer be edited.
    pub fn end_log_session(&mut self) {
        if let Some(log) = &mut self.log {
            log.ended = log.live.take();
            if log.kind == Kind::File {
                log.sessions.clear();
                log.shown = None;
                log.ended = None;
            }
        }
        self.refresh_header();
    }

    /// Shows session `key` (in place of the one shown). Undo starts
    /// afresh: its steps were in another session's text.
    pub fn show_log_session(&mut self, key: &str) {
        self.sync_shown();
        let Some(log) = &mut self.log else {
            return;
        };
        if !log.sessions.contains_key(key) {
            return;
        }
        log.shown = Some(key.to_owned());
        let name = log.sessions[key].name.clone().unwrap_or_default();
        let text = self.shown_text();
        let start = self.body_start();
        let lines = text.split('\n').map(str::to_owned).collect();
        self.buffer.replace_lines_quietly(start, lines);
        self.buffer.clear_history();
        // The typed name was the old session's.
        self.rewrite_header(Some(name), None);
        if self.cursor().line >= start {
            self.set_cursor(Cursor {
                line: start,
                col: 0,
            });
        }
    }

    /// Sets the input file in use, writing it after its label.
    pub fn set_log_input(&mut self, input: String) {
        let Some(log) = &mut self.log else {
            return;
        };
        log.input = input.clone();
        self.rewrite_header(None, Some(input));
    }

    /// Notes whether the input file could not be used, which shows the
    /// conflict line.
    pub fn set_log_conflict(&mut self, conflict: bool) {
        let Some(log) = &mut self.log else {
            return;
        };
        if log.conflict == conflict {
            return;
        }
        log.conflict = conflict;
        if conflict {
            self.buffer.insert_line_quietly(1, String::new());
        } else {
            self.buffer.remove_line_quietly(1);
        }
        self.refresh_header();
    }

    /// Whether `text` keeps the fixed parts of header line `kind`, whose
    /// text was `old`.
    fn header_intact(&self, kind: LogLine, old: &str, text: &str) -> bool {
        match kind {
            LogLine::Conflict | LogLine::Time => text == old,
            LogLine::Input => text.starts_with(&format!("{INPUT_LABEL} ")),
            LogLine::Links => {
                text.starts_with(&format!("{} ", self.session_label()))
                    && parse_links(text).is_some()
            }
        }
    }

    /// Runs `edit`, then, on a log or file note, undoes it if it changed
    /// the header (but for what is typed after its labels), or text there
    /// is no session (or file) for.
    /// Returns whether the edit was kept.
    fn guarded(&mut self, edit: impl FnOnce(&mut Self)) -> bool {
        let Some(log) = &self.log else {
            edit(self);
            return true;
        };
        let start = self.body_start();
        let keys: Vec<ParagraphKey> = (0..start).map(|l| self.key(l)).collect();
        let header: Vec<String> = (1..start).map(|l| self.buffer.line(l).to_owned()).collect();
        let body = log
            .shown
            .is_none()
            .then(|| self.buffer.lines()[start..].to_vec());
        let checkpoint = self.buffer.checkpoint();
        let preferred = self.preferred_column;
        edit(self);
        let b = &self.buffer;
        let intact = b.line_count() > start
            && (0..start).all(|l| b.key(l) == keys[l])
            && self
                .header()
                .into_iter()
                .zip(&header)
                .enumerate()
                .all(|(i, (kind, old))| self.header_intact(kind, old, b.line(i + 1)))
            && body.is_none_or(|lines| b.lines()[start..] == lines[..]);
        if intact {
            self.refresh_header();
        } else {
            self.buffer.roll_back(checkpoint);
            self.preferred_column = preferred;
        }
        intact
    }
}

/// The marker the list item after one in `text` starts with, with its
/// indent and the space after it: the same bullet, or the next number.
/// `None` if `text` is not a list item.
/// A checkbox item's text after its marker and box, which it sorts by.
fn check_text(line: &str) -> String {
    let hang = markdown::parse(line).hang;
    line.chars().skip(hang).collect()
}

/// Whether a checkbox item's box is ticked.
fn is_checked(line: &str) -> bool {
    markdown::parse(line)
        .check
        .is_some_and(|check| check.checked)
}

fn next_list_marker(text: &str) -> Option<String> {
    let paragraph = markdown::parse(text);
    let marker: String = match paragraph.check {
        // The next task starts open.
        Some(check) => text.chars().take(check.col).chain("[ ] ".chars()).collect(),
        None => text.chars().take(paragraph.hang).collect(),
    };
    match paragraph.block {
        markdown::Block::Bullet { .. } => Some(marker),
        markdown::Block::Numbered => {
            let indent = marker.len() - marker.trim_start().len();
            let digits: String = marker[indent..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let number: u64 = digits.parse().ok()?;
            let rest = &marker[indent + digits.len()..];
            Some(format!("{}{}{rest}", &marker[..indent], number + 1))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, paragraphs: &[&str]) -> Page {
        Page::from_parts(
            NodeId::from("p"),
            title.into(),
            paragraphs.iter().map(|p| p.to_string()).collect(),
        )
    }

    fn at(line: usize, col: usize) -> Cursor {
        Cursor { line, col }
    }

    #[test]
    fn first_line_is_the_title() {
        let page = page("Groceries", &["milk", "eggs"]);
        assert_eq!(page.title(), "Groceries");
        let paragraphs: Vec<_> = page.paragraphs().collect();
        assert_eq!(paragraphs, ["milk", "eggs"]);
    }

    #[test]
    fn enter_on_the_title_starts_the_first_paragraph() {
        let mut page = Page::new(NodeId::from("p"));
        page.insert("Title");
        page.apply(EditCommand::Newline, 90);
        page.insert("body");
        assert_eq!(page.title(), "Title");
        assert_eq!(page.paragraphs().count(), 1);
    }

    #[test]
    fn title_rows_leave_room_for_the_prefix() {
        let page = page("abcdefgh", &["abcdefgh"]);
        assert_eq!(page.rows(0, 6), [0..4, 4..8]);
        assert_eq!(page.rows(1, 6), [0..6, 6..8]);
    }

    #[test]
    fn up_and_down_move_through_wrapped_rows() {
        // Paragraph wraps as "aaa ", "bbb ", "ccc" at width 4.
        let mut page = page("t", &["aaa bbb ccc", "dd"]);
        page.set_cursor(at(1, 1));
        page.apply(EditCommand::Move(Motion::Down), 4);
        assert_eq!(page.cursor(), at(1, 5));
        page.apply(EditCommand::Move(Motion::Down), 4);
        assert_eq!(page.cursor(), at(1, 9));
        page.apply(EditCommand::Move(Motion::Down), 4);
        assert_eq!(page.cursor(), at(2, 1));
        page.apply(EditCommand::Move(Motion::Up), 4);
        page.apply(EditCommand::Move(Motion::Up), 4);
        assert_eq!(page.cursor(), at(1, 5));
    }

    #[test]
    fn vertical_movement_keeps_screen_column_across_title_prefix() {
        let mut page = page("title", &["paragraph"]);
        page.set_cursor(at(1, 6));
        page.apply(EditCommand::Move(Motion::Up), 90);
        // Screen column 6 is title column 4, after the "# " prefix.
        assert_eq!(page.cursor(), at(0, 4));
        page.apply(EditCommand::Move(Motion::Down), 90);
        assert_eq!(page.cursor(), at(1, 6));
    }

    #[test]
    fn vertical_movement_stops_at_edges() {
        let mut page = page("t", &["x"]);
        page.apply(EditCommand::Move(Motion::Up), 90);
        assert_eq!(page.cursor(), at(0, 0));
        page.set_cursor(at(1, 1));
        page.apply(EditCommand::Move(Motion::Down), 90);
        assert_eq!(page.cursor(), at(1, 1));
    }

    #[test]
    fn shift_down_selects_by_wrapped_row() {
        let mut page = page("t", &["aaa bbb ccc"]);
        page.set_cursor(at(1, 1));
        page.apply(EditCommand::Select(Motion::Down), 4);
        assert_eq!(page.buffer().selected_text().as_deref(), Some("aa b"));
        page.apply(EditCommand::Move(Motion::Up), 4);
        assert_eq!(page.buffer().selection(), None);
        assert_eq!(page.cursor(), at(1, 1));
    }

    #[test]
    fn set_title_replaces_the_title_as_one_undo_step() {
        let mut p = page("Ru", &["body"]);
        p.set_cursor(Cursor { line: 0, col: 1 });
        p.set_title("Rust");
        assert_eq!(p.buffer().lines(), ["Rust", "body"]);
        assert_eq!(p.cursor(), Cursor { line: 0, col: 4 });
        p.apply(EditCommand::Undo, 80);
        assert_eq!(p.title(), "Ru");
    }

    #[test]
    fn empty_and_title_only_pages() {
        assert!(page("", &["", "  "]).is_empty());
        let title = page("t", &[" "]);
        assert!(!title.is_empty());
        assert!(title.is_title_only());
        assert!(!page("t", &["text"]).is_title_only());
    }

    fn typed(page: &mut Page, keys: &str) {
        for c in keys.chars() {
            let command = match c {
                '\n' => EditCommand::Newline,
                '\t' => EditCommand::NextCell,
                '<' => EditCommand::PreviousCell,
                '\x08' => EditCommand::Backspace,
                c => EditCommand::Insert(c.to_string()),
            };
            page.apply(command, 90);
        }
    }

    fn lines(page: &Page) -> Vec<&str> {
        page.buffer().lines()[1..]
            .iter()
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn a_table_is_typed_with_pipes_tab_and_enter() {
        let mut p = page("T", &[]);
        p.set_cursor(at(0, 1));
        typed(&mut p, "\n|Name|Qty\tApple\t3\tPear\t12");
        assert_eq!(
            lines(&p),
            [
                "| Name  | Qty |",
                "|-------|-----|",
                "| Apple | 3   |",
                "| Pear  | 12  |",
            ]
        );
        assert_eq!(p.cursor(), at(4, 12));
        // Enter adds a row; Enter on that empty last row ends the table.
        typed(&mut p, "\n\nafter");
        assert_eq!(lines(&p)[4..], ["after"]);
    }

    #[test]
    fn spaces_inside_cells_are_typed_normally() {
        let mut p = page("T", &["|"]);
        p.set_cursor(at(1, 1));
        typed(&mut p, "green ones|x");
        assert_eq!(lines(&p), ["| green ones | x   |"]);
    }

    #[test]
    fn shift_tab_goes_back_and_tab_skips_the_separator() {
        let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
        p.set_cursor(at(1, 3));
        typed(&mut p, "\t");
        assert_eq!(p.cursor(), at(1, 9), "end of b");
        typed(&mut p, "\t");
        assert_eq!(p.cursor(), at(3, 3), "end of c");
        typed(&mut p, "<<");
        assert_eq!(p.cursor(), at(1, 3));
        typed(&mut p, "<");
        assert_eq!(p.cursor(), at(1, 3), "stays in the first cell");
    }

    #[test]
    fn up_and_down_step_over_the_separator() {
        let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
        p.set_cursor(at(1, 7));
        p.apply(EditCommand::Move(Motion::Down), 90);
        assert_eq!(p.cursor(), at(3, 7));
        p.apply(EditCommand::Move(Motion::Up), 90);
        assert_eq!(p.cursor(), at(1, 7));
    }

    #[test]
    fn backspace_at_a_cell_start_moves_back_a_cell() {
        let mut p = page("T", &["| ab  | c   |"]);
        p.set_cursor(at(1, 9));
        typed(&mut p, "\x08");
        assert_eq!(lines(&p), ["| ab  |     |"]);
        typed(&mut p, "\x08");
        assert_eq!(p.cursor(), at(1, 4), "end of ab");
        typed(&mut p, "\x08");
        assert_eq!(lines(&p), ["| a   |     |"]);
    }

    #[test]
    fn typing_in_a_table_undoes_with_its_alignment() {
        let mut p = page("T", &["| a   |", "| b   |"]);
        p.set_cursor(at(2, 3));
        typed(&mut p, "cdef");
        assert_eq!(lines(&p), ["| a     |", "| bcdef |"]);
        p.apply(EditCommand::Undo, 90);
        assert_eq!(lines(&p), ["| a   |", "| b   |"]);
    }

    #[test]
    fn rows_and_columns_are_added_and_deleted() {
        let mut p = page("T", &["| a | b |", "|---|---|", "| c | d |"]);
        p.set_cursor(at(3, 3));
        p.add_table_column();
        assert_eq!(lines(&p)[2], "| c   |     | d   |");
        assert_eq!(p.cursor(), at(3, 8));
        p.delete_table_column();
        assert_eq!(lines(&p)[0], "| a   | b   |");
        p.add_table_row();
        assert_eq!(lines(&p).len(), 4);
        assert_eq!(p.cursor().line, 4);
        p.delete_table_row();
        assert_eq!(lines(&p).len(), 3);
        assert_eq!(p.table_cell(), Some((0, 2)));
    }

    #[test]
    fn table_rows_do_not_wrap() {
        let p = page("T", &["| a long row of text |"]);
        assert_eq!(p.rows(1, 5), vec![0..22; 1]);
    }

    #[test]
    fn backspacing_through_a_table_deletes_it() {
        let mut p = page("T", &["before"]);
        p.set_cursor(at(1, 6));
        typed(&mut p, "\n|Fruit|Qty\tApple\t3\tPear\t12");
        let mut longest = p.buffer().text().chars().count();
        for _ in 0..200 {
            p.apply(EditCommand::Backspace, 90);
            let len = p.buffer().text().chars().count();
            assert!(len <= longest, "grew to {:?}", p.buffer().text());
            longest = len;
        }
        assert_eq!(p.buffer().text(), "");

        let mut lone = page("T", &[]);
        lone.set_cursor(at(0, 1));
        typed(&mut lone, "\n|\x08");
        assert_eq!(lines(&lone), [""], "a lone pipe is deleted");
    }

    #[test]
    fn backspace_at_a_row_start_goes_to_the_row_above() {
        let mut p = page("T", &["| a   | b   |", "|-----|-----|", "| c   | d   |"]);
        p.set_cursor(at(3, 2));
        typed(&mut p, "\x08");
        assert_eq!(p.cursor(), at(1, 9), "end of b, over the separator");
        assert_eq!(lines(&p).len(), 3, "a row with text stays");
    }

    #[test]
    fn delete_at_the_end_of_a_row_does_not_join_the_next() {
        let mut p = page("T", &["| a   |", "| b   |"]);
        p.set_cursor(at(1, 7));
        p.apply(EditCommand::Delete, 90);
        assert_eq!(lines(&p), ["| a   |", "| b   |"]);
    }

    #[test]
    fn enter_in_a_list_item_continues_the_list() {
        let mut p = page("T", &["- milk", "  9. eggs", "* "]);
        p.set_cursor(at(1, 6));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().line(2), "- ");
        assert_eq!(p.cursor(), at(2, 2));
        p.insert("bread");
        p.set_cursor(at(3, 9));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().line(4), "  10. ");
        assert_eq!(p.cursor(), at(4, 6));
        // One undo takes the new item away whole.
        p.apply(EditCommand::Undo, 80);
        assert_eq!(p.buffer().line_count(), 5);
        assert_eq!(p.buffer().line(3), "  9. eggs");
    }

    #[test]
    fn enter_on_an_empty_list_item_ends_the_list() {
        let mut p = page("T", &["- milk", "- "]);
        p.set_cursor(at(2, 2));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().lines(), ["T", "- milk", ""]);
        assert_eq!(p.cursor(), at(2, 0));
        // Before the marker, and outside lists, Enter splits as usual.
        p.set_cursor(at(1, 0));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().lines(), ["T", "", "- milk", ""]);
    }

    #[test]
    fn enter_in_a_task_starts_an_open_task() {
        let mut p = page("T", &["- [x] milk", "- [ ] "]);
        p.set_cursor(at(1, 10));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().line(2), "- [ ] ");
        assert_eq!(p.cursor(), at(2, 6));
        // An empty task ends the list.
        p.set_cursor(at(3, 6));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.buffer().line(3), "");
    }

    #[test]
    fn toggle_check_ticks_clears_and_adds_checkboxes() {
        let mut p = page(
            "T",
            &["- [ ] milk", "  1. [X] eggs", "* bread", "jam", "## Shop"],
        );
        assert!(p.toggle_check(1));
        assert_eq!(p.buffer().line(1), "- [x] milk");
        assert!(p.toggle_check(1));
        assert_eq!(p.buffer().line(1), "- [ ] milk");
        assert!(p.toggle_check(2));
        assert_eq!(p.buffer().line(2), "  1. [ ] eggs");
        // A list item gets a box after its marker, the cursor kept on
        // its text.
        p.set_cursor(at(3, 4));
        assert!(p.toggle_check(3));
        assert_eq!(p.buffer().line(3), "* [ ] bread");
        assert_eq!(p.cursor(), at(3, 8));
        assert!(p.toggle_check(4));
        assert_eq!(p.buffer().line(4), "- [ ] jam");
        // No box on the title or a heading.
        assert!(!p.toggle_check(0));
        assert!(!p.toggle_check(5));
        assert_eq!(p.buffer().line(5), "## Shop");
        // Each toggle is one undo step.
        p.apply(EditCommand::Undo, 80);
        assert_eq!(p.buffer().line(4), "jam");
    }

    #[test]
    fn sort_checks_puts_completed_last_then_first_and_back() {
        let mut p = page(
            "T",
            &[
                "intro",
                "- [ ] zebra",
                "- [x] Apple",
                "- [ ] mango",
                "- [x] banana",
                "1. [ ] numbered",
                "- plain bullet",
                "outro",
            ],
        );
        p.set_cursor(at(2, 6));
        // First press: open items first, completed last, each group by
        // text; numbered items and plain bullets are left alone; the
        // cursor stays on its paragraph.
        assert!(p.sort_checks());
        let lines: Vec<&str> = (0..p.buffer().line_count())
            .map(|l| p.buffer().line(l))
            .collect();
        assert_eq!(
            lines,
            [
                "T",
                "intro",
                "- [ ] mango",
                "- [ ] zebra",
                "- [x] Apple",
                "- [x] banana",
                "1. [ ] numbered",
                "- plain bullet",
                "outro"
            ]
        );
        assert_eq!(p.cursor().line, 3, "the cursor followed its item");
        // Second press: completed first, then open, and back again.
        assert!(p.sort_checks());
        let lines: Vec<&str> = (0..p.buffer().line_count())
            .map(|l| p.buffer().line(l))
            .collect();
        assert_eq!(
            lines,
            [
                "T",
                "intro",
                "- [x] Apple",
                "- [x] banana",
                "- [ ] mango",
                "- [ ] zebra",
                "1. [ ] numbered",
                "- plain bullet",
                "outro"
            ]
        );
        assert!(p.sort_checks());
        assert_eq!(p.buffer().line(2), "- [ ] mango");
        // Each sort is one undo step.
        p.apply(EditCommand::Undo, 80);
        assert_eq!(p.buffer().line(2), "- [x] Apple");
    }

    #[test]
    fn sort_checks_keeps_paragraph_keys_with_their_lines() {
        let mut p = page("T", &["- [ ] b", "- [x] a"]);
        let (key_b, key_a) = (p.key(1), p.key(2));
        p.set_cursor(at(1, 0));
        assert!(p.sort_checks());
        assert_eq!(p.buffer().line(1), "- [ ] b");
        assert_eq!(p.buffer().line(2), "- [x] a");
        assert_eq!(p.key(1), key_b, "links follow the paragraph, not the line");
        assert_eq!(p.key(2), key_a);
    }

    #[test]
    fn sort_checks_ignores_paragraphs_without_checkbox_items() {
        let mut p = page("T", &["- [ ] only", "plain", "- bullet", "1. [ ] num"]);
        for line in [0, 2, 3, 4] {
            p.set_cursor(at(line, 0));
            assert!(!p.sort_checks(), "line {line}");
        }
        assert_eq!(p.buffer().line(1), "- [ ] only");
    }

    #[test]
    fn checklist_lines_turns_each_paragraph_in_a_range_into_an_open_task() {
        let mut p = page("T", &["- [x] milk", "* bread", "jam", "## Shop", "plain"]);
        assert!(p.checklist_lines(1, 5));
        // A task keeps its tick; a list item gets an open box after its
        // marker; plain paragraphs become open tasks; a heading is left.
        assert_eq!(p.buffer().line(1), "- [x] milk");
        assert_eq!(p.buffer().line(2), "* [ ] bread");
        assert_eq!(p.buffer().line(3), "- [ ] jam");
        assert_eq!(p.buffer().line(4), "## Shop");
        assert_eq!(p.buffer().line(5), "- [ ] plain");
        // Running it again changes nothing.
        assert!(!p.checklist_lines(1, 5));
        // The title is never touched.
        assert!(!p.checklist_lines(0, 0));
        assert_eq!(p.buffer().line(0), "T");
    }

    fn log_page() -> Page {
        let sessions = BTreeMap::from([(
            "2026-01-01T09:00:00Z".to_owned(),
            Session {
                name: Some("first".into()),
                text: "old\nlines".into(),
            },
        )]);
        Page::from_log(
            NodeId::from("l"),
            "Build".into(),
            Log::new("./build.log".into(), sessions),
        )
    }

    #[test]
    fn a_log_note_shows_its_links_and_time_then_its_session() {
        let p = log_page();
        assert_eq!(
            p.buffer().lines(),
            [
                "Build",
                "(1) session: first  input file: ./build.log",
                "2026-01-01 09:00:00 UTC",
                "old",
                "lines"
            ]
        );
        assert_eq!(p.body_start(), 3);
        assert_eq!(p.log_line(1), Some(LogLine::Links));
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
        assert_eq!(
            (p.paragraph_index(2), p.paragraph_index(4)),
            (None, Some(1))
        );
        assert_eq!(p.line_of_paragraph(1), 4);
        assert_eq!(
            p.log_links(1),
            [(0..12, LogLink::Session), (20..31, LogLink::Input)]
        );
        assert_eq!(p.log_link_at(1, 25), Some(LogLink::Input));
        assert_eq!(p.log_link_at(1, 15), None, "the name");
        assert_eq!(p.typed_input(), Some("./build.log"));
    }

    #[test]
    fn edits_to_a_log_notes_fixed_text_are_undone() {
        let mut p = log_page();
        let before = p.buffer().lines().to_vec();
        // In a label, on the time line, joining the text to the header,
        // splitting the links line, or into the gap between the links:
        // all refused.
        for (cursor, command) in [
            (at(1, 3), EditCommand::Insert("x".into())),
            (at(1, 25), EditCommand::Insert("x".into())),
            (at(2, 2), EditCommand::Insert("x".into())),
            (at(3, 0), EditCommand::Backspace),
            (at(2, 23), EditCommand::Delete),
            (at(1, 15), EditCommand::Newline),
            (at(1, 13), EditCommand::Backspace),
            (at(1, 19), EditCommand::Backspace),
        ] {
            p.set_cursor(cursor);
            p.apply(command.clone(), 80);
            assert_eq!(p.buffer().lines(), before, "{command:?} at {cursor:?}");
        }
        // The name, the path and the text can be typed.
        p.set_cursor(at(1, 43));
        p.insert("2");
        p.set_cursor(at(1, 18));
        p.insert("!");
        p.set_cursor(at(4, 5));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(
            p.buffer().line(1),
            "(1) session: first!  input file: ./build.log2"
        );
        assert_eq!(p.typed_input(), Some("./build.log2"));
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines", ""]);
        // Enter on the title goes to the text.
        p.set_cursor(at(0, 2));
        p.apply(EditCommand::Newline, 80);
        assert_eq!(p.cursor(), at(3, 0));
        // Undo takes back typing, not the header.
        p.apply(EditCommand::Undo, 80);
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
        let saved = p.log_sessions();
        assert_eq!(
            saved.values().next().unwrap().name.as_deref(),
            Some("first!")
        );
    }

    #[test]
    fn a_log_read_again_keeps_its_live_session() {
        let mut live = log_page();
        live.start_log_session("2026-02-01T00:00:00Z".into());
        assert!(live.set_live_text("built"));
        // The same note as its file has it, saved before the session began.
        let mut again = log_page();
        assert_eq!(again.live_text(), None);
        again.keep_live_log(&live);
        assert_eq!(again.live_text().as_deref(), Some("built"));
        assert!(again.set_live_text("built\nok"), "fed as before");
    }

    #[test]
    fn sessions_start_feed_and_switch() {
        let mut p = log_page();
        p.start_log_session("2026-02-01T00:00:00Z".into());
        // The new, empty session is shown and live.
        assert_eq!(p.buffer().line(1), "(2) session:   input file: ./build.log");
        assert_eq!(p.buffer().line(2), "2026-02-01 00:00:00 UTC");
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), [""]);
        assert!(p.set_live_text("built\nok"));
        assert!(!p.set_live_text("built\nok"), "no change");
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["built", "ok"]);
        p.set_cursor(at(4, 2));
        p.insert("!");
        assert_eq!(p.live_text().as_deref(), Some("built\nok!"));
        // Showing the old session keeps the live one fed.
        p.show_log_session("2026-01-01T09:00:00Z");
        assert_eq!(
            p.buffer().line(1),
            "(2) session: first  input file: ./build.log"
        );
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
        assert!(p.set_live_text("rebuilt"));
        assert_eq!(p.paragraphs().collect::<Vec<_>>(), ["old", "lines"]);
        assert_eq!(p.live_text().as_deref(), Some("rebuilt"));
        // The file gone, a new session starts; the note stays on the old
        // one it was showing.
        p.end_log_session();
        assert_eq!(p.live_text(), None);
        p.start_log_session("2026-03-01T00:00:00Z".into());
        assert_eq!(p.buffer().line(2), "2026-01-01 09:00:00 UTC");
        let saved = p.log_sessions();
        assert_eq!(saved.len(), 3, "the live one is kept while empty");
        assert_eq!(saved["2026-02-01T00:00:00Z"].text, "rebuilt");
    }

    #[test]
    fn a_conflict_adds_a_line_and_a_new_log_note_has_no_text_to_edit() {
        let mut p = Page::new_log(NodeId::from("n"), "Log".into());
        assert_eq!(
            p.buffer().lines(),
            ["Log", "(0) session:   input file: ", NO_SESSION_TEXT, ""]
        );
        p.set_cursor(at(3, 0));
        p.insert("x");
        assert_eq!(p.buffer().line(3), "", "no session to type into");
        p.set_log_input("/tmp/in".into());
        p.set_log_conflict(true);
        assert_eq!(p.buffer().line(1), CONFLICT_TEXT);
        assert_eq!(p.buffer().line(2), "(0) session:   input file: /tmp/in");
        assert_eq!(p.body_start(), 4);
        p.set_log_conflict(false);
        assert_eq!(p.buffer().line(1), "(0) session:   input file: /tmp/in");
        assert!(!p.is_empty());
    }

    #[test]
    fn a_file_note_edits_its_file_text_and_keeps_no_sessions() {
        let mut p = Page::new_file(NodeId::from("f"), "Todo".into());
        assert_eq!(p.buffer().lines(), ["Todo", "input file: ", ""]);
        assert_eq!(p.log_links(1), [(0..11, LogLink::Input)]);
        p.set_log_input("~/todo.md".into());
        p.set_log_conflict(true);
        assert_eq!(p.buffer().line(1), MISSING_TEXT);
        p.set_log_conflict(false);
        // Opened: its text is the file's, edited in place.
        p.start_log_session(log::FILE_SESSION.into());
        assert!(p.set_live_text("- [ ] milk\n- [ ] eggs"));
        assert_eq!(
            p.buffer().lines(),
            ["Todo", "input file: ~/todo.md", "- [ ] milk", "- [ ] eggs"]
        );
        assert!(p.toggle_check(2));
        assert_eq!(p.live_text().as_deref(), Some("- [x] milk\n- [ ] eggs"));
        assert!(
            p.log_sessions().is_empty(),
            "nothing kept in the notes file"
        );
        // The file gone: the text stays but can't be edited.
        p.end_log_session();
        assert_eq!(p.live_text(), None);
        assert!(!p.toggle_check(3));
        assert_eq!(p.buffer().line(3), "- [ ] eggs");
    }

    #[test]
    fn a_paragraph_covers_the_list_below_it() {
        // Line 1 is the parent of the list: it covers the whole list,
        // nested and checkbox items included, but the blank line and the
        // plain line after the list break it.
        let p = page(
            "T",
            &[
                "Plan",        // 1
                "- milk",      // 2
                "  - [ ] oat", // 3
                "- eggs",      // 4
                "",            // 5
                "- bread",     // 6
                "after",       // 7
            ],
        );
        assert_eq!(p.paragraph_range(0), (0, 0), "the title alone");
        assert_eq!(p.paragraph_range(1), (1, 4), "the parent covers the list");
        assert_eq!(
            p.paragraph_range(2),
            (2, 3),
            "an item covers its nested list"
        );
        assert_eq!(p.paragraph_range(3), (3, 3), "a nested item alone");
        assert_eq!(p.paragraph_range(4), (4, 4), "a blank line alone");
        assert_eq!(p.paragraph_range(5), (5, 5), "a list after a blank line");
        assert_eq!(
            p.paragraph_range(6),
            (6, 6),
            "a plain line not above a list"
        );
        assert_eq!(p.paragraph_range(7), (7, 7));
        assert_eq!(p.paragraph_range(99), (99, 99), "past the end");
    }

    #[test]
    fn paragraph_ranges_over_all_the_list_shapes() {
        // A list at the top of the page: every entry is its own paragraph.
        let p = page("T", &["- one", "- two", "1. three"]);
        assert_eq!(p.paragraph_range(1), (1, 1));
        assert_eq!(p.paragraph_range(2), (2, 2));
        assert_eq!(p.paragraph_range(3), (3, 3));
        // List, then a plain line: the list's last entry covers itself.
        let p = page("T", &["- one", "- two", "plain"]);
        assert_eq!(p.paragraph_range(2), (2, 2));
        assert_eq!(p.paragraph_range(3), (3, 3), "plain after a list");
        // Nested lists: an item covers its deeper items only.
        let p = page("T", &["- a", "  - b", "    - c", "  - d", "- e"]);
        assert_eq!(p.paragraph_range(1), (1, 4));
        assert_eq!(p.paragraph_range(2), (2, 3));
        assert_eq!(p.paragraph_range(3), (3, 3));
        assert_eq!(p.paragraph_range(4), (4, 4));
        assert_eq!(p.paragraph_range(5), (5, 5));
        // Checkbox items are list entries like any other.
        let p = page("T", &["Tasks", "- [ ] milk", "- [x] eggs", "done"]);
        assert_eq!(p.paragraph_range(1), (1, 3));
        assert_eq!(p.paragraph_range(2), (2, 2));
        assert_eq!(p.paragraph_range(3), (3, 3));
        // A heading above a list is a parent too; a table row is not.
        let p = page("T", &["## Shop", "- milk", "| a | b |", "- eggs"]);
        assert_eq!(p.paragraph_range(1), (1, 2));
        assert_eq!(p.paragraph_range(3), (3, 3), "a table row");
        assert_eq!(p.paragraph_range(4), (4, 4), "no list directly below it");
        // A log note's header lines stand alone.
        let p = log_page();
        assert_eq!(p.paragraph_range(1), (1, 1));
        assert_eq!(p.paragraph_range(2), (2, 2));
        assert_eq!(p.paragraph_range(3), (3, 3));
        assert_eq!(p.paragraph_range(4), (4, 4));
    }

    #[test]
    fn untitled_log_and_file_notes_go_by_their_files_name() {
        let mut log = Page::new_log(NodeId::from("l"), String::new());
        assert_eq!(log.title_hint(), None, "no file yet");
        log.set_log_input("./out/build.txt".into());
        assert_eq!(log.title_hint().as_deref(), Some("log: build.txt"));
        assert_eq!(log.shown_title(), "log: build.txt");
        let mut file = Page::new_file(NodeId::from("f"), String::new());
        file.set_log_input("/home/me/todo.md".into());
        assert_eq!(file.shown_title(), "todo.md");
        let titled = log_page();
        assert_eq!(
            (titled.title_hint(), titled.shown_title()),
            (None, "Build".into())
        );
    }

    #[test]
    fn the_link_anchor_is_the_cursors_paragraph_key_but_never_the_title_or_an_empty_line() {
        let mut page = page("t", &["first", "", "  ", "third"]);
        // The title (line 0) is not an anchor: it links the whole note.
        page.set_cursor(at(0, 2));
        assert_eq!(page.link_anchor(), None, "title");
        // Empty paragraphs are not anchors either.
        page.set_cursor(at(2, 0));
        assert_eq!(page.link_anchor(), None, "empty");
        page.set_cursor(at(3, 0));
        assert_eq!(page.link_anchor(), None, "blank");
        // A paragraph with text is: its key names its line.
        page.set_cursor(at(1, 3));
        let key = page.link_anchor().expect("a paragraph");
        assert_eq!(key, page.key(1));
        assert_eq!(page.line_of(key), Some(1));
        page.set_cursor(at(4, 0));
        let key = page.link_anchor().expect("the last paragraph");
        assert_eq!(page.line_of(key), Some(4));
        // The anchor follows the paragraph through an edit: splitting the
        // line at the cursor moves the key to the new line with the text.
        page.set_cursor(at(1, 0));
        let key = page.link_anchor().expect("before the split");
        page.apply(EditCommand::Newline, 90);
        assert_eq!(page.line_of(key), Some(2), "key moved with the text");
    }

    #[test]
    fn a_log_notes_header_lines_are_not_link_anchors() {
        let mut p = log_page();
        let start = p.body_start();
        p.set_cursor(at(1, 0));
        assert_eq!(p.link_anchor(), None, "a header line");
        p.set_cursor(at(start, 0));
        assert_eq!(
            p.line_of(p.link_anchor().expect("the session's first line")),
            Some(start)
        );
    }
}
