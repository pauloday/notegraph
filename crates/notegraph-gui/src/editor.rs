//! The text editor shared by note pages and the settings file: word-wrapped
//! layout, painting (text, selection, cursor), hit testing and scrolling.
//! What differs between them (fonts, colors, editable parts, decorations)
//! is passed in by the caller.

use std::ops::Range;

use notegraph_core::wrap::{column_in_row, locate, wrap_hanging};
use notegraph_core::{Cursor, TextBuffer};

use crate::canvas::{Canvas, Rgb};
use crate::link::{UNDERLINE_OFFSET, UNDERLINE_WIDTH};
use crate::view::{draw_chars, Fonts, Metrics, Rect};

/// Cursor width in logical pixels.
const CURSOR_WIDTH: f32 = 2.0;

/// Blank columns shown inside a line, before char `at`, to make room for a
/// decoration such as the title's `# ` or a color swatch. Wrapped rows
/// after the first are indented by the same amount.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inset {
    pub at: usize,
    pub columns: usize,
}

/// How one line is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LineSpec {
    pub inset: Inset,
    /// Columns wrapped rows after the first are indented by, besides the
    /// inset: a list item's text hangs under its marker.
    pub hang: usize,
    /// Space below the line, in physical pixels.
    pub gap: f32,
}

/// One line of the buffer, wrapped, in content coordinates (y = 0 is the
/// top of the text).
#[derive(Debug, Clone, PartialEq)]
pub struct LineBox {
    pub line: usize,
    pub rows: Vec<Range<usize>>,
    pub inset: Inset,
    /// See [`LineSpec::hang`].
    pub hang: usize,
    pub top: f32,
    pub bottom: f32,
}

impl LineBox {
    /// The row holding `col` and the visual column it is drawn at.
    pub fn locate(&self, col: usize) -> (usize, usize) {
        let (row, in_row) = locate(&self.rows, col);
        (row, in_row + self.shift(row, col))
    }

    /// Inset columns before `col` in `row`.
    fn shift(&self, row: usize, col: usize) -> usize {
        if row > 0 {
            self.inset.columns + self.hang
        } else if col >= self.inset.at {
            self.inset.columns
        } else {
            0
        }
    }

    /// The column of the char nearest visual column `vcol` of `row`.
    pub fn column_at(&self, row: usize, vcol: usize) -> usize {
        let row = row.min(self.rows.len() - 1);
        let gap_start = if row == 0 {
            self.inset.at.saturating_sub(self.rows[0].start)
        } else {
            0
        };
        let text_col = if row > 0 {
            vcol.saturating_sub(self.inset.columns + self.hang)
        } else if vcol < gap_start {
            vcol
        } else if vcol < gap_start + self.inset.columns {
            gap_start
        } else {
            vcol - self.inset.columns
        };
        column_in_row(&self.rows, row, text_col)
    }
}

/// A buffer's lines, wrapped and stacked.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    pub lines: Vec<LineBox>,
    pub height: f32,
}

impl TextLayout {
    /// Lays out `buffer` wrapped at `columns`, each line as `spec` says.
    pub fn new(
        buffer: &TextBuffer,
        columns: usize,
        m: &Metrics,
        spec: impl Fn(usize) -> LineSpec,
    ) -> Self {
        let mut lines = Vec::with_capacity(buffer.line_count());
        let mut y = 0.0;
        for line in 0..buffer.line_count() {
            let LineSpec { inset, hang, gap } = spec(line);
            let width = columns.saturating_sub(inset.columns).max(1);
            let rows = wrap_hanging(buffer.line(line), width, hang);
            let bottom = y + rows.len() as f32 * m.line_height();
            lines.push(LineBox {
                line,
                rows,
                inset,
                hang,
                top: y,
                bottom,
            });
            y = bottom + gap;
        }
        Self { lines, height: y }
    }

    /// The line at content height `y`; the gap below a line belongs to it.
    pub fn line_at(&self, y: f32) -> &LineBox {
        // A line owns content heights up to the next line's top.
        let next_tops = self.lines.iter().skip(1).map(|line| line.top);
        self.lines
            .iter()
            .zip(next_tops.map(Some).chain([None]))
            .find(|(_, next)| next.is_some_and(|top| y < top))
            .map(|(line, _)| line)
            .or(self.lines.last())
            .expect("a buffer has at least one line")
    }

    /// Top of the row holding `cursor`, and its visual column.
    pub fn cursor_position(&self, cursor: Cursor, m: &Metrics) -> (f32, usize) {
        let line = &self.lines[cursor.line];
        let (row, vcol) = line.locate(cursor.col);
        (line.top + row as f32 * m.line_height(), vcol)
    }

    /// `scroll` changed as little as possible so the row holding `cursor`
    /// is inside a view `view` pixels high.
    pub fn follow(&self, scroll: f32, cursor: Cursor, view: f32, m: &Metrics) -> f32 {
        let (top, _) = self.cursor_position(cursor, m);
        if top < scroll {
            top
        } else if top + m.line_height() > scroll + view {
            top + m.line_height() - view
        } else {
            scroll
        }
    }

    /// `scroll` limited to the text.
    pub fn clamp_scroll(&self, scroll: f32, view: f32) -> f32 {
        scroll.clamp(0.0, (self.height - view).max(0.0))
    }
}

/// Which of the app's fonts a run of text is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Face {
    #[default]
    Regular,
    /// The bold face, as titles use.
    Bold,
    Italic,
    BoldItalic,
    /// The info face, as links, labels and hints use.
    Info,
}

impl Face {
    /// The text face for bold and/or italic text.
    pub fn text(bold: bool, italic: bool) -> Face {
        match (bold, italic) {
            (false, false) => Face::Regular,
            (true, false) => Face::Bold,
            (false, true) => Face::Italic,
            (true, true) => Face::BoldItalic,
        }
    }
}

/// A run of a line's chars (`cols`) drawn in one color and face.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub cols: Range<usize>,
    pub color: Rgb,
    pub face: Face,
    pub underline: bool,
    /// Drawn in place of each of the span's chars: a list's `-` shows as
    /// a bullet.
    pub glyph: Option<char>,
}

impl Span {
    /// Columns `cols` in `color` and `face`, not underlined.
    pub fn new(cols: Range<usize>, color: Rgb, face: Face) -> Self {
        Self {
            cols,
            color,
            face,
            underline: false,
            glyph: None,
        }
    }
}

/// How a line's text is drawn: which chars get which color and face.
/// Chars outside every span are not drawn (the caller draws them itself).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineStyle {
    pub spans: Vec<Span>,
}

impl LineStyle {
    /// The whole line in one color.
    pub fn plain(color: Rgb) -> Self {
        Self::whole(color, Face::Regular)
    }

    /// The whole line in one color and face.
    pub fn whole(color: Rgb, face: Face) -> Self {
        Self {
            spans: vec![Span::new(0..usize::MAX, color, face)],
        }
    }
}

/// A laid-out buffer placed on screen.
#[derive(Debug, Clone, Copy)]
pub struct TextArea<'a> {
    pub layout: &'a TextLayout,
    /// Left edge of the text.
    pub x: f32,
    /// Screen y of the top of the text, scrolling included.
    pub origin: f32,
    /// Nothing is drawn outside this.
    pub clip: Rect,
}

impl TextArea<'_> {
    /// Screen y of the top of `row` of `line`.
    pub fn row_top(&self, line: &LineBox, row: usize, m: &Metrics) -> f32 {
        self.origin + line.top + row as f32 * m.line_height()
    }

    /// Screen x of visual column `vcol`.
    pub fn column_x(&self, vcol: usize, m: &Metrics) -> f32 {
        self.x + vcol as f32 * m.advance()
    }

    /// The text position nearest (`x`, `y`), for clicks and drags.
    pub fn cursor_at(&self, x: f32, y: f32, m: &Metrics) -> Cursor {
        let content_y = y - self.origin;
        let line = self.layout.line_at(content_y);
        let row = ((content_y - line.top) / m.line_height()).floor().max(0.0) as usize;
        let vcol = ((x - self.x) / m.advance()).round().max(0.0) as usize;
        Cursor {
            line: line.line,
            col: line.column_at(row, vcol),
        }
    }

    /// Lines with any part inside the clip rectangle.
    pub fn visible(&self) -> impl Iterator<Item = &LineBox> {
        let (top, bottom) = (self.clip.y, self.clip.y + self.clip.h);
        self.layout
            .lines
            .iter()
            .filter(move |l| self.origin + l.bottom >= top && self.origin + l.top <= bottom)
    }

    /// Draws the selection and the text of `buffer`, styled per line.
    pub fn draw_text(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        buffer: &TextBuffer,
        selection_color: Rgb,
        style: impl Fn(usize) -> LineStyle,
    ) {
        let c = self.clip;
        canvas.set_clip(c.x as i32, c.y as i32, c.w as i32, c.h as i32);
        let selection = buffer.selection();
        for line in self.visible() {
            let text: Vec<char> = buffer.line(line.line).chars().collect();
            if let Some(range) = selected_columns(selection, line.line, text.len()) {
                self.draw_selection(canvas, m, line, range, text.len(), selection_color);
            }
            let LineStyle { spans } = style(line.line);
            for (row, cols) in line.rows.iter().enumerate() {
                let top = self.row_top(line, row, m);
                for span in &spans {
                    let font = fonts.face(span.face);
                    let (color, span_cols) = (span.color, &span.cols);
                    let (from, to) = (cols.start.max(span_cols.start), cols.end.min(span_cols.end));
                    // A span crossing the inset is drawn in two pieces.
                    let at = line.inset.at;
                    let (first, second) = if row == 0 && from < at && at < to {
                        (from..at, at..to)
                    } else {
                        (from..to, to..to)
                    };
                    for piece in [first, second].into_iter().filter(|p| p.start < p.end) {
                        let vcol = piece.start - cols.start + line.shift(row, piece.start);
                        let n = piece.len();
                        let chars: String = match span.glyph {
                            Some(glyph) => std::iter::repeat_n(glyph, n).collect(),
                            None => text[piece].iter().collect(),
                        };
                        let x = self.column_x(vcol, m);
                        draw_chars(canvas, font, m, &chars, x, top, color);
                        if span.underline {
                            let y = (top + m.ascent() + m.px(UNDERLINE_OFFSET)) as i32;
                            let h = m.px(UNDERLINE_WIDTH).max(1.0) as i32;
                            let w = (n as f32 * m.advance()).round() as i32;
                            canvas.fill_rect(x.round() as i32, y, w, h, color);
                        }
                    }
                }
            }
        }
        canvas.reset_clip();
    }

    /// Highlights columns `range` of `line` (a selected line break shows
    /// as one column past the end of the text).
    fn draw_selection(
        &self,
        canvas: &mut Canvas,
        m: &Metrics,
        line: &LineBox,
        range: Range<usize>,
        len: usize,
        color: Rgb,
    ) {
        for (row, cols) in line.rows.iter().enumerate() {
            let last = row + 1 == line.rows.len();
            let row_end = if last { len + 1 } else { cols.end };
            let (from, to) = (range.start.max(cols.start), range.end.min(row_end));
            if from >= to {
                continue;
            }
            let vcol = |col: usize| col - cols.start + line.shift(row, col);
            let (x0, x1) = (self.column_x(vcol(from), m), self.column_x(vcol(to), m));
            let top = self.row_top(line, row, m);
            let h = m.line_height() as i32;
            canvas.fill_rect(x0 as i32, top as i32, (x1 - x0).ceil() as i32, h, color);
        }
    }

    /// Draws the text cursor of `buffer`.
    pub fn draw_cursor(&self, canvas: &mut Canvas, m: &Metrics, buffer: &TextBuffer, color: Rgb) {
        let c = self.clip;
        canvas.set_clip(c.x as i32, c.y as i32, c.w as i32, c.h as i32);
        let (top, vcol) = self.layout.cursor_position(buffer.cursor(), m);
        let x = self.column_x(vcol, m).round() as i32;
        let width = m.px(CURSOR_WIDTH).max(1.0) as i32;
        let y = (self.origin + top) as i32;
        canvas.fill_rect(x, y, width, m.line_height() as i32, color);
        canvas.reset_clip();
    }
}

/// The selected columns of `line`, if any of it is selected.
fn selected_columns(
    selection: Option<(Cursor, Cursor)>,
    line: usize,
    len: usize,
) -> Option<Range<usize>> {
    let (start, end) = selection?;
    if !(start.line..=end.line).contains(&line) {
        return None;
    }
    let from = if line == start.line { start.col } else { 0 };
    let to = if line == end.line { end.col } else { len + 1 };
    (to > from).then_some(from..to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::test_metrics;

    fn layout(text: &str, columns: usize, inset: Inset) -> TextLayout {
        let buffer = TextBuffer::from_text(text);
        let m = test_metrics();
        TextLayout::new(&buffer, columns, &m, |line| LineSpec {
            inset: if line == 0 { inset } else { Inset::default() },
            hang: 0,
            gap: 5.0,
        })
    }

    #[test]
    fn lines_stack_with_gaps_and_wrap() {
        let layout = layout("short\na line long enough", 10, Inset::default());
        let [first, second] = &layout.lines[..] else {
            unreachable!()
        };
        assert_eq!((first.top, first.bottom), (0.0, 20.0));
        assert_eq!(second.top, 25.0);
        assert_eq!(second.rows.len(), 3, "a line / long / enough");
        assert_eq!(layout.height, 25.0 + 60.0 + 5.0);
    }

    #[test]
    fn insets_shift_text_after_them() {
        let swatch = Inset { at: 4, columns: 3 };
        let layout = layout("ab = #fff", 40, swatch);
        let line = &layout.lines[0];
        assert_eq!(line.locate(2), (0, 2), "before the inset");
        assert_eq!(line.locate(4), (0, 7), "after it");
        assert_eq!(line.column_at(0, 5), 4, "a click on the inset");
        assert_eq!(line.column_at(0, 8), 5);
        assert_eq!(line.column_at(0, 1), 1);
    }

    #[test]
    fn a_leading_inset_indents_every_row() {
        let title = Inset { at: 0, columns: 2 };
        let layout = layout("abcdefgh", 6, title);
        let line = &layout.lines[0];
        assert_eq!(line.rows, [0..4, 4..8]);
        assert_eq!(line.locate(0), (0, 2));
        assert_eq!(line.locate(5), (1, 3));
        assert_eq!(line.column_at(1, 3), 5);
        assert_eq!(line.column_at(1, 0), 4);
    }

    #[test]
    fn hanging_rows_line_up_under_the_text() {
        let buffer = TextBuffer::from_text("- one two three");
        let m = test_metrics();
        let layout = TextLayout::new(&buffer, 10, &m, |_| LineSpec {
            hang: 2,
            ..LineSpec::default()
        });
        let line = &layout.lines[0];
        assert_eq!(line.rows, [0..10, 10..15], "- one two / three");
        assert_eq!(line.locate(10), (1, 2), "under the text");
        assert_eq!(line.locate(2), (0, 2));
        assert_eq!(line.column_at(1, 2), 10);
        assert_eq!(line.column_at(1, 0), 10, "a click in the hang");
    }

    #[test]
    fn clicks_map_to_text_positions() {
        let layout = layout("first\nsecond line", 40, Inset::default());
        let m = test_metrics();
        let area = TextArea {
            layout: &layout,
            x: 100.0,
            origin: 50.0,
            clip: Rect::default(),
        };
        assert_eq!(area.cursor_at(121.0, 55.0, &m), Cursor { line: 0, col: 2 });
        // The gap below a line belongs to it.
        assert_eq!(area.cursor_at(100.0, 72.0, &m), Cursor { line: 0, col: 0 });
        assert_eq!(area.cursor_at(500.0, 80.0, &m), Cursor { line: 1, col: 11 });
        assert_eq!(area.cursor_at(0.0, 999.0, &m), Cursor { line: 1, col: 0 });
    }

    #[test]
    fn scrolling_follows_the_cursor() {
        let text: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let layout = layout(&text.join("\n"), 40, Inset::default());
        let m = test_metrics();
        let cursor = Cursor { line: 10, col: 0 };
        // Line 10 is at 250..270; a 100 pixel view must end at 270.
        assert_eq!(layout.follow(0.0, cursor, 100.0, &m), 170.0);
        assert_eq!(layout.follow(300.0, cursor, 100.0, &m), 250.0);
        assert_eq!(layout.follow(200.0, cursor, 100.0, &m), 200.0);
        assert_eq!(layout.clamp_scroll(9999.0, 100.0), layout.height - 100.0);
    }

    #[test]
    fn selected_columns_cover_line_breaks() {
        let sel = Some((Cursor { line: 0, col: 2 }, Cursor { line: 2, col: 1 }));
        assert_eq!(selected_columns(sel, 0, 5), Some(2..6));
        assert_eq!(selected_columns(sel, 1, 3), Some(0..4));
        assert_eq!(selected_columns(sel, 2, 3), Some(0..1));
        assert_eq!(selected_columns(sel, 3, 3), None);
    }
}
