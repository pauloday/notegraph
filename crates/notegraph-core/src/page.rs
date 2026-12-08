//! A page: a title followed by paragraphs.

use std::ops::Range;

use crate::buffer::{Cursor, EditCommand, Motion, ParagraphKey, TextBuffer};
use crate::grid::Cell;
use crate::id::NodeId;
use crate::markdown;
use crate::table::{self, Spot};
use crate::wrap::{column_in_row, locate, wrap};

/// Shown before the title. It is decoration, never part of the text, so it
/// cannot be edited.
pub const TITLE_PREFIX: &str = "# ";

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
    /// Where the note was put on the grid by hand, if it was.
    cell: Option<Cell>,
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
            cell: None,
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

    /// Where the note was put on the grid by hand, if it was (see
    /// [`crate::grid`]).
    pub fn cell(&self) -> Option<Cell> {
        self.cell
    }

    pub fn set_cell(&mut self, cell: Option<Cell>) {
        self.cell = cell;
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

    /// Whether the page has no text: such a page is never saved.
    pub fn is_empty(&self) -> bool {
        self.buffer.lines().iter().all(|l| l.trim().is_empty())
    }

    /// Whether the page is just a title, like a tag: no paragraph has
    /// text.
    pub fn is_title_only(&self) -> bool {
        self.paragraphs().all(|p| p.trim().is_empty())
    }

    /// Paragraph texts in order (the title excluded).
    pub fn paragraphs(&self) -> impl Iterator<Item = &str> {
        (1..self.buffer.line_count()).map(|line| self.buffer.line(line))
    }

    /// The key of `line`, which links use to name it.
    pub fn key(&self, line: usize) -> ParagraphKey {
        self.buffer.key(line)
    }

    /// The line `key` names now (see [`TextBuffer::line_of`]).
    pub fn line_of(&self, key: ParagraphKey) -> Option<usize> {
        self.buffer.line_of(key)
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
        match command {
            EditCommand::Move(Motion::Up) => self.move_vertical(-1, width, false),
            EditCommand::Move(Motion::Down) => self.move_vertical(1, width, false),
            EditCommand::Select(Motion::Up) => self.move_vertical(-1, width, true),
            EditCommand::Select(Motion::Down) => self.move_vertical(1, width, true),
            EditCommand::NextCell => self.next_cell(),
            EditCommand::ToggleCheck => {
                self.toggle_check(self.cursor().line);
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

    /// Inserts `text` at the cursor, replacing the selection.
    pub fn insert(&mut self, text: &str) {
        self.buffer.insert_and(text, realign);
        self.preferred_column = None;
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
        if line == 0 || line >= self.buffer.line_count() || self.is_table_row(line) {
            return false;
        }
        let text = self.buffer.line(line);
        let paragraph = markdown::parse(text);
        let mut chars: Vec<char> = text.chars().collect();
        let added = match (paragraph.check, paragraph.block) {
            (Some(check), _) => {
                chars[check.col + 1] = if check.checked { ' ' } else { 'x' };
                None
            }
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
        if self.cell_spot().is_some() {
            let line = self.cursor().line;
            self.buffer.step(|b| add_row(b, line));
        }
    }

    /// Removes the cursor's row.
    pub fn delete_table_row(&mut self) {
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
        if let Some((cell, _)) = self.table_cell() {
            self.edit_columns(cell + 1, |rows| table::insert_column(rows, cell + 1));
        }
    }

    /// Removes the cursor's column, unless it is the only one.
    pub fn delete_table_column(&mut self) {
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

/// The marker the list item after one in `text` starts with, with its
/// indent and the space after it: the same bullet, or the next number.
/// `None` if `text` is not a list item.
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
}
