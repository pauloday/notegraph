//! A page: a title followed by paragraphs.

use std::ops::Range;

use crate::buffer::{Cursor, EditCommand, Motion, ParagraphKey, TextBuffer};
use crate::id::NodeId;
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
        }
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

    /// Wrapped rows of `line` in a view `width` columns wide.
    pub fn rows(&self, line: usize, width: usize) -> Vec<Range<usize>> {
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
            other => {
                self.buffer.apply(other);
                self.preferred_column = None;
            }
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text);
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
}
