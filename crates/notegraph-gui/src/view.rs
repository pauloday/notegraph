//! Screen layout, painting and hit testing. Independent of the windowing
//! library: it reads core state and draws into a [`Canvas`].
//!
//! Left to right:
//!
//! - the **main panel**, an editor for the primary note, with its
//!   scrollbar on the left. It scrolls until its text is gone, so a note
//!   can be read from the top of the window;
//! - the **gutter**. Hovering it beside a main paragraph highlights that
//!   paragraph; clicking makes a new note linked to it. Beside each
//!   section of the right panel it holds the link's label in a small text
//!   box joined to the section;
//! - the **right panel**, with its own scrollbar on the left: one section
//!   per note connected to the current paragraph or to the whole note,
//!   centred on the paragraph at the other end. A section can be expanded
//!   into an editor; while one is, clicking a main paragraph links it to
//!   the section's current paragraph, or unlinks it if they are linked
//!   (such paragraphs have a red background). When adding a link, the
//!   right panel shows the chosen note whole, to pick its paragraph.
//!
//! With a single note there is no right panel.

use std::collections::HashMap;

use notegraph_core::{wrap::wrap, Connection, Cursor, LinkId, TextBuffer};
use notegraph_core::{
    Document, NodeId, Page, TextStyle, Theme, Workspace, TITLE_PREFIX, WRAP_COLUMNS,
};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Inset, LineSpec, LineStyle, TextArea, TextLayout};
use crate::fonts;
use crate::link::{draw_link, LinkFont};
use crate::text::{Bitmap, FontError, FontFace};

/// Text size in logical pixels for tests.
#[cfg(test)]
pub const FONT_SIZE: f32 = 16.0;

// Spacing in logical pixels; multiplied by the display scale.
pub(crate) const PADDING: f32 = 16.0;
const SECTION_PAD: f32 = 8.0;
const PARAGRAPH_GAP: f32 = 9.0;
const TITLE_GAP: f32 = 10.0;
/// Space on the left of the gutter's label boxes.
const GUTTER_PAD: f32 = 6.0;
/// Space between a label box's frame and its text.
const LABEL_PAD: f32 = 4.0;
/// Width of the thick side of a label box, which joins it to its section.
const LABEL_GAP: f32 = 3.0;
const SCROLLBAR: f32 = 14.0;
const MIN_THUMB: f32 = 28.0;
const LINK_BAR_WIDTH: f32 = 3.0;
/// Columns of an empty label box, and the most before its text wraps.
pub const LABEL_MIN_COLUMNS: usize = 4;
pub const LABEL_MAX_COLUMNS: usize = 30;
/// Text rows an expanded section shows at least, before the panel scrolls.
const MIN_EXPANDED_ROWS: f32 = 6.0;
/// Narrowest wrap width, for very small windows.
const MIN_COLUMNS: usize = 8;
/// How strongly the important color tints a paragraph a click would
/// unlink, out of 256.
const UNLINK_TINT: u32 = 48;
/// What the banner above the main panel says while a linked note is edited.
const BANNER: &str = "Editing linked note, Esc to exit";

/// The fonts the app draws with: a regular face for text, a bold face for
/// titles (if installed), an italic face for hints and the link face.
pub struct Fonts {
    /// The family the text faces belong to.
    pub family: String,
    pub regular: FontFace,
    pub bold: Option<FontFace>,
    pub italic: LinkFont,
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
            italic: LinkFont::load(&files.family, px, italic)?,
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
        self.italic.set_size(px);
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

    /// Logical pixels to whole physical pixels.
    pub fn px(&self, logical: f32) -> f32 {
        (logical * self.scale).round()
    }
}

/// Round numbers for layout tests: 10×20 pixel cells.
#[cfg(test)]
pub fn test_metrics() -> Metrics {
    Metrics {
        scale: 1.0,
        advance: 10.0,
        line_height: 20.0,
        ascent: 15.0,
        link_ascent: 15.0,
        link_line_height: 20.0,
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

    /// The part of `self` inside `other`.
    fn intersect(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Rect {
            x,
            y,
            w: (self.right().min(other.right()) - x).max(0.0),
            h: (self.bottom().min(other.bottom()) - y).max(0.0),
        }
    }
}

/// `a` mixed with `b`: `amount` out of 256 parts `a`.
fn mix(a: Rgb, b: Rgb, amount: u32) -> Rgb {
    let channel = |shift: u32| {
        let (x, y) = ((a >> shift) & 0xff, (b >> shift) & 0xff);
        ((x * amount + y * (256 - amount)) / 256) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The two panels that scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Main,
    Right,
}

/// Where each part sits in the window, left to right: the main panel and
/// its scrollbar, the gutter, then the right panel and its scrollbar.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The bar above the main panel while a linked note is edited.
    pub banner: Option<Rect>,
    pub main: Rect,
    pub main_bar: Rect,
    pub gutter: Rect,
    pub right: Option<Rect>,
    pub right_bar: Option<Rect>,
}

impl Layout {
    /// The layout for a window `width`×`height`, with a right panel or not,
    /// a gutter wide enough for label boxes `label_columns` wide, and a
    /// banner `banner` high above the main panel (0 for none).
    pub fn new(
        width: f32,
        height: f32,
        right: bool,
        label_columns: usize,
        banner: f32,
        m: &Metrics,
    ) -> Self {
        let bar_w = m.px(SCROLLBAR);
        let gutter_w = (m.px(GUTTER_PAD) + label_width(label_columns, m) + label_tie(m)).round();
        let column = |x: f32, w: f32| Rect {
            x,
            y: 0.0,
            w: w.max(0.0),
            h: height,
        };
        // The main panel and its bar sit below the banner.
        let below = |r: Rect| Rect {
            y: banner,
            h: (height - banner).max(0.0),
            ..r
        };
        let main_w = if right {
            ((width - 2.0 * bar_w - gutter_w).max(0.0) / 2.0).floor()
        } else {
            (width - bar_w - gutter_w).max(0.0)
        };
        let main = below(column(0.0, main_w));
        let main_bar = below(column(main.right(), bar_w));
        let banner = (banner > 0.0).then_some(Rect {
            h: banner,
            ..column(0.0, main_bar.right())
        });
        let gutter = column(main_bar.right(), gutter_w);
        let (right, right_bar) = if right {
            let bar = column((width - bar_w).max(gutter.right()), bar_w);
            (
                Some(column(gutter.right(), bar.x - gutter.right())),
                Some(bar),
            )
        } else {
            (None, None)
        };
        Self {
            banner,
            main,
            main_bar,
            gutter,
            right,
            right_bar,
        }
    }

    pub fn bar(&self, panel: Panel) -> Option<Rect> {
        match panel {
            Panel::Main => Some(self.main_bar),
            Panel::Right => self.right_bar,
        }
    }
}

/// Width of a label box `columns` wide, frame included.
fn label_width(columns: usize, m: &Metrics) -> f32 {
    columns as f32 * m.advance + 2.0 * m.px(LABEL_PAD)
}

/// Room in the gutter right of a label box: a gap, then the accent bar
/// that ties the label to its section.
fn label_tie(m: &Metrics) -> f32 {
    m.px(LABEL_GAP) + link_bar(m)
}

/// Thickness of the accent bar marking a linked paragraph.
fn link_bar(m: &Metrics) -> f32 {
    m.px(LINK_BAR_WIDTH).max(1.0).round()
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

/// A link label laid out in a box: at least [`LABEL_MIN_COLUMNS`] wide,
/// wrapping after [`LABEL_MAX_COLUMNS`].
fn label_layout(buffer: &TextBuffer, m: &Metrics) -> (TextLayout, usize) {
    let layout = TextLayout::new(buffer, LABEL_MAX_COLUMNS, m, |_| LineSpec::default());
    let longest = wrap(buffer.line(0), LABEL_MAX_COLUMNS)
        .iter()
        .map(|row| row.len())
        .max()
        .unwrap_or(0);
    // One column more than the text, so the cursor fits after it.
    let columns = (longest + 1).clamp(LABEL_MIN_COLUMNS, LABEL_MAX_COLUMNS);
    (layout, columns)
}

/// The two places a page can be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The main panel, showing the primary page.
    Primary,
    /// The expanded section of the right panel.
    Section,
}

/// What has keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Pane(Pane),
    /// The label box of a link.
    Label(LinkId),
}

/// Part of a scrollbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPart {
    Thumb,
    /// The track above the thumb.
    Before,
    /// The track below the thumb.
    After,
}

/// What lies under a point.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// A text position in an editor.
    Text {
        pane: Pane,
        cursor: Cursor,
    },
    /// The gutter beside paragraph `line` of the main panel: a click makes
    /// a new note linked to it.
    Band(usize),
    /// Paragraph `line` of the main panel while a section is expanded: a
    /// click links or unlinks it.
    MainParagraph(usize),
    /// Section `index` of the right panel, outside its editor if it is
    /// expanded.
    Section(usize),
    /// Paragraph `line` of the note shown for picking a link end.
    Pick(usize),
    /// A text position in a link's label box.
    Label {
        link: LinkId,
        cursor: Cursor,
    },
    Scrollbar(Panel, BarPart),
    Nothing,
}

/// The expanded section: its note, and the link it was opened from. The
/// link may since be gone: the note stays open until Esc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    pub page: NodeId,
    pub link: Option<LinkId>,
}

/// What a section of the right panel shows: paragraph `line` of `page`,
/// and the link to it (none for an expanded note whose links were all
/// removed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub link: Option<LinkId>,
    pub page: NodeId,
    pub line: usize,
}

/// The label being edited, which is drawn instead of the stored one.
#[derive(Debug, Clone, Copy)]
pub struct LabelEdit<'a> {
    pub link: LinkId,
    pub buffer: &'a TextBuffer,
}

/// The state needed to lay out a window.
pub struct Scene<'a> {
    pub document: &'a Document,
    pub theme: &'a Theme,
    pub workspace: &'a Workspace,
    pub metrics: &'a Metrics,
    pub width: f32,
    pub height: f32,
    /// The expanded section, if any.
    pub expanded: Option<&'a Expanded>,
    pub focus: Focus,
    /// The note shown whole in the right panel, to pick a paragraph to
    /// link to.
    pub picking: Option<&'a NodeId>,
    /// A main paragraph to highlight: where the menu was opened, or the
    /// paragraph a link is being added to.
    pub highlight: Option<usize>,
    pub label_edit: Option<LabelEdit<'a>>,
    /// Dim the main note's paragraphs other than the cursor's.
    pub dim_others: bool,
}

impl Scene<'_> {
    pub fn primary(&self) -> Option<&Page> {
        self.workspace
            .primary()
            .and_then(|id| self.document.page(id))
    }

    /// The main paragraph the right panel is about: the cursor's line.
    pub fn current_line(&self) -> usize {
        self.primary().map_or(0, |p| p.cursor().line)
    }

    /// What the current paragraph is connected to, one section each.
    pub fn connections(&self) -> Vec<Connection> {
        match self.primary() {
            Some(page) => self.document.connections(page.id(), page.cursor().line),
            None => Vec::new(),
        }
    }

    /// What the right panel's sections show: the connections, then the
    /// expanded note if it is no longer one of them.
    pub fn shown(&self) -> Vec<Shown> {
        let mut shown: Vec<Shown> = self
            .connections()
            .into_iter()
            .map(|c| Shown {
                link: Some(c.link),
                page: c.page,
                line: c.line,
            })
            .collect();
        if let Some(expanded) = self.expanded {
            let listed = shown.iter().any(|s| s.page == expanded.page);
            if let Some(page) = self.document.page(&expanded.page).filter(|_| !listed) {
                shown.push(Shown {
                    link: None,
                    page: expanded.page.clone(),
                    line: page.cursor().line,
                });
            }
        }
        shown
    }

    fn has_right_panel(&self) -> bool {
        self.document.pages().len() > 1
    }

    /// The text of `link`'s label, as being edited if it is.
    fn label_buffer(&self, link: LinkId) -> TextBuffer {
        match self.label_edit {
            Some(edit) if edit.link == link => edit.buffer.clone(),
            _ => TextBuffer::from_text(self.document.link(link).map_or("", |l| &l.label)),
        }
    }

    fn layout(&self) -> Layout {
        let widest = if self.picking.is_some() {
            LABEL_MIN_COLUMNS
        } else {
            self.shown()
                .iter()
                .filter_map(|s| s.link)
                .map(|link| label_layout(&self.label_buffer(link), self.metrics).1)
                .max()
                .unwrap_or(LABEL_MIN_COLUMNS)
        };
        let banner = if self.editing_linked_note() {
            Screen::header_height(self.metrics)
        } else {
            0.0
        };
        Layout::new(
            self.width,
            self.height,
            self.has_right_panel(),
            widest,
            banner,
            self.metrics,
        )
    }

    /// Whether a section is expanded for editing (and not replaced by a
    /// note being picked from).
    fn editing_linked_note(&self) -> bool {
        self.expanded.is_some() && self.picking.is_none()
    }

    /// Position of the expanded section among the sections: the one for
    /// its link, else the first showing its note.
    fn expanded_section(&self) -> Option<usize> {
        let expanded = self.expanded?;
        let shown = self.shown();
        let by_link = expanded
            .link
            .and_then(|link| shown.iter().position(|s| s.link == Some(link)));
        by_link.or_else(|| shown.iter().position(|s| s.page == expanded.page))
    }

    /// The page shown in `pane`.
    pub fn page_in(&self, pane: Pane) -> Option<&Page> {
        match pane {
            Pane::Primary => self.primary(),
            Pane::Section => {
                let index = self.expanded_section()?;
                let shown = self.shown().into_iter().nth(index)?;
                self.document.page(&shown.page)
            }
        }
    }

    /// The main lines linked to the expanded section's current paragraph:
    /// clicking one unlinks it.
    pub fn unlinkable(&self) -> Vec<usize> {
        let (Some(primary), Some(section)) = (self.primary(), self.page_in(Pane::Section)) else {
            return Vec::new();
        };
        let other = (section.id(), section.cursor().line);
        (0..primary.buffer().line_count())
            .filter(|&line| {
                self.document
                    .link_between((primary.id(), line), other)
                    .is_some()
            })
            .collect()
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

/// A section of the right panel on screen.
#[derive(Debug, Clone)]
struct SectionBox {
    shown: Shown,
    rect: Rect,
    header: Rect,
    body: Rect,
    expanded: bool,
}

/// A link's label box beside its section.
#[derive(Debug, Clone)]
struct LabelBox {
    link: LinkId,
    rect: Rect,
    layout: TextLayout,
    buffer: TextBuffer,
    /// The top and bottom of the linked paragraph (or whole note, or
    /// header row) on screen, which the accent bar runs beside.
    mark: (f32, f32),
}

impl LabelBox {
    fn area(&self, m: &Metrics) -> TextArea<'_> {
        let pad = m.px(LABEL_PAD);
        TextArea {
            layout: &self.layout,
            x: self.rect.x + pad,
            origin: self.rect.y + pad,
            clip: self.rect,
        }
    }
}

/// A scrollbar on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrollbar {
    pub track: Rect,
    pub thumb: Rect,
    /// How far the panel can scroll.
    pub range: f32,
}

impl Scrollbar {
    fn new(track: Rect, scroll: f32, range: f32, view: f32, m: &Metrics) -> Self {
        let total = range + view;
        let min = m.px(MIN_THUMB).min(track.h);
        let h = if total > 0.0 {
            (track.h * view / total).max(min).min(track.h)
        } else {
            track.h
        };
        let travel = track.h - h;
        let y = if range > 0.0 {
            track.y + travel * (scroll / range).clamp(0.0, 1.0)
        } else {
            track.y
        };
        Self {
            track,
            thumb: Rect {
                y: y.round(),
                h: h.round(),
                ..track
            },
            range,
        }
    }

    /// The scroll position that puts the thumb's top at `top`.
    pub fn scroll_for(&self, top: f32) -> f32 {
        let travel = self.track.h - self.thumb.h;
        if travel <= 0.0 {
            return 0.0;
        }
        ((top - self.track.y) / travel).clamp(0.0, 1.0) * self.range
    }

    fn part_at(&self, y: f32) -> BarPart {
        if y < self.thumb.y {
            BarPart::Before
        } else if y < self.thumb.bottom() {
            BarPart::Thumb
        } else {
            BarPart::After
        }
    }
}

/// Scroll positions, and requests to bring things into view.
#[derive(Debug, Default)]
pub struct Screen {
    primary_scroll: HashMap<NodeId, f32>,
    section_scroll: HashMap<NodeId, f32>,
    /// Scroll of the right panel's section list.
    right_scroll: f32,
    /// Scroll of the note shown for picking a paragraph.
    pick_scroll: f32,
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// focused editor so the cursor is visible.
    pub follow_cursor: bool,
    /// A link whose section the next draw scrolls into view.
    pub reveal: Option<LinkId>,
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

    /// Starts showing a note for picking a paragraph, from its top.
    pub fn start_picking(&mut self) {
        self.pick_scroll = 0.0;
    }

    fn header_height(m: &Metrics) -> f32 {
        m.line_height + 2.0 * m.px(SECTION_PAD / 2.0)
    }

    /// Height of the paragraph a section is centred on, the least its
    /// body shows.
    fn linked_height(scene: &Scene, shown: &Shown, panel: Rect) -> f32 {
        let m = scene.metrics;
        let Some(page) = scene.document.page(&shown.page) else {
            return m.line_height;
        };
        let text = page_layout(page, columns(panel, m.px(SECTION_PAD), m), m);
        match text.lines.get(shown.line.max(1)) {
            Some(line) if shown.line > 0 => line.bottom - line.top,
            _ => m.line_height,
        }
    }

    fn sections(&self, scene: &Scene, layout: &Layout) -> Vec<SectionBox> {
        let Some(panel) = layout.right.filter(|_| scene.picking.is_none()) else {
            return Vec::new();
        };
        let m = scene.metrics;
        let shown = scene.shown();
        let expanded = scene.expanded_section();
        let count = shown.len() as f32;
        let header = Self::header_height(m);
        let pad = 2.0 * m.px(SECTION_PAD);
        let heights: Vec<f32> = shown
            .iter()
            .enumerate()
            .map(|(i, c)| match expanded {
                Some(e) if e == i => {
                    let least = header + MIN_EXPANDED_ROWS * m.line_height + pad;
                    (panel.h - (count - 1.0) * header).max(least)
                }
                Some(_) => header,
                None => {
                    // Never smaller than the linked paragraph: it is not cut.
                    let least = header + Self::linked_height(scene, c, panel) + pad;
                    (panel.h / count).floor().max(least)
                }
            })
            .collect();
        let mut y = panel.y - self.right_scroll;
        shown
            .into_iter()
            .zip(heights)
            .enumerate()
            .map(|(i, (shown, h))| {
                let rect = Rect {
                    x: panel.x,
                    y: y.round(),
                    w: panel.w,
                    h: h.round(),
                };
                y += h;
                SectionBox {
                    shown,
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
            Pane::Primary => (layout.main, m.px(PADDING)),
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

    /// What section `index` shows.
    pub fn section(&self, scene: &Scene, index: usize) -> Option<Shown> {
        scene.shown().into_iter().nth(index)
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

    /// The note shown for picking a paragraph: its page, the text area it
    /// is drawn in and the area's header.
    fn pick_view<'s>(&self, scene: &'s Scene) -> Option<(&'s Page, TextLayout, Rect, Rect)> {
        let panel = scene.layout().right?;
        let page = scene.document.page(scene.picking?)?;
        let m = scene.metrics;
        let header = Rect {
            h: Self::header_height(m),
            ..panel
        };
        let body = Rect {
            y: header.bottom(),
            h: (panel.h - header.h).max(0.0),
            ..panel
        };
        let text = page_layout(page, columns(body, m.px(PADDING), m), m);
        Some((page, text, header, body))
    }

    fn pick_area<'l>(&self, text: &'l TextLayout, body: Rect, m: &Metrics) -> TextArea<'l> {
        let pad = m.px(PADDING);
        TextArea {
            layout: text,
            x: body.x + pad,
            origin: body.y + pad - self.pick_scroll,
            clip: body,
        }
    }

    /// Where the paragraph a collapsed section is centred on starts: the
    /// layout of its page and the text area showing it.
    fn context(scene: &Scene, page: &Page, section: &SectionBox) -> (TextLayout, f32, f32) {
        let m = scene.metrics;
        let body = section.body;
        let pad = m.px(SECTION_PAD);
        let text = page_layout(page, columns(body, pad, m), m);
        let view = body.h - 2.0 * pad;
        let line = section.shown.line.max(1).min(text.lines.len() - 1);
        let linked = &text.lines[line];
        // Centre the linked paragraph; never show the title (the header
        // does).
        let first = text.lines.get(1).map_or(0.0, |l| l.top);
        let centred = (linked.top + linked.bottom) / 2.0 - view / 2.0;
        let offset = centred.min(text.height - view).max(first);
        (text, body.x + pad, body.y + pad - offset)
    }

    /// Where a section's linked paragraph is on screen, top and bottom:
    /// its rows, the whole section for a whole-note link, or the header
    /// row for a collapsed section.
    fn linked_span(&self, scene: &Scene, layout: &Layout, section: &SectionBox) -> (f32, f32) {
        let m = scene.metrics;
        let header_row = section.header.y + (section.header.h - m.line_height) / 2.0;
        let header = (header_row, header_row + m.line_height);
        let line = section.shown.line;
        if line == 0 {
            // The whole note, as far as it is on screen.
            let top = section.rect.y.max(layout.gutter.y);
            let bottom = section.rect.bottom().min(layout.gutter.bottom());
            return (top, bottom.max(top));
        }
        if section.body.h <= 0.0 {
            return header;
        }
        if section.expanded {
            if let Some((frame, page, text)) = self.editor(scene, Pane::Section) {
                if let Some(linked) = text.lines.get(line) {
                    let top = self.area(&frame, page, &text).row_top(linked, 0, m);
                    return (top, top + linked.bottom - linked.top);
                }
            }
            return header;
        }
        let Some(page) = scene.document.page(&section.shown.page) else {
            return header;
        };
        let (text, _, origin) = Self::context(scene, page, section);
        text.lines
            .get(line)
            .map_or(header, |l| (origin + l.top, origin + l.bottom))
    }

    /// The label boxes in the gutter, beside their sections.
    fn labels(&self, scene: &Scene, layout: &Layout) -> Vec<LabelBox> {
        let m = scene.metrics;
        let pad = m.px(LABEL_PAD);
        self.sections(scene, layout)
            .iter()
            // While a section is expanded only its label shows.
            .filter(|section| section.expanded || scene.expanded_section().is_none())
            .filter_map(|section| {
                let link = section.shown.link?;
                let buffer = scene.label_buffer(link);
                let (text, columns) = label_layout(&buffer, m);
                let w = label_width(columns, m);
                let mark = self.linked_span(scene, layout, section);
                let h = (text.height + 2.0 * pad).round();
                // Level with the linked paragraph's first row; in the
                // middle of a whole linked note.
                let y = if section.shown.line == 0 {
                    (mark.0 + mark.1) / 2.0 - h / 2.0
                } else {
                    mark.0 - pad
                };
                let rect = Rect {
                    x: (layout.gutter.right() - label_tie(m) - w).round(),
                    y: y.round(),
                    w,
                    h,
                };
                Some(LabelBox {
                    link,
                    rect,
                    layout: text,
                    buffer,
                    mark,
                })
            })
            .collect()
    }

    /// The span of each main paragraph on screen, gaps included, by line.
    fn main_bands(&self, scene: &Scene) -> Vec<(usize, f32, f32)> {
        let Some((frame, page, text)) = self.editor(scene, Pane::Primary) else {
            return Vec::new();
        };
        let area = self.area(&frame, page, &text);
        let gaps: Vec<f32> = text
            .lines
            .windows(2)
            .map(|pair| pair[1].top - pair[0].bottom)
            .collect();
        text.lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let above = if i == 0 { 0.0 } else { gaps[i - 1] / 2.0 };
                let below = gaps.get(i).map_or(0.0, |g| g / 2.0);
                let top = area.origin + line.top - above;
                let bottom = area.origin + line.bottom + below;
                (line.line, top.round(), bottom.round())
            })
            .collect()
    }

    /// The scrollbar of `panel`, if it is shown: only when there is
    /// something to scroll to.
    pub fn scrollbar(&self, scene: &Scene, panel: Panel) -> Option<Scrollbar> {
        self.scrolling(scene, panel)
            .filter(|&(_, needed)| needed)
            .map(|(bar, _)| bar)
    }

    /// How `panel` scrolls, as a scrollbar, and whether that bar is needed.
    fn scrolling(&self, scene: &Scene, panel: Panel) -> Option<(Scrollbar, bool)> {
        let layout = scene.layout();
        let track = layout.bar(panel)?;
        let m = scene.metrics;
        match panel {
            Panel::Main => {
                let (frame, page, text) = self.editor(scene, Pane::Primary)?;
                let scroll = self.scroll_of(Pane::Primary, page.id());
                // The text can scroll away entirely, but the bar shows only
                // when it does not fit or is scrolled.
                let needed = text.height > frame.view || scroll > 0.0;
                let bar = Scrollbar::new(track, scroll, text.height, frame.view, m);
                Some((bar, needed))
            }
            Panel::Right => {
                let right = layout.right?;
                let bar = if let Some((_, text, _, body)) = self.pick_view(scene) {
                    let view = body.h - 2.0 * m.px(PADDING);
                    let range = (text.height - view).max(0.0);
                    Scrollbar::new(track, self.pick_scroll, range, view, m)
                } else {
                    let range = (self.sections_height(scene, &layout) - right.h).max(0.0);
                    Scrollbar::new(track, self.right_scroll, range, right.h, m)
                };
                Some((bar, bar.range > 0.0))
            }
        }
    }

    fn sections_height(&self, scene: &Scene, layout: &Layout) -> f32 {
        self.sections(scene, layout).iter().map(|s| s.rect.h).sum()
    }

    /// Scrolls `panel` to `scroll`, clamped.
    pub fn set_scroll(&mut self, scene: &Scene, panel: Panel, scroll: f32) {
        let Some((bar, _)) = self.scrolling(scene, panel) else {
            return;
        };
        let scroll = scroll.clamp(0.0, bar.range);
        match panel {
            Panel::Main => {
                if let Some(page) = scene.primary() {
                    self.primary_scroll.insert(page.id().clone(), scroll);
                }
            }
            Panel::Right if scene.picking.is_some() => self.pick_scroll = scroll,
            Panel::Right => self.right_scroll = scroll,
        }
    }

    /// The scroll position of `panel`.
    pub fn scroll(&self, scene: &Scene, panel: Panel) -> f32 {
        match panel {
            Panel::Main => scene
                .primary()
                .map_or(0.0, |p| self.scroll_of(Pane::Primary, p.id())),
            Panel::Right if scene.picking.is_some() => self.pick_scroll,
            Panel::Right => self.right_scroll,
        }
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

    /// The cursor position for (`x`, `y`) in `link`'s label box.
    pub fn label_text_at(&self, scene: &Scene, link: LinkId, x: f32, y: f32) -> Option<Cursor> {
        let labels = self.labels(scene, &scene.layout());
        let label = labels.iter().find(|l| l.link == link)?;
        Some(label.area(scene.metrics).cursor_at(x, y, scene.metrics))
    }

    /// What is under (`x`, `y`).
    pub fn hit(&self, scene: &Scene, x: f32, y: f32) -> Hit {
        let layout = scene.layout();
        for panel in [Panel::Main, Panel::Right] {
            if let Some(bar) = self.scrollbar(scene, panel) {
                if bar.track.contains(x, y) {
                    return Hit::Scrollbar(panel, bar.part_at(y));
                }
            }
        }
        if layout.gutter.contains(x, y) {
            return self.gutter_hit(scene, &layout, x, y);
        }
        if layout.main.contains(x, y) {
            if scene.expanded.is_some() {
                return self
                    .main_bands(scene)
                    .into_iter()
                    .find(|&(_, top, bottom)| y >= top && y < bottom)
                    .map_or(Hit::Nothing, |(line, ..)| Hit::MainParagraph(line));
            }
            return self
                .text_at(scene, Pane::Primary, x, y)
                .map_or(Hit::Nothing, |cursor| Hit::Text {
                    pane: Pane::Primary,
                    cursor,
                });
        }
        let Some(right) = layout.right.filter(|r| r.contains(x, y)) else {
            return Hit::Nothing;
        };
        if let Some((_, text, _, body)) = self.pick_view(scene) {
            if !body.contains(x, y) {
                return Hit::Nothing;
            }
            let area = self.pick_area(&text, body, scene.metrics);
            let line = area.layout.line_at(y - area.origin).line;
            return Hit::Pick(line);
        }
        for (i, section) in self.sections(scene, &layout).iter().enumerate() {
            if !section.rect.intersect(&right).contains(x, y) {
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
        Hit::Nothing
    }

    fn gutter_hit(&self, scene: &Scene, layout: &Layout, x: f32, y: f32) -> Hit {
        let m = scene.metrics;
        let labels = self.labels(scene, layout);
        let label = labels
            .iter()
            .find(|l| l.rect.intersect(&layout.gutter).contains(x, y));
        if let Some(label) = label {
            return Hit::Label {
                link: label.link,
                cursor: label.area(m).cursor_at(x, y, m),
            };
        }
        if scene.picking.is_some() {
            return Hit::Nothing;
        }
        let page = scene.primary();
        self.main_bands(scene)
            .into_iter()
            .filter(|&(line, ..)| page.is_some_and(|p| !p.buffer().line(line).trim().is_empty()))
            .find(|&(_, top, bottom)| y >= top && y < bottom && y < layout.main.bottom())
            .map_or(Hit::Nothing, |(line, ..)| Hit::Band(line))
    }

    /// Scrolls whatever is under (`x`, `y`) by `dy` physical pixels.
    pub fn scroll_by(&mut self, scene: &Scene, x: f32, y: f32, dy: f32) {
        let layout = scene.layout();
        let section = self
            .frame(scene, Pane::Section)
            .filter(|f| f.clip.contains(x, y));
        if let Some(frame) = section {
            if let Some(page) = scene.page_in(frame.pane) {
                let scroll = self
                    .scrolls(frame.pane)
                    .entry(page.id().clone())
                    .or_default();
                *scroll = (*scroll + dy).max(0.0);
            }
            return;
        }
        let main = Rect {
            x: 0.0,
            w: layout.main_bar.right(),
            ..layout.main
        };
        let panel = if main.contains(x, y) {
            Panel::Main
        } else {
            Panel::Right
        };
        let scroll = self.scroll(scene, panel);
        self.set_scroll(scene, panel, scroll + dy);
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
        self.update_scroll(scene, Pane::Primary);
        self.update_scroll(scene, Pane::Section);
        self.update_right_scroll(scene, &layout);

        self.draw_main(canvas, fonts, scene, &layout, cursor_visible, hover);
        if let Some(banner) = layout.banner {
            draw_banner(canvas, fonts, scene, banner);
        }
        if let Some(panel) = layout.right {
            if scene.picking.is_some() {
                self.draw_pick(canvas, fonts, scene, hover);
            } else {
                self.draw_sections(canvas, fonts, scene, &layout, panel, cursor_visible, hover);
            }
        }
        self.draw_labels(canvas, fonts, scene, &layout, cursor_visible);
        for panel in [Panel::Main, Panel::Right] {
            if let Some(bar) = self.scrollbar(scene, panel) {
                draw_scrollbar(
                    canvas,
                    theme,
                    &bar,
                    *hover == Hit::Scrollbar(panel, BarPart::Thumb),
                );
            }
        }
        self.follow_cursor = false;
    }

    /// The main panel: paragraph backgrounds (hover, highlight, unlink),
    /// then the page.
    fn draw_main(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        layout: &Layout,
        cursor_visible: bool,
        hover: &Hit,
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let bands = self.main_bands(scene);
        let unlinkable = if scene.expanded.is_some() {
            scene.unlinkable()
        } else {
            Vec::new()
        };
        let editing_linked = scene.editing_linked_note();
        let ground = if editing_linked {
            theme.surface.0
        } else {
            theme.background.0
        };
        let unlink = mix(theme.important.0, ground, UNLINK_TINT);
        let gutter = layout.gutter;
        if editing_linked {
            // The main page steps back while a linked note is edited.
            Rect {
                w: layout.main_bar.right(),
                ..layout.main
            }
            .fill(canvas, ground);
        }
        layout.main.clip(canvas);
        // The title stands for the whole note: marking it marks every
        // paragraph.
        let covers = |marked: usize, line: usize| marked == line || marked == 0;
        let hovered_line = match hover {
            Hit::Band(l) | Hit::MainParagraph(l) => Some(*l),
            _ => None,
        };
        for &(line, top, bottom) in &bands {
            let hovered = hovered_line.is_some_and(|l| covers(l, line));
            let color = if unlinkable.iter().any(|&l| covers(l, line)) {
                unlink
            } else if hovered || scene.highlight.is_some_and(|h| covers(h, line)) {
                theme.highlight.0
            } else {
                continue;
            };
            let band = Rect {
                y: top,
                h: bottom - top,
                ..layout.main
            };
            band.fill(canvas, color);
        }
        canvas.reset_clip();
        // The gutter: surface, with the hovered paragraph's band.
        gutter.fill(canvas, theme.surface.0);
        if let Hit::Band(line) = hover {
            for &(_, top, bottom) in bands.iter().filter(|b| covers(*line, b.0)) {
                let band = Rect {
                    y: top,
                    h: bottom - top,
                    ..gutter
                };
                band.fill(canvas, theme.highlight.0);
            }
        }
        if let Some((frame, page, text)) = self.editor(scene, Pane::Primary) {
            let area = self.area(&frame, page, &text);
            // The hovered band is a button: a plus beside the paragraph's
            // first row adds a link to it.
            if let Some(row) = hovered_band(hover).and_then(|l| text.lines.get(l)) {
                let top = area.row_top(row, 0, m);
                let x = gutter.x + m.px(GUTTER_PAD);
                gutter.clip(canvas);
                draw_chars(canvas, fonts.title(), m, "+", x, top, theme.accent.0);
                canvas.reset_clip();
            }
            let cursor = scene.focus == Focus::Pane(Pane::Primary) && cursor_visible;
            let current = scene.dim_others.then(|| page.cursor().line);
            draw_page(canvas, fonts, scene, page, &area, cursor, current);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sections(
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
            let lines = ["Notes linked to this", "paragraph appear here."];
            for (i, text) in lines.iter().enumerate() {
                let top = panel.y + pad + i as f32 * m.line_height;
                let text = truncate(text, max);
                let x = panel.x + pad;
                draw_chars(canvas, &mut fonts.regular, m, &text, x, top, theme.dim.0);
            }
            canvas.reset_clip();
            return;
        }
        for (i, section) in sections.iter().enumerate() {
            let Some(page) = scene.document.page(&section.shown.page) else {
                continue;
            };
            let r = section.rect;
            if r.bottom() < panel.y || r.y > panel.bottom() {
                continue;
            }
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
                theme.control.0,
            );
            canvas.reset_clip();
            if section.expanded {
                if let Some((frame, page, text)) = self.editor(scene, Pane::Section) {
                    let area = self.area(&frame, page, &text);
                    let clip = area.clip.intersect(&panel);
                    let area = TextArea { clip, ..area };
                    let cursor = scene.focus == Focus::Pane(Pane::Section) && cursor_visible;
                    draw_page(canvas, fonts, scene, page, &area, cursor, None);
                }
            } else if section.body.h > 0.0 {
                draw_context(canvas, fonts, scene, page, section, panel);
            }
        }
    }

    /// The note being picked from, whole, with the hovered paragraph
    /// highlighted.
    fn draw_pick(&self, canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, hover: &Hit) {
        let Some((page, text, header, body)) = self.pick_view(scene) else {
            return;
        };
        let (m, theme) = (scene.metrics, scene.theme);
        header.fill(canvas, theme.surface.0);
        let pad = m.px(SECTION_PAD);
        let max = ((header.w - 2.0 * pad) / m.advance).max(1.0) as usize;
        let prompt = truncate("Click a paragraph to link it", max);
        let top = header.y + (header.h - m.line_height) / 2.0;
        draw_chars(
            canvas,
            &mut fonts.regular,
            m,
            &prompt,
            header.x + pad,
            top,
            theme.dim.0,
        );
        let area = self.pick_area(&text, body, m);
        if let Hit::Pick(line) = hover {
            // The title picks the whole note, so it highlights all of it.
            let span = match (*line, text.lines.first(), text.lines.last()) {
                (0, Some(first), Some(last)) => Some((first.top, last.bottom)),
                (l, ..) => text.lines.get(l).map(|l| (l.top, l.bottom)),
            };
            if let Some((top, bottom)) = span {
                let gap = m.px(PARAGRAPH_GAP) / 2.0;
                body.clip(canvas);
                Rect {
                    y: area.origin + top - gap,
                    h: bottom - top + 2.0 * gap,
                    ..body
                }
                .fill(canvas, theme.highlight.0);
                canvas.reset_clip();
            }
        }
        draw_page(canvas, fonts, scene, page, &area, false, None);
    }

    fn draw_labels(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        layout: &Layout,
        cursor_visible: bool,
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let visible = layout.gutter;
        let bar = link_bar(m);
        for label in self.labels(scene, layout) {
            let r = label.rect;
            visible.clip(canvas);
            r.fill(canvas, theme.background.0);
            canvas.stroke_rect(
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                theme.control.0,
            );
            // The accent bar beside the linked paragraph turns under the
            // box: a right angle tying the label to its section. It runs
            // on down beside a paragraph taller than the box.
            Rect {
                x: r.x,
                y: r.bottom(),
                w: visible.right() - r.x,
                h: bar,
            }
            .fill(canvas, theme.accent.0);
            let top = label.mark.0.min(r.y);
            let bottom = label.mark.1.max(r.bottom() + bar);
            Rect {
                x: visible.right() - bar,
                y: top,
                w: bar,
                h: bottom - top,
            }
            .fill(canvas, theme.accent.0);
            let area = label.area(m);
            let area = TextArea {
                clip: area.clip.intersect(&visible),
                ..area
            };
            let editing = scene.focus == Focus::Label(label.link);
            let color = theme.text.0;
            area.draw_text(canvas, fonts, m, &label.buffer, theme.selection.0, |_| {
                LineStyle::plain(color)
            });
            if editing && cursor_visible {
                area.draw_cursor(canvas, m, &label.buffer, theme.text.0);
            }
            canvas.reset_clip();
        }
    }

    /// Keeps the section list scrolled within range, and shows a link
    /// whose section was asked for.
    fn update_right_scroll(&mut self, scene: &Scene, layout: &Layout) {
        let Some(panel) = layout.right else {
            self.right_scroll = 0.0;
            return;
        };
        if let Some(link) = self.reveal.take() {
            let saved = self.right_scroll;
            self.right_scroll = 0.0;
            let sections = self.sections(scene, layout);
            self.right_scroll = saved;
            if let Some(s) = sections.iter().find(|s| s.shown.link == Some(link)) {
                let top = s.rect.y - panel.y;
                if top < self.right_scroll {
                    self.right_scroll = top;
                } else if top + s.rect.h > self.right_scroll + panel.h {
                    self.right_scroll = top + s.rect.h - panel.h;
                }
            }
        }
        let total = {
            let saved = self.right_scroll;
            self.right_scroll = 0.0;
            let total = self.sections_height(scene, layout);
            self.right_scroll = saved;
            total
        };
        self.right_scroll = self.right_scroll.clamp(0.0, (total - panel.h).max(0.0));
    }

    /// Clamps the scroll position of the page in `pane`, first bringing
    /// the cursor into view if it has focus and that was requested. The
    /// main panel scrolls until its text is gone.
    fn update_scroll(&mut self, scene: &Scene, pane: Pane) {
        let Some((frame, page, text)) = self.editor(scene, pane) else {
            return;
        };
        let follow = scene.focus == Focus::Pane(pane) && self.follow_cursor;
        let m = scene.metrics;
        let scroll = self.scrolls(pane).entry(page.id().clone()).or_default();
        if follow {
            *scroll = text.follow(*scroll, page.cursor(), frame.view, m);
        }
        *scroll = match pane {
            Pane::Primary => scroll.clamp(0.0, text.height),
            Pane::Section => text.clamp_scroll(*scroll, frame.view),
        };
    }
}

/// Draws a page as editable text: title (after a dim `# `), paragraphs,
/// selection and cursor. With `current`, every other paragraph is dim.
fn draw_page(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    area: &TextArea,
    cursor: bool,
    current: Option<usize>,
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
        let color = match current {
            Some(current) if current != line => theme.dim.0,
            _ => theme.text.0,
        };
        LineStyle {
            bold: line == 0,
            ..LineStyle::plain(color)
        }
    });
    if cursor {
        area.draw_cursor(canvas, m, buffer, theme.text.0);
    }
}

/// A section's header: the page title, and when collapsed to just the
/// header, the linked paragraph after it.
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
    let line = section.shown.line;
    if header_only && line > 0 && title_len + 3 < max {
        let snippet = format!("· {}", page.buffer().line(line));
        let snippet = truncate(&snippet, max - title_len - 1);
        let x = h.x + pad + (title_len + 1) as f32 * m.advance;
        draw_chars(canvas, &mut fonts.regular, m, &snippet, x, top, theme.dim.0);
    }
}

/// The linked paragraph of a collapsed section with as much of its page
/// around it as fits; the rest of the page is dimmed.
fn draw_context(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    section: &SectionBox,
    panel: Rect,
) {
    let (m, theme) = (scene.metrics, scene.theme);
    let body = section.body.intersect(&panel);
    let (text, x, origin) = Screen::context(scene, page, section);
    let area = TextArea {
        layout: &text,
        x,
        origin,
        clip: body,
    };
    let linked_line = section.shown.line;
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
            l if l == linked_line || linked_line == 0 => theme.text.0,
            _ => theme.dim.0,
        };
        LineStyle::plain(color)
    });
}

/// The main paragraph whose gutter band is hovered.
fn hovered_band(hover: &Hit) -> Option<usize> {
    match hover {
        Hit::Band(line) => Some(*line),
        _ => None,
    }
}

/// The hint above the main panel while a linked note is edited: dim
/// italic text on the panel's surface.
fn draw_banner(canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, banner: Rect) {
    let (m, theme) = (scene.metrics, scene.theme);
    banner.fill(canvas, theme.surface.0);
    let pad = m.px(PADDING);
    let max = ((banner.w - 2.0 * pad) / m.advance).max(1.0) as usize;
    let text = truncate(BANNER, max);
    let top = banner.y + (banner.h - m.line_height) / 2.0;
    banner.clip(canvas);
    let (x, dim) = (banner.x + pad, theme.dim.0);
    draw_link(canvas, &mut fonts.italic, m, &text, x, top, dim, false);
    canvas.reset_clip();
}

/// A blocky scrollbar: a surface track and a solid thumb.
fn draw_scrollbar(canvas: &mut Canvas, theme: &Theme, bar: &Scrollbar, hovered: bool) {
    bar.track.fill(canvas, theme.surface.0);
    let thumb = if hovered {
        theme.dim.0
    } else {
        theme.control.0
    };
    bar.thumb.fill(canvas, thumb);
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
        page.set_cursor(Cursor { line: 1, col: 0 });
        let child = doc.create_linked_page(&root, 1).unwrap();
        doc.page_mut(&child).unwrap().insert("Child\nbody");
        (doc, root, child)
    }

    fn scene<'a>(
        doc: &'a Document,
        ws: &'a Workspace,
        m: &'a Metrics,
        theme: &'a Theme,
    ) -> Scene<'a> {
        Scene {
            document: doc,
            theme,
            workspace: ws,
            metrics: m,
            width: 1000.0,
            height: 600.0,
            expanded: None,
            focus: Focus::Pane(Pane::Primary),
            picking: None,
            highlight: None,
            label_edit: None,
            dim_others: false,
        }
    }

    fn workspace(doc: &Document, primary: &NodeId) -> Workspace {
        Workspace::new(doc, std::slice::from_ref(primary), &[])
    }

    #[test]
    fn layout_has_scrollbars_on_the_right_of_both_panels() {
        let m = test_metrics();
        let gutter_w = GUTTER_PAD + 40.0 + 2.0 * LABEL_PAD + LABEL_GAP + LINK_BAR_WIDTH;
        let one = Layout::new(1000.0, 500.0, false, 4, 0.0, &m);
        assert_eq!(one.main.x, 0.0);
        assert_eq!(one.main_bar.x, one.main.right());
        assert_eq!(one.gutter.x, one.main_bar.right());
        assert_eq!(one.gutter.right(), 1000.0);
        assert_eq!(one.gutter.w, gutter_w);
        assert_eq!((one.right, one.right_bar, one.banner), (None, None, None));

        let two = Layout::new(1000.0, 500.0, true, 4, 0.0, &m);
        let (bar, right) = (two.right_bar.unwrap(), two.right.unwrap());
        assert_eq!(two.gutter.x, two.main_bar.right());
        assert_eq!(right.x, two.gutter.right());
        assert_eq!(bar.x, right.right());
        assert_eq!(bar.right(), 1000.0);

        let wide = Layout::new(1000.0, 500.0, true, 30, 0.0, &m);
        assert_eq!(
            wide.gutter.w,
            gutter_w + 260.0,
            "the gutter grows with labels"
        );

        let banner = Layout::new(1000.0, 500.0, true, 4, 30.0, &m);
        assert_eq!(banner.banner.unwrap().bottom(), 30.0);
        assert_eq!(banner.banner.unwrap().right(), banner.main_bar.right());
        assert_eq!((banner.main.y, banner.main_bar.y), (30.0, 30.0));
        assert_eq!(banner.gutter.y, 0.0, "only the main panel moves down");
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
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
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
    fn the_gutter_beside_a_paragraph_is_its_band() {
        let (doc, root, _) = linked_document(&["first", "", "third"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let screen = Screen::default();
        let gutter = scene.layout().gutter;
        let x = gutter.x + 2.0;
        let first = PADDING + 20.0 + TITLE_GAP + 5.0;
        assert_eq!(screen.hit(&scene, x, first), Hit::Band(1));
        assert_eq!(screen.hit(&scene, x, PADDING + 5.0), Hit::Band(0));
        let empty = first + 20.0 + PARAGRAPH_GAP;
        assert_eq!(
            screen.hit(&scene, x, empty),
            Hit::Nothing,
            "empty paragraph"
        );
    }

    #[test]
    fn sections_list_the_current_paragraphs_connections() {
        let (doc, root, child) = linked_document(&["first", "second"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let screen = Screen::default();
        let section = screen.section(&scene, 0).unwrap();
        assert_eq!((section.page, section.line), (child, 0));
        let panel = scene.layout().right.unwrap();
        assert_eq!(
            screen.hit(&scene, panel.x + 20.0, panel.y + 30.0),
            Hit::Section(0)
        );
    }

    #[test]
    fn each_section_has_a_label_box_tied_to_it() {
        let (mut doc, root, _) = linked_document(&["first"]);
        let link = doc.links()[0].id;
        doc.set_label(link, "a reason");
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let screen = Screen::default();
        let layout = scene.layout();
        let labels = screen.labels(&scene, &layout);
        assert_eq!(labels.len(), 1);
        let rect = labels[0].rect;
        assert_eq!(
            rect.right(),
            layout.gutter.right() - LABEL_GAP - LINK_BAR_WIDTH,
            "leaves room for the accent bar"
        );
        assert_eq!(rect.w, label_width(9, &m), "the text and the cursor");
        let hit = screen.hit(&scene, rect.x + LABEL_PAD + 1.0, rect.y + LABEL_PAD + 1.0);
        assert_eq!(
            hit,
            Hit::Label {
                link,
                cursor: Cursor { line: 0, col: 0 }
            }
        );
    }

    #[test]
    fn a_whole_note_sections_bar_spans_it_with_the_label_in_the_middle() {
        let (doc, root, _) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let screen = Screen::default();
        let layout = scene.layout();
        let section = &screen.sections(&scene, &layout)[0];
        assert_eq!(section.shown.line, 0, "linked to the child's title");
        let label = &screen.labels(&scene, &layout)[0];
        assert_eq!(label.mark, (section.rect.y, section.rect.bottom()));
        let middle = (section.rect.y + section.rect.bottom()) / 2.0;
        assert!((label.rect.y + label.rect.h / 2.0 - middle).abs() <= 1.0);
    }

    #[test]
    fn the_accent_bar_underlines_the_label_box() {
        let (doc, root, _) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut screen = Screen::default();
        let pixels = render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
        let layout = scene.layout();
        let rect = screen.labels(&scene, &layout)[0].rect;
        let at = |x: f32, y: f32| pixels[y as usize * scene.width as usize + x as usize];
        let accent = theme.accent.0;
        assert_eq!(at(rect.x, rect.y), theme.control.0, "an even border");
        assert_eq!(at(rect.right() - 1.0, rect.y), theme.control.0);
        assert_eq!(at(rect.x + 1.0, rect.bottom()), accent, "underlined");
        let bar_x = layout.gutter.right() - 1.0;
        assert_eq!(at(bar_x, rect.y + 2.0), accent, "beside the paragraph");
        assert_eq!(at(bar_x, rect.bottom()), accent, "the corner");
        let right = layout.right.unwrap();
        let in_panel = (right.y as usize..right.bottom() as usize).any(|y| {
            (right.x as usize..right.right() as usize)
                .any(|x| pixels[y * scene.width as usize + x] == accent)
        });
        assert!(!in_panel, "no accent marks in the right panel");
    }

    #[test]
    fn long_labels_wrap_at_thirty_columns() {
        let m = test_metrics();
        let (text, columns) = label_layout(&TextBuffer::from_text(&"word ".repeat(10)), &m);
        assert_eq!(columns, LABEL_MAX_COLUMNS);
        assert_eq!(text.lines[0].rows.len(), 2);
        let (_, empty) = label_layout(&TextBuffer::new(), &m);
        assert_eq!(empty, LABEL_MIN_COLUMNS);
    }

    #[test]
    fn expanded_sections_turn_main_clicks_into_link_targets() {
        let (mut doc, root, child) = linked_document(&["first", "second"]);
        let ws = workspace(&doc, &root);
        let link = doc.links()[0].id;
        doc.page_mut(&child).unwrap().set_cursor(Cursor::default());
        let (m, theme) = (test_metrics(), Theme::default());
        let mut scene = scene(&doc, &ws, &m, &theme);
        let expanded = Expanded {
            page: child.clone(),
            link: Some(link),
        };
        scene.expanded = Some(&expanded);
        let screen = Screen::default();
        assert_eq!(scene.page_in(Pane::Section).map(Page::id), Some(&child));
        assert_eq!(
            scene.unlinkable(),
            [1],
            "the child's title is linked to line 1"
        );
        // The banner pushes the main panel down.
        let banner = scene.layout().banner.unwrap();
        assert_eq!(banner.h, Screen::header_height(&m));
        let y = banner.h + PADDING + 20.0 + TITLE_GAP + 5.0;
        assert_eq!(screen.hit(&scene, 30.0, y), Hit::MainParagraph(1));
        let frame = screen.frame(&scene, Pane::Section).unwrap();
        assert_eq!(
            screen.hit(&scene, frame.x + 1.0, frame.top + 1.0),
            Hit::Text {
                pane: Pane::Section,
                cursor: Cursor { line: 0, col: 0 }
            }
        );
    }

    #[test]
    fn picking_shows_a_note_whole() {
        let (doc, root, child) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let mut scene = scene(&doc, &ws, &m, &theme);
        scene.picking = Some(&child);
        let screen = Screen::default();
        let panel = scene.layout().right.unwrap();
        let header = Screen::header_height(&m);
        let title = panel.y + header + PADDING + 5.0;
        assert_eq!(screen.hit(&scene, panel.x + 40.0, title), Hit::Pick(0));
        let body = title + 20.0 + TITLE_GAP;
        assert_eq!(screen.hit(&scene, panel.x + 40.0, body), Hit::Pick(1));
    }

    #[test]
    fn the_main_panel_scrolls_until_its_text_is_gone() {
        let (doc, root, _) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let mut screen = Screen::default();
        screen.set_scroll(&scene, Panel::Main, 1e6);
        let height = 20.0 + TITLE_GAP + 20.0 + PARAGRAPH_GAP;
        assert_eq!(screen.scroll(&scene, Panel::Main), height);
        let bar = screen.scrollbar(&scene, Panel::Main).unwrap();
        assert_eq!(bar.thumb.bottom(), bar.track.bottom());
        assert_eq!(bar.scroll_for(bar.track.y), 0.0);
        let x = bar.track.x + 1.0;
        assert_eq!(
            screen.hit(&scene, x, bar.thumb.y + 1.0),
            Hit::Scrollbar(Panel::Main, BarPart::Thumb)
        );
        assert_eq!(
            screen.hit(&scene, x, bar.track.y + 1.0),
            Hit::Scrollbar(Panel::Main, BarPart::Before)
        );
    }

    #[test]
    fn mixing_colors() {
        assert_eq!(mix(0xff0000, 0x0000ff, 256), 0xff0000);
        assert_eq!(mix(0xff0000, 0x0000ff, 0), 0x0000ff);
        assert_eq!(mix(0xff0000, 0xffffff, 128), 0xff7f7f);
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long title", 6), "a lon…");
    }

    fn render(scene: &Scene, fonts: &mut Fonts, screen: &mut Screen, hover: &Hit) -> Vec<u32> {
        let (w, h) = (scene.width as usize, scene.height as usize);
        let mut pixels = vec![0; w * h];
        screen.draw(
            &mut Canvas::new(&mut pixels, w, h),
            scene,
            fonts,
            true,
            hover,
        );
        pixels
    }

    #[test]
    fn drawing_shows_sections_labels_scrollbars_and_selection() {
        let (mut doc, root, _) = linked_document(&["first", "second"]);
        let page = doc.page_mut(&root).unwrap();
        page.apply(EditCommand::Select(Motion::Right), 90);
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let pixels = render(&scene, &mut fonts, &mut Screen::default(), &Hit::Band(1));
        assert!(pixels.contains(&theme.accent.0), "the whole-note link bar");
        assert!(pixels.contains(&theme.selection.0), "selection is drawn");
        assert!(
            pixels.contains(&theme.control.0),
            "scrollbars and label boxes"
        );
        assert!(pixels.contains(&theme.highlight.0), "the hovered band");
    }

    #[test]
    fn linked_main_paragraphs_turn_red_while_a_section_is_expanded() {
        let (mut doc, root, child) = linked_document(&["first"]);
        // The link is to the whole child note: its title.
        doc.page_mut(&child)
            .unwrap()
            .set_cursor(Cursor { line: 0, col: 0 });
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let mut scene = scene(&doc, &ws, &m, &theme);
        let expanded = Expanded {
            page: child,
            link: Some(doc.links()[0].id),
        };
        scene.expanded = Some(&expanded);
        scene.focus = Focus::Pane(Pane::Section);
        let pixels = render(&scene, &mut fonts, &mut Screen::default(), &Hit::Nothing);
        let red = mix(theme.important.0, theme.surface.0, UNLINK_TINT);
        assert!(pixels.contains(&red), "on the stepped-back main panel");
        let banner = scene.layout().banner.unwrap();
        let at = |x: f32, y: f32| pixels[y as usize * scene.width as usize + x as usize];
        assert_eq!(at(banner.right() - 2.0, banner.y + 2.0), theme.surface.0);
        assert!(pixels.contains(&theme.dim.0), "the banner's hint is dim");
    }

    #[test]
    fn only_the_expanded_sections_label_shows() {
        let (mut doc, root, _) = linked_document(&["first"]);
        let other = doc.create_linked_page(&root, 1).unwrap();
        doc.page_mut(&other).unwrap().insert("Other");
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let mut scene = scene(&doc, &ws, &m, &theme);
        let screen = Screen::default();
        let layout = scene.layout();
        assert_eq!(screen.labels(&scene, &layout).len(), 2);
        let link = scene.connections()[1].link;
        let expanded = Expanded {
            page: other,
            link: Some(link),
        };
        scene.expanded = Some(&expanded);
        let labels = screen.labels(&scene, &scene.layout());
        assert_eq!(labels.iter().map(|l| l.link).collect::<Vec<_>>(), [link]);
    }

    #[test]
    fn an_expanded_note_stays_open_without_links() {
        let (mut doc, root, child) = linked_document(&["first"]);
        let link = doc.links()[0].id;
        doc.remove_link(link);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let mut scene = scene(&doc, &ws, &m, &theme);
        let expanded = Expanded {
            page: child.clone(),
            link: Some(link),
        };
        scene.expanded = Some(&expanded);
        assert_eq!(scene.page_in(Pane::Section).map(Page::id), Some(&child));
        let shown = scene.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].link, &shown[0].page), (None, &child));
        let screen = Screen::default();
        assert!(
            screen.labels(&scene, &scene.layout()).is_empty(),
            "no label"
        );
    }

    #[test]
    fn scrollbars_show_only_when_needed() {
        let (doc, root, _) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let (m, theme) = (test_metrics(), Theme::default());
        let scene = scene(&doc, &ws, &m, &theme);
        let mut screen = Screen::default();
        assert_eq!(screen.scrollbar(&scene, Panel::Main), None);
        assert_eq!(screen.scrollbar(&scene, Panel::Right), None);
        // A short page still scrolls away; then its bar shows.
        screen.set_scroll(&scene, Panel::Main, 10.0);
        assert!(screen.scrollbar(&scene, Panel::Main).is_some());
    }

    #[test]
    fn a_hovered_band_shows_a_plus_in_the_gutter() {
        // A single note: no labels in the gutter.
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\nfirst");
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let gutter = scene.layout().gutter;
        let accent_in_gutter = |hover: &Hit, fonts: &mut Fonts| {
            let pixels = render(&scene, fonts, &mut Screen::default(), hover);
            let w = scene.width as usize;
            (0..scene.height as usize).any(|y| {
                (gutter.x as usize..gutter.right() as usize)
                    .any(|x| pixels[y * w + x] == theme.accent.0)
            })
        };
        assert!(!accent_in_gutter(&Hit::Nothing, &mut fonts));
        assert!(accent_in_gutter(&Hit::Band(1), &mut fonts));
    }

    #[test]
    fn other_main_paragraphs_can_be_dimmed() {
        let (doc, root, _) = linked_document(&["first"]);
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let mut scene = scene(&doc, &ws, &m, &theme);
        // Text-colored pixels in the main panel's title row (the cursor is
        // on paragraph 1).
        let title_in_text_color = |scene: &Scene, fonts: &mut Fonts| {
            let pixels = render(scene, fonts, &mut Screen::default(), &Hit::Nothing);
            let (main, w) = (scene.layout().main, scene.width as usize);
            let rows = PADDING as usize..(PADDING + m.line_height) as usize;
            rows.flat_map(|y| (main.x as usize..main.right() as usize).map(move |x| y * w + x))
                .any(|i| pixels[i] == theme.text.0)
        };
        assert!(title_in_text_color(&scene, &mut fonts));
        scene.dim_others = true;
        assert!(!title_in_text_color(&scene, &mut fonts), "dimmed");
    }

    #[test]
    fn follow_cursor_scrolls_the_focused_page() {
        let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (mut doc, root, _) = linked_document(&refs);
        doc.page_mut(&root)
            .unwrap()
            .set_cursor(Cursor { line: 60, col: 0 });
        let ws = workspace(&doc, &root);
        let mut fonts = fonts();
        let m = Metrics::new(&mut fonts, 1.0);
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut screen = Screen {
            follow_cursor: true,
            ..Screen::default()
        };
        render(&scene, &mut fonts, &mut screen, &Hit::Nothing);
        assert!(screen.scroll_of(Pane::Primary, &root) > 0.0);
        assert!(!screen.follow_cursor);
    }
}
