//! The canvas view (experimental): every note drawn at its place on the
//! 2D canvas, with its links as curves between them.
//!
//! Notes are placed by the core's tree layout, the same arrangement the
//! file is saved with, one canvas unit to a logical pixel at full size.
//! Zooming out shrinks the canvas but not the text: a note shows less of
//! itself instead, its whole title and the first row of each paragraph.
//! The narrowest note still fits the longest word of any title, which
//! caps the zoom. The view zooms with the wheel and pans by dragging; the
//! `#` button (or Esc) leaves it.

use std::collections::HashMap;

use notegraph_core::jsoncanvas::{layout_with, NODE_WIDTH};
use notegraph_core::{NodeId, Page};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Face, TextArea, TextLayout};
use crate::view::{
    border_width, draw_chars, draw_page, page_layout, summary_layout, truncate, Fonts, Metrics,
    Rect, Scene, LABEL_MAX_COLUMNS, LABEL_PAD, PADDING,
};

/// Space between a note's frame and its text, in logical pixels.
const NODE_PAD: f32 = 12.0;

/// The fewest text columns a note is ever narrowed to.
const MIN_NODE_COLUMNS: usize = 12;

/// Side of the square cell each stipple dot sits in, in logical pixels.
const STIPPLE_CELL: f32 = 12.0;

/// Side of a stipple dot, in logical pixels.
const STIPPLE_DOT: f32 = 1.5;

/// How far an edge leaves its note straight out, at least, in logical
/// pixels.
const EDGE_REACH: f32 = 40.0;

/// A note as the canvas view draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub page: NodeId,
    /// The note's frame on screen.
    pub rect: Rect,
    /// The text shown in it, laid out from the frame's top left corner
    /// plus the padding.
    pub text: TextLayout,
}

/// A link drawn between two notes: a curve leaving each end sideways.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The curve's control points, from one end to the other.
    pub points: [(f32, f32); 4],
    pub label: String,
    /// Whether it touches the main note.
    pub primary: bool,
}

impl Edge {
    /// The point `t` (0 to 1) along the curve.
    pub fn at(&self, t: f32) -> (f32, f32) {
        let [p0, p1, p2, p3] = self.points;
        let u = 1.0 - t;
        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        (
            a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
            a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
        )
    }
}

/// Where the canvas view is looking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphView {
    /// Screen position of the canvas origin, in physical pixels.
    pub origin: (f32, f32),
    /// Canvas scale: 1 is full size, showing whole notes.
    pub zoom: f32,
}

impl GraphView {
    /// A full-size view centred on the main note (or the first one).
    pub fn new(scene: &Scene) -> Self {
        let mut view = Self {
            origin: (0.0, 0.0),
            zoom: 1.0,
        };
        let primary = scene.primary().map(|p| p.id().clone());
        let nodes = view.nodes(scene);
        let centre = nodes
            .iter()
            .find(|n| Some(&n.page) == primary.as_ref())
            .or(nodes.first())
            .map(|n| n.rect);
        if let Some(rect) = centre {
            // The note's top stays in view when it is taller than the
            // window.
            let x = (scene.width - rect.w) / 2.0 - rect.x;
            let top = (scene.height - rect.h) / 2.0;
            let y = top.max(scene.metrics.px(PADDING)) - rect.y;
            view.origin = (x, y);
        }
        view
    }

    /// Moves the canvas by (`dx`, `dy`) physical pixels.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.origin = (self.origin.0 + dx, self.origin.1 + dy);
    }

    /// Scales the canvas by `factor` about the screen point `at`, within
    /// the zoom limits.
    pub fn zoom_at(&mut self, scene: &Scene, factor: f32, at: (f32, f32)) {
        let zoom = (self.zoom * factor).clamp(min_zoom(scene), 1.0);
        let ratio = zoom / self.zoom;
        self.origin = (
            at.0 - (at.0 - self.origin.0) * ratio,
            at.1 - (at.1 - self.origin.1) * ratio,
        );
        self.zoom = zoom;
    }

    /// Every note's frame on screen, as tall as the text it shows.
    pub fn nodes(&self, scene: &Scene) -> Vec<Node> {
        let m = scene.metrics;
        let scale = unit(m) * self.zoom;
        let pad = m.px(NODE_PAD);
        let w = (NODE_WIDTH as f32 * scale).ceil();
        let columns = text_columns(w, pad, m);
        let mut texts: HashMap<&NodeId, TextLayout> = scene
            .document
            .pages()
            .iter()
            .map(|page| (page.id(), self.content(page, columns, m)))
            .collect();
        let heights: HashMap<&NodeId, f32> = texts
            .iter()
            .map(|(id, text)| (*id, text.height + 2.0 * pad))
            .collect();
        let places = layout_with(scene.document, |page| {
            (heights[page.id()] / scale).ceil() as i64
        });
        scene
            .document
            .pages()
            .iter()
            .filter_map(|page| {
                let place = places.get(page.id())?;
                let h = heights[page.id()];
                Some(Node {
                    page: page.id().clone(),
                    rect: Rect {
                        x: (self.origin.0 + place.x as f32 * scale).round(),
                        y: (self.origin.1 + place.y as f32 * scale).round(),
                        w,
                        h,
                    },
                    text: texts.remove(page.id())?,
                })
            })
            .collect()
    }

    /// What a note shows at this zoom: all of it at full size, else a
    /// summary.
    fn content(&self, page: &Page, columns: usize, m: &Metrics) -> TextLayout {
        if self.zoom >= 1.0 {
            page_layout(page, columns, m)
        } else {
            summary_layout(page, columns, m)
        }
    }

    /// The links between `nodes`, each running from the row its paragraph
    /// is shown on (the title's, if it is not shown) at one end to the
    /// other's. An end leaves the side of its note facing the other note;
    /// notes in one column are joined on their right.
    pub fn edges(&self, scene: &Scene, nodes: &[Node]) -> Vec<Edge> {
        let m = scene.metrics;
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
                let (ca, cb) = (na.rect.x + na.rect.w / 2.0, nb.rect.x + nb.rect.w / 2.0);
                let (da, db) = if (ca - cb).abs() < 1.0 {
                    (1.0, 1.0)
                } else if cb > ca {
                    (1.0, -1.0)
                } else {
                    (-1.0, 1.0)
                };
                let side = |n: &Node, dir: f32| {
                    // The pixel just outside the frame, at its centre.
                    if dir > 0.0 {
                        n.rect.right() + 0.5
                    } else {
                        n.rect.x - 0.5
                    }
                };
                let (p0, p3) = ((side(na, da), ya), (side(nb, db), yb));
                let out = ((p3.0 - p0.0).abs() / 2.0).max(reach);
                Some(Edge {
                    points: [p0, (p0.0 + da * out, ya), (p3.0 + db * out, yb), p3],
                    label: link.label.trim().to_owned(),
                    primary: primary.is_some_and(|p| *p == a.page || *p == b.page),
                })
            })
            .collect()
    }

    /// Paints the canvas over the whole window: the stippled surface, the
    /// links, the notes over them, then the links' labels. The main note
    /// is framed in the selection color, and its links are info; others
    /// are dim.
    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, scene: &Scene) {
        let (m, theme) = (scene.metrics, scene.theme);
        canvas.clear(theme.surface.0);
        draw_stipple(canvas, scene, self.origin);
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        let nodes = self.nodes(scene);
        let edges = self.edges(scene, &nodes);
        let edge_color = |e: &Edge| if e.primary { theme.info.0 } else { theme.dim.0 };
        for edge in &edges {
            draw_curve(canvas, edge, border_width(m), edge_color(edge), &window);
        }
        let primary = scene.primary().map(|p| p.id().clone());
        let (bw, pad) = (border_width(m), m.px(NODE_PAD));
        for node in &nodes {
            let rect = node.rect;
            let visible = rect.intersect(&window);
            if visible.w <= 0.0 || visible.h <= 0.0 {
                continue;
            }
            let Some(page) = scene.document.page(&node.page) else {
                continue;
            };
            let frame = if Some(&node.page) == primary.as_ref() {
                theme.selection.0
            } else {
                theme.border.0
            };
            rect.fill(canvas, frame);
            let inner = Rect {
                x: rect.x + bw,
                y: rect.y + bw,
                w: rect.w - 2.0 * bw,
                h: rect.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let area = TextArea {
                layout: &node.text,
                x: rect.x + pad,
                origin: rect.y + pad,
                clip: inner.intersect(&window),
            };
            draw_page(canvas, fonts, scene, page, &area, false, None);
        }
        for edge in edges.iter().filter(|e| !e.label.is_empty()) {
            let r = label_rect(edge, m);
            if r.intersect(&window).w <= 0.0 || r.intersect(&window).h <= 0.0 {
                continue;
            }
            r.fill(canvas, edge_color(edge));
            let inner = Rect {
                x: r.x + bw,
                y: r.y + bw,
                w: r.w - 2.0 * bw,
                h: r.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let grid = m.info_grid();
            let text = truncate(&edge.label, LABEL_MAX_COLUMNS);
            let (x, y) = (r.x + m.px(LABEL_PAD), r.y + m.px(LABEL_PAD));
            draw_chars(
                canvas,
                fonts.face(Face::Info),
                &grid,
                &text,
                x,
                y,
                theme.text.0,
            );
        }
    }
}

/// Physical pixels to one canvas unit at full size.
fn unit(m: &Metrics) -> f32 {
    m.px(NODE_WIDTH as f32) / NODE_WIDTH as f32
}

/// The smallest zoom: every note keeps room for [`MIN_NODE_COLUMNS`] and
/// for the longest word of any title after its `# `.
pub fn min_zoom(scene: &Scene) -> f32 {
    let m = scene.metrics;
    let longest = scene
        .document
        .pages()
        .iter()
        .flat_map(|p| p.title().split_whitespace())
        .map(|word| word.chars().count() + Page::indent(0))
        .max()
        .unwrap_or(0)
        .max(MIN_NODE_COLUMNS);
    let needed = longest as f32 * m.advance() + 2.0 * m.px(NODE_PAD);
    // A hair more, so rounding never takes a column away.
    ((needed + 0.5) / (NODE_WIDTH as f32 * unit(m))).min(1.0)
}

/// Columns of text in a note frame `w` pixels wide.
fn text_columns(w: f32, pad: f32, m: &Metrics) -> usize {
    ((w - 2.0 * pad) / m.advance()).floor().max(1.0) as usize
}

/// The screen height of the middle of the first row of `line` in `node`,
/// or of its title if that line is not shown.
fn row_middle(node: &Node, line: usize, m: &Metrics) -> f32 {
    let lines = &node.text.lines;
    let shown = lines
        .get(line)
        .filter(|l| l.bottom > l.top)
        .unwrap_or(&lines[0]);
    let y = node.rect.y + m.px(NODE_PAD) + shown.top + m.line_height() / 2.0;
    // On a pixel centre; see draw_curve.
    y.floor() + 0.5
}

/// The box a link's label is drawn in, centred on the middle of its
/// curve.
pub fn label_rect(edge: &Edge, m: &Metrics) -> Rect {
    let grid = m.info_grid();
    let chars = edge.label.chars().count().min(LABEL_MAX_COLUMNS);
    let pad = m.px(LABEL_PAD);
    let (w, h) = (
        chars as f32 * grid.advance() + 2.0 * pad,
        grid.line_height() + 2.0 * pad,
    );
    let (x, y) = edge.at(0.5);
    Rect {
        x: (x - w / 2.0).round(),
        y: (y - h / 2.0).round(),
        w: w.round(),
        h: h.round(),
    }
}

/// Draws `edge` as a line `width` thick, if any of it is in `window`.
fn draw_curve(canvas: &mut Canvas, edge: &Edge, width: f32, color: Rgb, window: &Rect) {
    let xs = edge.points.map(|p| p.0);
    let ys = edge.points.map(|p| p.1);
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
    let length: f32 = edge
        .points
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
        .sum();
    let steps = ((length * 2.0).ceil() as usize).clamp(1, 20_000);
    // The pixel a point falls in, then the square around it: points on
    // pixel centres keep a straight run from jittering a pixel either way.
    let size = width as i32;
    let back = (size - 1) / 2;
    for i in 0..=steps {
        let (x, y) = edge.at(i as f32 / steps as f32);
        let (x, y) = (x.floor() as i32 - back, y.floor() as i32 - back);
        canvas.fill_rect(x, y, size, size, color);
    }
}

/// Dots of the background color scattered over the window: about every
/// other cell of a grid fixed to the canvas holds one, somewhere in it,
/// the same each time.
fn draw_stipple(canvas: &mut Canvas, scene: &Scene, origin: (f32, f32)) {
    let m = scene.metrics;
    let cell = m.px(STIPPLE_CELL).max(4.0);
    let dot = m.px(STIPPLE_DOT).max(1.0);
    let color = scene.theme.background.0;
    let first = |o: f32| (-o / cell).floor() as i64;
    let last = |o: f32, size: f32| ((size - o) / cell).ceil() as i64;
    for j in first(origin.1)..=last(origin.1, scene.height) {
        for i in first(origin.0)..=last(origin.0, scene.width) {
            let h = hash(i, j);
            if h & 1 == 0 {
                continue;
            }
            let spread = cell - dot;
            let fx = ((h >> 8) & 0xff) as f32 / 255.0 * spread;
            let fy = ((h >> 16) & 0xff) as f32 / 255.0 * spread;
            let x = (origin.0 + i as f32 * cell + fx).round() as i32;
            let y = (origin.1 + j as f32 * cell + fy).round() as i32;
            canvas.fill_rect(x, y, dot as i32, dot as i32, color);
        }
    }
}

/// A well-mixed number for grid cell (`i`, `j`).
fn hash(i: i64, j: i64) -> u64 {
    let mut z = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
