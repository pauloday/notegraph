//! Screen layout, painting and hit testing. Independent of the windowing
//! library: it reads core state and draws into a [`Canvas`].
//!
//! Left to right:
//!
//! - the **main panel**, an editor for the primary note, with its
//!   scrollbar on the right. It scrolls until its text is gone, so a note
//!   can be read from the top of the window;
//! - the **gutter**, one column wide (three while a section is
//!   expanded). Hovering it beside a main paragraph shows a `+` button,
//!   which adds a link to it. Its outline is coloured beside the selected
//!   main paragraph, the main paragraphs with links and each section's
//!   linked text. Marked paragraphs get dashed selection lines above and below them
//!   across their editor;
//! - the **right panel**, with its own scrollbar against the gutter: two
//!   stacks of sections (see [`notegraph_core::stacks`]), each under a
//!   caption with links that hide it, focus it or switch its split. The
//!   recent stack has one section per note edited most recently, shown
//!   from its title; the linked stack one per note connected to the
//!   current paragraph or to the whole note, centred on the paragraph at
//!   the other end. The stacks are centred in the panel.
//!   Each header holds the note's title and its link's label. A section
//!   can be expanded into an editor; the main panel is left as it is, the
//!   label moves to a bar across the top, and each side of the gutter
//!   marks its end of the link: a click on either side moves that end, or
//!   on the end itself removes the link.
//!
//! With a single note there is no right panel.
//!
//! In focus mode ([`Scene::focus_mode`]) none of that chrome is drawn:
//! the main note's text column is centred in the window on a plain
//! background.

use std::collections::HashMap;

use notegraph_core::completion::TitleCompletion;
use notegraph_core::grid::Group;
use notegraph_core::markdown::{self, Block, Style};
use notegraph_core::page::{LogLine, LogLink};
use notegraph_core::session::FocusMode;
use notegraph_core::stacks::{Split, Stack, Stacks};
use notegraph_core::table;
use notegraph_core::{
    settings::BorderTheme, Document, NodeId, Page, TextStyle, Theme, Workspace, TITLE_PREFIX,
    WRAP_COLUMNS,
};
use notegraph_core::{wrap::wrap, Connection, Cursor, LinkId, TextBuffer};

use crate::canvas::{shaped_cut, Canvas, Rgb};
use crate::editor::{Face, Inset, LineSpec, LineStyle, Span, TextArea, TextLayout};
use crate::fonts;
use crate::link::{draw_link, LinkFont};
use crate::outline::Outline;
use crate::text::{Bitmap, FontError, FontFace};

/// Text size in logical pixels for tests.
#[cfg(test)]
pub const FONT_SIZE: f32 = 16.0;

// Spacing in logical pixels; multiplied by the display scale.
pub(crate) const PADDING: f32 = 16.0;
const SECTION_PAD: f32 = 8.0;
const PARAGRAPH_GAP: f32 = 9.0;
const TITLE_GAP: f32 = 10.0;
/// Space between a log or file note's header and its text, with a
/// dashed rule across the middle of it.
const HEADER_GAP: f32 = 2.0 * PARAGRAPH_GAP;
/// Drawn for a bulleted list item's `-`, `*` or `+`, by how deeply it
/// is nested: a dot, a dash, an arrow, then round again.
const BULLETS: [char; 3] = ['•', '–', '→'];

/// The glyph drawn for a bullet whose marker is at column `col`.
fn bullet_glyph(col: usize) -> char {
    BULLETS[markdown::list_depth(col) % BULLETS.len()]
}
/// Table rules, drawn over the pipes and dashes of its text.
const RULE_V: char = '│';
const RULE_H: char = '─';
const RULE_CROSS: char = '┼';
const RULE_LEFT: char = '├';
const RULE_RIGHT: char = '┤';
/// Shown in an empty label box.
const LABEL_HINT: &str = "+label";
/// Space between a label box's edge and its text.
pub(crate) const LABEL_PAD: f32 = 4.0;
/// Space above and below a label box in a header or the top bar.
const BAR_MARGIN: f32 = 2.0;
pub(crate) const SCROLLBAR: f32 = 16.0;
const MIN_THUMB: f32 = 28.0;
/// Default thickness of a border where the surface meets the background,
/// and of the info lines drawn over it; the border width setting
/// changes it.
const BORDER_WIDTH: f32 = 2.0;
/// Radius of the surface's rounded corners.
const CORNER_RADIUS: f32 = 6.0;
/// Space between an info line and the marks inside the gutter.
const INFO_LINE_GAP: f32 = 4.0;
/// Length of the dashes (and gaps) of every dashed line: across the
/// editors above and below a mark, along the outline beside a selected
/// paragraph, and in the canvas view.
pub(crate) const DASH: f32 = 10.0;
/// Width of the gutter, in columns: room for its `+` button.
const GUTTER_COLUMNS: usize = 1;
/// Width of the gutter while a section is expanded: a half for each side.
const EXPANDED_GUTTER_COLUMNS: usize = 3;
/// Columns of an empty label box, and the most before its text wraps.
pub const LABEL_MIN_COLUMNS: usize = 20;
pub const LABEL_MAX_COLUMNS: usize = 40;
/// The most notes the recent stack holds.
pub const RECENT_NOTES: usize = 5;
/// Text rows an expanded section shows at least, before the panel scrolls.
const MIN_EXPANDED_ROWS: f32 = 6.0;
/// Narrowest wrap width, for very small windows.
const MIN_COLUMNS: usize = 8;
/// Wrap width of the text column in focus mode: a comfortable measure,
/// narrower if the window is too small.
const FOCUS_COLUMNS: usize = 70;
/// What the top bar says when the expanded note's link was removed.
const NOT_LINKED: &str = "not linked";
/// The links that pin a section open, and close a pinned one.
const PIN: &str = "pin";
const UNPIN: &str = "unpin";
/// Columns a header keeps free at its right end for its pin link.
const PIN_COLUMNS: usize = PIN.len() + 1;

/// The fonts the app draws with: a regular face for text, a bold face for
/// titles (if installed) and the info face for links, labels and hints.
pub struct Fonts {
    /// The family the text faces belong to.
    pub family: String,
    pub regular: FontFace,
    pub bold: Option<FontFace>,
    pub info: LinkFont,
    /// The family's files, for the faces loaded on first use.
    files: fonts::FamilyFiles,
    /// The text size, for the faces loaded on first use.
    px: f32,
    /// The text and info sizes [`Fonts::zoom`] scales.
    base: (f32, f32),
    /// Italic and bold italic text (markdown emphasis), loaded when first
    /// drawn: most notes never need them.
    italic: Option<FontFace>,
    bold_italic: Option<FontFace>,
    /// Faces at a heading's larger size, made when first drawn from the
    /// face at the current size (sharing its font data), and dropped when
    /// the size changes.
    sized: Vec<(Face, u32, FontFace)>,
}

impl Fonts {
    /// Loads `family` (the system's monospace font if empty) at `px`, with
    /// italic links in the same family.
    pub fn load(family: &str, px: f32) -> Result<Self, FontError> {
        let files = fonts::locate(family).ok_or_else(|| FontError::NotFound(family.into()))?;
        let regular = FontFace::load(&files.regular, px, files.options)?;
        let bold = files
            .bold
            .as_ref()
            .and_then(|file| FontFace::load(file, px, files.options).ok());
        let italic = TextStyle {
            italic: true,
            ..TextStyle::default()
        };
        let link = LinkFont::load(&files.family, px, italic)?;
        Ok(Self {
            family: files.family.clone(),
            regular,
            bold,
            info: link,
            files,
            px,
            base: (px, px),
            italic: None,
            bold_italic: None,
            sized: Vec::new(),
        })
    }

    /// Sets the text size and the link size.
    pub fn set_size(&mut self, px: f32, info_px: f32) {
        self.base = (px, info_px);
        self.resize(px, info_px);
    }

    /// Draws text at `scale` times the size set (1 for that size), as the
    /// zoomed-out canvas view does. The faces are resized in place, so a
    /// smaller size costs no more memory: only their glyph caches start
    /// over.
    pub fn zoom(&mut self, scale: f32) {
        let (px, info_px) = self.base;
        self.resize(px * scale, info_px * scale);
    }

    fn resize(&mut self, px: f32, info_px: f32) {
        // Headings' and overview titles' faces are kept while the size
        // is: the map sets it again every frame.
        if px != self.px {
            self.sized.clear();
        }
        self.regular.set_size(px);
        self.px = px;
        let faces = [&mut self.bold, &mut self.italic, &mut self.bold_italic];
        for face in faces.into_iter().flatten() {
            face.set_size(px);
        }
        self.info.set_size(info_px);
    }

    /// The font for `face` at `scale` times the current size, as a
    /// heading is drawn.
    pub fn face_at(&mut self, face: Face, scale: f32) -> &mut FontFace {
        if scale == 1.0 || face == Face::Info {
            return self.face(face);
        }
        let key = scale.to_bits();
        let found = self
            .sized
            .iter()
            .position(|(f, s, _)| *f == face && *s == key);
        let index = match found {
            Some(index) => index,
            None => {
                let base = self.face(face);
                let sized = base.at_size(base.px() * scale);
                self.sized.push((face, key, sized));
                self.sized.len() - 1
            }
        };
        &mut self.sized[index].2
    }

    /// The font for `face`.
    pub fn face(&mut self, face: Face) -> &mut FontFace {
        match face {
            Face::Regular => &mut self.regular,
            Face::Bold => self.title(),
            Face::Italic | Face::BoldItalic => {
                let bold = face == Face::BoldItalic;
                let slot = if bold {
                    &mut self.bold_italic
                } else {
                    &mut self.italic
                };
                if slot.is_none() {
                    *slot = slanted_face(&self.files, bold, self.px);
                }
                match slot {
                    Some(face) => face,
                    None => &mut self.regular,
                }
            }
            Face::Info => self.info.face_mut(),
        }
    }

    pub fn title(&mut self) -> &mut FontFace {
        self.bold.as_mut().unwrap_or(&mut self.regular)
    }
}

/// The italic (`bold`: bold italic) face of `files` at `px`: the family's
/// own, else its upright face slanted. `None` if it cannot be read.
fn slanted_face(files: &fonts::FamilyFiles, bold: bool, px: f32) -> Option<FontFace> {
    let (file, real) = files.face(bold, true);
    let face = FontFace::load(file, px, files.options).ok()?;
    Some(if real { face } else { face.slanted() })
}

/// Font-derived sizes, in physical pixels.
#[derive(Debug, Clone, Copy, Default)]
pub struct Metrics {
    scale: f32,
    /// Width of one monospace column.
    advance: f32,
    line_height: f32,
    ascent: f32,
    info_ascent: f32,
    info_line_height: f32,
    /// Width of one column of the (monospace) info face.
    info_advance: f32,
    /// Thickness of borders and info lines, in logical pixels.
    border: f32,
    /// The border style of each surface: notes, groups, chrome.
    borders: notegraph_core::settings::BorderThemes,
    /// The text size, in physical pixels.
    font_px: f32,
}

impl Metrics {
    pub fn new(fonts: &mut Fonts, scale: f32) -> Self {
        let font = &mut fonts.regular;
        Self {
            scale,
            advance: font.glyph('M').advance.max(1.0),
            line_height: font.line_height().round().max(1.0),
            ascent: font.ascent().round(),
            info_ascent: fonts.info.ascent(),
            info_line_height: fonts.info.line_height(),
            info_advance: fonts.info.face_mut().glyph('M').advance.max(1.0),
            border: BORDER_WIDTH,
            borders: notegraph_core::settings::BorderThemes::default(),
            font_px: font.px(),
        }
    }

    /// These metrics for text `t` times the size, as [`Fonts::zoom`]
    /// draws it; logical pixels scale with it.
    pub fn scaled(&self, t: f32) -> Self {
        Self {
            scale: self.scale * t,
            advance: self.advance * t,
            line_height: (self.line_height * t).round().max(1.0),
            ascent: (self.ascent * t).round(),
            info_ascent: (self.info_ascent * t).round(),
            info_line_height: (self.info_line_height * t).round().max(1.0),
            info_advance: self.info_advance * t,
            border: self.border,
            borders: self.borders,
            font_px: self.font_px * t,
        }
    }

    /// These metrics for text `t` times the size in the same layout, as a
    /// heading's rows are: logical pixels stay as they are.
    pub fn sized(&self, t: f32) -> Self {
        if t == 1.0 {
            return *self;
        }
        Self {
            scale: self.scale,
            ..self.scaled(t)
        }
    }

    /// The text size, in physical pixels.
    pub fn font_px(&self) -> f32 {
        self.font_px
    }

    /// Metrics for text laid out in the info face, as labels are: its
    /// columns, rows and baseline in place of the text face's.
    pub fn info_grid(&self) -> Self {
        Self {
            advance: self.info_advance,
            line_height: self.info_line_height.max(1.0),
            ascent: self.info_ascent,
            ..*self
        }
    }

    /// These metrics with borders and info lines `logical` pixels thick.
    pub fn with_border(self, logical: f32) -> Self {
        Self {
            border: logical,
            ..self
        }
    }

    /// These metrics with the chrome's border theme (the primary note's);
    /// notes and groups take theirs from their node's own field.
    pub fn with_borders(self, borders: notegraph_core::settings::BorderThemes) -> Self {
        Self { borders, ..self }
    }

    /// The border style of each surface: notes, groups, chrome.
    pub fn borders(&self) -> notegraph_core::settings::BorderThemes {
        self.borders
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

    pub fn info_ascent(&self) -> f32 {
        self.info_ascent
    }

    pub fn info_line_height(&self) -> f32 {
        self.info_line_height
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
        info_ascent: 15.0,
        info_line_height: 20.0,
        info_advance: 10.0,
        border: BORDER_WIDTH,
        borders: notegraph_core::settings::BorderThemes::default(),
        font_px: 16.0,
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

    /// Shrunk by `by` on every side.
    pub fn inset(&self, by: f32) -> Rect {
        Rect {
            x: self.x + by,
            y: self.y + by,
            w: self.w - 2.0 * by,
            h: self.h - 2.0 * by,
        }
    }

    /// Whether it has no area.
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    /// Its `(x, y, w, h)` in whole pixels, as [`Canvas`] takes them.
    pub fn outline(&self) -> (i32, i32, i32, i32) {
        (self.x as i32, self.y as i32, self.w as i32, self.h as i32)
    }

    pub fn fill(&self, canvas: &mut Canvas, color: Rgb) {
        let (x, y, w, h) = self.outline();
        canvas.fill_rect(x, y, w, h, color);
    }

    pub fn clip(&self, canvas: &mut Canvas) {
        let (x, y, w, h) = self.outline();
        canvas.set_clip(x, y, w, h);
    }

    /// The part of `self` inside `other`.
    pub(crate) fn intersect(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Rect {
            x,
            y,
            w: (self.right().min(other.right()) - x).max(0.0),
            h: (self.bottom().min(other.bottom()) - y).max(0.0),
        }
    }
}

/// The two panels that scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Main,
    /// The list of sections.
    Right,
    /// The expanded section's editor, whose bar runs beside it in the
    /// right panel's scrollbar column.
    Section,
}

/// Where each part sits in the window, left to right: the main panel and
/// its scrollbar, the gutter, then the right panel's scrollbar and the
/// right panel. Both scrollbars sit against the gutter.
/// While a section is expanded, a bar across the top holds its link's
/// label, bridging the two notes.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub top: Option<Rect>,
    pub main: Rect,
    pub main_bar: Rect,
    pub gutter: Rect,
    pub right: Option<Rect>,
    pub right_bar: Option<Rect>,
}

impl Layout {
    /// The layout for a window `width`×`height`, with a right panel or not,
    /// below a top bar `top` high (0 for none), with a gutter `columns`
    /// wide.
    pub fn new(
        width: f32,
        height: f32,
        right: bool,
        top: f32,
        columns: usize,
        m: &Metrics,
    ) -> Self {
        let bar_w = m.px(SCROLLBAR);
        let gutter_w = gutter_width(columns, m);
        let column = |x: f32, w: f32| Rect {
            x,
            y: top,
            w: w.max(0.0),
            h: (height - top).max(0.0),
        };
        let main_w = if right {
            ((width - 2.0 * bar_w - gutter_w).max(0.0) / 2.0).floor()
        } else {
            (width - bar_w - gutter_w).max(0.0)
        };
        let main = column(0.0, main_w);
        let main_bar = column(main.right(), bar_w);
        let gutter = column(main_bar.right(), gutter_w);
        let (right, right_bar) = if right {
            let bar = column(gutter.right(), bar_w.min(width - gutter.right()));
            (Some(column(bar.right(), width - bar.right())), Some(bar))
        } else {
            (None, None)
        };
        let top = (top > 0.0).then_some(Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: top,
        });
        Self {
            top,
            main,
            main_bar,
            gutter,
            right,
            right_bar,
        }
    }

    /// The right panel with its scrollbar column, which section headers
    /// run across from the gutter.
    fn right_full(&self) -> Option<Rect> {
        let right = self.right?;
        let bar_w = self.right_bar.map_or(0.0, |b| b.w);
        Some(Rect {
            x: right.x - bar_w,
            w: right.w + bar_w,
            ..right
        })
    }

    pub fn bar(&self, panel: Panel) -> Option<Rect> {
        match panel {
            Panel::Main => Some(self.main_bar),
            Panel::Right | Panel::Section => self.right_bar,
        }
    }
}

/// The gutter's width: [`GUTTER_COLUMNS`] columns, with a strip for an
/// info line on each side.
fn gutter_width(columns: usize, m: &Metrics) -> f32 {
    (columns as f32 * m.advance).round() + 2.0 * gutter_edge(m)
}

/// The strip at each side of the gutter that holds an info line, kept
/// clear of the marks and their buttons.
fn gutter_edge(m: &Metrics) -> f32 {
    info_line(m) + m.px(INFO_LINE_GAP).round()
}

/// The part of the gutter that marks paragraphs of `side`, inside the
/// edge strips: its left half for the main note, its right half for the
/// expanded section (split where the pointer picks a side); all of it for
/// `None` (nothing expanded).
fn gutter_part(gutter: Rect, side: Option<Side>, m: &Metrics) -> Rect {
    let edge = gutter_edge(m).min(gutter.w / 2.0);
    let inner = Rect {
        x: gutter.x + edge,
        w: gutter.w - 2.0 * edge,
        ..gutter
    };
    let middle = (gutter.x + gutter.w / 2.0).round();
    match side {
        None => inner,
        Some(Side::Main) => Rect {
            w: middle - inner.x,
            ..inner
        },
        Some(Side::Section) => Rect {
            x: middle,
            w: inner.right() - middle,
            ..inner
        },
    }
}

/// Where a mark is filled in the gutter: from the gutter's edge on its
/// side (both edges for a whole-gutter mark) across its columns.
fn mark_rect(layout: &Layout, mark: &Mark, m: &Metrics) -> Rect {
    let gutter = layout.gutter;
    let part = gutter_part(gutter, mark.side, m);
    let (x0, x1) = match mark.side {
        None => (gutter.x, gutter.right()),
        Some(Side::Main) => (gutter.x, part.right()),
        Some(Side::Section) => (part.x, gutter.right()),
    };
    Rect {
        x: x0,
        y: mark.top,
        w: x1 - x0,
        h: mark.bottom - mark.top,
    }
}

/// The scrollbar panels on the main side of the gutter, or the right
/// side.
fn bar_panels(main_side: bool) -> &'static [Panel] {
    if main_side {
        &[Panel::Main]
    } else {
        &[Panel::Right, Panel::Section]
    }
}

/// The span beside the text of `line` among `rows` (line, top, bottom):
/// its rows, or for the title (line 0) the whole note down to its last
/// line of text (blank lines in between are bridged, trailing ones left
/// out), clipped to `visible`.
fn text_spans(
    page: Option<&Page>,
    rows: &[(usize, f32, f32)],
    line: usize,
    visible: Rect,
) -> Vec<(f32, f32)> {
    let has_text = |line: usize| page.is_some_and(|p| !p.buffer().line(line).trim().is_empty());
    let mut own = rows.iter().filter(|r| {
        if line == 0 {
            has_text(r.0)
        } else {
            r.0 == line
        }
    });
    let Some(&(_, top, mut bottom)) = own.next() else {
        return Vec::new();
    };
    for &(_, _, b) in own {
        bottom = bottom.max(b);
    }
    let (top, bottom) = (top.max(visible.y), bottom.min(visible.bottom()));
    if bottom > top {
        vec![(top, bottom)]
    } else {
        Vec::new()
    }
}

/// A layout line on screen: its paragraph, top and bottom.
type Row = (usize, f32, f32);

/// How a stretch of the gutter's outline is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
    /// The focused main paragraph, or a hovered mark: dashes of selection
    /// and the note's edge.
    Selected,
    /// A paragraph with links, in the main note or a section: dashes of
    /// its link's color (info if it has none) and the note's edge.
    Linked,
    /// A colored note's stretch of the edge: solid in its color.
    Note,
}

/// `page`'s canvas color, if it has one.
fn note_color(scene: &Scene, page: &Page) -> Option<Rgb> {
    scene
        .theme
        .canvas_color(scene.page_color(page)?)
        .map(|c| c.0)
}

/// The canvas color of the first colored link at `line` of `page`.
pub(crate) fn paragraph_link_color(scene: &Scene, page: &NodeId, line: usize) -> Option<Rgb> {
    scene
        .document
        .links_at(page, line)
        .find_map(|l| link_color(scene, Some(LinkRef::Doc(l.id))))
}

/// `link`'s canvas color, if it has one. Inter-canvas edges have none.
fn link_color(scene: &Scene, link: Option<LinkRef>) -> Option<Rgb> {
    let color = scene.link_color(link?)?;
    scene.theme.canvas_color(color).map(|c| c.0)
}

/// A coloured stretch of the gutter's outline, from `top` to `bottom`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct EdgeSpan {
    top: f32,
    bottom: f32,
    kind: EdgeKind,
    /// The color its dashes or line take instead of the kind's own: a
    /// link's or note's canvas color.
    color: Option<Rgb>,
}

impl EdgeSpan {
    fn selected((top, bottom): (f32, f32)) -> Self {
        Self {
            top,
            bottom,
            kind: EdgeKind::Selected,
            color: None,
        }
    }

    fn linked((top, bottom): (f32, f32)) -> Self {
        Self {
            top,
            bottom,
            kind: EdgeKind::Linked,
            color: None,
        }
    }

    /// A stretch of a note colored `color`.
    fn note((top, bottom): (f32, f32), color: Rgb) -> Self {
        Self {
            top,
            bottom,
            kind: EdgeKind::Note,
            color: Some(color),
        }
    }

    fn colored(self, color: Option<Rgb>) -> Self {
        Self { color, ..self }
    }

    /// Which span shows where spans meet: a hover mark, then a linked
    /// paragraph, then a linked one in a link's color, then a note.
    fn rank(&self) -> (u8, bool) {
        let kind = match self.kind {
            EdgeKind::Selected => 0,
            EdgeKind::Linked => 1,
            EdgeKind::Note => 2,
        };
        (kind, self.color.is_some())
    }
}

/// Heights for stacked boxes sharing `space`, each wanting `(least,
/// natural)`: every box gets as much of its natural height as the space
/// allows, what a short box leaves going to the taller ones, and never
/// less than its least (the panel scrolls instead).
fn fill_heights(wants: &[(f32, f32)], space: f32) -> Vec<f32> {
    let mut heights: Vec<f32> = wants.iter().map(|w| w.0).collect();
    let mut open: Vec<usize> = (0..wants.len())
        .filter(|&i| wants[i].1 > wants[i].0)
        .collect();
    let mut left = space - heights.iter().sum::<f32>();
    while left > 0.5 && !open.is_empty() {
        let share = left / open.len() as f32;
        let mut still = Vec::new();
        for &i in &open {
            let grow = share.min(wants[i].1 - heights[i]);
            heights[i] += grow;
            left -= grow;
            if heights[i] < wants[i].1 {
                still.push(i);
            }
        }
        open = still;
    }
    heights.iter().map(|h| h.floor()).collect()
}

/// Width of a label box `columns` wide, frame included.
fn label_width(columns: usize, m: &Metrics) -> f32 {
    columns as f32 * m.info_advance + 2.0 * m.px(LABEL_PAD)
}

/// Height of a section header or the top bar, holding a label box
/// `label_h` high (0 for none).
fn bar_height(label_h: f32, m: &Metrics) -> f32 {
    let single = m.line_height.max(m.info_line_height) + 2.0 * m.px(LABEL_PAD);
    (label_h.max(single) + 2.0 * m.px(BAR_MARGIN)).round()
}

/// Thickness of a border; see [`BORDER_WIDTH`].
pub(crate) fn border_width(m: &Metrics) -> f32 {
    m.px(m.border).max(1.0).round()
}

/// How far the outline's corners reach from where two edges meet: closer
/// than this, two parts of the surface are joined rather than outlined
/// apart.
fn outline_reach(m: &Metrics) -> f32 {
    m.px(CORNER_RADIUS).round() + border_width(m)
}

/// Thickness of the info line beside a linked paragraph.
fn info_line(m: &Metrics) -> f32 {
    border_width(m)
}

/// The most columns a label box in a header `width` wide may take: half
/// of it, leaving the rest to the title.
fn header_label_columns(width: f32, m: &Metrics) -> usize {
    let usable = (width - 2.0 * m.px(SECTION_PAD)) / m.info_advance;
    (usable.max(0.0) / 2.0) as usize
}

/// Wrap width in columns for text `pad` pixels inside `rect`: up to
/// [`WRAP_COLUMNS`], narrower if the space is too small.
fn columns(rect: Rect, pad: f32, m: &Metrics) -> usize {
    let usable = rect.w - 2.0 * pad;
    let fit = (usable / m.advance).floor().max(0.0) as usize;
    fit.clamp(MIN_COLUMNS, WRAP_COLUMNS)
}

/// A page laid out for editing: the title after room for its `# `, then
/// the paragraphs with gaps between them, a heading's or list item's
/// wrapped rows hanging under its text. A table's rows are stacked with
/// no gaps and never wrap; one too wide is scrolled sideways to keep the
/// cursor in view while it is in the table.
pub fn page_layout(page: &Page, columns: usize, m: &Metrics) -> TextLayout {
    note_layout(page, columns, m, None, None)
}

/// What a summary of a note shows, as the zoomed-out canvas view draws
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// The most rows of each paragraph shown, cut with a `…` where more
    /// do not fit.
    pub rows: usize,
    /// Lines from this one on are left out (the title never is).
    pub shown: usize,
    /// How much larger than a first-level heading the title is drawn.
    pub title: f32,
    /// The most rows of the title shown, if limited.
    pub title_rows: Option<usize>,
}

/// A page as the canvas view's overview shows it: its title on one row,
/// then `rows` rows of its body: a row of each of its first paragraphs,
/// or, with fewer paragraphs than that, more rows of the first ones.
/// Each is cut with a `…` where more does not fit.
pub fn overview_layout(page: &Page, columns: usize, rows: usize, m: &Metrics) -> TextLayout {
    let summary = Summary {
        rows: usize::MAX,
        shown: usize::MAX,
        title: 1.0,
        title_rows: Some(1),
    };
    let all = note_layout(page, columns, m, Some(summary), None);
    let body: Vec<_> = all
        .lines
        .iter()
        .skip(1)
        .filter(|l| l.bottom > l.top)
        .take(rows)
        .map(|l| (l.line, l.rows.len()))
        .collect();
    // A row each, then the rows left over to the first paragraphs, as
    // many as they have.
    let mut limits = vec![0; page.buffer().line_count()];
    let mut left = rows.saturating_sub(body.len());
    for &(line, wrapped) in &body {
        let more = left.min(wrapped.saturating_sub(1));
        limits[line] = 1 + more;
        left -= more;
    }
    note_layout(page, columns, m, Some(summary), Some(&limits))
}

/// The sizes, against a first-level heading, an overview note's title
/// is tried at, largest first: few, so few sizes of font are kept.
pub const OVERVIEW_TITLE_SIZES: [f32; 7] = [4.0, 3.2, 2.5, 2.0, 1.6, 1.25, 1.0];

/// `page` as the canvas view's overview shows it: its title alone, at the
/// largest of [`OVERVIEW_TITLE_SIZES`] whose words each fit on a row of
/// `columns` and whose rows all fit in `height`; at the smallest, as many
/// rows as fit, cut with a `…`.
pub fn overview_title_layout(
    document: &Document,
    page: &Page,
    columns: usize,
    height: f32,
    m: &Metrics,
) -> TextLayout {
    if let Some(stand_in) = hint_page(document, page) {
        return overview_title_layout(document, &stand_in, columns, height, m);
    }
    // Words, after the title's `# `, are never broken while a smaller
    // size would keep them whole.
    let longest_word = page
        .title()
        .split_whitespace()
        .map(|w| w.chars().count())
        .max()
        .unwrap_or(0)
        + Page::indent(0);
    let layout = |title: f32, title_rows: Option<usize>| {
        let summary = Summary {
            rows: usize::MAX,
            shown: 1,
            title,
            title_rows,
        };
        note_layout(page, columns, m, Some(summary), None)
    };
    for &size in &OVERVIEW_TITLE_SIZES {
        // The title is a first-level heading: its columns shrink by both.
        let scale = heading_size(1).unwrap_or(1.0) * size;
        if longest_word as f32 * scale > columns as f32 {
            continue;
        }
        let text = layout(size, None);
        if text.height <= height {
            return text;
        }
    }
    let smallest = OVERVIEW_TITLE_SIZES[OVERVIEW_TITLE_SIZES.len() - 1];
    let row = layout(smallest, Some(1)).height.max(1.0);
    let rows = ((height / row).floor() as usize).max(1);
    layout(smallest, Some(rows))
}

/// `page` laid out to edit, or as a `summary`; `limits`, if given, are
/// the most rows each paragraph shows, none leaving it out.
fn note_layout(
    page: &Page,
    columns: usize,
    m: &Metrics,
    summary: Option<Summary>,
    limits: Option<&[usize]>,
) -> TextLayout {
    let title_only = summary.is_some_and(|s| s.shown <= 1);
    let cursor = page.cursor();
    let cursor_table = page.table_at(cursor.line);
    TextLayout::new(page.buffer(), columns, m, |line| {
        let table = page.table_at(line);
        let unwrapped = match &table {
            Some(t) if summary.is_none() && cursor_table.as_ref() == Some(t) => Some(cursor.col),
            Some(_) => Some(0),
            None => None,
        };
        let gap = match line {
            0 if title_only => 0.0,
            0 => TITLE_GAP,
            _ if summary.is_none() && page.log().is_some() && line + 1 == page.body_start() => {
                HEADER_GAP
            }
            _ if table.is_some_and(|t| line + 1 < t.end) => 0.0,
            _ => PARAGRAPH_GAP,
        };
        let paragraph =
            (line > 0 && unwrapped.is_none()).then(|| markdown::parse(page.buffer().line(line)));
        // The title is the note's first heading.
        let level = match &paragraph {
            _ if line == 0 => 1,
            Some(markdown::Paragraph {
                block: markdown::Block::Heading(level),
                ..
            }) => *level,
            _ => 0,
        };
        LineSpec {
            inset: Inset {
                at: 0,
                columns: Page::indent(line),
            },
            hang: paragraph.map_or(0, |p| p.hang),
            gap: m.px(gap),
            unwrapped,
            hidden: summary.is_some_and(|s| {
                line > 0
                    && (line >= s.shown
                        || page.buffer().line(line).trim().is_empty()
                        || limits.is_some_and(|l| l[line] == 0))
            }),
            max_rows: match summary {
                Some(s) if line == 0 => s.title_rows,
                _ if limits.is_some() => limits.map(|l| l[line]),
                Some(s) => Some(s.rows),
                None => None,
            },
            size: match summary {
                Some(s) if line == 0 => heading_size(level).map(|size| size * s.title),
                _ => heading_size(level),
            },
        }
    })
}

/// How much larger than the text a heading of `level` is drawn (the
/// title is a first-level one); `None` for the text's own size.
pub(crate) fn heading_size(level: u8) -> Option<f32> {
    match level {
        1 => Some(1.5),
        2 => Some(1.3),
        3 => Some(1.15),
        _ => None,
    }
}

/// A link label laid out in a box: at least [`LABEL_MIN_COLUMNS`] wide,
/// wrapping after `max_columns` (at most [`LABEL_MAX_COLUMNS`]).
fn label_layout(buffer: &TextBuffer, max_columns: usize, m: &Metrics) -> (TextLayout, usize) {
    let max = max_columns.clamp(LABEL_MIN_COLUMNS, LABEL_MAX_COLUMNS);
    let layout = TextLayout::new(buffer, max, &m.info_grid(), |_| LineSpec::default());
    let longest = wrap(buffer.line(0), max)
        .iter()
        .map(|row| row.len())
        .max()
        .unwrap_or(0);
    // One column more than the text, so the cursor fits after it.
    let columns = (longest + 1).clamp(LABEL_MIN_COLUMNS, max);
    (layout, columns)
}

/// The size of a label box for `buffer`, at most `max_columns` wide.
fn label_box(buffer: &TextBuffer, max_columns: usize, m: &Metrics) -> (TextLayout, f32, f32) {
    let (text, columns) = label_layout(buffer, max_columns, m);
    let h = (text.height + 2.0 * m.px(LABEL_PAD)).round();
    (text, label_width(columns, m), h)
}

/// The two places a page can be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The main panel, showing the primary page.
    Primary,
    /// The expanded section of the right panel.
    Section,
}

/// The notes either side of the gutter while a section is expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The main note, on the gutter's left.
    Main,
    /// The expanded section's note, on its right.
    Section,
}

/// A link a section, label box or hit refers to: one of the open file's
/// links, or an inter-canvas edge by its id in `link_edges`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkRef {
    Doc(LinkId),
    Edge(String),
}

impl LinkRef {
    /// The document link, if this is one.
    pub fn doc(&self) -> Option<LinkId> {
        match self {
            LinkRef::Doc(id) => Some(*id),
            LinkRef::Edge(_) => None,
        }
    }
}

/// What has keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Pane(Pane),
    /// The label box of a link.
    Label(LinkRef),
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
    /// The gutter beside paragraph `line` of `side`'s note. With nothing
    /// expanded (always the main side), a click adds a link to it; with a
    /// section expanded, a click moves the expanded link's end on that
    /// side there, or removes the link if it already ends there.
    Band {
        side: Side,
        line: usize,
    },
    /// Section `index` of the right panel, outside its editor if it is
    /// expanded.
    Section(usize),
    /// A text position in a link's label box.
    Label {
        link: LinkRef,
        cursor: Cursor,
    },
    Scrollbar(Panel, BarPart),
    /// The pin link in section `index`'s header: expands it, pinned.
    Pin(usize),
    /// A link in a stack's header.
    Stack(Stack, StackLink),
    /// The pin (or unpin) link in the top bar: pins the expanded section,
    /// or closes it if it is pinned.
    TogglePin,
    /// Title completion option `index`, below the focused note's title.
    Completion(usize),
    Nothing,
}

/// The links in a stack's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackLink {
    /// `hide` or `show`: hides the stack's sections, or shows them.
    Open,
    /// `even` or `main`: switches how the stack's sections share it.
    Split,
    /// `focus` or `share`: gives the stack the main share of the panel,
    /// or shares it evenly. Only while both stacks show.
    Focus,
}

/// The expanded section: its note and the link it shows. The link may
/// since be gone: the note stays open until Esc, and its ends are kept
/// so a click in the gutter can link it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    pub page: NodeId,
    pub link: Option<LinkId>,
    /// The link's end in the main note: the paragraph the right panel
    /// is about while the section is expanded.
    pub main_line: usize,
    /// The link's end in `page`.
    pub line: usize,
    /// Pinned open: clicking the main panel or Esc leaves it open; only
    /// its unpin link closes it.
    pub pinned: bool,
    /// The stack it was expanded from: a note can be in both.
    pub stack: Stack,
}

/// What a section of the right panel shows: paragraph `line` of `page`,
/// and the link to it (none for an expanded note whose link was
/// removed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub link: Option<LinkRef>,
    pub page: NodeId,
    pub line: usize,
    /// The stack it is in.
    pub stack: Stack,
}

/// The label being edited, which is drawn instead of the stored one.
#[derive(Debug, Clone)]
pub struct LabelEdit<'a> {
    pub link: LinkRef,
    pub buffer: &'a TextBuffer,
}

/// The state needed to lay out a window.
#[derive(Clone)]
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
    /// The editor's focus mode: with it on, the chrome (gutter, panels,
    /// scrollbars) is hidden and the text column is centred.
    pub focus_mode: FocusMode,
    /// A main paragraph to mark in the gutter: the one a link is being
    /// added to.
    pub highlight: Option<usize>,
    pub label_edit: Option<LabelEdit<'a>>,
    /// Dim the focused editor's paragraphs other than the cursor's.
    pub dim_others: bool,
    /// The map's notes at full size, in percent of the window: their
    /// width, and the most they are tall.
    pub note_size: (f32, f32),
    /// Show the hint and help in the right panel while it has no
    /// sections; else it is left blank.
    pub panel_help: bool,
    /// The active key chord overrides, for the help's key list.
    pub keys: &'a notegraph_core::settings::KeyBindings,
    /// The log note shortcuts, for the help's key list.
    pub run_keys: &'a crate::help::RunKeys,
    /// How many sections the right panel shows in full; more are shown
    /// as titlebars only.
    pub max_visible_sections: usize,
    /// The sections expanded so far, most recent first: in overflow the
    /// linked stack orders by this.
    pub section_stack: &'a [(NodeId, usize)],
    /// The right panel's viewing mode: which of its two stacks show, and
    /// how.
    pub stacks: Stacks,
    /// The vim mode's letter (N, I or V), which shapes the editors'
    /// cursor; `None` without vim keys.
    pub vim: Option<char>,
    /// The map's background texture.
    pub wallpaper: notegraph_core::settings::Wallpaper,
    /// A color shown in place of a note's or link's own while it is
    /// hovered in the right-click menu.
    pub recolor: Option<Recolor<'a>>,
    /// A background shown inside a group (`None`: the map's) in place of
    /// its own while it is chosen in its picker.
    pub group_background: Option<(&'a NodeId, Option<notegraph_core::settings::Wallpaper>)>,
    /// Notes pinned on the map's screen, wherever it pans or zooms.
    pub pins: &'a [notegraph_core::session::Pin],
    /// The open file's own name, for its box in the canvas overview.
    pub current_file: &'a str,
    /// The canvas files linked to the open one, loaded for the canvas
    /// overview.
    pub canvases: &'a [crate::graph::LoadedCanvas],
    /// The open file's full path, which names it in inter-canvas links.
    pub current_path: &'a str,
    /// The open file's links to notes of other canvas files.
    pub link_edges: &'a [notegraph_core::multicanvas::LinkEdge],
    /// Where each canvas sits in the grid of canvases, as arranged by
    /// hand (see [`notegraph_core::multicanvas::slots`]).
    pub canvas_slots: &'a [notegraph_core::multicanvas::CanvasSlot],
    /// Other notes' titles offered below the focused note's title while
    /// it is typed (see [`TitleCompletion`]).
    pub completion: Option<&'a TitleCompletion>,
    /// A title for the bar across the top while no section is expanded,
    /// such as "Scratch pad" while a scratch note is jotted; `None` for
    /// no bar.
    pub banner: Option<&'a str>,
}

/// A note's or link's color as previewed: `color` (a canvas preset, or
/// none) in place of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recolor<'a> {
    pub page: Option<&'a NodeId>,
    pub link: Option<LinkId>,
    /// A group's color, previewed when neither page nor link is given.
    pub group: Option<&'a NodeId>,
    pub color: Option<&'static str>,
}

/// The canvas presets' names, for [`Recolor::color`].
pub const PRESETS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];

impl Scene<'_> {
    /// `page`'s color as shown: its own, or the one previewed for it.
    pub fn page_color<'s>(&'s self, page: &'s Page) -> Option<&'s str> {
        match self.recolor {
            Some(r) if r.page == Some(page.id()) => r.color,
            _ => page.color(),
        }
    }

    /// `group`'s color as shown: its own, or the one previewed for it.
    pub fn group_color<'s>(&'s self, group: &'s Group) -> Option<&'s str> {
        match self.recolor {
            Some(r) if r.group == Some(&group.id) => r.color,
            _ => group.color.as_deref(),
        }
    }

    /// The background shown inside `group`, if not the map's: its own,
    /// or the one previewed for it.
    pub fn group_background(&self, group: &Group) -> Option<notegraph_core::settings::Wallpaper> {
        match self.group_background {
            Some((id, wallpaper)) if *id == group.id => wallpaper,
            _ => group.background,
        }
    }

    /// Where `note` is pinned on the map's screen, if it is: its top left
    /// corner, in pixels.
    pub fn pinned_at(&self, note: &NodeId) -> Option<(f32, f32)> {
        let pin = self.pins.iter().find(|p| p.note == *note)?;
        Some((
            (pin.at.0 as f32 * self.width).round(),
            (pin.at.1 as f32 * self.height).round(),
        ))
    }

    /// `link`'s color as shown: its own, or the one previewed for it.
    /// Inter-canvas edges have no color of their own.
    pub fn link_color(&self, link: LinkRef) -> Option<&str> {
        match link {
            LinkRef::Edge(_) => None,
            LinkRef::Doc(id) => match self.recolor {
                Some(r) if r.page.is_none() && r.link == Some(id) => r.color,
                _ => self.document.link(id)?.color.as_deref(),
            },
        }
    }

    /// The page `id` in the open file or in a linked canvas.
    pub fn page_any(&self, id: &NodeId) -> Option<&Page> {
        self.document.page(id).or_else(|| {
            self.canvases
                .iter()
                .find_map(|c| c.canvas.document.page(id))
        })
    }

    /// The inter-canvas edge `id`, in the open file's or a linked
    /// canvas's `link_edges`.
    pub fn edge(&self, id: &str) -> Option<&notegraph_core::multicanvas::LinkEdge> {
        self.link_edges
            .iter()
            .chain(
                self.canvases
                    .iter()
                    .flat_map(|c| c.canvas.link_edges.iter()),
            )
            .find(|e| e.id == id)
    }

    /// The inter-canvas links touching paragraph `line` of `page` in this
    /// file, one section each, as the document's own connections are.
    pub fn cross_connections(&self, page: &NodeId, line: usize) -> Vec<Shown> {
        let mut seen = std::collections::HashSet::new();
        let lists = std::iter::once(self.link_edges)
            .chain(self.canvases.iter().map(|c| &c.canvas.link_edges[..]));
        let mut shown = Vec::new();
        for edge in lists.flatten() {
            if !seen.insert(edge.id.as_str()) {
                continue;
            }
            for (here, there) in [(&edge.from, &edge.to), (&edge.to, &edge.from)] {
                if here.file == self.current_path
                    && here.note == *page
                    && (here.line == line || here.line == 0)
                    && there.file != self.current_path
                {
                    shown.push(Shown {
                        link: Some(LinkRef::Edge(edge.id.clone())),
                        page: there.note.clone(),
                        line: there.line,
                        stack: Stack::Linked,
                    });
                }
            }
        }
        shown
    }

    /// The whole window, as a rectangle.
    pub fn window(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.height,
        }
    }

    pub fn primary(&self) -> Option<&Page> {
        self.workspace
            .primary()
            .and_then(|id| self.document.page(id))
    }

    /// The main paragraph the right panel is about: the expanded link's
    /// main end, else the cursor's line.
    pub fn current_line(&self) -> usize {
        match self.expanded {
            Some(expanded) => expanded.main_line,
            None => self.primary().map_or(0, |p| p.cursor().line),
        }
    }

    /// What the current paragraph is connected to, one section each.
    pub fn connections(&self) -> Vec<Connection> {
        match self.primary() {
            Some(page) => self.document.connections(page.id(), self.current_line()),
            None => Vec::new(),
        }
    }

    /// What the right panel's sections show, stack by stack: the
    /// recent stack's (the notes edited most recently besides the main
    /// one, most recent first, from their titles), then the linked
    /// stack's (the connections, the inter-canvas links, then the
    /// expanded note if it is no longer one of them). A hidden stack's
    /// sections are left out.
    pub fn shown(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        for stack in Stack::ALL {
            if self.stacks.is_open(stack) {
                shown.extend(self.stack_entries(stack));
            }
        }
        shown
    }

    /// The sections `stack` holds, whether it shows or not.
    pub fn stack_entries(&self, stack: Stack) -> Vec<Shown> {
        let mut shown: Vec<Shown> = match stack {
            Stack::Recent => self
                .workspace
                .edited()
                .iter()
                .filter(|id| {
                    Some(*id) != self.workspace.primary() && self.document.page(id).is_some()
                })
                .take(RECENT_NOTES)
                .map(|id| Shown {
                    link: None,
                    page: id.clone(),
                    line: 0,
                    stack,
                })
                .collect(),
            Stack::Linked => {
                let mut shown: Vec<Shown> = self
                    .connections()
                    .into_iter()
                    .map(|c| Shown {
                        link: Some(LinkRef::Doc(c.link)),
                        page: c.page,
                        line: c.line,
                        stack,
                    })
                    .collect();
                if let Some(page) = self.primary() {
                    shown.extend(self.cross_connections(page.id(), self.current_line()));
                }
                shown
            }
        };
        if let Some(expanded) = self.expanded.filter(|e| e.stack == stack) {
            let listed = shown.iter().any(|s| s.page == expanded.page);
            if self.document.page(&expanded.page).is_some() && !listed {
                shown.push(Shown {
                    link: None,
                    page: expanded.page.clone(),
                    line: expanded.line,
                    stack,
                });
            }
        }
        shown
    }

    /// Whether there is a right panel: with other notes in the file, or
    /// a link to a note of another (as a lone scratch note has).
    fn has_right_panel(&self) -> bool {
        self.document.pages().len() > 1
            || self.primary().is_some_and(|p| {
                !self
                    .cross_connections(p.id(), self.current_line())
                    .is_empty()
            })
    }

    /// The text of `link`'s label, as being edited if it is.
    pub fn label_buffer(&self, link: LinkRef) -> TextBuffer {
        match &self.label_edit {
            Some(edit) if edit.link == link => edit.buffer.clone(),
            _ => {
                let text = match &link {
                    LinkRef::Doc(id) => self.document.link(*id).map_or("", |l| &l.label),
                    LinkRef::Edge(id) => self.edge(id).map_or("", |e| &e.label),
                };
                TextBuffer::from_text(text)
            }
        }
    }

    /// The expanded section's link, while it exists.
    pub fn expanded_link(&self) -> Option<LinkId> {
        let link = self.expanded?.link?;
        self.document.link(link).map(|_| link)
    }

    /// The most columns the top bar's label box may take.
    fn top_label_columns(&self) -> usize {
        ((self.width / self.metrics.info_advance) as usize).saturating_sub(4)
    }

    fn layout(&self) -> Layout {
        let m = self.metrics;
        let top = match (self.expanded, self.expanded_link()) {
            (Some(_), Some(link)) => {
                let buffer = self.label_buffer(LinkRef::Doc(link));
                bar_height(label_box(&buffer, self.top_label_columns(), m).2, m)
            }
            (Some(_), None) => bar_height(0.0, m),
            (None, _) if self.banner.is_some() => bar_height(0.0, m),
            _ => 0.0,
        };
        let columns = match self.expanded {
            Some(_) => EXPANDED_GUTTER_COLUMNS,
            None => GUTTER_COLUMNS,
        };
        Layout::new(
            self.width,
            self.height,
            self.has_right_panel(),
            top,
            columns,
            m,
        )
    }

    /// Position of the expanded section among the sections: the one for
    /// its link, else the first showing its note.
    pub(crate) fn expanded_section(&self) -> Option<usize> {
        let expanded = self.expanded?;
        let shown = self.shown();
        let ours = |s: &Shown| s.stack == expanded.stack;
        let by_link = expanded.link.and_then(|link| {
            shown
                .iter()
                .position(|s| ours(s) && s.link == Some(LinkRef::Doc(link)))
        });
        by_link.or_else(|| {
            shown
                .iter()
                .position(|s| ours(s) && s.page == expanded.page)
        })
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

/// A section of the right panel on screen. The expanded one has no
/// header: its label is in the top bar.
#[derive(Debug, Clone)]
struct SectionBox {
    /// Its place among the shown sections, which hits name it by.
    index: usize,
    shown: Shown,
    rect: Rect,
    header: Rect,
    body: Rect,
    expanded: bool,
}

/// How a stack's sections want to share it: the first `visible` show a
/// body, each wanting `(least, natural)` header included, and the rest
/// are titlebars `titlebars` tall together.
struct StackPlan {
    visible: usize,
    wants: Vec<(f32, f32)>,
    titlebars: f32,
}

/// A stack's header in the right panel: a caption on the background
/// with its name and how many notes it holds, then its links.
#[derive(Debug, Clone)]
struct StackBox {
    stack: Stack,
    count: usize,
    header: Rect,
}

/// A link's label box: in its section's header, or in the top bar.
#[derive(Debug, Clone)]
struct LabelBox {
    link: LinkRef,
    rect: Rect,
    layout: TextLayout,
    buffer: TextBuffer,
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

/// A paragraph's span on screen, gaps included, and the top of its first
/// row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    line: usize,
    top: f32,
    bottom: f32,
    row: f32,
}

/// A marked part of the gutter beside paragraphs of one side (or, with
/// nothing expanded, all of it), with the text of a button in it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mark {
    side: Option<Side>,
    top: f32,
    bottom: f32,
    /// The button's text and the top of its row.
    button: Option<(&'static str, f32)>,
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
    pub(crate) fn new(track: Rect, scroll: f32, range: f32, view: f32, m: &Metrics) -> Self {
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

    /// The thumb as drawn: within `reach` of an end of the track, it is
    /// drawn reaching it, so it never leaves a sliver of track (too thin
    /// to outline) between it and whatever lies beyond.
    fn drawn_thumb(&self, reach: f32) -> Rect {
        let mut thumb = self.thumb;
        if thumb.y - self.track.y < reach {
            thumb.h += thumb.y - self.track.y;
            thumb.y = self.track.y;
        }
        if self.track.bottom() - thumb.bottom() < reach {
            thumb.h = self.track.bottom() - thumb.y;
        }
        thumb
    }

    pub(crate) fn part_at(&self, y: f32) -> BarPart {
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
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// focused editor so the cursor is visible.
    pub follow_cursor: bool,
    /// Set by vim's `G`: the next draw scrolls the main panel so the
    /// cursor's row is halfway down it.
    pub centre_cursor: bool,
    /// A link whose section the next draw scrolls into view.
    pub reveal: Option<LinkId>,
    /// The pin links as last drawn: their width depends on the info font,
    /// so they are hit-tested where they were drawn.
    pins: Vec<(Hit, Rect)>,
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

    /// The header height of a collapsed section in a panel `width` wide:
    /// one row, or more for a label that wraps.
    fn header_height(scene: &Scene, shown: &Shown, width: f32) -> f32 {
        let m = scene.metrics;
        let label_h = shown.link.clone().map_or(0.0, |link| {
            let buffer = scene.label_buffer(link);
            label_box(&buffer, header_label_columns(width, m), m).2
        });
        bar_height(label_h, m)
    }

    /// The body heights of a collapsed section: the least it shows (its
    /// linked paragraph) and all of its note below the title.
    fn body_heights(scene: &Scene, shown: &Shown, panel: Rect) -> (f32, f32) {
        let m = scene.metrics;
        let Some(page) = scene.page_any(&shown.page) else {
            return (0.0, 0.0);
        };
        let pad = 2.0 * m.px(SECTION_PAD);
        let text = page_layout(page, columns(panel, m.px(SECTION_PAD), m), m);
        let natural = text
            .lines
            .get(1)
            .map_or(0.0, |first| text.height - first.top + pad);
        let least = match text.lines.get(shown.line) {
            Some(l) if shown.line > 0 => l.bottom - l.top + pad,
            _ => natural.min(m.line_height + pad),
        };
        (least, natural)
    }

    /// The sections in the right panel, in screen order; see
    /// [`Screen::panel_boxes`].
    fn sections(&self, scene: &Scene, layout: &Layout) -> Vec<SectionBox> {
        self.panel_boxes(scene, layout).1
    }

    /// The order `stack`'s sections show in, as indices into `shown`: the
    /// recent stack's most recently edited first, so the most recent
    /// note is its main section; the linked stack's in overflow (more
    /// sections than may show in full) like a stack, the most recently
    /// expanded first and the never-expanded ones after, in their
    /// original order. The expanded section goes first in its stack.
    fn stack_order(scene: &Scene, shown: &[Shown], stack: Stack) -> Vec<usize> {
        let mut order: Vec<usize> = (0..shown.len())
            .filter(|&i| shown[i].stack == stack)
            .collect();
        let max = scene.max_visible_sections.max(1);
        if stack == Stack::Linked && order.len() > max {
            let mut rest = order.clone();
            let mut stacked = Vec::new();
            for (page, line) in scene.section_stack {
                if let Some(at) = rest
                    .iter()
                    .position(|&i| shown[i].page == *page && shown[i].line == *line)
                {
                    stacked.push(rest.remove(at));
                }
            }
            stacked.extend(rest);
            order = stacked;
        }
        if let Some(e) = scene.expanded_section() {
            if let Some(at) = order.iter().position(|&i| i == e) {
                let first = order.remove(at);
                order.insert(0, first);
            }
        }
        order
    }

    /// The right panel's stacks and sections, top to bottom and centred:
    /// while either stack holds a note, each has a header, then (unless
    /// it is hidden) its sections. The expanded section goes first in its stack
    /// and fills what every header leaves. Otherwise the stacks share the
    /// panel as [`Stacks::share`] says, and within a stack only the first
    /// `max_visible_sections` show a body, the rest being titlebars only;
    /// those shown in full split the stack evenly, or with the first as
    /// the main one.
    fn panel_boxes(&self, scene: &Scene, layout: &Layout) -> (Vec<StackBox>, Vec<SectionBox>) {
        let (Some(panel), Some(full)) = (layout.right, layout.right_full()) else {
            return (Vec::new(), Vec::new());
        };
        let m = scene.metrics;
        let headed: Vec<(Stack, usize)> = Stack::ALL
            .into_iter()
            .map(|stack| (stack, scene.stack_entries(stack).len()))
            .collect();
        if headed.iter().all(|&(_, count)| count == 0) {
            return (Vec::new(), Vec::new());
        }
        let shown = scene.shown();
        let expanded = scene.expanded_section();
        let stack_h = bar_height(0.0, m);
        let orders: Vec<Vec<usize>> = headed
            .iter()
            .map(|&(stack, _)| Self::stack_order(scene, &shown, stack))
            .collect();
        let mut heights: Vec<f32> = vec![0.0; shown.len()];
        let mut headers: Vec<f32> = vec![0.0; shown.len()];
        for (i, s) in shown.iter().enumerate() {
            if expanded != Some(i) {
                headers[i] = Self::header_height(scene, s, panel.w);
            }
        }
        let chrome = headed.len() as f32 * stack_h;
        if let Some(e) = expanded {
            let others: f32 = headers.iter().sum();
            let least = MIN_EXPANDED_ROWS * m.line_height + 2.0 * m.px(SECTION_PAD);
            heights.copy_from_slice(&headers);
            heights[e] = (panel.h - chrome - others).max(least);
        } else {
            let max = scene.max_visible_sections.max(1);
            // Per stack: the sections shown in full, what each wants,
            // and the height of the titlebars after them.
            let plans: Vec<StackPlan> = orders
                .iter()
                .map(|order| {
                    let visible = order.len().min(max);
                    let titlebars: f32 = order[visible..].iter().map(|&i| headers[i]).sum();
                    let wants = order[..visible]
                        .iter()
                        .map(|&i| {
                            let (least, natural) = Self::body_heights(scene, &shown[i], panel);
                            (headers[i] + least, headers[i] + natural.max(least))
                        })
                        .collect();
                    StackPlan {
                        visible,
                        wants,
                        titlebars,
                    }
                })
                .collect();
            let mut stack_wants = [None, None];
            for ((&(stack, _), order), plan) in headed.iter().zip(&orders).zip(&plans) {
                let StackPlan {
                    visible,
                    wants,
                    titlebars,
                } = plan;
                if order.is_empty() {
                    continue;
                }
                let least: f32 = wants.iter().map(|w| w.0).sum::<f32>() + titlebars;
                // A main section takes all its stack is given.
                let natural = if scene.stacks.get(stack).split == Split::Main && *visible > 1 {
                    f32::INFINITY
                } else {
                    wants.iter().map(|w| w.1).sum::<f32>() + titlebars
                };
                stack_wants[stack as usize] = Some((least, natural));
            }
            let space = (panel.h - chrome).max(0.0);
            let shares = scene.stacks.share(stack_wants, space);
            for ((&(stack, _), order), plan) in headed.iter().zip(&orders).zip(plans) {
                let StackPlan {
                    visible,
                    wants,
                    titlebars,
                } = plan;
                for &i in order {
                    heights[i] = headers[i];
                }
                if visible == 0 {
                    continue;
                }
                let room = (shares[stack as usize] - titlebars).max(0.0);
                let filled = if scene.stacks.get(stack).split == Split::Main && visible > 1 {
                    // The first is the main section: the rest share a
                    // third and the first takes all that is left.
                    let mut wants = wants;
                    wants[0].1 = room;
                    let mut rest = fill_heights(&wants[1..], room / 3.0);
                    let mut first = fill_heights(&wants[..1], room - rest.iter().sum::<f32>());
                    first.append(&mut rest);
                    first
                } else {
                    fill_heights(&wants, room)
                };
                for (&i, h) in order.iter().zip(filled) {
                    heights[i] = h;
                }
            }
        }
        let total: f32 = chrome + orders.iter().flatten().map(|&i| heights[i]).sum::<f32>();
        // Centred, unless that would leave a gap above too thin to
        // outline: then from the top.
        let free = (panel.h - total).max(0.0);
        let above = if free / 2.0 < outline_reach(m) {
            0.0
        } else {
            (free / 2.0).round()
        };
        let mut y = panel.y + above - self.right_scroll;
        let mut stacks = Vec::new();
        let mut sections = Vec::new();
        for (&(stack, count), order) in headed.iter().zip(&orders) {
            stacks.push(StackBox {
                stack,
                count,
                header: Rect {
                    x: full.x,
                    y: y.round(),
                    w: full.w,
                    h: stack_h,
                },
            });
            y += stack_h;
            for &i in order {
                let (h, header) = (heights[i], headers[i]);
                let rect = Rect {
                    x: panel.x,
                    y: y.round(),
                    w: panel.w,
                    h: h.round(),
                };
                y += h;
                sections.push(SectionBox {
                    index: i,
                    shown: shown[i].clone(),
                    rect,
                    header: Rect {
                        x: full.x,
                        h: header,
                        w: full.w,
                        ..rect
                    },
                    body: Rect {
                        y: rect.y + header,
                        h: (rect.h - header).max(0.0),
                        ..rect
                    },
                    expanded: expanded == Some(i),
                });
            }
        }
        (stacks, sections)
    }

    fn frame(&self, scene: &Scene, pane: Pane) -> Option<Frame> {
        let m = scene.metrics;
        // In focus mode only the centred text column exists.
        if scene.focus_mode != FocusMode::Off {
            return match pane {
                Pane::Primary => self.focus_frame(scene),
                Pane::Section => None,
            };
        }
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

    /// The editor's frame in focus mode: a column about 80% of the
    /// window wide, centred, running the window's full height, with the
    /// usual padding inside.
    fn focus_frame(&self, scene: &Scene) -> Option<Frame> {
        let m = scene.metrics;
        scene.primary()?;
        let pad = m.px(PADDING);
        let w = (scene.width * 0.8).round();
        let clip = Rect {
            x: ((scene.width - w) / 2.0).round(),
            y: 0.0,
            w,
            h: scene.height,
        };
        let fit = ((w - 2.0 * pad) / m.advance).floor().max(0.0) as usize;
        let columns = fit.clamp(MIN_COLUMNS, FOCUS_COLUMNS);
        Some(Frame {
            pane: Pane::Primary,
            clip,
            x: clip.x + pad,
            top: clip.y + pad,
            columns,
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

    /// The character cell `pane`'s cursor is on, on screen.
    pub fn cursor_cell(&self, scene: &Scene, pane: Pane) -> Option<Rect> {
        let (frame, page, layout) = self.editor(scene, pane)?;
        let area = self.area(&frame, page, &layout);
        Some(area.cursor_cell(scene.metrics, page.buffer()))
    }

    fn area<'l>(&self, frame: &Frame, page: &Page, layout: &'l TextLayout) -> TextArea<'l> {
        TextArea {
            layout,
            x: frame.x,
            origin: frame.top - self.scroll_of(frame.pane, page.id()),
            clip: frame.clip,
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

    /// The rows of `pane`'s editor on screen: each layout line's paragraph,
    /// top and bottom, and the part of the window the editor shows.
    fn editor_rows(&self, scene: &Scene, layout: &Layout, pane: Pane) -> Option<(Vec<Row>, Rect)> {
        let (frame, page, text) = self.editor(scene, pane)?;
        let area = self.area(&frame, page, &text);
        let rows = text
            .lines
            .iter()
            .map(|l| (l.line, area.origin + l.top, area.origin + l.bottom))
            .collect();
        let panel = match pane {
            Pane::Primary => Some(layout.main),
            Pane::Section => layout.right,
        };
        let visible = panel.map_or(frame.clip, |p| frame.clip.intersect(&p));
        Some((rows, visible))
    }

    /// The coloured stretches of the outline's left edge of the gutter,
    /// beside the main note: the selected paragraph (the cursor's, or the
    /// expanded link's main end) in the selection color, and every other
    /// paragraph with links dashed.
    fn main_edge_spans(&self, scene: &Scene, layout: &Layout) -> Vec<EdgeSpan> {
        let (Some(page), Some((rows, visible))) = (
            scene.primary(),
            self.editor_rows(scene, layout, Pane::Primary),
        ) else {
            return Vec::new();
        };
        let selected = scene.current_line();
        let mut spans: Vec<EdgeSpan> = note_color(scene, page)
            .map(|color| EdgeSpan::note((layout.main.y, layout.main.bottom()), color))
            .into_iter()
            .collect();
        // A link to the title is to the whole note: its span covers it.
        let spans_of = |line: usize| text_spans(Some(page), &rows, line, visible);
        for line in scene.document.linked_lines(page.id()) {
            if line != selected {
                let color = paragraph_link_color(scene, page.id(), line);
                let found = spans_of(line).into_iter();
                spans.extend(found.map(|s| EdgeSpan::linked(s).colored(color)));
            }
        }
        spans.extend(spans_of(selected).into_iter().map(EdgeSpan::selected));
        spans
    }

    /// The coloured stretches of the outline's right edge of the gutter:
    /// the linked paragraph of each section, collapsed or expanded, in
    /// selection dashes.
    fn section_edge_spans(&self, scene: &Scene, layout: &Layout) -> Vec<EdgeSpan> {
        if let Some(expanded) = scene.expanded {
            // An expanded note whose link was removed is linked to nothing.
            if scene.expanded_link().is_none() {
                return Vec::new();
            }
            let Some((rows, visible)) = self.editor_rows(scene, layout, Pane::Section) else {
                return Vec::new();
            };
            let page = scene.page_in(Pane::Section);
            let link = link_color(scene, scene.expanded_link().map(LinkRef::Doc));
            let note = page.and_then(|p| note_color(scene, p));
            let mut spans: Vec<EdgeSpan> = note
                .zip(self.frame(scene, Pane::Section))
                .map(|(color, frame)| EdgeSpan::note((frame.clip.y, frame.clip.bottom()), color))
                .into_iter()
                .collect();
            spans.extend(
                text_spans(page, &rows, expanded.line, visible)
                    .into_iter()
                    .map(|s| EdgeSpan::linked(s).colored(link)),
            );
            return spans;
        }
        let Some(panel) = layout.right else {
            return Vec::new();
        };
        let mut spans = Vec::new();
        for section in self.sections(scene, layout) {
            let Some(page) = scene.page_any(&section.shown.page) else {
                continue;
            };
            let (text, _, origin) = Self::context(scene, page, &section);
            let rows: Vec<(usize, f32, f32)> = text
                .lines
                .iter()
                .map(|l| (l.line, origin + l.top, origin + l.bottom))
                .collect();
            let visible = section.body.intersect(&panel);
            if let Some(color) = note_color(scene, page) {
                // Beside its body: the outline turns around its header.
                let rect = section.body.intersect(&panel);
                spans.push(EdgeSpan::note((rect.y, rect.bottom()), color));
            }
            let link = link_color(scene, section.shown.link);
            let found = text_spans(Some(page), &rows, section.shown.line, visible);
            spans.extend(found.into_iter().map(|s| EdgeSpan::linked(s).colored(link)));
        }
        spans
    }

    /// The label boxes: the expanded link's in the middle of the top bar,
    /// over the gutter; with nothing expanded, each section's after its
    /// title.
    fn labels(&self, scene: &Scene, layout: &Layout) -> Vec<LabelBox> {
        let m = scene.metrics;
        let mut boxes = Vec::new();
        if let (Some(top), Some(link)) = (layout.top, scene.expanded_link().map(LinkRef::Doc)) {
            let buffer = scene.label_buffer(link.clone());
            let (text, w, h) = label_box(&buffer, scene.top_label_columns(), m);
            let centre = layout.gutter.x + layout.gutter.w / 2.0;
            let x = (centre - w / 2.0).clamp(0.0, (top.w - w).max(0.0));
            boxes.push(LabelBox {
                link,
                rect: Rect {
                    x: x.round(),
                    y: (top.y + (top.h - h) / 2.0).round(),
                    w,
                    h,
                },
                layout: text,
                buffer,
            });
        }
        // While a section is expanded, only its label is shown.
        let sections = match scene.expanded {
            Some(_) => Vec::new(),
            None => self.sections(scene, layout),
        };
        for section in sections {
            let Some(link) = section.shown.link.clone() else {
                continue;
            };
            let Some(page) = scene.page_any(&section.shown.page) else {
                continue;
            };
            let header = section.header;
            let buffer = scene.label_buffer(link.clone());
            let (text, w, h) = label_box(&buffer, header_label_columns(header.w, m), m);
            let (title, _) = header_title(page, header, w, m);
            let title_w = (title.chars().count() + 1) as f32 * m.advance;
            boxes.push(LabelBox {
                link,
                rect: Rect {
                    x: (header.x + header_inset(m) + title_w).round(),
                    y: (header.y + (header.h - h) / 2.0).round(),
                    w,
                    h,
                },
                layout: text,
                buffer,
            });
        }
        boxes
    }

    /// The span of each paragraph of the editor in `pane` on screen, gaps
    /// included, for those in view.
    fn bands(&self, scene: &Scene, pane: Pane) -> Vec<Band> {
        let Some((frame, page, text)) = self.editor(scene, pane) else {
            return Vec::new();
        };
        let m = scene.metrics;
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
                Band {
                    line: line.line,
                    top: (area.origin + line.top - above).round(),
                    bottom: (area.origin + line.bottom + below).round(),
                    row: area.row_top(line, 0, m),
                }
            })
            .filter(|b| b.bottom > frame.clip.y && b.top < frame.clip.bottom())
            .collect()
    }

    /// What the gutter marks: the paragraph a link would be added to
    /// (hovered, or being linked) with nothing expanded; else the expanded
    /// link's two ends, and the hovered paragraph on either side. A link
    /// to a title marks the whole note.
    fn marks(&self, scene: &Scene, hover: &Hit) -> Vec<Mark> {
        // The title (line 0) stands for the whole note.
        let span = |bands: &[Band], line: usize| -> Option<(f32, f32, f32)> {
            if line == 0 {
                let (first, last) = (bands.first()?, bands.last()?);
                Some((first.top, last.bottom, first.row))
            } else {
                let band = bands.iter().find(|b| b.line == line)?;
                Some((band.top, band.bottom, band.row))
            }
        };
        let main = self.bands(scene, Pane::Primary);
        let hovered = match hover {
            Hit::Band { side, line } => Some((*side, *line)),
            _ => None,
        };
        let Some(expanded) = scene.expanded else {
            let line = hovered.map(|(_, line)| line).or(scene.highlight);
            return line
                .and_then(|line| span(&main, line))
                .map(|(top, bottom, row)| Mark {
                    side: None,
                    top,
                    bottom,
                    button: Some(("+", row)),
                })
                .into_iter()
                .collect();
        };
        let section = self.bands(scene, Pane::Section);
        let bands = |side: Side| match side {
            Side::Main => &main,
            Side::Section => &section,
        };
        let linked = scene.expanded_link().map(|_| {
            [
                (Side::Main, expanded.main_line),
                (Side::Section, expanded.line),
            ]
        });
        // The linked ends are shown by info lines; only hover marks.
        let mut marks = Vec::new();
        if let Some((side, line)) = hovered {
            // Clicking the linked end itself removes the link.
            let removes = linked.is_some_and(|ends| ends.contains(&(side, line)));
            if let Some((top, bottom, row)) = span(bands(side), line) {
                marks.push(Mark {
                    side: Some(side),
                    top,
                    bottom,
                    button: Some((if removes { "-" } else { "+" }, row)),
                });
            }
        }
        marks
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
                let range = (self.sections_height(scene, &layout) - right.h).max(0.0);
                let bar = Scrollbar::new(track, self.right_scroll, range, right.h, m);
                Some((bar, bar.range > 0.0))
            }
            Panel::Section => {
                let (frame, page, text) = self.editor(scene, Pane::Section)?;
                let beside = frame.clip.intersect(&layout.right?);
                let track = Rect {
                    y: beside.y,
                    h: beside.h,
                    ..track
                };
                let scroll = self.scroll_of(Pane::Section, page.id());
                let range = (text.height - frame.view).max(0.0);
                let bar = Scrollbar::new(track, scroll, range, frame.view, m);
                Some((bar, range > 0.0))
            }
        }
    }

    /// The height of the right panel's contents: its sections, or the
    /// hint and help shown without any.
    fn sections_height(&self, scene: &Scene, layout: &Layout) -> f32 {
        let (stacks, sections) = self.panel_boxes(scene, layout);
        match (stacks.is_empty(), layout.right) {
            (true, Some(right)) => {
                let m = scene.metrics;
                let columns = empty_panel_columns(right, m);
                let rows =
                    empty_panel_rows(columns, scene.panel_help, scene.keys, scene.run_keys).len();
                rows as f32 * m.line_height + 2.0 * m.px(PADDING)
            }
            _ => {
                let headers: f32 = stacks.iter().map(|s| s.header.h).sum();
                headers + sections.iter().map(|s| s.rect.h).sum::<f32>()
            }
        }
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
            Panel::Right => self.right_scroll = scroll,
            Panel::Section => {
                if let Some(page) = scene.page_in(Pane::Section) {
                    self.scrolls(Pane::Section)
                        .insert(page.id().clone(), scroll);
                }
            }
        }
    }

    /// The scroll position of `panel`.
    pub fn scroll(&self, scene: &Scene, panel: Panel) -> f32 {
        match panel {
            Panel::Main => scene
                .primary()
                .map_or(0.0, |p| self.scroll_of(Pane::Primary, p.id())),
            Panel::Right => self.right_scroll,
            Panel::Section => scene
                .page_in(Pane::Section)
                .map_or(0.0, |p| self.scroll_of(Pane::Section, p.id())),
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
    pub fn label_text_at(&self, scene: &Scene, link: LinkRef, x: f32, y: f32) -> Option<Cursor> {
        let labels = self.labels(scene, &scene.layout());
        let label = labels.iter().find(|l| l.link == link)?;
        let grid = scene.metrics.info_grid();
        Some(label.area(&grid).cursor_at(x, y, &grid))
    }

    /// What is under (`x`, `y`).
    pub fn hit(&self, scene: &Scene, x: f32, y: f32) -> Hit {
        // In focus mode only the centred text column can be hit.
        if let Some(index) = self.completion_at(scene, x, y) {
            return Hit::Completion(index);
        }
        if scene.focus_mode != FocusMode::Off {
            return self
                .frame(scene, Pane::Primary)
                .filter(|f| f.clip.contains(x, y))
                .and_then(|_| self.text_at(scene, Pane::Primary, x, y))
                .map_or(Hit::Nothing, |cursor| Hit::Text {
                    pane: Pane::Primary,
                    cursor,
                });
        }
        let layout = scene.layout();
        let m = scene.metrics;
        // The section's bar sits over the list's, so it is found first.
        for panel in [Panel::Main, Panel::Section, Panel::Right] {
            if let Some(bar) = self.scrollbar(scene, panel) {
                if bar.track.contains(x, y) {
                    return Hit::Scrollbar(panel, bar.part_at(y));
                }
            }
        }
        if let Some((hit, _)) = self.pins.iter().find(|(_, r)| r.contains(x, y)) {
            return hit.clone();
        }
        let visible = |r: &Rect| layout.right.map_or(*r, |right| r.intersect(&right));
        let labels = self.labels(scene, &layout);
        let label = labels.iter().find(|l| {
            let in_top = layout.top.is_some_and(|t| t.contains(x, y));
            l.rect.contains(x, y) && (in_top || visible(&l.rect).contains(x, y))
        });
        if let Some(label) = label {
            let grid = m.info_grid();
            return Hit::Label {
                link: label.link.clone(),
                cursor: label.area(&grid).cursor_at(x, y, &grid),
            };
        }
        if layout.top.is_some_and(|t| t.contains(x, y)) {
            return Hit::Nothing;
        }
        if layout.gutter.contains(x, y) {
            return self.gutter_hit(scene, &layout, x, y);
        }
        if layout.main.contains(x, y) {
            return self
                .text_at(scene, Pane::Primary, x, y)
                .map_or(Hit::Nothing, |cursor| Hit::Text {
                    pane: Pane::Primary,
                    cursor,
                });
        }
        let Some(right) = layout.right_full().filter(|r| r.contains(x, y)) else {
            return Hit::Nothing;
        };
        for section in &self.sections(scene, &layout) {
            let i = section.index;
            let on = section.rect.contains(x, y) || section.header.contains(x, y);
            if !(on && right.contains(x, y)) {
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

    /// The gutter beside a paragraph that is not empty: on the main side,
    /// or with a section expanded, on the side under the pointer.
    fn gutter_hit(&self, scene: &Scene, layout: &Layout, x: f32, y: f32) -> Hit {
        let middle = (layout.gutter.x + layout.gutter.w / 2.0).round();
        let side = if scene.expanded.is_some() && x >= middle {
            Side::Section
        } else {
            Side::Main
        };
        let pane = match side {
            Side::Main => Pane::Primary,
            Side::Section => Pane::Section,
        };
        let (Some(page), Some(frame)) = (scene.page_in(pane), self.frame(scene, pane)) else {
            return Hit::Nothing;
        };
        if y < frame.clip.y || y >= frame.clip.bottom() {
            return Hit::Nothing;
        }
        let bands: Vec<Band> = self
            .bands(scene, pane)
            .into_iter()
            .filter(|b| !page.buffer().line(b.line).trim().is_empty())
            .collect();
        let band = |b: &Band| Hit::Band { side, line: b.line };
        bands
            .iter()
            .find(|b| y >= b.top && y < b.bottom)
            .map_or(Hit::Nothing, band)
    }

    /// Scrolls whatever is under (`x`, `y`) by `dy` physical pixels.
    pub fn scroll_by(&mut self, scene: &Scene, x: f32, y: f32, dy: f32) {
        if scene.focus_mode != FocusMode::Off {
            // The wheel scrolls the centred column.
            let Some(frame) = self.frame(scene, Pane::Primary) else {
                return;
            };
            if !frame.clip.contains(x, y) {
                return;
            }
            if let Some(page) = scene.primary() {
                let scroll = self
                    .scrolls(Pane::Primary)
                    .entry(page.id().clone())
                    .or_default();
                *scroll = (*scroll + dy).max(0.0);
            }
            return;
        }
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
        if scene.focus_mode != FocusMode::Off {
            self.update_scroll(scene, Pane::Primary);
            self.draw_focus(canvas, fonts, scene, cursor_visible);
            self.draw_completion(canvas, fonts, scene, hover);
            self.pins = Vec::new();
            self.follow_cursor = false;
            return;
        }
        let layout = scene.layout();
        self.update_scroll(scene, Pane::Primary);
        self.update_scroll(scene, Pane::Section);
        self.update_right_scroll(scene, &layout);

        self.draw_main(canvas, fonts, scene, cursor_visible);
        self.draw_completion(canvas, fonts, scene, hover);
        // Scrollbars go first: section headers run over the right one's
        // column. Their thumbs are outlined with the rest of the surface.
        let reach = outline_reach(scene.metrics);
        for panel in [Panel::Main, Panel::Right, Panel::Section] {
            if let Some(bar) = self.scrollbar(scene, panel) {
                let bar = Scrollbar {
                    thumb: bar.drawn_thumb(reach),
                    ..bar
                };
                draw_scrollbar(canvas, theme, &bar, None, scene.metrics.borders().chrome);
            }
        }
        let mut pins = Vec::new();
        if let Some(panel) = layout.right {
            pins = self.draw_sections(canvas, fonts, scene, &layout, panel, cursor_visible, hover);
        }
        let marks = self.marks(scene, hover);
        self.draw_gutter(canvas, fonts, scene, &layout, &marks);
        if let Some(top) = layout.top {
            pins.extend(draw_top_bar(canvas, fonts, scene, top, hover));
        }
        self.pins = pins;
        // Labels sit in the surface, so the outline goes over them.
        self.draw_labels(canvas, fonts, scene, &layout, cursor_visible);
        self.draw_outline(canvas, scene, &layout, &marks);
        self.follow_cursor = false;
    }

    /// The surface as one shape: the gutter, the top bar, the section
    /// headers and the scrollbar thumbs. It is outlined where it meets
    /// the background (see [`Outline`]); along a linked end's span the
    /// outline beside the gutter is the info line, so it wraps around the
    /// main scrollbar's thumb where that joins the gutter.
    fn draw_outline(&self, canvas: &mut Canvas, scene: &Scene, layout: &Layout, marks: &[Mark]) {
        let (m, theme) = (scene.metrics, scene.theme);
        let mut rects = vec![layout.gutter];
        rects.extend(layout.top);
        let full = layout.right_full();
        for section in self.sections(scene, layout) {
            if let (true, Some(full)) = (section.header.h > 0.0, full) {
                rects.push(section.header.intersect(&full));
            }
        }
        let reach = outline_reach(m);
        for panel in [Panel::Main, Panel::Right, Panel::Section] {
            rects.extend(
                self.scrollbar(scene, panel)
                    .map(|bar| bar.drawn_thumb(reach)),
            );
        }
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        // The chrome's corners follow the primary note's border: round,
        // square, or chamfered.
        let chrome = m.borders().chrome;
        // A chamfer is cut a border's width further, to match a chamfered
        // note's.
        let radius = match chrome {
            BorderTheme::Square => 0.0,
            BorderTheme::Rounded => m.px(CORNER_RADIUS).round(),
            BorderTheme::Chamfer => m.px(CORNER_RADIUS).round() + border_width(m),
        };
        let (bw, radius) = (border_width(m), radius);
        let gutter = layout.gutter;
        let mid = gutter.x + gutter.w / 2.0;
        // A mark's stretch of either edge it touches is in selection too,
        // solid.
        let marked = |side: Side| {
            marks
                .iter()
                .filter(move |k| k.side.is_none_or(|s| s == side))
                .map(|k| EdgeSpan::selected((k.top, k.bottom)))
        };
        let mut left_spans = self.main_edge_spans(scene, layout);
        left_spans.extend(marked(Side::Main));
        let mut right_spans = self.section_edge_spans(scene, layout);
        right_spans.extend(marked(Side::Section));
        let left = (layout.main_bar.x - reach, left_spans);
        let right_edge = layout.right_bar.map_or(gutter.right(), |b| b.right());
        let right = (right_edge + reach, right_spans);
        let dash = m.px(DASH).max(1.0);
        let color = |x: i32, y: i32| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let spans = if x < mid && x >= left.0 {
                &left.1
            } else if x >= mid && x < right.0 {
                &right.1
            } else {
                return theme.border.0;
            };
            // A note's color keeps to the straight edge beside it, short
            // of the corners where the outline turns across.
            let inset = |s: &EdgeSpan| match s.kind {
                EdgeKind::Note => radius,
                _ => 0.0,
            };
            let here = || {
                spans
                    .iter()
                    .filter(move |s| y >= s.top + inset(s) && y < s.bottom - inset(s))
            };
            let found = here().min_by_key(|s| s.rank());
            // Between dashes, the note's own edge shows.
            let note = here()
                .find(|s| s.kind == EdgeKind::Note)
                .and_then(|s| s.color)
                .unwrap_or(theme.border.0);
            let on = (y / dash) as i32 % 2 == 0;
            match found.map(|s| (s.kind, s.color)) {
                // A mark's edge is solid, as the mark is.
                Some((EdgeKind::Selected, color)) => color.unwrap_or(theme.selection.0),
                Some((EdgeKind::Linked, color)) if on => color.unwrap_or(theme.info.0),
                _ => note,
            }
        };
        canvas.reset_clip();
        let outline = Outline::new(&rects, bounds, bw, radius);
        let outline = match chrome {
            BorderTheme::Chamfer => outline.chamfered(),
            _ => outline,
        };
        outline.draw(canvas, theme.surface.0, theme.background.0, color);
    }

    /// Focus mode: the text column centred and full height, on nothing
    /// but the background color - no gutter, panels, scrollbars or frame.
    fn draw_focus(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        cursor_visible: bool,
    ) {
        let Some((frame, page, text)) = self.editor(scene, Pane::Primary) else {
            return;
        };
        let theme = scene.theme;
        // Nothing but the background color.
        canvas.clear(theme.background.0);
        let area = self.area(&frame, page, &text);
        let focused = scene.focus == Focus::Pane(Pane::Primary);
        let cursor = focused && cursor_visible;
        let current = (scene.dim_others && focused).then(|| page.cursor().line);
        draw_page(canvas, fonts, scene, page, &area, cursor, current);
    }

    /// Where the title completion's options are: one row of the info
    /// face each, just below the focused note's title, from the title's
    /// first column to the editor's right edge.
    fn completion_rows(&self, scene: &Scene) -> Vec<Rect> {
        let Some(count) = scene.completion.map(|c| c.shown().len()) else {
            return Vec::new();
        };
        let Focus::Pane(pane) = scene.focus else {
            return Vec::new();
        };
        let Some((frame, page, text)) = self.editor(scene, pane) else {
            return Vec::new();
        };
        let area = self.area(&frame, page, &text);
        let title = &text.lines[0];
        let x = area.x + Page::indent(0) as f32 * title.metrics(scene.metrics).advance;
        let top = area.origin + title.bottom;
        let h = scene.metrics.info_grid().line_height();
        let w = (frame.clip.right() - x).max(0.0);
        (0..count)
            .map(|i| Rect {
                x,
                y: top + i as f32 * h,
                w,
                h,
            })
            .map(|r| r.intersect(&frame.clip))
            .collect()
    }

    /// The title completion's options over the text below the title, in
    /// the info face: dim, the one chosen by hand in the text color, the
    /// hovered one underlined.
    fn draw_completion(&self, canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, hover: &Hit) {
        let Some(completion) = scene.completion else {
            return;
        };
        let (theme, grid) = (scene.theme, scene.metrics.info_grid());
        let rows = self.completion_rows(scene);
        for (i, (row, title)) in rows.iter().zip(completion.shown()).enumerate() {
            if row.h <= 0.0 {
                continue;
            }
            row.fill(canvas, theme.background.0);
            let color = if completion.selected() == Some(i) {
                theme.text.0
            } else {
                theme.dim.0
            };
            row.clip(canvas);
            let hovered = *hover == Hit::Completion(i);
            draw_link(
                canvas,
                &mut fonts.info,
                &grid,
                title,
                row.x,
                row.y,
                color,
                hovered,
            );
            canvas.reset_clip();
        }
    }

    /// The title completion option at (`x`, `y`), if any.
    fn completion_at(&self, scene: &Scene, x: f32, y: f32) -> Option<usize> {
        self.completion_rows(scene)
            .iter()
            .position(|r| r.contains(x, y))
    }

    /// The main panel's page.
    fn draw_main(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        cursor_visible: bool,
    ) {
        if let Some((frame, page, text)) = self.editor(scene, Pane::Primary) {
            let area = self.area(&frame, page, &text);
            let focused = scene.focus == Focus::Pane(Pane::Primary);
            let cursor = focused && cursor_visible;
            // Only the panel being typed in is dimmed.
            let current = (scene.dim_others && focused).then(|| page.cursor().line);
            draw_page(canvas, fonts, scene, page, &area, cursor, current);
        }
    }

    /// The gutter: its marks with their buttons, the info line beside
    /// each section's linked text, and dashed lines across the editors
    /// above and below each mark.
    fn draw_gutter(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        layout: &Layout,
        marks: &[Mark],
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let gutter = layout.gutter;
        gutter.fill(canvas, theme.surface.0);
        // Each mark fills the gutter from border to border, and any thumb
        // joined to it on that side along the same rows.
        let reach = outline_reach(m);
        for mark in marks {
            let rect = mark_rect(layout, mark, m);
            rect.fill(canvas, theme.selection.0);
            let thumbs = self.thumbs_beside(scene, mark.side, reach);
            for thumb in thumbs {
                let rows = Rect {
                    y: rect.y,
                    h: rect.h,
                    ..thumb
                };
                thumb.intersect(&rows).fill(canvas, theme.selection.0);
            }
        }
        gutter.clip(canvas);
        for mark in marks {
            if let Some((text, row)) = mark.button {
                let part = gutter_part(gutter, mark.side, m);
                let text_w = text.chars().count() as f32 * m.advance;
                let x = (part.x + (part.w - text_w) / 2.0).round();
                draw_chars(canvas, fonts.title(), m, text, x, row, theme.info.0);
            }
        }
        canvas.reset_clip();
        // Selection lines as thick as the border: solid across the gutter,
        // dashed across the scrollbar column (where no thumb is) and the
        // editor on the mark's side.
        let bw = border_width(m);
        let dash = m.px(DASH).max(1.0) as i32;
        for mark in marks {
            let main_side = mark.side != Some(Side::Section);
            let (bar, across) = if main_side {
                let editor = Rect {
                    w: layout.main_bar.x - layout.main.x,
                    ..layout.main
                };
                (Some(layout.main_bar), Some(editor))
            } else {
                let editor = self.frame(scene, Pane::Section).and_then(|f| {
                    let panel = layout.right?;
                    Some(f.clip.intersect(&panel))
                });
                (layout.right_bar, editor)
            };
            let Some(across) = across else { continue };
            let thumbs = self.thumbs_beside(scene, mark.side, reach);
            for y in [mark.top, mark.bottom - bw] {
                let line = Rect { y, h: bw, ..across };
                let in_gutter = Rect {
                    y,
                    h: bw,
                    ..mark_rect(layout, mark, m)
                };
                // The mark's own edges in the gutter are solid.
                in_gutter.fill(canvas, theme.selection.0);
                let mut pieces = vec![line];
                if let Some(bar) = bar {
                    let in_bar = Rect { y, h: bw, ..bar };
                    if !thumbs.iter().any(|t| t.intersect(&in_bar).h > 0.0) {
                        pieces.push(in_bar);
                    }
                }
                for piece in pieces {
                    piece.clip(canvas);
                    let (x0, x1) = (piece.x as i32, piece.right() as i32);
                    let color = theme.selection.0;
                    canvas.dashed_hline(x0, x1, y as i32, bw as i32, dash, color);
                    canvas.reset_clip();
                }
            }
        }
    }

    /// The scrollbar thumbs, as drawn, joined to the gutter on a mark's
    /// side (on both sides for a whole-gutter mark).
    fn thumbs_beside(&self, scene: &Scene, side: Option<Side>, reach: f32) -> Vec<Rect> {
        let panels: Vec<Panel> = match side {
            None => [bar_panels(true), bar_panels(false)].concat(),
            Some(side) => bar_panels(side == Side::Main).to_vec(),
        };
        panels
            .into_iter()
            .filter_map(|panel| self.scrollbar(scene, panel))
            .map(|bar| bar.drawn_thumb(reach))
            .collect()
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
    ) -> Vec<(Hit, Rect)> {
        let (m, theme) = (scene.metrics, scene.theme);
        let mut pins = Vec::new();
        let (stacks, sections) = self.panel_boxes(scene, layout);
        if stacks.is_empty() {
            panel.clip(canvas);
            let pad = m.px(PADDING);
            let max = empty_panel_columns(panel, m);
            // All dim and italic, with bold headings, scrolled with the
            // panel.
            let rows = empty_panel_rows(max, scene.panel_help, scene.keys, scene.run_keys);
            for (i, (heading, text)) in rows.into_iter().enumerate() {
                let top = panel.y + pad + i as f32 * m.line_height - self.right_scroll;
                if top + m.line_height < panel.y {
                    continue;
                }
                if top > panel.bottom() {
                    break;
                }
                let face = if heading {
                    Face::BoldItalic
                } else {
                    Face::Italic
                };
                let x = panel.x + pad;
                draw_chars(
                    canvas,
                    fonts.face(face),
                    m,
                    &truncate(&text, max),
                    x,
                    top,
                    theme.dim.0,
                );
            }
            canvas.reset_clip();
            return pins;
        }
        let labels = self.labels(scene, layout);
        let full = layout.right_full().unwrap_or(panel);
        for stack in &stacks {
            if stack.header.bottom() < panel.y || stack.header.y > panel.bottom() {
                continue;
            }
            full.clip(canvas);
            pins.extend(draw_stack_header(canvas, fonts, scene, stack, full, hover));
            canvas.reset_clip();
        }
        for section in &sections {
            let i = section.index;
            let Some(page) = scene.page_any(&section.shown.page) else {
                continue;
            };
            let r = section.rect;
            if r.bottom() < panel.y || r.y > panel.bottom() {
                continue;
            }
            full.clip(canvas);
            if *hover == Hit::Section(i) && !section.expanded {
                r.fill(canvas, theme.selection.0);
            }
            if section.header.h > 0.0 {
                let label_w = labels
                    .iter()
                    .find(|l| Some(&l.link) == section.shown.link.as_ref() && l.rect.y >= r.y)
                    .map_or(0.0, |l| l.rect.w);
                draw_section_header(canvas, fonts, m, theme, page, section.header, label_w);
            }
            // While one section is expanded, the others' headers have no
            // pin.
            if section.header.h > 0.0 && scene.expanded.is_none() {
                let header = section.header;
                let x = header.right() - m.px(SECTION_PAD) - fonts.info.width(PIN);
                let top = header.y + (header.h - m.line_height) / 2.0;
                let hit = Hit::Pin(i);
                let hovered = *hover == hit;
                let color = theme.info.0;
                let rect = draw_link(canvas, &mut fonts.info, m, PIN, x, top, color, hovered);
                if let Some(visible) = Some(rect.intersect(&full)).filter(|r| r.h > 0.0) {
                    pins.push((hit, visible));
                }
            }
            canvas.reset_clip();
            if section.expanded {
                if let Some((frame, page, text)) = self.editor(scene, Pane::Section) {
                    let area = self.area(&frame, page, &text);
                    let clip = area.clip.intersect(&panel);
                    let area = TextArea { clip, ..area };
                    let focused = scene.focus == Focus::Pane(Pane::Section);
                    let cursor = focused && cursor_visible;
                    let current = (scene.dim_others && focused).then(|| page.cursor().line);
                    draw_page(canvas, fonts, scene, page, &area, cursor, current);
                }
            } else if section.body.h > 0.0 {
                draw_context(canvas, fonts, scene, page, section, panel);
            }
        }
        pins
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
        for label in self.labels(scene, layout) {
            let r = label.rect;
            // Header labels scroll with the right panel; the top bar's
            // does not.
            let in_top = layout.top.is_some_and(|t| t.contains(r.x, r.y));
            let visible = match layout.right {
                Some(right) if !in_top => r.intersect(&right),
                _ => r,
            };
            visible.clip(canvas);
            r.fill(canvas, theme.surface.0);
            let grid = m.info_grid();
            let area = label.area(&grid);
            let area = TextArea {
                clip: area.clip.intersect(&visible),
                ..area
            };
            // The hint is info, and gone once the box has focus; typed
            // text is the text color.
            let color = theme.info.0;
            let focused = scene.focus == Focus::Label(label.link.clone());
            if label.buffer.text().is_empty() && !focused {
                // Just after where the cursor goes, so it stays visible.
                let x = area.x + m.px(3.0);
                draw_chars(
                    canvas,
                    fonts.face(Face::Info),
                    &grid,
                    LABEL_HINT,
                    x,
                    area.origin,
                    color,
                );
            }
            area.draw_text(
                canvas,
                fonts,
                &grid,
                &label.buffer,
                theme.selection.0,
                |_| LineStyle::whole(theme.text.0, Face::Info),
            );
            if focused && cursor_visible {
                area.draw_cursor(canvas, &grid, &label.buffer, theme.text.0);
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
            if let Some(s) = sections
                .iter()
                .find(|s| s.shown.link == Some(LinkRef::Doc(link)))
            {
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
        let centre = pane == Pane::Primary && std::mem::take(&mut self.centre_cursor);
        let m = scene.metrics;
        let scroll = self.scrolls(pane).entry(page.id().clone()).or_default();
        if follow {
            *scroll = text.follow(*scroll, page.cursor(), frame.view, m);
        }
        if centre {
            let (top, _) = text.cursor_position(page.cursor(), m);
            let height = text.lines[page.cursor().line].metrics(m).line_height();
            *scroll = top + height / 2.0 - frame.view / 2.0;
        }
        *scroll = match pane {
            Pane::Primary => scroll.clamp(0.0, text.height),
            Pane::Section => text.clamp_scroll(*scroll, frame.view),
        };
    }
}

/// Draws a page as editable text: title (after a dim `# `), paragraphs,
/// selection and cursor. With `current`, every other paragraph is dim.
pub(crate) fn draw_page(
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
    // An untitled log or file note shows what it goes by as a dim italic
    // hint in its empty title.
    let hint = scene.document.title_hint(page);
    let show_prefix = !page.title().is_empty() || page.buffer().line_count() > 1 || hint.is_some();
    if show_prefix {
        let title = &area.layout.lines[0];
        area.clip.clip(canvas);
        let top = area.row_top(title, 0, m);
        let metrics = title.metrics(m);
        draw_chars(
            canvas,
            fonts.face_at(Face::Regular, title.scale),
            &metrics,
            TITLE_PREFIX,
            area.x,
            top,
            theme.dim.0,
        );
        if let Some(hint) = &hint {
            let x = area.x + Page::indent(0) as f32 * metrics.advance;
            let face = fonts.face_at(Face::Italic, title.scale);
            draw_chars(canvas, face, &metrics, hint, x, top, theme.dim.0);
        }
        canvas.reset_clip();
    }
    let buffer = page.buffer();
    let style = |line: usize, color: Rgb, dim: Rgb| match line {
        0 => LineStyle::whole(color, Face::Bold),
        _ => paragraph_style(page, line, color, dim, theme),
    };
    area.draw_text(canvas, fonts, m, buffer, theme.selection.0, |line| {
        let color = match current {
            Some(current) if current != line => theme.dim.0,
            _ => theme.text.0,
        };
        style(line, color, theme.dim.0)
    });
    draw_header_rule(canvas, scene, page, area);
    if !cursor {
        return;
    }
    // Vim's normal mode shows a block of text with its character in the
    // background color; visual mode, a block of selection; insert, a bar.
    let block = match scene.vim {
        Some('N') => Some((theme.text.0, theme.background.0)),
        Some('V') => Some((theme.selection.0, theme.text.0)),
        _ => None,
    };
    let Some((fill, ink)) = block else {
        area.draw_cursor(canvas, m, buffer, theme.text.0);
        return;
    };
    let clip = area.cursor_cell(m, buffer).intersect(&area.clip);
    if clip.is_empty() {
        return;
    }
    clip.fill(canvas, fill);
    let cell = TextArea { clip, ..*area };
    cell.draw_text(canvas, fonts, m, buffer, fill, |line| style(line, ink, ink));
    canvas.reset_clip();
}

/// For an untitled log or file note, a page titled with its
/// [`Page::title_hint`] alone, which the overview lays out and draws (see
/// [`draw_hint_page`]) in its place.
pub(crate) fn hint_page(document: &Document, page: &Page) -> Option<Page> {
    let hint = document.title_hint(page)?;
    Some(Page::from_parts(page.id().clone(), hint, Vec::new()))
}

/// A [`hint_page`]: its `# ` and its title, wrapped like any title, in
/// the hint's dim italic.
pub(crate) fn draw_hint_page(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    page: &Page,
    area: &TextArea,
) {
    let (m, theme) = (scene.metrics, scene.theme);
    let title = &area.layout.lines[0];
    area.clip.clip(canvas);
    let top = area.row_top(title, 0, m);
    let face = fonts.face_at(Face::Regular, title.scale);
    draw_chars(
        canvas,
        face,
        &title.metrics(m),
        TITLE_PREFIX,
        area.x,
        top,
        theme.dim.0,
    );
    canvas.reset_clip();
    let dim = theme.dim.0;
    area.draw_text(canvas, fonts, m, page.buffer(), theme.selection.0, |_| {
        LineStyle::whole(dim, Face::Italic)
    });
}

/// Where a header's title starts, from the header's left edge: past the
/// scrollbar column the header runs over, lined up with the section's
/// text.
fn header_inset(m: &Metrics) -> f32 {
    m.px(SCROLLBAR) + m.px(SECTION_PAD)
}

/// A collapsed section's header title, cut to leave room for a label box
/// `label_w` wide after it; and whether the note is untitled.
fn header_title(page: &Page, header: Rect, label_w: f32, m: &Metrics) -> (String, bool) {
    let pad = m.px(SECTION_PAD);
    let gap = if label_w > 0.0 { m.advance } else { 0.0 };
    let pin = PIN_COLUMNS as f32 * m.advance;
    let room = header.w - header_inset(m) - pad - label_w - gap - pin;
    let max = (room / m.advance).max(1.0) as usize;
    if let Some(hint) = page.title_hint() {
        return (truncate(&hint, max), true);
    }
    let title = page.title().trim();
    if title.is_empty() {
        (truncate("Untitled", max), true)
    } else {
        (truncate(page.title(), max), false)
    }
}

/// A collapsed section's header: the page title, with room after it for
/// the label box (drawn with the other labels).
#[allow(clippy::too_many_arguments)]
fn draw_section_header(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    page: &Page,
    header: Rect,
    label_w: f32,
) {
    header.fill(canvas, theme.surface.0);
    let top = header.y + (header.h - m.line_height) / 2.0;
    let (title, untitled) = header_title(page, header, label_w, m);
    let color = if untitled { theme.dim.0 } else { theme.text.0 };
    let x = header.x + header_inset(m);
    draw_chars(canvas, fonts.title(), m, &title, x, top, color);
}

/// A stack's header: its name and how many notes it holds, then its
/// links from the right end leftwards: `hide` (or `show`), then while it
/// shows `focus` (or `share`) if the other stack shows too, and `even`
/// (or `main`) if it holds more than one note. Returns the links' hit
/// rectangles, clipped to `full`.
fn draw_stack_header(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    stack: &StackBox,
    full: Rect,
    hover: &Hit,
) -> Vec<(Hit, Rect)> {
    let (m, theme) = (scene.metrics, scene.theme);
    // A caption on the background, not part of the surface: the
    // sections' headers below it are outlined on their own.
    let header = stack.header;
    header.fill(canvas, theme.background.0);
    let top = header.y + (header.h - m.line_height) / 2.0;
    let mut x = header.right() - m.px(SECTION_PAD);
    let mut hits = Vec::new();
    for (link, text) in stack_links(&scene.stacks, stack.stack, stack.count) {
        x -= fonts.info.width(text);
        let hit = Hit::Stack(stack.stack, link);
        let hovered = *hover == hit;
        let rect = draw_link(
            canvas,
            &mut fonts.info,
            m,
            text,
            x,
            top,
            theme.info.0,
            hovered,
        );
        if let Some(visible) = Some(rect.intersect(&full)).filter(|r| r.h > 0.0) {
            hits.push((hit, visible));
        }
        x -= m.advance;
    }
    let name = match stack.stack {
        Stack::Recent => "Recent",
        Stack::Linked => "Linked",
    };
    let title = format!("{name} ({})", stack.count);
    let room = ((x - header.x - header_inset(m)) / m.advance).max(1.0) as usize;
    let x = header.x + header_inset(m);
    draw_chars(
        canvas,
        fonts.title(),
        m,
        &truncate(&title, room),
        x,
        top,
        theme.dim.0,
    );
    hits
}

/// The links in `stack`'s header, right to left, with their text: see
/// [`draw_stack_header`].
pub fn stack_links(stacks: &Stacks, stack: Stack, count: usize) -> Vec<(StackLink, &'static str)> {
    let state = stacks.get(stack);
    let mut links = vec![(StackLink::Open, if state.open { "hide" } else { "show" })];
    if state.open && stacks.is_open(stack.other()) {
        let text = if stacks.focus == Some(stack) {
            "share"
        } else {
            "focus"
        };
        links.push((StackLink::Focus, text));
    }
    if state.open && count > 1 {
        let text = match state.split {
            Split::Main => "even",
            Split::Even => "main",
        };
        links.push((StackLink::Split, text));
    }
    links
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
            0 => return LineStyle::default(),
            l if l == linked_line || linked_line == 0 => theme.text.0,
            _ => theme.dim.0,
        };
        paragraph_style(page, line, color, theme.dim.0, theme)
    });
}

/// A dashed rule between a log or file note's header and its text, in
/// the middle of the gap below the header, as wide as the text.
fn draw_header_rule(canvas: &mut Canvas, scene: &Scene, page: &Page, area: &TextArea) {
    if page.log().is_none() {
        return;
    }
    let lines = &area.layout.lines;
    let Some(header) = lines.get(page.body_start() - 1) else {
        return;
    };
    let below = lines
        .get(page.body_start())
        .map_or(header.bottom + scene.metrics.px(HEADER_GAP), |l| l.top);
    let m = scene.metrics;
    let bw = border_width(m);
    let y = area.origin + (header.bottom + below - bw) / 2.0;
    let margin = area.x - area.clip.x;
    let (x0, x1) = (area.x, area.clip.right() - margin);
    if y + bw < area.clip.y || y > area.clip.y + area.clip.h || x1 <= x0 {
        return;
    }
    area.clip.clip(canvas);
    let dash = m.px(DASH).max(1.0) as i32;
    let color = scene.theme.border.0;
    canvas.dashed_hline(
        x0 as i32,
        x1 as i32,
        y.round() as i32,
        bw as i32,
        dash,
        color,
    );
    canvas.reset_clip();
}

/// How paragraph `line` of `page` is drawn: as a log note's header line,
/// a table row or with its markdown.
fn paragraph_style(page: &Page, line: usize, color: Rgb, dim: Rgb, theme: &Theme) -> LineStyle {
    if let Some(kind) = page.log_line(line) {
        return log_style(page, line, kind, color, theme);
    }
    let text = page.buffer().line(line);
    if !page.is_table_row(line) {
        return markdown_style(text, color, dim);
    }
    let next = page.buffer().lines().get(line + 1);
    let header = next.is_some_and(|n| table::is_separator(n));
    table_style(text, header, color, dim)
}

/// How header line `line` of log or file note `page` is drawn: the
/// conflict in `info`, the time in the info face but `color`, then the
/// `executable?` checkbox in the info face but `dim` and Run as a link;
/// the labels as links, the name and path after them in `color`, the
/// path in `important` while its file could not be used.
fn log_style(page: &Page, line: usize, kind: LogLine, color: Rgb, theme: &Theme) -> LineStyle {
    let length = page.buffer().line_len(line);
    let whole = |color| LineStyle {
        spans: vec![Span::new(0..length, color, Face::Info)],
    };
    match kind {
        LogLine::Conflict => return whole(theme.info.0),
        LogLine::Time => return time_style(page, line, color, theme),
        LogLine::Links | LogLine::Input => {}
    }
    let conflict = page.log().is_some_and(|l| l.conflict);
    let mut spans = Vec::new();
    let mut from = 0;
    for (cols, link) in page.log_links(line) {
        spans.push(Span::new(from..cols.start, color, Face::Regular));
        spans.push(Span {
            underline: true,
            ..Span::new(cols.clone(), theme.info.0, Face::Info)
        });
        from = cols.end;
        if link == LogLink::Input && conflict {
            spans.push(Span::new(from..length, theme.important.0, Face::Regular));
            from = length;
        }
    }
    spans.push(Span::new(from..length, color, Face::Regular));
    spans.retain(|s| !s.cols.is_empty());
    LineStyle { spans }
}

/// How a log note's time line is drawn: the time in the info face and
/// `color`, the checkbox in the info face and `dim`, Run, the shortcuts
/// and "add shortcut" as links, each shortcut's "delete" in `important`.
fn time_style(page: &Page, line: usize, color: Rgb, theme: &Theme) -> LineStyle {
    let length = page.buffer().line_len(line);
    let mut spans = Vec::new();
    let mut from = 0;
    for (cols, link) in page.log_links(line) {
        spans.push(Span::new(from..cols.start, color, Face::Info));
        let underlined = |color| Span {
            underline: true,
            ..Span::new(cols.clone(), color, Face::Info)
        };
        spans.push(match link {
            LogLink::Run | LogLink::AddShortcut | LogLink::Shortcut(_) => underlined(theme.info.0),
            LogLink::DeleteShortcut(_) => underlined(theme.important.0),
            _ => Span::new(cols.clone(), theme.dim.0, Face::Info),
        });
        from = cols.end;
    }
    spans.push(Span::new(from..length, color, Face::Info));
    spans.retain(|s| !s.cols.is_empty());
    LineStyle { spans }
}

/// How table row `text` is drawn: pipes as dim rules, a separator row as
/// a dim rule across, and cell text with its emphasis, bold in the
/// `header` row.
fn table_style(text: &str, header: bool, color: Rgb, dim: Rgb) -> LineStyle {
    let rule = |cols: std::ops::Range<usize>, glyph| Span {
        glyph: Some(glyph),
        ..Span::new(cols, dim, Face::Regular)
    };
    let pipes = table::pipes(text);
    let mut spans = Vec::new();
    if table::is_separator(text) {
        let last = pipes.len().saturating_sub(1);
        for (i, &p) in pipes.iter().enumerate() {
            let glyph = match i {
                0 => RULE_LEFT,
                i if i == last => RULE_RIGHT,
                _ => RULE_CROSS,
            };
            spans.push(rule(p..p + 1, glyph));
            let to = pipes.get(i + 1).copied().unwrap_or(text.chars().count());
            spans.push(rule(p + 1..to, RULE_H));
        }
    } else {
        spans.extend(pipes.iter().map(|&p| rule(p..p + 1, RULE_V)));
        let base = Style {
            bold: header,
            ..Style::default()
        };
        for cell in table::cells(text) {
            for run in markdown::inline_runs(text, cell.text, base) {
                let face = Face::text(run.style.bold, run.style.italic);
                spans.push(match run.syntax {
                    true => Span::new(run.cols, dim, Face::Regular),
                    false => Span {
                        underline: run.style.underline,
                        ..Span::new(run.cols, color, face)
                    },
                });
            }
        }
    }
    spans.retain(|s| !s.cols.is_empty());
    LineStyle { spans }
}

/// How paragraph `text` is drawn with its markdown: text in `color` with
/// its emphasis and heading style, syntax characters in `dim` (a bullet's
/// `-`, `*` or `+` as a `•`, `–` or `→` by its depth).
fn markdown_style(text: &str, color: Rgb, dim: Rgb) -> LineStyle {
    let paragraph = markdown::parse(text);
    let bullet = match paragraph.block {
        Block::Bullet { bullet } => Some(bullet),
        _ => None,
    };
    // A ticked task's text is done with: drawn dim, like its box.
    let check = paragraph.check;
    let color = match check {
        Some(c) if c.checked => dim,
        _ => color,
    };
    let mut spans = Vec::with_capacity(paragraph.runs.len() + 4);
    for run in paragraph.runs {
        if run.syntax {
            // Dim, but for the bullet and the checkbox in it (open, in
            // the text's color).
            let mut from = run.cols.start;
            let mut marks: Vec<Span> = Vec::new();
            if let Some(b) = bullet.filter(|b| run.cols.contains(b)) {
                marks.push(Span {
                    glyph: Some(bullet_glyph(b)),
                    ..Span::new(b..b + 1, dim, Face::Regular)
                });
            }
            if let Some(c) = check.filter(|c| run.cols.contains(&c.col)) {
                marks.push(Span {
                    check: Some(c.checked),
                    ..Span::new(c.col..c.col + 3, color, Face::Regular)
                });
            }
            for mark in marks {
                spans.push(Span::new(from..mark.cols.start, dim, Face::Regular));
                from = mark.cols.end;
                spans.push(mark);
            }
            spans.push(Span::new(from..run.cols.end, dim, Face::Regular));
        } else {
            let style = run.style;
            spans.push(Span {
                underline: style.underline,
                ..Span::new(run.cols, color, Face::text(style.bold, style.italic))
            });
        }
    }
    spans.retain(|s| !s.cols.is_empty());
    LineStyle { spans }
}

/// The bar across the top while a section is expanded: surface, with a
/// rule below. Its label box is drawn with the other labels; without a
/// link it says so.
/// Returns where its pin link is.
fn draw_top_bar(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    scene: &Scene,
    top: Rect,
    hover: &Hit,
) -> Vec<(Hit, Rect)> {
    let (m, theme) = (scene.metrics, scene.theme);
    top.fill(canvas, theme.surface.0);
    if let (None, Some(text)) = (scene.expanded, scene.banner) {
        // A title alone: nothing to pin.
        let x = (top.w - fonts.info.width(text)) / 2.0;
        let y = top.y + (top.h - m.line_height) / 2.0;
        top.clip(canvas);
        draw_link(canvas, &mut fonts.info, m, text, x, y, theme.info.0, false);
        canvas.reset_clip();
        return Vec::new();
    }
    if scene.expanded_link().is_none() {
        let text = NOT_LINKED;
        let x = (top.w - fonts.info.width(text)) / 2.0;
        let y = top.y + (top.h - m.line_height) / 2.0;
        top.clip(canvas);
        draw_link(canvas, &mut fonts.info, m, text, x, y, theme.dim.0, false);
        canvas.reset_clip();
    }
    let pinned = scene.expanded.is_some_and(|e| e.pinned);
    let text = if pinned { UNPIN } else { PIN };
    let x = top.right() - m.px(PADDING) - fonts.info.width(text);
    let y = top.y + (top.h - m.line_height) / 2.0;
    top.clip(canvas);
    let hit = Hit::TogglePin;
    let hovered = *hover == hit;
    let rect = draw_link(
        canvas,
        &mut fonts.info,
        m,
        text,
        x,
        y,
        theme.info.0,
        hovered,
    );
    canvas.reset_clip();
    vec![(hit, rect)]
}

/// A blocky scrollbar: a background track and a surface thumb, in the
/// selection color while hovered or dragged. With `border`, the thumb has
/// a border that thick on its left, top and bottom (its right side is the
/// window's edge); without, the caller outlines it. The thumb's shape
/// follows the chrome's border `theme`: square, with rounded corners cut
/// back to the track.
pub(crate) fn draw_scrollbar(
    canvas: &mut Canvas,
    theme: &Theme,
    bar: &Scrollbar,
    border: Option<f32>,
    chrome: BorderTheme,
) {
    bar.track.fill(canvas, theme.background.0);
    let t = bar.thumb;
    t.fill(canvas, theme.surface.0);
    let Some(border) = border else {
        return;
    };
    for edge in [
        Rect { w: border, ..t },
        Rect { h: border, ..t },
        Rect {
            y: t.bottom() - border,
            h: border,
            ..t
        },
    ] {
        edge.fill(canvas, theme.border.0);
    }
    // Its corners cut back to the track: round, chamfered or
    // not at all (square).
    let radius = (2.0 * border).max(2.0).round() as i32;
    let thumb = t.outline();
    for (px, py) in shaped_cut(chrome, thumb, radius) {
        canvas.fill_rect(px, py, 1, 1, theme.background.0);
    }
}

/// `text` cut to `max` chars, ending in an ellipsis if shortened.
/// Columns of text across the right panel `panel` while it has no
/// sections.
fn empty_panel_columns(panel: Rect, m: &Metrics) -> usize {
    ((panel.w - 2.0 * m.px(PADDING)) / m.advance).max(1.0) as usize
}

/// What the right panel shows without sections, wrapped at `columns`:
/// a hint, a blank row, then the help (with `help`) or the key for it,
/// each row with whether it is a heading.
fn empty_panel_rows(
    columns: usize,
    help: bool,
    keys: &notegraph_core::settings::KeyBindings,
    runs: &crate::help::RunKeys,
) -> Vec<(bool, String)> {
    let hint = ["Notes linked to this", "paragraph appear here.", ""];
    let hint = hint.iter().map(|text| (false, text.to_string()));
    let help = match help {
        true => crate::help::wrapped(columns, keys, runs),
        false => vec![(
            false,
            format!(
                "{}: help",
                crate::keymap::key_for_keys(&crate::overlay::MenuAction::Help, keys)
            ),
        )],
    };
    hint.chain(help).collect()
}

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
mod tests;
