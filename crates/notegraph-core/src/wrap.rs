//! Word wrapping in `char` columns, and mapping between buffer columns and
//! wrapped (visual) positions.
//!
//! Widths are counted in characters, which matches the monospace GUI and a
//! terminal frontend alike.

use std::ops::Range;

/// Splits `text` into rows of at most `width` chars, breaking after spaces
/// where possible and mid-word otherwise. Returns `char` ranges covering
/// the whole text. Spaces at a break stay on the row they follow (they may
/// overhang `width`), so no row starts with a space produced by wrapping.
///
/// Always returns at least one row; an empty text yields `[0..0]`.
pub fn wrap(text: &str, width: usize) -> Vec<Range<usize>> {
    wrap_hanging(text, width, 0)
}

/// [`wrap`], with every row after the first `hang` columns narrower, for
/// text whose later rows are indented under its first (a list item's
/// text under its marker).
pub fn wrap_hanging(text: &str, width: usize, hang: usize) -> Vec<Range<usize>> {
    let first = width.max(1);
    let rest = width.saturating_sub(hang).max(1);
    let chars: Vec<char> = text.chars().collect();
    let mut rows = Vec::new();
    let mut start = 0;
    loop {
        let width = if rows.is_empty() { first } else { rest };
        if chars.len() - start <= width {
            break;
        }
        let limit = start + width;
        let mut end = (start + 1..=limit)
            .rev()
            .find(|&i| chars[i - 1] == ' ')
            .unwrap_or(limit);
        while end < chars.len() && chars[end] == ' ' {
            end += 1;
        }
        rows.push(start..end);
        start = end;
    }
    rows.push(start..chars.len());
    rows
}

/// The row containing buffer column `col`, and the column within that row.
/// A column on a row boundary belongs to the later row.
pub fn locate(rows: &[Range<usize>], col: usize) -> (usize, usize) {
    let row = rows.iter().rposition(|r| r.start <= col).unwrap_or(0);
    (row, col - rows[row].start)
}

/// The buffer column for column `vcol` of `row`, clamped to the row. On
/// every row but the last, the row's end is the next row's start, so the
/// cursor stops one short of it.
pub fn column_in_row(rows: &[Range<usize>], row: usize, vcol: usize) -> usize {
    let range = &rows[row];
    let len = range.end - range.start;
    let max = if row + 1 == rows.len() {
        len
    } else {
        len.saturating_sub(1)
    };
    range.start + vcol.min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(text: &str, width: usize) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        wrap(text, width)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect()
    }

    #[test]
    fn short_text_is_one_row() {
        assert_eq!(wrap("hello", 10), vec![0..5]);
        assert_eq!(wrap("", 10), vec![0..0]);
        assert_eq!(wrap("exact", 5), vec![0..5]);
    }

    #[test]
    fn breaks_after_spaces() {
        assert_eq!(
            rows_of("the quick brown fox", 10),
            ["the quick ", "brown fox"]
        );
        assert_eq!(rows_of("aaa bbb ccc", 4), ["aaa ", "bbb ", "ccc"]);
    }

    #[test]
    fn hanging_rows_are_narrower_than_the_first() {
        let text = "- one two three four";
        let chars: Vec<char> = text.chars().collect();
        let rows: Vec<String> = wrap_hanging(text, 10, 2)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect();
        assert_eq!(rows, ["- one two ", "three ", "four"]);
        assert_eq!(
            wrap_hanging("abcd", 2, 5),
            [0..2, 2..3, 3..4],
            "at least a column"
        );
    }

    #[test]
    fn long_words_break_mid_word() {
        assert_eq!(rows_of("abcdefghij", 4), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn spaces_at_a_break_overhang() {
        assert_eq!(rows_of("abcd   ef", 4), ["abcd   ", "ef"]);
        // Typing a space at the margin moves the cursor to a fresh row.
        assert_eq!(rows_of("abcd ", 4), ["abcd ", ""]);
    }

    #[test]
    fn rows_cover_text_without_gaps() {
        let text = "lorem ipsum dolor sit amet, consectetur adipiscing elit sed do";
        let rows = wrap(text, 12);
        assert_eq!(rows.first().unwrap().start, 0);
        assert_eq!(rows.last().unwrap().end, text.chars().count());
        assert!(rows.windows(2).all(|w| w[0].end == w[1].start));
        assert!(rows.iter().all(|r| text[r.clone()].trim_end().len() <= 12));
    }

    #[test]
    fn locate_assigns_boundaries_to_the_later_row() {
        let rows = wrap("aaa bbb ccc", 4); // [0..4, 4..8, 8..11]
        assert_eq!(locate(&rows, 0), (0, 0));
        assert_eq!(locate(&rows, 3), (0, 3));
        assert_eq!(locate(&rows, 4), (1, 0));
        assert_eq!(locate(&rows, 11), (2, 3));
    }

    #[test]
    fn column_in_row_clamps_to_row() {
        let rows = wrap("aaa bbb ccc", 4);
        assert_eq!(column_in_row(&rows, 0, 2), 2);
        assert_eq!(column_in_row(&rows, 0, 9), 3);
        assert_eq!(column_in_row(&rows, 2, 9), 11);
    }
}
