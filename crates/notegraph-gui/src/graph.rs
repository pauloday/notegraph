//! The canvas view (experimental, "Map" in the menu): every note drawn
//! at its place on the 2D canvas, with its links as curves between them.
//!
//! Notes are placed by the core's grid layout (`grid::cells` and
//! `table_layout`), the same arrangement at every zoom, one canvas unit
//! to a logical pixel at full size.
//! Zooming out shrinks notes and their text with the canvas, every note
//! keeping all of its text, down to [`FULL_ZOOM`]. Below that the map
//! is an overview, the one change of size: every note alike (but for
//! notes resized by hand, which keep their own size), showing its
//! title alone as large as fits, the text shrinking with the canvas down
//! to 4 logical pixels. In the overview
//! notes are moved by dragging them, on the grid shown while they are.
//! The view zooms with the wheel and pans by dragging; Esc leaves it.
//!
//! Canvas files linked to the open one are drawn round it, each in its
//! slot of the grid of canvases with its own background, borders between
//! them (see [`GraphView::canvas_map`]); in the overviews their notes are
//! dragged as the open file's are, into any canvas, and in the canvas
//! overview groups and whole canvases are.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use notegraph_core::grid::{self, table_layout, Cell, GroupKind};
use notegraph_core::jsoncanvas::{COLUMN_GAP, ROW_GAP};
use notegraph_core::map_keys::Dir;
use notegraph_core::session;
use notegraph_core::settings::{BorderTheme, Wallpaper};
use notegraph_core::wrap::wrap;
use notegraph_core::{Color, Cursor, LinkId, NodeId, Page, TextBuffer, Theme};

use crate::backdrop::{Backdrop, Waker};
use crate::canvas::{chamfer_size, corner_radius, shaped_cut, Canvas, Rgb};
use crate::editor::{Face, TextArea, TextLayout};
use crate::profile;
use crate::view::{
    border_width, draw_chars, draw_hint_page, draw_page, hint_page, overview_layout,
    overview_title_layout, page_layout, paragraph_link_color, Fonts, LinkRef, Metrics, Rect, Scene,
    Scrollbar, DASH, LABEL_MAX_COLUMNS, PADDING,
};
use crate::wallpaper::{self, hash};

pub(crate) mod canvases;
use canvases::ShownCanvas;
pub use canvases::{Dragged, LoadedCanvas};

/// Space between a label's frame and its text, in logical pixels.
const MAP_LABEL_PAD: f32 = 8.0;

/// The least room kept between a label and any note, in logical pixels.
const LABEL_CLEARANCE: f32 = 16.0;

/// The fewest columns a label wraps to, however little room its link
/// leaves.
const LABEL_MIN_COLUMNS: usize = 8;

/// Width of a tall note's scrollbar track, inside its frame, in logical
/// pixels.
const NOTE_SCROLLBAR: f32 = 14.0;
/// How near the window's edges, in logical pixels, the cursor of a note
/// typed into on the map may come before the canvas pans.
const AUTOPAN_MARGIN: f32 = 48.0;

/// The places along a link's curve its label is tried at, as `t` values
/// out from the middle, each tried on alternating sides of the curve.
const LABEL_TS: [f32; 7] = [0.5, 0.625, 0.375, 0.75, 0.25, 0.875, 0.125];
/// How many places up and down the default label spot [`curve_label`] tries.
const LABEL_TRIES: usize = 24;

/// Extra room between a label tried on the side of its curve and the
/// curve itself, beyond half the curve's width, in logical pixels.
const LABEL_SIDE_GAP: f32 = 2.0;

/// The narrowest a note is at full size, in canvas units, whatever its
/// width setting and the window's.
const MIN_NODE_WIDTH: i64 = 120;

/// Space between a note's frame and its text, in logical pixels.
const NODE_PAD: f32 = 12.0;

/// How much of a note, across and down, panning keeps in the window...
const MIN_VISIBLE: f32 = 0.1;

/// ...and at least this much of it, in logical pixels.
const MIN_VISIBLE_PX: f32 = 60.0;

/// The zoom below which the map is the overview: notes keep all their
/// text, shrinking with the canvas, down to here, where it is too small
/// to read well.
pub const OVERVIEW_ZOOM: f32 = 0.5;

/// The zoom below which notes stop keeping all their text: 15% below
/// [`OVERVIEW_ZOOM`], so contents stay readable a little longer when
/// zooming out.
pub const FULL_ZOOM: f32 = OVERVIEW_ZOOM * 0.85;

/// The zoom below which the map is the group overview: groups become
/// blocks, and notes solid boxes of their colors over them, with their
/// links but not the links' labels.
pub const GROUP_OVERVIEW_ZOOM: f32 = 0.15;

/// The zoom below which the map is the canvas overview: every canvas
/// file with its notes and groups as solid boxes.
pub const CANVAS_OVERVIEW_ZOOM: f32 = 0.1;

/// How much larger than with the canvas the overview draws its text.
const OVERVIEW_EMPHASIS: f32 = 1.25;

/// Rows of a note's body the overview shows, under its title.
const OVERVIEW_ROWS: usize = 3;

/// Side of the square cell each stipple dot sits in, in logical pixels.
const STIPPLE_CELL: f32 = 4.0;

/// The share of cells a line layer marks, against a dot layer as dense:
/// a line is about two and a half dots' worth of pixels.
const LINE_INK: f32 = 0.4;

/// The same for a circle layer: a ring is about seven dots' worth.
const CIRCLE_INK: f32 = 0.15;

/// The longest stipple line and widest stipple circle, in logical pixels.
const STIPPLE_MARK_MAX: f32 = 20.0;

/// The share of grid cells a middling stipple layer puts a dot in.
const STIPPLE_BASE_DENSITY: f32 = 0.5;

/// Side of a stipple dot's pixels, in logical pixels.
const STIPPLE_DOT: f32 = 1.0;

/// How far an edge leaves its note straight out, at least, in logical
/// pixels.
const EDGE_REACH: f32 = 40.0;

/// How much of themselves notes show, from full size outward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// All their text, shrinking with the canvas.
    Full,
    /// Titles alone, as large as fit, in notes all alike, on the grid
    /// notes are moved on.
    Overview,
    /// Groups as blocks with their name on their upper left edge, notes
    /// as solid boxes of their colors, and links without labels.
    GroupOverview,
    /// The canvas overview: every canvas, notes and groups as solid boxes
    /// and groups' names, smaller; notes, groups and whole canvases are
    /// dragged here.
    CanvasOverview,
}

/// How a group's border is drawn for its [`GroupKind`]: solid, a double
/// line, dashed or dotted, so each kind looks distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BorderStyle {
    Solid,
    Double,
    Dashed,
    Dotted,
}

impl BorderStyle {
    fn of(kind: GroupKind) -> Self {
        match kind {
            GroupKind::Freeform => Self::Solid,
            GroupKind::Row => Self::Double,
            GroupKind::Column => Self::Dashed,
            GroupKind::Stack => Self::Dotted,
        }
    }
}

/// A note as the canvas view draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub page: NodeId,
    /// The note's frame on screen.
    pub rect: Rect,
    /// The text shown in it, laid out from the frame's top left corner
    /// plus the padding, and `top` lower.
    pub text: TextLayout,
    /// How far below the padding the text starts: in the overview, half
    /// the room it leaves, so it is centred; above it, as far up as the
    /// note is scrolled (negative).
    pub top: f32,
    /// How far the note can scroll, on screen: how much taller its text
    /// is than its frame shows. 0 for a note shown whole.
    pub range: f32,
}

impl Node {
    /// The screen height of the text's top.
    pub fn text_top(&self, m: &Metrics) -> f32 {
        self.rect.y + m.px(NODE_PAD) + self.top
    }
}

/// A link drawn between two notes: a curve leaving each end sideways.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub link: LinkId,
    /// The curve's control points, from one end to the other.
    pub points: [(f32, f32); 4],
    pub label: String,
    /// Whether it touches the main note.
    pub primary: bool,
    /// The notes at its two ends.
    pub pages: [NodeId; 2],
}

impl Edge {
    /// Whether one of its ends is note `page`.
    pub fn touches(&self, page: &NodeId) -> bool {
        self.pages.contains(page)
    }

    /// The point `t` (0 to 1) along the curve.
    #[cfg(test)]
    pub fn at(&self, t: f32) -> (f32, f32) {
        bezier_at(&self.points, t)
    }
}

/// The one curve drawn between a pair of notes at full size, shared by
/// every link joining them: the curve between the pair's closest
/// paragraph anchors, and the links it stands for, in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct PairCurve {
    /// The notes at its two ends, in sorted order.
    pub pages: [NodeId; 2],
    /// The curve's control points, from one end to the other.
    pub points: [(f32, f32); 4],
    /// The links sharing it, in the order the document lists them.
    pub links: Vec<LinkId>,
}

/// A cell a dragged note lands in, with that note's own size in canvas
/// units if it was resized by hand (else `(0, 0)`: it fits any cell).
pub type LandingCell = (Cell, (i64, i64));

/// What is being edited in the canvas view, to draw with a cursor.
#[derive(Debug, Clone, Default)]
pub struct Editing<'a> {
    /// The note selected.
    pub note: Option<&'a NodeId>,
    /// Whether it is typed into, with a cursor (at full size).
    pub typing: bool,
    /// The label typed into, drawn from its buffer.
    pub label: Option<(LinkRef, &'a TextBuffer)>,
    /// The group whose label is typed into, and its text.
    pub group_label: Option<(&'a NodeId, &'a TextBuffer)>,
    /// Whether the cursor is in its blink's visible phase.
    pub cursor: bool,
    /// The background drawn so far, kept between frames; without it the
    /// background is drawn afresh.
    pub backdrop: Option<&'a RefCell<MapBackdrop>>,
    /// How far the note being moved has been dragged, on screen: it is
    /// drawn there, over the others.
    pub moving: Option<(f32, f32)>,
    /// The group being dragged in the group overview, and how far, on
    /// screen: its block is drawn there, over the others.
    pub moving_group: Option<(&'a NodeId, (f32, f32))>,
    /// While a group is being drawn in the overview: the snap grid is
    /// shown, the cells the rectangle dragged so far (on screen) touches
    /// highlighted.
    pub grouping: Option<Option<Rect>>,
    /// While a note is resized from the menu: the note and the size the
    /// pointer previews, in canvas units; the note is drawn at that size
    /// until a click sets it.
    pub resizing: Option<(&'a NodeId, (i64, i64))>,
    /// The notes selected on the map, drawn with a highlight frame.
    pub selected: &'a [NodeId],
    /// While a rubber-band drag selects notes: the rectangle dragged so
    /// far, on screen, drawn over the notes.
    pub band: Option<Rect>,
    /// The linked canvas the selected note, or the group being dragged,
    /// is in; `None` for the open file.
    pub canvas: Option<&'a NodeId>,
    /// While a note is dragged over this canvas in an overview: the
    /// cells it and every selected note with it would land in here,
    /// highlighted with the snap grid (the canvas the drag may cross
    /// into, not necessarily the source).
    pub drop_cells: Vec<LandingCell>,
    /// Which notes to draw: all (`None`); all but the pinned ones, with
    /// everything else (`Some(false)`); or the pinned ones alone
    /// (`Some(true)`), drawn over every canvas.
    pub layer: Option<bool>,
}

/// What decides how the map's background looks, apart from where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct BackdropKey {
    wallpaper: Wallpaper,
    theme: Theme,
    /// Physical pixels per logical pixel.
    scale: f32,
    shift: (i64, i64),
}

/// The map's background tiles, kept between frames, and those of the
/// backgrounds groups have of their own.
#[derive(Debug)]
pub struct MapBackdrop {
    map: Backdrop<BackdropKey>,
    /// Whether the last frame left some of the map's tiles to paint:
    /// another frame should follow soon to fill them in.
    pending: bool,
    /// One per background shown inside a group, dropped when none is.
    groups: Vec<Backdrop<BackdropKey>>,
    /// One per background of a linked canvas shown beside the open one.
    canvases: Vec<Backdrop<BackdropKey>>,
}

impl Default for MapBackdrop {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MapBackdrop {
    /// Tiles kept for the map, `waker` called from a background thread
    /// whenever a tile it painted is ready to show.
    pub fn new(waker: Option<Waker>) -> Self {
        Self {
            map: Backdrop::for_map(waker),
            pending: false,
            groups: Vec::new(),
            canvases: Vec::new(),
        }
    }

    /// Drops every tile, and the background threads, keeping the waker.
    pub fn clear(&mut self) {
        *self = Self::new(self.map.waker());
    }

    /// Whether the last frame left background tiles to paint, so another
    /// should be drawn soon.
    pub fn pending(&self) -> bool {
        self.pending
    }
}

/// What a click in the canvas view lands on.
#[derive(Debug, Clone, PartialEq)]
pub enum MapHit {
    /// A link's label box, at this column of its text.
    Label(LinkRef, usize),
    /// A curve shared by the links between two notes, with the links it
    /// stands for in document order: a click cycles through them (see
    /// [`cycle_link`]).
    Curve(Vec<LinkId>),
    /// A note, at this place in its text.
    Note(NodeId, Cursor),
    Nothing,
}

/// The notes selected on the map, as a set: shift-click adds or removes
/// one, a rubber-band drag selects an area, a command a whole group (the
/// group's own id included, so its container shows selected too).
/// Esc clears it. Kept in the order the notes were added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    notes: Vec<NodeId>,
}

impl Selection {
    /// Whether `page` is in the set.
    pub fn contains(&self, page: &NodeId) -> bool {
        self.notes.contains(page)
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// How many notes are selected.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// The selected notes, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &NodeId> {
        self.notes.iter()
    }

    /// Adds `page` if it is not in the set, removes it if it is.
    pub fn toggle(&mut self, page: &NodeId) {
        if let Some(at) = self.notes.iter().position(|n| n == page) {
            self.notes.remove(at);
        } else {
            self.notes.push(page.clone());
        }
    }

    /// Keeps only `page` in the set.
    pub fn collapse(&mut self, page: NodeId) {
        self.notes.clear();
        self.notes.push(page);
    }

    /// Replaces the set with `notes`, dropping any that repeat.
    pub fn set(&mut self, notes: impl IntoIterator<Item = NodeId>) {
        self.notes.clear();
        for note in notes {
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
    }

    /// Removes `page` from the set, if it is in.
    pub fn remove(&mut self, page: &NodeId) {
        self.notes.retain(|n| n != page);
    }

    /// Empties the set.
    pub fn clear(&mut self) {
        self.notes.clear();
    }
}

/// The notes whose frame intersects `rect`: a rubber-band drag's catch.
pub fn notes_within(nodes: &[Node], rect: &Rect) -> Vec<NodeId> {
    nodes
        .iter()
        .filter(|n| {
            let overlap = n.rect.intersect(rect);
            overlap.w > 0.0 && overlap.h > 0.0
        })
        .map(|n| n.page.clone())
        .collect()
}

/// Where the canvas view is looking.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphView {
    /// Screen position of the canvas origin, in physical pixels.
    pub origin: (f32, f32),
    /// Canvas scale: 1 is full size, showing whole notes.
    pub zoom: f32,
    /// Picks the background's pattern, new each time the map opens.
    pub seed: u64,
    /// How far each scrolled note is scrolled, in canvas units.
    pub scroll: HashMap<NodeId, f32>,
    /// The notes selected on the map (shift-click, rubber-band, group).
    pub selected: Selection,
}

impl GraphView {
    /// A full-size view centred on the main note (or the first one).
    pub fn new(scene: &Scene) -> Self {
        let mut view = Self {
            origin: (0.0, 0.0),
            zoom: 1.0,
            seed: fresh_seed(),
            scroll: HashMap::new(),
            selected: Selection::default(),
        };
        match scene.primary().map(|p| p.id().clone()) {
            Some(primary) => view.centre_on(scene, &primary),
            None => {
                if let Some(first) = scene.document.pages().first() {
                    view.centre_on(scene, &first.id().clone());
                }
            }
        }
        view
    }

    /// The background's pattern is offset by this many cells, so each
    /// seed shows another stretch of it.
    fn pattern_shift(&self) -> (i64, i64) {
        let spread = |bits: u64| (bits & 0xff_ffff) as i64 - 0x80_0000;
        (spread(self.seed), spread(self.seed >> 32))
    }

    /// Pans so `page`'s note is in the middle of the window; its top stays
    /// in view when it is taller than the window.
    pub fn centre_on(&mut self, scene: &Scene, page: &NodeId) {
        let Some(rect) = self
            .nodes(scene)
            .into_iter()
            .find(|n| n.page == *page)
            .map(|n| n.rect)
        else {
            return;
        };
        let dx = (scene.width - rect.w) / 2.0 - rect.x;
        let top = (scene.height - rect.h) / 2.0;
        let dy = top.max(scene.metrics.px(PADDING)) - rect.y;
        self.pan(scene, dx, dy);
    }

    /// Moves the canvas by (`dx`, `dy`) physical pixels, as far as the
    /// notes stay in frame.
    pub fn pan(&mut self, scene: &Scene, dx: f32, dy: f32) {
        self.origin = (self.origin.0 + dx, self.origin.1 + dy);
        self.keep_in_frame(scene);
    }

    /// Moves the canvas by (`dx`, `dy`) physical pixels with no clamping:
    /// while a drag pans, the view follows the pointer through empty
    /// space between canvases, and [`Self::keep_in_frame`] snaps it back
    /// when the drag is let go.
    pub fn pan_free(&mut self, dx: f32, dy: f32) {
        self.origin = (self.origin.0 + dx, self.origin.1 + dy);
    }

    /// Moves the canvas the least needed to keep a note in frame, of
    /// this file or a linked canvas beside it: at
    /// least [`MIN_VISIBLE`] of some note's width and of its height, and
    /// no less than [`MIN_VISIBLE_PX`] of either, stays inside the window.
    pub fn keep_in_frame(&mut self, scene: &Scene) {
        let least = scene.metrics.px(MIN_VISIBLE_PX);
        // For each note, the moves that would show enough of it; the
        // nearest such move to staying put wins.
        let best = |nodes: &[Node]| {
            let range = |start: f32, size: f32, window: f32| {
                let min = (size * MIN_VISIBLE).max(least).min(size).min(window);
                (min - start - size, window - min - start)
            };
            // Pinned notes stay put whatever the canvas does.
            nodes
                .iter()
                .filter(|n| scene.pinned_at(&n.page).is_none())
                .map(|n| {
                    let (x0, x1) = range(n.rect.x, n.rect.w, scene.width);
                    let (y0, y1) = range(n.rect.y, n.rect.h, scene.height);
                    (0.0f32.clamp(x0, x1), 0.0f32.clamp(y0, y1))
                })
                .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
        };
        let mut nodes = self.nodes(scene);
        let mut found = best(&nodes);
        // The linked canvases' notes count too, laid out only when none
        // of this file's is in frame already.
        if found != Some((0.0, 0.0)) && !scene.canvases.is_empty() {
            nodes.extend(self.neighbour_nodes(scene));
            found = best(&nodes);
        }
        if let Some((dx, dy)) = found {
            self.origin.0 += dx;
            self.origin.1 += dy;
        }
        // Whole pixels, so notes land exactly where they were kept.
        self.origin = (self.origin.0.round(), self.origin.1.round());
    }

    /// Keeps `note`'s cursor in sight while it is typed into: scrolls
    /// the note, if it is taller than it shows, the least needed to keep
    /// the cursor's row in it; then pans the canvas the least needed to
    /// keep that row [`AUTOPAN_MARGIN`] clear of the window's edges.
    pub fn follow_cursor(&mut self, scene: &Scene, note: &NodeId) {
        if self.reflowed() {
            return;
        }
        let m = self.text_metrics(scene);
        let Some(page) = scene.document.page(note) else {
            return;
        };
        let cursor = page.cursor();
        let row = |view: &Self| {
            let node = view.nodes(scene).into_iter().find(|n| &n.page == note)?;
            let (top, column) = node.text.cursor_position(cursor, &m);
            let line = node.text.lines[cursor.line].metrics(&m);
            Some((node, top, column, line.line_height(), line.advance()))
        };
        let Some((node, top, _, height, _)) = row(self) else {
            return;
        };
        if node.range > 0.0 {
            let pad = m.px(NODE_PAD);
            let scroll = -node.top;
            let view = node.rect.h - 2.0 * pad;
            if top < scroll {
                self.scroll_note_to(scene, &node, top);
            } else if top + height > scroll + view {
                self.scroll_note_to(scene, &node, top + height - view);
            }
        }
        let Some((node, top, column, height, advance)) = row(self) else {
            return;
        };
        if scene.pinned_at(note).is_some() {
            // Panning would not move it.
            return;
        }
        let y = node.text_top(&m) + top;
        let x = node.rect.x + m.px(NODE_PAD) + column as f32 * advance;
        let margin = scene.metrics.px(AUTOPAN_MARGIN);
        let pan = |at: f32, size: f32, window: f32| {
            let (low, high) = (margin, window - margin);
            if high - low < size {
                0.0
            } else if at < low {
                low - at
            } else if at + size > high {
                high - at - size
            } else {
                0.0
            }
        };
        self.origin.0 += pan(x, advance, scene.width);
        self.origin.1 += pan(y, height, scene.height);
    }

    /// Pans the least needed to bring `page`'s note into the window,
    /// [`AUTOPAN_MARGIN`] clear of its edges where it fits; a note taller
    /// or wider than that keeps its top or left side in view.
    pub fn reveal(&mut self, scene: &Scene, page: &NodeId) {
        let Some(rect) = self
            .nodes(scene)
            .into_iter()
            .find(|n| n.page == *page)
            .map(|n| n.rect)
        else {
            return;
        };
        let margin = scene.metrics.px(AUTOPAN_MARGIN);
        let pan = |at: f32, size: f32, window: f32| {
            let (low, high) = (margin, window - margin);
            if at < low || high - low < size {
                low - at
            } else if at + size > high {
                high - at - size
            } else {
                0.0
            }
        };
        let dx = pan(rect.x, rect.w, scene.width);
        let dy = pan(rect.y, rect.h, scene.height);
        self.pan(scene, dx, dy);
    }

    /// The labels of groups that have one, and of `editing` (a group and
    /// its label as typed so far, shown even empty), placed in the order
    /// the groups are drawn. Each is anchored to its group's box — across
    /// the top edge, two paddings in from the left corner — so it stays
    /// on the same edge while the map pans and zooms, and follows the box
    /// while the group is dragged.
    pub fn group_tags(&self, scene: &Scene, editing: Option<(&NodeId, &str)>) -> Vec<GroupTag> {
        let (_, groups) = self.layout(scene);
        let m = scene.metrics;
        let grid = m.info_grid();
        let pad = m.px(MAP_LABEL_PAD);
        let mut tags = Vec::new();
        for (id, rect) in groups {
            let typed = editing.filter(|(g, _)| **g == id).map(|(_, t)| t);
            let label = scene.document.group(&id).and_then(|g| g.label.as_deref());
            let text = match (typed, label) {
                (Some(text), _) => one_line(text),
                (None, Some(label)) if !label.trim().is_empty() => one_line(label.trim()),
                _ => continue,
            };
            // Room for the cursor after the last character.
            let chars = text.chars().count() + usize::from(typed.is_some());
            let size = (
                chars as f32 * grid.advance() + 2.0 * pad,
                grid.line_height() + 2.0 * pad,
            );
            // In the group overview the label is an editable area on the
            // upper left edge of the block, outside it, not a tag across
            // the edge. Elsewhere it always goes across the top edge, two
            // paddings in from the left corner, whatever covers it there.
            let r = if self.stage() == Stage::GroupOverview {
                Rect {
                    x: rect.x,
                    y: rect.y - size.1,
                    w: size.0,
                    h: size.1,
                }
            } else {
                Rect {
                    x: rect.x + 2.0 * pad,
                    y: rect.y - size.1 / 2.0,
                    w: size.0,
                    h: size.1,
                }
            };
            tags.push(GroupTag {
                group: id,
                rect: r,
                text,
            });
        }
        tags
    }

    /// The group whose label is at (`x`, `y`), and the column of its
    /// text there; `editing` as for [`Self::group_tags`].
    pub fn group_tag_at(
        &self,
        scene: &Scene,
        editing: Option<(&NodeId, &str)>,
        x: f32,
        y: f32,
    ) -> Option<(NodeId, usize)> {
        let tag = self
            .group_tags(scene, editing)
            .into_iter()
            .rev()
            .find(|t| t.rect.contains(x, y))?;
        let m = scene.metrics;
        let from = x - tag.rect.x - m.px(MAP_LABEL_PAD);
        let col = (from / m.info_grid().advance()).round().max(0.0) as usize;
        Some((tag.group, col.min(tag.text.chars().count())))
    }

    /// Scrolls `note` by `dy` screen pixels, if it is taller than shown.
    /// Whether it is.
    pub fn scroll_note(&mut self, scene: &Scene, note: &NodeId, dy: f32) -> bool {
        if self.reflowed() {
            return false;
        }
        let Some(node) = self.nodes(scene).into_iter().find(|n| &n.page == note) else {
            return false;
        };
        if node.range <= 0.0 {
            return false;
        }
        self.scroll_note_to(scene, &node, -node.top + dy);
        true
    }

    /// The scrollbar of `note`, if it is taller than it shows: a thumb
    /// jutting from its right edge, travelling the empty strip beside it
    /// (the track, never drawn) as the note scrolls.
    pub fn note_scrollbar(&self, scene: &Scene, note: &NodeId) -> Option<Scrollbar> {
        let node = self.nodes(scene).into_iter().find(|n| &n.page == note)?;
        self.bar_of(scene, &node)
    }

    fn bar_of(&self, scene: &Scene, node: &Node) -> Option<Scrollbar> {
        if self.reflowed() || node.range <= 0.0 {
            return None;
        }
        let m = self.text_metrics(scene);
        let width = m.px(NOTE_SCROLLBAR).max(4.0).round();
        let track = Rect {
            x: node.rect.right(),
            w: width,
            ..node.rect
        };
        Some(Scrollbar::new(
            track,
            -node.top,
            node.range,
            node.rect.h,
            &m,
        ))
    }

    /// The thumb jutting from `selected`'s right edge, if it has one.
    fn jut(
        &self,
        scene: &Scene,
        nodes: &[Node],
        selected: Option<&NodeId>,
    ) -> Option<(NodeId, Rect)> {
        let node = nodes.iter().find(|n| Some(&n.page) == selected)?;
        let bar = self.bar_of(scene, node)?;
        Some((node.page.clone(), bar.thumb))
    }

    /// Scrolls `note` so its scrollbar's thumb has its top at screen `y`.
    pub fn drag_note_thumb(&mut self, scene: &Scene, note: &NodeId, top: f32) {
        let Some(node) = self.nodes(scene).into_iter().find(|n| &n.page == note) else {
            return;
        };
        if let Some(bar) = self.bar_of(scene, &node) {
            self.scroll_note_to(scene, &node, bar.scroll_for(top));
        }
    }

    /// Sets how far `node` is scrolled to `to` screen pixels, within its
    /// range.
    fn scroll_note_to(&mut self, scene: &Scene, node: &Node, to: f32) {
        let scale = unit(scene.metrics) * self.zoom;
        let to = to.clamp(0.0, node.range);
        self.scroll.insert(node.page.clone(), to / scale);
    }

    /// Where the view looks, to keep in the notes file: the canvas point
    /// at the window's centre, the zoom, how far notes are scrolled, and
    /// the selected `note`.
    pub fn session(&self, scene: &Scene, note: Option<NodeId>) -> session::MapView {
        let scale = unit(scene.metrics) * self.zoom;
        // To a tenth of a unit, and the zoom to four places: what the
        // view can show, without float noise in the file.
        let tenth = |v: f64| (v * 10.0).round() / 10.0;
        let centre = |window: f32, origin: f32| tenth(((window / 2.0 - origin) / scale) as f64);
        let mut scroll: Vec<_> = self
            .scroll
            .iter()
            .map(|(id, by)| (id.clone(), *by as f64))
            .collect();
        scroll.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        session::MapView {
            centre: (
                centre(scene.width, self.origin.0),
                centre(scene.height, self.origin.1),
            ),
            zoom: (self.zoom as f64 * 1e4).round() / 1e4,
            note,
            scroll,
        }
    }

    /// A view looking where `saved` says, within the zoom limits, keeping
    /// some note in frame.
    pub fn restored(scene: &Scene, saved: &session::MapView) -> Self {
        let mut view = Self::new(scene);
        view.zoom = (saved.zoom as f32).clamp(min_zoom(scene), 1.0);
        let scale = unit(scene.metrics) * view.zoom;
        view.origin = (
            (scene.width / 2.0 - saved.centre.0 as f32 * scale).round(),
            (scene.height / 2.0 - saved.centre.1 as f32 * scale).round(),
        );
        view.scroll = saved
            .scroll
            .iter()
            .filter(|(id, _)| scene.document.page(id).is_some())
            .map(|(id, by)| (id.clone(), *by as f32))
            .collect();
        view.keep_in_frame(scene);
        view
    }

    /// Scales the canvas by `factor` about the screen point `at`, within
    /// the zoom limits.
    pub fn zoom_at(&mut self, scene: &Scene, factor: f32, at: (f32, f32)) {
        let zoom = (self.zoom * factor).clamp(min_zoom(scene), 1.0);
        let crossing = (zoom >= FULL_ZOOM) != (self.zoom >= FULL_ZOOM);
        // The overview places notes differently: crossing into or out of
        // it keeps the note nearest `at` where it was against `at`, as a
        // share of its frame, so zooming back returns to the same place.
        let anchor = crossing.then(|| self.anchor(scene, at)).flatten();
        let ratio = zoom / self.zoom;
        self.origin = (
            at.0 - (at.0 - self.origin.0) * ratio,
            at.1 - (at.1 - self.origin.1) * ratio,
        );
        self.zoom = zoom;
        if let Some((page, fx, fy)) = anchor {
            if let Some(node) = self.nodes(scene).into_iter().find(|n| n.page == page) {
                let r = node.rect;
                self.origin.0 += at.0 - (r.x + fx * r.w);
                self.origin.1 += at.1 - (r.y + fy * r.h);
            }
        }
        self.keep_in_frame(scene);
    }

    /// The note nearest the screen point `at`.
    pub fn nearest_to(&self, scene: &Scene, at: (f32, f32)) -> Option<NodeId> {
        self.anchor(scene, at).map(|(page, ..)| page)
    }

    /// The note nearest the screen point `at`, and where `at` is against
    /// its frame, as shares of its width and height.
    fn anchor(&self, scene: &Scene, at: (f32, f32)) -> Option<(NodeId, f32, f32)> {
        let gap = |r: &Rect| {
            let dx = (r.x - at.0).max(at.0 - r.right()).max(0.0);
            let dy = (r.y - at.1).max(at.1 - (r.y + r.h)).max(0.0);
            dx.hypot(dy)
        };
        let node = self
            .nodes(scene)
            .into_iter()
            .min_by(|a, b| gap(&a.rect).total_cmp(&gap(&b.rect)))?;
        let r = node.rect;
        let fx = (at.0 - r.x) / r.w.max(1.0);
        let fy = (at.1 - r.y) / r.h.max(1.0);
        Some((node.page, fx, fy))
    }

    /// Every note's frame on screen, as tall as the text it shows.
    pub fn nodes(&self, scene: &Scene) -> Vec<Node> {
        self.layout(scene).0
    }

    /// The groups' boxes on screen, in the order drawn (the last on
    /// top), once notes keep to the grid.
    #[cfg(test)]
    pub fn groups(&self, scene: &Scene) -> Vec<(NodeId, Rect)> {
        self.layout(scene).1
    }

    /// The group whose box holds (`x`, `y`), the topmost, a note in it
    /// included; none over a pinned note, which keeps to no cell.
    pub fn group_at(&self, scene: &Scene, x: f32, y: f32) -> Option<NodeId> {
        let (nodes, groups) = self.layout(scene);
        let top = nodes.iter().rev().find(|n| n.rect.contains(x, y));
        if top.is_some_and(|n| scene.pinned_at(&n.page).is_some()) {
            return None;
        }
        groups
            .into_iter()
            .rev()
            .find(|(_, r)| r.contains(x, y))
            .map(|(id, _)| id)
    }

    /// The notes and the groups' boxes on screen.
    fn layout(&self, scene: &Scene) -> (Vec<Node>, Vec<(NodeId, Rect)>) {
        self.layout_with(scene, None)
    }

    /// [`Self::layout`], with note `resize`'s size drawn in its place:
    /// the live preview while a resize is dragged.
    fn layout_with(
        &self,
        scene: &Scene,
        resize: Option<(&NodeId, (i64, i64))>,
    ) -> (Vec<Node>, Vec<(NodeId, Rect)>) {
        let scale = unit(scene.metrics) * self.zoom;
        let m = &self.text_metrics(scene);
        let pad = m.px(NODE_PAD);
        let w = self.node_width(scene);
        let stage = self.stage();
        let pages = scene.document.pages().iter();
        // Every stage keeps to the grid of cells: notes are moved on it
        // in the overviews, and once arranged by hand at every zoom.
        let cells = grid::cells(scene.document);
        // A note resized by hand is drawn at its own width and height;
        // its text wraps to the wider box.
        let dims = |id: &NodeId| {
            if resize.is_some_and(|(page, _)| page == id) {
                return resize.map(|(_, size)| size);
            }
            scene.document.page(id).and_then(|p| p.dimensions())
        };
        let stage_scale = match stage {
            Stage::Full => self.text_scale(scene),
            _ => self.zoom,
        };
        let width_of = |id: &NodeId| match dims(id) {
            Some((dw, _)) => dw as f32 * unit(scene.metrics) * stage_scale,
            None => w,
        };
        // Notes are placed by their height at full size, so zooming only
        // scales where they are; in the overview, all alike, by the
        // overview's box, which scales with the canvas too.
        let (mut texts, sizes, tall) = if stage == Stage::Full {
            let texts: HashMap<&NodeId, TextLayout> = pages
                .map(|page| {
                    let columns = text_columns(width_of(page.id()), pad, m);
                    (page.id(), page_layout(page, columns, m))
                })
                .collect();
            let mut heights = texts
                .iter()
                .map(|(id, text)| (*id, text.height + 2.0 * pad))
                .collect::<HashMap<_, _>>();
            // A resized note's height is its own, not its text's.
            for page in scene.document.pages() {
                if let Some((_, dh)) = dims(page.id()) {
                    heights.insert(page.id(), dh as f32 * unit(scene.metrics));
                }
            }
            let (mut slots, tall) = full_heights(scene, &heights, self.zoom);
            let widths = own_sizes(scene, &mut slots, resize);
            (texts, (widths, slots), tall)
        } else {
            // All alike in size, each showing its title alone, as large
            // as fits, but for notes resized by hand, at their own size.
            let mut slots = overview_heights(scene);
            let widths = own_sizes(scene, &mut slots, resize);
            let texts = pages
                .map(|page| {
                    let columns = text_columns(width_of(page.id()), pad, m);
                    let inner = slots[page.id()] as f32 * scale - 2.0 * pad;
                    (
                        page.id(),
                        overview_title_layout(scene.document, page, columns, inner, m),
                    )
                })
                .collect();
            (texts, (widths, slots), HashSet::new())
        };
        let (widths, slots) = sizes;
        // Notes in a row/column/stack group are placed per its kind
        // within its box; the boxes themselves keep to their cells.
        // Columns and rows are as big as their biggest notes, so resized
        // notes keep clear of the rest.
        let (width, height) = (|id: &NodeId| widths[id], |id: &NodeId| slots[id]);
        let places = table_layout(&grid::kind_cells(scene.document), width, height);
        let groups = grid::group_rects(scene.document.groups(), &cells, width, height);
        let (places, groups) = (places, groups);
        let groups = groups
            .into_iter()
            .map(|(id, r)| {
                let x = (self.origin.0 + r.x as f32 * scale).round();
                let y = (self.origin.1 + r.y as f32 * scale).round();
                let right = (self.origin.0 + (r.x + r.width) as f32 * scale).round();
                let bottom = (self.origin.1 + (r.y + r.height) as f32 * scale).round();
                let rect = Rect {
                    x,
                    y,
                    w: right - x,
                    h: bottom - y,
                };
                (id, rect)
            })
            .collect();
        let nodes = scene
            .document
            .pages()
            .iter()
            .filter_map(|page| {
                let place = places.get(page.id())?;
                let text = texts.remove(page.id())?;
                let h = text.height + 2.0 * pad;
                let slot = (slots[page.id()] as f32 * scale).floor();
                let (h, top, range) = match stage {
                    // At most its slot, which is at most most of the
                    // window; the rest scrolls.
                    // Only a note too tall for the cap scrolls: the
                    // canvas pans for the rest.
                    Stage::Full if !tall.contains(page.id()) => (h, 0.0, 0.0),
                    Stage::Full => {
                        let shown = h.min(slot.max(1.0));
                        let range = (h - shown).max(0.0);
                        let scrolled = self.scroll.get(page.id()).copied().unwrap_or(0.0);
                        let scrolled = (scrolled * scale).clamp(0.0, range).round();
                        (shown, -scrolled, range)
                    }
                    // Every note alike, its text centred.
                    Stage::Overview | Stage::GroupOverview | Stage::CanvasOverview => {
                        (slot, ((slot - h) / 2.0).max(0.0).round(), 0.0)
                    }
                };
                // A note resized by hand is drawn at its own size (or the
                // preview's, while a resize is dragged).
                let (w, h) = match dims(page.id()) {
                    Some((dw, dh)) => (
                        (dw as f32 * unit(scene.metrics) * stage_scale).round(),
                        (dh as f32 * unit(scene.metrics) * stage_scale).round(),
                    ),
                    None => (width_of(page.id()).round(), h),
                };
                Some(Node {
                    page: page.id().clone(),
                    rect: Rect {
                        x: (self.origin.0 + place.x as f32 * scale).round(),
                        y: (self.origin.1 + place.y as f32 * scale).round(),
                        w,
                        h,
                    },
                    text,
                    top,
                    range,
                })
            })
            .collect();
        (pin_nodes(scene, nodes), groups)
    }

    /// How big text is drawn at this zoom, against its usual size, in
    /// steps of half a pixel: with the canvas, and in the overview
    /// [`OVERVIEW_EMPHASIS`] times that.
    pub fn text_scale(&self, scene: &Scene) -> f32 {
        let t = match self.stage() {
            Stage::Full => self.zoom,
            Stage::Overview | Stage::GroupOverview | Stage::CanvasOverview => {
                self.zoom * OVERVIEW_EMPHASIS
            }
        };
        if t >= 1.0 {
            return 1.0;
        }
        let px = scene.metrics.font_px();
        ((px * t * 2.0).round() / 2.0).max(0.5) / px
    }

    /// Whether the map is an overview, where notes show only some of
    /// their text: zoomed out past [`FULL_ZOOM`].
    pub fn reflowed(&self) -> bool {
        self.stage() != Stage::Full
    }

    /// How much of themselves notes show at this zoom, without knowing
    /// whether the file has groups.
    pub fn stage(&self) -> Stage {
        if self.zoom >= FULL_ZOOM {
            Stage::Full
        } else if self.zoom >= GROUP_OVERVIEW_ZOOM {
            Stage::Overview
        } else if self.zoom >= CANVAS_OVERVIEW_ZOOM {
            Stage::GroupOverview
        } else {
            Stage::CanvasOverview
        }
    }

    /// The width of a note frame on screen. Until the overview, a note is
    /// as wide as its text scaled, so the text wraps as at full size.
    fn node_width(&self, scene: &Scene) -> f32 {
        let scale = match self.stage() {
            Stage::Overview | Stage::GroupOverview | Stage::CanvasOverview => self.zoom,
            Stage::Full => self.text_scale(scene),
        };
        (node_units(scene) as f32 * unit(scene.metrics) * scale).ceil()
    }

    /// Metrics for the text as drawn at this zoom.
    pub fn text_metrics(&self, scene: &Scene) -> Metrics {
        match self.text_scale(scene) {
            1.0 => *scene.metrics,
            t => scene.metrics.scaled(t),
        }
    }

    /// Covers the window in the background: a plain color, or the
    /// stipple or texture, fixed to the canvas, from `kept`'s tiles.
    fn draw_backdrop(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        kept: Option<&RefCell<MapBackdrop>>,
    ) {
        let mut kept = kept.map(RefCell::borrow_mut);
        if let Some(kept) = kept.as_deref_mut() {
            kept.pending = false;
        }
        if let Wallpaper::Solid(fill) = scene.wallpaper {
            return canvas.clear(fill.color(scene.theme).0);
        }
        let mut fresh = Backdrop::default();
        let backdrop = kept.as_deref_mut().map_or(&mut fresh, |k| &mut k.map);
        let (w, h) = canvas.size();
        let complete = self.draw_wallpaper(
            canvas,
            scene,
            scene.wallpaper,
            backdrop,
            (0, 0, w as i32, h as i32),
        );
        if let Some(kept) = kept.as_deref_mut() {
            kept.pending = !complete;
        }
    }

    /// Fills each group's box in `rects` that has a background of its
    /// own with it, inside its frame (`bw` thick), from `kept`'s tiles.
    fn draw_group_backdrops(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        (rects, bw): (&[(NodeId, Rect)], f32),
        kept: Option<&RefCell<MapBackdrop>>,
    ) {
        let mut kept = kept.map(RefCell::borrow_mut);
        let mut spare = kept
            .as_deref_mut()
            .map(|k| std::mem::take(&mut k.groups))
            .unwrap_or_default();
        let mut used: Vec<Backdrop<BackdropKey>> = Vec::new();
        let (width, height) = canvas.size();
        for (id, rect) in rects {
            let Some(group) = scene.document.group(id) else {
                continue;
            };
            let Some(wallpaper) = scene.group_background(group) else {
                continue;
            };
            let x0 = (rect.x + bw).round().max(0.0) as i32;
            let y0 = (rect.y + bw).round().max(0.0) as i32;
            let x1 = ((rect.x + rect.w - bw).round() as i32).min(width as i32);
            let y1 = ((rect.y + rect.h - bw).round() as i32).min(height as i32);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let area = (x0, y0, x1 - x0, y1 - y0);
            if let Wallpaper::Solid(fill) = wallpaper {
                canvas.fill_rect(area.0, area.1, area.2, area.3, fill.color(scene.theme).0);
                continue;
            }
            let key = self.backdrop_key(scene, wallpaper);
            let same = |b: &Backdrop<BackdropKey>| b.key() == Some(&key);
            let at = match used.iter().position(same) {
                Some(at) => at,
                None => {
                    let reused = spare.iter().position(same).map(|at| spare.swap_remove(at));
                    used.push(reused.unwrap_or_default());
                    used.len() - 1
                }
            };
            canvas.set_clip(area.0, area.1, area.2, area.3);
            self.draw_wallpaper(canvas, scene, wallpaper, &mut used[at], area);
            canvas.reset_clip();
        }
        if let Some(kept) = kept.as_deref_mut() {
            kept.groups = used;
        }
    }

    /// What decides how `wallpaper` looks on the map as it is now.
    fn backdrop_key(&self, scene: &Scene, wallpaper: Wallpaper) -> BackdropKey {
        BackdropKey {
            wallpaper,
            theme: *scene.theme,
            scale: scene.metrics.px(1.0),
            shift: self.pattern_shift(),
        }
    }

    /// Draws the stipple or texture `wallpaper`, fixed to the canvas,
    /// over `area` (on screen) from `backdrop`'s tiles. Returns whether
    /// every tile was drawn (see [`Backdrop::draw_within`]).
    fn draw_wallpaper(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        wallpaper: Wallpaper,
        backdrop: &mut Backdrop<BackdropKey>,
        area: (i32, i32, i32, i32),
    ) -> bool {
        let (m, theme) = (*scene.metrics, *scene.theme);
        let key = self.backdrop_key(scene, wallpaper);
        let origin = (self.origin.0.round() as i32, self.origin.1.round() as i32);
        // Painted on other threads, now or in the background: only plain
        // data is taken.
        let shift = key.shift;
        let paint = move |tile: &mut Canvas, origin: (i32, i32)| {
            paint_wallpaper_tile(tile, wallpaper, (&m, &theme), origin, shift);
        };
        backdrop.draw_within(canvas, key, origin, area, paint)
    }

    /// The groups' borders: each group's box edges in its own color
    /// (`bw` thick, on the edges), drawn in the style of its
    /// [`GroupKind`] — freeform solid, row a double line, column
    /// dashed, stack dotted — so each kind looks distinct. Where two
    /// solid borders lie on the same line, the overlap is drawn dashed
    /// in their two colors. The group being dragged (`moving_group`)
    /// has no border: the highlight shows where it would land. No grid
    /// lines are drawn.
    pub(crate) fn draw_group_borders(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        groups: &[(NodeId, Rect)],
        moving_group: Option<&NodeId>,
        selected: &[NodeId],
        bw: f32,
    ) {
        let theme = scene.theme;
        let t = bw.max(1.0) as i32;
        let dash = scene.metrics.px(DASH).max(1.0) as i32;
        // A freeform group's box is drawn whole, in its own border
        // theme — else the default, rounded — unless that is
        // square, when its segments below draw it.
        for (id, rect) in groups {
            if moving_group == Some(id) {
                continue;
            }
            let Some(g) = scene.document.group(id) else {
                continue;
            };
            let gtheme = g.border.unwrap_or_default();
            if gtheme == BorderTheme::Square || BorderStyle::of(g.kind) != BorderStyle::Solid {
                continue;
            }
            let color = scene
                .group_color(g)
                .and_then(|c| theme.canvas_color(c))
                .map_or(theme.border.0, |c| c.0);
            canvas.stroke_border(
                (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32),
                t,
                gtheme,
                color,
            );
        }
        // (vertical, line coordinate, from, to, color, style, theme)
        let mut segs: Vec<(bool, i32, i32, i32, u32, BorderStyle, BorderTheme)> = Vec::new();
        for (id, rect) in groups {
            if moving_group == Some(id) {
                continue;
            }
            let Some(g) = scene.document.group(id) else {
                continue;
            };
            let color = scene
                .group_color(g)
                .and_then(|c| theme.canvas_color(c))
                .map_or(theme.border.0, |c| c.0);
            let style = BorderStyle::of(g.kind);
            let gtheme = g.border.unwrap_or_default();
            let (x, y, w, h) = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            segs.push((false, y, x, x + w + t, color, style, gtheme));
            segs.push((false, y + h, x, x + w + t, color, style, gtheme));
            segs.push((true, x, y, y + h + t, color, style, gtheme));
            segs.push((true, x + w, y, y + h + t, color, style, gtheme));
        }
        let mut seg = |vertical: bool, at: i32, from: i32, to: i32, color: u32| {
            if vertical {
                canvas.fill_rect(at, from, t, to - from, color);
            } else {
                canvas.fill_rect(from, at, to - from, t, color);
            }
        };
        for &(vertical, at, from, to, color, style, gtheme) in &segs {
            match style {
                // Themed boxes were drawn above instead.
                BorderStyle::Solid if gtheme != BorderTheme::Square => {}
                BorderStyle::Solid => seg(vertical, at, from, to, color),
                BorderStyle::Double => {
                    seg(vertical, at, from, to, color);
                    seg(vertical, at + t, from, to, color);
                }
                BorderStyle::Dashed => {
                    let mut pos = from;
                    while pos < to {
                        let len = dash.min(to - pos);
                        seg(vertical, at, pos, pos + len, color);
                        pos += len + dash;
                    }
                }
                BorderStyle::Dotted => {
                    let mut pos = from;
                    while pos < to {
                        let len = t.min(to - pos);
                        seg(vertical, at, pos, pos + len, color);
                        pos += len + dash;
                    }
                }
            }
        }
        // Overlapping solid borders of two groups on one line: dashed in
        // both colors over the overlap.
        for (i, &(v1, at1, from1, to1, c1, s1, t1)) in segs.iter().enumerate() {
            for &(v2, at2, from2, to2, c2, s2, t2) in &segs[i + 1..] {
                if v1 != v2
                    || at1 != at2
                    || c1 == c2
                    || s1 != BorderStyle::Solid
                    || s2 != BorderStyle::Solid
                    // Themed boxes overlap without the dashed in-between.
                    || t1 != BorderTheme::Square
                    || t2 != BorderTheme::Square
                {
                    continue;
                }
                let (lo, hi) = (from1.max(from2), to1.min(to2));
                if lo >= hi {
                    continue;
                }
                let mut at = lo;
                let mut alt = false;
                while at < hi {
                    let len = dash.min(hi - at);
                    seg(v1, at1, at, at + len, if alt { c1 } else { c2 });
                    at += len;
                    alt = !alt;
                }
            }
        }
        // A selected group's container, framed dashed in the selection
        // color just outside its border.
        for (id, rect) in groups {
            if !selected.contains(id) || moving_group == Some(id) {
                continue;
            }
            let off = t;
            canvas.dashed_rect(
                (
                    rect.x as i32 - off,
                    rect.y as i32 - off,
                    rect.w as i32 + 2 * off,
                    rect.h as i32 + 2 * off,
                ),
                t,
                dash,
                theme.selection.0,
                theme.border.0,
            );
        }
    }

    /// The cells a dragged note and, when it is in a multi-selection,
    /// every selected note with it would land in, in `document`'s canvas:
    /// the drop `target` cell plus each selected note's cell shifted by
    /// the same delta, each with the size of the note landing there.
    fn landing_cells(
        document: &notegraph_core::Document,
        selected: &[NodeId],
        page: &NodeId,
        target: Cell,
    ) -> Vec<LandingCell> {
        // A note resized by hand needs its own size there; the rest fit
        // any cell.
        let size = |note: &NodeId| {
            document
                .page(note)
                .and_then(|p| p.dimensions())
                .unwrap_or((0, 0))
        };
        let mut out = vec![(target, size(page))];
        let cells = grid::cells(document);
        if selected.len() > 1 && selected.contains(page) {
            if let Some(&from) = cells.get(page) {
                let delta = Cell {
                    col: target.col - from.col,
                    row: target.row - from.row,
                };
                for note in selected {
                    if let Some(&c) = cells.get(note) {
                        let to = Cell {
                            col: c.col + delta.col,
                            row: c.row + delta.row,
                        };
                        if !out.iter().any(|(c, _)| *c == to) {
                            out.push((to, size(note)));
                        }
                    }
                }
            }
        }
        out
    }

    /// The cells in `targets` — where the dragged notes or group would
    /// land, each with the size of the note landing there (its column
    /// and row grow to fit it) — as one box inverting the pixels under it,
    /// extending half a gap past the outer cells plus half a border
    /// width. Drawn over the groups' backgrounds and borders, inverting
    /// them too, and under the links and notes, so the dragged note sits
    /// on top of it.
    fn draw_grid_highlight(&self, canvas: &mut Canvas, scene: &Scene, targets: &[LandingCell]) {
        let grid = self.grid(scene);
        let mut span: Option<(i64, i64, i64, i64)> = None;
        for &(cell, (w, h)) in targets {
            let r = grid.cell_rect(cell);
            let (x0, y0) = (r.x, r.y);
            let (x1, y1) = (r.x + r.width.max(w), r.y + r.height.max(h));
            span = Some(match span {
                None => (x0, y0, x1, y1),
                Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            });
        }
        let Some((x0, y0, x1, y1)) = span else {
            return;
        };
        let bw = frame_width(scene.metrics).max(1.0) as i32;
        let scale = unit(scene.metrics) * self.zoom;
        let gap_x = (COLUMN_GAP as f32 * scale / 2.0).round() as i32;
        let gap_y = (ROW_GAP as f32 * scale / 2.0).round() as i32;
        let x = (self.origin.0 + x0 as f32 * scale).round() as i32 - gap_x;
        let y = (self.origin.1 + y0 as f32 * scale).round() as i32 - gap_y;
        let w = ((x1 - x0) as f32 * scale).round() as i32 + 2 * gap_x + bw / 2;
        let h = ((y1 - y0) as f32 * scale).round() as i32 + 2 * gap_y + bw / 2;
        if w > 0 && h > 0 {
            canvas.invert_rect(x, y, w, h);
        }
    }

    /// Outlines the overview's cells from `span.0` to `span.1` in the
    /// selection, just outside each, so it shows round a note there.
    fn outline_cells(&self, canvas: &mut Canvas, scene: &Scene, span: (Cell, Cell)) {
        let grid = self.grid(scene);
        let scale = unit(scene.metrics) * self.zoom;
        let bw = frame_width(scene.metrics).max(1.0);
        for row in span.0.row..=span.1.row {
            for col in span.0.col..=span.1.col {
                let r = grid.cell_rect(Cell { col, row });
                let x = (self.origin.0 + r.x as f32 * scale - bw).round() as i32;
                let y = (self.origin.1 + r.y as f32 * scale - bw).round() as i32;
                let cw = (r.width as f32 * scale + 2.0 * bw) as i32;
                let ch = (r.height as f32 * scale + 2.0 * bw) as i32;
                canvas.stroke_rect(x, y, cw, ch, bw as i32, scene.theme.selection.0);
            }
        }
    }

    /// The grid the notes are placed on, in canvas units: each column as
    /// wide as its widest note and each row as tall as its tallest, as
    /// [`Self::layout`] places them.
    fn grid(&self, scene: &Scene) -> grid::GridLayout {
        let (widths, heights) = self.slot_sizes(scene);
        grid::grid_layout(
            &grid::cells(scene.document),
            |id| widths[id],
            |id| heights[id],
        )
    }

    /// The first and last of the overview's cells that `rect` (on screen)
    /// touches, if any.
    fn cells_within(&self, scene: &Scene, rect: &Rect) -> Option<(Cell, Cell)> {
        let grid = self.grid(scene);
        let scale = unit(scene.metrics) * self.zoom;
        let canvas = |v: f32, origin: f32| ((v - origin) / scale) as f64;
        let (c0, c1) = grid.columns.touching(
            canvas(rect.x, self.origin.0),
            canvas(rect.right(), self.origin.0),
        )?;
        let (r0, r1) = grid.rows.touching(
            canvas(rect.y, self.origin.1),
            canvas(rect.bottom(), self.origin.1),
        )?;
        Some((Cell { col: c0, row: r0 }, Cell { col: c1, row: r1 }))
    }

    /// The cells a group dragged over `rect` (on screen) in the overview
    /// would span.
    pub fn group_cells(&self, scene: &Scene, rect: &Rect) -> Option<(Cell, Cell)> {
        if self.stage() != Stage::Overview {
            return None;
        }
        self.cells_within(scene, rect)
    }

    /// What is at (`x`, `y`) to edit: a label (`editing`'s too, while it
    /// is empty), a note, or a curve shared by several links (which
    /// carries them all). Nothing once notes have reflowed, when their
    /// text is not all shown.
    /// `selected` is the note selected, whose scrollbar thumb moves
    /// its links' ends.
    pub fn hit(
        &self,
        scene: &Scene,
        x: f32,
        y: f32,
        editing: Option<LinkRef>,
        selected: Option<&NodeId>,
    ) -> MapHit {
        if self.reflowed() {
            return MapHit::Nothing;
        }
        let m = &self.text_metrics(scene);
        let nodes = self.nodes(scene);
        let edges = self.edges(scene, &nodes, selected);
        let labelled: Vec<&Edge> = edges
            .iter()
            .filter(|e| !e.label.is_empty() || Some(LinkRef::Doc(e.link)) == editing)
            .collect();
        // The labels keep clear of the groups' labels too, as drawn.
        let taken: Vec<Rect> = self
            .group_tags(scene, None)
            .into_iter()
            .map(|tag| tag.rect)
            .collect();
        let labels = place_labels(&curves(&labelled), &nodes, m, &scene.window(), &taken);
        for (edge, label) in labelled.into_iter().zip(labels) {
            if label.rect.contains(x, y) {
                let col = label.column_at(x, y, m);
                return MapHit::Label(LinkRef::Doc(edge.link), col.min(edge.label.chars().count()));
            }
        }
        let pad = m.px(NODE_PAD);
        for node in nodes.iter().rev() {
            if node.rect.contains(x, y) {
                let area = TextArea {
                    layout: &node.text,
                    x: node.rect.x + pad,
                    origin: node.text_top(m),
                    clip: node.rect,
                };
                return MapHit::Note(node.page.clone(), area.cursor_at(x, y, m));
            }
        }
        // A curve shared by a pair of notes, as drawn at full size.
        let reach = frame_width(m);
        for pair in pair_curves(&edges) {
            if curve_distance(&pair.points, x, y) <= reach {
                return MapHit::Curve(pair.links);
            }
        }
        MapHit::Nothing
    }

    /// The cell `page`'s note would drop into, moved by `offset` on
    /// screen: the nearest to its top left corner. Notes are moved only
    /// in the overview, and pinned notes not at all.
    pub fn drop_cell(&self, scene: &Scene, page: &NodeId, offset: (f32, f32)) -> Option<Cell> {
        if self.stage() == Stage::Full || scene.pinned_at(page).is_some() {
            return None;
        }
        let node = self.nodes(scene).into_iter().find(|n| n.page == *page)?;
        Some(self.cell_at(scene, node.rect.x + offset.0, node.rect.y + offset.1))
    }

    /// The grid cell whose top left is nearest to screen (`x`, `y`).
    fn cell_at(&self, scene: &Scene, x: f32, y: f32) -> Cell {
        let grid = self.grid(scene);
        let scale = unit(scene.metrics) * self.zoom;
        Cell {
            col: grid
                .columns
                .nearest_start(((x - self.origin.0) / scale) as f64),
            row: grid
                .rows
                .nearest_start(((y - self.origin.1) / scale) as f64),
        }
    }

    /// The size the pointer at (`x`, `y`) previews for resizing note
    /// `page`, in canvas units: from the note's top left corner to the
    /// pointer, snapped to [`RESIZE_SNAP`] cells, within
    /// [`RESIZE_REGULAR_TOLERANCE`] of the regular size snapped to that
    /// exactly, and never below half it.
    pub fn resize_preview(
        &self,
        scene: &Scene,
        page: &NodeId,
        x: f32,
        y: f32,
    ) -> Option<(i64, i64)> {
        let node = self.nodes(scene).into_iter().find(|n| &n.page == page)?;
        let scale = unit(scene.metrics) * self.zoom;
        let canvas = |v: f32, origin: f32| ((v - origin) / scale) as i64;
        let px = canvas(x, self.origin.0);
        let py = canvas(y, self.origin.1);
        let note = scene.document.page(page)?;
        let (reg_w, reg_h) = regular_note_size(scene, note);
        let snap = |v: i64, regular: i64| {
            let v = (v as f64 / RESIZE_SNAP as f64).round() as i64 * RESIZE_SNAP;
            let v = if (v - regular).abs() <= RESIZE_REGULAR_TOLERANCE {
                regular
            } else {
                v
            };
            v.max(regular / 2)
        };
        Some((
            snap(px - canvas(node.rect.x, self.origin.0), reg_w),
            snap(py - canvas(node.rect.y, self.origin.1), reg_h),
        ))
    }

    /// The grid cell under the screen point (`x`, `y`), for placing a
    /// new note there: the canvas point's snap cell, the inverse of the
    /// layout's math (see [`grid::drop_cell`]). A note moved there swaps
    /// with the one seated in the cell, if any, and joins the group
    /// whose box holds it, if any.
    pub fn cell_under(&self, scene: &Scene, x: f32, y: f32) -> Cell {
        let scale = unit(scene.metrics) * self.zoom;
        let point = grid::Point {
            x: ((x - self.origin.0) / scale) as i64,
            y: ((y - self.origin.1) / scale) as i64,
        };
        let cells = grid::cells(scene.document);
        let (widths, heights) = self.slot_sizes(scene);
        grid::drop_cell(&cells, |id| widths[id], |id| heights[id], point)
    }

    /// Each note's width and height in canvas units as [`Self::layout`]
    /// places them: a note resized by hand at its own size, the rest
    /// [`node_units`] wide and at full size as tall as their text
    /// (capped), in the overviews the overview's box.
    #[allow(clippy::type_complexity)]
    fn slot_sizes<'a>(
        &self,
        scene: &Scene<'a>,
    ) -> (HashMap<&'a NodeId, i64>, HashMap<&'a NodeId, i64>) {
        let mut heights = if self.stage() == Stage::Full {
            full_heights(scene, &HashMap::new(), self.zoom).0
        } else {
            overview_heights(scene)
        };
        let widths = own_sizes(scene, &mut heights, None);
        (widths, heights)
    }

    /// Pans by what moving every note `shift` cells looks like in the
    /// overview, so after [`grid::move_note`] shifts the grid nothing
    /// moves on screen.
    pub fn follow_shift(&mut self, scene: &Scene, shift: Cell) {
        let scale = unit(scene.metrics) * self.zoom;
        let row = overview_slot(scene) + ROW_GAP;
        self.origin.0 -= shift.col as f32 * (node_units(scene) + COLUMN_GAP) as f32 * scale;
        self.origin.1 -= shift.row as f32 * row as f32 * scale;
    }

    /// The note at (`x`, `y`), at any zoom.
    pub fn note_at(&self, scene: &Scene, x: f32, y: f32) -> Option<NodeId> {
        let nodes = self.nodes(scene);
        let node = nodes.into_iter().rev().find(|n| n.rect.contains(x, y))?;
        Some(node.page)
    }

    /// Adds `page` to the selection if it is not in, removes it if it is
    /// (shift-click).
    pub fn toggle_selected(&mut self, page: &NodeId) {
        self.selected.toggle(page);
    }

    /// Keeps only `page` selected (a plain click on it).
    pub fn collapse_selected(&mut self, page: NodeId) {
        self.selected.collapse(page);
    }

    /// Selects every note whose frame intersects `rect` (a rubber-band
    /// drag released over it).
    pub fn select_within(&mut self, scene: &Scene, rect: &Rect) {
        self.selected.set(notes_within(&self.nodes(scene), rect));
    }

    /// Selects every note seated in `group`, and the group itself (the
    /// "select all in group" command).
    pub fn select_group(&mut self, scene: &Scene, group: &NodeId) {
        let Some(g) = scene.document.group(group) else {
            return;
        };
        let mut all = grid::notes_in_group(scene.document, g);
        all.push(group.clone());
        self.selected.set(all);
    }

    /// Moves `page` to `cell` on the grid, and when it is in a selection of
    /// several, every selected note by the same delta. Returns the
    /// grid's shift (from [`grid::move_note`]) if anything moved.
    pub fn move_with_selection(
        &self,
        document: &mut notegraph_core::Document,
        page: &NodeId,
        cell: Cell,
    ) -> Option<Cell> {
        let moving: Vec<NodeId> = if self.selected.len() > 1 && self.selected.contains(page) {
            self.selected.iter().cloned().collect()
        } else {
            vec![page.clone()]
        };
        let cells = grid::cells(document);
        let delta = cells.get(page).copied().map(|from| Cell {
            col: cell.col - from.col,
            row: cell.row - from.row,
        })?;
        // Every selected note's target from its cell before any move:
        // the grid is normalized once, after all of them.
        let moves: Vec<(NodeId, Cell)> = moving
            .iter()
            .filter_map(|note| {
                cells.get(note).map(|from| {
                    (
                        note.clone(),
                        Cell {
                            col: from.col + delta.col,
                            row: from.row + delta.row,
                        },
                    )
                })
            })
            .collect();
        grid::move_notes(document, &moves)
    }

    /// Pans so paragraph `line` of `page` is centred on `at`: the note's
    /// middle across, the paragraph's middle down.
    pub fn align(&mut self, scene: &Scene, page: &NodeId, line: usize, at: (f32, f32)) {
        let m = &self.text_metrics(scene);
        let Some(node) = self.nodes(scene).into_iter().find(|n| n.page == *page) else {
            return;
        };
        let paragraph = node.text.lines.iter().find(|l| l.line == line);
        let y = paragraph.map_or(node.rect.y + node.rect.h / 2.0, |l| {
            node.text_top(m) + (l.top + l.bottom) / 2.0
        });
        let x = node.rect.x + node.rect.w / 2.0;
        self.pan(scene, at.0 - x, at.1 - y);
    }

    /// The columns a note's text wraps at, for editing it.
    pub fn columns(&self, scene: &Scene) -> usize {
        let m = &self.text_metrics(scene);
        text_columns(self.node_width(scene), m.px(NODE_PAD), m)
    }

    /// The links between `nodes`, each running from the row its paragraph
    /// is shown on (the title's, if it is not shown) at one end to the
    /// other's. An end leaves the side of its note facing the other note;
    /// notes in one column are joined on their right. The `selected`
    /// note's scrollbar thumb is part of its edge: an end beside it
    /// leaves from the thumb's side.
    pub fn edges(&self, scene: &Scene, nodes: &[Node], selected: Option<&NodeId>) -> Vec<Edge> {
        let m = &self.text_metrics(scene);
        let jut = self.jut(scene, nodes, selected);
        let by_page: HashMap<&NodeId, &Node> = nodes.iter().map(|n| (&n.page, n)).collect();
        let primary = scene.primary().map(|p| p.id());
        let reach = m.px(EDGE_REACH);
        scene
            .document
            .links()
            .iter()
            .filter_map(|link| {
                let [a, b] = &link.ends;
                let (na, nb) = (by_page.get(&a.page)?, by_page.get(&b.page)?);
                let ya = row_middle(na, scene.document.line_of(a)?, m);
                let yb = row_middle(nb, scene.document.line_of(b)?, m);
                let points = curve(na, ya, nb, yb, jut.as_ref(), reach);
                Some(Edge {
                    link: link.id,
                    points,
                    label: link.label.trim().to_owned(),
                    primary: primary.is_some_and(|p| *p == a.page || *p == b.page),
                    pages: [a.page.clone(), b.page.clone()],
                })
            })
            .collect()
    }

    /// Paints the map over the whole window: each canvas's part of it
    /// with its background, the borders between them, and each canvas's
    /// groups, links and notes (see [`Self::draw_contents`]); in the
    /// canvas overview, the canvases' names against the borders.
    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene, editing: &Editing) {
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        let layout = profile::span("map: canvas layout");
        let map = self.canvas_map(scene);
        layout.end();
        let backdrop = profile::span("map: backdrop");
        self.draw_backdrop(canvas, scene, editing.backdrop);
        self.draw_canvas_backdrops(canvas, scene, &map, editing.backdrop);
        self.draw_canvas_borders(canvas, scene, &map);
        backdrop.end();
        let _notes = profile::span("map: notes and links");
        if self.stage() == Stage::CanvasOverview {
            self.draw_canvas_overview(canvas, fonts, scene, &map, editing);
            self.draw_canvas_labels(canvas, fonts, scene, &map);
            return;
        }
        // The linked canvases first, then the open file, then the canvas
        // a note or group is dragged from, so it is drawn over the rest.
        let source = editing.canvas;
        // A linked canvas's note is selected, typed into or moved.
        let theirs = Editing {
            note: editing.note,
            typing: editing.typing,
            cursor: editing.cursor,
            moving: editing.moving,
            moving_group: editing.moving_group,
            ..Editing::default()
        };
        let seen = |s: &&ShownCanvas| {
            let r = s.core.intersect(&window);
            r.w > 0.0 && r.h > 0.0
        };
        let neighbours = map.canvases.iter().filter(|s| !s.is_current()).filter(seen);
        let (dragged, quiet): (Vec<_>, Vec<_>) = neighbours.partition(|s| source == Some(&s.id));
        let own = match source {
            Some(_) => Editing {
                note: None,
                typing: false,
                moving: None,
                moving_group: None,
                ..editing.clone()
            },
            None => editing.clone(),
        };
        // Where a note being dragged would land, in whichever canvas it
        // is over: the target canvas shows the snap grid and the cell.
        let drop = editing.moving.and_then(|offset| {
            let from = editing.canvas.cloned().unwrap_or_else(|| NodeId::from(""));
            editing
                .note
                .and_then(|note| self.drop_target(scene, &from, Dragged::Note(note), offset))
        });
        // Pinned notes of every canvas over all the rest, when any is.
        let layers: &[Option<bool>] = match scene.pins.is_empty() {
            true => &[None],
            false => &[Some(false), Some(true)],
        };
        for &layer in layers {
            for shown in &quiet {
                let (view, sub) = self.canvas_view(scene, shown);
                let cells = match &drop {
                    Some((to, cell)) if *to == shown.id => {
                        let from = editing.canvas.cloned().unwrap_or_else(|| NodeId::from(""));
                        let doc = if from.as_str().is_empty() {
                            Some(scene.document)
                        } else {
                            scene
                                .canvases
                                .iter()
                                .find(|c| c.id == from)
                                .map(|c| &c.canvas.document)
                        };
                        match (doc, editing.note) {
                            (Some(doc), Some(note)) => {
                                Self::landing_cells(doc, editing.selected, note, *cell)
                            }
                            _ => vec![(*cell, (0, 0))],
                        }
                    }
                    _ => Vec::new(),
                };
                let plain = Editing {
                    layer,
                    drop_cells: cells,
                    ..Editing::default()
                };
                view.draw_contents(canvas, fonts, &sub, &plain);
            }
            let own_cells = match &drop {
                Some((to, cell)) if to.as_str().is_empty() => match editing.note {
                    Some(note) => {
                        Self::landing_cells(scene.document, editing.selected, note, *cell)
                    }
                    None => vec![(*cell, (0, 0))],
                },
                _ => Vec::new(),
            };
            self.draw_contents(
                canvas,
                fonts,
                scene,
                &Editing {
                    layer,
                    drop_cells: own_cells,
                    ..own.clone()
                },
            );
            for shown in &dragged {
                let (view, sub) = self.canvas_view(scene, shown);
                view.draw_contents(
                    canvas,
                    fonts,
                    &sub,
                    &Editing {
                        layer,
                        ..theirs.clone()
                    },
                );
            }
            if layer != Some(true) {
                self.draw_canvas_links(canvas, fonts, scene, &map, editing);
            }
        }
    }

    /// Paints the canvas over the whole window: the stippled surface, the
    /// links, the notes over them, then the links' labels. The note being
    /// edited has a frame dashed in the selection color and its links are in
    /// it; the main note's links are info, and others dim. A note's frame
    /// is its color, else the border's. A label's text takes its link's
    /// color. A paragraph with a link has dashed lines in the link's color
    /// (else info) above and below it, and the frame beside it is dashed
    /// in that color between the note's. Frames and links are twice the
    /// border's thickness. Zoomed out, a note's
    /// paragraphs are striped, every other one
    /// in the selection color.
    fn draw_contents(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        editing: &Editing,
    ) {
        let theme = scene.theme;
        let tm = self.text_metrics(scene);
        fonts.zoom(self.text_scale(scene));
        // The notes' text, and only that, is drawn at the zoom's size.
        // The note typed into shows vim's cursor, as the editor.
        let text_scene = Scene {
            metrics: &tm,
            ..scene.clone()
        };
        let m = scene.metrics;
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        let (mut nodes, groups) = self.layout_with(scene, editing.resizing);
        // The notes being moved follow the pointer, over the others, the
        // dragged one last of all: every selected note with it.
        if let Some((dx, dy)) = editing.moving {
            for node in &mut nodes {
                if editing.selected.contains(&node.page) || editing.note == Some(&node.page) {
                    node.rect.x += dx;
                    node.rect.y += dy;
                }
            }
            if let Some(note) = editing.note {
                if let Some(at) = nodes.iter().position(|n| n.page == *note) {
                    let node = nodes.remove(at);
                    nodes.push(node);
                }
            }
        }
        let mut edges = self.edges(scene, &nodes, editing.note);
        // Pinned notes may be drawn in a layer of their own, over every
        // canvas; links and labels keep to every note all the same.
        let placed = nodes.clone();
        let top = editing.layer == Some(true);
        if let Some(pinned) = editing.layer {
            nodes.retain(|n| scene.pinned_at(&n.page).is_some() == pinned);
        }
        if top {
            edges.clear();
        }
        let groups = if top { Vec::new() } else { groups };
        let edited_label = editing.label.as_ref().map(|(link, _)| link.clone());
        for edge in &mut edges {
            if let Some((link, buffer)) = editing
                .label
                .as_ref()
                .filter(|(l, _)| *l == LinkRef::Doc(edge.link))
            {
                debug_assert_eq!(*link, LinkRef::Doc(edge.link));
                edge.label = buffer.text();
            }
        }
        let link_color = |e: &Edge| {
            let color = scene.link_color(LinkRef::Doc(e.link))?;
            theme.canvas_color(color)
        };
        let selected = |e: &Edge| editing.note.is_some_and(|n| e.touches(n));
        // In the group overview, what is the color of the block under it
        // is drawn dim instead, so it shows.
        let grounds = match self.stage() {
            Stage::GroupOverview => block_grounds(scene),
            _ => HashMap::new(),
        };
        let edge_color = |e: &Edge| {
            let color = if let Some(color) = link_color(e) {
                color.0
            } else if e.primary {
                theme.info.0
            } else {
                theme.dim.0
            };
            let on = |page: &NodeId| grounds.get(page) == Some(&color);
            if e.pages.iter().any(on) {
                theme.dim.0
            } else {
                color
            }
        };
        let overview = self.reflowed();
        // The cells a group being drawn would take.
        let grouped = editing
            .grouping
            .flatten()
            .filter(|_| overview)
            .and_then(|r| self.cells_within(scene, &r));
        let group_overview = self.stage() == Stage::GroupOverview;
        let bw = frame_width(m);
        let pad = tm.px(NODE_PAD);
        let grid_shown = !top
            && overview
            && (editing.moving.is_some()
                || editing.grouping.is_some()
                || !editing.drop_cells.is_empty());
        // The cells the drag would land on, highlighted once the notes
        // and groups are drawn (under the notes, over the group fills).
        let mut highlight: Vec<LandingCell> = Vec::new();
        if grid_shown {
            // A pinned note moves its pin, not into a cell.
            let unpinned = editing.note.filter(|n| scene.pinned_at(n).is_none());
            if let (Some(offset), Some(note)) = (editing.moving, unpinned) {
                // In another canvas the target cells come ready-made.
                let target = editing
                    .drop_cells
                    .first()
                    .map(|(cell, _)| *cell)
                    .or_else(|| self.drop_cell(scene, note, offset));
                if let Some(target) = target {
                    highlight = Self::landing_cells(scene.document, editing.selected, note, target);
                }
            } else if !editing.drop_cells.is_empty() {
                highlight = editing.drop_cells.clone();
            } else if let Some((first, last)) = grouped {
                highlight = vec![(first, (0, 0)), (last, (0, 0))];
            }
        }
        // Groups filled with their own backgrounds.
        self.draw_group_backdrops(canvas, scene, (&groups, bw), editing.backdrop);
        for (id, rect) in &groups {
            // A group dragged in the group overview is drawn where the
            // pointer has it.
            let rect = match editing.moving_group {
                Some((g, offset)) if g == id => Rect {
                    x: rect.x + offset.0,
                    y: rect.y + offset.1,
                    ..*rect
                },
                _ => *rect,
            };
            let shown = rect.intersect(&window);
            if shown.w <= 0.0 || shown.h <= 0.0 {
                continue;
            }
            let group = scene.document.group(id);
            let color = group
                .and_then(|g| scene.group_color(g))
                .and_then(|c| theme.canvas_color(c))
                .map_or(theme.border.0, |c| c.0);
            let (x, y, w, h) = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            if group_overview {
                // The group overview shows groups as filled blocks; their
                // name is the editable label on the block's upper left
                // edge, outside it (drawn with the other group tags, at
                // full size).
                canvas.fill_rect(x, y, w, h, color);
            }
        }
        // The groups' borders, one codepath whether or not the snap grid
        // shows: solid segments in each group's color on its box's edges,
        // and where two groups' borders lie on the same line, a dashed
        // line in their two colors. The group being dragged has none.
        self.draw_group_borders(
            canvas,
            scene,
            &groups,
            editing.moving_group.map(|(g, _)| g),
            editing.selected,
            bw,
        );
        // The drag highlight over the groups' backgrounds and borders, so
        // it inverts them too, and under the links and notes: the dragged
        // note sits on top of it.
        self.draw_grid_highlight(canvas, scene, &highlight);
        let dash = m.px(DASH).max(1.0);
        // A selected note's links are dashed in the selection between
        // their own color, like its frame.
        let stroke = |e: &Edge| Stroke {
            color: edge_color(e),
            dashes: selected(e).then_some((theme.selection.0, dash)),
        };
        // At full size the links between the same two notes share one
        // curve, between the pair's closest paragraph anchors; zoomed
        // out every link keeps its own curve, as before.
        let pairs = (self.stage() == Stage::Full).then(|| pair_curves(&edges));
        let drawn: Vec<(&[(f32, f32); 4], &Edge)> = match &pairs {
            Some(pairs) => pairs
                .iter()
                .map(|pair| {
                    let edge = edges.iter().find(|e| e.link == pair.links[0]).unwrap();
                    (&pair.points, edge)
                })
                .collect(),
            None => edges.iter().map(|e| (&e.points, e)).collect(),
        };
        for (points, edge) in &drawn {
            draw_curve(canvas, points, frame_width(m), stroke(edge), &window);
        }
        for node in &nodes {
            let rect = node.rect;
            let visible = rect.intersect(&window);
            if visible.w <= 0.0 || visible.h <= 0.0 {
                continue;
            }
            let Some(page) = scene.document.page(&node.page) else {
                continue;
            };
            let edited = editing.note == Some(&node.page);
            let chosen = editing.selected.contains(&node.page);
            let colored = scene.page_color(page).and_then(|c| theme.canvas_color(c));
            let frame = colored.map_or(theme.border.0, |c| c.0);
            let dimmed = matches!(grounds.get(&node.page), Some(ground) if *ground == frame);
            if group_overview {
                // A solid box of its color, as in the canvas overview;
                // selected, its frame dashed as in the overview.
                rect.fill(canvas, if dimmed { theme.dim.0 } else { frame });
                if edited || chosen {
                    let outline = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
                    let off = colored.map_or(theme.info.0, |c| c.0);
                    canvas.dashed_rect(outline, bw as i32, dash as i32, theme.selection.0, off);
                }
                continue;
            }
            let inner = Rect {
                x: rect.x + bw,
                y: rect.y + bw,
                w: rect.w - 2.0 * bw,
                h: rect.h - 2.0 * bw,
            };
            // Its inside, short of a chamfer's cut corners (which the
            // frame does not cover, unlike an arc's).
            let outline = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            let border = page.border().unwrap_or_default();
            match border {
                BorderTheme::Chamfer => {
                    let size = chamfer_size(outline.2, outline.3, bw as i32);
                    let cut: std::collections::HashSet<_> =
                        shaped_cut(border, outline, size).into_iter().collect();
                    let (x0, y0) = (inner.x as i32, inner.y as i32);
                    let x1 = x0 + inner.w as i32;
                    // Row by row, from the first pixel past the cut to
                    // the last before it.
                    for py in y0..y0 + inner.h as i32 {
                        let mut from = x0;
                        while from < x1 && cut.contains(&(from, py)) {
                            from += 1;
                        }
                        let mut to = x1;
                        while to > from && cut.contains(&(to - 1, py)) {
                            to -= 1;
                        }
                        canvas.fill_rect(from, py, to - from, 1, theme.background.0);
                    }
                }
                _ => inner.fill(canvas, theme.background.0),
            }
            // The frame is a ring `bw` thick in the note's border theme:
            // its own, else the default, rounded — square (the
            // plain ring filled before), rounded corners, or
            canvas.stroke_border(
                (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32),
                bw as i32,
                page.border().unwrap_or_default(),
                if dimmed { theme.dim.0 } else { frame },
            );
            let area = TextArea {
                layout: &node.text,
                x: rect.x + pad,
                origin: node.text_top(&tm),
                clip: inner.intersect(&window),
            };
            let typed = edited && editing.typing && !self.reflowed();
            let cursor = typed && editing.cursor;
            // The note typed into dims its other paragraphs, as the editor.
            let current = (typed && scene.dim_others).then(|| page.cursor().line);
            match hint_page(scene.document, page).filter(|_| self.stage() != Stage::Full) {
                Some(stand_in) => draw_hint_page(canvas, fonts, &text_scene, &stand_in, &area),
                None => draw_page(canvas, fonts, &text_scene, page, &area, cursor, current),
            }
            let marks = (&rect, &inner);
            draw_link_marks(
                canvas,
                scene,
                page,
                &area,
                marks,
                (bw, dash),
                frame,
                &visible,
            );
            if (edited || chosen) && self.reflowed() {
                // Selected in the overview: its whole frame dashed in the
                // selection between its own color, like its links; a
                // note with no color, pale itself, between info's.
                let outline = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
                let off = colored.map_or(theme.info.0, |c| c.0);
                canvas.dashed_rect(outline, bw as i32, dash as i32, theme.selection.0, off);
            } else if edited {
                let thumb = self.bar_of(scene, node).map(|bar| bar.thumb);
                if let Some(thumb) = &thumb {
                    let theme = page.border().unwrap_or_default();
                    draw_jut(canvas, &rect, thumb, (bw, theme), frame);
                }
                let line = page.cursor().line;
                if let Some(band) = paragraph_band(&area, line, &rect) {
                    let marks = (bw, dash, theme.selection.0);
                    let band = (band, one_row(&area, line));
                    draw_focus_marks(canvas, &rect, thumb.as_ref(), band, marks);
                }
            } else if chosen {
                // In the selection at full size: the frame dashed in the
                // selection between its own color, as in the overview.
                let outline = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
                let off = colored.map_or(theme.info.0, |c| c.0);
                canvas.dashed_rect(outline, bw as i32, dash as i32, theme.selection.0, off);
            }
        }
        // The rubber-band being dragged, over the notes.
        if let Some(band) = editing.band {
            let shown = band.intersect(&window);
            if shown.w > 0.0 && shown.h > 0.0 {
                let outline = (
                    shown.x as i32,
                    shown.y as i32,
                    shown.w as i32,
                    shown.h as i32,
                );
                canvas.dashed_rect(
                    outline,
                    bw as i32,
                    dash as i32,
                    theme.selection.0,
                    theme.border.0,
                );
            }
        }
        // Over the notes too, outlined just outside them.
        if let Some(span) = grouped {
            self.outline_cells(canvas, scene, span);
        }
        // The group overview draws links but not their labels.
        let labelled: Vec<&Edge> = edges
            .iter()
            .filter(|_| !group_overview)
            .filter(|e| !e.label.is_empty() || Some(LinkRef::Doc(e.link)) == edited_label)
            .collect();
        // The labels keep clear of the groups' labels too, as drawn (the
        // dragged group's label where it is dragged to), and of the count
        // badges on shared curves.
        let mut taken: Vec<Rect> = if top {
            Vec::new()
        } else {
            let typed = editing.group_label.map(|(g, b)| (g, b.text()));
            let typed = typed.as_ref().map(|(g, t)| (*g, t.as_str()));
            self.group_tags(scene, typed)
                .into_iter()
                .map(|mut tag| {
                    if let Some((group, offset)) = editing.moving_group {
                        if group == &tag.group {
                            tag.rect.x += offset.0;
                            tag.rect.y += offset.1;
                        }
                    }
                    tag.rect
                })
                .collect()
        };
        // A shared curve of more than one link carries a count badge over
        // its middle; the labels keep clear of the badges.
        let badges: Vec<(&PairCurve, Label, String)> = pairs
            .as_deref()
            .unwrap_or(&[])
            .iter()
            // Only when the pair's links have more than one distinct
            // label: identical labels already draw as one "label xN", and
            // a bare "xN" on an unlabeled curve reads as erroneous.
            .filter(|pair| pair.links.len() > 1)
            .filter(|pair| {
                let mut labels: Vec<&str> = edges
                    .iter()
                    .filter(|e| pair.links.contains(&e.link) && !e.label.is_empty())
                    .map(|e| e.label.as_str())
                    .collect();
                labels.sort_unstable();
                labels.dedup();
                labels.len() > 1
            })
            .map(|pair| {
                let text = format!("\u{d7}{}", pair.links.len());
                let badge = curve_label(&pair.points, &text, &placed, &tm);
                (pair, badge, text)
            })
            .collect();
        taken.extend(badges.iter().map(|(_, badge, _)| badge.rect));
        // Identical labels on the links of one pair of notes draw as one:
        // "text xN" (the " xN" dim and italic when drawn).
        let mut counts: HashMap<(Vec<NodeId>, String), usize> = HashMap::new();
        for e in &labelled {
            if e.label.is_empty() {
                continue;
            }
            let mut pages = e.pages.to_vec();
            pages.sort();
            *counts.entry((pages, e.label.clone())).or_insert(0) += 1;
        }
        let mut drawn: Vec<(Vec<NodeId>, String)> = Vec::new();
        let mut items: Vec<(&[(f32, f32); 4], String)> = Vec::new();
        let mut shown: Vec<&Edge> = Vec::new();
        for e in &labelled {
            let mut pages = e.pages.to_vec();
            pages.sort();
            let key = (pages, e.label.clone());
            if e.label.is_empty() || counts[&key] == 1 {
                items.push((&e.points, e.label.clone()));
                shown.push(e);
            } else if !drawn.contains(&key) {
                drawn.push(key.clone());
                let n = counts[&key];
                items.push((&e.points, format!("{} x{n}", e.label)));
                shown.push(e);
            }
        }
        let refs: Vec<(&[(f32, f32); 4], &str)> =
            items.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let labels = place_labels(&refs, &placed, &tm, &window, &taken);
        for (pair, badge, text) in &badges {
            let r = badge.rect;
            if r.intersect(&window).w <= 0.0 || r.intersect(&window).h <= 0.0 {
                continue;
            }
            let edge = edges.iter().find(|e| e.link == pair.links[0]).unwrap();
            let Stroke { color, dashes } = stroke(edge);
            draw_label_box(
                canvas,
                fonts,
                &tm,
                theme,
                &r,
                &badge.rows,
                text,
                color,
                dashes,
                bw,
                None,
            );
        }
        for ((edge, label), text) in shown.into_iter().zip(labels).zip(&items) {
            let r = label.rect;
            if r.intersect(&window).w <= 0.0 || r.intersect(&window).h <= 0.0 {
                continue;
            }
            let Stroke { color, dashes } = stroke(edge);
            // A label no place was clear for is drawn dimmed.
            let color = if label.dimmed { theme.dim.0 } else { color };
            // Where the " xN" suffix starts, when the label is shared.
            let dim_from = (text.1.len() > edge.label.len()).then_some(edge.label.len());
            draw_label_box(
                canvas,
                fonts,
                &tm,
                theme,
                &r,
                &label.rows,
                &text.1,
                color,
                dashes,
                bw,
                dim_from,
            );
            let grid = tm.info_grid();
            let (x, y) = (r.x + tm.px(MAP_LABEL_PAD), r.y + tm.px(MAP_LABEL_PAD));
            if let Some((_, buffer)) = editing
                .label
                .as_ref()
                .filter(|(l, _)| *l == LinkRef::Doc(edge.link))
            {
                if editing.cursor {
                    let (row, col) = label.locate(buffer.cursor().col);
                    let bar = Rect {
                        x: (x + col as f32 * grid.advance()).round(),
                        y: y + row as f32 * grid.line_height(),
                        w: bw,
                        h: grid.line_height(),
                    };
                    bar.fill(canvas, theme.text.0);
                }
            }
        }
        if !top {
            self.draw_group_tags(canvas, fonts, scene, editing);
        }
    }

    /// Groups' labels, last, at full size whatever the zoom, over all.
    /// In the group overview the label sits on the block's upper left
    /// edge, outside it, instead.
    fn draw_group_tags(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        editing: &Editing,
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let bw = frame_width(m);
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        fonts.zoom(1.0);
        let typed = editing.group_label.map(|(g, b)| (g, b.text()));
        let typed = typed.as_ref().map(|(g, t)| (*g, t.as_str()));
        for mut tag in self.group_tags(scene, typed) {
            // A group dragged in the group overview takes its label with it.
            if let Some((group, offset)) = editing.moving_group {
                if group == &tag.group {
                    tag.rect.x += offset.0;
                    tag.rect.y += offset.1;
                }
            }
            let r = tag.rect;
            let shown = r.intersect(&window);
            if shown.w <= 0.0 || shown.h <= 0.0 {
                continue;
            }
            let color = scene
                .document
                .group(&tag.group)
                .and_then(|g| scene.group_color(g))
                .and_then(|c| theme.canvas_color(c))
                .map_or(theme.border.0, |c| c.0);
            r.fill(canvas, color);
            let inner = Rect {
                x: r.x + bw,
                y: r.y + bw,
                w: r.w - 2.0 * bw,
                h: r.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let grid = m.info_grid();
            let (x, y) = (r.x + m.px(MAP_LABEL_PAD), r.y + m.px(MAP_LABEL_PAD));
            draw_chars(
                canvas,
                fonts.face(Face::Info),
                &grid,
                &tag.text,
                x,
                y,
                theme.text.0,
            );
            let buffer = editing.group_label.filter(|(g, _)| **g == tag.group);
            if let (Some((_, buffer)), true) = (buffer, editing.cursor) {
                let bar = Rect {
                    x: (x + buffer.cursor().col as f32 * grid.advance()).round(),
                    y,
                    w: bw,
                    h: grid.line_height(),
                };
                bar.fill(canvas, theme.text.0);
            }
        }
    }
}

/// Of `nodes`, the nearest to `from` the way `dir` points: its centre
/// past `from`'s that way, distance across counting double, so the note
/// straight ahead wins over a nearer one off to the side.
pub fn nearest(nodes: &[Node], from: &Rect, dir: Dir) -> Option<NodeId> {
    let centre = |r: &Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (fx, fy) = centre(from);
    let (sx, sy) = dir.step();
    nodes
        .iter()
        .filter_map(|n| {
            let (x, y) = centre(&n.rect);
            let (dx, dy) = (x - fx, y - fy);
            let ahead = dx * sx as f32 + dy * sy as f32;
            let aside = (dx * sy as f32).abs() + (dy * sx as f32).abs();
            (ahead > 1.0).then_some((ahead + 2.0 * aside, &n.page))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, page)| page.clone())
}

/// A group's label as shown: its box on screen, across the top edge of
/// its group's box, at full size, and text.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupTag {
    pub group: NodeId,
    pub rect: Rect,
    pub text: String,
}

/// A label as one line: one from another app may have line breaks or
/// tabs.
fn one_line(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `nodes` with the pinned ones moved to where they are pinned on
/// screen (at least [`MIN_VISIBLE_PX`] of them kept in the window) and
/// last, so they are drawn over the others.
fn pin_nodes(scene: &Scene, mut nodes: Vec<Node>) -> Vec<Node> {
    let least = scene.metrics.px(MIN_VISIBLE_PX);
    let keep = |at: f32, size: f32, window: f32| at.min(window - least).max(least - size);
    for node in &mut nodes {
        if let Some((x, y)) = scene.pinned_at(&node.page) {
            node.rect.x = keep(x, node.rect.w, scene.width);
            node.rect.y = keep(y, node.rect.h, scene.height);
        }
    }
    // Stable: the others keep their order.
    nodes.sort_by_key(|n| scene.pinned_at(&n.page).is_some());
    nodes
}

/// Each note's height at full size, in canvas units: from `heights` (on
/// screen) when `zoom` is full size, else laid out again at full size.
/// Also the notes whose text is taller than that cap, which scroll.
fn full_heights<'a>(
    scene: &Scene<'a>,
    heights: &HashMap<&'a NodeId, f32>,
    zoom: f32,
) -> (HashMap<&'a NodeId, i64>, HashSet<&'a NodeId>) {
    let m = scene.metrics;
    let unit = unit(m);
    let pad = m.px(NODE_PAD);
    let columns = text_columns((node_units(scene) as f32 * unit).ceil(), pad, m);
    let cap = max_note_height(scene);
    let mut tall = HashSet::new();
    let slots = scene
        .document
        .pages()
        .iter()
        .map(|page| {
            let h = match heights.get(page.id()) {
                Some(&h) if zoom == 1.0 => h,
                _ => page_layout(page, columns, m).height + 2.0 * pad,
            };
            let h = (h / unit).ceil() as i64;
            if h > cap {
                tall.insert(page.id());
            }
            (page.id(), h.min(cap))
        })
        .collect();
    (slots, tall)
}

/// The tallest a note is at full size, in canvas units: the
/// `note_height` setting's share of the window, at least a row's worth.
fn max_note_height(scene: &Scene) -> i64 {
    let m = scene.metrics;
    let least = m.line_height() + 2.0 * m.px(NODE_PAD);
    ((scene.height * scene.note_size.1 / 100.0).max(least) / unit(m)).floor() as i64
}

/// Each note's height in the overview, in canvas units, all alike: a
/// row of title and [`OVERVIEW_ROWS`] of paragraphs, as laid out where
/// the overview starts. Text scales with the canvas below that, so this holds at any
/// overview zoom.
fn overview_slot(scene: &Scene) -> i64 {
    let zoom = OVERVIEW_ZOOM;
    let m = &scene.metrics.scaled(OVERVIEW_ZOOM * OVERVIEW_EMPHASIS);
    let unit = unit(scene.metrics);
    let pad = m.px(NODE_PAD);
    let columns = text_columns((node_units(scene) as f32 * unit * zoom).ceil(), pad, m);
    // The tallest a note shows: its title, then a row of each of as many
    // paragraphs.
    let rows = vec!["x".to_owned(); OVERVIEW_ROWS];
    let tallest = Page::from_parts(NodeId::from("overview"), "x".into(), rows);
    let h = overview_layout(&tallest, columns, OVERVIEW_ROWS, m).height + 2.0 * pad;
    (h / (unit * zoom)).ceil() as i64
}

fn overview_heights<'a>(scene: &Scene<'a>) -> HashMap<&'a NodeId, i64> {
    let h = overview_slot(scene);
    scene.document.pages().iter().map(|p| (p.id(), h)).collect()
}

/// Each note's width in canvas units, with `heights` set to their own for
/// notes resized by hand: those (and `resize`'s note, at the preview's
/// size, while a resize is dragged) take their own width and height,
/// the rest [`node_units`] wide and as tall as `heights` already says.
fn own_sizes<'a>(
    scene: &Scene<'a>,
    heights: &mut HashMap<&'a NodeId, i64>,
    resize: Option<(&NodeId, (i64, i64))>,
) -> HashMap<&'a NodeId, i64> {
    let units = node_units(scene);
    scene
        .document
        .pages()
        .iter()
        .map(|page| {
            let dims = match resize {
                Some((id, size)) if id == page.id() => Some(size),
                _ => page.dimensions(),
            };
            match dims {
                Some((w, h)) => {
                    heights.insert(page.id(), h);
                    (page.id(), w)
                }
                None => (page.id(), units),
            }
        })
        .collect()
}

/// Physical pixels to one canvas unit at full size.
fn unit(m: &Metrics) -> f32 {
    m.px(1000.0) / 1000.0
}

/// The snap grid's cell for resizing a note, in canvas units.
pub const RESIZE_SNAP: i64 = 10;

/// How close to a note's regular size a resize snaps to that size
/// exactly, in canvas units.
pub const RESIZE_REGULAR_TOLERANCE: i64 = 20;

/// A note's regular size in canvas units at full size: the width the
/// `note_width` setting gives, and its text's height, capped by the
/// `note_height` setting. The smallest a resize may make it.
pub fn regular_note_size(scene: &Scene, page: &Page) -> (i64, i64) {
    let m = scene.metrics;
    let pad = m.px(NODE_PAD);
    let columns = text_columns((node_units(scene) as f32 * unit(m)).ceil(), pad, m);
    let text = crate::view::page_layout(page, columns, m);
    let h = (((text.height + 2.0 * pad) / unit(m)).ceil() as i64).min(max_note_height(scene));
    (node_units(scene), h)
}

/// A note's width at full size, in canvas units: the `note_width`
/// setting's share of the window.
fn node_units(scene: &Scene) -> i64 {
    let width = scene.width * scene.note_size.0 / 100.0;
    ((width / unit(scene.metrics)).round() as i64).max(MIN_NODE_WIDTH)
}

/// The smallest zoom. The canvas overview draws only file names and
/// backgrounds, so it may go half again below its threshold.
pub fn min_zoom(_scene: &Scene) -> f32 {
    CANVAS_OVERVIEW_ZOOM * 0.5
}

/// Each shown paragraph of a note laid out in `area` (its title left
/// out): its line and the screen heights of the middles of the gaps above
/// and below it (the text's end, for the last).
fn paragraph_bands(area: &TextArea) -> Vec<(usize, f32, f32)> {
    let shown: Vec<_> = area
        .layout
        .lines
        .iter()
        .filter(|l| l.bottom > l.top)
        .collect();
    (1..shown.len())
        .map(|i| {
            let line = shown[i];
            let top = (shown[i - 1].bottom + line.top) / 2.0;
            let bottom = match shown.get(i + 1) {
                Some(below) => (line.bottom + below.top) / 2.0,
                None => area.layout.height,
            };
            let screen = |y: f32| (area.origin + y).round();
            (line.line, screen(top), screen(bottom))
        })
        .collect()
}

/// Marks each paragraph of `page` with a link, as laid out in `area`, in
/// its link's color (info if it has none): dashed lines across `inside`
/// above and below it, and the note's `frame` (its edges `thickness`
/// wide) beside it in dashes of that color between the note's own,
/// `note`.
#[allow(clippy::too_many_arguments)]
fn draw_link_marks(
    canvas: &mut Canvas,
    scene: &Scene,
    page: &Page,
    area: &TextArea,
    (frame, inside): (&Rect, &Rect),
    (thickness, dash): (f32, f32),
    note: Rgb,
    visible: &Rect,
) {
    let linked = scene.document.linked_lines(page.id());
    let (x0, x1) = (inside.x as i32, inside.right() as i32);
    let (t, dash) = (thickness as i32, dash as i32);
    for (line, top, bottom) in paragraph_bands(area)
        .into_iter()
        .filter(|(line, _, _)| linked.contains(line))
    {
        let color = paragraph_link_color(scene, page.id(), line).unwrap_or(scene.theme.info.0);
        area.clip.clip(canvas);
        canvas.dashed_hline(x0, x1, top as i32 - t / 2, t, dash, color);
        canvas.dashed_hline(x0, x1, bottom as i32 - t / 2, t, dash, color);
        canvas.reset_clip();
        let (y0, y1) = (top as i32, bottom as i32);
        let solid = one_row(area, line);
        for x in [frame.x as i32, (frame.right() - thickness) as i32] {
            let mark = Rect {
                x: x as f32,
                y: y0 as f32,
                w: t as f32,
                h: (y1 - y0) as f32,
            }
            .intersect(visible);
            if mark.w <= 0.0 || mark.h <= 0.0 {
                continue;
            }
            canvas.fill_rect(
                mark.x as i32,
                mark.y as i32,
                mark.w as i32,
                mark.h as i32,
                note,
            );
            side_mark(
                canvas,
                (mark.x as i32, mark.y as i32, mark.bottom() as i32),
                (t, dash),
                color,
                solid,
            );
        }
    }
}

/// Whether paragraph `line` takes a single row as laid out in `area`:
/// the frame beside it is marked solid, too short to dash well.
fn one_row(area: &TextArea, line: usize) -> bool {
    area.layout
        .lines
        .get(line)
        .is_some_and(|l| l.rows.len() <= 1)
}

/// A mark down the frame at `x` from `y0` to `y1`, `t` wide, in `color`:
/// `solid`, or in dashes `dash` long.
fn side_mark(
    canvas: &mut Canvas,
    (x, y0, y1): (i32, i32, i32),
    (t, dash): (i32, i32),
    color: Rgb,
    solid: bool,
) {
    if solid {
        canvas.fill_rect(x, y0, t, y1 - y0, color);
    } else {
        canvas.dashed_vline(x, y0, y1, t, dash, color);
    }
}

/// Thickness of the graph's frames and links: twice the borders'.
pub(crate) fn frame_width(m: &Metrics) -> f32 {
    2.0 * border_width(m)
}

/// Columns of text in a note frame `w` pixels wide.
fn text_columns(w: f32, pad: f32, m: &Metrics) -> usize {
    ((w - 2.0 * pad) / m.advance()).floor().max(1.0) as usize
}

/// The screen height of the middle of the first row of `line` in `node`,
/// or of its title if that line is not shown.
/// The control points of a link's curve from the row at height `ya` of
/// note `na` to the row at `yb` of `nb`: each end leaves the side of its
/// note facing the other (both on the right for notes in one column), at
/// least `reach` straight out; beside a scrollbar thumb that `jut`s from
/// a note, from the thumb's side.
fn curve(
    na: &Node,
    ya: f32,
    nb: &Node,
    yb: f32,
    jut: Option<&(NodeId, Rect)>,
    reach: f32,
) -> [(f32, f32); 4] {
    let (ca, cb) = (na.rect.x + na.rect.w / 2.0, nb.rect.x + nb.rect.w / 2.0);
    let (da, db) = if (ca - cb).abs() < 1.0 {
        (1.0, 1.0)
    } else if cb > ca {
        (1.0, -1.0)
    } else {
        (-1.0, 1.0)
    };
    let side = |n: &Node, dir: f32, y: f32| {
        // The pixel just outside the frame, at its centre.
        if dir < 0.0 {
            return n.rect.x - 0.5;
        }
        match jut {
            Some((page, t)) if *page == n.page && y >= t.y && y < t.bottom() => t.right() + 0.5,
            _ => n.rect.right() + 0.5,
        }
    };
    let (p0, p3) = ((side(na, da, ya), ya), (side(nb, db, yb), yb));
    let out = ((p3.0 - p0.0).abs() / 2.0).max(reach);
    [p0, (p0.0 + da * out, ya), (p3.0 + db * out, yb), p3]
}

/// Each of `edges`' curve and label text.
fn curves<'e>(edges: &[&'e Edge]) -> Vec<(&'e [(f32, f32); 4], &'e str)> {
    edges
        .iter()
        .map(|e| (&e.points, e.label.as_str()))
        .collect()
}

/// Whether `r` meets neither a note of `nodes`, each kept `clear` pixels
/// clear, nor a rect in `others`.
fn clear_of(r: &Rect, nodes: &[Node], others: &[&Rect], clear: f32) -> bool {
    let meets = |a: &Rect, b: &Rect| {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    };
    nodes.iter().all(|n| {
        !meets(
            r,
            &Rect {
                x: n.rect.x - clear,
                y: n.rect.y - clear,
                w: n.rect.w + 2.0 * clear,
                h: n.rect.h + 2.0 * clear,
            },
        )
    }) && others.iter().all(|o| !meets(r, o))
}

/// How much of `r` overlaps the notes of `nodes` (each kept `clear`
/// pixels clear) and the rects in `others`, in square pixels.
fn overlap_with(r: &Rect, nodes: &[Node], others: &[&Rect], clear: f32) -> f32 {
    let area = |a: &Rect, b: &Rect| {
        let o = a.intersect(b);
        o.w * o.h
    };
    let notes: f32 = nodes
        .iter()
        .map(|n| {
            area(
                r,
                &Rect {
                    x: n.rect.x - clear,
                    y: n.rect.y - clear,
                    w: n.rect.w + 2.0 * clear,
                    h: n.rect.h + 2.0 * clear,
                },
            )
        })
        .sum();
    notes + others.iter().map(|o| area(r, o)).sum::<f32>()
}

/// `edges` grouped by the unordered pair of notes they join: one
/// [`PairCurve`] per pair, in the order the pairs first appear, its
/// curve the one whose ends (the pair's paragraph anchors) lie closest
/// to each other, its links in the order `edges` lists them.
fn pair_curves(edges: &[Edge]) -> Vec<PairCurve> {
    let anchor_gap =
        |points: &[(f32, f32); 4]| (points[3].0 - points[0].0).hypot(points[3].1 - points[0].1);
    let mut pairs: Vec<PairCurve> = Vec::new();
    for edge in edges {
        let mut pages = edge.pages.clone();
        pages.sort();
        match pairs.iter_mut().find(|p| p.pages == pages) {
            Some(pair) => {
                pair.links.push(edge.link);
                if anchor_gap(&edge.points) < anchor_gap(&pair.points) {
                    pair.points = edge.points;
                }
            }
            None => pairs.push(PairCurve {
                pages,
                points: edge.points,
                links: vec![edge.link],
            }),
        }
    }
    pairs
}

/// How many points along a curve a click is tested against.
const CURVE_STEPS: usize = 128;

/// The least distance from (`x`, `y`) to the curve with control points
/// `points`: whether a click lands on the curve.
fn curve_distance(points: &[(f32, f32); 4], x: f32, y: f32) -> f32 {
    (0..=CURVE_STEPS)
        .map(|i| {
            let (px, py) = bezier_at(points, i as f32 / CURVE_STEPS as f32);
            (px - x).hypot(py - y)
        })
        .fold(f32::MAX, f32::min)
}

/// The link a click on a shared curve steps to: the one after `current`
/// among `links`, wrapping round, or the first when `current` is none of
/// them or none is being edited.
pub fn cycle_link(links: &[LinkId], current: Option<&LinkRef>) -> LinkId {
    let at = links
        .iter()
        .position(|l| current == Some(&LinkRef::Doc(*l)))
        .map_or(0, |i| (i + 1) % links.len());
    links[at]
}

/// A label box at `rect` with its text `rows` (char ranges of `text`):
/// filled in `color`, its frame dashed in `on` beside it when `dashes`,
/// over the background, the text in the info face and `text` color, from
/// char `dim_from` on dim and italic.
#[allow(clippy::too_many_arguments)]
fn draw_label_box(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    tm: &Metrics,
    theme: &Theme,
    rect: &Rect,
    rows: &[Range<usize>],
    text: &str,
    color: Rgb,
    dashes: Option<(Rgb, f32)>,
    bw: f32,
    dim_from: Option<usize>,
) {
    let r = *rect;
    r.fill(canvas, color);
    if let Some((on, dash)) = dashes {
        let frame = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.dashed_rect(frame, bw as i32, dash as i32, on, color);
    }
    let inner = Rect {
        x: r.x + bw,
        y: r.y + bw,
        w: r.w - 2.0 * bw,
        h: r.h - 2.0 * bw,
    };
    inner.fill(canvas, theme.background.0);
    let grid = tm.info_grid();
    let (x, y) = (r.x + tm.px(MAP_LABEL_PAD), r.y + tm.px(MAP_LABEL_PAD));
    for (i, row) in rows.iter().enumerate() {
        let row_text: String = text.chars().skip(row.start).take(row.len()).collect();
        let top = y + i as f32 * grid.line_height();
        // From `dim_from` on, the text (a shared label's " xN") is dim italic.
        let split = dim_from.filter(|at| *at > row.start && *at < row.start + row.len());
        match split {
            Some(at) => {
                let at = at - row.start;
                let head: String = row_text.chars().take(at).collect();
                let tail: String = row_text.chars().skip(at).collect();
                let face = fonts.face(Face::Info);
                draw_chars(canvas, face, &grid, &head, x, top, theme.text.0);
                let w = head.chars().count() as f32 * grid.advance();
                let face = fonts.face(Face::Italic);
                draw_chars(canvas, face, &grid, &tail, x + w, top, theme.dim.0);
            }
            None => {
                let face = fonts.face(Face::Info);
                draw_chars(canvas, face, &grid, &row_text, x, top, theme.text.0);
            }
        }
    }
}

/// Where the labels of `items` (each a curve's control points and its
/// label's text) go, in order, so they show if they can: each where
/// [`curve_label`] puts it when that is wholly in `window` and clear of
/// the labels placed before it and of `taken` (the count badges); else
/// at the first point along its curve, out from the middle either way,
/// where it is wholly in the window, clear of `nodes`, of `taken` and of
/// the labels before it; else where `curve_label` put it.
fn curve_label(points: &[(f32, f32); 4], label: &str, nodes: &[Node], m: &Metrics) -> Label {
    let grid = m.info_grid();
    let pad = m.px(MAP_LABEL_PAD);
    let clear = m.px(LABEL_CLEARANCE);
    let (a, b) = (points[0].0, points[3].0);
    let (left, right) = (a.min(b) + clear, a.max(b) - clear);
    let room = ((right - left - 2.0 * pad) / grid.advance())
        .floor()
        .max(0.0) as usize;
    let columns = room.clamp(LABEL_MIN_COLUMNS, LABEL_MAX_COLUMNS);
    let rows = wrap(label, columns);
    let widest = rows
        .iter()
        .map(|r| {
            label
                .chars()
                .skip(r.start)
                .take(r.len())
                .collect::<String>()
        })
        .map(|row| row.trim_end().chars().count())
        .max()
        .unwrap_or(0);
    // One column more than the text, so the cursor fits after it.
    let chars = (widest + 1).min(columns.max(1));
    let w = (chars as f32 * grid.advance() + 2.0 * pad).round();
    let h = (rows.len() as f32 * grid.line_height() + 2.0 * pad).round();
    let (cx, cy) = bezier_at(points, 0.5);
    let mut x = cx - w / 2.0;
    if w <= right - left {
        x = x.clamp(left, right - w);
    }
    let at = |y: f32| Rect {
        x: x.round(),
        y: y.round(),
        w,
        h,
    };
    let touches = |r: &Rect| {
        let around = Rect {
            x: r.x - clear,
            y: r.y - clear,
            w: r.w + 2.0 * clear,
            h: r.h + 2.0 * clear,
        };
        nodes.iter().any(|n| {
            let o = n.rect.intersect(&around);
            o.w > 0.0 && o.h > 0.0
        })
    };
    let top = cy - h / 2.0;
    let step = (h / 2.0).max(1.0);
    let rect = (0..=LABEL_TRIES)
        .flat_map(|i| [top + i as f32 * step, top - i as f32 * step])
        .map(at)
        .find(|r| !touches(r))
        .unwrap_or_else(|| at(top));
    Label {
        rect,
        rows,
        dimmed: false,
    }
}
/// Where the labels of `items` (each a curve's control points and its
/// label's text) go, in order: each at the first candidate along its
/// curve — the [`LABEL_TS`] places out from the middle, each on
/// alternating sides of the curve — that is wholly in `window` and clear
/// of every note of `nodes` by [`LABEL_CLEARANCE`] and of every rect in
/// `taken` and every label placed before it; if none is free, at the
/// candidate overlapping them least, marked dimmed. Deterministic: the
/// same `items`, `nodes`, `m`, `window` and `taken` always place the
/// labels alike.
fn place_labels(
    items: &[(&[(f32, f32); 4], &str)],
    nodes: &[Node],
    m: &Metrics,
    window: &Rect,
    taken: &[Rect],
) -> Vec<Label> {
    let clear = m.px(LABEL_CLEARANCE);
    let inside = |r: &Rect| {
        r.x >= window.x
            && r.y >= window.y
            && r.right() <= window.right()
            && r.bottom() <= window.bottom()
    };
    let mut placed: Vec<Label> = Vec::with_capacity(items.len());
    for (points, text) in items {
        let (rows, w, h) = label_layout(points, text, m);
        let candidates: Vec<Rect> = LABEL_TS
            .iter()
            .enumerate()
            .flat_map(|(i, &t)| {
                let first = if i % 2 == 0 { 1.0 } else { -1.0 };
                [first, -first].map(|side| label_candidate(points, t, side, w, h, clear, m))
            })
            .collect();
        let others: Vec<&Rect> = taken.iter().chain(placed.iter().map(|p| &p.rect)).collect();
        let free = |r: &Rect| inside(r) && clear_of(r, nodes, &others, clear);
        let overlap = |r: &Rect| overlap_with(r, nodes, &others, clear);
        let label = match candidates.iter().find(|r| free(r)) {
            Some(rect) => Label {
                rect: *rect,
                rows,
                dimmed: false,
            },
            None => {
                let rect = candidates
                    .iter()
                    .filter(|r| inside(r))
                    .min_by(|a, b| overlap(a).total_cmp(&overlap(b)))
                    .or_else(|| {
                        candidates
                            .iter()
                            .min_by(|a, b| overlap(a).total_cmp(&overlap(b)))
                    })
                    .expect("at least one candidate");
                Label {
                    rect: *rect,
                    rows,
                    dimmed: true,
                }
            }
        };
        placed.push(label);
    }
    placed
}

/// The label box `w` by `h` at `t` along the curve with control points
/// `points`, on `side` (±1) of it: centred off the curve by half the box
/// plus half the curve's width, and kept within the room between the
/// curve's ends where it fits.
fn label_candidate(
    points: &[(f32, f32); 4],
    t: f32,
    side: f32,
    w: f32,
    h: f32,
    clear: f32,
    m: &Metrics,
) -> Rect {
    let (x, y) = bezier_at(points, t);
    let (tx, ty) = bezier_tangent(points, t);
    let off = h / 2.0 + frame_width(m) / 2.0 + m.px(LABEL_SIDE_GAP);
    let mut rect = Rect {
        x: (x - ty * side * off - w / 2.0).round(),
        y: (y + tx * side * off - h / 2.0).round(),
        w,
        h,
    };
    let (a, b) = (points[0].0, points[3].0);
    let (left, right) = (a.min(b) + clear, a.max(b) - clear);
    if w <= right - left {
        rect.x = rect.x.clamp(left, right - w).round();
    }
    rect
}

/// The unit tangent of the curve with control points `points` at `t`.
fn bezier_tangent(points: &[(f32, f32); 4], t: f32) -> (f32, f32) {
    let [p0, p1, p2, p3] = *points;
    let u = 1.0 - t;
    let (a, b, c) = (3.0 * u * u, 6.0 * u * t, 3.0 * t * t);
    let (dx, dy) = (
        a * (p1.0 - p0.0) + b * (p2.0 - p1.0) + c * (p3.0 - p2.0),
        a * (p1.1 - p0.1) + b * (p2.1 - p1.1) + c * (p3.1 - p2.1),
    );
    let len = dx.hypot(dy);
    if len > 0.0 {
        (dx / len, dy / len)
    } else {
        (1.0, 0.0)
    }
}

/// For each of `scene`'s notes in a group, the color of the group's
/// block it is drawn on in the group and canvas overviews.
fn block_grounds(scene: &Scene) -> HashMap<NodeId, Rgb> {
    let document = scene.document;
    if document.groups().is_empty() {
        return HashMap::new();
    }
    let theme = scene.theme;
    grid::cells(document)
        .into_iter()
        .filter_map(|(page, cell)| {
            let group = document.groups().iter().rev().find(|g| g.contains(cell))?;
            let color = scene
                .group_color(group)
                .and_then(|c| theme.canvas_color(c))
                .map_or(theme.border.0, |c| c.0);
            Some((page, color))
        })
        .collect()
}

/// The point `t` (0 to 1) along the curve with control points `points`.
fn bezier_at(points: &[(f32, f32); 4], t: f32) -> (f32, f32) {
    let [p0, p1, p2, p3] = *points;
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
    )
}

fn row_middle(node: &Node, line: usize, m: &Metrics) -> f32 {
    let lines = &node.text.lines;
    let shown = lines
        .get(line)
        .filter(|l| l.bottom > l.top)
        .unwrap_or(&lines[0]);
    let half = shown.metrics(m).line_height() / 2.0;
    let y = node.text_top(m) + shown.top + half;
    // Within the note, should its text be cut off or scrolled past.
    let y = y
        .min(node.rect.y + node.rect.h - half)
        .max(node.rect.y + half);
    // On a pixel centre; see draw_curve.
    y.floor() + 0.5
}

/// A link's label as the map draws it: its box, and the rows its text
/// wraps into, as char ranges.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub rect: Rect,
    pub rows: Vec<Range<usize>>,
    /// Whether no place along its curve was clear of the notes and the
    /// other labels, so it sits at the least-overlapping candidate,
    /// drawn dimmed.
    pub dimmed: bool,
}

impl Label {
    /// The column of the label's text at screen point (`x`, `y`) in it.
    fn column_at(&self, x: f32, y: f32, m: &Metrics) -> usize {
        let grid = m.info_grid();
        let pad = m.px(MAP_LABEL_PAD);
        let row = ((y - self.rect.y - pad) / grid.line_height())
            .floor()
            .max(0.0) as usize;
        let row = &self.rows[row.min(self.rows.len() - 1)];
        let col = ((x - self.rect.x - pad) / grid.advance()).round().max(0.0) as usize;
        (row.start + col).min(row.end)
    }

    /// The row holding char `col` of the text, and where in it.
    fn locate(&self, col: usize) -> (usize, usize) {
        let row = self.rows.iter().rposition(|r| r.start <= col).unwrap_or(0);
        (row, col - self.rows[row].start)
    }
}

/// `edge`'s label laid out between the notes it joins, clear of every
/// one of `nodes` by [`LABEL_CLEARANCE`]: wrapped to the room between
/// its ends, centred on the curve, then moved up or down as little as
/// needed should it still touch a note.
/// The scrollbar `thumb` jutting from `note`'s right edge, in the frame
/// color: the two are one shape, the note's edge beside the thumb filled
/// in so no border runs between them. The thumb's outer corners follow
/// the note's border `theme`: rounded or chamfered as the note's are.
/// Within reach of a rounded or chamfered corner of the note, the thumb
/// runs on to the note's top or bottom and the note's corner is filled
/// in beside it, so the two make one corner, the thumb's; where a rounded
/// note's thumb meets its side, the inner corner is filled to an arc (a
/// chamfered note's stays square). The thumb's corners are the note's
/// size where it has room, smaller on a narrow or short thumb.
fn draw_jut(
    canvas: &mut Canvas,
    note: &Rect,
    thumb: &Rect,
    (bw, theme): (f32, BorderTheme),
    frame: Rgb,
) {
    let (nx, ny, nw, nh) = (note.x as i32, note.y as i32, note.w as i32, note.h as i32);
    let (tx, tw) = (thumb.x as i32, thumb.w as i32);
    let (mut top, mut bottom) = (thumb.y as i32, thumb.bottom() as i32);
    let x = (note.right() - bw) as i32;
    let radius = match theme {
        BorderTheme::Square => {
            canvas.fill_rect(x, top, bw as i32, bottom - top, frame);
            thumb.fill(canvas, frame);
            return;
        }
        BorderTheme::Rounded => corner_radius(nw, nh, bw as i32),
        BorderTheme::Chamfer => chamfer_size(nw, nh, bw as i32),
    };
    // Within reach of the note's own corner, the thumb runs on to the
    // note's top (or bottom), so the two make one corner: the thumb's.
    if top - ny < radius {
        top = ny;
    }
    if ny + nh - bottom < radius {
        bottom = ny + nh;
    }
    let th = bottom - top;
    canvas.fill_rect(x, top, bw as i32, th, frame);
    // The thumb's own corners: the note's size, as far as the thumb has
    // room for one at each end. A chamfer keeps to a third of the thumb,
    // so a straight side is left between its cuts, not an arrow's point.
    let room = match theme {
        BorderTheme::Chamfer => (tw / 3).min(th / 3),
        _ => (tw / 2).min(th / 2),
    };
    let r = radius.min(room).max(1);
    let corner_cut = |x, y, w, h, r| shaped_cut(theme, (x, y, w, h), r);
    // The thumb, its two outer (right) corners cut as the note's are.
    let cut: std::collections::HashSet<(i32, i32)> = corner_cut(tx, top, tw, th, r)
        .into_iter()
        .filter(|&(px, _)| px >= tx + tw / 2)
        .collect();
    for py in top..bottom {
        let mut to = tx + tw;
        while to > tx && cut.contains(&(to - 1, py)) {
            to -= 1;
        }
        canvas.fill_rect(tx, py, to - tx, 1, frame);
    }
    // Where a rounded note's thumb meets its side, the inner corner is
    // filled to an arc, as the chrome's inner corners are. A chamfer's
    // stays square: filled across it would make the thumb a wedge.
    let (side, span) = (nx + nw, 2 * r);
    let fillets = theme == BorderTheme::Rounded;
    if fillets && top > ny {
        // Above the thumb: the bottom-left corner of the square there.
        for (px, py) in corner_cut(side, top - span, span, span, r) {
            if px < side + r && py >= top - r {
                canvas.fill_rect(px, py, 1, 1, frame);
            }
        }
    }
    if fillets && bottom < ny + nh {
        // Below it: the top-left corner of the square there.
        for (px, py) in corner_cut(side, bottom, span, span, r) {
            if px < side + r && py < bottom + r {
                canvas.fill_rect(px, py, 1, 1, frame);
            }
        }
    }
    // The note's right-hand corner the thumb has run on to, filled in.
    for (px, py) in corner_cut(nx, ny, nw, nh, radius) {
        let right = px >= nx + nw / 2;
        let beside = if py < ny + nh / 2 {
            top == ny
        } else {
            bottom == ny + nh
        };
        if right && beside {
            canvas.fill_rect(px, py, 1, 1, frame);
        }
    }
}

/// Screen rows from `top` to `bottom` taken by paragraph `line` as laid
/// out in `area`, within the note's `frame`: the title's from the top of
/// the frame. `None` if it is not shown.
fn paragraph_band(area: &TextArea, line: usize, frame: &Rect) -> Option<(f32, f32)> {
    let bands = paragraph_bands(area);
    let (top, bottom) = match bands.iter().find(|(l, _, _)| *l == line) {
        Some(&(_, top, bottom)) => (top, bottom),
        None => {
            let first = area.layout.lines.iter().find(|l| l.bottom > l.top)?;
            if first.line != line {
                return None;
            }
            let bottom = bands
                .first()
                .map_or(area.origin + area.layout.height, |b| b.1);
            (frame.y, bottom)
        }
    };
    let (top, bottom) = (top.max(frame.y), bottom.min(frame.bottom()));
    (bottom > top).then_some((top, bottom))
}

/// Dashes the selected note's edges, in `on`, beside the paragraph from
/// `top` to `bottom` (solid if it is `solid`, a single row): its left
/// edge, and its right edge, or the side of the scrollbar `thumb` where
/// that juts from it.
fn draw_focus_marks(
    canvas: &mut Canvas,
    note: &Rect,
    thumb: Option<&Rect>,
    ((top, bottom), solid): ((f32, f32), bool),
    (bw, dash, on): (f32, f32, Rgb),
) {
    let (t, dash) = (bw as i32, dash as i32);
    let vline = |canvas: &mut Canvas, x: f32, y0: f32, y1: f32| {
        if y1 > y0 {
            side_mark(
                canvas,
                (x as i32, y0 as i32, y1 as i32),
                (t, dash),
                on,
                solid,
            );
        }
    };
    vline(canvas, note.x, top, bottom);
    let right = note.right() - bw;
    match thumb {
        Some(thumb) => {
            // The thumb's side beside it, the note's edge above and below.
            vline(canvas, right, top, bottom.min(thumb.y));
            vline(
                canvas,
                thumb.right() - bw,
                top.max(thumb.y),
                bottom.min(thumb.bottom()),
            );
            vline(canvas, right, top.max(thumb.bottom()), bottom);
        }
        None => vline(canvas, right, top, bottom),
    }
}

/// `edge`'s label where [`place_labels`] puts it alone.
#[cfg(test)]
pub fn label_box(edge: &Edge, nodes: &[Node], m: &Metrics) -> Label {
    place_labels(
        &[(&edge.points, edge.label.as_str())],
        nodes,
        m,
        &Rect {
            x: -10000.0,
            y: -10000.0,
            w: 20000.0,
            h: 20000.0,
        },
        &[],
    )
    .into_iter()
    .next()
    .unwrap()
}

/// The label `label` of the curve with control points `points` laid out:
/// the rows it wraps into to the room between the curve's ends, and the
/// label box's width and height in pixels.
fn label_layout(
    points: &[(f32, f32); 4],
    label: &str,
    m: &Metrics,
) -> (Vec<Range<usize>>, f32, f32) {
    let grid = m.info_grid();
    let pad = m.px(MAP_LABEL_PAD);
    let clear = m.px(LABEL_CLEARANCE);
    let (a, b) = (points[0].0, points[3].0);
    let (left, right) = (a.min(b) + clear, a.max(b) - clear);
    let room = ((right - left - 2.0 * pad) / grid.advance())
        .floor()
        .max(0.0) as usize;
    let columns = room.clamp(LABEL_MIN_COLUMNS, LABEL_MAX_COLUMNS);
    let rows = wrap(label, columns);
    let widest = rows
        .iter()
        .map(|r| {
            label
                .chars()
                .skip(r.start)
                .take(r.len())
                .collect::<String>()
        })
        .map(|row| row.trim_end().chars().count())
        .max()
        .unwrap_or(0);
    // One column more than the text, so the cursor fits after it.
    let chars = (widest + 1).min(columns.max(1));
    let w = (chars as f32 * grid.advance() + 2.0 * pad).round();
    let h = (rows.len() as f32 * grid.line_height() + 2.0 * pad).round();
    (rows, w, h)
}

/// How a link's curve is drawn: in `color`, or, with `dashes`, in dashes
/// of their color (each the given length along the curve) between it.
#[derive(Debug, Clone, Copy)]
struct Stroke {
    color: Rgb,
    dashes: Option<(Rgb, f32)>,
}

/// Draws the curve with control points `points` as a line `width`
/// thick, if any of it is in `window`.
fn draw_curve(
    canvas: &mut Canvas,
    points: &[(f32, f32); 4],
    width: f32,
    stroke: Stroke,
    window: &Rect,
) {
    let xs = points.map(|p| p.0);
    let ys = points.map(|p| p.1);
    let (x0, x1) = (
        xs.iter().copied().fold(f32::MAX, f32::min),
        xs.iter().copied().fold(f32::MIN, f32::max),
    );
    let (y0, y1) = (
        ys.iter().copied().fold(f32::MAX, f32::min),
        ys.iter().copied().fold(f32::MIN, f32::max),
    );
    let bounds = Rect {
        x: x0 - width,
        y: y0 - width,
        w: x1 - x0 + 2.0 * width,
        h: y1 - y0 + 2.0 * width,
    };
    if bounds.intersect(window).w <= 0.0 || bounds.intersect(window).h <= 0.0 {
        return;
    }
    // The control polygon is at least as long as the curve: a step of
    // half a pixel along it leaves no gaps.
    let length: f32 = points
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
        .sum();
    let steps = ((length * 2.0).ceil() as usize).clamp(1, 20_000);
    // The pixel a point falls in, then the square around it: points on
    // pixel centres keep a straight run from jittering a pixel either way.
    let size = width as i32;
    let back = (size - 1) / 2;
    let mut along = 0.0;
    let mut last = bezier_at(points, 0.0);
    for i in 0..=steps {
        let (x, y) = bezier_at(points, i as f32 / steps as f32);
        along += (x - last.0).hypot(y - last.1);
        last = (x, y);
        let color = match stroke.dashes {
            Some((on, dash)) if ((along / dash) as u32).is_multiple_of(2) => on,
            _ => stroke.color,
        };
        let (x, y) = (x.floor() as i32 - back, y.floor() as i32 - back);
        canvas.fill_rect(x, y, size, size, color);
    }
}

/// Dots of the background, border, selection, info and important colors
/// scattered over the window, a layer per color on a grid fixed to the
/// canvas, the same each time. Layers go from the color that stands out
/// most from the surface to the one that stands out least, each drawn
/// over the last, and sparsest to densest: the boldest dots are few and
/// partly covered. A dot is one pixel (of [`STIPPLE_DOT`]), two, three in
/// an L or four in a square.
/// Paints one backdrop tile in `wallpaper`, the canvas origin at
/// `origin` on it and the pattern offset by `shift` texels.
fn paint_wallpaper_tile(
    tile: &mut Canvas,
    wallpaper: Wallpaper,
    (m, theme): (&Metrics, &Theme),
    origin: (i32, i32),
    shift: (i64, i64),
) {
    tile.clear(theme.surface.0);
    // The stipple has no light or dark version of its own.
    match wallpaper.base() {
        Wallpaper::Stipple => draw_stipple(tile, (m, theme), origin, shift),
        // The texture as named, its light or dark version kept.
        _ => {
            let texel = m.px(1.0).max(1.0) as i32;
            let mut cache = wallpaper::Cache::default();
            let at = (origin.0 as f32, origin.1 as f32);
            wallpaper::draw(tile, &mut cache, wallpaper, theme, texel, (at, shift));
        }
    }
}

/// Stipples the canvas, the canvas origin at `origin` on it.
fn draw_stipple(
    canvas: &mut Canvas,
    (m, t): (&Metrics, &Theme),
    origin: (i32, i32),
    shift: (i64, i64),
) {
    // Zoomed in: the stipple's grid and marks twice their usual size.
    let cell = m.px(STIPPLE_CELL * 2.0).max(3.0);
    let dot = m.px(STIPPLE_DOT * 2.0).max(1.0) as i32;
    let mut colors = [t.background, t.border, t.selection, t.info, t.important];
    let surface = luminance(t.surface.0);
    colors.sort_by(|a, b| {
        let contrast = |c: &Color| (luminance(c.0) - surface).abs();
        contrast(b).total_cmp(&contrast(a))
    });
    // Marks reach this far past their cell, so cells just outside the
    // window are drawn too.
    let reach = (m.px(STIPPLE_MARK_MAX * 2.0) / cell).ceil() as i64;
    let (width, height) = canvas.size();
    let first = |o: i32| (-o as f32 / cell).floor() as i64 - reach;
    let last = |o: i32, size: usize| ((size as f32 - o as f32) / cell).ceil() as i64 + reach;
    let spread = cell - 2.0 * dot as f32;
    let layers = colors.len();
    for (layer, color) in colors.iter().enumerate() {
        // Lines and circles use more pixels than a dot: fewer of them
        // cover about as much.
        let ink = match stipple_mark(layer, layers, 0) {
            Mark::Dot => 1.0,
            Mark::Line if layer + 1 < layers => LINE_INK,
            Mark::Line | Mark::Circle if layer + 1 == layers => (LINE_INK + CIRCLE_INK) / 2.0,
            _ => CIRCLE_INK,
        };
        let density = stipple_density(layer, layers) * ink;
        let threshold = (density * 65536.0) as u64;
        let seed = layer as i64 * 0x1_0000_0000;
        for j in first(origin.1)..=last(origin.1, height) {
            for i in first(origin.0)..=last(origin.0, width) {
                let h = hash(i + shift.0 + seed, j + shift.1);
                if h & 0xffff >= threshold {
                    continue;
                }
                let fx = ((h >> 16) & 0xff) as f32 / 255.0 * spread;
                let fy = ((h >> 24) & 0xff) as f32 / 255.0 * spread;
                // Rounded apart from the origin, so a mark lands on the
                // same canvas pixel whatever canvas it is drawn on.
                let x = origin.0 + (i as f32 * cell + fx).round() as i32;
                let y = origin.1 + (j as f32 * cell + fy).round() as i32;
                let rest = h >> 32;
                let size = || mark_size(rest >> 4, m);
                match stipple_mark(layer, layers, rest) {
                    Mark::Dot => {
                        for (px, py) in dot_shape(rest) {
                            canvas.fill_rect(x + px * dot, y + py * dot, dot, dot, color.0);
                        }
                    }
                    Mark::Line => {
                        let angle = ((rest >> 12) & 0xff) as f32 / 256.0 * std::f32::consts::PI;
                        let (dx, dy) = (angle.cos(), angle.sin());
                        let length = size();
                        for step in 0..length.max(1) {
                            let (sx, sy) = (dx * step as f32, dy * step as f32);
                            canvas.fill_rect(
                                x + sx.round() as i32,
                                y + sy.round() as i32,
                                dot,
                                dot,
                                color.0,
                            );
                        }
                    }
                    Mark::Circle => {
                        let r = size() as f32 / 2.0;
                        // About one point per pixel of circumference.
                        let points = ((r * std::f32::consts::TAU).ceil() as i32).max(1);
                        for k in 0..points {
                            let a = k as f32 / points as f32 * std::f32::consts::TAU;
                            let (px, py) = (x as f32 + r * a.cos(), y as f32 + r * a.sin());
                            canvas.fill_rect(
                                px.round() as i32,
                                py.round() as i32,
                                dot,
                                dot,
                                color.0,
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A seed that differs from one call to the next: the clock's
/// nanoseconds and a counter, mixed.
fn fresh_seed() -> u64 {
    use std::sync::atomic::{AtomicI64, Ordering};
    static COUNT: AtomicI64 = AtomicI64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64);
    hash(nanos, COUNT.fetch_add(1, Ordering::Relaxed))
}

/// What a stipple layer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// A dot of one to four pixels.
    Dot,
    /// A straight line, 1 to [`STIPPLE_MARK_MAX`] long, at any angle.
    Line,
    /// A ring 1 to [`STIPPLE_MARK_MAX`] across.
    Circle,
}

/// The mark layer `layer` of `layers` draws, chosen by `bits` where it
/// has a choice: the boldest layers dots, the middle one lines, the next
/// circles, and the faintest lines and circles.
fn stipple_mark(layer: usize, layers: usize, bits: u64) -> Mark {
    match layers - 1 - layer {
        0 if bits & 1 == 0 => Mark::Line,
        0 => Mark::Circle,
        1 => Mark::Circle,
        2 => Mark::Line,
        _ => Mark::Dot,
    }
}

/// The length or width of a line or circle, chosen by `bits`: 1 to
/// [`STIPPLE_MARK_MAX`] pixels, mostly small.
fn mark_size(bits: u64, m: &Metrics) -> i32 {
    let u = (bits & 0xff) as f32 / 255.0;
    let max = m.px(STIPPLE_MARK_MAX);
    (1.0 + (max - 1.0) * u * u * u).round() as i32
}

/// The share of grid cells layer `layer` of `layers` puts a dot in: a
/// quarter of [`STIPPLE_BASE_DENSITY`] for the first, boldest layer, up
/// to one and a half times it for the last.
fn stipple_density(layer: usize, layers: usize) -> f32 {
    let t = layer as f32 / (layers.max(2) - 1) as f32;
    let density = STIPPLE_BASE_DENSITY * (0.25 + 1.25 * t);
    // The two boldest layers are a quarter sparser again.
    if layer < 2 {
        density * 0.75
    } else {
        density
    }
}

/// The pixels of a stipple dot, chosen by `bits`: one, two side by side
/// or stacked, three in an L, or four in a square.
fn dot_shape(bits: u64) -> &'static [(i32, i32)] {
    const SHAPES: [&[(i32, i32)]; 10] = [
        &[(0, 0)],
        &[(0, 0), (1, 0)],
        &[(0, 0), (0, 1)],
        &[(0, 0), (1, 0), (0, 1)],
        &[(0, 0), (1, 0), (1, 1)],
        &[(0, 0), (0, 1), (1, 1)],
        &[(1, 0), (0, 1), (1, 1)],
        &[(0, 0), (1, 0), (0, 1), (1, 1)],
        &[(0, 0)],
        &[(0, 0), (1, 0)],
    ];
    SHAPES[(bits % SHAPES.len() as u64) as usize]
}

/// The relative luminance of an `0xRRGGBB` color, 0 to 1.
fn luminance(rgb: Rgb) -> f32 {
    let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Focus, Pane};
    use notegraph_core::{Document, Workspace};

    #[test]
    fn a_rounded_note_s_scrollbar_thumb_carries_its_corner() {
        const BG: Rgb = 0xffffff;
        const FRAME: Rgb = 0x000000;
        let note = Rect {
            x: 2.0,
            y: 2.0,
            w: 40.0,
            h: 40.0,
        };
        let (bw, w) = (2.0, 60);
        let draw = |theme, top: f32| {
            let mut pixels = vec![BG; w * w];
            let mut canvas = Canvas::new(&mut pixels, w, w);
            let thumb = Rect {
                x: note.right(),
                y: top,
                w: 10.0,
                h: 16.0,
            };
            draw_jut(&mut canvas, &note, &thumb, (bw, theme), FRAME);
            pixels
        };
        let at = |pixels: &[Rgb], x: f32, y: f32| pixels[y as usize * w + x as usize];
        let right = note.right() + 10.0 - 1.0;
        // At the top: the thumb's outer corner is cut round, the note's
        // corner beside it filled in, so the outline carries on.
        let top = draw(BorderTheme::Rounded, note.y);
        assert_eq!(at(&top, right, note.y), BG, "the thumb's corner is round");
        assert_eq!(at(&top, right - 6.0, note.y), FRAME, "its top edge");
        assert_eq!(at(&top, right, note.y + 8.0), FRAME, "its side");
        assert_eq!(
            at(&top, note.right() - 1.0, note.y),
            FRAME,
            "the note's corner beside it is filled in"
        );
        // Lower down, its bottom corner is round too, and the note's
        // corners are left alone.
        let mid = draw(BorderTheme::Rounded, 14.0);
        assert_eq!(at(&mid, right, 14.0), BG);
        assert_eq!(at(&mid, right, 14.0 + 15.0), BG);
        assert_eq!(at(&mid, note.right() - 1.0, note.y), BG);
        // Where it meets the note's side, the inner corners are filled
        // to an arc: just beside the note, not out at the arc's middle.
        assert_eq!(at(&mid, note.right(), 13.0), FRAME, "above");
        assert_eq!(at(&mid, note.right(), 14.0 + 16.0), FRAME, "below");
        assert_eq!(at(&mid, note.right() + 4.0, 14.0 + 20.0), BG);
        // A square note's thumb stays square.
        let square = draw(BorderTheme::Square, note.y);
        assert_eq!(at(&square, right, note.y), FRAME);
        // A chamfered note's thumb is cut across, its corner beside the
        // note filled in.
        let chamfer = draw(BorderTheme::Chamfer, note.y);
        assert_eq!(at(&chamfer, right, note.y), BG, "the thumb's corner is cut");
        assert_eq!(at(&chamfer, right - 6.0, note.y), FRAME, "past the cut");
        assert_eq!(at(&chamfer, note.right() - 1.0, note.y), FRAME);
        // Within reach of the note's corner, the thumb runs on to the
        // note's top: one corner, not a notch beside the note's.
        let near = draw(BorderTheme::Chamfer, note.y + 3.0);
        assert_eq!(at(&near, right - 6.0, note.y), FRAME, "run on to the top");
        assert_eq!(at(&near, note.right() - 1.0, note.y), FRAME);
        assert_eq!(at(&near, right, note.y), BG, "the one corner is cut");
        // Its corners are no bigger than the thumb has room for: a
        // straight side is left between them, not an arrow's point.
        let mid = draw(BorderTheme::Chamfer, 14.0);
        for y in [20.0, 22.0, 24.0] {
            assert_eq!(at(&mid, right, y), FRAME, "the straight side, row {y}");
        }
    }

    /// A document whose root links a child, with a short-labelled group
    /// round both cells; the group's id and the root's.
    fn grouped_document() -> (Document, NodeId, NodeId) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let child = doc.create_linked_page(&root, 1).unwrap();
        doc.page_mut(&child).unwrap().insert("Child\nbody");
        let cells = grid::cells(&doc);
        let (group, _) = grid::add_group(&mut doc, cells[&root], cells[&child]);
        doc.set_group_label(&group, Some("A".into()));
        (doc, group, root)
    }

    /// A scene of `doc` like the view tests' one: a 1000x600 window.
    fn grouped_scene<'a>(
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
            focus_mode: notegraph_core::session::FocusMode::Off,
            highlight: None,
            label_edit: None,
            dim_others: false,
            note_size: (56.0, 80.0),
            panel_help: true,
            keys: Box::leak(Box::default()),
            max_visible_sections: 3,
            section_stack: &[],
            current_file: "test.canvas",
            canvases: &[],
            canvas_slots: &[],
            completion: None,
            current_path: "/test.canvas",
            banner: None,
            link_edges: &[],
            scripts: Box::leak(Box::default()),
            vim: None,
            wallpaper: Wallpaper::Stipple,
            recolor: None,
            group_background: None,
            pins: &[],
        }
    }

    #[test]
    fn a_group_label_stays_anchored_to_the_top_left_of_its_box_across_pan_and_zoom() {
        let (doc, group, root) = grouped_document();
        let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = grouped_scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        let pad = m.px(MAP_LABEL_PAD);
        let zooms = [1.0, 0.7, 0.45, 0.3, 0.25, 0.2, GROUP_OVERVIEW_ZOOM * 0.8];
        for zoom in zooms {
            // The wheel's zoom and the keys' pan, as `app/map_keys.rs`
            // drives them.
            view.zoom_at(&scene, zoom / view.zoom, (500.0, 300.0));
            assert_eq!(view.zoom, zoom);
            for (dx, dy) in [(0.0, 0.0), (173.0, -87.0), (-241.0, 129.0)] {
                view.pan(&scene, dx, dy);
                let origin = view.origin;
                let tags = view.group_tags(&scene, None);
                assert_eq!(tags.len(), 1, "one label at zoom {zoom}");
                let tag = &tags[0];
                assert_eq!(tag.group, group);
                let grect = view
                    .groups(&scene)
                    .into_iter()
                    .find(|(id, _)| *id == group)
                    .unwrap()
                    .1;
                if view.stage() == Stage::GroupOverview {
                    // On the block's upper left edge, outside it.
                    assert!(
                        (tag.rect.x - grect.x).abs() <= 1.0,
                        "left aligned at zoom {zoom}, origin {origin:?}"
                    );
                    assert!(
                        (tag.rect.bottom() - grect.y).abs() <= 1.0,
                        "above the top edge at zoom {zoom}, origin {origin:?}"
                    );
                } else {
                    // Across the top edge, two paddings in from the left
                    // corner, whatever the zoom and wherever the map pans.
                    assert!(
                        (tag.rect.x - (grect.x + 2.0 * pad)).abs() <= 1.0,
                        "two paddings in from the left corner at zoom {zoom}, origin {origin:?}"
                    );
                    assert!(
                        (tag.rect.y + tag.rect.h / 2.0 - grect.y).abs() <= 1.0,
                        "across the top edge at zoom {zoom}, origin {origin:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn group_tag_at_finds_the_label_where_group_tags_puts_it() {
        let (doc, group, root) = grouped_document();
        let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = grouped_scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        for zoom in [1.0, 0.45, 0.25, GROUP_OVERVIEW_ZOOM * 0.8] {
            view.zoom = zoom;
            let tag = &view.group_tags(&scene, None)[0];
            // The drawn box hits the group, at the column of the point.
            assert_eq!(
                view.group_tag_at(&scene, None, tag.rect.x + 1.0, tag.rect.y + 1.0),
                Some((group.clone(), 0)),
                "top left of the drawn label at zoom {zoom}"
            );
            let col = 1;
            let x = tag.rect.x + m.px(MAP_LABEL_PAD) + col as f32 * m.info_grid().advance();
            assert_eq!(
                view.group_tag_at(&scene, None, x, tag.rect.y + 1.0),
                Some((group.clone(), col)),
                "column {col} of the drawn label at zoom {zoom}"
            );
        }
    }

    /// A note as `place_labels` sees one, for label placement tests.
    fn bare_node(id: &str, x: f32, y: f32, w: f32, h: f32) -> Node {
        Node {
            page: NodeId::from(id),
            rect: Rect { x, y, w, h },
            text: TextLayout {
                lines: Vec::new(),
                height: 0.0,
            },
            top: 0.0,
            range: 0.0,
        }
    }

    /// A window big enough that every candidate is inside it.
    fn wide_window() -> Rect {
        Rect {
            x: -10000.0,
            y: -10000.0,
            w: 20000.0,
            h: 20000.0,
        }
    }

    #[test]
    fn a_label_out_of_sight_moves_along_its_curve_into_the_window() {
        let m = crate::view::test_metrics();
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 300.0,
        };
        let line = |y: f32| [(-800.0, y), (-400.0, y), (300.0, y), (380.0, y)];
        let (a, b) = (line(100.0), line(100.0));
        let labels = place_labels(&[(&a, "because"), (&b, "then")], &[], &m, &window, &[]);
        for label in &labels {
            let r = label.rect;
            assert!(r.x >= 0.0 && r.right() <= 400.0, "in the window: {r:?}");
        }
    }

    #[test]
    fn labels_keep_off_notes_and_each_other_and_place_the_same_every_time() {
        let m = crate::view::test_metrics();
        // A note across the middle of two links' curves.
        let nodes = vec![bare_node("block", 180.0, 90.0, 40.0, 20.0)];
        let line = |y: f32| [(0.0, y), (150.0, y), (250.0, y), (400.0, y)];
        let items = [(&line(100.0), "because"), (&line(120.0), "then")];
        let first = place_labels(&items, &nodes, &m, &wide_window(), &[]);
        let second = place_labels(&items, &nodes, &m, &wide_window(), &[]);
        assert_eq!(first, second, "deterministic across runs");
        let clear = m.px(LABEL_CLEARANCE);
        for label in &first {
            assert!(!label.dimmed, "a free place was found: {:?}", label.rect);
            for n in &nodes {
                let around = Rect {
                    x: n.rect.x - clear,
                    y: n.rect.y - clear,
                    w: n.rect.w + 2.0 * clear,
                    h: n.rect.h + 2.0 * clear,
                };
                let o = label.rect.intersect(&around);
                assert!(
                    o.w <= 0.0 || o.h <= 0.0,
                    "off the note: {:?} vs {:?}",
                    label.rect,
                    n.rect
                );
            }
        }
        let (p, q) = (first[0].rect, first[1].rect);
        let apart = p.right() <= q.x || q.right() <= p.x || p.bottom() <= q.y || q.bottom() <= p.y;
        assert!(apart, "the labels do not intersect: {p:?} {q:?}");
    }

    #[test]
    fn labels_keep_clear_of_group_labels_among_the_taken_rects() {
        let m = crate::view::test_metrics();
        let curve = [(0.0, 100.0), (150.0, 100.0), (250.0, 100.0), (400.0, 100.0)];
        // Group labels' boxes right where the first candidates go.
        let (_, w, h) = label_layout(&curve, "because", &m);
        let clear = m.px(LABEL_CLEARANCE);
        let taken = vec![
            label_candidate(&curve, 0.5, 1.0, w, h, clear, &m),
            label_candidate(&curve, 0.5, -1.0, w, h, clear, &m),
        ];
        let labels = place_labels(&[(&curve, "because")], &[], &m, &wide_window(), &taken);
        assert!(!labels[0].dimmed, "a later candidate was free");
        for t in &taken {
            let o = labels[0].rect.intersect(t);
            assert!(
                o.w <= 0.0 || o.h <= 0.0,
                "clear of the group label: {:?} vs {t:?}",
                labels[0].rect
            );
        }
    }

    #[test]
    fn a_label_with_no_free_place_sits_at_the_least_overlapping_candidate_dimmed() {
        let m = crate::view::test_metrics();
        // A note over the whole curve: no candidate is clear of it.
        let nodes = vec![bare_node("wall", -100.0, 0.0, 600.0, 300.0)];
        let curve = [(0.0, 100.0), (150.0, 100.0), (250.0, 100.0), (400.0, 100.0)];
        let items = [(&curve, "because")];
        let first = place_labels(&items, &nodes, &m, &wide_window(), &[]);
        let second = place_labels(&items, &nodes, &m, &wide_window(), &[]);
        assert_eq!(first, second, "deterministic across runs");
        assert!(
            first[0].dimmed,
            "no candidate was free: {:?}",
            first[0].rect
        );
        // The least-overlapping candidate, of all the candidates.
        let (_, w, h) = label_layout(&curve, "because", &m);
        let clear = m.px(LABEL_CLEARANCE);
        let candidates: Vec<Rect> = LABEL_TS
            .iter()
            .enumerate()
            .flat_map(|(i, &t)| {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                [side, -side].map(|s| label_candidate(&curve, t, s, w, h, clear, &m))
            })
            .collect();
        let best = candidates
            .iter()
            .min_by(|a, b| {
                overlap_with(a, &nodes, &[], clear).total_cmp(&overlap_with(b, &nodes, &[], clear))
            })
            .unwrap();
        assert_eq!(first[0].rect, *best);
    }

    #[test]
    fn the_stage_follows_the_zoom() {
        let view = |zoom| GraphView {
            origin: (0.0, 0.0),
            zoom,
            seed: 0,
            scroll: HashMap::new(),
            selected: Selection::default(),
        };
        assert_eq!(view(1.0).stage(), Stage::Full);
        assert_eq!(view(OVERVIEW_ZOOM).stage(), Stage::Full);
        assert_eq!(view(FULL_ZOOM).stage(), Stage::Full, "contents 15% longer");
        assert_eq!(view(FULL_ZOOM * 0.9).stage(), Stage::Overview);
        assert_eq!(view(OVERVIEW_ZOOM * 0.8).stage(), Stage::Overview);
        assert_eq!(view(GROUP_OVERVIEW_ZOOM).stage(), Stage::Overview);
        assert_eq!(
            view(GROUP_OVERVIEW_ZOOM * 0.8).stage(),
            Stage::GroupOverview
        );
        assert_eq!(view(CANVAS_OVERVIEW_ZOOM).stage(), Stage::GroupOverview);
        assert_eq!(
            view(CANVAS_OVERVIEW_ZOOM * 0.8).stage(),
            Stage::CanvasOverview
        );
    }

    /// A scene with one note, in a 1000x600 window, as the view tests
    /// build one.
    fn noted_scene<'a>(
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
            focus: crate::view::Focus::Pane(crate::view::Pane::Primary),
            focus_mode: notegraph_core::session::FocusMode::Off,
            highlight: None,
            label_edit: None,
            dim_others: false,
            note_size: (56.0, 80.0),
            panel_help: true,
            keys: Box::leak(Box::default()),
            max_visible_sections: 3,
            section_stack: &[],
            current_file: "test.canvas",
            canvases: &[],
            canvas_slots: &[],
            completion: None,
            current_path: "/test.canvas",
            banner: None,
            link_edges: &[],
            scripts: Box::leak(Box::default()),
            vim: None,
            wallpaper: Wallpaper::Stipple,
            recolor: None,
            group_background: None,
            pins: &[],
        }
    }

    #[test]
    fn repeated_zoom_out_at_the_centre_clamps_at_min_zoom_and_crosses_every_stage() {
        let doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = noted_scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        let centre = (scene.width / 2.0, scene.height / 2.0);
        // Zooming out a step at a time, as the command keys do, from
        // full size: each stage of the map comes, in order.
        let mut stages = vec![view.stage()];
        while view.zoom > min_zoom(&scene) {
            view.zoom_at(&scene, 0.8, centre);
            if view.stage() != *stages.last().unwrap() {
                stages.push(view.stage());
            }
        }
        assert_eq!(
            stages,
            [
                Stage::Full,
                Stage::Overview,
                Stage::GroupOverview,
                Stage::CanvasOverview
            ]
        );
        assert_eq!(view.zoom, min_zoom(&scene), "clamped, not below");
        view.zoom_at(&scene, 0.01, centre);
        assert_eq!(view.zoom, min_zoom(&scene), "still clamped");
    }

    #[test]
    fn zoom_in_at_the_centre_caps_at_full_size_and_keeps_the_centre_fixed() {
        let doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let ws = Workspace::new(&doc, std::slice::from_ref(&root), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = noted_scene(&doc, &ws, &m, &theme);
        let centre = (scene.width / 2.0, scene.height / 2.0);
        let mut view = GraphView::new(&scene);
        // Within one stage the anchor is the centre itself: the canvas
        // point under it stays put, up to the whole-pixel rounding of
        // `keep_in_frame`.
        let origin = view.origin;
        let zoom = view.zoom;
        view.zoom_at(&scene, 0.8, centre);
        let ratio = view.zoom / zoom;
        let expected = (
            centre.0 - (centre.0 - origin.0) * ratio,
            centre.1 - (centre.1 - origin.1) * ratio,
        );
        assert!(
            (view.origin.0 - expected.0).abs() <= 0.5 && (view.origin.1 - expected.1).abs() <= 0.5,
            "the centre stays put: {:?} vs {expected:?}",
            view.origin
        );
        // Zooming in caps at full size.
        view.zoom_at(&scene, 1000.0, centre);
        assert_eq!(view.zoom, 1.0, "capped");
        view.zoom_at(&scene, 1.25, centre);
        assert_eq!(view.zoom, 1.0, "still capped");
    }

    #[test]
    fn each_opening_of_the_map_shows_another_stretch_of_background() {
        let view = |seed| GraphView {
            origin: (0.0, 0.0),
            zoom: 1.0,
            seed,
            scroll: HashMap::new(),
            selected: Selection::default(),
        };
        assert_ne!(fresh_seed(), fresh_seed());
        assert_ne!(view(1).pattern_shift(), view(2).pattern_shift());
        assert_eq!(view(7).pattern_shift(), view(7).pattern_shift());
    }

    #[test]
    fn nearest_picks_the_note_straight_ahead_over_one_off_to_the_side() {
        let node = |id: &str, x: f32, y: f32| Node {
            page: NodeId::from(id),
            rect: Rect {
                x,
                y,
                w: 100.0,
                h: 50.0,
            },
            text: TextLayout {
                lines: Vec::new(),
                height: 0.0,
            },
            top: 0.0,
            range: 0.0,
        };
        let nodes = [
            node("here", 0.0, 0.0),
            node("right", 300.0, 0.0),
            node("near_diagonal", 160.0, 150.0),
            node("below", 0.0, 200.0),
            node("left", -300.0, 20.0),
        ];
        let from = nodes[0].rect;
        let pick = |dir| nearest(&nodes, &from, dir).map(|id| id.to_string());
        assert_eq!(pick(Dir::Right).as_deref(), Some("right"));
        assert_eq!(pick(Dir::Down).as_deref(), Some("below"));
        assert_eq!(pick(Dir::Left).as_deref(), Some("left"));
        assert_eq!(pick(Dir::Up), None);
    }

    #[test]
    fn the_boldest_stipple_layer_is_sparsest_and_the_faintest_densest() {
        let base = STIPPLE_BASE_DENSITY;
        assert_eq!(stipple_density(0, 5), base * 0.25 * 0.75);
        assert_eq!(stipple_density(4, 5), base * 1.5);
        assert!(stipple_density(1, 5) < stipple_density(2, 5));
    }

    #[test]
    fn stipple_layers_draw_dots_then_lines_then_circles_then_both() {
        let marks: Vec<_> = (0..5).map(|l| stipple_mark(l, 5, 0)).collect();
        assert_eq!(
            marks,
            [Mark::Dot, Mark::Dot, Mark::Line, Mark::Circle, Mark::Line]
        );
        assert_eq!(stipple_mark(4, 5, 1), Mark::Circle);
        let m = crate::view::test_metrics();
        let sizes: Vec<_> = [0, 0x80, 0xff].iter().map(|&b| mark_size(b, &m)).collect();
        assert_eq!((sizes[0], sizes[2]), (1, 20));
        assert!(sizes[1] < 10, "mostly small");
    }

    #[test]
    fn stipple_dots_are_one_to_four_pixels() {
        let sizes: std::collections::BTreeSet<_> = (0..10).map(|b| dot_shape(b).len()).collect();
        assert_eq!(sizes.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_backdrop_tile_draws_the_light_or_dark_version_asked() {
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let tile = |wallpaper: Wallpaper| {
            let mut pixels = vec![0; 64 * 64];
            let mut canvas = Canvas::new(&mut pixels, 64, 64);
            paint_wallpaper_tile(&mut canvas, wallpaper, (&m, &theme), (0, 0), (0, 0));
            pixels
        };
        let light = tile(Wallpaper::parse("arcs_light").unwrap());
        let dark = tile(Wallpaper::parse("arcs_dark").unwrap());
        assert_ne!(light, dark, "the version reaches the tile");
        assert_eq!(light, tile(Wallpaper::Arcs), "arcs is a light texture");
    }

    #[test]
    fn luminance_runs_from_black_to_white() {
        assert_eq!(luminance(0x000000), 0.0);
        assert!((luminance(0xffffff) - 1.0).abs() < 1e-6);
        assert!(luminance(0xc0392b) < luminance(0xd9d6cc), "red stands out");
    }

    /// A scene with `document` on an 800x600 window, for map layout
    /// tests.
    fn test_scene<'a>(
        document: &'a notegraph_core::Document,
        workspace: &'a notegraph_core::Workspace,
        metrics: &'a Metrics,
        theme: &'a Theme,
    ) -> Scene<'a> {
        Scene {
            document,
            theme,
            workspace,
            metrics,
            focus_mode: notegraph_core::session::FocusMode::Off,
            width: 800.0,
            height: 600.0,
            expanded: None,
            focus: crate::view::Focus::Pane(crate::view::Pane::Primary),
            highlight: None,
            label_edit: None,
            dim_others: false,
            note_size: (40.0, 80.0),
            panel_help: false,
            keys: Box::leak(Box::default()),
            max_visible_sections: 3,
            section_stack: &[],
            vim: None,
            wallpaper: Default::default(),
            recolor: None,
            group_background: None,
            pins: &[],
            scripts: Box::leak(Box::default()),
            current_file: "test.canvas",
            canvases: &[],
            current_path: "",
            banner: None,
            link_edges: &[],
            canvas_slots: &[],
            completion: None,
        }
    }

    /// A document of four notes on a grid: "Root" at (0,0), "Alpha" at
    /// (0,1), "Beta" at (1,1), "Gamma" far away at (5,5).
    fn gridded_document() -> (Document, Vec<NodeId>, NodeId) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root");
        let alpha = doc.create_page();
        doc.page_mut(&alpha).unwrap().insert("Alpha");
        let beta = doc.create_page();
        doc.page_mut(&beta).unwrap().insert("Beta");
        let gamma = doc.create_page();
        doc.page_mut(&gamma).unwrap().insert("Gamma");
        for (id, col, row) in [(&root, 0, 0), (&alpha, 0, 1), (&beta, 1, 1), (&gamma, 5, 5)] {
            doc.page_mut(id).unwrap().set_cell(Some(Cell { col, row }));
        }
        (doc, vec![root, alpha, beta, gamma.clone()], gamma)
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
            focus_mode: notegraph_core::session::FocusMode::Off,
            highlight: None,
            label_edit: None,
            dim_others: false,
            note_size: (56.0, 80.0),
            panel_help: true,
            keys: Box::leak(Box::default()),
            max_visible_sections: 3,
            section_stack: &[],
            current_file: "test.canvas",
            canvases: &[],
            canvas_slots: &[],
            completion: None,
            current_path: "/test.canvas",
            banner: None,
            link_edges: &[],
            scripts: Box::leak(Box::default()),
            vim: None,
            wallpaper: notegraph_core::settings::Wallpaper::Stipple,
            recolor: None,
            group_background: None,
            pins: &[],
        }
    }

    #[test]
    fn cell_under_maps_screen_points_to_the_grid_cells_under_them() {
        let mut doc = notegraph_core::Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root");
        doc.page_mut(&root)
            .unwrap()
            .set_cell(Some(Cell { col: 0, row: 0 }));
        let a = doc.create_page();
        doc.page_mut(&a).unwrap().insert("A");
        doc.page_mut(&a)
            .unwrap()
            .set_cell(Some(Cell { col: 2, row: 0 }));
        // A group over column 1, rows 0 to 1: a note placed under a
        // point in its box joins it.
        grid::add_group(&mut doc, Cell { col: 1, row: 0 }, Cell { col: 1, row: 1 });
        let workspace = notegraph_core::Workspace::new(&doc, &[], &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = test_scene(&doc, &workspace, &m, &theme);
        // Window 800 wide, notes 40% of it: 320 units, 560 apart.
        let view = GraphView {
            origin: (0.0, 0.0),
            zoom: 1.0,
            seed: 0,
            scroll: HashMap::new(),
            selected: Default::default(),
        };
        let at = |x: f32, y: f32| view.cell_under(&scene, x, y);
        assert_eq!(at(10.0, 10.0), Cell { col: 0, row: 0 }, "over the root");
        assert_eq!(
            at(439.0, 10.0),
            Cell { col: 0, row: 0 },
            "its band ends at 440"
        );
        assert_eq!(at(441.0, 10.0), Cell { col: 1, row: 0 }, "the gap bisected");
        assert_eq!(
            at(1121.0, 10.0),
            Cell { col: 2, row: 0 },
            "over the other note"
        );
        assert_eq!(
            at(10.0, 200.0),
            Cell { col: 0, row: 1 },
            "empty space below"
        );
        assert_eq!(
            at(441.0, 200.0),
            Cell { col: 1, row: 1 },
            "in the group's box"
        );
        // Panned: the same canvas point under another screen point.
        let view = GraphView {
            origin: (100.0, 50.0),
            ..view
        };
        assert_eq!(
            view.cell_under(&scene, 110.0, 60.0),
            Cell { col: 0, row: 0 }
        );
        // The cell under a point in the group's box is in the group, so
        // a note moved there joins it.
        let cell = view.cell_under(&scene, 541.0, 250.0);
        assert!(doc.groups()[0].contains(cell));
        let new = doc.create_page();
        grid::move_note(&mut doc, &new, cell);
        let group = doc.groups()[0].clone();
        assert!(grid::notes_in_group(&doc, &group).contains(&new));
    }

    #[test]
    fn a_selection_toggles_collapses_and_clears() {
        let mut sel = Selection::default();
        assert!(sel.is_empty());
        sel.toggle(&NodeId::from("a"));
        sel.toggle(&NodeId::from("b"));
        assert_eq!(sel.len(), 2);
        assert!(sel.contains(&NodeId::from("a")));
        sel.toggle(&NodeId::from("a"));
        assert!(!sel.contains(&NodeId::from("a")));
        assert_eq!(sel.len(), 1);
        sel.collapse(NodeId::from("c"));
        assert_eq!(sel.iter().collect::<Vec<_>>(), [&NodeId::from("c")]);
        sel.set([NodeId::from("x"), NodeId::from("x"), NodeId::from("y")]);
        assert_eq!(sel.len(), 2, "repeats drop out");
        sel.remove(&NodeId::from("x"));
        assert_eq!(sel.iter().collect::<Vec<_>>(), [&NodeId::from("y")]);
        sel.clear();
        assert!(sel.is_empty());
    }

    #[test]
    fn a_rubber_band_catches_exactly_the_frames_it_intersects() {
        let node = |id: &str, x: f32, y: f32| Node {
            page: NodeId::from(id),
            rect: Rect {
                x,
                y,
                w: 100.0,
                h: 50.0,
            },
            text: TextLayout {
                lines: Vec::new(),
                height: 0.0,
            },
            top: 0.0,
            range: 0.0,
        };
        let nodes = [
            node("a", 0.0, 0.0),
            node("b", 200.0, 0.0),
            node("c", 0.0, 200.0),
        ];
        let band = Rect {
            x: -10.0,
            y: -10.0,
            w: 150.0,
            h: 100.0,
        };
        assert_eq!(
            notes_within(&nodes, &band),
            [NodeId::from("a")],
            "only the intersecting frame"
        );
        // Touching an edge exactly catches nothing.
        let edge = Rect {
            x: 100.0,
            y: 0.0,
            w: 100.0,
            h: 50.0,
        };
        assert!(notes_within(&nodes, &edge).is_empty());
        let all = Rect {
            x: -100.0,
            y: -100.0,
            w: 1000.0,
            h: 1000.0,
        };
        assert_eq!(notes_within(&nodes, &all).len(), 3);
    }

    #[test]
    fn a_rubber_band_on_the_map_selects_the_notes_it_touches() {
        let (doc, ids, _) = gridded_document();
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        let nodes = view.nodes(&scene);
        assert_eq!(nodes.len(), 4);
        // A band over the first note's frame alone.
        let rect = nodes[0].rect;
        view.select_within(&scene, &rect);
        assert_eq!(view.selected.iter().collect::<Vec<_>>(), [&nodes[0].page]);
        // A band over everything selects all.
        let all = Rect {
            x: -10_000.0,
            y: -10_000.0,
            w: 20_000.0,
            h: 20_000.0,
        };
        view.select_within(&scene, &all);
        assert_eq!(view.selected.len(), 4);
        // Shift-click toggles one out of, then back into, the selection.
        view.toggle_selected(&ids[1]);
        assert!(!view.selected.contains(&ids[1]));
        view.toggle_selected(&ids[1]);
        assert!(view.selected.contains(&ids[1]));
        view.collapse_selected(ids[2].clone());
        assert_eq!(view.selected.iter().collect::<Vec<_>>(), [&ids[2]]);
    }

    #[test]
    fn a_note_with_dimensions_is_drawn_at_its_own_size() {
        let (mut doc, ids, _) = gridded_document();
        doc.page_mut(&ids[0])
            .unwrap()
            .set_dimensions(Some((900, 300)));
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let view = GraphView::new(&scene);
        let nodes = view.nodes(&scene);
        let scale = unit(&m) * view.zoom;
        assert_eq!(nodes[0].rect.w, (900.0 * scale).round(), "its own width");
        assert_eq!(nodes[0].rect.h, (300.0 * scale).round(), "its own height");
        assert_eq!(
            nodes[1].rect.w,
            view.node_width(&scene),
            "the others regular"
        );
        // The live preview: the note drawn at the pointer's size.
        let (preview, _) = view.layout_with(&scene, Some((&ids[0], (1200, 400))));
        assert_eq!(preview[0].rect.w, (1200.0 * scale).round());
        assert_eq!(preview[0].rect.h, (400.0 * scale).round());
    }

    #[test]
    fn in_the_overview_a_resized_note_keeps_its_size_and_clear_of_the_rest() {
        let (mut doc, ids, _) = gridded_document();
        // Root, at (0,0), resized wider and taller than a regular note;
        // Alpha (0,1) is below it, Beta (1,1) below and right.
        doc.page_mut(&ids[0])
            .unwrap()
            .set_dimensions(Some((900, 800)));
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = 0.3;
        assert_eq!(view.stage(), Stage::Overview);
        let nodes = view.nodes(&scene);
        let node = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
        let scale = unit(&m) * view.zoom;
        let (root, alpha, beta) = (node(&ids[0]), node(&ids[1]), node(&ids[2]));
        assert_eq!(root.w, (900.0 * scale).round(), "its own width");
        assert_eq!(root.h, (800.0 * scale).round(), "its own height");
        for other in &nodes[1..] {
            let r = other.rect;
            let apart = r.x >= root.right()
                || r.right() <= root.x
                || r.y >= root.bottom()
                || r.bottom() <= root.y;
            assert!(apart, "{} overlaps the resized note", other.page);
        }
        let gap = |g: i64| (g as f32 * scale).floor();
        assert!(
            beta.x >= root.right() + gap(COLUMN_GAP),
            "its column is as wide"
        );
        assert!(
            alpha.y >= root.bottom() + gap(ROW_GAP),
            "its row is as tall"
        );
        // Pointing at the cells uses the same grid: just right of the
        // resized note is column 1, and its top left is its own.
        let cell = view.cell_under(&scene, root.right() + 2.0, root.y + 2.0);
        assert_eq!(
            cell,
            Cell { col: 0, row: 0 },
            "half a gap is still its band"
        );
        let beyond = view.cell_under(&scene, beta.x + 2.0, root.y + 2.0);
        assert_eq!(beyond, Cell { col: 1, row: 0 });
        assert_eq!(
            view.drop_cell(&scene, &ids[1], (beta.x - alpha.x, 0.0)),
            Some(Cell { col: 1, row: 1 }),
            "dropped on Beta's top left"
        );
        // Each column's and row's box fits the resized note.
        let grid = view.grid(&scene);
        let first = grid.cell_rect(Cell { col: 0, row: 0 });
        assert_eq!((first.width, first.height), (900, 800));
    }

    #[test]
    fn a_dragged_resized_note_highlights_its_own_size() {
        let (mut doc, ids, _) = gridded_document();
        doc.page_mut(&ids[3])
            .unwrap()
            .set_dimensions(Some((900, 800)));
        let landing = GraphView::landing_cells(&doc, &[], &ids[3], Cell { col: 2, row: 0 });
        assert_eq!(landing, vec![(Cell { col: 2, row: 0 }, (900, 800))]);
        // The box inverted is the note's size and half a gap round it,
        // not a regular note's.
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = 0.3;
        // Far from the origin's corner, so the box is not clipped.
        view.origin = (400.0, 400.0);
        let (cw, ch) = (2000, 2000);
        let mut pixels = vec![0u32; cw * ch];
        view.draw_grid_highlight(&mut Canvas::new(&mut pixels, cw, ch), &scene, &landing);
        let scale = unit(&m) * view.zoom;
        let (w, h) = (
            (900.0 * scale).round() as i32 + 2 * (COLUMN_GAP as f32 * scale / 2.0).round() as i32,
            (800.0 * scale).round() as i32 + 2 * (ROW_GAP as f32 * scale / 2.0).round() as i32,
        );
        let lit: Vec<(usize, usize)> = (0..cw * ch)
            .filter(|&i| pixels[i] != 0)
            .map(|i| (i % cw, i / cw))
            .collect();
        let span = |f: fn(&(usize, usize)) -> usize| {
            let v = lit.iter().map(f);
            (v.clone().max().unwrap() - v.min().unwrap() + 1) as i32
        };
        let (iw, ih) = (span(|p| p.0), span(|p| p.1));
        let bw = frame_width(&m).max(1.0) as i32;
        assert_eq!((iw, ih), (w + bw / 2, h + bw / 2));
    }

    #[test]
    fn the_drag_highlight_inverts_the_group_borders_under_it() {
        let (mut doc, ids, _) = gridded_document();
        // A group round Beta's cell, (1,1); Root is dragged onto it.
        grid::add_group(&mut doc, Cell { col: 1, row: 1 }, Cell { col: 1, row: 1 });
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.zoom = 0.3;
        view.origin = (40.0, 40.0);
        let nodes = view.nodes(&scene);
        let node = |id: &NodeId| nodes.iter().find(|n| n.page == *id).unwrap().rect;
        let (root, beta) = (node(&ids[0]), node(&ids[2]));
        let offset = (beta.x - root.x, beta.y - root.y);
        let (_, group) = view.groups(&scene)[0];
        let mut fonts = crate::view::Fonts::load("", crate::view::FONT_SIZE).unwrap();
        let (w, h) = (scene.width as usize, scene.height as usize);
        let draw = |moving: Option<(f32, f32)>, fonts: &mut crate::view::Fonts| {
            let mut pixels = vec![0u32; w * h];
            let editing = Editing {
                note: Some(&ids[0]),
                moving,
                ..Editing::default()
            };
            view.draw(&mut Canvas::new(&mut pixels, w, h), fonts, &scene, &editing);
            pixels
        };
        let still = draw(None, &mut fonts);
        let dragged = draw(Some(offset), &mut fonts);
        // A point on the group's left border, halfway down.
        let (x, y) = (group.x as usize, (group.y + group.h / 2.0) as usize);
        let at = |pixels: &[u32]| pixels[y * w + x] & 0x00ff_ffff;
        assert_eq!(at(&still), theme.border.0 & 0x00ff_ffff, "the border");
        assert_eq!(at(&dragged), at(&still) ^ 0x00ff_ffff, "inverted");
    }

    #[test]
    fn the_resize_preview_snaps_to_ten_and_the_regular_size_within_20() {
        let (doc, ids, _) = gridded_document();
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let view = GraphView::new(&scene);
        let node = view
            .nodes(&scene)
            .into_iter()
            .find(|n| n.page == ids[0])
            .unwrap();
        let scale = unit(&m) * view.zoom;
        let at = |dx: f32, dy: f32| {
            view.resize_preview(
                &scene,
                &ids[0],
                node.rect.x + dx * scale,
                node.rect.y + dy * scale,
            )
        };
        let (reg_w, reg_h) = regular_note_size(&scene, scene.document.page(&ids[0]).unwrap());
        // A pointer 257 canvas units right and 103 down snaps to 260x100
        // (past the tolerance of the regular size).
        assert_eq!(
            at(257.0, 103.0),
            Some((260.max(reg_w / 2), 100.max(reg_h / 2)))
        );
        // Within 20 of the regular width it snaps to the regular size.
        assert_eq!(at(reg_w as f32 - 20.0, 0.0), Some((reg_w, reg_h / 2)));
        assert_eq!(at(reg_w as f32 + 19.0, 0.0), Some((reg_w, reg_h / 2)));
        // Past the tolerance, the 10 grid; never below half the regular.
        assert_eq!(
            at(reg_w as f32 + 25.0, 0.0).map(|s| s.0),
            Some((reg_w + 30).max(reg_w / 2))
        );
        assert_eq!(
            at(3.0, 3.0),
            Some((reg_w / 2, reg_h / 2)),
            "half the minimum"
        );
    }

    #[test]
    fn select_all_in_group_selects_every_note_seated_in_it() {
        let (mut doc, ids, _) = gridded_document();
        // A group over cells (0,0) to (1,2): Root, Alpha and Beta in it.
        let (group, _) =
            grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 2 });
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        view.select_group(&scene, &group);
        let mut selected: Vec<&NodeId> = view.selected.iter().collect();
        selected.sort_by_key(|id| id.as_str().to_owned());
        let mut want: Vec<NodeId> = ids[..3].to_vec();
        want.push(group.clone());
        want.sort_by_key(|id| id.as_str().to_owned());
        assert_eq!(
            selected,
            want.iter().collect::<Vec<_>>(),
            "every note in the group and the group itself, not the one outside"
        );
        // A group id that is not one does nothing.
        let before = view.selected.clone();
        view.select_group(&scene, &ids[3]);
        assert_eq!(view.selected, before);
    }

    #[test]
    fn moving_a_selected_note_moves_the_whole_selection_by_the_same_delta() {
        let (mut doc, ids, _) = gridded_document();
        let ws = Workspace::new(&doc, std::slice::from_ref(&ids[0]), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let mut view = GraphView::new(&scene);
        // Root (0,0), Alpha (0,1) and Beta (1,1) selected; Gamma (5,5) not.
        view.selected
            .set([ids[0].clone(), ids[1].clone(), ids[2].clone()]);
        // Drag Root to (2, 0): every selected note moves by delta (2, 0)
        // relative to Gamma, then the grid is re-zeroed once.
        let shift = view.move_with_selection(&mut doc, &ids[0], Cell { col: 2, row: 0 });
        assert_eq!(shift, Some(Cell { col: -2, row: 0 }));
        let cells = grid::cells(&doc);
        assert_eq!(cells[&ids[0]], Cell { col: 0, row: 0 });
        assert_eq!(cells[&ids[1]], Cell { col: 0, row: 1 });
        assert_eq!(cells[&ids[2]], Cell { col: 1, row: 1 });
        assert_eq!(
            cells[&ids[3]],
            Cell { col: 3, row: 5 },
            "not selected: only the re-zeroing shifts it"
        );
        // A note not in the selection moves alone, swapping with the one there.
        view.selected.collapse(ids[3].clone());
        view.move_with_selection(&mut doc, &ids[3], Cell { col: 0, row: 0 });
        let cells = grid::cells(&doc);
        assert_eq!(cells[&ids[3]], Cell { col: 0, row: 0 });
        assert_eq!(cells[&ids[0]], Cell { col: 3, row: 5 }, "swapped out");
    }

    #[test]
    fn the_drop_highlight_covers_every_selected_notes_landing_cell() {
        let (doc, ids, _) = gridded_document();
        // Root (0,0), Alpha (0,1), Beta (1,1) selected; Gamma (5,5) not.
        let selected = [ids[0].clone(), ids[1].clone(), ids[2].clone()];
        // Dragging Root to (2, 0) lands the selection on (2,0), (2,1), (3,1).
        let landing = GraphView::landing_cells(&doc, &selected, &ids[0], Cell { col: 2, row: 0 });
        let cells: Vec<Cell> = landing.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            cells,
            vec![
                Cell { col: 2, row: 0 },
                Cell { col: 2, row: 1 },
                Cell { col: 3, row: 1 }
            ]
        );
        // A dragged note outside the selection lands alone.
        let cells = GraphView::landing_cells(&doc, &selected, &ids[3], Cell { col: 0, row: 0 });
        assert_eq!(cells, vec![(Cell { col: 0, row: 0 }, (0, 0))]);
    }

    /// A document of two notes with `n` links between them (one per
    /// paragraph pair, each labelled), plus a third note linked to the
    /// first one's title: the document, the pair's link ids in document
    /// order, the side link, and the two pages.
    fn paired_document(n: usize) -> (Document, Vec<LinkId>, LinkId, NodeId, NodeId) {
        let mut doc = Document::new();
        let a = doc.pages()[0].id().clone();
        let body = |prefix: &str| {
            std::iter::once("Title".to_owned())
                .chain((1..=n).map(|i| format!("{prefix}{i}")))
                .collect::<Vec<_>>()
                .join("\n")
        };
        doc.page_mut(&a).unwrap().insert(&body("a"));
        let b = doc.create_page();
        doc.page_mut(&b).unwrap().insert(&body("b"));
        let c = doc.create_page();
        doc.page_mut(&c).unwrap().insert("C");
        let mut links = Vec::new();
        for i in 1..=n {
            links.push(doc.add_link((&a, i), (&b, i), &format!("link{i}")).unwrap());
        }
        let side = doc.add_link((&c, 0), (&a, 0), "side").unwrap();
        (doc, links, side, a, b)
    }

    #[test]
    fn n_links_between_one_pair_share_one_curve_and_keep_n_labels() {
        let (doc, links, side, a, b) = paired_document(3);
        let ws = Workspace::new(&doc, std::slice::from_ref(&a), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let view = GraphView::new(&scene);
        assert_eq!(view.stage(), Stage::Full);
        let nodes = view.nodes(&scene);
        let edges = view.edges(&scene, &nodes, None);
        assert_eq!(edges.len(), 4, "every link keeps its own edge");
        let pairs = pair_curves(&edges);
        assert_eq!(pairs.len(), 2, "one curve per unordered pair of notes");
        let mut want = [a.clone(), b.clone()];
        want.sort();
        let shared = pairs.iter().find(|p| p.pages == want).unwrap();
        assert_eq!(shared.links, links, "the shared curve's links, in order");
        let gap = |p: &[(f32, f32); 4]| (p[3].0 - p[0].0).hypot(p[3].1 - p[0].1);
        let closest = edges
            .iter()
            .filter(|e| links.contains(&e.link))
            .min_by(|x, y| gap(&x.points).total_cmp(&gap(&y.points)))
            .unwrap();
        assert_eq!(
            shared.points, closest.points,
            "the curve between the pair's closest paragraph anchors"
        );
        // A distinct pair still gets a distinct curve of its own.
        let lone = pairs.iter().find(|p| p.links == [side]).unwrap();
        assert_eq!(lone.links.len(), 1);
        assert_ne!(
            lone.points, shared.points,
            "distinct pairs, distinct curves"
        );
        // Every link's label is still placed, on its own curve.
        let labelled: Vec<&Edge> = edges.iter().filter(|e| !e.label.is_empty()).collect();
        let labels = place_labels(&curves(&labelled), &nodes, &m, &scene.window(), &[]);
        assert_eq!(labels.len(), labelled.len());
        let pair_labels = labelled
            .iter()
            .zip(&labels)
            .filter(|(e, _)| links.contains(&e.link))
            .count();
        assert_eq!(pair_labels, 3, "N links on one pair still get N labels");
    }

    #[test]
    fn a_click_on_a_shared_curve_lands_on_all_its_links() {
        let (doc, links, _side, a, _b) = paired_document(3);
        let ws = Workspace::new(&doc, std::slice::from_ref(&a), &[]);
        let m = crate::view::test_metrics();
        let theme = Theme::default();
        let scene = scene(&doc, &ws, &m, &theme);
        let view = GraphView::new(&scene);
        let nodes = view.nodes(&scene);
        let edges = view.edges(&scene, &nodes, None);
        let shared = pair_curves(&edges)
            .into_iter()
            .find(|p| p.links == links)
            .unwrap();
        let mut found = None;
        for i in 1..CURVE_STEPS {
            let t = i as f32 / CURVE_STEPS as f32;
            let (x, y) = bezier_at(&shared.points, t);
            if let MapHit::Curve(got) = view.hit(&scene, x, y, None, None) {
                found = Some(got);
                break;
            }
        }
        assert_eq!(found, Some(links), "the shared curve carries its links");
        // Far from every curve, a click lands on nothing.
        let (x, y) = bezier_at(&shared.points, 0.5);
        assert_eq!(view.hit(&scene, x + 5000.0, y, None, None), MapHit::Nothing);
    }

    #[test]
    fn a_click_on_a_shared_curve_cycles_through_its_links() {
        let (_doc, links, side, _a, _b) = paired_document(3);
        assert_eq!(cycle_link(&links, None), links[0], "none edited: the first");
        assert_eq!(cycle_link(&links, Some(&LinkRef::Doc(links[0]))), links[1]);
        assert_eq!(cycle_link(&links, Some(&LinkRef::Doc(links[1]))), links[2]);
        assert_eq!(
            cycle_link(&links, Some(&LinkRef::Doc(links[2]))),
            links[0],
            "wraps round"
        );
        assert_eq!(
            cycle_link(&links, Some(&LinkRef::Doc(side))),
            links[0],
            "a link outside the pair restarts"
        );
        assert_eq!(
            cycle_link(&links, Some(&LinkRef::Edge("edge".into()))),
            links[0],
            "an inter-canvas link restarts"
        );
    }
}
