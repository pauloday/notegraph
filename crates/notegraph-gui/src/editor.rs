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
    /// Lay the line out on one row, not wrapped: what fits is shown,
    /// scrolled sideways so this column is in view, with a `…` where the
    /// line is cut. For table rows.
    pub unwrapped: Option<usize>,
    /// Take no space and show nothing: a line left out of a summary.
    pub hidden: bool,
    /// Show at most this many wrapped rows, with a `…` after the last
    /// when some are left out. For summaries.
    pub max_rows: Option<usize>,
    /// The line's text size against the rest, as a heading's is larger;
    /// `None` for the usual size. Its columns and rows grow with it.
    pub size: Option<f32>,
}

/// The first `max` of a line's wrapped `rows`, the last shortened by a
/// char if it fills its `width` (less `hang` after the first row), so a
/// `…` fits after it.
fn cut_rows(
    mut rows: Vec<Range<usize>>,
    max: usize,
    width: usize,
    hang: usize,
) -> Vec<Range<usize>> {
    rows.truncate(max);
    let room = if max > 1 {
        width.saturating_sub(hang)
    } else {
        width
    };
    if let Some(last) = rows.last_mut() {
        if last.len() >= room && last.end > last.start {
            last.end -= 1;
        }
    }
    rows
}

/// Drawn where an unwrapped line is cut off.
pub const ELLIPSIS: char = '\u{2026}';

/// The chars of an unwrapped line `len` chars long shown in `width`
/// columns, keeping column `target` in view, and whether it is cut at the
/// left and at the right. A cut takes a column for its `…`.
pub fn window(len: usize, width: usize, target: usize) -> (Range<usize>, bool, bool) {
    // The cursor can sit after the last char, so that needs a column too.
    if len < width {
        return (0..len, false, false);
    }
    let width = width.max(4);
    let target = target.min(len);
    if target + 2 <= width {
        return (0..width - 1, false, true);
    }
    let start = (target + 3 - width).min(len + 2 - width);
    let end = (start + width - 2).min(len);
    (start..end, true, end < len)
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
    /// Whether an unwrapped line is cut off at its left and right.
    pub cut: (bool, bool),
    pub top: f32,
    pub bottom: f32,
    /// See [`LineSpec::size`]: 1 for the usual size.
    pub scale: f32,
}

impl LineBox {
    /// The line's own metrics: `m` at its size.
    pub fn metrics(&self, m: &Metrics) -> Metrics {
        m.sized(self.scale)
    }

    /// The row holding `col` and the visual column it is drawn at.
    pub fn locate(&self, col: usize) -> (usize, usize) {
        // Columns scrolled out of an unwrapped line clamp to its edges.
        let first = self.rows[0].start;
        let last = self.rows[self.rows.len() - 1].end;
        let col = col.clamp(first, last.max(first));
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
            let LineSpec {
                mut inset,
                hang,
                gap,
                unwrapped,
                hidden,
                max_rows,
                size,
            } = spec(line);
            let scale = size.unwrap_or(1.0);
            let lm = m.sized(scale);
            if hidden {
                lines.push(LineBox {
                    line,
                    rows: vec![0..0; 1],
                    inset,
                    hang,
                    cut: (false, false),
                    top: y,
                    bottom: y,
                    scale,
                });
                continue;
            }
            // Larger text fits fewer columns.
            let fit = (columns as f32 / scale).floor() as usize;
            let width = fit.saturating_sub(inset.columns).max(1);
            let (rows, cut) = match unwrapped {
                Some(target) => {
                    let (shown, left, right) = window(buffer.line_len(line), width, target);
                    if left {
                        // The `…` takes the first column.
                        inset = Inset {
                            at: shown.start,
                            columns: inset.columns + 1,
                        };
                    }
                    (vec![shown], (left, right))
                }
                None => {
                    let rows = wrap_hanging(buffer.line(line), width, hang);
                    match max_rows {
                        Some(max) if rows.len() > max.max(1) => {
                            (cut_rows(rows, max.max(1), width, hang), (false, true))
                        }
                        _ => (rows, (false, false)),
                    }
                }
            };
            let bottom = y + rows.len() as f32 * lm.line_height();
            lines.push(LineBox {
                line,
                rows,
                inset,
                hang,
                cut,
                top: y,
                bottom,
                scale,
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
        (line.top + row as f32 * line.metrics(m).line_height(), vcol)
    }

    /// `scroll` changed as little as possible so the row holding `cursor`
    /// is inside a view `view` pixels high.
    pub fn follow(&self, scroll: f32, cursor: Cursor, view: f32, m: &Metrics) -> f32 {
        let (top, _) = self.cursor_position(cursor, m);
        let height = self.lines[cursor.line].metrics(m).line_height();
        if top < scroll {
            top
        } else if top + height > scroll + view {
            top + height - view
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
    /// Drawn as a checkbox across the span's columns (a task's `[ ]`),
    /// filled when ticked, in place of its chars.
    pub check: Option<bool>,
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
            check: None,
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
        self.origin + line.top + row as f32 * line.metrics(m).line_height()
    }

    /// Screen x of visual column `vcol`, in a line whose metrics are `m`
    /// ([`LineBox::metrics`]).
    pub fn column_x(&self, vcol: usize, m: &Metrics) -> f32 {
        self.x + vcol as f32 * m.advance()
    }

    /// The text position nearest (`x`, `y`), for clicks and drags.
    pub fn cursor_at(&self, x: f32, y: f32, m: &Metrics) -> Cursor {
        let content_y = y - self.origin;
        let line = self.layout.line_at(content_y);
        let lm = line.metrics(m);
        let row = ((content_y - line.top) / lm.line_height()).floor().max(0.0) as usize;
        let vcol = ((x - self.x) / lm.advance()).round().max(0.0) as usize;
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
        // Hidden lines take no space and show nothing.
        for line in self.visible().filter(|l| l.bottom > l.top) {
            let text: Vec<char> = buffer.line(line.line).chars().collect();
            if let Some(range) = selected_columns(selection, line.line, text.len()) {
                self.draw_selection(canvas, m, line, range, text.len(), selection_color);
            }
            let LineStyle { spans } = style(line.line);
            let lm = &line.metrics(m);
            for (row, cols) in line.rows.iter().enumerate() {
                let top = self.row_top(line, row, m);
                for span in &spans {
                    let font = fonts.face_at(span.face, line.scale);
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
                        let x = self.column_x(vcol, lm);
                        if let Some(checked) = span.check {
                            draw_checkbox(canvas, lm, m, x, top, n, checked, color);
                            continue;
                        }
                        let chars: String = match span.glyph {
                            Some(glyph) => std::iter::repeat_n(glyph, n).collect(),
                            None => text[piece].iter().collect(),
                        };
                        draw_chars(canvas, font, lm, &chars, x, top, color);
                        if span.underline {
                            let y = (top + lm.ascent() + m.px(UNDERLINE_OFFSET)) as i32;
                            let h = m.px(UNDERLINE_WIDTH).max(1.0) as i32;
                            let w = (n as f32 * lm.advance()).round() as i32;
                            canvas.fill_rect(x.round() as i32, y, w, h, color);
                        }
                    }
                }
            }
            self.draw_cuts(canvas, fonts, m, line, &spans);
        }
        canvas.reset_clip();
    }

    /// A `…` where an unwrapped line is cut, in the color of the char it
    /// hides (or of the line's glyphs, for an uncoloured char).
    fn draw_cuts(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        line: &LineBox,
        spans: &[Span],
    ) {
        let shown = &line.rows[0];
        let (left, right) = line.cut;
        let end = line.rows[line.rows.len() - 1].end;
        let (last_row, end_vcol) = line.locate(end);
        let ends = [
            (
                left,
                shown.start.saturating_sub(1),
                line.inset.columns.saturating_sub(1),
                0,
            ),
            (right, end, end_vcol, last_row),
        ];
        for (_, hidden, vcol, row) in ends.into_iter().filter(|e| e.0) {
            let top = self.row_top(line, row, m);
            // Padding is in no span: it takes the rules' color.
            let span = spans
                .iter()
                .find(|s| s.cols.contains(&hidden))
                .or_else(|| spans.iter().find(|s| s.glyph.is_some()));
            let Some(span) = span else {
                continue;
            };
            let lm = &line.metrics(m);
            let x = self.column_x(vcol, lm);
            let font = fonts.face_at(Face::Regular, line.scale);
            draw_chars(canvas, font, lm, &ELLIPSIS.to_string(), x, top, span.color);
        }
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
            let lm = &line.metrics(m);
            let (x0, x1) = (self.column_x(vcol(from), lm), self.column_x(vcol(to), lm));
            let top = self.row_top(line, row, m);
            let h = lm.line_height() as i32;
            canvas.fill_rect(x0 as i32, top as i32, (x1 - x0).ceil() as i32, h, color);
        }
    }

    /// Draws the text cursor of `buffer`.
    pub fn draw_cursor(&self, canvas: &mut Canvas, m: &Metrics, buffer: &TextBuffer, color: Rgb) {
        let c = self.clip;
        canvas.set_clip(c.x as i32, c.y as i32, c.w as i32, c.h as i32);
        let cell = self.cursor_cell(m, buffer);
        let width = m.px(CURSOR_WIDTH).max(1.0) as i32;
        canvas.fill_rect(cell.x as i32, cell.y as i32, width, cell.h as i32, color);
        canvas.reset_clip();
    }

    /// The character cell the cursor is on (one past the end of its line
    /// at the end), on screen.
    pub fn cursor_cell(&self, m: &Metrics, buffer: &TextBuffer) -> Rect {
        let (top, vcol) = self.layout.cursor_position(buffer.cursor(), m);
        let lm = &self.layout.lines[buffer.cursor().line].metrics(m);
        let x = self.column_x(vcol, lm).round();
        Rect {
            x,
            y: (self.origin + top).round(),
            w: self.column_x(vcol + 1, lm).round() - x,
            h: lm.line_height().round(),
        }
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

/// A checkbox across `columns` columns from `x`, on the row at `top`: a
/// square about as tall as the ascent, its inside filled when `checked`.
#[allow(clippy::too_many_arguments)]
fn draw_checkbox(
    canvas: &mut Canvas,
    lm: &Metrics,
    m: &Metrics,
    x: f32,
    top: f32,
    columns: usize,
    checked: bool,
    color: Rgb,
) {
    let width = columns as f32 * lm.advance();
    let side = (lm.ascent() * 0.95).min(width).round().max(4.0);
    let left = (x + (width - side) / 2.0).round() as i32;
    // Centred on the middle of a capital, which is about 0.7 ascents tall.
    let y = (top + lm.ascent() * 0.65 - side / 2.0).round() as i32;
    let side = side as i32;
    let stroke = m.px(1.5).round().max(1.0) as i32;
    canvas.fill_rect(left, y, side, stroke, color);
    canvas.fill_rect(left, y + side - stroke, side, stroke, color);
    canvas.fill_rect(left, y, stroke, side, color);
    canvas.fill_rect(left + side - stroke, y, stroke, side, color);
    if checked {
        let inset = stroke + (side / 6).max(1);
        let inner = side - 2 * inset;
        canvas.fill_rect(left + inset, y + inset, inner, inner, color);
    }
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
            ..LineSpec::default()
        })
    }

    #[test]
    fn the_cursor_cell_is_one_character_wide() {
        let mut buffer = TextBuffer::from_text("abc");
        let m = test_metrics();
        let layout = TextLayout::new(&buffer, 40, &m, |_| LineSpec::default());
        let area = TextArea {
            layout: &layout,
            x: 10.0,
            origin: 5.0,
            clip: Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 40.0,
            },
        };
        let cell = area.cursor_cell(&m, &buffer);
        assert_eq!((cell.x, cell.y, cell.w), (10.0, 5.0, m.advance()));
        assert_eq!(cell.h, m.line_height());
        buffer.move_to(Cursor { line: 0, col: 3 }, false);
        let end = area.cursor_cell(&m, &buffer);
        assert_eq!(end.x, 10.0 + 3.0 * m.advance(), "past the end");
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

    #[test]
    fn a_window_keeps_the_target_in_view_and_cuts_the_rest() {
        assert_eq!(window(5, 10, 5), (0..5, false, false), "fits");
        assert_eq!(window(20, 10, 3), (0..9, false, true));
        assert_eq!(window(20, 10, 15), (8..16, true, true));
        assert_eq!(window(20, 10, 20), (12..20, true, false), "at the end");
    }

    #[test]
    fn a_hidden_line_takes_no_space() {
        let buffer = TextBuffer::from_text("one\ntwo\nthree");
        let m = test_metrics();
        let layout = TextLayout::new(&buffer, 10, &m, |line| LineSpec {
            hidden: line == 1,
            ..LineSpec::default()
        });
        assert_eq!(layout.lines[1].top, layout.lines[1].bottom);
        assert_eq!(layout.lines[2].top, m.line_height());
        assert_eq!(layout.height, 2.0 * m.line_height());
    }

    #[test]
    fn an_unwrapped_line_scrolls_to_its_target() {
        let buffer = TextBuffer::from_text("0123456789abcdefghij");
        let m = test_metrics();
        let layout = TextLayout::new(&buffer, 10, &m, |_| LineSpec {
            unwrapped: Some(15),
            ..LineSpec::default()
        });
        let line = &layout.lines[0];
        assert_eq!(
            (line.rows.clone(), line.cut),
            (vec![8..16; 1], (true, true))
        );
        // The cursor at 15 is drawn 1 + 7 columns in, past the `…`.
        assert_eq!(line.locate(15), (0, 8));
        assert_eq!(line.column_at(0, 0), 8, "the ellipsis");
        assert_eq!(line.column_at(0, 3), 10);
        assert_eq!(line.locate(2), (0, 1), "scrolled out: the edge");
    }

    #[test]
    fn max_rows_cuts_a_wrapped_line_with_room_for_its_ellipsis() {
        let buffer = TextBuffer::from_text("aaaa bbbb cccc dddd");
        let m = test_metrics();
        let layout = TextLayout::new(&buffer, 5, &m, |_| LineSpec {
            max_rows: Some(2),
            ..LineSpec::default()
        });
        let line = &layout.lines[0];
        // "bbbb " fills its row, so it gives up a char for the `…`.
        assert_eq!(line.rows, vec![0..5, 5..9]);
        assert_eq!(line.cut, (false, true));
        assert_eq!(layout.height, 2.0 * m.line_height());
        // A line that fits is left whole.
        let layout = TextLayout::new(&buffer, 5, &m, |_| LineSpec {
            max_rows: Some(4),
            ..LineSpec::default()
        });
        assert_eq!(layout.lines[0].cut, (false, false));
        assert_eq!(layout.lines[0].rows.len(), 4);
    }
}
