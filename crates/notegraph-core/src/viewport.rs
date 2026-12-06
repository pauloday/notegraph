//! Scrolling and hit-testing math shared by all frontends.

/// The range of lines a frontend currently shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Viewport {
    /// Index of the first visible line.
    pub top: usize,
}

impl Viewport {
    /// Scrolls the minimum amount needed for `line` to be visible in a
    /// view `rows` lines tall.
    pub fn scroll_to(&mut self, line: usize, rows: usize) {
        let rows = rows.max(1);
        if line < self.top {
            self.top = line;
        } else if line >= self.top + rows {
            self.top = line + 1 - rows;
        }
    }
}

/// The cursor column (a `char` boundary in `line`) nearest to `x`.
///
/// `width` measures the rendered width of a string in the same units as `x`
/// (pixels, terminal cells, ...), so every frontend can map a pointer
/// position to a cursor column with its own font metrics.
pub fn column_at_x(line: &str, x: f64, mut width: impl FnMut(&str) -> f64) -> usize {
    let mut best = (0, x.abs());
    for (col, (byte, ch)) in line.char_indices().enumerate() {
        let right_edge = width(&line[..byte + ch.len_utf8()]);
        let distance = (x - right_edge).abs();
        if distance < best.1 {
            best = (col + 1, distance);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A monospace "font" ten units per char.
    fn mono(s: &str) -> f64 {
        s.chars().count() as f64 * 10.0
    }

    #[test]
    fn column_at_x_snaps_to_nearest_boundary() {
        assert_eq!(column_at_x("hello", -5.0, mono), 0);
        assert_eq!(column_at_x("hello", 4.0, mono), 0);
        assert_eq!(column_at_x("hello", 6.0, mono), 1);
        assert_eq!(column_at_x("hello", 31.0, mono), 3);
        assert_eq!(column_at_x("hello", 500.0, mono), 5);
        assert_eq!(column_at_x("", 50.0, mono), 0);
    }

    #[test]
    fn column_at_x_handles_multibyte_chars() {
        assert_eq!(column_at_x("é✓x", 21.0, mono), 2);
    }

    #[test]
    fn visible_line_does_not_scroll() {
        let mut view = Viewport { top: 5 };
        view.scroll_to(9, 10);
        assert_eq!(view.top, 5);
    }

    #[test]
    fn scrolls_down_to_reveal_line_at_bottom() {
        let mut view = Viewport { top: 0 };
        view.scroll_to(12, 10);
        assert_eq!(view.top, 3);
    }

    #[test]
    fn scrolls_up_to_reveal_line_at_top() {
        let mut view = Viewport { top: 8 };
        view.scroll_to(2, 10);
        assert_eq!(view.top, 2);
    }

    #[test]
    fn zero_rows_is_treated_as_one() {
        let mut view = Viewport { top: 0 };
        view.scroll_to(4, 0);
        assert_eq!(view.top, 4);
    }
}
