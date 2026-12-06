//! A page: a title followed by paragraphs, plus subjects.

use std::ops::Range;

use crate::buffer::{Cursor, EditCommand, Motion, TextBuffer};
use crate::id::NodeId;
use crate::wrap::{column_in_row, locate, wrap};

/// Shown before the title. It is decoration, never part of the text, so it
/// cannot be edited.
pub const TITLE_PREFIX: &str = "# ";

/// Paragraphs wrap at this many columns when the view is wide enough.
pub const WRAP_COLUMNS: usize = 90;

/// A page of notes. Line 0 of its buffer is the title; every later line is
/// a paragraph, which may link to another page.
#[derive(Debug, Clone)]
pub struct Page {
    id: NodeId,
    buffer: TextBuffer,
    subjects: Vec<String>,
    /// Screen column kept while moving up and down through wrapped rows.
    preferred_column: Option<usize>,
}

impl Page {
    /// An empty, untitled page.
    pub fn new(id: NodeId) -> Self {
        Self::from_parts(id, String::new(), Vec::new())
    }

    /// A page with `title` and `paragraphs`, each with its links.
    pub fn from_parts(id: NodeId, title: String, paragraphs: Vec<(String, Vec<NodeId>)>) -> Self {
        let (texts, links): (Vec<_>, Vec<_>) = paragraphs.into_iter().unzip();
        let mut buffer = TextBuffer::from_lines(std::iter::once(title).chain(texts).collect());
        for (i, targets) in links.into_iter().enumerate() {
            for target in targets {
                buffer.add_link(i + 1, target);
            }
        }
        Self {
            id,
            buffer,
            subjects: Vec::new(),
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

    /// Whether the page has no text and no subjects: such a page is never
    /// saved.
    pub fn is_empty(&self) -> bool {
        self.subjects.is_empty() && self.buffer.lines().iter().all(|l| l.trim().is_empty())
    }

    /// Paragraph texts with their links, in order (the title excluded).
    pub fn paragraphs(&self) -> impl Iterator<Item = (&str, &[NodeId])> {
        (1..self.buffer.line_count()).map(|line| (self.buffer.line(line), self.buffer.links(line)))
    }

    /// The pages paragraph `line` links to, oldest first.
    pub fn links(&self, line: usize) -> &[NodeId] {
        self.buffer.links(line)
    }

    /// Links paragraph `line` to `target`. The title (line 0) never links.
    pub fn add_link(&mut self, line: usize, target: NodeId) {
        if line > 0 && line < self.buffer.line_count() {
            self.buffer.add_link(line, target);
        }
    }

    /// Removes every link to `target`.
    pub fn remove_links_to(&mut self, target: &NodeId) {
        self.buffer.remove_links_to(target);
    }

    pub fn subjects(&self) -> &[String] {
        &self.subjects
    }

    /// Tags the page with `subject` (trimmed; empty and duplicate subjects
    /// are ignored).
    pub fn add_subject(&mut self, subject: &str) {
        let subject = subject.trim();
        if !subject.is_empty() && !self.subjects.iter().any(|s| s == subject) {
            self.subjects.push(subject.to_owned());
        }
    }

    pub fn remove_subject(&mut self, subject: &str) {
        self.subjects.retain(|s| s != subject);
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
                self.buffer.clear_links(0);
                self.preferred_column = None;
            }
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text);
        self.buffer.clear_links(0);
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
            paragraphs
                .iter()
                .map(|p| (p.to_string(), Vec::new()))
                .collect(),
        )
    }

    fn at(line: usize, col: usize) -> Cursor {
        Cursor { line, col }
    }

    #[test]
    fn first_line_is_the_title() {
        let page = page("Groceries", &["milk", "eggs"]);
        assert_eq!(page.title(), "Groceries");
        let paragraphs: Vec<_> = page.paragraphs().map(|(t, _)| t).collect();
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
    fn title_never_links() {
        let mut page = page("t", &["a"]);
        page.add_link(0, NodeId::from("x"));
        assert!(page.links(0).is_empty());

        page.add_link(1, NodeId::from("x"));
        page.set_cursor(at(1, 0));
        page.apply(EditCommand::Backspace, 90);
        assert_eq!(page.title(), "ta");
        assert!(page.links(0).is_empty());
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
    fn subjects_are_trimmed_and_deduplicated() {
        let mut page = page("t", &[]);
        page.add_subject(" rust ");
        page.add_subject("rust");
        page.add_subject("  ");
        page.add_subject("notes");
        assert_eq!(page.subjects(), ["rust", "notes"]);
        page.remove_subject("rust");
        assert_eq!(page.subjects(), ["notes"]);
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
    fn empty_pages_have_no_text_or_subjects() {
        let mut page = page("", &["", "  "]);
        assert!(page.is_empty());
        page.add_subject("x");
        assert!(!page.is_empty());
        assert!(!self::page("t", &[]).is_empty());
    }
}
