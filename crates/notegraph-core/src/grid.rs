//! The grid notes are arranged on by hand.
//!
//! Every note has a [`Cell`]: a column and a row. Until a note is moved,
//! notes take their automatic cell (see `auto_cells`): connected
//! components of the link graph packed as near-square blocks, linked
//! notes seated close. Moving a note gives every note its current cell,
//! so nothing is rearranged again; a note moved onto another swaps
//! places with it. Notes made later go to their automatic cell, or the
//! first free one below it in its column.
//!
//! A [`Group`] is a box round a rectangle of cells (a JSON Canvas group
//! node). Adding one fixes every note's cell, like a move, so the box
//! keeps round the same notes; it moves with the grid when that shifts.
//! A group also has an optional [`GroupKind`] (row, column, stack;
//! default freeform), a layout hint: [`kind_cells`] re-seats the box's
//! notes within it per the kind when placing them on screen.
//!
//! A note can also be resized by hand to its own `width`/`height` in
//! canvas units (kept on the page, marked in the file with a
//! `notegraphDimensions` flag): resizing changes the node's JSON Canvas
//! dimensions directly, never its cell — moving still changes the cell,
//! and a group is still exactly the notes whose cells its box holds.
//! Its column grows as wide and its row as tall as it is (see
//! [`grid_layout`]), so it never overlaps other notes.
//!
//! This module is the one layout engine for every consumer (the map, a
//! board view, the `layout` CLI subcommand, note-under-cursor):
//! [`layout_document`] fixes the cells by hand, [`cells`] is every note's
//! cell, [`grid_layout`], [`table_layout`] and [`group_rects`] place them, and
//! [`cell_at`], [`notes_in_group`] and [`bounds`] answer questions about
//! the arrangement. All of it is pure: no windowing types, and the same
//! document always lays out the same.
//!
//! It is also the one place that answers what a group is:
//! [`notes_in_group`], [`group_at`], [`groups_of`] and the
//! [`set_group_label`]/[`set_group_color`] operations, all pure, so every
//! feature (select-all-in-group, group labels, group kinds) agrees. A
//! group is exactly the notes whose cells its box holds; when two boxes
//! overlap, the last added is the topmost (see [`group_at`]).

use std::collections::{HashMap, HashSet};

use crate::document::Document;
use crate::id::NodeId;
use crate::jsoncanvas::{Rect, COLUMN_GAP, ROW_GAP};
use crate::settings::{BorderTheme, Wallpaper};

/// A place on the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell {
    pub col: i64,
    pub row: i64,
}

/// Margins a group's box leaves round its cells, across and down, in
/// canvas units: half the gap between columns and between rows, so the
/// box's edges sit exactly on the snap grid's lines (which bisect the
/// gaps). Both gaps are even, so the coordinates stay whole.
pub const GROUP_MARGIN: (i64, i64) = (COLUMN_GAP / 2, ROW_GAP / 2);

/// How a group lays the notes in its box out, a layout hint the layout
/// engine applies when placing them (see [`kind_cells`]); it never
/// changes which notes the box holds. The default, [`Self::Freeform`],
/// is notes at their own cells, as before kinds existed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GroupKind {
    /// Notes at their own cells, in any shape.
    #[default]
    Freeform,
    /// One row across the box's top, left-to-right by the notes' cell
    /// columns.
    Row,
    /// One column down the box's left, top-to-bottom by the notes' cell
    /// rows.
    Column,
    /// Piled at the box's top left cell, in page order.
    Stack,
}

impl GroupKind {
    /// Every kind, in menu order.
    pub const ALL: [Self; 4] = [Self::Freeform, Self::Row, Self::Column, Self::Stack];

    /// The kind's name in a group node's `notegraphKind` field, or
    /// `None` for the default, which is left out of the file.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Freeform => None,
            Self::Row => Some("row"),
            Self::Column => Some("column"),
            Self::Stack => Some("stack"),
        }
    }

    /// The kind a `notegraphKind` name reads as; an unknown name reads
    /// as the default, so files from newer builds still open.
    pub fn from_name(name: &str) -> Self {
        match name {
            "row" => Self::Row,
            "column" => Self::Column,
            "stack" => Self::Stack,
            _ => Self::Freeform,
        }
    }
}

/// A box drawn round the cells from `from` to `to`, both included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: NodeId,
    pub from: Cell,
    pub to: Cell,
    /// A JSON Canvas color, as notes and links have.
    pub color: Option<String>,
    /// The box's own border theme, if the file gives it one; `None`
    /// for the default, rounded.
    pub border: Option<BorderTheme>,
    /// The background inside its box, if not the map's.
    pub background: Option<Wallpaper>,
    /// The name shown above its box, if any.
    pub label: Option<String>,
    /// How the box lays its notes out; the default is freeform.
    pub kind: GroupKind,
    /// The box scratch notes go in, when the `scratch_group` setting is
    /// on (see [`crate::scratch::add_to_group`]).
    pub scratch: bool,
}

impl Group {
    /// A group spanning the rectangle with corners `a` and `b`.
    pub fn new(id: NodeId, a: Cell, b: Cell) -> Self {
        Self {
            id,
            from: Cell {
                col: a.col.min(b.col),
                row: a.row.min(b.row),
            },
            to: Cell {
                col: a.col.max(b.col),
                row: a.row.max(b.row),
            },
            color: None,
            border: None,
            background: None,
            label: None,
            kind: GroupKind::default(),
            scratch: false,
        }
    }

    pub fn contains(&self, cell: Cell) -> bool {
        (self.from.col..=self.to.col).contains(&cell.col)
            && (self.from.row..=self.to.row).contains(&cell.row)
    }

    fn shift(&mut self, by: Cell) {
        for cell in [&mut self.from, &mut self.to] {
            cell.col += by.col;
            cell.row += by.row;
        }
    }
}

/// Gives every note the cell it has now, so it keeps it.
pub fn pin(document: &mut Document) {
    for (id, cell) in cells(document) {
        if let Some(page) = document.page_mut(&id) {
            page.set_cell(Some(cell));
        }
    }
}

/// Adds a group round the cells from `a` to `b`, fixing every note's
/// cell. Returns its id and the shift added to every cell, as
/// [`move_note`] does, should the box reach left of or above the grid.
pub fn add_group(document: &mut Document, a: Cell, b: Cell) -> (NodeId, Cell) {
    pin(document);
    let id = NodeId::generate();
    document.add_group(Group::new(id.clone(), a, b));
    (id, normalize(document))
}

/// Shifts every note's cell and every group so the first column and row
/// used are 0. Returns the shift.
pub fn normalize(document: &mut Document) -> Cell {
    let pages = document.pages().iter().filter_map(|p| p.cell());
    let corners: Vec<Cell> = pages
        .chain(document.groups().iter().map(|g| g.from))
        .collect();
    let shift = Cell {
        col: -corners.iter().map(|c| c.col).min().unwrap_or(0),
        row: -corners.iter().map(|c| c.row).min().unwrap_or(0),
    };
    if shift == (Cell { col: 0, row: 0 }) {
        return shift;
    }
    let ids: Vec<NodeId> = document.pages().iter().map(|p| p.id().clone()).collect();
    for id in ids {
        if let Some(page) = document.page_mut(&id) {
            if let Some(cell) = page.cell() {
                page.set_cell(Some(Cell {
                    col: cell.col + shift.col,
                    row: cell.row + shift.row,
                }));
            }
        }
    }
    for group in document.groups_mut() {
        group.shift(shift);
    }
    shift
}

/// Where notes and groups sit on the grid: what moving them changes, to
/// put back (see [`places`] and [`restore`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// Each note's own cell, if it has one.
    cells: Vec<(NodeId, Option<Cell>)>,
    /// Each note's own size in canvas units, if it was resized by hand.
    dims: Vec<(NodeId, Option<(i64, i64)>)>,
    /// Each group's corners.
    groups: Vec<(NodeId, Cell, Cell)>,
}

impl Places {
    /// The cell note `page` had of its own.
    pub fn cell_of(&self, page: &NodeId) -> Option<Cell> {
        self.cells
            .iter()
            .find(|(id, _)| id == page)
            .and_then(|(_, c)| *c)
    }

    /// The size note `page` had, in canvas units, if it was resized.
    pub fn dimensions_of(&self, page: &NodeId) -> Option<(i64, i64)> {
        self.dims
            .iter()
            .find(|(id, _)| id == page)
            .and_then(|(_, d)| *d)
    }

    /// The top left cell group `group` had.
    pub fn group_from(&self, group: &NodeId) -> Option<Cell> {
        self.groups
            .iter()
            .find(|(id, ..)| id == group)
            .map(|(_, from, _)| *from)
    }
}

/// Where `document`'s notes and groups sit now.
pub fn places(document: &Document) -> Places {
    Places {
        cells: document
            .pages()
            .iter()
            .map(|p| (p.id().clone(), p.cell()))
            .collect(),
        dims: document
            .pages()
            .iter()
            .map(|p| (p.id().clone(), p.dimensions()))
            .collect(),
        groups: document
            .groups()
            .iter()
            .map(|g| (g.id.clone(), g.from, g.to))
            .collect(),
    }
}

/// Puts `document`'s notes and groups back where `places` has them;
/// notes and groups it does not name stay where they are. Text and
/// everything else are left alone.
pub fn restore(document: &mut Document, places: &Places) {
    for (id, cell) in &places.cells {
        if let Some(page) = document.page_mut(id) {
            page.set_cell(*cell);
        }
    }
    for (id, dims) in &places.dims {
        if let Some(page) = document.page_mut(id) {
            page.set_dimensions(*dims);
        }
    }
    for group in document.groups_mut() {
        if let Some((_, from, to)) = places.groups.iter().find(|(id, ..)| *id == group.id) {
            group.from = *from;
            group.to = *to;
        }
    }
}

/// The groups whose box holds `cell`, in the order added, so the last is
/// the topmost.
pub fn groups_at(document: &Document, cell: Cell) -> Vec<&Group> {
    document
        .groups()
        .iter()
        .filter(|g| g.contains(cell))
        .collect()
}

/// The group whose box holds `cell`: the last (topmost) when several
/// overlap, or `None` when none does.
pub fn group_at(document: &Document, cell: Cell) -> Option<&Group> {
    groups_at(document, cell).into_iter().last()
}

/// Every group note `page` is seated in, in the order added, so the last
/// is the topmost. Empty when the note is in no group.
pub fn groups_of<'a>(document: &'a Document, page: &NodeId) -> Vec<&'a Group> {
    let Some(cell) = cells(document).get(page).copied() else {
        return Vec::new();
    };
    groups_at(document, cell)
}

/// The group note `page` is seated in, the last (topmost) if several.
pub fn group_of(document: &Document, page: &NodeId) -> Option<NodeId> {
    groups_of(document, page).last().map(|g| g.id.clone())
}

/// Names group `id` (`None` or blank: no name), as
/// [`Document::set_group_label`] does.
pub fn set_group_label(document: &mut Document, id: &NodeId, label: Option<String>) {
    document.set_group_label(id, label);
}

/// Gives group `id` `color`, or none, as [`Document::set_group_color`]
/// does.
pub fn set_group_color(document: &mut Document, id: &NodeId, color: Option<String>) {
    document.set_group_color(id, color);
}

/// Gives group `id` its layout `kind`, as [`Document::set_group_kind`]
/// does.
pub fn set_group_kind(document: &mut Document, id: &NodeId, kind: GroupKind) {
    document.set_group_kind(id, kind);
}

/// Whether notes have been arranged by hand: any note has a cell of its
/// own.
pub fn arranged(document: &Document) -> bool {
    document.pages().iter().any(|p| p.cell().is_some())
}

/// Arranges the notes by hand: gives every note without a cell of its
/// own the cell it has now (its automatic cell, or the first free one
/// below it in its column), so nothing is rearranged automatically
/// again. Notes that already have a cell keep it exactly (see
/// [`arranged`]), and once every note has one calling it again changes
/// nothing.
pub fn arrange(document: &mut Document) {
    for (id, cell) in cells(document) {
        if let Some(page) = document.page_mut(&id) {
            if page.cell().is_none() {
                page.set_cell(Some(cell));
            }
        }
    }
}

/// Arranges the document's notes on the grid: the one entry point every
/// consumer (the map, the `notegraph layout` subcommand, ...) calls, a
/// thin pass over [`arrange`], so they cannot diverge. Notes that have no
/// cell of their own get the one they have now, so nothing is rearranged
/// automatically again.
pub fn layout_document(document: &mut Document) {
    arrange(document);
}

/// A point on the canvas, in canvas units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i64,
    pub y: i64,
}

/// The cell whose note, placed by [`table_layout`] with `cells`, `width`
/// and `height`, contains `point`; `None` when no note's box does.
pub fn cell_at(
    cells: &HashMap<NodeId, Cell>,
    width: impl Fn(&NodeId) -> i64,
    height: impl Fn(&NodeId) -> i64,
    point: Point,
) -> Option<Cell> {
    let rects = table_layout(cells, width, height);
    cells.iter().find_map(|(id, cell)| {
        let rect = rects[id];
        let inside = (rect.x..rect.x + rect.width).contains(&point.x)
            && (rect.y..rect.y + rect.height).contains(&point.y);
        inside.then_some(*cell)
    })
}

/// The cell a new note dropped at `point` takes: the snap cell holding
/// the point — its column and row plus half the gap on each side, the
/// bands the group boxes' edges lie on (see [`GROUP_MARGIN`]) — the exact
/// inverse of the [`table_layout`]/[`group_rects`] math. Over a note's
/// box that is the note's cell, so [`move_note`] swaps with it; over
/// empty space it is the free cell under the point, extending the grid
/// as far as needed, so the note lands visually under the pointer all the
/// same.
pub fn drop_cell(
    cells: &HashMap<NodeId, Cell>,
    width: impl Fn(&NodeId) -> i64,
    height: impl Fn(&NodeId) -> i64,
    point: Point,
) -> Cell {
    let grid = grid_layout(cells, width, height);
    Cell {
        col: grid.columns.band_at(point.x as f64),
        row: grid.rows.band_at(point.y as f64),
    }
}

/// The notes seated in `group`, in page order.
pub fn notes_in_group(document: &Document, group: &Group) -> Vec<NodeId> {
    let cells = cells(document);
    document
        .pages()
        .iter()
        .filter(|page| group.contains(cells[page.id()]))
        .map(|page| page.id().clone())
        .collect()
}

/// The cells covering every note and group, as `(first, last)`, or
/// `None` when the grid holds neither.
pub fn bounds(document: &Document) -> Option<(Cell, Cell)> {
    let cells = cells(document);
    let mut corners: Vec<Cell> = cells.values().copied().collect();
    corners.extend(document.groups().iter().flat_map(|g| [g.from, g.to]));
    let first = Cell {
        col: corners.iter().map(|c| c.col).min()?,
        row: corners.iter().map(|c| c.row).min()?,
    };
    let last = Cell {
        col: corners.iter().map(|c| c.col).max().unwrap_or(first.col),
        row: corners.iter().map(|c| c.row).max().unwrap_or(first.row),
    };
    Some((first, last))
}

/// Groups narrower than this grow by a column to make room for a note
/// seated with another (see [`seat_with`]); wider ones grow by a row.
const SEAT_COLUMNS: i64 = 3;

/// Seats note `page` (just made, linked to `source`) in every group
/// `source` is seated in, and in no other. Nothing changes when
/// `source` is in no group. Every note keeps its cell from then on, as
/// after a move. `page` takes the free cell nearest `source` that is in
/// exactly those groups; with none, the groups grow by a cell next to
/// the cells they share (a column while those are narrower than
/// `SEAT_COLUMNS`, three, else a row) where that covers no other note and
/// reaches no group they did not already touch; and when no such cell
/// is left, a column is inserted right of the cells they share: every
/// note and box right of it moves a column right, boxes across it
/// widen, and the groups grow into it.
pub fn seat_with(document: &mut Document, page: &NodeId, source: &NodeId) {
    let mut seated = cells(document);
    seated.remove(page);
    let Some(&at) = seated.get(source) else {
        return;
    };
    let groups: Vec<Group> = groups_at(document, at).into_iter().cloned().collect();
    if groups.is_empty() {
        return;
    }
    let ids: Vec<&NodeId> = groups.iter().map(|g| &g.id).collect();
    let exactly_in = |document: &Document, cell: Cell| {
        groups_at(document, cell)
            .iter()
            .map(|g| &g.id)
            .eq(ids.iter().copied())
    };
    for (id, cell) in &seated {
        if let Some(p) = document.page_mut(id) {
            p.set_cell(Some(*cell));
        }
    }
    let taken: HashSet<Cell> = seated.values().copied().collect();
    // The cells every group of `source` holds.
    let from = Cell {
        col: groups.iter().map(|g| g.from.col).max().unwrap_or(at.col),
        row: groups.iter().map(|g| g.from.row).max().unwrap_or(at.row),
    };
    let to = Cell {
        col: groups.iter().map(|g| g.to.col).min().unwrap_or(at.col),
        row: groups.iter().map(|g| g.to.row).min().unwrap_or(at.row),
    };
    let nearest = |c: &Cell| {
        let (dc, dr) = ((c.col - at.col).abs(), (c.row - at.row).abs());
        (dc + dr, dr, c.row, c.col)
    };
    let free = (from.row..=to.row)
        .flat_map(|row| (from.col..=to.col).map(move |col| Cell { col, row }))
        .filter(|c| !taken.contains(c) && exactly_in(document, *c))
        .min_by_key(nearest);
    if let Some(cell) = free {
        set_cell(document, page, cell);
        return;
    }
    let mut right: Vec<Cell> = (from.row..=to.row)
        .map(|row| Cell {
            col: to.col + 1,
            row,
        })
        .collect();
    let mut below: Vec<Cell> = (from.col..=to.col)
        .map(|col| Cell {
            col,
            row: to.row + 1,
        })
        .collect();
    right.sort_by_key(nearest);
    below.sort_by_key(nearest);
    let candidates = if to.col - from.col + 1 < SEAT_COLUMNS {
        right.into_iter().chain(below)
    } else {
        below.into_iter().chain(right)
    };
    let others: Vec<&Group> = document
        .groups()
        .iter()
        .filter(|g| !ids.contains(&&g.id))
        .collect();
    let grown = |cell: Cell| -> Option<Vec<(NodeId, Cell, Cell)>> {
        if taken.contains(&cell) || others.iter().any(|o| o.contains(cell)) {
            return None;
        }
        groups
            .iter()
            .map(|g| {
                let mut box_ = g.clone();
                box_.from = Cell {
                    col: g.from.col.min(cell.col),
                    row: g.from.row.min(cell.row),
                };
                box_.to = Cell {
                    col: g.to.col.max(cell.col),
                    row: g.to.row.max(cell.row),
                };
                let covers = taken.iter().any(|&c| box_.contains(c) && !g.contains(c));
                let reaches = others.iter().any(|o| overlap(&box_, o) && !overlap(g, o));
                (!covers && !reaches).then(|| (g.id.clone(), box_.from, box_.to))
            })
            .collect()
    };
    let fit = candidates
        .into_iter()
        .find_map(|cell| Some((cell, grown(cell)?)));
    if let Some((cell, boxes)) = fit {
        for (id, from, to) in boxes {
            if let Some(g) = document.groups_mut().iter_mut().find(|g| g.id == id) {
                g.from = from;
                g.to = to;
            }
        }
        set_cell(document, page, cell);
        return;
    }
    // No room beside them: a new column right of the shared cells.
    let column = to.col + 1;
    for (id, cell) in &seated {
        if cell.col >= column {
            set_cell(
                document,
                id,
                Cell {
                    col: cell.col + 1,
                    ..*cell
                },
            );
        }
    }
    for g in document.groups_mut() {
        if g.from.col >= column {
            g.shift(Cell { col: 1, row: 0 });
        } else if g.to.col >= column || ids.contains(&&g.id) {
            g.to.col += 1;
        }
    }
    let cell = (from.row..=to.row)
        .map(|row| Cell { col: column, row })
        .filter(|c| exactly_in(document, *c))
        .min_by_key(nearest)
        .unwrap_or(Cell {
            col: column,
            row: at.row,
        });
    set_cell(document, page, cell);
}

/// Gives note `page` cell `cell` of its own.
fn set_cell(document: &mut Document, page: &NodeId, cell: Cell) {
    if let Some(p) = document.page_mut(page) {
        p.set_cell(Some(cell));
    }
}

/// Whether the boxes of groups `a` and `b` share a cell.
fn overlap(a: &Group, b: &Group) -> bool {
    a.from.col <= b.to.col
        && b.from.col <= a.to.col
        && a.from.row <= b.to.row
        && b.from.row <= a.to.row
}

/// Every note's cell: its own, else its automatic cell (see
/// `auto_cells`); a note whose cell is already taken goes to the first
/// free one below it in its column. Notes with cells of their own are
/// seated first, in page order, and never moved by this.
pub fn cells(document: &Document) -> HashMap<NodeId, Cell> {
    let auto = auto_cells(document);
    let mut taken = HashSet::new();
    let mut cells = HashMap::new();
    let own = document.pages().iter().filter_map(|p| Some((p, p.cell()?)));
    let rest = document
        .pages()
        .iter()
        .filter(|p| p.cell().is_none())
        .map(|p| (p, auto[p.id()]));
    for (page, mut cell) in own.chain(rest).collect::<Vec<_>>() {
        while !taken.insert(cell) {
            cell.row += 1;
        }
        cells.insert(page.id().clone(), cell);
    }
    cells
}

/// The cells notes without one of their own get: each connected
/// component of the link graph packed as a near-square block,
/// breadth-first within it so linked notes sit close, seated in a
/// snake (row ends keep going the same way) so neighbours stay
/// adjacent, and the blocks shelved left to right into a near-square
/// grid overall, so the used area is neither a long row nor a tall
/// column. Linear-ish in notes and links.
fn auto_cells(document: &Document) -> HashMap<NodeId, Cell> {
    let pages = document.pages();
    let index: HashMap<&NodeId, usize> = pages
        .iter()
        .enumerate()
        .map(|(i, page)| (page.id(), i))
        .collect();
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); pages.len()];
    for link in document.links() {
        let [a, b] = &link.ends;
        if let (Some(&i), Some(&j)) = (index.get(&a.page), index.get(&b.page)) {
            neighbours[i].push(j);
            if i != j {
                neighbours[j].push(i);
            }
        }
    }
    let width = ((pages.len() as f64).sqrt().ceil() as i64).max(1);
    let mut cells = HashMap::with_capacity(pages.len());
    let mut seen = vec![false; pages.len()];
    let (mut col, mut row, mut shelf) = (0, 0, 0);
    for start in 0..pages.len() {
        if seen[start] {
            continue;
        }
        // The component of `start`, breadth-first, so a note's linked
        // notes are next in line to be seated beside it.
        let mut component = Vec::new();
        let mut queue = std::collections::VecDeque::from([start]);
        seen[start] = true;
        while let Some(i) = queue.pop_front() {
            component.push(i);
            for &j in &neighbours[i] {
                if !seen[j] {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        let k = component.len() as i64;
        let block = ((k as f64).sqrt().ceil() as i64).max(1);
        let height = (k + block - 1) / block;
        if col > 0 && col + block > width {
            col = 0;
            row += shelf;
            shelf = 0;
        }
        for (i, &page) in component.iter().enumerate() {
            let i = i as i64;
            let (mut c, r) = (i % block, i / block);
            if r % 2 == 1 {
                c = block - 1 - c;
            }
            cells.insert(
                pages[page].id().clone(),
                Cell {
                    col: col + c,
                    row: row + r,
                },
            );
        }
        col += block;
        shelf = shelf.max(height);
    }
    cells
}

/// Moves group `id` so its top left cell is `to`: the group's rectangle
/// and every note seated inside it shift by the same delta. Returns the
/// grid's shift, as [`move_note`] does, or `None` if there is no such
/// group.
pub fn move_group(document: &mut Document, id: &NodeId, to: Cell) -> Option<Cell> {
    let group = document.group(id)?.clone();
    let delta = Cell {
        col: to.col - group.from.col,
        row: to.row - group.from.row,
    };
    if delta.col == 0 && delta.row == 0 {
        return None;
    }
    // The notes seated in the group's rectangle move with it, those still
    // in their tree cells too: every note keeps its cell from now on.
    pin(document);
    let cells = cells(document);
    let seated: Vec<NodeId> = cells
        .iter()
        .filter(|(_, c)| group.contains(**c))
        .map(|(id, _)| id.clone())
        .collect();
    for page in seated {
        if let Some(p) = document.page_mut(&page) {
            if let Some(cell) = p.cell() {
                p.set_cell(Some(Cell {
                    col: cell.col + delta.col,
                    row: cell.row + delta.row,
                }));
            }
        }
    }
    if let Some(g) = document.groups_mut().iter_mut().find(|g| g.id == *id) {
        g.shift(delta);
    }
    Some(normalize(document))
}

/// Resizes group `id` so its bottom right cell is `to`, its top left
/// cell kept: `to` is clamped so the box spans at least that one cell.
/// Every note keeps the cell it has now ([`pin`]), so the box now holds
/// exactly the notes seated in its new rectangle: those it grows over
/// join it, those it shrinks off leave it. Returns whether the box
/// changed (`false` too if there is no such group).
pub fn resize_group(document: &mut Document, id: &NodeId, to: Cell) -> bool {
    let Some(group) = document.group(id) else {
        return false;
    };
    let to = Cell {
        col: to.col.max(group.from.col),
        row: to.row.max(group.from.row),
    };
    if to == group.to {
        return false;
    }
    pin(document);
    if let Some(g) = document.groups_mut().iter_mut().find(|g| g.id == *id) {
        g.to = to;
    }
    true
}

/// Moves `page` to `to`, swapping with the note there, if any. Every
/// note keeps its cell from then on, and the whole grid is then shifted
/// so its first column and row are 0 (a note dropped left of or above
/// the others moves them all instead). Returns that shift, added to
/// every cell, or `None` if nothing moved.
pub fn move_note(document: &mut Document, page: &NodeId, to: Cell) -> Option<Cell> {
    let mut cells = cells(document);
    let from = *cells.get(page)?;
    if from == to {
        return None;
    }
    let other = cells.iter().find(|(id, &c)| c == to && *id != page);
    if let Some(other) = other.map(|(id, _)| id.clone()) {
        cells.insert(other, from);
    }
    cells.insert(page.clone(), to);
    for (id, cell) in cells {
        if let Some(p) = document.page_mut(&id) {
            p.set_cell(Some(cell));
        }
    }
    Some(normalize(document))
}

/// Moves each `(page, to)` pair in `moves`, swapping with the note
/// seated at each target, if any, then shifts the whole grid once as
/// [`move_note`] does. Moving several notes in one call keeps them
/// together: `move_note` per note would re-normalize between moves and
/// shift the already-moved ones. Pairs naming no note are skipped.
/// Returns the shift, or `None` if nothing moved.
pub fn move_notes(document: &mut Document, moves: &[(NodeId, Cell)]) -> Option<Cell> {
    let mut cells = cells(document);
    let mut moved = false;
    for (page, to) in moves {
        let Some(&from) = cells.get(page) else {
            continue;
        };
        if from == *to {
            continue;
        }
        if let Some(other) = cells
            .iter()
            .find(|(id, &c)| c == *to && **id != *page)
            .map(|(id, _)| id.clone())
        {
            cells.insert(other, from);
        }
        cells.insert(page.clone(), *to);
        moved = true;
    }
    if !moved {
        return None;
    }
    for (id, cell) in cells {
        if let Some(p) = document.page_mut(&id) {
            p.set_cell(Some(cell));
        }
    }
    Some(normalize(document))
}

/// Every note's cell for layout: [`cells`], with the notes of
/// non-freeform groups re-seated within their group's box per its
/// [`GroupKind`]: `Row` across the box's top left-to-right in order of
/// the notes' cell columns, `Column` down the box's left top-to-bottom
/// in order of their cell rows, `Stack` all at the box's top left cell
/// in page order. Notes that do not fit the box keep their cells, and
/// membership is unchanged: a group is still exactly the notes whose
/// cells its box holds, so this only moves notes on screen, never in
/// or out of the group.
pub fn kind_cells(document: &Document) -> HashMap<NodeId, Cell> {
    let cells = cells(document);
    let mut laid = cells.clone();
    for group in document.groups() {
        if group.kind == GroupKind::Freeform {
            continue;
        }
        let mut seated = notes_in_group(document, group);
        match group.kind {
            GroupKind::Row => seated.sort_by_key(|id| (cells[id].col, cells[id].row)),
            GroupKind::Column => seated.sort_by_key(|id| (cells[id].row, cells[id].col)),
            _ => {}
        }
        let (w, h) = (
            group.to.col - group.from.col + 1,
            group.to.row - group.from.row + 1,
        );
        for (i, id) in seated.into_iter().enumerate() {
            let i = i as i64;
            let cell = match group.kind {
                GroupKind::Row => Cell {
                    col: group.from.col + i % w,
                    row: group.from.row + i / w,
                },
                GroupKind::Column => Cell {
                    col: group.from.col + i / h,
                    row: group.from.row + i % h,
                },
                GroupKind::Stack => group.from,
                GroupKind::Freeform => cells[&id],
            };
            if group.contains(cell) {
                laid.insert(id, cell);
            }
        }
    }
    laid
}

/// The columns or the rows of the grid as [`table_layout`] places notes
/// on it: where each starts and how big it is, in canvas units. Each is
/// as big as its biggest note, `gap` from the next; one holding no note,
/// and those past either end, as big as the smallest note.
#[derive(Debug, Clone, PartialEq)]
pub struct Tracks {
    /// The index of the first track in `starts` and `sizes`.
    first: i64,
    starts: Vec<i64>,
    sizes: Vec<i64>,
    /// The size of a track holding no note.
    empty: i64,
    gap: i64,
}

impl Tracks {
    /// Tracks `gap` apart from index 0 (or the lowest in `biggest`, if
    /// below) to the highest in `biggest`, each as big as `biggest` says
    /// or else `empty`.
    fn new(biggest: &HashMap<i64, i64>, empty: i64, gap: i64) -> Self {
        let first = biggest.keys().copied().min().unwrap_or(0).min(0);
        let last = biggest.keys().copied().max().unwrap_or(0).max(0);
        let (mut starts, mut sizes) = (Vec::new(), Vec::new());
        let mut at = 0;
        for i in first..=last {
            let size = biggest.get(&i).copied().unwrap_or(empty);
            starts.push(at);
            sizes.push(size);
            at += size + gap;
        }
        // Index 0 starts at 0, wherever the first track is.
        let zero = starts[(-first) as usize];
        for start in &mut starts {
            *start -= zero;
        }
        Self {
            first,
            starts,
            sizes,
            empty,
            gap,
        }
    }

    /// How far apart tracks holding no note are.
    fn pitch(&self) -> i64 {
        self.empty + self.gap
    }

    fn last(&self) -> i64 {
        self.first + self.starts.len() as i64 - 1
    }

    /// Where track `i` starts.
    pub fn start(&self, i: i64) -> i64 {
        if i < self.first {
            self.starts[0] - (self.first - i) * self.pitch()
        } else if i > self.last() {
            self.end(self.last()) + self.gap + (i - self.last() - 1) * self.pitch()
        } else {
            self.starts[(i - self.first) as usize]
        }
    }

    /// How big track `i` is.
    pub fn size(&self, i: i64) -> i64 {
        if (self.first..=self.last()).contains(&i) {
            self.sizes[(i - self.first) as usize]
        } else {
            self.empty
        }
    }

    /// Where track `i` ends.
    pub fn end(&self, i: i64) -> i64 {
        self.start(i) + self.size(i)
    }

    /// The track whose band holds `v`: the track plus half the gap on
    /// each side, so the bands tile the axis.
    pub fn band_at(&self, v: f64) -> i64 {
        let half = self.gap as f64 / 2.0;
        let pitch = self.pitch() as f64;
        let before = self.start(self.first) as f64 - half;
        let after = self.end(self.last()) as f64 + half;
        if v < before {
            self.first + ((v - before) / pitch).floor() as i64
        } else if v >= after {
            self.last() + 1 + ((v - after) / pitch).floor() as i64
        } else {
            (self.first..=self.last())
                .find(|&i| v < self.end(i) as f64 + half)
                .unwrap_or(self.last())
        }
    }

    /// The track whose start is nearest to `v`.
    pub fn nearest_start(&self, v: f64) -> i64 {
        let band = self.band_at(v);
        (band - 1..=band + 1)
            .min_by(|&a, &b| {
                let da = (self.start(a) as f64 - v).abs();
                let db = (self.start(b) as f64 - v).abs();
                da.total_cmp(&db)
            })
            .unwrap_or(band)
    }

    /// The first and last tracks that the span from `from` to `to`
    /// overlaps, if any: none when it lies within a gap.
    pub fn touching(&self, from: f64, to: f64) -> Option<(i64, i64)> {
        let first = self.band_at(from);
        let first = match from >= self.end(first) as f64 {
            true => first + 1,
            false => first,
        };
        let last = self.band_at(to);
        let last = match to <= self.start(last) as f64 {
            true => last - 1,
            false => last,
        };
        (first <= last).then_some((first, last))
    }
}

/// The columns and rows notes at `cells` are placed on by
/// [`table_layout`], each note `width` wide and `height` tall.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLayout {
    pub columns: Tracks,
    pub rows: Tracks,
}

impl GridLayout {
    /// Cell `cell`'s box: its column's and row's extent.
    pub fn cell_rect(&self, cell: Cell) -> Rect {
        Rect {
            x: self.columns.start(cell.col),
            y: self.rows.start(cell.row),
            width: self.columns.size(cell.col),
            height: self.rows.size(cell.row),
        }
    }
}

/// The grid notes at `cells`, each `width` wide and `height` tall, are
/// placed on: each column as wide as its widest note and each row as tall
/// as its tallest, so notes resized by hand never overlap.
pub fn grid_layout(
    cells: &HashMap<NodeId, Cell>,
    width: impl Fn(&NodeId) -> i64,
    height: impl Fn(&NodeId) -> i64,
) -> GridLayout {
    let tracks = |size: &dyn Fn(&NodeId) -> i64, index: fn(&Cell) -> i64, gap: i64| {
        let mut biggest: HashMap<i64, i64> = HashMap::new();
        for (id, cell) in cells {
            let big = biggest.entry(index(cell)).or_default();
            *big = (*big).max(size(id));
        }
        let empty = cells.keys().map(size).min().unwrap_or(0);
        Tracks::new(&biggest, empty, gap)
    };
    GridLayout {
        columns: tracks(&width, |c| c.col, COLUMN_GAP),
        rows: tracks(&height, |c| c.row, ROW_GAP),
    }
}

/// Notes `width` wide and `height` tall placed at `cells`, at the top
/// left of their cells on [`grid_layout`]'s grid: columns [`COLUMN_GAP`]
/// apart, each as wide as its widest note, and rows [`ROW_GAP`] apart,
/// each as tall as its tallest (an empty one as the smallest note).
pub fn table_layout(
    cells: &HashMap<NodeId, Cell>,
    width: impl Fn(&NodeId) -> i64,
    height: impl Fn(&NodeId) -> i64,
) -> HashMap<NodeId, Rect> {
    let grid = grid_layout(cells, &width, &height);
    cells
        .iter()
        .map(|(id, cell)| {
            let rect = Rect {
                x: grid.columns.start(cell.col),
                y: grid.rows.start(cell.row),
                width: width(id),
                height: height(id),
            };
            (id.clone(), rect)
        })
        .collect()
}

/// The boxes of `groups` round notes laid out by [`table_layout`] with
/// the same `cells`, `width` and `height`: their cells' extent and
/// [`GROUP_MARGIN`] more.
pub fn group_rects(
    groups: &[Group],
    cells: &HashMap<NodeId, Cell>,
    width: impl Fn(&NodeId) -> i64,
    height: impl Fn(&NodeId) -> i64,
) -> Vec<(NodeId, Rect)> {
    let grid = grid_layout(cells, width, height);
    let (mx, my) = GROUP_MARGIN;
    groups
        .iter()
        .map(|g| {
            let x = grid.columns.start(g.from.col) - mx;
            let right = grid.columns.end(g.to.col) + mx;
            let y = grid.rows.start(g.from.row) - my;
            let bottom = grid.rows.end(g.to.row) + my;
            let rect = Rect {
                x,
                y,
                width: right - x,
                height: bottom - y,
            };
            (g.id.clone(), rect)
        })
        .collect()
}

/// How well a layout places `document`'s notes in `rects` (as
/// [`table_layout`] gives them), in four measurable ways, so a "better"
/// arrangement is verifiable (the benchmark tests at the bottom of this
/// module assert thresholds on these).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutMetrics {
    /// Pairs of note boxes that overlap; [`table_layout`] gives none.
    pub overlaps: usize,
    /// The links' total length, note centre to note centre, in canvas
    /// units; shorter keeps linked notes near each other.
    pub link_length: f64,
    /// The used area's longer side over its shorter, at least 1; near 1
    /// uses the space evenly in both directions.
    pub aspect_ratio: f64,
    /// How much of the groups' boxes (or, with no groups, of the used
    /// grid's cells) the notes fill: 1 when every cell holds one.
    pub compactness: f64,
}

/// Measures how `rects` lay `document`'s notes out; see
/// [`LayoutMetrics`]. Pure and linear-ish in notes and links, except
/// [`LayoutMetrics::overlaps`], which is quadratic in the notes.
pub fn metrics(document: &Document, rects: &HashMap<NodeId, Rect>) -> LayoutMetrics {
    let boxes: Vec<Rect> = rects.values().copied().collect();
    let mut overlaps = 0;
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let across = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
            let down = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
            if across > 0 && down > 0 {
                overlaps += 1;
            }
        }
    }
    let centre = |id: &NodeId| {
        rects
            .get(id)
            .map(|r| (r.x + r.width / 2, r.y + r.height / 2))
    };
    let mut link_length = 0.0;
    for link in document.links() {
        let [a, b] = &link.ends;
        if let (Some((ax, ay)), Some((bx, by))) = (centre(&a.page), centre(&b.page)) {
            link_length += ((ax - bx) as f64).hypot((ay - by) as f64);
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for r in &boxes {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.width);
        y1 = y1.max(r.y + r.height);
    }
    let aspect_ratio = if boxes.is_empty() {
        1.0
    } else {
        let across = (x1 - x0) as f64;
        let down = (y1 - y0) as f64;
        across.max(down) / across.min(down).max(1.0)
    };
    let compactness = if document.groups().is_empty() {
        let cols: HashSet<i64> = boxes.iter().map(|r| r.x).collect();
        let rows: HashSet<i64> = boxes.iter().map(|r| r.y).collect();
        boxes.len() as f64 / (cols.len() * rows.len()).max(1) as f64
    } else {
        let mut filled = 0.0;
        let groups = document.groups();
        for group in groups {
            let box_cells =
                (group.to.col - group.from.col + 1) * (group.to.row - group.from.row + 1);
            filled += notes_in_group(document, group).len() as f64 / box_cells.max(1) as f64;
        }
        if groups.is_empty() {
            1.0
        } else {
            filled / groups.len() as f64
        }
    };
    LayoutMetrics {
        overlaps,
        link_length,
        aspect_ratio,
        compactness,
    }
}

#[cfg(test)]
mod tests;
