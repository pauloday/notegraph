//! Several canvas files on one map: a canvas links other canvas files,
//! the map lays them out in a grid of canvases round it, and notes and
//! groups can be dragged from one canvas into another.
//!
//! The file format additions, all optional:
//! - top-level `"canvases"`: `{"id": ..., "file": ...}` entries, the linked
//!   canvas files (paths relative to this file); `"scratch": true` marks
//!   one the scratch pad linked for its notes' links (see
//!   [`crate::scratch`]), unlinked again when none points into it;
//! - top-level `"link_edges"`: links that bridge two canvases, as
//!   `{"id", "from": {"file", "note", "line"}, "to": {...}, "label"}`,
//!   `file` being the full path of the canvas file the note is in. They
//!   live in their own array, so other programs never see them as
//!   ordinary edges: to them the bridged link simply disappeared with the
//!   moved note. Each is kept only in the file that made it, the one its
//!   `from` end is in: a file opened alone shows no link another file
//!   made to it, and once that file is linked its links show but are not
//!   copied over. (Older files kept a copy in both files, read the same;
//!   older files also named the canvas by its link id in `canvas`, read
//!   as the path.)
//!
//! - top-level `"canvasLayout"`: `{"canvas", "col", "row"}` entries, each
//!   canvas's slot in the grid of canvases (`canvas` a linked canvas's id,
//!   `""` for this file), bottom first; written once canvases are
//!   arranged by hand.
//!
//! Layout: the canvases sit in a table of slots (see [`Arrangement`]).
//! Each takes its notes and groups and [`MARGIN`] free grid spaces round
//! them; columns of slots are as wide as their widest canvas and rows as
//! tall as their tallest, and slots no canvas is in, and the outer ones
//! on for ever, belong to the nearest canvas, so borders move with the
//! notes and a note dropped on one pushes it out.

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::document::Document;
use crate::grid::{self, Cell};
use crate::id::NodeId;
use crate::jsoncanvas::Canvas;

/// Free grid spaces between a canvas's notes and its borders.
pub const MARGIN: i64 = 1;

/// A canvas file linked to this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasLink {
    pub id: NodeId,
    /// The canvas file's path, relative to this file's.
    pub file: String,
    /// Linked by the scratch pad because a scratch note links into it
    /// (`"scratch": true`), so unlinked again once none does; a canvas
    /// linked by hand is never unlinked for that.
    pub scratch: bool,
}

/// One end of an inter-canvas link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEnd {
    /// The full path of the canvas file the note is in.
    pub file: String,
    pub note: NodeId,
    /// The paragraph, counted from 1 after the title; 0 is the whole
    /// note.
    pub line: usize,
}

/// A link that bridges two canvases, kept in the `link_edges` array of
/// the file its `from` end is in, the file that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEdge {
    pub id: String,
    pub from: LinkEnd,
    pub to: LinkEnd,
    pub label: String,
}

impl CanvasLink {
    pub fn to_value(&self) -> Value {
        let mut value = json!({ "id": self.id.as_str(), "file": self.file });
        if self.scratch {
            value["scratch"] = Value::Bool(true);
        }
        value
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            id: NodeId::from(value.get("id")?.as_str()?),
            file: value.get("file")?.as_str()?.to_owned(),
            scratch: value.get("scratch").and_then(Value::as_bool) == Some(true),
        })
    }
}

impl LinkEnd {
    fn to_value(&self) -> Value {
        json!({
            "file": self.file,
            "note": self.note.as_str(),
            "line": self.line,
        })
    }

    fn from_value(value: &Value) -> Option<Self> {
        let file = value.get("file").or_else(|| value.get("canvas"))?;
        Some(Self {
            file: file.as_str()?.to_owned(),
            note: NodeId::from(value.get("note")?.as_str()?),
            line: value.get("line")?.as_u64()? as usize,
        })
    }
}

impl LinkEdge {
    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "from": self.from.to_value(),
            "to": self.to.to_value(),
            "label": self.label,
        })
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            id: value.get("id")?.as_str()?.to_owned(),
            from: LinkEnd::from_value(value.get("from")?)?,
            to: LinkEnd::from_value(value.get("to")?)?,
            label: value.get("label")?.as_str()?.to_owned(),
        })
    }

    /// Whether either end is in canvas file `file`.
    pub fn touches_file(&self, file: &str) -> bool {
        self.from.file == file || self.to.file == file
    }

    fn ends_mut(&mut self) -> [&mut LinkEnd; 2] {
        [&mut self.from, &mut self.to]
    }
}

/// Parses the top-level `canvases`, `link_edges` and `canvasLayout` a JSON Canvas file may
/// carry, discarding a `color` if an older file had one, and leaves the
/// rest of the object alone.
pub fn take_multicanvas(
    top: &mut serde_json::Map<String, Value>,
) -> (Vec<CanvasLink>, Vec<LinkEdge>, Vec<CanvasSlot>) {
    top.remove("color");
    let canvases = match top.remove("canvases") {
        Some(Value::Array(list)) => list.iter().filter_map(CanvasLink::from_value).collect(),
        _ => Vec::new(),
    };
    let link_edges = match top.remove("link_edges") {
        Some(Value::Array(list)) => list.iter().filter_map(LinkEdge::from_value).collect(),
        _ => Vec::new(),
    };
    let layout = match top.remove("canvasLayout") {
        Some(Value::Array(list)) => list.iter().filter_map(CanvasSlot::from_value).collect(),
        _ => Vec::new(),
    };
    (canvases, link_edges, layout)
}

/// Writes the multicanvas fields back into the top-level object.
pub fn put_multicanvas(
    top: &mut serde_json::Map<String, Value>,
    canvases: &[CanvasLink],
    link_edges: &[LinkEdge],
    layout: &[CanvasSlot],
) {
    if !canvases.is_empty() {
        top.insert(
            "canvases".into(),
            Value::Array(canvases.iter().map(CanvasLink::to_value).collect()),
        );
    }
    if !link_edges.is_empty() {
        top.insert(
            "link_edges".into(),
            Value::Array(link_edges.iter().map(LinkEdge::to_value).collect()),
        );
    }
    if !layout.is_empty() {
        top.insert(
            "canvasLayout".into(),
            Value::Array(layout.iter().map(CanvasSlot::to_value).collect()),
        );
    }
}

/// How many grid columns `document`'s notes and groups take, from column
/// 0: one past the last used, at least 1.
pub fn columns(document: &Document) -> i64 {
    let notes = grid::cells(document).into_values().map(|c| c.col);
    let groups = document.groups().iter().map(|g| g.to.col);
    notes.chain(groups).max().map_or(1, |last| last + 1).max(1)
}

/// How many grid rows `document`'s notes and groups take, from row 0:
/// one past the last used, at least 1.
pub fn rows(document: &Document) -> i64 {
    let notes = grid::cells(document).into_values().map(|c| c.row);
    let groups = document.groups().iter().map(|g| g.to.row);
    notes.chain(groups).max().map_or(1, |last| last + 1).max(1)
}

/// Where a canvas sits in the grid of canvases: `canvas` is a linked
/// canvas's id, or `""` for the file itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasSlot {
    pub canvas: String,
    pub cell: Cell,
}

impl CanvasSlot {
    fn to_value(&self) -> Value {
        json!({ "canvas": self.canvas, "col": self.cell.col, "row": self.cell.row })
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            canvas: value.get("canvas")?.as_str()?.to_owned(),
            cell: Cell {
                col: value.get("col")?.as_i64()?,
                row: value.get("row")?.as_i64()?,
            },
        })
    }
}

/// Every canvas's slot, bottom first: the order decides which canvas
/// is on top. `layout` (the file's `canvasLayout`) is kept where it names
/// this file (`""`) or one of `linked`, one slot each; this file, if
/// missing, goes first at column 0 of row 0, or the first free column
/// after it, and each linked canvas missing goes on top at the first free
/// column of row 0, so new links are added on the right.
pub fn slots(layout: &[CanvasSlot], linked: &[&str]) -> Vec<CanvasSlot> {
    let mut out: Vec<CanvasSlot> = Vec::new();
    for slot in layout {
        let known = slot.canvas.is_empty() || linked.contains(&slot.canvas.as_str());
        let seen = out
            .iter()
            .any(|s| s.canvas == slot.canvas || s.cell == slot.cell);
        if known && !seen {
            out.push(slot.clone());
        }
    }
    let next_free = |out: &[CanvasSlot]| Cell {
        col: out
            .iter()
            .filter(|s| s.cell.row == 0)
            .map(|s| s.cell.col + 1)
            .max()
            .unwrap_or(0),
        row: 0,
    };
    if !out.iter().any(|s| s.canvas.is_empty()) {
        let home = Cell { col: 0, row: 0 };
        let cell = match out.iter().any(|s| s.cell == home) {
            true => next_free(&out),
            false => home,
        };
        out.insert(
            0,
            CanvasSlot {
                canvas: String::new(),
                cell,
            },
        );
    }
    for id in linked {
        if !out.iter().any(|s| s.canvas == *id) {
            let cell = next_free(&out);
            out.push(CanvasSlot {
                canvas: (*id).to_owned(),
                cell,
            });
        }
    }
    out
}

/// Where a canvas dragged onto another goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    /// They change places.
    Swap,
    /// Into the slot above the other, the canvases there moving down.
    Above,
    /// Into the slot below the other, the canvases there moving down.
    Below,
    /// Into the slot left of the other, the canvases there moving right.
    Left,
    /// Into the slot right of the other, the canvases there moving right.
    Right,
}

/// Moves canvas `moving` onto canvas `target` as `drop` says, and puts
/// it on top of the others.
pub fn place(slots: &mut Vec<CanvasSlot>, moving: &str, target: &str, drop: Drop) {
    let (Some(from), Some(to)) = (
        slots.iter().position(|s| s.canvas == moving),
        slots.iter().position(|s| s.canvas == target),
    ) else {
        return;
    };
    if from == to {
        return;
    }
    let there = slots[to].cell;
    let want = match drop {
        Drop::Swap => {
            slots[to].cell = slots[from].cell;
            there
        }
        Drop::Above => Cell {
            row: there.row - 1,
            ..there
        },
        Drop::Below => Cell {
            row: there.row + 1,
            ..there
        },
        Drop::Left => Cell {
            col: there.col - 1,
            ..there
        },
        Drop::Right => Cell {
            col: there.col + 1,
            ..there
        },
    };
    let taken = slots
        .iter()
        .enumerate()
        .any(|(i, s)| i != from && s.cell == want);
    let want = match (drop, taken) {
        (Drop::Swap, _) | (_, false) => want,
        // Room is made by moving that slot and those past it along.
        (Drop::Above | Drop::Left, true) => there,
        (Drop::Below | Drop::Right, true) => want,
    };
    if taken && drop != Drop::Swap {
        for (i, slot) in slots.iter_mut().enumerate() {
            if i == from {
                continue;
            }
            let past = match drop {
                Drop::Above | Drop::Below => slot.cell.col == want.col && slot.cell.row >= want.row,
                Drop::Left | Drop::Right => slot.cell.row == want.row && slot.cell.col >= want.col,
                Drop::Swap => false,
            };
            if past {
                match drop {
                    Drop::Above | Drop::Below => slot.cell.row += 1,
                    Drop::Left | Drop::Right => slot.cell.col += 1,
                    Drop::Swap => {}
                }
            }
        }
    }
    let mut moved = slots.remove(from);
    moved.cell = want;
    slots.push(moved);
}

/// The canvases laid out in a table of slots, in canvas units: each
/// column of slots as wide as its widest canvas, each row as tall as
/// its tallest, a canvas in the top left of its slot. Slots no canvas
/// is in belong to the nearest canvas, counting slots across and down
/// (the one on top where two are as near), and the outer slots go on
/// for ever, so the canvases cover the whole plane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrangement {
    /// The left edge of each column of slots, then the right edge of the
    /// last.
    pub xs: Vec<i64>,
    /// The top of each row of slots, then the bottom of the last.
    pub ys: Vec<i64>,
    /// Each canvas's slot, as a column and a row of the table.
    pub at: Vec<(usize, usize)>,
    /// Which canvas each slot belongs to, row by row.
    pub owners: Vec<Vec<usize>>,
}

/// A stretch of border between the slots of two canvases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    /// Whether it runs down (between columns) rather than across.
    pub vertical: bool,
    /// Its x (a vertical border) or y, in canvas units.
    pub at: i64,
    /// Where it starts and ends along its length; `None` where it goes on
    /// for ever.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// The canvases left of and right of it (above and below, across).
    pub sides: (usize, usize),
}

/// Lays out canvases in slots `cells` (bottom first), each `sizes` wide
/// and tall, in canvas units (see [`Arrangement`]).
pub fn arrange(cells: &[Cell], sizes: &[(i64, i64)]) -> Arrangement {
    let dense = |of: fn(&Cell) -> i64| {
        let mut all: Vec<i64> = cells.iter().map(of).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let (cols, rows) = (dense(|c| c.col), dense(|c| c.row));
    let at: Vec<(usize, usize)> = cells
        .iter()
        .map(|c| {
            let col = cols.binary_search(&c.col).unwrap_or(0);
            let row = rows.binary_search(&c.row).unwrap_or(0);
            (col, row)
        })
        .collect();
    let edges = |count: usize, size: &dyn Fn(usize) -> i64| {
        let mut edges = vec![0];
        for i in 0..count {
            edges.push(edges[i] + size(i));
        }
        edges
    };
    let widest = |col: usize| {
        at.iter()
            .zip(sizes)
            .filter(|((c, _), _)| *c == col)
            .map(|(_, (w, _))| *w)
            .max()
            .unwrap_or(0)
    };
    let tallest = |row: usize| {
        at.iter()
            .zip(sizes)
            .filter(|((_, r), _)| *r == row)
            .map(|(_, (_, h))| *h)
            .max()
            .unwrap_or(0)
    };
    let xs = edges(cols.len(), &widest);
    let ys = edges(rows.len(), &tallest);
    let owners = (0..rows.len())
        .map(|row| {
            (0..cols.len())
                .map(|col| {
                    let distance = |&(c, r): &(usize, usize)| c.abs_diff(col) + r.abs_diff(row);
                    // The nearest, and the later (on top) where as near.
                    (0..at.len())
                        .min_by_key(|&i| (distance(&at[i]), std::cmp::Reverse(i)))
                        .unwrap_or(0)
                })
                .collect()
        })
        .collect();
    Arrangement { xs, ys, at, owners }
}

impl Arrangement {
    /// The top left corner of canvas `canvas`'s slot.
    pub fn origin(&self, canvas: usize) -> (i64, i64) {
        let (col, row) = self.at[canvas];
        (self.xs[col], self.ys[row])
    }

    /// The canvas whose part of the plane holds (`x`, `y`).
    pub fn owner_at(&self, x: f64, y: f64) -> usize {
        let index = |edges: &[i64], v: f64| {
            let inner = &edges[1..edges.len().saturating_sub(1)];
            inner.iter().take_while(|&&e| v >= e as f64).count()
        };
        let (col, row) = (index(&self.xs, x), index(&self.ys, y));
        self.owners
            .get(row)
            .and_then(|r| r.get(col))
            .copied()
            .unwrap_or(0)
    }

    /// The borders between slots of different canvases, each run along
    /// one line between the same two canvases as one.
    pub fn borders(&self) -> Vec<Border> {
        let (ncols, nrows) = (self.xs.len() - 1, self.ys.len() - 1);
        let mut out = Vec::new();
        // Down the lines between columns, then across those between rows.
        for (vertical, lines, along) in [(true, ncols, nrows), (false, nrows, ncols)] {
            for line in 1..lines {
                let mut run: Option<Border> = None;
                for i in 0..along {
                    let (a, b) = match vertical {
                        true => (self.owners[i][line - 1], self.owners[i][line]),
                        false => (self.owners[line - 1][i], self.owners[line][i]),
                    };
                    let cross = if vertical { &self.ys } else { &self.xs };
                    let start = (i > 0).then_some(cross[i]);
                    let end = (i + 1 < along).then_some(cross[i + 1]);
                    match &mut run {
                        Some(r) if a != b && r.sides == (a, b) => r.to = end,
                        _ => {
                            out.extend(run.take());
                            run = (a != b).then_some(Border {
                                vertical,
                                at: if vertical {
                                    self.xs[line]
                                } else {
                                    self.ys[line]
                                },
                                from: start,
                                to: end,
                                sides: (a, b),
                            });
                        }
                    }
                }
                out.extend(run);
            }
        }
        out
    }
}

/// What is moved from one canvas to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moving<'a> {
    /// A note, alone.
    Note(&'a NodeId),
    /// A group, with every note seated in its cells.
    Group(&'a NodeId),
}

/// Why [`move_between`] moved nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveError {
    /// There is no such note or group.
    Missing,
    /// The target already has a note with a moved note's id.
    IdTaken,
    /// A group would cover notes or groups of the target.
    Occupied,
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "There is nothing to move",
            Self::IdTaken => "That canvas already has a note with the same id",
            Self::Occupied => "There is no room for the group there",
        })
    }
}

/// What [`move_between`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The notes moved.
    pub notes: Vec<NodeId>,
    /// The links it turned into inter-canvas links.
    pub bridged: Vec<LinkEdge>,
    /// How many inter-canvas links became ordinary links again, their
    /// two notes now in one canvas.
    pub restored: usize,
    /// The shifts added to every cell of the source and the target, as
    /// [`grid::move_note`] returns, so the open file's view can follow.
    pub src_shift: Cell,
    pub dst_shift: Cell,
}

/// Moves a note or a group (with the notes seated in it) from canvas
/// `src` to canvas `dst`, its top left cell at `to` in `dst`'s grid.
/// `src_file` and `dst_file` are the two files' full paths, which name
/// them in `link_edges`.
///
/// Notes keep their ids and fields. Links between moved notes move with
/// them; every other link that touched them now bridges two canvases and
/// is recorded as a [`LinkEdge`] from the moved note, in `dst` only. An
/// inter-canvas link whose two notes are now in `dst` becomes an ordinary
/// link again, and one made from a moved note follows it to `dst`'s
/// list. A note dropped on a taken cell goes to the first free one below
/// it.
///
/// Log and file notes move too; their input files' paths, named from
/// their canvas's folder, are for the caller to rewrite (see
/// [`rewrite_inputs`]).
///
/// Fails, changing nothing, if there is no such note or group, `dst`
/// already has a note with a moved id, or a group's cells in `dst` would
/// cover a note or another group there.
pub fn move_between(
    src: &mut Canvas,
    src_file: &str,
    dst: &mut Canvas,
    dst_file: &str,
    what: Moving,
    to: Cell,
) -> Result<Moved, MoveError> {
    let cells = grid::cells(&src.document);
    let (pages, group, anchor) = match what {
        Moving::Note(page) => {
            let cell = *cells.get(page).ok_or(MoveError::Missing)?;
            (vec![page.clone()], None, cell)
        }
        Moving::Group(id) => {
            let group = src.document.group(id).ok_or(MoveError::Missing)?.clone();
            let seated: Vec<NodeId> = src
                .document
                .pages()
                .iter()
                .map(|p| p.id().clone())
                .filter(|p| cells.get(p).is_some_and(|c| group.contains(*c)))
                .collect();
            let anchor = group.from;
            (seated, Some(group), anchor)
        }
    };
    if pages.iter().any(|p| dst.document.page(p).is_some()) {
        return Err(MoveError::IdTaken);
    }
    let shift = |cell: Cell| Cell {
        col: to.col + cell.col - anchor.col,
        row: to.row + cell.row - anchor.row,
    };
    if let Some(group) = &group {
        let mut placed = group.clone();
        placed.from = shift(group.from);
        placed.to = shift(group.to);
        let covers_note = grid::cells(&dst.document)
            .values()
            .any(|c| placed.contains(*c));
        let overlaps = |g: &grid::Group| {
            g.from.col <= placed.to.col
                && placed.from.col <= g.to.col
                && g.from.row <= placed.to.row
                && placed.from.row <= g.to.row
        };
        if covers_note || dst.document.groups().iter().any(overlaps) {
            return Err(MoveError::Occupied);
        }
    }
    // The notes left behind keep their cells.
    grid::pin(&mut src.document);

    // The links that touch the moved notes: those between two of them
    // move along; the rest bridge the two canvases from now on.
    let moved: HashSet<&NodeId> = pages.iter().collect();
    let mut internal = Vec::new();
    let mut bridged = Vec::new();
    for link in src.document.links() {
        let [a, b] = &link.ends;
        let (a_in, b_in) = (moved.contains(&a.page), moved.contains(&b.page));
        if !a_in && !b_in {
            continue;
        }
        let (Some(a_line), Some(b_line)) = (src.document.line_of(a), src.document.line_of(b))
        else {
            continue;
        };
        if a_in && b_in {
            let ends = ((a.page.clone(), a_line), (b.page.clone(), b_line));
            internal.push((ends.0, ends.1, link.label.clone(), link.color.clone()));
            continue;
        }
        let ((mine, mine_line), (other, other_line)) = if a_in {
            ((a, a_line), (b, b_line))
        } else {
            ((b, b_line), (a, a_line))
        };
        bridged.push(LinkEdge {
            id: format!("x{}", NodeId::generate().as_str()),
            from: LinkEnd {
                file: dst_file.to_owned(),
                note: mine.page.clone(),
                line: mine_line,
            },
            to: LinkEnd {
                file: src_file.to_owned(),
                note: other.page.clone(),
                line: other_line,
            },
            label: link.label.clone(),
        });
    }

    // Out of the source...
    let mut carried = Vec::new();
    for page in &pages {
        let Some(data) = src.document.page(page).cloned() else {
            continue;
        };
        let extra = src.extra_page_fields.remove(page);
        src.document.delete_page(page);
        carried.push((data, extra));
    }
    if let Some(group) = &group {
        src.document.remove_group(&group.id);
        if let Some(extra) = src.extra_group_fields.remove(&group.id) {
            dst.extra_group_fields.insert(group.id.clone(), extra);
        }
    }
    // ...and into the target, keeping its notes where they are.
    grid::pin(&mut dst.document);
    for (mut data, extra) in carried {
        if let Some(extra) = extra {
            dst.extra_page_fields.insert(data.id().clone(), extra);
        }
        let cell = cells.get(data.id()).copied().unwrap_or(anchor);
        data.set_cell(Some(shift(cell)));
        dst.document.add_page(data);
    }
    if let Some(group) = group {
        let mut placed = group;
        placed.from = shift(placed.from);
        placed.to = shift(placed.to);
        dst.document.add_group(placed);
    }
    // A note dropped on a taken cell settles below it.
    grid::pin(&mut dst.document);
    for ((a, a_line), (b, b_line), label, color) in internal {
        if let Some(id) = dst.document.add_link((&a, a_line), (&b, b_line), &label) {
            dst.document.set_link_color(id, color);
        }
    }

    // The inter-canvas links each file keeps.
    let notes: Vec<NodeId> = pages;
    let mut edges: Vec<LinkEdge> = Vec::new();
    for edge in src.link_edges.iter().chain(&dst.link_edges).chain(&bridged) {
        if !edges.iter().any(|e| e.id == edge.id) {
            edges.push(edge.clone());
        }
    }
    retarget(&mut edges, &notes, src_file, dst_file);
    let mut restored = 0;
    edges.retain(|edge| {
        if edge.from.file != dst_file || edge.to.file != dst_file {
            return true;
        }
        let (a, b) = (&edge.from, &edge.to);
        let linked = dst
            .document
            .add_link((&a.note, a.line), (&b.note, b.line), &edge.label);
        restored += usize::from(linked.is_some());
        false
    });
    src.link_edges = kept_in(&edges, src_file, &src.link_edges, [src_file, dst_file]);
    dst.link_edges = kept_in(&edges, dst_file, &dst.link_edges, [src_file, dst_file]);

    Ok(Moved {
        notes,
        bridged,
        restored,
        src_shift: grid::normalize(&mut src.document),
        dst_shift: grid::normalize(&mut dst.document),
    })
}

/// The inter-canvas links of `edges` canvas file `file` keeps: those it
/// made (their `from` end is in it), those it `had` that still have an
/// end in it (older files kept a copy at both ends), and those it `had`
/// that name neither of the two canvases a move was between (`moved`),
/// which are not this module's to drop.
fn kept_in(edges: &[LinkEdge], file: &str, had: &[LinkEdge], moved: [&str; 2]) -> Vec<LinkEdge> {
    let had_it = |e: &LinkEdge| had.iter().any(|h| h.id == e.id);
    let foreign = |e: &LinkEdge| had_it(e) && !moved.iter().any(|f| e.touches_file(f));
    edges
        .iter()
        .filter(|e| e.from.file == file || (had_it(e) && e.touches_file(file)) || foreign(e))
        .cloned()
        .collect()
}

/// Gives each of `notes` in `canvas` that is a log or file note the
/// input path `rewrite` makes of its own: after notes moved to a canvas
/// file in another folder, their `./` paths name the same files from it.
pub fn rewrite_inputs(canvas: &mut Canvas, notes: &[NodeId], rewrite: impl Fn(&str) -> String) {
    for id in notes {
        let Some(page) = canvas.document.page_mut(id) else {
            continue;
        };
        let Some(input) = page.log().map(|l| l.input.clone()) else {
            continue;
        };
        let new = rewrite(&input);
        if new != input {
            page.set_log_input(new);
        }
    }
}

/// Points the ends of `edges` at notes `notes` in canvas file `from` to
/// canvas file `to` instead, after those notes moved there. Returns
/// whether any changed: a third canvas linked to a moved note keeps its
/// copy of the link up to date this way.
pub fn retarget(edges: &mut [LinkEdge], notes: &[NodeId], from: &str, to: &str) -> bool {
    let mut changed = false;
    for edge in edges.iter_mut() {
        for end in edge.ends_mut() {
            if end.file == from && notes.contains(&end.note) {
                end.file = to.to_owned();
                changed = true;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "/notes/a.canvas";
    const B: &str = "/notes/b.canvas";

    /// A canvas with a note "Root" (one paragraph) linked from that
    /// paragraph to a note "Child", whose id is returned too.
    fn canvas_with_note() -> (Canvas, NodeId, NodeId) {
        let mut document = Document::new();
        let root = document.pages()[0].id().clone();
        document.page_mut(&root).unwrap().insert("Root\nbody");
        let child = document.create_linked_page(&root, 1).unwrap();
        document.page_mut(&child).unwrap().insert("Child");
        document
            .add_link((&root, 1), (&child, 0), "because")
            .unwrap();
        (Canvas::new(document), root, child)
    }

    fn origin() -> Cell {
        Cell { col: 0, row: 0 }
    }

    fn slot(canvas: &str, col: i64, row: i64) -> CanvasSlot {
        CanvasSlot {
            canvas: canvas.into(),
            cell: Cell { col, row },
        }
    }

    #[test]
    fn canvases_without_a_layout_go_in_a_row_newest_on_top() {
        let s = slots(&[], &["b", "c"]);
        assert_eq!(s, vec![slot("", 0, 0), slot("b", 1, 0), slot("c", 2, 0)]);
        // A layout keeps its slots; a canvas linked since goes on the right.
        let s = slots(
            &[slot("b", 0, 1), slot("", 0, 0), slot("gone", 5, 5)],
            &["b", "c"],
        );
        assert_eq!(s, vec![slot("b", 0, 1), slot("", 0, 0), slot("c", 1, 0)]);
    }

    #[test]
    fn a_canvas_dropped_on_another_swaps_or_goes_above_or_below_it() {
        let row = || slots(&[], &["b", "c"]);
        let mut s = row();
        place(&mut s, "c", "", Drop::Swap);
        assert_eq!(s, vec![slot("", 2, 0), slot("b", 1, 0), slot("c", 0, 0)]);
        let mut s = row();
        place(&mut s, "c", "b", Drop::Below);
        assert_eq!(s.last(), Some(&slot("c", 1, 1)), "on top, below b");
        place(&mut s, "", "b", Drop::Above);
        assert_eq!(s.last(), Some(&slot("", 1, -1)), "into the free slot above");
        // Above a canvas with one above it already: the column moves down.
        place(&mut s, "c", "b", Drop::Above);
        let at = |id: &str| s.iter().find(|x| x.canvas == id).unwrap().cell;
        assert_eq!(at("c"), Cell { col: 1, row: 0 });
        assert_eq!(at("b"), Cell { col: 1, row: 1 });
        assert_eq!(at(""), Cell { col: 1, row: -1 });
    }

    #[test]
    fn a_canvas_dropped_on_another_can_go_left_or_right_of_it() {
        let row = || slots(&[], &["b", "c"]);
        let mut s = row();
        place(&mut s, "", "b", Drop::Left);
        assert_eq!(
            s.last(),
            Some(&slot("", 0, 0)),
            "into the free slot left of b"
        );
        let mut s = row();
        place(&mut s, "", "b", Drop::Right);
        assert_eq!(
            s.last(),
            Some(&slot("", 2, 0)),
            "into the free slot right of b"
        );
        // Right of a canvas with one right of it already: the row moves on.
        let mut s = row();
        place(&mut s, "", "b", Drop::Right);
        place(&mut s, "c", "b", Drop::Right);
        let at = |id: &str| s.iter().find(|x| x.canvas == id).unwrap().cell;
        assert_eq!(at("c"), Cell { col: 2, row: 0 });
        assert_eq!(at("b"), Cell { col: 1, row: 0 });
        assert_eq!(at(""), Cell { col: 3, row: 0 });
        // Left of a canvas with one left of it already: the moving
        // canvas takes the target's slot and the row moves on.
        let mut s = row();
        place(&mut s, "c", "", Drop::Left);
        place(&mut s, "b", "", Drop::Left);
        let at = |id: &str| s.iter().find(|x| x.canvas == id).unwrap().cell;
        assert_eq!(at("b"), Cell { col: 0, row: 0 });
        assert_eq!(at(""), Cell { col: 1, row: 0 });
        assert_eq!(at("c"), Cell { col: -1, row: 0 });
    }

    #[test]
    fn slots_are_as_wide_and_tall_as_their_largest_canvas() {
        let cells = [
            Cell { col: 0, row: 0 },
            Cell { col: 1, row: 0 },
            Cell { col: 0, row: 1 },
        ];
        let a = arrange(&cells, &[(10, 5), (4, 7), (12, 3)]);
        assert_eq!(a.xs, vec![0, 12, 16]);
        assert_eq!(a.ys, vec![0, 7, 10]);
        assert_eq!(a.origin(2), (0, 7));
        // The empty slot below the second canvas: as near to it as to the
        // third, which is on top.
        assert_eq!(a.owners, vec![vec![0, 1], vec![2, 2]]);
        assert_eq!(
            a.owner_at(-100.0, -100.0),
            0,
            "the outer slots go on for ever"
        );
        assert_eq!(a.owner_at(500.0, 2.0), 1);
        assert_eq!(a.owner_at(13.0, 500.0), 2);
    }

    #[test]
    fn borders_run_between_the_slots_of_different_canvases() {
        let cells = [
            Cell { col: 0, row: 0 },
            Cell { col: 1, row: 0 },
            Cell { col: 0, row: 1 },
        ];
        let a = arrange(&cells, &[(10, 5), (4, 7), (12, 3)]);
        let borders = a.borders();
        let down: Vec<_> = borders.iter().filter(|b| b.vertical).collect();
        assert_eq!(down.len(), 1, "only beside the first row: {borders:?}");
        assert_eq!((down[0].at, down[0].from, down[0].to), (12, None, Some(7)));
        assert_eq!(down[0].sides, (0, 1));
        let across: Vec<_> = borders.iter().filter(|b| !b.vertical).collect();
        assert_eq!(across.len(), 2);
        assert_eq!(
            (across[0].at, across[0].from, across[0].to),
            (7, None, Some(12))
        );
        assert_eq!(across[1].sides, (1, 2));
        assert_eq!(across[1].to, None, "on for ever to the right");
    }

    #[test]
    fn a_canvas_is_as_wide_as_its_notes_and_groups() {
        let (mut canvas, root, child) = canvas_with_note();
        assert_eq!(columns(&canvas.document), 2, "a note and its linked note");
        grid::move_note(&mut canvas.document, &child, Cell { col: 4, row: 0 });
        assert_eq!(columns(&canvas.document), 5);
        grid::add_group(
            &mut canvas.document,
            Cell { col: 0, row: 3 },
            Cell { col: 6, row: 3 },
        );
        assert_eq!(
            columns(&canvas.document),
            7,
            "a group reaches past its notes"
        );
        let _ = root;
        assert_eq!(
            columns(&Document::new()),
            1,
            "an empty canvas still has a column"
        );
    }

    #[test]
    fn moving_a_note_bridges_its_links_in_the_target_only_by_full_path() {
        let (mut a, root, child) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        let to = Cell { col: 5, row: 2 };
        let moved = move_between(&mut a, A, &mut b, B, Moving::Note(&child), to).unwrap();
        assert!(a.document.page(&child).is_none(), "gone from the source");
        assert!(a.document.links().is_empty(), "the bridged link is removed");
        let page = b.document.page(&child).expect("added to the target");
        assert_eq!(page.title(), "Child", "keeping its text");
        assert_eq!(moved.bridged.len(), 1);
        let edge = &moved.bridged[0];
        assert_eq!((edge.from.file.as_str(), &edge.from.note), (B, &child));
        assert_eq!(
            (edge.to.file.as_str(), &edge.to.note, edge.to.line),
            (A, &root, 1)
        );
        assert_eq!(edge.label, "because");
        assert!(a.link_edges.is_empty(), "not copied into the source");
        assert_eq!(b.link_edges, moved.bridged, "kept by the moved note's file");
    }

    #[test]
    fn a_moved_note_lands_on_its_cell_or_the_first_free_one_below() {
        let (mut a, _, child) = canvas_with_note();
        let (mut b, b_root, _) = canvas_with_note();
        let taken = grid::cells(&b.document)[&b_root];
        move_between(&mut a, A, &mut b, B, Moving::Note(&child), taken).unwrap();
        let cells = grid::cells(&b.document);
        assert_eq!(cells[&b_root], taken, "the note there stays");
        assert_eq!(
            cells[&child],
            Cell {
                row: taken.row + 1,
                ..taken
            }
        );
    }

    #[test]
    fn moving_a_note_back_restores_its_link() {
        let (mut a, root, child) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        move_between(&mut a, A, &mut b, B, Moving::Note(&child), origin()).unwrap();
        let back = move_between(&mut b, B, &mut a, A, Moving::Note(&child), origin()).unwrap();
        assert_eq!(back.restored, 1);
        assert!(a.link_edges.is_empty() && b.link_edges.is_empty());
        let link = &a.document.links()[0];
        let root_end = link.ends.iter().find(|e| e.page == root).unwrap();
        assert_eq!(a.document.line_of(root_end), Some(1), "from the paragraph");
        assert!(link.ends.iter().any(|e| e.page == child));
        assert_eq!(link.label, "because");
    }

    #[test]
    fn a_link_following_a_note_to_a_third_canvas_moves_with_it() {
        let (mut a, root, child) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        let mut c = Canvas::new(Document::new());
        const C: &str = "/notes/c.canvas";
        move_between(&mut a, A, &mut b, B, Moving::Note(&child), origin()).unwrap();
        move_between(&mut b, B, &mut c, C, Moving::Note(&child), origin()).unwrap();
        assert!(b.link_edges.is_empty(), "b is no longer at either end");
        assert_eq!(c.link_edges.len(), 1);
        let edge = &c.link_edges[0];
        assert_eq!((edge.from.file.as_str(), &edge.from.note), (C, &child));
        assert_eq!((edge.to.file.as_str(), &edge.to.note), (A, &root));
        assert!(a.link_edges.is_empty(), "a never kept it");
    }

    #[test]
    fn a_note_moved_into_the_file_that_linked_it_is_linked_there_plainly() {
        // The scratch pad's case: b made a link to a's root; the root
        // moves into b.
        let (mut a, root, _) = canvas_with_note();
        let mut b = Canvas::new(Document::new());
        let note = b.document.pages()[0].id().clone();
        b.document.page_mut(&note).unwrap().insert("Idea");
        b.link_edges.push(LinkEdge {
            id: "x1".into(),
            from: LinkEnd {
                file: B.into(),
                note: note.clone(),
                line: 0,
            },
            to: LinkEnd {
                file: A.into(),
                note: root.clone(),
                line: 0,
            },
            label: String::new(),
        });
        let to = Cell { col: 4, row: 0 };
        let moved = move_between(&mut a, A, &mut b, B, Moving::Note(&root), to).unwrap();
        assert_eq!(moved.restored, 1);
        assert!(
            b.link_edges.iter().all(|e| e.id != "x1"),
            "an ordinary link now"
        );
        assert!(b.document.links().iter().any(|l| {
            l.ends.iter().any(|e| e.page == note) && l.ends.iter().any(|e| e.page == root)
        }));
    }

    #[test]
    fn older_files_keeping_both_copies_keep_theirs_until_an_end_leaves() {
        let (mut a, root, child) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        move_between(&mut a, A, &mut b, B, Moving::Note(&child), origin()).unwrap();
        // As an older notegraph wrote it: a copy in the source too.
        a.link_edges = b.link_edges.clone();
        let other = a.document.create_page();
        a.document.page_mut(&other).unwrap().insert("Other");
        let to = Cell { col: 9, row: 9 };
        move_between(&mut a, A, &mut b, B, Moving::Note(&other), to).unwrap();
        assert_eq!(a.link_edges.len(), 1, "a still has an end of its copy");
        assert_eq!(a.link_edges[0].to.note, root);
        assert_eq!(b.link_edges.len(), 1);
    }

    #[test]
    fn a_link_made_to_a_moved_note_stays_in_the_file_that_made_it() {
        let (mut a, root, _) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        let mut c = Canvas::new(Document::new());
        const C: &str = "/notes/c.canvas";
        let note = b.document.create_page();
        b.link_edges.push(LinkEdge {
            id: "x1".into(),
            from: LinkEnd {
                file: B.into(),
                note: note.clone(),
                line: 0,
            },
            to: LinkEnd {
                file: A.into(),
                note: root.clone(),
                line: 0,
            },
            label: String::new(),
        });
        // a's note moves on to c: a third canvas, b, made the link.
        move_between(&mut a, A, &mut c, C, Moving::Note(&root), origin()).unwrap();
        assert!(c.link_edges.iter().all(|e| e.id != "x1"), "not copied to c");
        assert!(
            retarget(&mut b.link_edges, &[root], A, C),
            "b's own follows"
        );
        assert_eq!(b.link_edges[0].to.file, C);
    }

    #[test]
    fn moving_a_group_takes_its_notes_and_their_links() {
        let (mut a, root, child) = canvas_with_note();
        let other = a.document.create_page();
        a.document.page_mut(&other).unwrap().insert("Other");
        a.document
            .add_link((&other, 0), (&child, 0), "see")
            .unwrap();
        grid::move_note(&mut a.document, &other, Cell { col: 3, row: 0 });
        let cells = grid::cells(&a.document);
        let (group, _) = grid::add_group(&mut a.document, cells[&root], cells[&child]);
        let mut b = Canvas::new(Document::new());
        b.document
            .page_mut(&b.document.pages()[0].id().clone())
            .unwrap()
            .insert("Far");
        let to = Cell { col: 2, row: 1 };
        let moved = move_between(&mut a, A, &mut b, B, Moving::Group(&group), to).unwrap();
        assert!(a.document.group(&group).is_none());
        let placed = b.document.group(&group).expect("the group moved");
        assert_eq!(placed.to.col - placed.from.col, 1, "keeping its size");
        assert!(b.document.page(&root).is_some() && b.document.page(&child).is_some());
        assert_eq!(
            b.document.links().len(),
            1,
            "the link inside the group moved"
        );
        assert_eq!(
            moved.bridged.len(),
            1,
            "the one to the note left behind bridges"
        );
        assert_eq!(moved.bridged[0].to.note, other);
        let cells = grid::cells(&b.document);
        assert!(placed.contains(cells[&root]) && placed.contains(cells[&child]));
    }

    #[test]
    fn a_group_dropped_over_notes_stays_put() {
        let (mut a, root, child) = canvas_with_note();
        let cells = grid::cells(&a.document);
        let (group, _) = grid::add_group(&mut a.document, cells[&root], cells[&child]);
        let (mut b, ..) = canvas_with_note();
        let before = a.clone();
        let refused = move_between(&mut a, A, &mut b, B, Moving::Group(&group), origin());
        assert_eq!(refused.err(), Some(MoveError::Occupied));
        assert!(a.document.group(&group).is_some());
        assert_eq!(a.document.pages().len(), before.document.pages().len());
    }

    #[test]
    fn log_and_file_notes_move_and_their_inputs_can_be_named_anew() {
        let (mut a, _, _) = canvas_with_note();
        let log = a.document.create_log_page();
        a.document
            .page_mut(&log)
            .unwrap()
            .set_log_input("./build.log".into());
        let (mut b, ..) = canvas_with_note();
        let moved = move_between(&mut a, A, &mut b, B, Moving::Note(&log), origin()).unwrap();
        assert!(b.document.page(&log).is_some_and(|p| p.log().is_some()));
        rewrite_inputs(&mut b, &moved.notes, |input| input.replace("./", "../a/"));
        let input = &b.document.page(&log).unwrap().log().unwrap().input;
        assert_eq!(input, "../a/build.log");
    }

    #[test]
    fn multicanvas_fields_round_trip_through_json() {
        let (mut canvas, ..) = canvas_with_note();
        canvas.canvases = vec![
            CanvasLink {
                id: NodeId::from("abc123"),
                file: "other.canvas".into(),
                scratch: false,
            },
            CanvasLink {
                id: NodeId::from("def456"),
                file: "source.canvas".into(),
                scratch: true,
            },
        ];
        canvas.link_edges = vec![LinkEdge {
            id: "x1".into(),
            from: LinkEnd {
                file: B.into(),
                note: NodeId::from("n1"),
                line: 2,
            },
            to: LinkEnd {
                file: A.into(),
                note: NodeId::from("n2"),
                line: 0,
            },
            label: "then".into(),
        }];
        let json = canvas.to_json();
        assert!(json.contains("\"file\": \"/notes/b.canvas\""), "{json}");
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.canvases, canvas.canvases);
        assert_eq!(loaded.link_edges, canvas.link_edges);
    }

    #[test]
    fn older_link_edges_naming_the_canvas_still_load() {
        let json = r#"{"nodes": [], "edges": [], "link_edges": [{"id": "x1",
            "from": {"canvas": "abc", "note": "n1", "line": 0},
            "to": {"canvas": "", "note": "n2", "line": 1}, "label": ""}]}"#;
        let loaded = Canvas::from_json(json).unwrap();
        assert_eq!(loaded.link_edges[0].from.file, "abc");
    }
}
