//! A plain-text buffer with a single cursor.
//!
//! Text is stored as one `String` per line; in notegraph each line is a
//! paragraph. Every line also carries an optional link to another page,
//! which travels with the line's text through splits and joins.
//!
//! Column positions are counted in `char`s (Unicode scalar values), never
//! bytes, so frontends can map them to screen cells or glyphs without
//! worrying about UTF-8 boundaries.

use crate::id::NodeId;

/// A position in the buffer: zero-based line and `char` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

/// A frontend-independent editing action.
///
/// Frontends map their native key events to these commands and hand them to
/// [`TextBuffer::apply`] (or [`crate::Page::apply`] for wrapped text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditCommand {
    Insert(String),
    Newline,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
}

/// Editable text with a cursor.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    lines: Vec<String>,
    /// One entry per line: the page that line links to, if any.
    links: Vec<Option<NodeId>>,
    cursor: Cursor,
    /// Column the cursor tries to return to when moving vertically through
    /// shorter lines, like every desktop text editor does.
    preferred_col: usize,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextBuffer {
    /// An empty buffer: one empty line, cursor at the origin.
    pub fn new() -> Self {
        Self::from_lines(vec![String::new()])
    }

    /// A buffer holding `text`, cursor at the origin. Accepts `\n` and
    /// `\r\n` line endings.
    pub fn from_text(text: &str) -> Self {
        Self::from_lines(
            text.split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
                .collect(),
        )
    }

    /// A buffer holding `lines` (at least one is kept), cursor at the origin.
    pub fn from_lines(mut lines: Vec<String>) -> Self {
        if lines.is_empty() {
            lines.push(String::new());
        }
        Self {
            links: vec![None; lines.len()],
            lines,
            cursor: Cursor::default(),
            preferred_col: 0,
        }
    }

    /// The whole buffer as a single string joined with `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn line(&self, line: usize) -> &str {
        &self.lines[line]
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Length of `line` in `char`s.
    pub fn line_len(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    pub fn link(&self, line: usize) -> Option<&NodeId> {
        self.links[line].as_ref()
    }

    pub fn set_link(&mut self, line: usize, link: Option<NodeId>) {
        self.links[line] = link;
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Moves the cursor to `pos`, clamped to the buffer contents.
    pub fn set_cursor(&mut self, pos: Cursor) {
        let line = pos.line.min(self.lines.len() - 1);
        let col = pos.col.min(self.line_len(line));
        self.cursor = Cursor { line, col };
        self.preferred_col = col;
    }

    /// Applies one editing command. `Up`/`Down` move by whole lines; use
    /// [`crate::Page::apply`] to move by wrapped rows.
    pub fn apply(&mut self, command: EditCommand) {
        match command {
            EditCommand::Insert(text) => self.insert(&text),
            EditCommand::Newline => self.newline(),
            EditCommand::Backspace => self.backspace(),
            EditCommand::Delete => self.delete(),
            EditCommand::Left => self.move_left(),
            EditCommand::Right => self.move_right(),
            EditCommand::Up => self.move_vertical(-1),
            EditCommand::Down => self.move_vertical(1),
            EditCommand::LineStart => self.set_cursor(Cursor {
                col: 0,
                ..self.cursor
            }),
            EditCommand::LineEnd => self.set_cursor(Cursor {
                col: usize::MAX,
                ..self.cursor
            }),
        }
    }

    /// Inserts `text` at the cursor. Embedded newlines split lines.
    pub fn insert(&mut self, text: &str) {
        let mut pieces = text.split('\n');
        if let Some(first) = pieces.next() {
            self.insert_inline(first.strip_suffix('\r').unwrap_or(first));
        }
        for piece in pieces {
            self.newline();
            self.insert_inline(piece.strip_suffix('\r').unwrap_or(piece));
        }
    }

    /// Splits the current line at the cursor. The line's link stays with
    /// the text before the cursor, unless the cursor is at column 0, in
    /// which case the whole paragraph (and its link) moves down.
    pub fn newline(&mut self) {
        let Cursor { line, col } = self.cursor;
        let at = byte_index(&self.lines[line], col);
        let rest = self.lines[line].split_off(at);
        let link = if col == 0 {
            self.links[line].take()
        } else {
            None
        };
        self.lines.insert(line + 1, rest);
        self.links.insert(line + 1, link);
        self.set_cursor(Cursor {
            line: line + 1,
            col: 0,
        });
    }

    /// Deletes the character before the cursor, joining lines at column 0.
    pub fn backspace(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            let start = byte_index(&self.lines[line], col - 1);
            let end = byte_index(&self.lines[line], col);
            self.lines[line].replace_range(start..end, "");
            self.set_cursor(Cursor { line, col: col - 1 });
        } else if line > 0 {
            let join_col = self.line_len(line - 1);
            self.join_with_next(line - 1);
            self.set_cursor(Cursor {
                line: line - 1,
                col: join_col,
            });
        }
    }

    /// Deletes the character after the cursor, joining lines at line end.
    pub fn delete(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.line_len(line) {
            let start = byte_index(&self.lines[line], col);
            let end = byte_index(&self.lines[line], col + 1);
            self.lines[line].replace_range(start..end, "");
        } else if line + 1 < self.lines.len() {
            self.join_with_next(line);
        }
    }

    /// Appends line `line + 1` to `line`. The joined line keeps the first
    /// line's link, or inherits the second's if the first had none.
    fn join_with_next(&mut self, line: usize) {
        let next = self.lines.remove(line + 1);
        let next_link = self.links.remove(line + 1);
        self.lines[line].push_str(&next);
        if self.links[line].is_none() {
            self.links[line] = next_link;
        }
    }

    fn insert_inline(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Cursor { line, col } = self.cursor;
        let at = byte_index(&self.lines[line], col);
        self.lines[line].insert_str(at, text);
        self.set_cursor(Cursor {
            line,
            col: col + text.chars().count(),
        });
    }

    fn move_left(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            self.set_cursor(Cursor { line, col: col - 1 });
        } else if line > 0 {
            self.set_cursor(Cursor {
                line: line - 1,
                col: self.line_len(line - 1),
            });
        }
    }

    fn move_right(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.line_len(line) {
            self.set_cursor(Cursor { line, col: col + 1 });
        } else if line + 1 < self.lines.len() {
            self.set_cursor(Cursor {
                line: line + 1,
                col: 0,
            });
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let Some(line) = self.cursor.line.checked_add_signed(delta) else {
            return;
        };
        if line >= self.lines.len() {
            return;
        }
        let preferred = self.preferred_col;
        self.cursor = Cursor {
            line,
            col: preferred.min(self.line_len(line)),
        };
    }
}

/// Byte offset of the `col`-th char in `s` (or `s.len()` past the end).
fn byte_index(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, col: usize) -> Cursor {
        Cursor { line, col }
    }

    fn id(s: &str) -> NodeId {
        NodeId::from(s)
    }

    #[test]
    fn new_buffer_is_one_empty_line() {
        let buf = TextBuffer::new();
        assert_eq!(buf.text(), "");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.cursor(), at(0, 0));
        assert_eq!(TextBuffer::from_lines(vec![]).line_count(), 1);
    }

    #[test]
    fn typing_inserts_at_cursor() {
        let mut buf = TextBuffer::new();
        buf.apply(EditCommand::Insert("helo".into()));
        buf.apply(EditCommand::Left);
        buf.apply(EditCommand::Insert("l".into()));
        assert_eq!(buf.text(), "hello");
        assert_eq!(buf.cursor(), at(0, 4));
    }

    #[test]
    fn newline_splits_line() {
        let mut buf = TextBuffer::from_text("helloworld");
        buf.set_cursor(at(0, 5));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["hello", "world"]);
        assert_eq!(buf.cursor(), at(1, 0));
    }

    #[test]
    fn insert_with_newlines_splits_lines() {
        let mut buf = TextBuffer::from_text("ad");
        buf.set_cursor(at(0, 1));
        buf.insert("b\r\nc");
        assert_eq!(buf.lines(), ["ab", "cd"]);
        assert_eq!(buf.cursor(), at(1, 1));
    }

    #[test]
    fn backspace_removes_char_and_joins_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(1, 0));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "abcd");
        assert_eq!(buf.cursor(), at(0, 2));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "acd");
        assert_eq!(buf.cursor(), at(0, 1));
    }

    #[test]
    fn backspace_at_origin_is_noop() {
        let mut buf = TextBuffer::from_text("x");
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "x");
        assert_eq!(buf.cursor(), at(0, 0));
    }

    #[test]
    fn delete_removes_char_and_joins_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "a\ncd");
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "acd");
        assert_eq!(buf.cursor(), at(0, 1));
    }

    #[test]
    fn delete_at_end_is_noop() {
        let mut buf = TextBuffer::from_text("x");
        buf.apply(EditCommand::LineEnd);
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "x");
    }

    #[test]
    fn horizontal_movement_wraps_across_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::Right);
        assert_eq!(buf.cursor(), at(1, 0));
        buf.apply(EditCommand::Left);
        assert_eq!(buf.cursor(), at(0, 2));
    }

    #[test]
    fn movement_stops_at_buffer_edges() {
        let mut buf = TextBuffer::from_text("ab");
        buf.apply(EditCommand::Left);
        buf.apply(EditCommand::Up);
        assert_eq!(buf.cursor(), at(0, 0));
        buf.apply(EditCommand::LineEnd);
        buf.apply(EditCommand::Right);
        buf.apply(EditCommand::Down);
        assert_eq!(buf.cursor(), at(0, 2));
    }

    #[test]
    fn vertical_movement_remembers_preferred_column() {
        let mut buf = TextBuffer::from_text("long line\nab\nanother line");
        buf.set_cursor(at(0, 7));
        buf.apply(EditCommand::Down);
        assert_eq!(buf.cursor(), at(1, 2));
        buf.apply(EditCommand::Down);
        assert_eq!(buf.cursor(), at(2, 7));
    }

    #[test]
    fn home_and_end() {
        let mut buf = TextBuffer::from_text("hello");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::LineEnd);
        assert_eq!(buf.cursor(), at(0, 5));
        buf.apply(EditCommand::LineStart);
        assert_eq!(buf.cursor(), at(0, 0));
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let mut buf = TextBuffer::from_text("héllo");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "hllo");
        buf.apply(EditCommand::Insert("é".into()));
        buf.apply(EditCommand::Insert("✓".into()));
        assert_eq!(buf.text(), "hé✓llo");
        assert_eq!(buf.cursor(), at(0, 3));
    }

    #[test]
    fn set_cursor_clamps_to_contents() {
        let mut buf = TextBuffer::from_text("ab\nc");
        buf.set_cursor(at(9, 9));
        assert_eq!(buf.cursor(), at(1, 1));
    }

    #[test]
    fn link_stays_with_text_before_a_split() {
        let mut buf = TextBuffer::from_text("title\nparagraph");
        buf.set_link(1, Some(id("p")));
        buf.set_cursor(at(1, 4));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["title", "para", "graph"]);
        assert_eq!(buf.link(1), Some(&id("p")));
        assert_eq!(buf.link(2), None);
    }

    #[test]
    fn link_moves_down_when_splitting_at_line_start() {
        let mut buf = TextBuffer::from_text("title\nparagraph");
        buf.set_link(1, Some(id("p")));
        buf.set_cursor(at(1, 0));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["title", "", "paragraph"]);
        assert_eq!(buf.link(1), None);
        assert_eq!(buf.link(2), Some(&id("p")));
    }

    #[test]
    fn joining_keeps_first_link_or_inherits_second() {
        let mut buf = TextBuffer::from_text("a\nb\nc");
        buf.set_link(1, Some(id("b")));
        buf.set_link(2, Some(id("c")));
        buf.set_cursor(at(2, 0));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.lines(), ["a", "bc"]);
        assert_eq!(buf.link(1), Some(&id("b")));

        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.lines(), ["abc"]);
        assert_eq!(buf.link(0), Some(&id("b")));
    }
}
