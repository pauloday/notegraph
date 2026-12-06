//! Screen layout, painting and hit testing. Independent of the windowing
//! library: it reads core state and draws into a [`Canvas`].
//!
//! Left to right:
//!
//! - the **editor**, showing the primary page;
//! - a **gutter** with a link button beside each paragraph of the editor;
//! - the **backlinks** panel: one section per paragraph (in other pages)
//!   that links to the primary page, showing it with as much of its page
//!   around it as fits. A section can be expanded into an editor for its
//!   page; while it is, a second gutter holds that page's link buttons;
//! - the **index** of every other page, most recently opened first.
//!
//! With a single page only the editor and its gutter are shown.

use std::collections::HashMap;
use std::ops::Range;

use notegraph_core::wrap::{column_in_row, locate};
use notegraph_core::{
    Cursor, Document, NodeId, Page, Theme, Workspace, TITLE_PREFIX, WRAP_COLUMNS,
};

use crate::canvas::{Canvas, Rgb};
use crate::fonts;
use crate::text::{FontError, FontFace};

/// Text size in logical pixels for tests.
#[cfg(test)]
pub const FONT_SIZE: f32 = 16.0;

// Spacing in logical pixels; multiplied by the display scale.
pub(crate) const PADDING: f32 = 16.0;
const SECTION_PAD: f32 = 8.0;
const PARAGRAPH_GAP: f32 = 6.0;
const TITLE_GAP: f32 = 10.0;
const GUTTER_WIDTH: f32 = 32.0;
const BUTTON_INSET: f32 = 5.0;
const INDEX_WIDTH: f32 = 240.0;
const INDEX_ENTRY_PAD: f32 = 4.0;
const CURSOR_WIDTH: f32 = 2.0;
const LINK_BAR_WIDTH: f32 = 3.0;
/// Text rows a backlink section shows at least, before the panel scrolls.
const MIN_SECTION_ROWS: f32 = 3.0;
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
            advance: font.glyph('M').advance.max(1.0),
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

#[derive(Debug, Clone, Copy, PartialEq, Default)]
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

    fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Where each column sits in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub editor: Rect,
    pub gutter: Rect,
    pub backlinks: Option<Rect>,
    /// The second gutter, while a backlink section is expanded.
    pub section_gutter: Option<Rect>,
    pub index: Option<Rect>,
}

impl Layout {
    pub fn new(width: f32, height: f32, page_count: usize, expanded: bool, m: &Metrics) -> Self {
        let gutter_w = m.px(GUTTER_WIDTH);
        let column = |x: f32, w: f32| Rect {
            x,
            y: 0.0,
            w: w.max(0.0),
            h: height,
        };
        if page_count < 2 {
            let editor_w = (width - gutter_w).max(0.0);
            return Self {
                editor: column(0.0, editor_w),
                gutter: column(editor_w, gutter_w),
                backlinks: None,
                section_gutter: None,
                index: None,
            };
        }
        let index_w = m.px(INDEX_WIDTH).min((width / 4.0).floor());
        let gutters = if expanded { 2.0 } else { 1.0 } * gutter_w;
        let shared = (width - index_w - gutters).max(0.0);
        let editor_w = (shared / 2.0).floor();
        let backlinks_w = shared - editor_w;
        let editor = column(0.0, editor_w);
        let gutter = column(editor_w, gutter_w);
        let backlinks = column(gutter.x + gutter_w, backlinks_w);
        let mut x = backlinks.x + backlinks_w;
        let section_gutter = expanded.then(|| {
            let g = column(x, gutter_w);
            x += gutter_w;
            g
        });
        Self {
            editor,
            gutter,
            backlinks: Some(backlinks),
            section_gutter,
            index: Some(column(x, width - x)),
        }
    }
}

/// Wrap width in columns for text `pad` pixels inside `rect`: up to
/// [`WRAP_COLUMNS`], narrower if the space is too small.
fn columns(rect: Rect, pad: f32, metrics: &Metrics) -> usize {
    let usable = rect.w - 2.0 * pad;
    let fit = (usable / metrics.advance).floor().max(0.0) as usize;
    fit.clamp(MIN_COLUMNS, WRAP_COLUMNS)
}

/// One line (title or paragraph) of a laid-out page, in content
/// coordinates: y = 0 is the top of the page's content.
#[derive(Debug, Clone, PartialEq)]
pub struct LineBox {
    pub line: usize,
    pub rows: Vec<Range<usize>>,
    pub top: f32,
    pub bottom: f32,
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
            let bottom = y + rows.len() as f32 * metrics.line_height;
            lines.push(LineBox {
                line,
                rows,
                top: y,
                bottom,
            });
            let gap = if line == 0 { TITLE_GAP } else { PARAGRAPH_GAP };
            y = bottom + metrics.px(gap);
        }
        Self { lines, height: y }
    }

    /// The line at content height `y`; the gap below a line belongs to it.
    fn line_at(&self, y: f32) -> &LineBox {
        let next_tops = self.lines.iter().skip(1).map(|next| next.top);
        self.lines
            .iter()
            .zip(next_tops.chain([f32::INFINITY]))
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
        (line.top + row as f32 * metrics.line_height, vcol)
    }
}

/// The two places a page can be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The editor column, showing the primary page.
    Primary,
    /// The expanded backlink section.
    Section,
}

/// What lies under a point.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// A text position in an editor.
    Text {
        pane: Pane,
        cursor: Cursor,
    },
    /// The link button beside paragraph `line` of the page in `pane`.
    LinkButton {
        pane: Pane,
        line: usize,
    },
    /// Backlink section `index`, outside its editor if it is expanded.
    Section(usize),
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
    /// The page of the expanded backlink section, if one is expanded.
    pub expanded: Option<&'a NodeId>,
    /// The pane with keyboard focus.
    pub focus: Pane,
}

impl Scene<'_> {
    fn layout(&self) -> Layout {
        Layout::new(
            self.width,
            self.height,
            self.document.pages().len(),
            self.expanded_section().is_some(),
            self.metrics,
        )
    }

    fn primary(&self) -> Option<&Page> {
        self.workspace
            .primary()
            .and_then(|id| self.document.page(id))
    }

    /// The paragraphs linking to the primary page, as (page, line).
    pub fn backlinks(&self) -> Vec<(NodeId, usize)> {
        self.workspace
            .primary()
            .map(|id| self.document.linking_paragraphs(id))
            .unwrap_or_default()
    }

    /// Position of the expanded section among the backlinks.
    fn expanded_section(&self) -> Option<usize> {
        let page = self.expanded?;
        self.backlinks().iter().position(|(p, _)| p == page)
    }

    /// The page shown in `pane`.
    pub fn page_in(&self, pane: Pane) -> Option<&Page> {
        match pane {
            Pane::Primary => self.primary(),
            Pane::Section => self
                .expanded_section()
                .and(self.expanded)
                .and_then(|id| self.document.page(id)),
        }
    }
}

/// Where an editor draws: its clip rectangle, the left edge of its text,
/// the screen y of its content top (before scrolling) and its wrap width.
#[derive(Debug, Clone, Copy)]
struct Frame {
    pane: Pane,
    clip: Rect,
    x: f32,
    top: f32,
    columns: usize,
    /// Height available for content.
    view: f32,
}

/// A backlink section on screen.
#[derive(Debug, Clone)]
struct SectionBox {
    page: NodeId,
    line: usize,
    rect: Rect,
    header: Rect,
    body: Rect,
    expanded: bool,
}

/// Scroll positions, and a request to bring the cursor into view.
#[derive(Debug, Default)]
pub struct Screen {
    primary_scroll: HashMap<NodeId, f32>,
    section_scroll: HashMap<NodeId, f32>,
    backlinks_scroll: f32,
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// focused editor so the cursor is visible.
    pub follow_cursor: bool,
}

impl Screen {
    fn scrolls(&self, pane: Pane) -> &HashMap<NodeId, f32> {
        match pane {
            Pane::Primary => &self.primary_scroll,
            Pane::Section => &self.section_scroll,
        }
    }

    fn scroll_of(&self, pane: Pane, page: &NodeId) -> f32 {
        self.scrolls(pane).get(page).copied().unwrap_or(0.0)
    }

    fn header_height(m: &Metrics) -> f32 {
        m.line_height + 2.0 * m.px(SECTION_PAD / 2.0)
    }

    fn sections(&self, scene: &Scene, layout: &Layout) -> Vec<SectionBox> {
        let Some(panel) = layout.backlinks else {
            return Vec::new();
        };
        let m = scene.metrics;
        let links = scene.backlinks();
        let expanded = scene.expanded_section();
        let count = links.len() as f32;
        let header = Self::header_height(m);
        let min_body = MIN_SECTION_ROWS * m.line_height + 2.0 * m.px(SECTION_PAD);
        let heights: Vec<f32> = (0..links.len())
            .map(|i| match expanded {
                Some(e) if e == i => (panel.h - (count - 1.0) * header).max(header + min_body),
                Some(_) => header,
                None => (panel.h / count).floor().max(header + min_body),
            })
            .collect();
        let mut y = panel.y - self.backlinks_scroll;
        links
            .into_iter()
            .zip(heights)
            .enumerate()
            .map(|(i, ((page, line), h))| {
                let rect = Rect {
                    x: panel.x,
                    y: y.round(),
                    w: panel.w,
                    h: h.round(),
                };
                y += h;
                SectionBox {
                    page,
                    line,
                    rect,
                    header: Rect { h: header, ..rect },
                    body: Rect {
                        y: rect.y + header,
                        h: (rect.h - header).max(0.0),
                        ..rect
                    },
                    expanded: expanded == Some(i),
                }
            })
            .collect()
    }

    fn frame(&self, scene: &Scene, pane: Pane) -> Option<Frame> {
        let m = scene.metrics;
        let layout = scene.layout();
        let (clip, pad) = match pane {
            Pane::Primary => (layout.editor, m.px(PADDING)),
            Pane::Section => {
                let section = self
                    .sections(scene, &layout)
                    .into_iter()
                    .find(|s| s.expanded)?;
                (section.body, m.px(SECTION_PAD))
            }
        };
        Some(Frame {
            pane,
            clip,
            x: clip.x + pad,
            top: clip.y + pad,
            columns: columns(clip, pad, m),
            view: (clip.h - 2.0 * pad).max(m.line_height),
        })
    }

    /// Wrap width of the editor in `pane`.
    pub fn columns(&self, scene: &Scene, pane: Pane) -> usize {
        self.frame(scene, pane).map_or(WRAP_COLUMNS, |f| f.columns)
    }

    /// The page backlink section `index` shows, and its linking line.
    pub fn section(&self, scene: &Scene, index: usize) -> Option<(NodeId, usize)> {
        scene.backlinks().into_iter().nth(index)
    }

    /// Link buttons beside the paragraphs of the editor in `frame`, placed
    /// in `gutter`: (line, button) for every non-empty paragraph.
    fn buttons(&self, scene: &Scene, frame: &Frame, gutter: Rect) -> Vec<(usize, Rect)> {
        let m = scene.metrics;
        let Some(page) = scene.page_in(frame.pane) else {
            return Vec::new();
        };
        let layout = PageLayout::new(page, frame.columns, m);
        let origin = frame.top - self.scroll_of(frame.pane, page.id());
        let size = (gutter.w - 2.0 * m.px(BUTTON_INSET)).min(m.line_height + m.px(4.0));
        layout
            .lines
            .iter()
            .skip(1)
            .filter(|line| !page.buffer().line(line.line).trim().is_empty())
            .map(|line| {
                let row_mid = origin + line.top + m.line_height / 2.0;
                let rect = Rect {
                    x: (gutter.x + (gutter.w - size) / 2.0).round(),
                    y: (row_mid - size / 2.0).round(),
                    w: size,
                    h: size,
                };
                (line.line, rect)
            })
            .filter(|(_, r)| r.bottom() > frame.clip.y && r.y < frame.clip.bottom())
            .collect()
    }

    /// The cursor position for (`x`, `y`) in the editor in `pane`, clamped
    /// to its text (for clicks and drags).
    pub fn text_at(&self, scene: &Scene, pane: Pane, x: f32, y: f32) -> Option<Cursor> {
        let frame = self.frame(scene, pane)?;
        let page = scene.page_in(pane)?;
        let m = scene.metrics;
        let layout = PageLayout::new(page, frame.columns, m);
        let content_y = y - frame.top + self.scroll_of(pane, page.id());
        let line = layout.line_at(content_y);
        let row = ((content_y - line.top) / m.line_height).floor();
        let row = (row.max(0.0) as usize).min(line.rows.len() - 1);
        let indent = Page::indent(line.line) as f32 * m.advance;
        let vcol = ((x - frame.x - indent) / m.advance).round().max(0.0) as usize;
        Some(Cursor {
            line: line.line,
            col: column_in_row(&line.rows, row, vcol),
        })
    }

    /// What is under (`x`, `y`).
    pub fn hit(&self, scene: &Scene, x: f32, y: f32) -> Hit {
        let layout = scene.layout();
        let gutters = [
            (Pane::Primary, Some(layout.gutter)),
            (Pane::Section, layout.section_gutter),
        ];
        for (pane, gutter) in gutters {
            let (Some(gutter), Some(frame)) = (gutter, self.frame(scene, pane)) else {
                continue;
            };
            if !gutter.contains(x, y) {
                continue;
            }
            let button = self
                .buttons(scene, &frame, gutter)
                .into_iter()
                .find(|(_, r)| r.contains(x, y));
            return button.map_or(Hit::Nothing, |(line, _)| Hit::LinkButton { pane, line });
        }
        if layout.editor.contains(x, y) {
            return self
                .text_at(scene, Pane::Primary, x, y)
                .map_or(Hit::Nothing, |cursor| Hit::Text {
                    pane: Pane::Primary,
                    cursor,
                });
        }
        if layout.backlinks.is_some_and(|r| r.contains(x, y)) {
            for (i, section) in self.sections(scene, &layout).iter().enumerate() {
                if !section.rect.contains(x, y) {
                    continue;
                }
                if section.expanded && section.body.contains(x, y) {
                    if let Some(cursor) = self.text_at(scene, Pane::Section, x, y) {
                        return Hit::Text {
                            pane: Pane::Section,
                            cursor,
                        };
                    }
                }
                return Hit::Section(i);
            }
            return Hit::Nothing;
        }
        if let Some(rect) = layout.index.filter(|r| r.contains(x, y)) {
            let m = scene.metrics;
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

    /// Scrolls whatever is under (`x`, `y`) by `dy` physical pixels.
    pub fn scroll_by(&mut self, scene: &Scene, x: f32, y: f32, dy: f32) {
        let layout = scene.layout();
        let section = self
            .frame(scene, Pane::Section)
            .filter(|f| f.clip.contains(x, y));
        let pane = if layout.editor.contains(x, y) {
            Some(Pane::Primary)
        } else {
            section.map(|f| f.pane)
        };
        if let Some(pane) = pane {
            if let Some(page) = scene.page_in(pane) {
                let scrolls = match pane {
                    Pane::Primary => &mut self.primary_scroll,
                    Pane::Section => &mut self.section_scroll,
                };
                let scroll = scrolls.entry(page.id().clone()).or_default();
                *scroll = (*scroll + dy).max(0.0);
            }
        } else if layout.backlinks.is_some_and(|r| r.contains(x, y)) {
            self.backlinks_scroll = (self.backlinks_scroll + dy).max(0.0);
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
        let (m, theme) = (scene.metrics, scene.theme);
        canvas.clear(theme.background.0);
        let layout = scene.layout();
        self.clamp_backlinks_scroll(scene, &layout);

        for pane in [Pane::Primary, Pane::Section] {
            let Some(frame) = self.frame(scene, pane) else {
                continue;
            };
            let Some(page) = scene.page_in(pane) else {
                continue;
            };
            let page_layout = PageLayout::new(page, frame.columns, m);
            let focused = scene.focus == pane;
            let scroll = self.update_scroll(pane, page, &page_layout, &frame, m, focused);
            let style = EditorStyle {
                scroll,
                cursor: focused && cursor_visible,
            };
            if pane == Pane::Section {
                // The expanded section is drawn with the backlinks below.
                continue;
            }
            draw_editor(canvas, fonts, scene, page, &page_layout, &frame, &style);
        }

        if let Some(panel) = layout.backlinks {
            self.draw_backlinks(canvas, fonts, scene, &layout, panel, cursor_visible, hover);
        }
        let gutters = [
            (Pane::Primary, Some(layout.gutter)),
            (Pane::Section, layout.section_gutter),
        ];
        for (pane, gutter) in gutters {
            let Some(gutter) = gutter else { continue };
            draw_gutter_background(canvas, theme, gutter);
            let (Some(frame), Some(page)) = (self.frame(scene, pane), scene.page_in(pane)) else {
                continue;
            };
            canvas.set_clip(
                gutter.x as i32,
                frame.clip.y as i32,
                gutter.w as i32,
                frame.clip.h as i32,
            );
            for (line, rect) in self.buttons(scene, &frame, gutter) {
                let hovered = *hover == Hit::LinkButton { pane, line };
                draw_link_button(canvas, m, theme, rect, page.link(line).is_some(), hovered);
            }
            canvas.reset_clip();
        }
        if let Some(rect) = layout.index {
            draw_index(canvas, fonts, scene, rect, hover);
        }
        self.follow_cursor = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_backlinks(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        layout: &Layout,
        panel: Rect,
        cursor_visible: bool,
        hover: &Hit,
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let sections = self.sections(scene, layout);
        if sections.is_empty() {
            canvas.set_clip(
                panel.x as i32,
                panel.y as i32,
                panel.w as i32,
                panel.h as i32,
            );
            let pad = m.px(PADDING);
            let max = ((panel.w - 2.0 * pad) / m.advance).max(1.0) as usize;
            let lines = ["Paragraphs that link to", "this note appear here."];
            for (i, text) in lines.iter().enumerate() {
                let top = panel.y + pad + i as f32 * m.line_height;
                let text = truncate(text, max);
                draw_chars(
                    canvas,
                    &mut fonts.regular,
                    m,
                    &text,
                    panel.x + pad,
                    top,
                    theme.faint.0,
                );
            }
            canvas.reset_clip();
            return;
        }
        for (i, section) in sections.iter().enumerate() {
            let Some(page) = scene.document.page(&section.page) else {
                continue;
            };
            let r = section.rect;
            canvas.set_clip(
                panel.x as i32,
                panel.y as i32,
                panel.w as i32,
                panel.h as i32,
            );
            if *hover == Hit::Section(i) && !section.expanded {
                canvas.fill_rect(
                    r.x as i32,
                    r.y as i32,
                    r.w as i32,
                    r.h as i32,
                    theme.highlight.0,
                );
            }
            draw_section_header(
                canvas,
                fonts,
                m,
                theme,
                page,
                section,
                r.h <= section.header.h,
            );
            canvas.fill_rect(
                r.x as i32,
                (r.y + r.h) as i32 - 1,
                r.w as i32,
                1,
                theme.line.0,
            );
            canvas.reset_clip();
            if section.expanded {
                if let Some(frame) = self.frame(scene, Pane::Section) {
                    let page_layout = PageLayout::new(page, frame.columns, m);
                    let style = EditorStyle {
                        scroll: self.scroll_of(Pane::Section, page.id()),
                        cursor: scene.focus == Pane::Section && cursor_visible,
                    };
                    draw_editor(canvas, fonts, scene, page, &page_layout, &frame, &style);
                }
            } else if section.body.h > 0.0 {
                draw_context(canvas, fonts, m, theme, page, section);
            }
        }
    }

    fn clamp_backlinks_scroll(&mut self, scene: &Scene, layout: &Layout) {
        let Some(panel) = layout.backlinks else {
            self.backlinks_scroll = 0.0;
            return;
        };
        let saved = self.backlinks_scroll;
        self.backlinks_scroll = 0.0;
        let total: f32 = self.sections(scene, layout).iter().map(|s| s.rect.h).sum();
        self.backlinks_scroll = saved.clamp(0.0, (total - panel.h).max(0.0));
    }

    /// Clamps the scroll position of `page` in `pane`, first bringing the
    /// cursor into view if requested. Returns the position to draw at.
    fn update_scroll(
        &mut self,
        pane: Pane,
        page: &Page,
        layout: &PageLayout,
        frame: &Frame,
        m: &Metrics,
        focused: bool,
    ) -> f32 {
        let follow = focused && self.follow_cursor;
        let scrolls = match pane {
            Pane::Primary => &mut self.primary_scroll,
            Pane::Section => &mut self.section_scroll,
        };
        let scroll = scrolls.entry(page.id().clone()).or_default();
        if follow {
            let (top, _) = layout.cursor_position(page.cursor(), m);
            if top < *scroll {
                *scroll = top;
            } else if top + m.line_height > *scroll + frame.view {
                *scroll = top + m.line_height - frame.view;
            }
        }
        *scroll = scroll.clamp(0.0, (layout.height - frame.view).max(0.0));
        *scroll
    }
}

struct EditorStyle {
    scroll: f32,
    cursor: bool,
}

/// Draws a page as editable text: title, paragraphs, selection, cursor.
fn draw_editor(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    layout: &PageLayout,
    frame: &Frame,
    style: &EditorStyle,
) {
    let (m, theme) = (scene.metrics, scene.theme);
    let clip = frame.clip;
    canvas.set_clip(clip.x as i32, clip.y as i32, clip.w as i32, clip.h as i32);
    let origin = frame.top - style.scroll;
    let selection = page.buffer().selection();
    // The "# " appears once the page has content, so a fresh notepad shows
    // nothing but the cursor.
    let show_prefix = !page.title().is_empty() || page.buffer().line_count() > 1;

    for line in &layout.lines {
        let (top, bottom) = (origin + line.top, origin + line.bottom);
        if bottom < clip.y || top > clip.bottom() {
            continue;
        }
        let text: Vec<char> = page.buffer().line(line.line).chars().collect();
        if line.line == 0 && show_prefix {
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                TITLE_PREFIX,
                frame.x,
                top,
                theme.faint.0,
            );
        }
        let indent = Page::indent(line.line) as f32 * m.advance;
        let selected = selection.and_then(|(start, end)| {
            (start.line..=end.line).contains(&line.line).then(|| {
                let from = if line.line == start.line {
                    start.col
                } else {
                    0
                };
                // A selected line break shows as one extra column.
                let to = if line.line == end.line {
                    end.col
                } else {
                    text.len() + 1
                };
                from..to
            })
        });
        for (row, range) in line.rows.iter().enumerate() {
            let row_top = top + row as f32 * m.line_height;
            let x = frame.x + indent;
            if let Some(sel) = &selected {
                let last = row + 1 == line.rows.len();
                let row_end = if last { text.len() + 1 } else { range.end };
                let (lo, hi) = (sel.start.max(range.start), sel.end.min(row_end));
                if hi > lo {
                    let sx = x + (lo - range.start) as f32 * m.advance;
                    let sw = (hi - lo) as f32 * m.advance;
                    let h = m.line_height as i32;
                    canvas.fill_rect(
                        sx as i32,
                        row_top as i32,
                        sw.ceil() as i32,
                        h,
                        theme.selection.0,
                    );
                }
            }
            let row_text: String = text[range.clone()].iter().collect();
            let font = if line.line == 0 {
                fonts.title()
            } else {
                &mut fonts.regular
            };
            draw_chars(canvas, font, m, &row_text, x, row_top, theme.text.0);
        }
    }

    if style.cursor {
        let cursor = page.cursor();
        let (top, vcol) = layout.cursor_position(cursor, m);
        let x = frame.x + (Page::indent(cursor.line) + vcol) as f32 * m.advance;
        let width = m.px(CURSOR_WIDTH).max(1.0) as i32;
        let y = (origin + top) as i32;
        canvas.fill_rect(
            x.round() as i32,
            y,
            width,
            m.line_height as i32,
            theme.text.0,
        );
    }
    canvas.reset_clip();
}

/// A section's header: the page title, and when collapsed to just the
/// header, the linking paragraph after it.
fn draw_section_header(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    page: &Page,
    section: &SectionBox,
    header_only: bool,
) {
    let h = section.header;
    canvas.fill_rect(
        h.x as i32,
        h.y as i32,
        h.w as i32,
        h.h as i32,
        theme.surface.0,
    );
    if section.expanded {
        let bar = m.px(LINK_BAR_WIDTH).max(1.0) as i32;
        canvas.fill_rect(
            h.x as i32,
            h.y as i32,
            bar,
            section.rect.h as i32,
            theme.accent.0,
        );
    }
    let pad = m.px(SECTION_PAD);
    let max = ((h.w - 2.0 * pad) / m.advance).max(1.0) as usize;
    let top = h.y + (h.h - m.line_height) / 2.0;
    let (title, color) = if page.title().trim().is_empty() {
        ("Untitled", theme.faint.0)
    } else {
        (page.title(), theme.text.0)
    };
    let title = truncate(title, max);
    let title_len = title.chars().count();
    draw_chars(canvas, fonts.title(), m, &title, h.x + pad, top, color);
    if header_only && title_len + 3 < max {
        let snippet = format!("· {}", page.buffer().line(section.line));
        let snippet = truncate(&snippet, max - title_len - 1);
        let x = h.x + pad + (title_len + 1) as f32 * m.advance;
        draw_chars(canvas, &mut fonts.regular, m, &snippet, x, top, theme.dim.0);
    }
}

/// The linking paragraph of a collapsed section with as much of its page
/// around it as fits; the rest of the page is dimmed.
fn draw_context(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    page: &Page,
    section: &SectionBox,
) {
    let body = section.body;
    let pad = m.px(SECTION_PAD);
    let layout = PageLayout::new(page, columns(body, pad, m), m);
    let view = body.h - 2.0 * pad;
    let Some(linked) = layout.lines.get(section.line) else {
        return;
    };
    // Centre the linking paragraph; never show the title (the header does).
    let first = layout.lines.get(1).map_or(0.0, |l| l.top);
    let centred = (linked.top + linked.bottom) / 2.0 - view / 2.0;
    let offset = centred.min(layout.height - view).max(first);
    canvas.set_clip(body.x as i32, body.y as i32, body.w as i32, body.h as i32);
    let origin = body.y + pad - offset;
    for line in layout.lines.iter().skip(1) {
        let (top, bottom) = (origin + line.top, origin + line.bottom);
        if bottom < body.y || top > body.bottom() {
            continue;
        }
        let is_link = line.line == section.line;
        if is_link {
            let bar = m.px(LINK_BAR_WIDTH).max(1.0) as i32;
            canvas.fill_rect(
                body.x as i32,
                top as i32,
                bar,
                (bottom - top) as i32,
                theme.accent.0,
            );
        }
        let color = if is_link { theme.text.0 } else { theme.dim.0 };
        let text: Vec<char> = page.buffer().line(line.line).chars().collect();
        for (row, range) in line.rows.iter().enumerate() {
            let row_text: String = text[range.clone()].iter().collect();
            let row_top = top + row as f32 * m.line_height;
            draw_chars(
                canvas,
                &mut fonts.regular,
                m,
                &row_text,
                body.x + pad,
                row_top,
                color,
            );
        }
    }
    canvas.reset_clip();
}

fn draw_gutter_background(canvas: &mut Canvas, theme: &Theme, g: Rect) {
    let (x, y, w, h) = (g.x as i32, g.y as i32, g.w as i32, g.h as i32);
    canvas.fill_rect(x, y, w, h, theme.surface.0);
    canvas.fill_rect(x, y, 1, h, theme.line.0);
    canvas.fill_rect(x + w - 1, y, 1, h, theme.line.0);
}

/// A square button with a chain-link icon: filled with the accent color
/// when the paragraph already links to a page.
fn draw_link_button(
    canvas: &mut Canvas,
    m: &Metrics,
    theme: &Theme,
    r: Rect,
    linked: bool,
    hovered: bool,
) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    let (fill, ink) = match (linked, hovered) {
        (true, _) => (theme.accent.0, theme.background.0),
        (false, true) => (theme.highlight.0, theme.accent.0),
        (false, false) => (theme.background.0, theme.dim.0),
    };
    canvas.fill_rect(x, y, w, h, fill);
    if !linked {
        canvas.stroke_rect(x, y, w, h, theme.line.0);
    }
    draw_link_icon(canvas, m, r, ink);
}

/// A chain link: two interlocking rounded links at 45°, anti-aliased.
fn draw_link_icon(canvas: &mut Canvas, m: &Metrics, r: Rect, color: Rgb) {
    let size = r.w.min(r.h).round() as usize;
    let stroke = m.px(1.5).max(1.0);
    let mask = link_icon_mask(size, stroke);
    canvas.draw_mask(r.x as i32, r.y as i32, size, size, &mask, color);
}

/// Coverage of a `size`×`size` chain-link icon drawn with lines `stroke`
/// pixels wide. Each link is the outline of a stadium (a rounded bar);
/// coverage comes from the distance to the outline, so edges are smooth at
/// any size.
fn link_icon_mask(size: usize, stroke: f32) -> Vec<u8> {
    let s = size as f32;
    let radius = 0.15 * s;
    let half_length = 0.1 * s;
    let offset = 0.15 * s;
    let (sin, cos) = (-std::f32::consts::FRAC_PI_4).sin_cos();
    let mut mask = vec![0; size * size];
    for (i, coverage) in mask.iter_mut().enumerate() {
        let (px, py) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
        let (dx, dy) = (px - s / 2.0, py - s / 2.0);
        // Rotate so the links lie along the x axis.
        let (x, y) = (dx * cos - dy * sin, dx * sin + dy * cos);
        let distance = [-offset, offset]
            .iter()
            .map(|centre| {
                let along = (x - centre).abs() - half_length;
                let to_bar = along.max(0.0).hypot(y);
                (to_bar - radius).abs() - stroke / 2.0
            })
            .fold(f32::INFINITY, f32::min);
        *coverage = ((0.5 - distance).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    mask
}

fn draw_index(canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, rect: Rect, hover: &Hit) {
    let (m, theme) = (scene.metrics, scene.theme);
    let (rx, ry, rw, rh) = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
    canvas.fill_rect(rx, ry, rw, rh, theme.surface.0);
    canvas.fill_rect(rx, ry, 1, rh, theme.line.0);
    canvas.set_clip(rx, ry, rw, rh);

    let pad = m.px(INDEX_ENTRY_PAD);
    let entry_height = m.line_height + 2.0 * pad;
    let x = rect.x + m.px(PADDING);
    let max_chars = ((rect.w - 2.0 * m.px(PADDING) - 2.0 * pad) / m.advance).max(1.0) as usize;
    for (i, id) in scene.workspace.index().iter().enumerate() {
        let top = rect.y + m.px(PADDING) + i as f32 * entry_height;
        if top > rect.bottom() {
            break;
        }
        if *hover == Hit::IndexEntry(i) {
            let w = rect.w - 2.0 * m.px(PADDING) + 2.0 * pad;
            canvas.fill_rect(
                (x - pad) as i32,
                top as i32,
                w as i32,
                entry_height as i32,
                theme.highlight.0,
            );
        }
        let title = scene.document.page(id).map_or("", Page::title);
        let (label, color) = if title.trim().is_empty() {
            ("Untitled", theme.faint.0)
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
    use notegraph_core::{EditCommand, Motion};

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

    /// A document whose first page is "Root" with `paragraphs`, and a
    /// second page linked from the first paragraph, which is primary.
    fn linked_document(paragraphs: &[&str]) -> (Document, NodeId, NodeId) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let page = doc.page_mut(&root).unwrap();
        page.insert("Root");
        for p in paragraphs {
            page.apply(EditCommand::Newline, 90);
            page.insert(p);
        }
        let child = doc.follow_or_create_link(&root, 1).unwrap();
        doc.page_mut(&child).unwrap().insert("Child\nbody");
        (doc, root, child)
    }

    fn scene<'a>(
        doc: &'a Document,
        ws: &'a Workspace,
        m: &'a Metrics,
        theme: &'a Theme,
        expanded: Option<&'a NodeId>,
    ) -> Scene<'a> {
        Scene {
            document: doc,
            theme,
            workspace: ws,
            metrics: m,
            width: 1000.0,
            height: 600.0,
            expanded,
            focus: Pane::Primary,
        }
    }

    #[test]
    fn layout_has_editor_and_gutter_alone_then_backlinks_and_index() {
        let m = metrics();
        let one = Layout::new(1000.0, 500.0, 1, false, &m);
        assert_eq!(one.gutter.x + one.gutter.w, 1000.0);
        assert_eq!((one.backlinks, one.index), (None, None));

        let two = Layout::new(1000.0, 500.0, 2, false, &m);
        let backlinks = two.backlinks.unwrap();
        let index = two.index.unwrap();
        assert_eq!(two.gutter.x, two.editor.w);
        assert_eq!(backlinks.x, two.gutter.x + GUTTER_WIDTH);
        assert_eq!(index.x + index.w, 1000.0);
        assert_eq!(index.w, INDEX_WIDTH);
        assert_eq!(two.section_gutter, None);

        let expanded = Layout::new(1000.0, 500.0, 2, true, &m);
        let gutter = expanded.section_gutter.unwrap();
        assert_eq!(
            gutter.x,
            expanded.backlinks.unwrap().x + expanded.backlinks.unwrap().w
        );
        assert_eq!(expanded.index.unwrap().x, gutter.x + GUTTER_WIDTH);
    }

    #[test]
    fn page_layout_stacks_title_then_paragraphs() {
        let m = metrics();
        let (doc, root, _) = linked_document(&["short", "a paragraph long enough to wrap"]);
        let layout = PageLayout::new(doc.page(&root).unwrap(), 20, &m);
        let [title, first, second] = &layout.lines[..] else {
            unreachable!()
        };
        assert_eq!((title.top, title.bottom), (0.0, 20.0));
        assert_eq!(first.top, 20.0 + TITLE_GAP);
        assert_eq!(second.top, first.bottom + PARAGRAPH_GAP);
        assert_eq!(second.rows.len(), 2);
    }

    #[test]
    fn clicking_text_places_the_cursor() {
        let (doc, root, _) = linked_document(&["first", "second"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&root));
        let (m, theme) = (metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, None);
        let y = PADDING + 20.0 + TITLE_GAP + 5.0;
        let x = PADDING + 2.0 * 10.0;
        assert_eq!(
            Screen::default().hit(&scene, x, y),
            Hit::Text {
                pane: Pane::Primary,
                cursor: Cursor { line: 1, col: 2 }
            }
        );
    }

    #[test]
    fn gutter_buttons_sit_beside_non_empty_paragraphs() {
        let (doc, root, _) = linked_document(&["first", "", "third"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&root));
        let (m, theme) = (metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, None);
        let screen = Screen::default();
        let layout = scene.layout();
        let frame = screen.frame(&scene, Pane::Primary).unwrap();
        let buttons = screen.buttons(&scene, &frame, layout.gutter);
        let lines: Vec<usize> = buttons.iter().map(|(l, _)| *l).collect();
        assert_eq!(lines, [1, 3]);
        let (_, r) = buttons[0];
        assert_eq!(
            screen.hit(&scene, r.x + r.w / 2.0, r.y + r.h / 2.0),
            Hit::LinkButton {
                pane: Pane::Primary,
                line: 1
            }
        );
    }

    #[test]
    fn backlinks_list_paragraphs_linking_to_the_primary_page() {
        let (doc, root, child) = linked_document(&["first", "second"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&child));
        let (m, theme) = (metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, None);
        let screen = Screen::default();
        assert_eq!(screen.section(&scene, 0), Some((root.clone(), 1)));
        let panel = scene.layout().backlinks.unwrap();
        assert_eq!(
            screen.hit(&scene, panel.x + 20.0, panel.y + 30.0),
            Hit::Section(0)
        );
    }

    #[test]
    fn an_expanded_section_is_an_editor_with_its_own_gutter() {
        let (doc, root, child) = linked_document(&["first", "second"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&child));
        let (m, theme) = (metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, Some(&root));
        let screen = Screen::default();
        assert_eq!(scene.page_in(Pane::Section).map(Page::id), Some(&root));
        let frame = screen.frame(&scene, Pane::Section).unwrap();
        let hit = screen.hit(&scene, frame.x + 1.0, frame.top + 1.0);
        assert_eq!(
            hit,
            Hit::Text {
                pane: Pane::Section,
                cursor: Cursor { line: 0, col: 0 }
            }
        );
        let gutter = scene.layout().section_gutter.unwrap();
        assert_eq!(screen.buttons(&scene, &frame, gutter).len(), 2);
    }

    #[test]
    fn index_entries_are_hit_by_row() {
        let (mut doc, root, _) = linked_document(&["a"]);
        let third = doc.create_page();
        doc.page_mut(&third).unwrap().insert("Third");
        let ws = Workspace::new(&doc, &[root]);
        let (m, theme) = (metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, None);
        let index = scene.layout().index.unwrap();
        let entry = 20.0 + 2.0 * INDEX_ENTRY_PAD;
        let x = index.x + 20.0;
        let screen = Screen::default();
        assert_eq!(screen.hit(&scene, x, PADDING + 1.0), Hit::IndexEntry(0));
        assert_eq!(
            screen.hit(&scene, x, PADDING + entry + 1.0),
            Hit::IndexEntry(1)
        );
        assert_eq!(screen.hit(&scene, x, PADDING + 5.0 * entry), Hit::Nothing);
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long title", 6), "a lon…");
    }

    fn render(scene: &Scene, fonts: &mut Fonts, screen: &mut Screen) -> Vec<u32> {
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        screen.draw(
            &mut Canvas::new(&mut pixels, w, h),
            scene,
            fonts,
            true,
            &Hit::Nothing,
        );
        pixels
    }

    #[test]
    fn drawing_shows_links_backlinks_selection_and_index() {
        let (mut doc, root, child) = linked_document(&["first", "second"]);
        doc.page_mut(&child)
            .unwrap()
            .apply(EditCommand::Select(Motion::Left), 90);
        let ws = Workspace::new(&doc, std::slice::from_ref(&child));
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme, None);
        let pixels = render(&scene, &mut fonts, &mut Screen::default());
        assert!(
            pixels.contains(&theme.accent.0),
            "linked paragraph is marked"
        );
        assert!(pixels.contains(&theme.selection.0), "selection is drawn");
        assert!(
            pixels.contains(&theme.surface.0),
            "gutter, headers and index"
        );
        let _ = root;
    }

    #[test]
    fn follow_cursor_scrolls_the_focused_page() {
        let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (doc, root, _) = linked_document(&refs);
        let ws = Workspace::new(&doc, std::slice::from_ref(&root));
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme, None);
        let mut screen = Screen {
            follow_cursor: true,
            ..Screen::default()
        };
        render(&scene, &mut fonts, &mut screen);
        assert!(screen.scroll_of(Pane::Primary, &root) > 0.0);
        assert!(!screen.follow_cursor);
    }

    #[test]
    fn link_icon_is_two_rings_with_a_hollow_centre_in_each() {
        let size = 24;
        let mask = link_icon_mask(size, 1.5);
        let at = |x: usize, y: usize| mask[y * size + x];
        assert!(mask.contains(&255), "solid strokes");
        // The links lie on the diagonal from bottom left to top right; the
        // middle of each is empty.
        let offset = (0.15 * size as f32 / std::f32::consts::SQRT_2).round() as usize;
        let (cx, cy) = (size / 2, size / 2);
        assert_eq!(at(cx - offset - 1, cy + offset), 0);
        assert_eq!(at(cx + offset, cy - offset - 1), 0);
        assert_eq!(at(0, 0), 0, "corners are empty");
        assert_eq!(at(size - 1, size - 1), 0);
    }
}
