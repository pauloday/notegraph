//! Linked canvases on the map: the canvases laid out in their grid
//! (see [`notegraph_core::multicanvas`]), their backgrounds, the borders
//! and names between them, the canvas overview, and where a note, group
//! or canvas dragged across them lands.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use notegraph_core::grid::{self, Cell};
use notegraph_core::jsoncanvas::{COLUMN_GAP, ROW_GAP};
use notegraph_core::log::display_path;
use notegraph_core::multicanvas::{self, Arrangement, Drop, LinkEdge};
use notegraph_core::settings::Wallpaper;
use notegraph_core::{Document, NodeId, Theme};

use super::*;
use crate::backdrop::Backdrop;
use crate::canvas::{Canvas, Rgb};
use crate::editor::Face;
use crate::view::{draw_chars, Fonts, Metrics, Rect, Scene};

/// A canvas file linked to the one open, loaded to be shown beside it.
#[derive(Debug, Clone)]
pub struct LoadedCanvas {
    /// The link's id.
    pub id: NodeId,
    /// The canvas file's path as the link gives it, relative to the
    /// current file's.
    pub file: String,
    /// Its full path, which names it in inter-canvas links.
    pub path: String,
    /// Its background: its own `settings_bg`, else the default.
    pub wallpaper: Wallpaper,
    pub canvas: notegraph_core::jsoncanvas::Canvas,
}

/// A canvas on the map, the open file's (id `""`) or a linked canvas's,
/// and where it is on screen.
#[derive(Debug, Clone)]
pub struct ShownCanvas<'a> {
    /// The link's id; `""` for the open file.
    pub id: NodeId,
    /// Its file's name, as listed.
    pub file: &'a str,
    /// Its file's full path, which names it in inter-canvas links.
    pub path: &'a str,
    pub document: &'a Document,
    pub wallpaper: Wallpaper,
    /// Where its notes' column 0 and row 0 are on screen.
    pub content: (f32, f32),
    /// Its notes and groups and the free margin round them, on screen.
    pub core: Rect,
}

impl ShownCanvas<'_> {
    /// Whether it is the open file's.
    pub fn is_current(&self) -> bool {
        self.id.as_str().is_empty()
    }
}

/// A border between two canvases on screen, cut to the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownBorder {
    /// Whether it runs down rather than across.
    pub vertical: bool,
    /// Its x (running down) or y.
    pub at: f32,
    /// Where it starts and ends along its length.
    pub from: f32,
    pub to: f32,
    /// The canvases left of and right of it (above and below), as
    /// indices into [`CanvasMap::canvases`].
    pub sides: (usize, usize),
}

/// Every canvas laid out on screen, in the grid of canvases (see
/// [`multicanvas::Arrangement`]).
#[derive(Debug, Clone)]
pub struct CanvasMap<'a> {
    /// The canvases, bottom first.
    pub canvases: Vec<ShownCanvas<'a>>,
    arrangement: Arrangement,
    /// Where the arrangement's (0, 0) is on screen, and its scale.
    zero: (f32, f32),
    scale: f32,
}

impl CanvasMap<'_> {
    fn x(&self, units: i64) -> f32 {
        (self.zero.0 + units as f32 * self.scale).round()
    }

    fn y(&self, units: i64) -> f32 {
        (self.zero.1 + units as f32 * self.scale).round()
    }

    /// The canvas whose part of the plane holds screen point (`x`, `y`),
    /// as an index into [`Self::canvases`].
    pub fn owner_at(&self, x: f32, y: f32) -> usize {
        let to_units = |v: f32, zero: f32| f64::from((v - zero) / self.scale);
        let (ux, uy) = (to_units(x, self.zero.0), to_units(y, self.zero.1));
        self.arrangement.owner_at(ux, uy)
    }

    /// Each slot of the grid of canvases on screen, the outer ones
    /// reaching the window's edges, with the canvas it belongs to.
    fn slots(&self, window: &Rect) -> Vec<(Rect, usize)> {
        let a = &self.arrangement;
        let span = |edges: &[i64], i: usize, to: &dyn Fn(i64) -> f32, lo: f32, hi: f32| {
            let start = if i == 0 {
                lo.min(to(edges[0]))
            } else {
                to(edges[i])
            };
            let last = i + 2 == edges.len();
            let end = if last {
                hi.max(to(edges[i + 1]))
            } else {
                to(edges[i + 1])
            };
            (start, end)
        };
        let mut out = Vec::new();
        for (row, owners) in a.owners.iter().enumerate() {
            let (top, bottom) = span(&a.ys, row, &|u| self.y(u), window.y, window.bottom());
            for (col, owner) in owners.iter().enumerate() {
                let (left, right) = span(&a.xs, col, &|u| self.x(u), window.x, window.right());
                let rect = Rect {
                    x: left,
                    y: top,
                    w: right - left,
                    h: bottom - top,
                };
                let seen = rect.intersect(window);
                if seen.w > 0.0 && seen.h > 0.0 {
                    out.push((seen, *owner));
                }
            }
        }
        out
    }

    /// The borders between canvases in sight, cut to `window`.
    pub fn borders(&self, window: &Rect) -> Vec<ShownBorder> {
        self.arrangement
            .borders()
            .into_iter()
            .filter_map(|b| {
                let along = |u: i64| if b.vertical { self.y(u) } else { self.x(u) };
                let (at, lo, hi) = match b.vertical {
                    true => (self.x(b.at), window.y, window.bottom()),
                    false => (self.y(b.at), window.x, window.right()),
                };
                let from = b.from.map_or(lo, along).max(lo);
                let to = b.to.map_or(hi, along).min(hi);
                let across = match b.vertical {
                    true => (window.x..window.right()).contains(&at),
                    false => (window.y..window.bottom()).contains(&at),
                };
                (across && to > from).then_some(ShownBorder {
                    vertical: b.vertical,
                    at,
                    from,
                    to,
                    sides: b.sides,
                })
            })
            .collect()
    }
}

/// A link between notes of two canvases, as the map draws it.
#[derive(Debug, Clone)]
struct CrossLink {
    /// The edge's id in the files' `link_edges`.
    id: String,
    points: [(f32, f32); 4],
    label: String,
    /// Whether it touches the open file's main note.
    primary: bool,
    /// Its ends: each a canvas (an index into [`CanvasMap::canvases`])
    /// and a note.
    ends: [(usize, NodeId); 2],
}

/// What is dragged from one place on the map to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dragged<'a> {
    Note(&'a NodeId),
    Group(&'a NodeId),
}

/// `scene` showing linked canvas `document` instead, with its own
/// background and file name, and none of the open file's selection,
/// pins, previews or linked canvases.
pub(super) fn canvas_scene<'a>(
    scene: &Scene<'a>,
    document: &'a Document,
    wallpaper: Wallpaper,
    file: &'a str,
) -> Scene<'a> {
    if std::ptr::eq(document, scene.document) {
        return scene.clone();
    }
    Scene {
        document,
        wallpaper,
        current_file: file,
        canvases: &[],
        canvas_slots: &[],
        completion: None,
        link_edges: &[],
        recolor: None,
        group_background: None,
        highlight: None,
        label_edit: None,
        ..scene.clone()
    }
}

/// How thick each canvas's side of a border between canvases is: one
/// border width, so a border is two.
pub(super) fn canvas_border(m: &Metrics) -> f32 {
    border_width(m).round().max(1.0)
}

/// The color of the frame round `shown`'s name: `info` for the open
/// file, `border` for the others.
pub(super) fn canvas_color(theme: &Theme, shown: &ShownCanvas) -> Rgb {
    match shown.is_current() {
        true => theme.info.0,
        false => theme.border.0,
    }
}

impl GraphView {
    /// Every canvas laid out on screen: the open file and the canvases
    /// linked to it in their slots of the grid of canvases, each taking
    /// its notes and groups and [`multicanvas::MARGIN`] free grid spaces
    /// round them, its slot's edges on the snap grid's lines.
    pub fn canvas_map<'a>(&self, scene: &Scene<'a>) -> CanvasMap<'a> {
        let ids: Vec<&str> = scene.canvases.iter().map(|c| c.id.as_str()).collect();
        let slots = multicanvas::slots(scene.canvas_slots, &ids);
        let scale = unit(scene.metrics) * self.zoom;
        let (cp, rp) = (
            node_units(scene) + COLUMN_GAP,
            overview_slot(scene) + ROW_GAP,
        );
        let margin = multicanvas::MARGIN;
        let entries: Vec<_> = slots
            .iter()
            .filter_map(|slot| {
                if slot.canvas.is_empty() {
                    let here = (NodeId::from(""), scene.current_file, scene.current_path);
                    return Some((here, scene.document, scene.wallpaper));
                }
                let loaded = scene
                    .canvases
                    .iter()
                    .find(|c| c.id.as_str() == slot.canvas)?;
                let names = (loaded.id.clone(), &loaded.file[..], &loaded.path[..]);
                Some((names, &loaded.canvas.document, loaded.wallpaper))
            })
            .collect();
        let sizes: Vec<(i64, i64)> = entries
            .iter()
            .map(|((_, file, _), document, wallpaper)| {
                let sub = canvas_scene(scene, document, *wallpaper, file);
                // Alone, a canvas's height matters to nothing: no layout.
                let rows = match slots.len() {
                    1 => 1,
                    _ => self.content_rows(&sub, rp),
                };
                let cols = self.content_columns(&sub, cp);
                ((cols + 2 * margin) * cp, (rows + 2 * margin) * rp)
            })
            .collect();
        let cells: Vec<Cell> = slots.iter().map(|s| s.cell).collect();
        let arrangement = multicanvas::arrange(&cells, &sizes);
        // A canvas's notes start a margin and half a gap into its slot, so
        // the slot's edges are snap grid lines.
        let offset = |i: usize| {
            let (x, y) = arrangement.origin(i);
            (
                x + margin * cp + COLUMN_GAP / 2,
                y + margin * rp + ROW_GAP / 2,
            )
        };
        let current = entries
            .iter()
            .position(|e| e.0 .0.as_str().is_empty())
            .unwrap_or(0);
        let (cx, cy) = offset(current);
        let zero = (
            self.origin.0 - cx as f32 * scale,
            self.origin.1 - cy as f32 * scale,
        );
        let canvases = entries
            .into_iter()
            .enumerate()
            .map(|(i, ((id, file, path), document, wallpaper))| {
                let (ox, oy) = offset(i);
                let (sx, sy) = arrangement.origin(i);
                let (w, h) = sizes[i];
                ShownCanvas {
                    id,
                    file,
                    path,
                    document,
                    wallpaper,
                    content: (
                        (zero.0 + ox as f32 * scale).round(),
                        (zero.1 + oy as f32 * scale).round(),
                    ),
                    core: Rect {
                        x: zero.0 + sx as f32 * scale,
                        y: zero.1 + sy as f32 * scale,
                        w: w as f32 * scale,
                        h: h as f32 * scale,
                    },
                }
            })
            .collect();
        CanvasMap {
            canvases,
            arrangement,
            zero,
            scale,
        }
    }

    /// How many snap grid rows, `pitch` canvas units apart, `scene`'s
    /// notes and groups take at this zoom: in the overviews their rows;
    /// at full size, as many as their height fills.
    pub(super) fn content_rows(&self, scene: &Scene, pitch: i64) -> i64 {
        if self.reflowed() {
            // Rows holding notes resized by hand are taller than the rest.
            let last = multicanvas::rows(scene.document) - 1;
            let end = self.grid(scene).rows.end(last) + ROW_GAP;
            return ((end + pitch - 1) / pitch).max(1);
        }
        let view = GraphView {
            origin: (0.0, 0.0),
            scroll: HashMap::new(),
            selected: self.selected.clone(),
            ..*self
        };
        let (nodes, groups) = view.layout(scene);
        let margin = grid::GROUP_MARGIN.1 as f32;
        let scale = unit(scene.metrics) * self.zoom;
        let bottoms = nodes.iter().map(|n| n.rect.bottom() / scale);
        let groups = groups.iter().map(|(_, r)| r.bottom() / scale - margin);
        let bottom = bottoms.chain(groups).fold(0.0f32, f32::max);
        (((bottom + ROW_GAP as f32) / pitch as f32).ceil() as i64).max(1)
    }

    /// How many snap grid columns, `pitch` canvas units apart, `scene`'s
    /// notes and groups take: their columns, those holding notes resized
    /// wider than the rest counting for as many as they fill.
    pub(super) fn content_columns(&self, scene: &Scene, pitch: i64) -> i64 {
        let last = multicanvas::columns(scene.document) - 1;
        let end = self.grid(scene).columns.end(last) + COLUMN_GAP;
        ((end + pitch - 1) / pitch).max(1)
    }

    /// The view and scene that show `shown`'s canvas the way the open
    /// file is shown: panned to its notes, without the open file's
    /// selection, pins or previews.
    pub(super) fn canvas_view<'a>(
        &self,
        scene: &Scene<'a>,
        shown: &ShownCanvas<'a>,
    ) -> (GraphView, Scene<'a>) {
        if shown.is_current() {
            return (self.clone(), scene.clone());
        }
        // Notes keep their ids across files: one map of how far each is
        // scrolled serves every canvas.
        let view = GraphView {
            origin: shown.content,
            scroll: self.scroll.clone(),
            selected: Selection::default(),
            ..*self
        };
        let sub = canvas_scene(scene, shown.document, shown.wallpaper, shown.file);
        (view, sub)
    }

    /// The linked canvases' notes on screen, as they are drawn.
    pub(super) fn neighbour_nodes(&self, scene: &Scene) -> Vec<Node> {
        let map = self.canvas_map(scene);
        let mut nodes = Vec::new();
        for shown in map.canvases.iter().filter(|s| !s.is_current()) {
            let (view, sub) = self.canvas_view(scene, shown);
            nodes.extend(view.nodes(&sub));
        }
        nodes
    }

    /// The canvas whose part of the map holds (`x`, `y`): its link's id,
    /// `""` for the open file.
    pub fn canvas_at(&self, scene: &Scene, x: f32, y: f32) -> NodeId {
        let map = self.canvas_map(scene);
        map.canvases[map.owner_at(x, y)].id.clone()
    }

    /// A linked canvas's note at (`x`, `y`), in an overview: its canvas's
    /// id and its own.
    pub fn neighbour_note_at(&self, scene: &Scene, x: f32, y: f32) -> Option<(NodeId, NodeId)> {
        if !self.reflowed() {
            return None;
        }
        let map = self.canvas_map(scene);
        let shown = &map.canvases[map.owner_at(x, y)];
        if shown.is_current() {
            return None;
        }
        let (view, sub) = self.canvas_view(scene, shown);
        Some((shown.id.clone(), view.note_at(&sub, x, y)?))
    }

    /// A linked canvas's group at (`x`, `y`), in the canvas overview:
    /// its canvas's id and its own.
    pub fn neighbour_group_at(&self, scene: &Scene, x: f32, y: f32) -> Option<(NodeId, NodeId)> {
        if self.stage() != Stage::CanvasOverview {
            return None;
        }
        let map = self.canvas_map(scene);
        let shown = &map.canvases[map.owner_at(x, y)];
        if shown.is_current() {
            return None;
        }
        let (view, sub) = self.canvas_view(scene, shown);
        Some((shown.id.clone(), view.group_at(&sub, x, y)?))
    }

    /// Where `item` of canvas `canvas` (`""` for the open file), dragged
    /// `offset` on screen, would land, in an overview: the canvas whose
    /// part of the map its top left corner is in, and its top left cell
    /// in that canvas's grid.
    pub fn drop_target(
        &self,
        scene: &Scene,
        canvas: &NodeId,
        item: Dragged,
        offset: (f32, f32),
    ) -> Option<(NodeId, Cell)> {
        if !self.reflowed() {
            return None;
        }
        let map = self.canvas_map(scene);
        let from = map.canvases.iter().find(|s| s.id == *canvas)?;
        let (view, sub) = self.canvas_view(scene, from);
        let (nodes, groups) = view.layout(&sub);
        let rect = match item {
            Dragged::Note(page) => nodes.into_iter().find(|n| n.page == *page)?.rect,
            Dragged::Group(group) => groups.into_iter().find(|(g, _)| g == group)?.1,
        };
        let (x, y) = (rect.x + offset.0, rect.y + offset.1);
        // Just inside the corner, which a group's box puts on a border.
        let to = &map.canvases[map.owner_at(x + 1.0, y + 1.0)];
        let (view, sub) = self.canvas_view(scene, to);
        Some((to.id.clone(), view.cell_at(&sub, x, y)))
    }

    /// Where canvas `moving` dragged to screen point (`x`, `y`) in the
    /// canvas overview would go: the canvas under the point, and whether
    /// it swaps with it (over its middle) or goes beside or above/below
    /// it (over its left or right third, or its top or bottom third, or
    /// past them) — across a vertical border it moves to the next column,
    /// across a horizontal one to the next row.
    pub fn canvas_drop(
        &self,
        scene: &Scene,
        moving: &NodeId,
        x: f32,
        y: f32,
    ) -> Option<(NodeId, Drop)> {
        let map = self.canvas_map(scene);
        let target = &map.canvases[map.owner_at(x, y)];
        if target.id == *moving {
            return None;
        }
        let core = target.core;
        let drop = if x < core.x + core.w / 3.0 {
            Drop::Left
        } else if x > core.x + core.w * 2.0 / 3.0 {
            Drop::Right
        } else if y < core.y + core.h / 3.0 {
            Drop::Above
        } else if y > core.y + core.h * 2.0 / 3.0 {
            Drop::Below
        } else {
            Drop::Swap
        };
        Some((target.id.clone(), drop))
    }

    /// Fills each linked canvas's part of the map whose background is not
    /// the open file's with its own, from tiles kept in `kept` between
    /// frames.
    pub(super) fn draw_canvas_backdrops(
        &self,
        canvas: &mut Canvas,
        scene: &Scene,
        map: &CanvasMap,
        kept: Option<&RefCell<MapBackdrop>>,
    ) {
        let (width, height) = canvas.size();
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: width as f32,
            h: height as f32,
        };
        let mut kept = kept.map(RefCell::borrow_mut);
        let mut spare = kept
            .as_deref_mut()
            .map(|k| std::mem::take(&mut k.canvases))
            .unwrap_or_default();
        let mut used: Vec<Backdrop<BackdropKey>> = Vec::new();
        for (rect, owner) in map.slots(&window) {
            let shown = &map.canvases[owner];
            if shown.is_current() || shown.wallpaper == scene.wallpaper {
                continue;
            }
            let area = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            if let Wallpaper::Solid(fill) = shown.wallpaper {
                canvas.fill_rect(area.0, area.1, area.2, area.3, fill.color(scene.theme).0);
                continue;
            }
            let key = self.backdrop_key(scene, shown.wallpaper);
            let same = |b: &Backdrop<BackdropKey>| b.key() == Some(&key);
            let at = match used.iter().position(same) {
                Some(at) => at,
                None => {
                    let reused = spare.iter().position(same).map(|at| spare.swap_remove(at));
                    used.push(reused.unwrap_or_default());
                    used.len() - 1
                }
            };
            // Tiles are drawn whole: the clip keeps them to the slot.
            canvas.set_clip(area.0, area.1, area.2, area.3);
            self.draw_wallpaper(canvas, scene, shown.wallpaper, &mut used[at], area);
            canvas.reset_clip();
        }
        if let Some(kept) = kept.as_deref_mut() {
            kept.canvases = used;
        }
    }

    /// The borders between canvases with the same background (where the
    /// backgrounds differ, they part the canvases already): a band one
    /// border width thick each side of the line, inverting what is under
    /// it, so it shows on any background. Where two borders meet, their
    /// bands are trimmed so no pixel is inverted twice.
    pub(super) fn draw_canvas_borders(&self, canvas: &mut Canvas, scene: &Scene, map: &CanvasMap) {
        let t = canvas_border(scene.metrics);
        let (width, height) = canvas.size();
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: width as f32,
            h: height as f32,
        };
        let same = |b: &ShownBorder| {
            map.canvases[b.sides.0].wallpaper == map.canvases[b.sides.1].wallpaper
        };
        let band = |b: &ShownBorder| match b.vertical {
            true => Rect {
                x: b.at - t,
                y: b.from,
                w: 2.0 * t,
                h: b.to - b.from,
            },
            false => Rect {
                x: b.from,
                y: b.at - t,
                w: b.to - b.from,
                h: 2.0 * t,
            },
        };
        let borders: Vec<ShownBorder> = map.borders(&window).into_iter().filter(same).collect();
        let across: Vec<Rect> = borders.iter().filter(|b| !b.vertical).map(band).collect();
        let mut bands = across.clone();
        for b in borders.iter().filter(|b| b.vertical) {
            let mut r = band(b);
            // A border running down stops where it meets one across.
            for h in &across {
                let meet = r.intersect(h);
                if meet.w <= 0.0 || meet.h <= 0.0 {
                    continue;
                }
                if h.y <= r.y {
                    let bottom = r.bottom();
                    r.y = h.bottom();
                    r.h = bottom - r.y;
                } else {
                    r.h = h.y - r.y;
                }
            }
            if r.h > 0.0 {
                bands.push(r);
            }
        }
        for r in bands {
            canvas.invert_rect(r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        }
    }

    /// Each canvas's file name, once, at full size, in a box against one
    /// of its borders, inside it: the longest border in sight first, two
    /// canvases named at the same border opposite each other, slid along
    /// it to the first place clear of every note and name. Each is the
    /// canvas (an index into [`CanvasMap::canvases`]), its box and name.
    pub(crate) fn canvas_labels(
        &self,
        scene: &Scene,
        map: &CanvasMap,
    ) -> Vec<(usize, Rect, String)> {
        let m = scene.metrics;
        let mut borders = map.borders(&scene.window());
        if borders.is_empty() {
            return Vec::new();
        }
        borders.sort_by(|a, b| (b.to - b.from).total_cmp(&(a.to - a.from)));
        let mut notes: Vec<Rect> = Vec::new();
        for shown in &map.canvases {
            let (view, sub) = self.canvas_view(scene, shown);
            notes.extend(view.nodes(&sub).into_iter().map(|n| n.rect));
        }
        let grid = m.info_grid();
        let pad = m.px(MAP_LABEL_PAD);
        let t = canvas_border(m);
        let paths: Vec<&str> = map.canvases.iter().map(|s| s.file).collect();
        let size = |name: &str| {
            (
                name.chars().count() as f32 * grid.advance() + 2.0 * pad,
                grid.line_height() + 2.0 * pad,
            )
        };
        let mut named = vec![false; map.canvases.len()];
        let mut labels = Vec::new();
        for b in borders {
            let sides = [b.sides.0, b.sides.1];
            // Only the canvases not named at another border yet.
            let wanted = sides.map(|i| !named[i]);
            if !wanted.contains(&true) {
                continue;
            }
            let names = sides.map(|i| display_path(map.canvases[i].file, &paths));
            let sizes = [size(&names[0]), size(&names[1])];
            // The two boxes with their near edges `along` the border.
            let boxes = |along: f32| -> [Rect; 2] {
                if b.vertical {
                    let h = sizes[0].1;
                    [
                        Rect {
                            x: b.at - t - sizes[0].0,
                            y: along,
                            w: sizes[0].0,
                            h,
                        },
                        Rect {
                            x: b.at + t,
                            y: along,
                            w: sizes[1].0,
                            h,
                        },
                    ]
                } else {
                    let w = sizes[0].0.max(sizes[1].0);
                    [
                        Rect {
                            x: along,
                            y: b.at - t - sizes[0].1,
                            w,
                            h: sizes[0].1,
                        },
                        Rect {
                            x: along,
                            y: b.at + t,
                            w,
                            h: sizes[1].1,
                        },
                    ]
                }
            };
            let length = if b.vertical {
                sizes[0].1
            } else {
                sizes[0].0.max(sizes[1].0)
            };
            let middle = (b.from + b.to - length) / 2.0;
            let step = length + pad;
            let clear = |along: f32| {
                let on = |r: &Rect| {
                    notes
                        .iter()
                        .any(|n| n.intersect(r).w > 0.0 && n.intersect(r).h > 0.0)
                };
                along >= b.from
                    && along + length <= b.to
                    && boxes(along).iter().zip(wanted).all(|(r, w)| !w || !on(r))
            };
            let tries = (0..64)
                .map(|k| middle + step * if k % 2 == 0 { k / 2 } else { -(k / 2) - 1 } as f32);
            let along = tries.into_iter().find(|&a| clear(a)).unwrap_or(middle);
            for (i, r) in boxes(along).into_iter().enumerate() {
                if !wanted[i] {
                    continue;
                }
                named[sides[i]] = true;
                let r = Rect {
                    x: r.x.round(),
                    y: r.y.round(),
                    ..r
                };
                // Later names keep clear of it too.
                notes.push(r);
                labels.push((sides[i], r, names[i].clone()));
            }
        }
        labels
    }

    /// Draws [`Self::canvas_labels`]: framed in each canvas's color.
    pub(super) fn draw_canvas_labels(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        map: &CanvasMap,
    ) {
        let (m, theme) = (scene.metrics, scene.theme);
        let labels = self.canvas_labels(scene, map);
        fonts.zoom(1.0);
        let grid = m.info_grid();
        let pad = m.px(MAP_LABEL_PAD);
        let bw = frame_width(m).max(1.0);
        for (i, r, name) in labels {
            r.fill(canvas, canvas_color(theme, &map.canvases[i]));
            let inner = Rect {
                x: r.x + bw,
                y: r.y + bw,
                w: r.w - 2.0 * bw,
                h: r.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let face = fonts.face(Face::Info);
            draw_chars(
                canvas,
                face,
                &grid,
                &name,
                r.x + pad,
                r.y + pad,
                theme.text.0,
            );
        }
    }

    /// The canvas overview: every canvas (backgrounds and borders already
    /// drawn), its notes and groups solid boxes of their colors with no
    /// text, the groups' names over their upper left corners, smaller as
    /// the map zooms out. A group dragged takes its notes with it.
    pub(super) fn draw_canvas_overview(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        map: &CanvasMap,
        editing: &Editing,
    ) {
        let theme = scene.theme;
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: scene.width,
            h: scene.height,
        };
        let shown = |r: &Rect| {
            let seen = r.intersect(&window);
            seen.w > 0.0 && seen.h > 0.0
        };
        // What is being dragged, drawn last, over the rest.
        let mut lifted: Vec<(Rect, Rgb)> = Vec::new();
        let mut labels: Vec<(Rect, Rgb, String)> = Vec::new();
        let s = self.group_label_scale(scene);
        let small = scene.metrics.scaled(s);
        let grid = small.info_grid();
        let pad = small.px(MAP_LABEL_PAD);
        for item in &map.canvases {
            let (view, sub) = self.canvas_view(scene, item);
            let (nodes, groups) = view.layout(&sub);
            let mine = editing.canvas.map_or(item.is_current(), |c| *c == item.id);
            let dragged = editing.moving_group.filter(|_| mine);
            let cells = grid::cells(sub.document);
            let carried = |page: &NodeId| {
                let group = dragged.and_then(|(g, _)| sub.document.group(g));
                group.is_some_and(|g| cells.get(page).is_some_and(|c| g.contains(*c)))
            };
            for (id, rect) in &groups {
                let group = sub.document.group(id);
                let color = group
                    .and_then(|g| sub.group_color(g))
                    .and_then(|c| theme.canvas_color(c))
                    .map_or(theme.border.0, |c| c.0);
                let moved = dragged.filter(|(g, _)| *g == id).map(|(_, (dx, dy))| Rect {
                    x: rect.x + dx,
                    y: rect.y + dy,
                    ..*rect
                });
                let at = moved.unwrap_or(*rect);
                match moved {
                    Some(r) => lifted.push((r, color)),
                    None if shown(rect) => rect.fill(canvas, color),
                    None => {}
                }
                let label = group.and_then(|g| g.label.as_deref()).map(str::trim);
                if let Some(label) = label.filter(|l| !l.is_empty()) {
                    let text = one_line(label);
                    let w = text.chars().count() as f32 * grid.advance() + 2.0 * pad;
                    let h = grid.line_height() + 2.0 * pad;
                    let r = Rect {
                        x: at.x.round(),
                        y: (at.y - h).round(),
                        w,
                        h,
                    };
                    labels.push((r, color, text));
                }
            }
            // A note the color of its group's block is drawn dim on it.
            let grounds = block_grounds(&sub);
            for node in &nodes {
                let color = sub
                    .document
                    .page(&node.page)
                    .and_then(|p| sub.page_color(p))
                    .and_then(|c| theme.canvas_color(c))
                    .map_or(theme.border.0, |c| c.0);
                let color = match grounds.get(&node.page) {
                    Some(ground) if *ground == color => theme.dim.0,
                    _ => color,
                };
                let offset = match (dragged, editing.moving) {
                    (Some((_, offset)), _) if carried(&node.page) => Some(offset),
                    (_, Some(offset)) if mine && editing.note == Some(&node.page) => Some(offset),
                    _ => None,
                };
                match offset {
                    Some((dx, dy)) => {
                        let moved = Rect {
                            x: node.rect.x + dx,
                            y: node.rect.y + dy,
                            ..node.rect
                        };
                        lifted.push((moved, color));
                    }
                    None if shown(&node.rect) => node.rect.fill(canvas, color),
                    None => {}
                }
            }
        }
        for (rect, color) in lifted {
            rect.fill(canvas, color);
        }
        fonts.zoom(s);
        let bw = frame_width(scene.metrics).max(1.0);
        for (r, color, text) in labels {
            if !shown(&r) {
                continue;
            }
            r.fill(canvas, color);
            let inner = Rect {
                x: r.x + bw,
                y: r.y + bw,
                w: r.w - 2.0 * bw,
                h: r.h - 2.0 * bw,
            };
            inner.fill(canvas, theme.background.0);
            let face = fonts.face(Face::Info);
            draw_chars(
                canvas,
                face,
                &grid,
                &text,
                r.x + pad,
                r.y + pad,
                theme.text.0,
            );
        }
    }

    /// How big the canvas overview draws groups' names, against their
    /// usual size: full size at the canvas overview zoom, shrinking with
    /// the map to half that, in steps of half a pixel.
    pub(super) fn group_label_scale(&self, scene: &Scene) -> f32 {
        let t = (self.zoom / CANVAS_OVERVIEW_ZOOM).clamp(0.5, 1.0);
        let px = scene.metrics.font_px();
        ((px * t * 2.0).round() / 2.0).max(0.5) / px
    }

    /// The links between notes of two canvases on the map (every file's
    /// `link_edges`, each once), as curves on screen, with the notes of
    /// every canvas they were laid out among.
    fn cross_links(&self, scene: &Scene, map: &CanvasMap) -> (Vec<CrossLink>, Vec<Node>) {
        let mut seen = HashSet::new();
        let lists = std::iter::once(scene.link_edges)
            .chain(scene.canvases.iter().map(|c| &c.canvas.link_edges[..]));
        let edges: Vec<&LinkEdge> = lists
            .flatten()
            .filter(|e| seen.insert(e.id.as_str()))
            .collect();
        if edges.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let index = |file: &str| map.canvases.iter().position(|c| c.path == file);
        let tm = self.text_metrics(scene);
        let reach = tm.px(EDGE_REACH);
        let primary = scene.primary().map(|p| p.id());
        let mut nodes: Vec<Option<Vec<Node>>> = vec![None; map.canvases.len()];
        let mut links = Vec::new();
        for edge in edges {
            let (Some(a), Some(b)) = (index(&edge.from.file), index(&edge.to.file)) else {
                continue;
            };
            if a == b {
                continue;
            }
            for i in [a, b] {
                if nodes[i].is_none() {
                    let (view, sub) = self.canvas_view(scene, &map.canvases[i]);
                    nodes[i] = Some(view.nodes(&sub));
                }
            }
            let find = |i: usize, note: &NodeId| {
                nodes[i]
                    .as_ref()
                    .and_then(|n| n.iter().find(|n| n.page == *note))
            };
            let (Some(na), Some(nb)) = (find(a, &edge.from.note), find(b, &edge.to.note)) else {
                continue;
            };
            let ya = row_middle(na, edge.from.line, &tm);
            let yb = row_middle(nb, edge.to.line, &tm);
            let main =
                |i: usize, note: &NodeId| map.canvases[i].is_current() && primary == Some(note);
            links.push(CrossLink {
                id: edge.id.clone(),
                points: curve(na, ya, nb, yb, None, reach),
                label: edge.label.trim().to_owned(),
                primary: main(a, &edge.from.note) || main(b, &edge.to.note),
                ends: [(a, edge.from.note.clone()), (b, edge.to.note.clone())],
            });
        }
        (links, nodes.into_iter().flatten().flatten().collect())
    }

    /// Draws the links between notes of two canvases as the links within
    /// one are, over the canvases: `info` touching the main note, else
    /// `dim`, dashed in `selection` touching the selected note, with their
    /// labels kept in sight (none in the group overview).
    pub(super) fn draw_canvas_links(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        scene: &Scene,
        map: &CanvasMap,
        editing: &Editing,
    ) {
        let (links, nodes) = self.cross_links(scene, map);
        if links.is_empty() {
            return;
        }
        let (m, theme) = (scene.metrics, scene.theme);
        let window = scene.window();
        let dash = m.px(DASH).max(1.0);
        let selected = |l: &CrossLink| {
            let Some(note) = editing.note else {
                return false;
            };
            l.ends.iter().any(|(i, page)| {
                let shown = &map.canvases[*i];
                page == note
                    && editing
                        .canvas
                        .map_or(shown.is_current(), |c| *c == shown.id)
            })
        };
        let stroke = |l: &CrossLink| Stroke {
            color: if l.primary { theme.info.0 } else { theme.dim.0 },
            dashes: selected(l).then_some((theme.selection.0, dash)),
        };
        for link in &links {
            draw_curve(canvas, &link.points, frame_width(m), stroke(link), &window);
        }
        if self.stage() == Stage::GroupOverview {
            return;
        }
        let tm = self.text_metrics(scene);
        fonts.zoom(self.text_scale(scene));
        let labelled: Vec<&CrossLink> = links.iter().filter(|l| !l.label.is_empty()).collect();
        let items: Vec<_> = labelled
            .iter()
            .map(|l| (&l.points, l.label.as_str()))
            .collect();
        let labels = place_labels(&items, &nodes, &tm, &window, &[]);
        let bw = frame_width(m);
        let grid = tm.info_grid();
        let pad = tm.px(MAP_LABEL_PAD);
        for (link, label) in labelled.into_iter().zip(labels) {
            let r = label.rect;
            let seen = r.intersect(&window);
            if seen.w <= 0.0 || seen.h <= 0.0 {
                continue;
            }
            let Stroke { color, dashes } = stroke(link);
            // A label no place was clear for is drawn dimmed.
            let color = if label.dimmed { theme.dim.0 } else { color };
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
            let text_color = if label.dimmed {
                theme.dim.0
            } else {
                theme.text.0
            };
            for (i, row) in label.rows.iter().enumerate() {
                let text: String = link.label.chars().skip(row.start).take(row.len()).collect();
                let top = r.y + pad + i as f32 * grid.line_height();
                let face = fonts.face(Face::Info);
                draw_chars(canvas, face, &grid, &text, r.x + pad, top, text_color);
            }
        }
    }

    /// The label box of an inter-canvas link at (`x`, `y`), if any: the
    /// edge and the column of its text there. `editing`'s label is found
    /// even while empty, as in [`super::GraphView::hit`].
    /// The label boxes of the inter-canvas links as drawn, each with its
    /// edge's id. Used by tests to click them.
    #[cfg(test)]
    pub fn cross_link_label_rects(&self, scene: &Scene) -> Vec<(String, Rect)> {
        let map = self.canvas_map(scene);
        let (links, nodes) = self.cross_links(scene, &map);
        let tm = self.text_metrics(scene);
        let labelled: Vec<&CrossLink> = links.iter().filter(|l| !l.label.is_empty()).collect();
        let items: Vec<_> = labelled
            .iter()
            .map(|l| (&l.points, l.label.as_str()))
            .collect();
        place_labels(&items, &nodes, &tm, &scene.window(), &[])
            .into_iter()
            .zip(labelled)
            .map(|(label, link)| (link.id.clone(), label.rect))
            .collect()
    }

    pub fn cross_label_at(
        &self,
        scene: &Scene,
        (x, y): (f32, f32),
        editing: Option<&LinkRef>,
    ) -> Option<(LinkRef, usize)> {
        if self.reflowed() || self.stage() == Stage::GroupOverview || scene.canvases.is_empty() {
            return None;
        }
        let map = self.canvas_map(scene);
        let (links, nodes) = self.cross_links(scene, &map);
        let tm = self.text_metrics(scene);
        let labelled: Vec<&CrossLink> = links
            .iter()
            .filter(|l| !l.label.is_empty() || editing == Some(&LinkRef::Edge(l.id.clone())))
            .collect();
        let items: Vec<_> = labelled
            .iter()
            .map(|l| (&l.points, l.label.as_str()))
            .collect();
        let labels = place_labels(&items, &nodes, &tm, &scene.window(), &[]);
        for (link, label) in labelled.into_iter().zip(labels) {
            if label.rect.contains(x, y) {
                let col = label.column_at(x, y, &tm);
                return Some((
                    LinkRef::Edge(link.id.clone()),
                    col.min(link.label.chars().count()),
                ));
            }
        }
        None
    }

    /// What a click at (`x`, `y`) lands on: this file's labels and notes
    /// as [`Self::hit`] finds them, else an inter-canvas link's label,
    /// else, at full size, a linked canvas's note, with that canvas's
    /// id. `selected` is the note selected and the linked canvas it is
    /// in, if not this file.
    pub fn hit_any(
        &self,
        scene: &Scene,
        (x, y): (f32, f32),
        editing: Option<LinkRef>,
        selected: Option<(Option<&NodeId>, &NodeId)>,
    ) -> (Option<NodeId>, MapHit) {
        let mine = selected.filter(|(c, _)| c.is_none()).map(|(_, n)| n);
        // Pinned notes are over every canvas: a linked canvas's pinned
        // note is hit before this file's notes, if none of its pinned
        // ones is there.
        let pinned_here = |nodes: Vec<Node>| {
            nodes
                .into_iter()
                .any(|n| scene.pinned_at(&n.page).is_some() && n.rect.contains(x, y))
        };
        if !self.reflowed() && !scene.pins.is_empty() && !pinned_here(self.nodes(scene)) {
            let map = self.canvas_map(scene);
            for shown in map.canvases.iter().filter(|c| !c.is_current()) {
                let (view, sub) = self.canvas_view(scene, shown);
                if pinned_here(view.nodes(&sub)) {
                    let theirs = selected
                        .filter(|(c, _)| *c == Some(&shown.id))
                        .map(|(_, n)| n);
                    if let hit @ MapHit::Note(..) = view.hit(&sub, x, y, None, theirs) {
                        return (Some(shown.id.clone()), hit);
                    }
                }
            }
        }
        let hit = self.hit(scene, x, y, editing.clone(), mine);
        if hit == MapHit::Nothing && !self.reflowed() {
            if let Some((link, col)) = self.cross_label_at(scene, (x, y), editing.as_ref()) {
                return (None, MapHit::Label(link, col));
            }
        }
        if hit != MapHit::Nothing || self.reflowed() || scene.canvases.is_empty() {
            return (None, hit);
        }
        let map = self.canvas_map(scene);
        let shown = &map.canvases[map.owner_at(x, y)];
        if shown.is_current() {
            return (None, hit);
        }
        let theirs = selected
            .filter(|(c, _)| *c == Some(&shown.id))
            .map(|(_, n)| n);
        let (view, sub) = self.canvas_view(scene, shown);
        match view.hit(&sub, x, y, None, theirs) {
            hit @ MapHit::Note(..) => (Some(shown.id.clone()), hit),
            _ => (None, MapHit::Nothing),
        }
    }

    /// [`Self::follow_cursor`] for `note` of linked canvas `canvas`
    /// (`None`: this file).
    pub fn follow_cursor_in(&mut self, scene: &Scene, canvas: Option<&NodeId>, note: &NodeId) {
        let Some(canvas) = canvas else {
            return self.follow_cursor(scene, note);
        };
        let map = self.canvas_map(scene);
        let Some(shown) = map.canvases.iter().find(|c| c.id == *canvas) else {
            return;
        };
        let (mut view, sub) = self.canvas_view(scene, shown);
        let before = view.origin;
        view.follow_cursor(&sub, note);
        self.origin.0 += view.origin.0 - before.0;
        self.origin.1 += view.origin.1 - before.1;
        if let Some(scrolled) = view.scroll.get(note) {
            self.scroll.insert(note.clone(), *scrolled);
        }
    }

    /// [`Self::centre_on`] for `note` of linked canvas `canvas` (`None`:
    /// this file).
    pub fn centre_on_in(&mut self, scene: &Scene, canvas: Option<&NodeId>, note: &NodeId) {
        let Some(canvas) = canvas else {
            return self.centre_on(scene, note);
        };
        let map = self.canvas_map(scene);
        let Some(shown) = map.canvases.iter().find(|c| c.id == *canvas) else {
            return;
        };
        let (mut view, sub) = self.canvas_view(scene, shown);
        let before = view.origin;
        view.centre_on(&sub, note);
        self.origin.0 += view.origin.0 - before.0;
        self.origin.1 += view.origin.1 - before.1;
        self.keep_in_frame(scene);
    }

    /// Scrolls `note` of linked canvas `canvas` (`None`: this file) by
    /// `dy` if it is under screen point `at` and taller than it shows, as
    /// [`Self::scroll_note`]; whether it did.
    pub fn scroll_note_under(
        &mut self,
        scene: &Scene,
        canvas: Option<&NodeId>,
        note: &NodeId,
        (x, y): (f32, f32),
        dy: f32,
    ) -> bool {
        let Some(canvas) = canvas else {
            let over = self.note_at(scene, x, y).as_ref() == Some(note);
            return over && self.scroll_note(scene, note, dy);
        };
        let map = self.canvas_map(scene);
        let Some(shown) = map.canvases.iter().find(|c| c.id == *canvas) else {
            return false;
        };
        let (mut view, sub) = self.canvas_view(scene, shown);
        let over = view.note_at(&sub, x, y).as_ref() == Some(note);
        if !(over && view.scroll_note(&sub, note, dy)) {
            return false;
        }
        if let Some(scrolled) = view.scroll.get(note) {
            self.scroll.insert(note.clone(), *scrolled);
        }
        true
    }
}
