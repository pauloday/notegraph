//! Column-based text layout: paragraphs wrap at a fixed column width no
//! matter the window width, and each wrapped paragraph gets a border block.

/// Default wrap width in columns.
pub const WRAP_COLUMNS: usize = 90;

/// Word-wrap a single line of text to `max_cols` columns.
/// Long words are split at the column boundary.
pub fn wrap_line(line: &str, max_cols: usize) -> Vec<String> {
    let max_cols = max_cols.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in line.split(' ') {
        if word.is_empty() {
            continue;
        }
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if candidate.chars().count() <= max_cols {
            current = candidate;
        } else {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            // split over-long words at the boundary
            let mut rest = word;
            while rest.chars().count() > max_cols {
                let (head, tail) = split_at_cols(rest, max_cols);
                out.push(head);
                rest = tail;
            }
            current = rest.to_string();
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn split_at_cols(s: &str, cols: usize) -> (String, &str) {
    let mut idx = 0;
    for (i, ch) in s.char_indices() {
        if i >= cols {
            break;
        }
        idx = i + ch.len_utf8();
    }
    (s[..idx].to_string(), &s[idx..])
}

/// A laid-out paragraph: wrapped lines plus its block height in lines.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphLayout {
    pub lines: Vec<String>,
}

impl ParagraphLayout {
    pub fn height_lines(&self) -> usize {
        self.lines.len()
    }

    pub fn wraps(&self) -> bool {
        self.lines.len() > 1
    }
}

/// Lay out one paragraph (single line of raw text) at `max_cols`.
pub fn layout_paragraph(paragraph: &str, max_cols: usize) -> ParagraphLayout {
    ParagraphLayout { lines: wrap_line(paragraph, max_cols) }
}

/// Byte offset of the start of `line_idx` within `paragraph`, plus the
/// column of `col` within that line. Used to map cursor positions.
pub fn offset_of(paragraph: &str, line_idx: usize, col: usize, max_cols: usize) -> usize {
    let lines = wrap_line(paragraph, max_cols);
    let mut offset = 0usize;
    for (i, line) in lines.iter().enumerate() {
        if i == line_idx {
            let col = col.min(line.chars().count());
            return offset + line.char_indices().nth(col).map(|(i, _)| i).unwrap_or(line.len());
        }
        offset += line.len() + 1; // +1 for the space consumed by wrapping
    }
    paragraph.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_line_does_not_wrap() {
        assert_eq!(wrap_line("hello", 90), vec!["hello".to_string()]);
    }

    #[test]
    fn wraps_at_column_boundary() {
        let line = "aaa bbb ccc".repeat(20);
        let wrapped = wrap_line(&line, 90);
        assert!(wrapped.len() > 1);
        for l in &wrapped {
            assert!(l.chars().count() <= 90);
        }
    }

    #[test]
    fn long_word_is_split() {
        let wrapped = wrap_line(&"x".repeat(200), 90);
        assert_eq!(wrapped.len(), 3);
        assert_eq!(wrapped[0].len(), 90);
        assert_eq!(wrapped[2].len(), 20);
    }

    #[test]
    fn paragraph_layout_reports_wrap() {
        let p = layout_paragraph(&"word ".repeat(50), WRAP_COLUMNS);
        assert!(p.wraps());
        assert!(p.height_lines() >= 2);
        let short = layout_paragraph("hi", WRAP_COLUMNS);
        assert!(!short.wraps());
    }

    #[test]
    fn offset_of_maps_line_col_to_byte() {
        let para = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk";
        let lines = wrap_line(para, 10);
        // second line starts after first line + one space
        let off = offset_of(para, 1, 0, 10);
        assert_eq!(para[off..].split(' ').next().unwrap(), lines[1].split(' ').next().unwrap());
    }
}
