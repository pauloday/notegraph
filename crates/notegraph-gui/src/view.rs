//! Screen layout, painting and hit testing for the editor panels and the
//! index. Independent of the windowing library: it reads core state and
//! draws into a [`Canvas`].
//!
//! Layout, left to right: the left editor (most recently opened page), the
//! right editor (second most recent) and the index (everything else). Only
//! as many columns are shown as there are pages, up to three.
//!
//! In an editor the title comes first, after an uneditable `# `. Each
//! paragraph is a block: the paragraph holding the cursor is plain, the
//! others are faded and clickable (following or creating their link), and
//! a paragraph that wraps gets a border.

use std::collections::HashMap;
use std::ops::Range;

use notegraph_core::wrap::{column_in_row, locate};
use notegraph_core::{
    Cursor, Document, NodeId, Page, Panel, Theme, Workspace, TITLE_PREFIX, WRAP_COLUMNS,
};

use crate::canvas::{Canvas, Rgb};
use crate::fonts;
use crate::text::{FontError, FontFace};

/// Text size in logical pixels for tests.
#[cfg(test)]
pub const FONT_SIZE: f32 = 16.0;

// Spacing in logical pixels; multiplied by the display scale.
pub(crate) const PADDING: f32 = 16.0;
const BLOCK_PAD_X: f32 = 8.0;
const BLOCK_PAD_Y: f32 = 3.0;
const BLOCK_GAP: f32 = 4.0;
const TITLE_GAP: f32 = 10.0;
const INDEX_WIDTH: f32 = 240.0;
const INDEX_ENTRY_PAD: f32 = 4.0;
const CURSOR_WIDTH: f32 = 2.0;
const LINK_BAR_WIDTH: f32 = 3.0;
/// Narrowest wrap width, for very small windows.
const MIN_COLUMNS: usize = 8;

/// The regular face for text and, if installed, a bold face for titles.
pub struct Fonts {
    /// The family both faces belong to.
    pub family: String,
    pub regular: FontFace,
    pub bold: Option<FontFace>,
}

impl Fonts {
    /// Loads `family` (the system's monospace font if empty) at `px`.
    pub fn load(family: &str, px: f32) -> Result<Self, FontError> {
        let files = fonts::locate(family).ok_or_else(|| FontError::NotFound(family.into()))?;
        let regular = FontFace::load(&files.regular, px, files.options)?;
        let bold = files
            .bold
            .and_then(|file| FontFace::load(&file, px, files.options).ok());
        Ok(Self {
            family: files.family,
            regular,
            bold,
        })
    }

    pub fn set_size(&mut self, px: f32) {
        self.regular.set_size(px);
        if let Some(bold) = &mut self.bold {
            bold.set_size(px);
        }
    }

    fn title(&mut self) -> &mut FontFace {
        self.bold.as_mut().unwrap_or(&mut self.regular)
    }
}

/// Font-derived sizes, in physical pixels.
#[derive(Debug, Clone, Copy, Default)]
pub struct Metrics {
    scale: f32,
    /// Width of one monospace column.
    advance: f32,
    line_height: f32,
    ascent: f32,
}

impl Metrics {
    pub fn new(fonts: &mut Fonts, scale: f32) -> Self {
        let font = &mut fonts.regular;
        Self {
            scale,
            advance: font.glyph('M').advance,
            line_height: font.line_height().round().max(1.0),
            ascent: font.ascent().round(),
        }
    }

    pub fn line_height(&self) -> f32 {
        self.line_height
    }

    /// Width of one monospace column.
    pub fn advance(&self) -> f32 {
        self.advance
    }

    /// Logical pixels to whole physical pixels.
    pub fn px(&self, logical: f32) -> f32 {
        (logical * self.scale).round()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Where the editors and the index sit in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub editors: Vec<(Panel, Rect)>,
    pub index: Option<Rect>,
}

impl Frame {
    /// One editor per page up to two, plus the index from three pages on.
    pub fn new(width: f32, height: f32, page_count: usize, metrics: &Metrics) -> Self {
        let index_width = if page_count > 2 {
            metrics.px(INDEX_WIDTH).min((width / 3.0).floor())
        } else {
            0.0
        };
        let editor_area = width - index_width;
        let mut editors = Vec::with_capacity(2);
        if page_count >= 2 {
            let half = (editor_area / 2.0).floor();
            editors.push((
                Panel::Left,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: half,
                    h: height,
                },
            ));
            let right = Rect {
                x: half,
                y: 0.0,
                w: editor_area - half,
                h: height,
            };
            editors.push((Panel::Right, right));
        } else {
            editors.push((
                Panel::Left,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: editor_area,
                    h: height,
                },
            ));
        }
        let index = (index_width > 0.0).then_some(Rect {
            x: editor_area,
            y: 0.0,
            w: index_width,
            h: height,
        });
        Self { editors, index }
    }

    pub fn editor(&self, panel: Panel) -> Option<Rect> {
        self.editors
            .iter()
            .find(|(p, _)| *p == panel)
            .map(|(_, r)| *r)
    }
}

/// Wrap width in columns for an editor `rect`: up to [`WRAP_COLUMNS`],
/// narrower if the panel is too small.
pub fn columns(rect: Rect, metrics: &Metrics) -> usize {
    let usable = rect.w - 2.0 * metrics.px(PADDING) - 2.0 * metrics.px(BLOCK_PAD_X);
    let fit = (usable / metrics.advance).floor().max(0.0) as usize;
    fit.clamp(MIN_COLUMNS, WRAP_COLUMNS)
}

/// One line (title or paragraph) of a laid-out page, in content
/// coordinates: y = 0 is the top of the page's content.
#[derive(Debug, Clone, PartialEq)]
pub struct LineBox {
    pub line: usize,
    pub rows: Vec<Range<usize>>,
    /// Top and bottom of the block, padding included.
    pub top: f32,
    pub bottom: f32,
    /// Top of the first row of text.
    pub text_top: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageLayout {
    pub lines: Vec<LineBox>,
    pub height: f32,
}

impl PageLayout {
    pub fn new(page: &Page, columns: usize, metrics: &Metrics) -> Self {
        let mut lines = Vec::with_capacity(page.buffer().line_count());
        let mut y = 0.0;
        for line in 0..page.buffer().line_count() {
            let rows = page.rows(line, columns);
            let (pad, gap) = if line == 0 {
                (0.0, metrics.px(TITLE_GAP))
            } else {
                (metrics.px(BLOCK_PAD_Y), metrics.px(BLOCK_GAP))
            };
            let text_top = y + pad;
            let bottom = text_top + rows.len() as f32 * metrics.line_height + pad;
            lines.push(LineBox {
                line,
                rows,
                top: y,
                bottom,
                text_top,
            });
            y = bottom + gap;
        }
        Self { lines, height: y }
    }

    /// The line at content height `y`; the gap below a block belongs to it.
    fn line_at(&self, y: f32) -> &LineBox {
        self.lines
            .iter()
            .zip(
                self.lines
                    .iter()
                    .skip(1)
                    .map(|next| next.top)
                    .chain([f32::INFINITY]),
            )
            .find(|(_, next_top)| y < *next_top)
            .map_or_else(
                || self.lines.last().expect("pages have a title"),
                |(b, _)| b,
            )
    }

    /// Top of the row holding `cursor`, and its visual column.
    fn cursor_position(&self, cursor: Cursor, metrics: &Metrics) -> (f32, usize) {
        let line = &self.lines[cursor.line];
        let (row, vcol) = locate(&line.rows, cursor.col);
        (line.text_top + row as f32 * metrics.line_height, vcol)
    }
}

/// What lies under a point.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// A text position: clicking places the cursor there.
    Text {
        panel: Panel,
        cursor: Cursor,
    },
    /// A finished paragraph: clicking opens the page it links to.
    Paragraph {
        panel: Panel,
        line: usize,
    },
    /// An entry of the index, by position.
    IndexEntry(usize),
    Nothing,
}

/// The state needed to lay out a window.
pub struct Scene<'a> {
    pub document: &'a Document,
    pub theme: &'a Theme,
    pub workspace: &'a Workspace,
    pub metrics: &'a Metrics,
    pub width: f32,
    pub height: f32,
}

impl Scene<'_> {
    fn frame(&self) -> Frame {
        Frame::new(
            self.width,
            self.height,
            self.document.pages().len(),
            self.metrics,
        )
    }

    fn page_in(&self, panel: Panel) -> Option<&Page> {
        self.workspace
            .page_in(panel)
            .and_then(|id| self.document.page(id))
    }

    /// Wrap width of the editor `panel`, or the widest wrap if it is hidden.
    pub fn columns(&self, panel: Panel) -> usize {
        self.frame()
            .editor(panel)
            .map_or(WRAP_COLUMNS, |rect| columns(rect, self.metrics))
    }
}

/// Per-page scroll positions and a request to bring the cursor into view.
#[derive(Debug, Default)]
pub struct Screen {
    scroll: HashMap<NodeId, f32>,
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// focused editor so the cursor is visible.
    pub follow_cursor: bool,
}

impl Screen {
    fn scroll_of(&self, page: &NodeId) -> f32 {
        self.scroll.get(page).copied().unwrap_or(0.0)
    }

    /// What is under (`x`, `y`). With `edit`, paragraphs are treated as
    /// text (for placing the cursor) instead of as links.
    pub fn hit(&self, scene: &Scene, x: f32, y: f32, edit: bool) -> Hit {
        let frame = scene.frame();
        let m = scene.metrics;
        for &(panel, rect) in &frame.editors {
            if !rect.contains(x, y) {
                continue;
            }
            let Some(page) = scene.page_in(panel) else {
                return Hit::Nothing;
            };
            let layout = PageLayout::new(page, columns(rect, m), m);
            let content_y = y - (rect.y + m.px(PADDING)) + self.scroll_of(page.id());
            let line = layout.line_at(content_y);
            if !edit && is_clickable(page, line.line) {
                return Hit::Paragraph {
                    panel,
                    line: line.line,
                };
            }
            let row = ((content_y - line.text_top) / m.line_height).floor();
            let row = (row.max(0.0) as usize).min(line.rows.len() - 1);
            let text_x = rect.x + m.px(PADDING) + m.px(BLOCK_PAD_X);
            let indent = Page::indent(line.line) as f32 * m.advance;
            let vcol = ((x - text_x - indent) / m.advance).round().max(0.0) as usize;
            let col = column_in_row(&line.rows, row, vcol);
            return Hit::Text {
                panel,
                cursor: Cursor {
                    line: line.line,
                    col,
                },
            };
        }
        if let Some(rect) = frame.index.filter(|r| r.contains(x, y)) {
            let entry_height = m.line_height + 2.0 * m.px(INDEX_ENTRY_PAD);
            let offset = y - rect.y - m.px(PADDING);
            if offset >= 0.0 {
                let entry = (offset / entry_height) as usize;
                if entry < scene.workspace.index().len() {
                    return Hit::IndexEntry(entry);
                }
            }
        }
        Hit::Nothing
    }

    /// Scrolls the editor under (`x`, `y`) by `dy` physical pixels.
    pub fn scroll_by(&mut self, scene: &Scene, x: f32, y: f32, dy: f32) {
        let frame = scene.frame();
        let Some((panel, _)) = frame.editors.iter().find(|(_, r)| r.contains(x, y)) else {
            return;
        };
        if let Some(id) = scene.workspace.page_in(*panel) {
            let scroll = self.scroll.entry(id.clone()).or_default();
            *scroll = (*scroll + dy).max(0.0);
        }
    }

    /// Paints the whole window.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        scene: &Scene,
        fonts: &mut Fonts,
        cursor_visible: bool,
        hover: &Hit,
    ) {
        let theme = scene.theme;
        canvas.clear(theme.background.0);
        let frame = scene.frame();
        for &(panel, rect) in &frame.editors {
            let Some(page) = scene.page_in(panel) else {
                continue;
            };
            let focused = scene.workspace.focus() == panel;
            let layout = PageLayout::new(page, columns(rect, scene.metrics), scene.metrics);
            let scroll = self.update_scroll(page, &layout, rect, scene.metrics, focused);
            let style = PanelStyle {
                panel,
                rect,
                scroll,
                cursor_visible: focused && cursor_visible,
            };
            draw_page(canvas, fonts, scene, page, &layout, &style, hover);
            if panel == Panel::Right {
                canvas.fill_rect(rect.x as i32, 0, 1, rect.h as i32, theme.separator.0);
            }
        }
        if let Some(rect) = frame.index {
            draw_index(canvas, fonts, scene, rect, hover);
        }
        self.follow_cursor = false;
    }

    /// Clamps the page's scroll position, first bringing the cursor into
    /// view if requested. Returns the position to draw at.
    fn update_scroll(
        &mut self,
        page: &Page,
        layout: &PageLayout,
        rect: Rect,
        m: &Metrics,
        focused: bool,
    ) -> f32 {
        let view = (rect.h - 2.0 * m.px(PADDING)).max(m.line_height);
        let scroll = self.scroll.entry(page.id().clone()).or_default();
        if focused && self.follow_cursor {
            let (top, _) = layout.cursor_position(page.cursor(), m);
            if top < *scroll {
                *scroll = top;
            } else if top + m.line_height > *scroll + view {
                *scroll = top + m.line_height - view;
            }
        }
        *scroll = scroll.clamp(0.0, (layout.height - view).max(0.0));
        *scroll
    }
}

/// Whether clicking paragraph `line` follows its link: a non-empty
/// paragraph other than the one being edited.
fn is_clickable(page: &Page, line: usize) -> bool {
    line > 0 && !page.buffer().line(line).is_empty() && line != page.cursor().line
}

struct PanelStyle {
    panel: Panel,
    rect: Rect,
    scroll: f32,
    cursor_visible: bool,
}

fn draw_page(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    layout: &PageLayout,
    style: &PanelStyle,
    hover: &Hit,
) {
    let (m, theme) = (scene.metrics, scene.theme);
    let rect = style.rect;
    canvas.set_clip(rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
    let origin_y = rect.y + m.px(PADDING) - style.scroll;
    let block_x = rect.x + m.px(PADDING);
    let text_x = block_x + m.px(BLOCK_PAD_X);
    let columns = columns(rect, m);
    let block_w = columns as f32 * m.advance + 2.0 * m.px(BLOCK_PAD_X);
    // The "# " appears once the page has content, so a fresh notepad shows
    // nothing but the cursor.
    let show_prefix = !page.title().is_empty() || page.buffer().line_count() > 1;

    for line in &layout.lines {
        let (top, bottom) = (origin_y + line.top, origin_y + line.bottom);
        if bottom < rect.y || top > rect.y + rect.h {
            continue;
        }
        let text: Vec<char> = page.buffer().line(line.line).chars().collect();
        if line.line == 0 {
            if show_prefix {
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    TITLE_PREFIX,
                    text_x,
                    top,
                    theme.muted_text.0,
                );
            }
        } else {
            let hovered = *hover
                == Hit::Paragraph {
                    panel: style.panel,
                    line: line.line,
                };
            let background = if hovered {
                Some(theme.hover.0)
            } else if is_clickable(page, line.line) {
                Some(theme.finished_paragraph.0)
            } else {
                None
            };
            let (x, y, w, h) = (
                block_x as i32,
                top as i32,
                block_w as i32,
                (bottom - top) as i32,
            );
            if let Some(color) = background {
                canvas.fill_rect(x, y, w, h, color);
            }
            if line.rows.len() > 1 {
                canvas.stroke_rect(x, y, w, h, theme.border.0);
            }
            if page.link(line.line).is_some() && !text.is_empty() {
                canvas.fill_rect(x, y, m.px(LINK_BAR_WIDTH) as i32, h, theme.link_marker.0);
            }
        }
        let indent = Page::indent(line.line) as f32 * m.advance;
        let (font, color) = if line.line == 0 {
            (fonts.title(), theme.text.0)
        } else {
            (&mut fonts.regular, theme.text.0)
        };
        for (row, range) in line.rows.iter().enumerate() {
            let row_top = origin_y + line.text_top + row as f32 * m.line_height;
            let row_text: String = text[range.clone()].iter().collect();
            draw_chars(canvas, font, m, &row_text, text_x + indent, row_top, color);
        }
    }

    if style.cursor_visible {
        let cursor = page.cursor();
        let (top, vcol) = layout.cursor_position(cursor, m);
        let x = text_x + (Page::indent(cursor.line) + vcol) as f32 * m.advance;
        let width = m.px(CURSOR_WIDTH).max(1.0) as i32;
        let y = (origin_y + top) as i32;
        canvas.fill_rect(
            x.round() as i32,
            y,
            width,
            m.line_height as i32,
            theme.cursor.0,
        );
    }
    canvas.reset_clip();
}

fn draw_index(canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, rect: Rect, hover: &Hit) {
    let (m, theme) = (scene.metrics, scene.theme);
    canvas.fill_rect(
        rect.x as i32,
        rect.y as i32,
        rect.w as i32,
        rect.h as i32,
        theme.index_background.0,
    );
    canvas.fill_rect(
        rect.x as i32,
        rect.y as i32,
        1,
        rect.h as i32,
        theme.separator.0,
    );
    canvas.set_clip(rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);

    let pad = m.px(INDEX_ENTRY_PAD);
    let entry_height = m.line_height + 2.0 * pad;
    let x = rect.x + m.px(PADDING);
    let max_chars = ((rect.w - 2.0 * m.px(PADDING) - 2.0 * pad) / m.advance).max(1.0) as usize;
    for (i, id) in scene.workspace.index().iter().enumerate() {
        let top = rect.y + m.px(PADDING) + i as f32 * entry_height;
        if top > rect.y + rect.h {
            break;
        }
        if *hover == Hit::IndexEntry(i) {
            let w = rect.w - 2.0 * m.px(PADDING) + 2.0 * pad;
            canvas.fill_rect(
                (x - pad) as i32,
                top as i32,
                w as i32,
                entry_height as i32,
                theme.hover.0,
            );
        }
        let title = scene.document.page(id).map_or("", Page::title);
        let (label, color) = if title.is_empty() {
            ("Untitled", theme.muted_text.0)
        } else {
            (title, theme.text.0)
        };
        let label = truncate(label, max_chars);
        draw_chars(canvas, &mut fonts.regular, m, &label, x, top + pad, color);
    }
    canvas.reset_clip();
}

/// `text` cut to `max` chars, ending in an ellipsis if shortened.
pub(crate) fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

/// Draws `text` on the monospace grid starting at `x`, in the row whose
/// top is `top`.
pub(crate) fn draw_chars(
    canvas: &mut Canvas,
    font: &mut FontFace,
    m: &Metrics,
    text: &str,
    x: f32,
    top: f32,
    color: Rgb,
) {
    let baseline = (top + m.ascent).round() as i32;
    for (i, ch) in text.chars().enumerate() {
        if let Some(bitmap) = &font.glyph(ch).bitmap {
            let pen = (x + i as f32 * m.advance).round() as i32;
            let (x, y) = (pen + bitmap.left, baseline + bitmap.top);
            let (w, h, mask) = (bitmap.width, bitmap.height, &bitmap.coverage);
            if bitmap.subpixel {
                canvas.draw_subpixel_mask(x, y, w, h, mask, color);
            } else {
                canvas.draw_mask(x, y, w, h, mask, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notegraph_core::EditCommand;

    fn fonts() -> Fonts {
        Fonts::load("", FONT_SIZE).expect("a monospace font must be installed")
    }

    fn metrics() -> Metrics {
        Metrics {
            scale: 1.0,
            advance: 10.0,
            line_height: 20.0,
            ascent: 15.0,
        }
    }

    fn document(paragraphs: &[&str]) -> (Document, NodeId) {
        let mut doc = Document::new();
        let id = doc.pages()[0].id().clone();
        let page = doc.page_mut(&id).unwrap();
        page.insert("Title");
        for p in paragraphs {
            page.apply(EditCommand::Newline, 90);
            page.insert(p);
        }
        (doc, id)
    }

    #[test]
    fn frame_grows_with_page_count() {
        let m = metrics();
        let one = Frame::new(1000.0, 500.0, 1, &m);
        assert_eq!(one.editors.len(), 1);
        assert_eq!(one.editors[0].1.w, 1000.0);
        assert_eq!(one.index, None);

        let two = Frame::new(1000.0, 500.0, 2, &m);
        assert_eq!(two.editors.len(), 2);
        assert_eq!(two.editor(Panel::Right).unwrap().x, 500.0);
        assert_eq!(two.index, None);

        let three = Frame::new(1000.0, 500.0, 3, &m);
        let index = three.index.unwrap();
        assert_eq!(index.w, INDEX_WIDTH);
        assert_eq!(index.x + index.w, 1000.0);
        assert_eq!(
            three.editor(Panel::Right).unwrap().x,
            (1000.0 - INDEX_WIDTH) / 2.0
        );
    }

    #[test]
    fn columns_cap_at_wrap_width_and_shrink_in_narrow_panels() {
        let m = metrics();
        let wide = Rect {
            x: 0.0,
            y: 0.0,
            w: 5000.0,
            h: 100.0,
        };
        assert_eq!(columns(wide, &m), WRAP_COLUMNS);
        // 448 px minus 2×16 padding and 2×8 block padding = 400 px = 40 columns.
        let narrow = Rect { w: 448.0, ..wide };
        assert_eq!(columns(narrow, &m), 40);
        let tiny = Rect { w: 10.0, ..wide };
        assert_eq!(columns(tiny, &m), MIN_COLUMNS);
    }

    #[test]
    fn page_layout_stacks_title_then_paragraph_blocks() {
        let m = metrics();
        let (doc, id) = document(&["short", "a paragraph long enough to wrap"]);
        let layout = PageLayout::new(doc.page(&id).unwrap(), 20, &m);
        assert_eq!(layout.lines.len(), 3);
        let [title, first, second] = &layout.lines[..] else {
            unreachable!()
        };
        assert_eq!((title.top, title.bottom), (0.0, 20.0));
        assert_eq!(first.top, 20.0 + TITLE_GAP);
        assert_eq!(first.text_top, first.top + BLOCK_PAD_Y);
        assert_eq!(second.top, first.bottom + BLOCK_GAP);
        assert_eq!(second.rows.len(), 2);
        assert_eq!(layout.height, second.bottom + BLOCK_GAP);
    }

    fn hit_at(doc: &Document, ws: &Workspace, x: f32, y: f32, edit: bool) -> Hit {
        let m = metrics();
        let theme = Theme::default();
        let scene = Scene {
            document: doc,
            theme: &theme,
            workspace: ws,
            metrics: &m,
            width: 800.0,
            height: 600.0,
        };
        Screen::default().hit(&scene, x, y, edit)
    }

    #[test]
    fn clicking_a_finished_paragraph_is_a_link_and_ctrl_click_edits() {
        let (doc, _) = document(&["first", "second"]);
        let ws = Workspace::new(&doc, &[]);
        // Cursor is on "second" (line 2); "first" is line 1.
        let y = PADDING + 20.0 + TITLE_GAP + BLOCK_PAD_Y + 5.0;
        let x = PADDING + BLOCK_PAD_X + 2.0 * 10.0;
        assert_eq!(
            hit_at(&doc, &ws, x, y, false),
            Hit::Paragraph {
                panel: Panel::Left,
                line: 1
            }
        );
        assert_eq!(
            hit_at(&doc, &ws, x, y, true),
            Hit::Text {
                panel: Panel::Left,
                cursor: Cursor { line: 1, col: 2 }
            }
        );
    }

    #[test]
    fn clicking_the_title_or_current_paragraph_places_the_cursor() {
        let (doc, _) = document(&["first"]);
        let ws = Workspace::new(&doc, &[]);
        // Title text starts after the two-column "# " prefix.
        let x = PADDING + BLOCK_PAD_X + (2.0 + 3.0) * 10.0;
        assert_eq!(
            hit_at(&doc, &ws, x, PADDING + 5.0, false),
            Hit::Text {
                panel: Panel::Left,
                cursor: Cursor { line: 0, col: 3 }
            }
        );
        let y = PADDING + 20.0 + TITLE_GAP + BLOCK_PAD_Y + 5.0;
        assert!(matches!(hit_at(&doc, &ws, x, y, false), Hit::Text { .. }));
    }

    #[test]
    fn clicking_below_the_text_targets_the_last_line() {
        let (doc, _) = document(&["first"]);
        let ws = Workspace::new(&doc, &[]);
        assert_eq!(
            hit_at(&doc, &ws, 790.0, 590.0, false),
            Hit::Text {
                panel: Panel::Left,
                cursor: Cursor { line: 1, col: 5 }
            }
        );
    }

    #[test]
    fn index_entries_are_hit_by_row() {
        let mut doc = Document::new();
        for _ in 0..3 {
            doc.create_page();
        }
        let ws = Workspace::new(&doc, &[]);
        let index_x = 800.0 - INDEX_WIDTH + 20.0;
        let entry = 20.0 + 2.0 * INDEX_ENTRY_PAD;
        assert_eq!(
            hit_at(&doc, &ws, index_x, PADDING + 1.0, false),
            Hit::IndexEntry(0)
        );
        assert_eq!(
            hit_at(&doc, &ws, index_x, PADDING + entry + 1.0, false),
            Hit::IndexEntry(1)
        );
        assert_eq!(
            hit_at(&doc, &ws, index_x, PADDING + 5.0 * entry, false),
            Hit::Nothing
        );
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long title", 6), "a lon…");
    }

    #[test]
    fn drawing_paints_faded_blocks_links_and_cursor() {
        let (mut doc, id) = document(&["finished", "current"]);
        doc.follow_or_create_link(&id, 1).unwrap();
        let ws = Workspace::new(&doc, &[id]);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let (w, h) = (900, 400);
        let theme = Theme::default();
        let scene = Scene {
            document: &doc,
            theme: &theme,
            workspace: &ws,
            metrics: &m,
            width: w as f32,
            height: h as f32,
        };
        let mut pixels = vec![0; w * h];
        let mut screen = Screen::default();
        screen.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &scene,
            &mut fonts,
            true,
            &Hit::Nothing,
        );

        assert!(
            pixels.contains(&theme.finished_paragraph.0),
            "finished paragraph is faded"
        );
        assert!(
            pixels.contains(&theme.link_marker.0),
            "linked paragraph is marked"
        );
        assert!(pixels.contains(&theme.cursor.0), "cursor is drawn");
        assert!(
            !pixels.contains(&theme.index_background.0),
            "two pages: no index"
        );
        assert!(pixels.contains(&theme.separator.0), "two pages: two panels");
    }

    #[test]
    fn follow_cursor_scrolls_the_focused_page() {
        let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (doc, id) = document(&refs);
        let ws = Workspace::new(&doc, &[]);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let (w, h) = (400, 300);
        let theme = Theme::default();
        let scene = Scene {
            document: &doc,
            theme: &theme,
            workspace: &ws,
            metrics: &m,
            width: w as f32,
            height: h as f32,
        };
        let mut pixels = vec![0; w * h];
        let mut screen = Screen {
            follow_cursor: true,
            ..Screen::default()
        };
        screen.draw(
            &mut Canvas::new(&mut pixels, w, h),
            &scene,
            &mut fonts,
            true,
            &Hit::Nothing,
        );
        assert!(screen.scroll_of(&id) > 0.0);
        assert!(!screen.follow_cursor);
    }
}
