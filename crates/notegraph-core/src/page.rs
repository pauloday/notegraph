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
/// A log note's time line while it shows its default contents.
pub const DEFAULTS_TEXT: &str = "default contents: written whenever the file is created";
/// The checkbox after a log note's time: whether its input file is made
/// executable, then a link to run it while it is.
const EXEC_OFF: &str = "[ ] executable?";
const EXEC_ON: &str = "[x] executable?";
/// The link that runs an executable log note's input file.
pub const RUN_LABEL: &str = "Run";
/// The link that records a new shortcut for an executable log note.
pub const ADD_SHORTCUT_LABEL: &str = "add shortcut";
/// The link after each of a log note's shortcuts that deletes it.
pub const DELETE_SHORTCUT_LABEL: &str = "delete";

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
    /// Toggles whether a log note's input file is executable.
    Executable,
    /// Runs a log note's executable input file.
    Run,
    /// Records a new shortcut that runs the note.
    AddShortcut,
    /// The note's shortcut at this index (of `Log::shortcuts`): records
    /// another chord in its place.
    Shortcut(usize),
    /// Deletes the note's shortcut at this index.
    DeleteShortcut(usize),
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

    /// Adds `paragraphs` after the last one of a text note; links keep
    /// to the paragraphs they had. Nothing on a log or file note.
    pub fn append_paragraphs(&mut self, paragraphs: Vec<String>) {
        if self.log.is_some() {
            return;
        }
        for paragraph in paragraphs {
            let at = self.buffer.line_count();
            self.buffer.insert_line(at, paragraph);
        }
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
    /// note is empty without a title, an input file, a session or
    /// default contents.
    pub fn is_empty(&self) -> bool {
        match &self.log {
            Some(log) => {
                self.title().trim().is_empty()
                    && log.input.is_empty()
                    && log.runs().next().is_none()
                    && self.log_defaults().is_empty()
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

    /// Removes the section that heading `key` starts (see
    /// [`Self::section_range`]) as one undo step, and returns its lines
    /// with their keys, the heading first. `None` for a key the page does
    /// not have or a paragraph that is not a heading. The removed lines'
    /// keys then resolve to the line before the section.
    pub fn take_section(&mut self, key: ParagraphKey) -> Option<Vec<(ParagraphKey, String)>> {
        let (first, last) = self.section_range(self.line_of(key)?)?;
        let taken = (first..=last)
            .map(|l| (self.key(l), self.buffer.line(l).to_owned()))
            .collect();
        self.buffer.step(|b| {
            for _ in first..=last {
                b.remove_line(first);
            }
        });
        Some(taken)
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
            EditCommand::NextCell if self.cell_spot().is_some() => self.next_cell(),
            EditCommand::NextCell => {
                self.indent_list(true);
            }
            EditCommand::ToggleCheck => {
                self.edit_check(self.cursor().line, true);
            }
            EditCommand::SortChecks => {
                self.sort_checks();
            }
            EditCommand::PreviousCell if self.cell_spot().is_some() => self.previous_cell(),
            EditCommand::PreviousCell => {
                self.indent_list(false);
            }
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

    /// Tab (`deeper`) or Shift+Tab in a list: nests the list item under
    /// the cursor, or every list item the selection touches, one level
    /// deeper by adding [`markdown::LIST_INDENT`] spaces before its
    /// marker, or one level shallower by taking up to that many away.
    /// Other paragraphs in the selection are left alone. The cursor and
    /// selection stay on the same text. One undo step. Returns whether
    /// anything changed.
    fn indent_list(&mut self, deeper: bool) -> bool {
        let cursor = self.cursor();
        let selection = self.buffer.selection();
        let (first, last) = match selection {
            Some((start, end)) => (start.line, end.line),
            None => (cursor.line, cursor.line),
        };
        let first = first.max(self.body_start());
        // The columns each changed line's text moves right (or left) by.
        let shifts: Vec<(usize, isize)> = (first..=last)
            .filter(|&l| markdown::is_list_item(self.buffer.line(l)))
            .filter_map(|l| {
                let text = self.buffer.line(l);
                let spaces = text.chars().take_while(|&c| c == ' ').count();
                let shift = if deeper {
                    markdown::LIST_INDENT as isize
                } else {
                    -(spaces.min(markdown::LIST_INDENT) as isize)
                };
                (shift != 0).then_some((l, shift))
            })
            .collect();
        if shifts.is_empty() {
            return false;
        }
        let moved = |pos: Cursor| match shifts.iter().find(|(l, _)| *l == pos.line) {
            Some(&(_, shift)) => Cursor {
                line: pos.line,
                col: pos.col.saturating_add_signed(shift),
            },
            None => pos,
        };
        let anchor = selection.map(|(start, end)| if start == cursor { end } else { start });
        self.buffer.step(|b| {
            for &(line, shift) in &shifts {
                let text = b.line(line);
                let text = if shift > 0 {
                    format!("{}{text}", " ".repeat(shift as usize))
                } else {
                    text.chars().skip(shift.unsigned_abs()).collect()
                };
                b.set_line(line, text);
            }
            match anchor {
                Some(anchor) => {
                    b.set_cursor(moved(anchor));
                    b.move_to(moved(cursor), true);
                }
                None => b.set_cursor(moved(cursor)),
            }
        });
        self.preferred_column = None;
        true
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
        Self::from_log(
            id,
            title,
            Log::new(String::new(), BTreeMap::new(), String::new()),
        )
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

    /// The lines of the section heading `line` starts, as `(first,
    /// last)`: the heading and every line after it up to the next
    /// heading of its level or a higher one (fewer `#`s), or the end of
    /// the page. `None` if `line` is not a heading in the page's text.
    pub fn section_range(&self, line: usize) -> Option<(usize, usize)> {
        if line < self.body_start() || line >= self.buffer.line_count() {
            return None;
        }
        let (level, _) = markdown::heading(self.buffer.line(line))?;
        let next = (line + 1..self.buffer.line_count())
            .find(|&l| markdown::heading(self.buffer.line(l)).is_some_and(|(at, _)| at <= level))
            .unwrap_or(self.buffer.line_count());
        Some((line, next - 1))
    }

    /// The links on header line `line`: the columns of each label, and
    /// what it does.
    pub fn log_links(&self, line: usize) -> Vec<(Range<usize>, LogLink)> {
        let input = INPUT_LABEL.chars().count();
        match self.log_line(line) {
            Some(LogLine::Input) => vec![(0..input, LogLink::Input)],
            Some(LogLine::Time) => {
                let Some(start) = self.exec_column(line) else {
                    return Vec::new();
                };
                let boxed = start..start + EXEC_OFF.chars().count();
                let mut links = vec![(boxed.clone(), LogLink::Executable)];
                let Some(log) = self.log.as_ref().filter(|l| l.executable) else {
                    return links;
                };
                // Each link after the one before, LINK_GAP apart (a
                // shortcut's delete link one space after it).
                let mut at = boxed.end;
                let mut push = |gap: usize, len: usize, link| {
                    let start = at + gap;
                    at = start + len;
                    (start..at, link)
                };
                links.push(push(LINK_GAP.len(), RUN_LABEL.len(), LogLink::Run));
                for (i, chord) in log.shortcuts.iter().enumerate() {
                    let len = chord.chars().count();
                    links.push(push(LINK_GAP.len(), len, LogLink::Shortcut(i)));
                    let delete = DELETE_SHORTCUT_LABEL.len();
                    links.push(push(1, delete, LogLink::DeleteShortcut(i)));
                }
                let add = ADD_SHORTCUT_LABEL.len();
                links.push(push(LINK_GAP.len(), add, LogLink::AddShortcut));
                links
            }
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

    /// The column of the time line's checkbox, after the time.
    fn exec_column(&self, line: usize) -> Option<usize> {
        let text = self.buffer.line(line);
        let at = text
            .rfind(&format!("{LINK_GAP}["))
            .map(|at| at + LINK_GAP.len())?;
        Some(text[..at].chars().count())
    }

    /// Whether a log note's input file is made executable, and can be run.
    pub fn log_executable(&self) -> bool {
        self.log
            .as_ref()
            .is_some_and(|l| l.kind == Kind::Log && l.executable)
    }

    /// The chords that run a log note, as shown on its header.
    pub fn log_shortcuts(&self) -> &[String] {
        self.log.as_ref().map_or(&[], |l| &l.shortcuts)
    }

    /// Sets the chords shown on a log note's header (kept by the app,
    /// not saved with the note). Whether they changed.
    pub fn set_log_shortcuts(&mut self, shortcuts: Vec<String>) -> bool {
        let Some(log) = self.log.as_mut().filter(|l| l.kind == Kind::Log) else {
            return false;
        };
        if log.shortcuts == shortcuts {
            return false;
        }
        log.shortcuts = shortcuts;
        self.refresh_header();
        true
    }

    /// Sets whether a log note's input file is made executable.
    pub fn set_log_executable(&mut self, executable: bool) {
        let Some(log) = self.log.as_mut().filter(|l| l.kind == Kind::Log) else {
            return;
        };
        log.executable = executable;
        self.refresh_header();
    }

    /// `(n) session:`, counting the sessions (not the default contents).
    fn session_label(&self) -> String {
        let count = self.log.as_ref().map_or(0, |l| l.runs().count());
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
            LogLine::Time => {
                let time = match log.and_then(|l| l.shown.as_deref()) {
                    Some(log::DEFAULTS) => DEFAULTS_TEXT.to_owned(),
                    Some(key) => log::display_time(key),
                    None => NO_SESSION_TEXT.to_owned(),
                };
                if !self.log_executable() {
                    return format!("{time}{LINK_GAP}{EXEC_OFF}");
                }
                let mut text = format!("{time}{LINK_GAP}{EXEC_ON}{LINK_GAP}{RUN_LABEL}");
                for chord in log.map_or(&[][..], |l| &l.shortcuts[..]) {
                    text.push_str(&format!("{LINK_GAP}{chord} {DELETE_SHORTCUT_LABEL}"));
                }
                text.push_str(&format!("{LINK_GAP}{ADD_SHORTCUT_LABEL}"));
                text
            }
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

    /// Every session of a log note, the shown one as the note has it, and
    /// its default contents under [`log::DEFAULTS`]. Sessions with no
    /// name and no text but the default contents are left out, but for
    /// the live one. A file note keeps none.
    pub fn log_sessions(&self) -> BTreeMap<String, Session> {
        let Some(log) = self.log.as_ref().filter(|l| l.kind == Kind::Log) else {
            return BTreeMap::new();
        };
        let name = self.typed_name().map(|n| n.trim().to_owned());
        let mut sessions = log
            .sessions
            .iter()
            .map(|(key, session)| match log.shown.as_ref() == Some(key) {
                true => {
                    let name = name.clone().filter(|n| !n.is_empty());
                    let text = self.body();
                    (key.clone(), Session { name, text })
                }
                false => (key.clone(), session.clone()),
            })
            .collect::<BTreeMap<_, _>>();
        let defaults = sessions
            .get(log::DEFAULTS)
            .map(|s| s.text.clone())
            .unwrap_or_default();
        sessions.retain(|k, s| {
            k == log::DEFAULTS
                || log.live.as_ref() == Some(k)
                || s.name.is_some()
                || (!s.text.is_empty() && s.text != defaults)
        });
        sessions
    }

    /// A log note's default contents, as the note has them if shown.
    pub fn log_defaults(&self) -> String {
        match self.log.as_ref() {
            Some(log) if log.shown.as_deref() == Some(log::DEFAULTS) => self.body(),
            Some(log) => log.defaults().to_owned(),
            None => String::new(),
        }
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
        // The file starts out holding the default contents.
        let defaults = log.defaults().to_owned();
        log.sessions.entry(key.clone()).or_insert(Session {
            name: None,
            text: defaults,
        });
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
mod tests;
