//! Plain-text editor state: a single page buffer where the first line is the
//! title, plus a byte-offset cursor and basic editing operations.

use notegraph_core::layout::{layout_paragraph, offset_of, WRAP_COLUMNS};

pub struct Editor {
    /// Full page text; the first line is the title.
    pub text: String,
    /// Cursor as a byte offset into `text`.
    pub cursor: usize,
}

impl Editor {
    pub fn new() -> Self {
        Editor { text: String::new(), cursor: 0 }
    }

    pub fn from_text(text: String) -> Self {
        let cursor = text.len();
        Editor { text, cursor }
    }

    pub fn title(&self) -> &str {
        self.text.split('\n').next().unwrap_or("")
    }

    pub fn paragraphs(&self) -> Vec<&str> {
        self.text.split('\n').collect()
    }

    pub fn insert_str(&mut self, s: &str) {
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let next = self.text[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(i, _)| self.cursor + i)
            .unwrap_or(self.text.len());
        self.text.replace_range(self.cursor..next, "");
    }

    pub fn newline(&mut self) {
        self.insert_str("\n");
    }

    pub fn move_left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.cursor = prev;
    }

    pub fn move_right(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let next = self.text[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(i, _)| self.cursor + i)
            .unwrap_or(self.text.len());
        self.cursor = next;
    }

    pub fn move_home(&mut self) {
        let line_start = self.text[..self.cursor].rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.cursor = line_start;
    }

    pub fn move_end(&mut self) {
        let line_end = self.text[self.cursor..]
            .find('\n')
            .map(|i| self.cursor + i)
            .unwrap_or(self.text.len());
        self.cursor = line_end;
    }

    /// Move the cursor one visual line up/down, keeping the column.
    pub fn move_vertical(&mut self, dir: i32, max_cols: usize) {
        let (para, line, col) = self.visual_position(max_cols);
        let paras = self.paragraphs();
        let para_layouts: Vec<_> = paras
            .iter()
            .map(|p| layout_paragraph(p, max_cols))
            .collect();
        let new_para = (para as i32 + dir).clamp(0, para_layouts.len() as i32 - 1) as usize;
        let lines = para_layouts[new_para].lines.len();
        let new_line = (line as i32 + dir).clamp(0, lines as i32 - 1) as usize;
        if new_para == para && new_line == line {
            return;
        }
        let base = paras[..new_para].iter().map(|p| p.len() + 1).sum::<usize>();
        self.cursor = base + offset_of(paras[new_para], new_line, col, max_cols);
    }

    /// (paragraph index, wrapped-line index, column) of the cursor.
    pub fn visual_position(&self, max_cols: usize) -> (usize, usize, usize) {
        let paras = self.paragraphs();
        let mut base = 0usize;
        for (pi, p) in paras.iter().enumerate() {
            let end = base + p.len();
            if self.cursor <= end || pi == paras.len() - 1 {
                let local = self.cursor.saturating_sub(base);
                let layout = layout_paragraph(p, max_cols);
                let mut acc = 0usize;
                for (li, line) in layout.lines.iter().enumerate() {
                    if local <= acc + line.len() || li == layout.lines.len() - 1 {
                        let col = local.saturating_sub(acc).min(line.chars().count());
                        return (pi, li, col);
                    }
                    acc += line.len() + 1;
                }
                return (pi, layout.lines.len() - 1, 0);
            }
            base = end + 1;
        }
        (0, 0, 0)
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

pub const MAX_COLS: usize = WRAP_COLUMNS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_backspace() {
        let mut e = Editor::new();
        e.insert_str("hello");
        assert_eq!(e.text, "hello");
        assert_eq!(e.cursor, 5);
        e.backspace();
        assert_eq!(e.text, "hell");
        e.move_left();
        e.insert_str("X");
        assert_eq!(e.text, "helXl");
    }

    #[test]
    fn newline_creates_paragraph() {
        let mut e = Editor::new();
        e.insert_str("title");
        e.newline();
        e.insert_str("body");
        assert_eq!(e.paragraphs(), vec!["title", "body"]);
        assert_eq!(e.title(), "title");
    }

    #[test]
    fn vertical_move_keeps_column() {
        let mut e = Editor::from_text("aaaa\nbbbb\ncccc".to_string());
        e.cursor = 2; // paragraph 0, col 2
        e.move_vertical(1, MAX_COLS);
        assert_eq!(e.cursor, 7); // paragraph 1 starts at byte 5, col 2 -> 7
    }
}
