//! Screen layout, painting and hit testing. Independent of the windowing
//! library: it reads core state and draws into a [`Canvas`].
//!
//! Left to right:
//!
//! - the **editor**, showing the primary page;
//! - a **gutter** with a "link" label beside each paragraph of the editor,
//!   which creates a new page linked from it. Dotted lines between the
//!   paragraphs run into the gutter, so each label's paragraph is clear;
//! - the **backlinks** panel: one section per paragraph (in other pages)
//!   that links to the primary page, showing it with as much of its page
//!   around it as fits. A section can be expanded into an editor for its
//!   page; while it is, a second gutter holds that page's link labels;
//! - the **index** of every other page, most recently opened first.
//!
//! With a single page only the editor and its gutter are shown.

use std::collections::HashMap;

use notegraph_core::{Cursor, TextBuffer};
use notegraph_core::{
    Document, NodeId, Page, TextStyle, Theme, Workspace, TITLE_PREFIX, WRAP_COLUMNS,
};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Inset, LineSpec, LineStyle, TextArea, TextLayout};
use crate::fonts;
use crate::link::{draw_link, link_rect, LinkFont};
use crate::text::{Bitmap, FontError, FontFace};

/// Text size in logical pixels for tests.
#[cfg(test)]
pub const FONT_SIZE: f32 = 16.0;

/// The text of the link beside each paragraph.
pub const LINK_LABEL: &str = "link";

// Spacing in logical pixels; multiplied by the display scale.
pub(crate) const PADDING: f32 = 16.0;
const SECTION_PAD: f32 = 8.0;
const PARAGRAPH_GAP: f32 = 9.0;
const TITLE_GAP: f32 = 10.0;
/// Space on each side of a gutter's link labels.
const GUTTER_PAD: f32 = 8.0;
const INDEX_WIDTH: f32 = 240.0;
const INDEX_ENTRY_PAD: f32 = 4.0;
const LINK_BAR_WIDTH: f32 = 3.0;
/// Distance between the dots of a paragraph separator.
const DOT_SPACING: f32 = 4.0;
/// Text rows a backlink section shows at least, before the panel scrolls.
const MIN_SECTION_ROWS: f32 = 3.0;
/// Narrowest wrap width, for very small windows.
const MIN_COLUMNS: usize = 8;

/// The fonts the app draws with: a regular face for text, a bold face for
/// titles (if installed) and the link face.
pub struct Fonts {
    /// The family the text faces belong to.
    pub family: String,
    pub regular: FontFace,
    pub bold: Option<FontFace>,
    pub link: LinkFont,
}

impl Fonts {
    /// Loads `family` (the system's monospace font if empty) at `px`, with
    /// italic links in the same family.
    pub fn load(family: &str, px: f32) -> Result<Self, FontError> {
        let files = fonts::locate(family).ok_or_else(|| FontError::NotFound(family.into()))?;
        let regular = FontFace::load(&files.regular, px, files.options)?;
        let bold = files
            .bold
            .and_then(|file| FontFace::load(&file, px, files.options).ok());
        let italic = TextStyle {
            italic: true,
            ..TextStyle::default()
        };
        let link = LinkFont::load(&files.family, px, italic)?;
        Ok(Self {
            family: files.family,
            regular,
            bold,
            link,
        })
    }

    /// Sets the text size and the link size.
    pub fn set_size(&mut self, px: f32, link_px: f32) {
        self.regular.set_size(px);
        if let Some(bold) = &mut self.bold {
            bold.set_size(px);
        }
        self.link.set_size(link_px);
    }

    pub fn title(&mut self) -> &mut FontFace {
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
    link_ascent: f32,
    link_line_height: f32,
    /// Width of [`LINK_LABEL`] in the link font.
    link_label: f32,
}

impl Metrics {
    pub fn new(fonts: &mut Fonts, scale: f32) -> Self {
        let font = &mut fonts.regular;
        Self {
            scale,
            advance: font.glyph('M').advance.max(1.0),
            line_height: font.line_height().round().max(1.0),
            ascent: font.ascent().round(),
            link_ascent: fonts.link.ascent(),
            link_line_height: fonts.link.line_height(),
            link_label: fonts.link.width(LINK_LABEL),
        }
    }

    pub fn line_height(&self) -> f32 {
        self.line_height
    }

    /// Width of one monospace column.
    pub fn advance(&self) -> f32 {
        self.advance
    }

    /// Distance from the top of a text row to its baseline.
    pub fn ascent(&self) -> f32 {
        self.ascent
    }

    pub fn link_ascent(&self) -> f32 {
        self.link_ascent
    }

    pub fn link_line_height(&self) -> f32 {
        self.link_line_height
    }

    /// Width of a link gutter: the label and some space around it.
    pub fn gutter_width(&self) -> f32 {
        (self.link_label + 2.0 * self.px(GUTTER_PAD)).round()
    }

    /// Logical pixels to whole physical pixels.
    pub fn px(&self, logical: f32) -> f32 {
        (logical * self.scale).round()
    }
}

/// Round numbers for layout tests: 10×20 pixel cells, a 40 pixel label.
#[cfg(test)]
pub fn test_metrics() -> Metrics {
    Metrics {
        scale: 1.0,
        advance: 10.0,
        line_height: 20.0,
        ascent: 15.0,
        link_ascent: 15.0,
        link_line_height: 20.0,
        link_label: 40.0,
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

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn fill(&self, canvas: &mut Canvas, color: Rgb) {
        let (x, y, w, h) = (self.x as i32, self.y as i32, self.w as i32, self.h as i32);
        canvas.fill_rect(x, y, w, h, color);
    }

    pub fn clip(&self, canvas: &mut Canvas) {
        let (x, y, w, h) = (self.x as i32, self.y as i32, self.w as i32, self.h as i32);
        canvas.set_clip(x, y, w, h);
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
        let gutter_w = m.gutter_width();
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
        let backlinks = column(gutter.right(), backlinks_w);
        let mut x = backlinks.right();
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
fn columns(rect: Rect, pad: f32, m: &Metrics) -> usize {
    let usable = rect.w - 2.0 * pad;
    let fit = (usable / m.advance).floor().max(0.0) as usize;
    fit.clamp(MIN_COLUMNS, WRAP_COLUMNS)
}

/// A page laid out for editing: the title after room for its `# `, then
/// the paragraphs with gaps between them.
pub fn page_layout(page: &Page, columns: usize, m: &Metrics) -> TextLayout {
    TextLayout::new(page.buffer(), columns, m, |line| LineSpec {
        inset: Inset {
            at: 0,
            columns: Page::indent(line),
        },
        gap: m.px(if line == 0 { TITLE_GAP } else { PARAGRAPH_GAP }),
    })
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
    /// The link label beside paragraph `line` of the page in `pane`.
    LinkLabel {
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

    fn gutter_of(&self, pane: Pane, layout: &Layout) -> Option<Rect> {
        match pane {
            Pane::Primary => Some(layout.gutter),
            Pane::Section => layout.section_gutter,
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

/// A link label beside a paragraph.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Label {
    line: usize,
    x: f32,
    row_top: f32,
    hit: Rect,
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
    fn scrolls(&mut self, pane: Pane) -> &mut HashMap<NodeId, f32> {
        match pane {
            Pane::Primary => &mut self.primary_scroll,
            Pane::Section => &mut self.section_scroll,
        }
    }

    fn scroll_of(&self, pane: Pane, page: &NodeId) -> f32 {
        let scrolls = match pane {
            Pane::Primary => &self.primary_scroll,
            Pane::Section => &self.section_scroll,
        };
        scrolls.get(page).copied().unwrap_or(0.0)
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

    /// The editor in `pane`: its frame, page and laid-out text.
    fn editor<'s>(&self, scene: &'s Scene, pane: Pane) -> Option<(Frame, &'s Page, TextLayout)> {
        let frame = self.frame(scene, pane)?;
        let page = scene.page_in(pane)?;
        let layout = page_layout(page, frame.columns, scene.metrics);
        Some((frame, page, layout))
    }

    fn area<'l>(&self, frame: &Frame, page: &Page, layout: &'l TextLayout) -> TextArea<'l> {
        TextArea {
            layout,
            x: frame.x,
            origin: frame.top - self.scroll_of(frame.pane, page.id()),
            clip: frame.clip,
        }
    }

    /// The link labels in the gutter of `pane`, one per non-empty
    /// paragraph, level with its first row.
    fn labels(&self, scene: &Scene, pane: Pane) -> Vec<Label> {
        let m = scene.metrics;
        let Some(gutter) = scene.gutter_of(pane, &scene.layout()) else {
            return Vec::new();
        };
        let Some((frame, page, layout)) = self.editor(scene, pane) else {
            return Vec::new();
        };
        let area = self.area(&frame, page, &layout);
        let x = (gutter.x + (gutter.w - m.link_label) / 2.0).round();
        area.visible()
            .skip_while(|line| line.line == 0)
            .filter(|line| !page.buffer().line(line.line).trim().is_empty())
            .map(|line| {
                let row_top = area.row_top(line, 0, m);
                Label {
                    line: line.line,
                    x,
                    row_top,
                    hit: link_rect(m, m.link_label, x, row_top),
                }
            })
            .filter(|label| {
                label.row_top + m.line_height > frame.clip.y && label.row_top < frame.clip.bottom()
            })
            .collect()
    }

    /// The cursor position for (`x`, `y`) in the editor in `pane`, clamped
    /// to its text (for clicks and drags).
    pub fn text_at(&self, scene: &Scene, pane: Pane, x: f32, y: f32) -> Option<Cursor> {
        let (frame, page, layout) = self.editor(scene, pane)?;
        Some(
            self.area(&frame, page, &layout)
                .cursor_at(x, y, scene.metrics),
        )
    }

    /// What is under (`x`, `y`).
    pub fn hit(&self, scene: &Scene, x: f32, y: f32) -> Hit {
        let layout = scene.layout();
        for pane in [Pane::Primary, Pane::Section] {
            let Some(gutter) = scene.gutter_of(pane, &layout) else {
                continue;
            };
            if gutter.contains(x, y) {
                let label = self
                    .labels(scene, pane)
                    .into_iter()
                    .find(|l| l.hit.contains(x, y));
                return label.map_or(Hit::Nothing, |l| Hit::LinkLabel { pane, line: l.line });
            }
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
                let scroll = self.scrolls(pane).entry(page.id().clone()).or_default();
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
        let theme = scene.theme;
        canvas.clear(theme.background.0);
        let layout = scene.layout();
        self.clamp_backlinks_scroll(scene, &layout);
        for pane in [Pane::Primary, Pane::Section] {
            self.update_scroll(scene, pane);
        }
        if let Some((frame, page, text)) = self.editor(scene, Pane::Primary) {
            let area = self.area(&frame, page, &text);
            let cursor = scene.focus == Pane::Primary && cursor_visible;
            draw_page(canvas, fonts, scene, page, &area, cursor);
        }
        if let Some(panel) = layout.backlinks {
            self.draw_backlinks(canvas, fonts, scene, &layout, panel, cursor_visible, hover);
        }
        for pane in [Pane::Primary, Pane::Section] {
            let Some(gutter) = scene.gutter_of(pane, &layout) else {
                continue;
            };
            draw_gutter_background(canvas, theme, gutter);
            self.draw_separators(canvas, scene, pane, gutter);
            let Some(frame) = self.frame(scene, pane) else {
                continue;
            };
            Rect {
                y: frame.clip.y,
                h: frame.clip.h,
                ..gutter
            }
            .clip(canvas);
            for label in self.labels(scene, pane) {
                let hovered = *hover
                    == Hit::LinkLabel {
                        pane,
                        line: label.line,
                    };
                let color = theme.accent.0;
                let (x, top) = (label.x, label.row_top);
                draw_link(
                    canvas,
                    &mut fonts.link,
                    scene.metrics,
                    LINK_LABEL,
                    x,
                    top,
                    color,
                    hovered,
                );
            }
            canvas.reset_clip();
        }
        if let Some(rect) = layout.index {
            draw_index(canvas, fonts, scene, rect, hover);
        }
        self.follow_cursor = false;
    }

    /// Dotted lines between the paragraphs of the editor in `pane`, from
    /// the text's left edge to the far side of its gutter.
    fn draw_separators(&self, canvas: &mut Canvas, scene: &Scene, pane: Pane, gutter: Rect) {
        let Some((frame, page, text)) = self.editor(scene, pane) else {
            return;
        };
        let m = scene.metrics;
        let area = self.area(&frame, page, &text);
        Rect {
            x: frame.clip.x,
            w: gutter.right() - frame.clip.x,
            ..frame.clip
        }
        .clip(canvas);
        let gap = m.px(PARAGRAPH_GAP);
        let step = m.px(DOT_SPACING).max(2.0) as usize;
        let dot = m.px(1.0).max(1.0) as i32;
        let paragraphs = text.lines.iter().skip(1);
        for line in paragraphs.take(text.lines.len().saturating_sub(2)) {
            let y = (area.origin + line.bottom + gap / 2.0).floor() as i32;
            for x in (frame.x as i32..gutter.right() as i32).step_by(step) {
                canvas.fill_rect(x, y, dot, dot, scene.theme.dim.0);
            }
        }
        canvas.reset_clip();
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
            panel.clip(canvas);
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
                    theme.dim.0,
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
            panel.clip(canvas);
            if *hover == Hit::Section(i) && !section.expanded {
                r.fill(canvas, theme.highlight.0);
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
                r.bottom() as i32 - 1,
                r.w as i32,
                1,
                theme.line.0,
            );
            canvas.reset_clip();
            if section.expanded {
                if let Some((frame, page, text)) = self.editor(scene, Pane::Section) {
                    let area = self.area(&frame, page, &text);
                    let cursor = scene.focus == Pane::Section && cursor_visible;
                    draw_page(canvas, fonts, scene, page, &area, cursor);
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

    /// Clamps the scroll position of the page in `pane`, first bringing
    /// the cursor into view if it has focus and that was requested.
    fn update_scroll(&mut self, scene: &Scene, pane: Pane) {
        let Some((frame, page, text)) = self.editor(scene, pane) else {
            return;
        };
        let follow = scene.focus == pane && self.follow_cursor;
        let m = scene.metrics;
        let scroll = self.scrolls(pane).entry(page.id().clone()).or_default();
        if follow {
            *scroll = text.follow(*scroll, page.cursor(), frame.view, m);
        }
        *scroll = text.clamp_scroll(*scroll, frame.view);
    }
}

/// Draws a page as editable text: title (after a dim `# `), paragraphs,
/// selection and cursor.
fn draw_page(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    area: &TextArea,
    cursor: bool,
) {
    let (m, theme) = (scene.metrics, scene.theme);
    // The "# " appears once the page has content, so a fresh notepad shows
    // nothing but the cursor.
    let show_prefix = !page.title().is_empty() || page.buffer().line_count() > 1;
    if show_prefix {
        let title = &area.layout.lines[0];
        area.clip.clip(canvas);
        let top = area.row_top(title, 0, m);
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            TITLE_PREFIX,
            area.x,
            top,
            theme.dim.0,
        );
        canvas.reset_clip();
    }
    let buffer = page.buffer();
    area.draw_text(canvas, fonts, m, buffer, theme.selection.0, |line| {
        LineStyle {
            bold: line == 0,
            ..LineStyle::plain(theme.text.0)
        }
    });
    if cursor {
        area.draw_cursor(canvas, m, buffer, theme.text.0);
    }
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
    h.fill(canvas, theme.surface.0);
    if section.expanded {
        let bar = m.px(LINK_BAR_WIDTH).max(1.0);
        Rect {
            w: bar,
            h: section.rect.h,
            ..h
        }
        .fill(canvas, theme.accent.0);
    }
    let pad = m.px(SECTION_PAD);
    let max = ((h.w - 2.0 * pad) / m.advance).max(1.0) as usize;
    let top = h.y + (h.h - m.line_height) / 2.0;
    let (title, color) = if page.title().trim().is_empty() {
        ("Untitled", theme.dim.0)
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
    let text = page_layout(page, columns(body, pad, m), m);
    let view = body.h - 2.0 * pad;
    let Some(linked) = text.lines.get(section.line) else {
        return;
    };
    // Centre the linking paragraph; never show the title (the header does).
    let first = text.lines.get(1).map_or(0.0, |l| l.top);
    let centred = (linked.top + linked.bottom) / 2.0 - view / 2.0;
    let offset = centred.min(text.height - view).max(first);
    let area = TextArea {
        layout: &text,
        x: body.x + pad,
        origin: body.y + pad - offset,
        clip: body,
    };
    body.clip(canvas);
    let bar = m.px(LINK_BAR_WIDTH).max(1.0);
    Rect {
        x: body.x,
        y: area.origin + linked.top,
        w: bar,
        h: linked.bottom - linked.top,
    }
    .fill(canvas, theme.accent.0);
    canvas.reset_clip();
    // Context drawn without selection: it is not being edited.
    let unselected = TextBuffer::from_lines(page.buffer().lines().to_vec());
    area.draw_text(canvas, fonts, m, &unselected, theme.selection.0, |line| {
        let color = match line {
            0 => {
                return LineStyle {
                    bold: false,
                    spans: Vec::new(),
                }
            }
            l if l == section.line => theme.text.0,
            _ => theme.dim.0,
        };
        LineStyle::plain(color)
    });
}

fn draw_gutter_background(canvas: &mut Canvas, theme: &Theme, g: Rect) {
    g.fill(canvas, theme.surface.0);
    let (x, y, w, h) = (g.x as i32, g.y as i32, g.w as i32, g.h as i32);
    canvas.fill_rect(x, y, 1, h, theme.line.0);
    canvas.fill_rect(x + w - 1, y, 1, h, theme.line.0);
}

fn draw_index(canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, rect: Rect, hover: &Hit) {
    let (m, theme) = (scene.metrics, scene.theme);
    rect.fill(canvas, theme.surface.0);
    canvas.fill_rect(rect.x as i32, rect.y as i32, 1, rect.h as i32, theme.line.0);
    rect.clip(canvas);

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
            Rect {
                x: x - pad,
                y: top,
                w,
                h: entry_height,
            }
            .fill(canvas, theme.highlight.0);
        }
        let title = scene.document.page(id).map_or("", Page::title);
        let (label, color) = if title.trim().is_empty() {
            ("Untitled", theme.dim.0)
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

/// Draws a glyph with its pen position at `pen` on `baseline`.
pub(crate) fn draw_glyph(
    canvas: &mut Canvas,
    bitmap: &Bitmap,
    pen: i32,
    baseline: i32,
    color: Rgb,
) {
    let (x, y) = (pen + bitmap.left, baseline + bitmap.top);
    let (w, h, mask) = (bitmap.width, bitmap.height, &bitmap.coverage);
    if bitmap.subpixel {
        canvas.draw_subpixel_mask(x, y, w, h, mask, color);
    } else {
        canvas.draw_mask(x, y, w, h, mask, color);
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
            draw_glyph(canvas, bitmap, pen, baseline, color);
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

    /// A document whose first page is "Root" with `paragraphs`, and a
    /// second page linked from the first paragraph.
    fn linked_document(paragraphs: &[&str]) -> (Document, NodeId, NodeId) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let page = doc.page_mut(&root).unwrap();
        page.insert("Root");
        for p in paragraphs {
            page.apply(EditCommand::Newline, 90);
            page.insert(p);
        }
        let child = doc.create_link(&root, 1).unwrap();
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
        let m = test_metrics();
        let gutter_w = 40.0 + 2.0 * GUTTER_PAD;
        let one = Layout::new(1000.0, 500.0, 1, false, &m);
        assert_eq!(one.gutter.right(), 1000.0);
        assert_eq!(one.gutter.w, gutter_w);
        assert_eq!((one.backlinks, one.index), (None, None));

        let two = Layout::new(1000.0, 500.0, 2, false, &m);
        let backlinks = two.backlinks.unwrap();
        let index = two.index.unwrap();
        assert_eq!(two.gutter.x, two.editor.w);
        assert_eq!(backlinks.x, two.gutter.right());
        assert_eq!(index.right(), 1000.0);
        assert_eq!(index.w, INDEX_WIDTH);
        assert_eq!(two.section_gutter, None);

        let expanded = Layout::new(1000.0, 500.0, 2, true, &m);
        let gutter = expanded.section_gutter.unwrap();
        assert_eq!(gutter.x, expanded.backlinks.unwrap().right());
        assert_eq!(expanded.index.unwrap().x, gutter.right());
    }

    #[test]
    fn page_layout_stacks_title_then_paragraphs() {
        let m = test_metrics();
        let (doc, root, _) = linked_document(&["short", "a paragraph long enough to wrap"]);
        let layout = page_layout(doc.page(&root).unwrap(), 20, &m);
        let [title, first, second] = &layout.lines[..] else {
            unreachable!()
        };
        assert_eq!((title.top, title.bottom), (0.0, 20.0));
        assert_eq!(title.inset.columns, 2, "room for the # ");
        assert_eq!(first.top, 20.0 + TITLE_GAP);
        assert_eq!(second.top, first.bottom + PARAGRAPH_GAP);
        assert_eq!(second.rows.len(), 2);
    }

    #[test]
    fn clicking_text_places_the_cursor() {
        let (doc, root, _) = linked_document(&["first", "second"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&root));
        let (m, theme) = (test_metrics(), Theme::default());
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
    fn link_labels_sit_beside_non_empty_paragraphs() {
        let (doc, root, _) = linked_document(&["first", "", "third"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&root));
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme, None);
        let screen = Screen::default();
        let labels = screen.labels(&scene, Pane::Primary);
        let lines: Vec<usize> = labels.iter().map(|l| l.line).collect();
        assert_eq!(lines, [1, 3]);
        let first_row = PADDING + 20.0 + TITLE_GAP;
        assert_eq!(labels[0].row_top, first_row, "level with its paragraph");
        let gutter = scene.layout().gutter;
        assert!(gutter.contains(labels[0].x, first_row));
        let (x, y) = (labels[0].x + 20.0, first_row + 10.0);
        assert_eq!(
            screen.hit(&scene, x, y),
            Hit::LinkLabel {
                pane: Pane::Primary,
                line: 1
            }
        );
        assert_eq!(screen.hit(&scene, x, first_row + 200.0), Hit::Nothing);
    }

    #[test]
    fn backlinks_list_paragraphs_linking_to_the_primary_page() {
        let (doc, root, child) = linked_document(&["first", "second"]);
        let ws = Workspace::new(&doc, std::slice::from_ref(&child));
        let (m, theme) = (test_metrics(), Theme::default());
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
        let (m, theme) = (test_metrics(), Theme::default());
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
        assert!(scene.layout().section_gutter.is_some());
        assert_eq!(screen.labels(&scene, Pane::Section).len(), 2);
    }

    #[test]
    fn index_entries_are_hit_by_row() {
        let (mut doc, root, _) = linked_document(&["a"]);
        let third = doc.create_page();
        doc.page_mut(&third).unwrap().insert("Third");
        let ws = Workspace::new(&doc, &[root]);
        let (m, theme) = (test_metrics(), Theme::default());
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
    fn drawing_shows_labels_separators_backlinks_selection_and_index() {
        let (mut doc, _, child) = linked_document(&["first", "second"]);
        let page = doc.page_mut(&child).unwrap();
        page.insert("\nmore");
        page.apply(EditCommand::Select(Motion::Left), 90);
        let ws = Workspace::new(&doc, std::slice::from_ref(&child));
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme, None);
        let pixels = render(&scene, &mut fonts, &mut Screen::default());
        assert!(pixels.contains(&theme.accent.0), "link bar and labels");
        assert!(pixels.contains(&theme.selection.0), "selection is drawn");
        assert!(
            pixels.contains(&theme.surface.0),
            "gutter, headers and index"
        );
        // The separator between the child's two paragraphs crosses the
        // gutter, which is otherwise surface colored.
        let gutter = scene.layout().gutter;
        let mid = (gutter.x + gutter.w / 2.0) as usize;
        let column = (0..600).map(|y| pixels[y * 1000 + mid]);
        assert!(column.clone().any(|c| c == theme.dim.0), "separator dots");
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
}
