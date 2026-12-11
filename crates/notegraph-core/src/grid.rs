//! The grid notes are arranged on by hand.
//!
//! Every note has a [`Cell`]: a column and a row. Until a note is moved,
//! notes take the cells of the tree layout (see
//! [`crate::jsoncanvas::layout`]), each note one row. Moving a note gives
//! every note its current cell, so nothing is rearranged again; a note
//! moved onto another swaps places with it. Notes made later go to their
//! tree cell, or the first free one below it in its column.
//!
//! A [`Group`] is a box round a rectangle of cells (a JSON Canvas group
//! node). Adding one fixes every note's cell, like a move, so the box
//! keeps round the same notes; it moves with the grid when that shifts.
//! A group also has an optional [`GroupKind`] (row, column, stack;
//! default freeform), a layout hint: [`kind_cells`] re-seats the box's
//! notes within it per the kind when placing them on screen.
//!
//! This module is the one layout engine for every consumer (the map, a
//! board view, the `layout` CLI subcommand, note-under-cursor):
//! [`layout_document`] fixes the cells by hand, [`cells`] is every note's
//! cell, [`table_layout`] and [`group_rects`] place them, and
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
//!
//! Two edge-adjacent cells merge into one with [`merge_cells`] and split
//! back with [`split_cell`]. A merged cell is the union rectangle's top
//! left corner; the notes of the two cells stack in its column, in page
//! order, in the first free cells at and below it, and splitting a cell
//! moves the note stacked directly below it into the new half, so split
//! reverses a merge. Groups stay consistent: merging grows a single-cell
//! group on one of the two cells to the union rectangle; splitting
//! never splits a group in two — a group whose box is exactly the split
//! cell, or exactly the two cells it becomes, is dropped (its notes
//! stay), and larger boxes are kept.

use std::collections::{HashMap, HashSet};

use crate::document::Document;
use crate::id::NodeId;
use crate::jsoncanvas::{tree_cells, Rect, COLUMN_GAP, ROW_GAP};
use crate::settings::Wallpaper;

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
    /// The background inside its box, if not the map's.
    pub background: Option<Wallpaper>,
    /// The name shown above its box, if any.
    pub label: Option<String>,
    /// How the box lays its notes out; the default is freeform.
    pub kind: GroupKind,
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
            background: None,
            label: None,
            kind: GroupKind::default(),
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

/// Arranges the notes by hand: gives every note the cell it has now (its
/// tree cell, or the first free one below it in its column), so nothing
/// is rearranged automatically again. Does nothing once any note has a
/// cell of its own (see [`arranged`]), so calling it again changes
/// nothing.
pub fn arrange(document: &mut Document) {
    if !arranged(document) {
        pin(document);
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
    width: i64,
    height: impl Fn(&NodeId) -> i64,
    point: Point,
) -> Option<Cell> {
    let last = cells.values().map(|c| c.row).max().unwrap_or(0);
    let (tops, _) = rows(cells, &height, last);
    cells.iter().find_map(|(id, cell)| {
        let row = cell.row.max(0) as usize;
        let rect = Rect {
            x: cell.col * (width + COLUMN_GAP),
            y: tops[row],
            width,
            height: height(id),
        };
        let inside = (rect.x..rect.x + rect.width).contains(&point.x)
            && (rect.y..rect.y + rect.height).contains(&point.y);
        inside.then_some(*cell)
    })
}

/// The cell a new note dropped at `point` takes: the snap cell holding
/// the point — its box plus half the gap on each side, the bands the
/// group boxes' edges lie on (see [`GROUP_MARGIN`]) — the exact inverse
/// of the [`table_layout`]/[`group_rects`] math. Over a note's box that
/// is the note's cell, so [`move_note`] swaps with it; over empty space
/// it is the free cell under the point, extending the grid as far as
/// needed, so the note lands visually under the pointer all the same.
pub fn drop_cell(
    cells: &HashMap<NodeId, Cell>,
    width: i64,
    height: impl Fn(&NodeId) -> i64,
    point: Point,
) -> Cell {
    let last = cells.values().map(|c| c.row).max().unwrap_or(0);
    let (tops, heights) = rows(cells, &height, last);
    let empty = cells.keys().map(&height).min().unwrap_or(0);
    let pitch = width + COLUMN_GAP;
    // The column whose band holds x: the bands tile the axis at the
    // pitch, each box centred in its band.
    let col = ((point.x + COLUMN_GAP / 2) as f64 / pitch as f64).floor() as i64;
    // The row whose band holds y. The bands are contiguous, so above the
    // first row and below the last they carry on at the empty rows'
    // pitch.
    let row = if point.y < tops[0] - ROW_GAP / 2 {
        let above = tops[0] - ROW_GAP / 2 - point.y;
        -((above as f64 / (empty + ROW_GAP) as f64).ceil() as i64)
    } else if point.y >= tops[last as usize] + heights[last as usize] + ROW_GAP / 2 {
        let below = tops[last as usize] + heights[last as usize] + ROW_GAP / 2;
        last + 1 + ((point.y - below) as f64 / (empty + ROW_GAP) as f64).floor() as i64
    } else {
        (0..=last)
            .find(|&r| {
                let top = tops[r as usize];
                (top - ROW_GAP / 2..top + heights[r as usize] + ROW_GAP / 2).contains(&point.y)
            })
            .unwrap_or(last)
    };
    Cell { col, row }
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

/// Every note's cell: its own, else its tree cell; a note whose cell is
/// already taken goes to the first free one below it in its column.
/// Notes with cells of their own are seated first, in page order.
pub fn cells(document: &Document) -> HashMap<NodeId, Cell> {
    let tree = tree_cells(document);
    let mut taken = HashSet::new();
    let mut cells = HashMap::new();
    let own = document.pages().iter().filter_map(|p| Some((p, p.cell()?)));
    let rest = document
        .pages()
        .iter()
        .filter(|p| p.cell().is_none())
        .map(|p| (p, tree[p.id()]));
    for (page, mut cell) in own.chain(rest).collect::<Vec<_>>() {
        while !taken.insert(cell) {
            cell.row += 1;
        }
        cells.insert(page.id().clone(), cell);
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

/// A way to split a cell in two: across, into the cell and the one right
/// of it, or down, into the cell and the one below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Side by side.
    Horizontal,
    /// One above the other.
    Vertical,
}

impl Axis {
    /// One step along this axis, as (across, down).
    fn step(self) -> (i64, i64) {
        match self {
            Axis::Horizontal => (1, 0),
            Axis::Vertical => (0, 1),
        }
    }
}

/// Whether `a` and `b` share an edge: the same row with columns one
/// apart, or the same column with rows one apart.
pub fn adjacent(a: Cell, b: Cell) -> bool {
    (a.row == b.row && (a.col - b.col).abs() == 1) || (a.col == b.col && (a.row - b.row).abs() == 1)
}

/// Merges the adjacent cells `a` and `b` into one and returns the merged
/// cell, the union rectangle's top left corner, after any grid shift (as
/// [`move_note`]'s). `None` when the cells do not share an edge.
///
/// Every note keeps its cell from then on. The notes seated in `a` or
/// `b` stack in the merged cell's column, in page order, in the first
/// free cells at and below the merged cell, so the merged cell holds its
/// notes beneath it (see [`split_cell`], which reverses this). A group
/// whose box is exactly one of the two cells grows to the union
/// rectangle, keeping its name and colors; groups already spanning the
/// union are unchanged.
pub fn merge_cells(document: &mut Document, a: Cell, b: Cell) -> Option<Cell> {
    if !adjacent(a, b) {
        return None;
    }
    pin(document);
    let merged = Cell {
        col: a.col.min(b.col),
        row: a.row.min(b.row),
    };
    let other = Cell {
        col: a.col.max(b.col),
        row: a.row.max(b.row),
    };
    let layout = cells(document);
    let mut taken: HashSet<Cell> = layout
        .values()
        .copied()
        .filter(|c| *c != a && *c != b)
        .collect();
    let mut next = merged;
    let ids: Vec<NodeId> = document
        .pages()
        .iter()
        .filter(|p| matches!(layout.get(p.id()), Some(c) if *c == a || *c == b))
        .map(|p| p.id().clone())
        .collect();
    for id in ids {
        while taken.contains(&next) {
            next.row += 1;
        }
        taken.insert(next);
        if let Some(p) = document.page_mut(&id) {
            p.set_cell(Some(next));
        }
        next.row += 1;
    }
    for group in document.groups_mut() {
        if (group.from == a && group.to == a) || (group.from == b && group.to == b) {
            group.from = merged;
            group.to = other;
        }
    }
    let shift = normalize(document);
    Some(Cell {
        col: merged.col + shift.col,
        row: merged.row + shift.row,
    })
}

/// Splits `cell` in two along `axis` at its midpoint: the cell itself
/// and the next one along the axis, returned after any grid shift (as
/// [`move_note`]'s).
///
/// The note seated in `cell` stays in the first half; the note stacked
/// directly below it (the second half of a [`merge_cells`] stack) moves
/// to the second half, swapping with the note there if any, so splitting
/// reverses a merge. Groups are never split in two: a group whose box is
/// exactly the split cell, or exactly the two cells it becomes, is
/// dropped (its notes stay); larger boxes are kept.
pub fn split_cell(document: &mut Document, cell: Cell, axis: Axis) -> Option<(Cell, Cell)> {
    let (dx, dy) = axis.step();
    let first = cell;
    let second = Cell {
        col: cell.col + dx,
        row: cell.row + dy,
    };
    pin(document);
    let below = Cell {
        col: cell.col,
        row: cell.row + 1,
    };
    if second != below {
        let layout = cells(document);
        let lower = layout
            .iter()
            .find(|(_, c)| **c == below)
            .map(|(id, _)| id.clone());
        let at_second = layout
            .iter()
            .find(|(_, c)| **c == second)
            .map(|(id, _)| id.clone());
        if let Some(lower) = lower {
            if let Some(p) = document.page_mut(&lower) {
                p.set_cell(Some(second));
            }
            if let Some(other) = at_second {
                if let Some(p) = document.page_mut(&other) {
                    p.set_cell(Some(below));
                }
            }
        }
    }
    let dropped: Vec<NodeId> = document
        .groups()
        .iter()
        .filter(|g| (g.from == cell && g.to == cell) || (g.from == first && g.to == second))
        .map(|g| g.id.clone())
        .collect();
    for id in dropped {
        document.remove_group(&id);
    }
    let shift = normalize(document);
    Some((
        Cell {
            col: first.col + shift.col,
            row: first.row + shift.row,
        },
        Cell {
            col: second.col + shift.col,
            row: second.row + shift.row,
        },
    ))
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

/// Notes `width` wide placed at `cells`, columns [`COLUMN_GAP`] apart and
/// rows [`ROW_GAP`] apart, each row as tall as its tallest note by
/// `height` (an empty row as the shortest note).
pub fn table_layout(
    cells: &HashMap<NodeId, Cell>,
    width: i64,
    height: impl Fn(&NodeId) -> i64,
) -> HashMap<NodeId, Rect> {
    let (tops, _) = rows(cells, &height, 0);
    cells
        .iter()
        .map(|(id, cell)| {
            let rect = Rect {
                x: cell.col * (width + COLUMN_GAP),
                y: tops[cell.row.max(0) as usize],
                width,
                height: height(id),
            };
            (id.clone(), rect)
        })
        .collect()
}

/// Each row's top and height in [`table_layout`], through row `last` at
/// least.
fn rows(
    cells: &HashMap<NodeId, Cell>,
    height: &impl Fn(&NodeId) -> i64,
    last: i64,
) -> (Vec<i64>, Vec<i64>) {
    let mut tallest: HashMap<i64, i64> = HashMap::new();
    for (id, cell) in cells {
        let h = tallest.entry(cell.row).or_default();
        *h = (*h).max(height(id));
    }
    let empty = cells.keys().map(height).min().unwrap_or(0);
    let last = tallest.keys().copied().max().unwrap_or(0).max(last);
    let (mut tops, mut heights) = (Vec::new(), Vec::new());
    let mut y = 0;
    for row in 0..=last {
        let h = tallest.get(&row).copied().unwrap_or(empty);
        tops.push(y);
        heights.push(h);
        y += h + ROW_GAP;
    }
    (tops, heights)
}

/// The boxes of `groups` round notes laid out by [`table_layout`] with
/// the same `cells`, `width` and `height`: their cells' extent and
/// [`GROUP_MARGIN`] more.
pub fn group_rects(
    groups: &[Group],
    cells: &HashMap<NodeId, Cell>,
    width: i64,
    height: impl Fn(&NodeId) -> i64,
) -> Vec<(NodeId, Rect)> {
    let last = groups.iter().map(|g| g.to.row).max().unwrap_or(0);
    let (tops, heights) = rows(cells, &height, last);
    let (mx, my) = GROUP_MARGIN;
    groups
        .iter()
        .map(|g| {
            let (r0, r1) = (g.from.row.max(0) as usize, g.to.row.max(0) as usize);
            let x = g.from.col * (width + COLUMN_GAP) - mx;
            let right = g.to.col * (width + COLUMN_GAP) + width + mx;
            let y = tops[r0] - my;
            let bottom = tops[r1] + heights[r1] + my;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A root note linked to two others, and a fourth on its own.
    fn document() -> (Document, Vec<NodeId>) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let a = doc.create_linked_page(&root, 1).unwrap();
        let b = doc.create_linked_page(&root, 2).unwrap();
        let alone = doc.create_page();
        doc.page_mut(&alone).unwrap().insert("Alone");
        (doc, vec![root, a, b, alone])
    }

    fn cell(col: i64, row: i64) -> Cell {
        Cell { col, row }
    }

    #[test]
    fn notes_start_in_the_tree_layouts_cells() {
        let (doc, ids) = document();
        let cells = cells(&doc);
        assert_eq!(cells[&ids[0]], cell(0, 0));
        assert_eq!(cells[&ids[1]], cell(1, 0));
        assert_eq!(cells[&ids[2]], cell(1, 1));
        assert_eq!(cells[&ids[3]], cell(0, 2));
        assert!(!arranged(&doc));
    }

    #[test]
    fn moving_a_note_keeps_every_cell_and_swaps_with_the_note_there() {
        let (mut doc, ids) = document();
        assert_eq!(move_note(&mut doc, &ids[3], cell(3, 5)), Some(cell(0, 0)));
        assert!(arranged(&doc));
        let cells = cells(&doc);
        assert_eq!(cells[&ids[3]], cell(3, 5));
        assert_eq!(cells[&ids[1]], cell(1, 0), "the others stay");
        assert!(move_note(&mut doc, &ids[1], cell(1, 1)).is_some());
        let cells = super::cells(&doc);
        assert_eq!((cells[&ids[1]], cells[&ids[2]]), (cell(1, 1), cell(1, 0)));
        assert_eq!(
            move_note(&mut doc, &ids[1], cell(1, 1)),
            None,
            "already there"
        );
        // Dropped left of and above everything: the rest move instead.
        let shift = move_note(&mut doc, &ids[1], cell(-2, -1));
        assert_eq!(shift, Some(cell(2, 1)));
        let cells = super::cells(&doc);
        assert_eq!(cells[&ids[1]], cell(0, 0));
        assert_eq!(cells[&ids[0]], cell(2, 1), "the root, shifted too");
        assert_eq!(cells[&ids[2]], cell(3, 1), "and the rest");
    }

    #[test]
    fn moving_a_group_moves_its_notes_with_it() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        let (group_id, _) = add_group(&mut doc, Cell { col: 2, row: 0 }, Cell { col: 3, row: 0 });
        let a = doc.create_page();
        doc.page_mut(&a)
            .unwrap()
            .set_cell(Some(Cell { col: 2, row: 0 }));
        let b = doc.create_page();
        doc.page_mut(&b)
            .unwrap()
            .set_cell(Some(Cell { col: 3, row: 0 }));
        let shift = move_group(&mut doc, &group_id, Cell { col: 0, row: 1 });
        assert!(shift.is_some());
        let group = doc.group(&group_id).unwrap();
        assert_eq!(group.from, Cell { col: 0, row: 1 });
        assert_eq!(group.to, Cell { col: 1, row: 1 });
        let cells = cells(&doc);
        assert_eq!(cells[&a], Cell { col: 0, row: 1 }, "seated note moved");
        assert_eq!(cells[&b], Cell { col: 1, row: 1 });
        assert_eq!(
            cells[&root],
            Cell { col: 0, row: 0 },
            "a note outside the group stays"
        );
        assert_eq!(
            move_group(&mut doc, &group_id, Cell { col: 0, row: 1 }),
            None,
            "no move"
        );
    }

    #[test]
    fn places_put_back_notes_and_groups_but_not_text() {
        let (mut doc, ids) = document();
        let (group, _) = add_group(&mut doc, cell(1, 0), cell(1, 1));
        let before = places(&doc);
        let cells = cells(&doc);
        move_note(&mut doc, &ids[3], cell(4, 4));
        move_group(&mut doc, &group, cell(3, 0));
        doc.page_mut(&ids[0]).unwrap().insert("more");
        restore(&mut doc, &before);
        assert_eq!(super::cells(&doc), cells);
        assert_eq!(doc.group(&group).unwrap().from, cell(1, 0));
        let text = doc.page(&ids[0]).unwrap().buffer().lines().join("\n");
        assert!(text.contains("more"), "text kept");
    }

    #[test]
    fn a_group_takes_along_notes_made_in_it_since() {
        let (mut doc, ids) = document();
        let (group, _) = add_group(&mut doc, cell(0, 0), cell(1, 3));
        // A note made later, still in its tree cell, inside the group.
        let late = doc.create_linked_page(&ids[0], 1).unwrap();
        doc.page_mut(&late).unwrap().insert("Late");
        let before = cells(&doc)[&late];
        assert!(doc.group(&group).unwrap().contains(before));
        let shift = move_group(&mut doc, &group, cell(3, 1)).unwrap();
        let from = doc.group(&group).unwrap().from;
        assert_eq!(from, cell(3 + shift.col, 1 + shift.row));
        let after = cells(&doc)[&late];
        assert_eq!(after, cell(before.col + from.col, before.row + from.row));
    }

    #[test]
    fn adding_a_group_fixes_every_cell_and_moves_with_the_grid() {
        let (mut doc, ids) = document();
        let (id, shift) = add_group(&mut doc, cell(1, 1), cell(0, 0));
        assert_eq!(shift, cell(0, 0));
        assert!(arranged(&doc), "every note keeps its cell");
        let group = &doc.groups()[0];
        assert_eq!(
            (group.id.clone(), group.from, group.to),
            (id, cell(0, 0), cell(1, 1))
        );
        assert!(group.contains(cell(1, 0)) && !group.contains(cell(0, 2)));
        // A note dropped above everything shifts the group with the rest.
        move_note(&mut doc, &ids[3], cell(0, -1));
        let group = &doc.groups()[0];
        assert_eq!((group.from, group.to), (cell(0, 1), cell(1, 2)));
        // A group reaching left of the grid shifts the notes instead.
        let (_, shift) = add_group(&mut doc, cell(-1, 0), cell(-1, 0));
        assert_eq!(shift, cell(1, 0));
        assert_eq!(cells(&doc)[&ids[0]], cell(1, 1));
        assert!(doc.remove_group(&doc.groups()[0].id.clone()));
        assert_eq!(doc.groups().len(), 1);
        assert_eq!(doc.pages().len(), 4, "the notes stay");
    }

    #[test]
    fn a_groups_box_wraps_its_cells_rows_and_columns() {
        let ids: Vec<NodeId> = ["a", "b"].map(NodeId::from).to_vec();
        let cells = HashMap::from([(ids[0].clone(), cell(0, 0)), (ids[1].clone(), cell(1, 1))]);
        let heights = HashMap::from([(&ids[0], 100), (&ids[1], 300)]);
        let group = Group::new(NodeId::from("g"), cell(1, 0), cell(1, 3));
        let rects = group_rects(&[group], &cells, 400, |id| heights[id]);
        let (mx, my) = GROUP_MARGIN;
        let rect = rects[0].1;
        assert_eq!(rect.x, 400 + COLUMN_GAP - mx);
        assert_eq!(rect.width, 400 + 2 * mx);
        assert_eq!(rect.y, -my);
        // Rows 0 to 3: 100 and 300 tall, then two empty rows as tall as
        // the shortest note.
        assert_eq!(rect.height, 100 + 300 + 100 + 100 + 3 * ROW_GAP + 2 * my);
    }

    #[test]
    fn a_new_note_takes_the_first_free_cell_below_its_own() {
        let (mut doc, ids) = document();
        // The note on its own moves down a row, to where a new note's
        // tree cell will be.
        move_note(&mut doc, &ids[3], cell(0, 3));
        let new = doc.create_page();
        doc.page_mut(&new).unwrap().insert("New");
        let cells = cells(&doc);
        assert_eq!(cells[&ids[3]], cell(0, 3));
        assert_eq!(cells[&new], cell(0, 4));
        let all: HashSet<_> = cells.values().collect();
        assert_eq!(all.len(), cells.len(), "no two notes share a cell");
    }

    #[test]
    fn a_table_layouts_rows_are_as_tall_as_their_tallest_note() {
        let ids: Vec<NodeId> = ["a", "b", "c"].map(NodeId::from).to_vec();
        let cells = HashMap::from([
            (ids[0].clone(), cell(0, 0)),
            (ids[1].clone(), cell(1, 0)),
            (ids[2].clone(), cell(1, 2)),
        ]);
        let heights = HashMap::from([(&ids[0], 100), (&ids[1], 300), (&ids[2], 50)]);
        let rects = table_layout(&cells, 400, |id| heights[id]);
        assert_eq!(rects[&ids[1]].x, 400 + COLUMN_GAP);
        assert_eq!(rects[&ids[1]].y, 0);
        // Row 0 is 300 tall; the empty row 1 as short as the shortest note.
        assert_eq!(rects[&ids[2]].y, 300 + ROW_GAP + 50 + ROW_GAP);
        assert_eq!(rects[&ids[2]].height, 50);
    }

    #[test]
    fn arrange_fixes_the_cells_once_and_is_idempotent() {
        let (mut doc, ids) = document();
        assert!(!arranged(&doc));
        arrange(&mut doc);
        assert!(arranged(&doc), "every note keeps its cell now");
        let layout = cells(&doc);
        assert_eq!(layout[&ids[0]], cell(0, 0), "the tree cell");
        arrange(&mut doc);
        assert_eq!(cells(&doc), layout, "a second arrange changes nothing");
        // A note moved by hand keeps its cell through arrange.
        move_note(&mut doc, &ids[3], cell(5, 5));
        let before = cells(&doc);
        arrange(&mut doc);
        assert_eq!(cells(&doc), before);
    }

    #[test]
    fn layout_document_is_the_entry_point_and_arranges_once() {
        let (mut doc, ids) = document();
        assert!(!arranged(&doc));
        layout_document(&mut doc);
        assert!(arranged(&doc), "every note has a cell now");
        let layout = cells(&doc);
        assert_eq!(layout[&ids[0]], cell(0, 0), "the tree cell");
        layout_document(&mut doc);
        assert_eq!(cells(&doc), layout, "running twice changes nothing");
    }

    #[test]
    fn cell_at_finds_the_cell_whose_box_holds_the_point() {
        let ids: Vec<NodeId> = ["a", "b", "c"].map(NodeId::from).to_vec();
        let cells = HashMap::from([
            (ids[0].clone(), cell(0, 0)),
            (ids[1].clone(), cell(1, 0)),
            (ids[2].clone(), cell(1, 2)),
        ]);
        let heights = HashMap::from([(&ids[0], 100), (&ids[1], 300), (&ids[2], 50)]);
        let height = |id: &NodeId| heights[id];
        let at = |x, y| cell_at(&cells, 400, height, Point { x, y });
        assert_eq!(at(0, 0), Some(cell(0, 0)));
        assert_eq!(at(399, 99), Some(cell(0, 0)));
        assert_eq!(at(400 + COLUMN_GAP, 10), Some(cell(1, 0)));
        // Row 2 starts below row 0 (300 tall) and the empty row 1 (as
        // short as the shortest note, 50).
        let rects = table_layout(&cells, 400, height);
        let y2 = rects[&ids[2]].y;
        assert_eq!(y2, 300 + ROW_GAP + 50 + ROW_GAP);
        assert_eq!(at(400 + COLUMN_GAP, y2), Some(cell(1, 2)));
        assert_eq!(at(400 + COLUMN_GAP + 399, y2 + 49), Some(cell(1, 2)));
        // The gaps between notes and columns hold no cell.
        assert_eq!(at(400, 0), None, "the column gap");
        assert_eq!(at(0, 100 + ROW_GAP), None, "the row gap");
        assert_eq!(at(-1, 0), None);
        assert_eq!(at(10_000, 10_000), None);
    }

    #[test]
    fn drop_cell_gives_the_snap_cell_under_the_point() {
        let ids: Vec<NodeId> = ["a", "b"].map(NodeId::from).to_vec();
        let cells = HashMap::from([(ids[0].clone(), cell(0, 0)), (ids[1].clone(), cell(1, 0))]);
        let heights = HashMap::from([(&ids[0], 100), (&ids[1], 100)]);
        let height = |id: &NodeId| heights[id];
        let drop = |x, y| drop_cell(&cells, 400, height, Point { x, y });
        // Over a note's box: its cell, to swap with the note there.
        assert_eq!(drop(10, 10), cell(0, 0));
        assert_eq!(drop(400 + COLUMN_GAP + 10, 10), cell(1, 0));
        // In the column gap: the band bisects it, so the right cell.
        assert_eq!(drop(400 + COLUMN_GAP / 2, 10), cell(1, 0));
        assert_eq!(drop(400 + COLUMN_GAP / 2 - 1, 10), cell(0, 0));
        // Over empty space below: the free cell there, the grid
        // extending down.
        assert_eq!(drop(10, 100 + ROW_GAP + 5), cell(0, 1));
        assert_eq!(drop(400 + COLUMN_GAP + 10, 100 + ROW_GAP + 5), cell(1, 1));
        // In the row gap, above the last row: the band above it.
        assert_eq!(drop(10, 100 + ROW_GAP / 2), cell(0, 1));
        assert_eq!(drop(10, 100 + ROW_GAP / 2 - 1), cell(0, 0));
        // Far out to the right and above: new columns and rows.
        let far = 4 * (400 + COLUMN_GAP) + 200;
        assert_eq!(drop(far, 10), cell(4, 0));
        assert_eq!(drop(10, -1000), cell(0, -5));
        // A taken cell is returned all the same: move_note swaps with it.
        let both = HashMap::from([(ids[0].clone(), cell(0, 0)), (ids[1].clone(), cell(0, 1))]);
        assert_eq!(
            drop_cell(
                &both,
                400,
                height,
                Point {
                    x: 5,
                    y: 100 + ROW_GAP + 5
                }
            ),
            cell(0, 1)
        );
    }

    #[test]
    fn drop_cell_round_trips_against_group_rects_and_joins_groups() {
        let (mut doc, ids) = document();
        let (group, _) = add_group(&mut doc, cell(1, 0), cell(1, 1));
        let cells = cells(&doc);
        let width = 400;
        let heights: HashMap<NodeId, i64> = doc
            .pages()
            .iter()
            .map(|p| (p.id().clone(), 60 + 24 * p.buffer().line_count() as i64))
            .collect();
        let height = |id: &NodeId| heights[id];
        // Every point inside a group's box drops into a cell the group
        // holds, so the new note joins it.
        let (gid, rect) = group_rects(doc.groups(), &cells, width, height)
            .into_iter()
            .find(|(id, _)| *id == group)
            .unwrap();
        assert_eq!(gid, group);
        for x in (rect.x + 1..rect.x + rect.width).step_by(50) {
            for y in (rect.y + 1..rect.y + rect.height).step_by(50) {
                let at = drop_cell(&cells, width, height, Point { x, y });
                assert!(
                    doc.group(&group).unwrap().contains(at),
                    "({x}, {y}) -> {at:?} inside the group"
                );
            }
        }
        // A note placed there joins the group.
        let new = doc.create_page();
        let at = drop_cell(
            &cells,
            width,
            height,
            Point {
                x: rect.x + rect.width / 2,
                y: rect.y + rect.height / 2,
            },
        );
        move_note(&mut doc, &new, at);
        let group = doc.group(&group).unwrap().clone();
        assert!(notes_in_group(&doc, &group).contains(&new));
        assert_eq!(ids.len() + 1, doc.pages().len());
    }

    #[test]
    fn notes_in_group_are_the_notes_seated_in_it() {
        let (mut doc, ids) = document();
        let (group, _) = add_group(&mut doc, cell(1, 0), cell(1, 1));
        let group = doc.group(&group).unwrap().clone();
        assert_eq!(
            notes_in_group(&doc, &group),
            vec![ids[1].clone(), ids[2].clone()]
        );
        // A group moved takes its notes with it.
        move_group(&mut doc, &group.id, cell(3, 3));
        let group = doc.group(&group.id).unwrap().clone();
        assert_eq!(
            notes_in_group(&doc, &group),
            vec![ids[1].clone(), ids[2].clone()]
        );
        // A note moved into the group joins it (swapping with the one there).
        move_note(&mut doc, &ids[0], cell(3, 3));
        let group = doc.group(&group.id).unwrap().clone();
        let seated = notes_in_group(&doc, &group);
        assert!(seated.contains(&ids[0]) && seated.contains(&ids[2]));
        assert!(!seated.contains(&ids[1]), "swapped out of the group");
        assert!(
            notes_in_group(&doc, &Group::new(NodeId::from("g"), cell(9, 9), cell(9, 9))).is_empty()
        );
    }

    #[test]
    fn bounds_cover_every_note_and_group() {
        let (mut doc, ids) = document();
        let (_group, _) = add_group(&mut doc, cell(1, 0), cell(2, 1));
        move_note(&mut doc, &ids[3], cell(4, 3));
        assert_eq!(bounds(&doc), Some((cell(0, 0), cell(4, 3))));
        let mut empty = Document::new();
        assert_eq!(
            bounds(&empty),
            Some((cell(0, 0), cell(0, 0))),
            "its tree cell"
        );
        let id = empty.pages()[0].id().clone();
        empty.delete_page(&id);
        assert_eq!(bounds(&empty), None, "no notes, no groups");
    }

    /// A tiny deterministic PRNG, so property-style tests need no
    /// dependencies and always run the same cases.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn below(&mut self, n: i64) -> i64 {
            (self.next() % n as u64) as i64
        }
    }

    /// A document shaped by `rng`: linked pages, notes moved by hand and
    /// groups added, so the layout API is exercised on arbitrary grids.
    fn random_document(rng: &mut Rng) -> Document {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let mut ids = vec![root];
        for _ in 0..rng.below(6) {
            let from = ids[rng.below(ids.len() as i64) as usize].clone();
            let lines = doc.page(&from).unwrap().buffer().line_count();
            let line = if lines > 2 {
                1 + rng.below(2) as usize
            } else {
                0
            };
            let id = doc.create_linked_page(&from, line).unwrap();
            doc.page_mut(&id).unwrap().insert("Note\nbody");
            ids.push(id);
        }
        for _ in 0..rng.below(8) {
            let id = ids[rng.below(ids.len() as i64) as usize].clone();
            move_note(&mut doc, &id, cell(rng.below(6) - 2, rng.below(6) - 2));
        }
        for _ in 0..rng.below(3) {
            add_group(
                &mut doc,
                cell(rng.below(5) - 1, rng.below(5) - 1),
                cell(rng.below(5) + 1, rng.below(5) + 1),
            );
        }
        doc
    }

    #[test]
    fn the_layout_api_keeps_its_guarantees_on_arbitrary_grids() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..200 {
            let mut doc = random_document(&mut rng);
            // Deterministic: the same document lays out the same twice.
            assert_eq!(cells(&doc), cells(&doc));
            // No overlaps: every note has its own cell.
            let layout = cells(&doc);
            let all: HashSet<_> = layout.values().collect();
            assert_eq!(all.len(), doc.pages().len(), "no two notes share a cell");
            // Idempotent: arranging by hand, then again, changes nothing.
            arrange(&mut doc);
            let arranged = cells(&doc);
            arrange(&mut doc);
            assert_eq!(cells(&doc), arranged, "arrange is idempotent");
            // Bounds cover every note and every group's corners.
            let (first, last) = bounds(&doc).expect("notes exist");
            for c in layout.values().chain(&[first, last]) {
                assert!(first.col <= c.col && c.col <= last.col);
                assert!(first.row <= c.row && c.row <= last.row);
            }
            for group in doc.groups() {
                for corner in [group.from, group.to] {
                    assert!(first.col <= corner.col && corner.col <= last.col);
                    assert!(first.row <= corner.row && corner.row <= last.row);
                }
                // notes_in_group agrees with the group's own contains.
                let seated = notes_in_group(&doc, group);
                for page in doc.pages() {
                    assert_eq!(
                        seated.contains(page.id()),
                        group.contains(layout[page.id()]),
                        "note {} in group {}",
                        page.id(),
                        group.id
                    );
                }
            }
            // cell_at maps the middle of every note's box back to its cell,
            // and a point in no box to None.
            let width = 400;
            let heights: HashMap<&NodeId, i64> = doc
                .pages()
                .iter()
                .map(|p| (p.id(), 60 + 24 * p.buffer().line_count() as i64))
                .collect();
            let height = |id: &NodeId| heights[id];
            let rects = table_layout(&layout, width, height);
            for (id, rect) in &rects {
                let middle = Point {
                    x: rect.x + rect.width / 2,
                    y: rect.y + rect.height / 2,
                };
                assert_eq!(cell_at(&layout, width, height, middle), Some(layout[id]));
            }
            assert_eq!(
                cell_at(
                    &layout,
                    width,
                    height,
                    Point {
                        x: -10_000,
                        y: -10_000
                    }
                ),
                None
            );
        }
    }

    #[test]
    fn the_group_queries_pin_down_the_edge_cases() {
        let (mut doc, ids) = document();
        // A note in no group, an empty group and a single-note group.
        let (empty, _) = add_group(&mut doc, cell(9, 9), cell(9, 9));
        let (solo, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
        let cells = cells(&doc);
        assert!(groups_of(&doc, &ids[1]).is_empty(), "a note in no group");
        assert_eq!(group_at(&doc, cells[&ids[1]]), None);
        assert!(notes_in_group(&doc, &doc.group(&empty).unwrap().clone()).is_empty());
        assert_eq!(
            group_at(&doc, cell(9, 9)).unwrap().id,
            empty,
            "an empty group is still a group"
        );
        assert_eq!(
            notes_in_group(&doc, &doc.group(&solo).unwrap().clone()),
            vec![ids[0].clone()]
        );
        assert_eq!(groups_of(&doc, &ids[0]).len(), 1);
        assert_eq!(group_of(&doc, &ids[0]).as_ref(), Some(&solo));
    }

    #[test]
    fn overlapping_groups_are_all_listed_but_the_last_is_the_topmost() {
        let (mut doc, ids) = document();
        let (first, _) = add_group(&mut doc, cell(0, 0), cell(2, 2));
        let (second, _) = add_group(&mut doc, cell(1, 0), cell(1, 1));
        let at = cell(1, 0);
        let groups = groups_at(&doc, at);
        assert_eq!(
            groups.iter().map(|g| &g.id).collect::<Vec<_>>(),
            [&first, &second],
            "in the order added"
        );
        assert_eq!(
            group_at(&doc, at).unwrap().id,
            second,
            "the last is the topmost"
        );
        assert_eq!(groups_of(&doc, &ids[1]).len(), 2, "the note is in both");
        assert_eq!(group_of(&doc, &ids[1]).as_ref(), Some(&second));
        assert_eq!(group_at(&doc, cell(5, 5)), None, "outside every group");
        // notes_in_group agrees for each of the overlapping boxes.
        let cells = cells(&doc);
        for (group, expected) in [
            (
                &first,
                vec![
                    ids[0].clone(),
                    ids[1].clone(),
                    ids[2].clone(),
                    ids[3].clone(),
                ],
            ),
            (&second, vec![ids[1].clone(), ids[2].clone()]),
        ] {
            let group = doc.group(group).unwrap().clone();
            let seated = notes_in_group(&doc, &group);
            assert_eq!(seated, expected);
            assert!(
                seated.iter().all(|id| group.contains(cells[id])),
                "each seated note is in the box"
            );
        }
    }

    #[test]
    fn merging_needs_an_edge_the_cells_share() {
        let (mut doc, ids) = document();
        assert!(!adjacent(cell(0, 0), cell(0, 0)), "the same cell");
        assert!(!adjacent(cell(0, 0), cell(1, 1)), "diagonal");
        assert!(!adjacent(cell(0, 0), cell(2, 0)), "a gap between");
        assert!(adjacent(cell(0, 0), cell(1, 0)));
        assert!(adjacent(cell(0, 0), cell(0, 1)));
        assert_eq!(merge_cells(&mut doc, cell(0, 0), cell(1, 1)), None);
        assert_eq!(merge_cells(&mut doc, cell(0, 0), cell(0, 0)), None);
        assert_eq!(merge_cells(&mut doc, cell(0, 0), cell(0, 2)), None);
        assert!(!arranged(&doc), "nothing pinned by a failed merge");
        assert!(merge_cells(&mut doc, cell(1, 0), cell(1, 1)).is_some());
        assert!(arranged(&doc), "a merge pins every cell");
        let _ = ids;
    }

    #[test]
    fn merging_side_by_side_cells_folds_the_notes_into_the_merged_column() {
        let (mut doc, ids) = document();
        // ids[1] at (1, 0), ids[2] at (1, 1): merge (0, 0) and (1, 0).
        let merged = merge_cells(&mut doc, cell(0, 0), cell(1, 0)).unwrap();
        assert_eq!(merged, cell(0, 0));
        let layout = cells(&doc);
        assert_eq!(layout[&ids[0]], cell(0, 0), "page order: the root first");
        assert_eq!(layout[&ids[1]], cell(0, 1), "the right note folds below");
        assert_eq!(layout[&ids[2]], cell(1, 1), "outside the union, untouched");
        assert_eq!(layout[&ids[3]], cell(0, 2), "and the fourth");
        let all: HashSet<_> = layout.values().collect();
        assert_eq!(all.len(), layout.len(), "still one note per cell");
        // Merging again changes nothing.
        assert_eq!(
            merge_cells(&mut doc, cell(0, 0), cell(1, 0)),
            Some(cell(0, 0))
        );
        assert_eq!(cells(&doc), layout);
    }

    #[test]
    fn merging_vertically_keeps_the_notes_and_grows_a_single_cell_group() {
        let (mut doc, ids) = document();
        let (group, _) = add_group(&mut doc, cell(1, 1), cell(1, 1));
        doc.set_group_label(&group, Some("Pair".into()));
        // ids[2] at (1, 1): merge (1, 0) and (1, 1).
        let merged = merge_cells(&mut doc, cell(1, 0), cell(1, 1)).unwrap();
        assert_eq!(merged, cell(1, 0));
        let layout = cells(&doc);
        assert_eq!(layout[&ids[1]], cell(1, 0));
        assert_eq!(layout[&ids[2]], cell(1, 1), "already stacked: unchanged");
        let group = doc.group(&group).unwrap();
        assert_eq!((group.from, group.to), (cell(1, 0), cell(1, 1)));
        assert_eq!(group.label.as_deref(), Some("Pair"), "kept");
    }

    #[test]
    fn splitting_a_cell_reverses_a_merge_and_redistributes_by_position() {
        let (mut doc, ids) = document();
        merge_cells(&mut doc, cell(0, 0), cell(1, 0)).unwrap();
        assert_eq!(cells(&doc)[&ids[1]], cell(0, 1), "folded below");
        let pair = split_cell(&mut doc, cell(0, 0), Axis::Horizontal).unwrap();
        assert_eq!(pair, (cell(0, 0), cell(1, 0)));
        let layout = cells(&doc);
        assert_eq!(layout[&ids[0]], cell(0, 0));
        assert_eq!(layout[&ids[1]], cell(1, 0), "back beside it");
        // Splitting again changes nothing.
        assert_eq!(
            split_cell(&mut doc, cell(0, 0), Axis::Horizontal),
            Some((cell(0, 0), cell(1, 0)))
        );
        assert_eq!(cells(&doc), layout);
        // A vertical split of the same cell leaves the stack alone.
        let pair = split_cell(&mut doc, cell(1, 1), Axis::Vertical).unwrap();
        assert_eq!(pair, (cell(1, 1), cell(1, 2)));
        assert_eq!(
            cells(&doc)[&ids[2]],
            cell(1, 1),
            "the note in the cell stays"
        );
    }

    #[test]
    fn splitting_drops_exactly_matching_groups_and_keeps_the_notes() {
        let (mut doc, ids) = document();
        let (solo, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
        let (wide, _) = add_group(&mut doc, cell(0, 0), cell(1, 0));
        let (big, _) = add_group(&mut doc, cell(0, 0), cell(2, 2));
        let pair = split_cell(&mut doc, cell(0, 0), Axis::Horizontal).unwrap();
        assert_eq!(pair, (cell(0, 0), cell(1, 0)));
        let groups: Vec<&NodeId> = doc.groups().iter().map(|g| &g.id).collect();
        assert!(
            !groups.contains(&&solo),
            "a single-cell group on the split cell"
        );
        assert!(
            !groups.contains(&&wide),
            "a group of exactly the two halves"
        );
        assert!(groups.contains(&&big), "a larger box is kept");
        assert_eq!(doc.pages().len(), 4, "the notes stay");
        assert_eq!(
            cells(&doc)[&ids[0]],
            cell(0, 0),
            "the note in the cell stays"
        );
        // A group the split cell sits inside, but larger, is kept.
        let pair = split_cell(&mut doc, cell(1, 0), Axis::Vertical).unwrap();
        assert_eq!(pair, (cell(1, 0), cell(1, 1)));
        assert!(doc.groups().iter().any(|g| g.id == big));
    }

    #[test]
    fn merge_and_split_keep_the_layout_api_s_guarantees_on_arbitrary_grids() {
        let mut rng = Rng(0x1234_5678_9abc_def0);
        for _ in 0..200 {
            let mut doc = random_document(&mut rng);
            let layout = cells(&doc);
            let corners: Vec<Cell> = layout.values().copied().collect();
            let a = corners[rng.below(corners.len() as i64) as usize];
            let axis = if rng.below(2) == 0 {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            let (dx, dy) = match axis {
                Axis::Horizontal => (1, 0),
                Axis::Vertical => (0, 1),
            };
            let b = Cell {
                col: a.col + dx,
                row: a.row + dy,
            };
            if let Some(merged) = merge_cells(&mut doc, a, b) {
                // Still one note per cell, bounds cover everything.
                let layout = cells(&doc);
                let all: HashSet<_> = layout.values().collect();
                assert_eq!(all.len(), doc.pages().len());
                let (first, last) = bounds(&doc).expect("notes exist");
                assert!(first.col <= merged.col && merged.col <= last.col);
                // Splitting the merged cell back keeps the guarantees.
                if let Some((x, _)) = split_cell(&mut doc, merged, axis) {
                    let layout = cells(&doc);
                    let all: HashSet<_> = layout.values().collect();
                    assert_eq!(all.len(), doc.pages().len());
                    assert_eq!(x, merged, "the split keeps the merged cell first");
                }
            }
        }
    }

    #[test]
    fn group_kinds_are_set_through_the_grid_api_and_default_to_freeform() {
        let (mut doc, _ids) = document();
        let (id, _) = add_group(&mut doc, cell(0, 0), cell(1, 1));
        assert_eq!(doc.group(&id).unwrap().kind, GroupKind::Freeform);
        for kind in GroupKind::ALL {
            set_group_kind(&mut doc, &id, kind);
            assert_eq!(doc.group(&id).unwrap().kind, kind);
        }
        // An unknown group is left alone.
        set_group_kind(&mut doc, &NodeId::from("nope"), GroupKind::Row);
        assert_eq!(doc.groups().len(), 1);
        // Names round-trip; an unknown name is the default.
        for kind in GroupKind::ALL {
            assert_eq!(GroupKind::from_name(kind.name().unwrap_or("")), kind);
        }
        assert_eq!(GroupKind::from_name("freeform"), GroupKind::Freeform);
        assert_eq!(GroupKind::from_name("weird"), GroupKind::Freeform);
        assert_eq!(GroupKind::Freeform.name(), None, "left out of the file");
    }

    #[test]
    fn kind_cells_lay_a_groups_notes_out_per_its_kind() {
        let (mut doc, ids) = document();
        // ids[0..3] sit at (0,0), (1,0), (1,1); ids[3] alone at (0,2).
        let (id, _) = add_group(&mut doc, cell(0, 0), cell(1, 1));
        // Freeform: every note at its own cell.
        assert_eq!(kind_cells(&doc), cells(&doc));
        // Row: the group's notes across the box's top, left-to-right by
        // their cell columns.
        set_group_kind(&mut doc, &id, GroupKind::Row);
        let laid = kind_cells(&doc);
        assert_eq!(laid[&ids[0]], cell(0, 0));
        assert_eq!(laid[&ids[1]], cell(1, 0));
        assert_eq!(laid[&ids[2]], cell(0, 1), "wrapped within the box");
        assert_eq!(laid[&ids[3]], cell(0, 2), "outside the group, unmoved");
        // Column: down the box's left, top-to-bottom by their cell rows.
        set_group_kind(&mut doc, &id, GroupKind::Column);
        let laid = kind_cells(&doc);
        assert_eq!(laid[&ids[0]], cell(0, 0));
        assert_eq!(laid[&ids[1]], cell(0, 1));
        assert_eq!(
            laid[&ids[2]],
            cell(1, 0),
            "the third wraps to the next column"
        );
        // Stack: all piled at the box's top left cell, in page order.
        set_group_kind(&mut doc, &id, GroupKind::Stack);
        let laid = kind_cells(&doc);
        assert_eq!(laid[&ids[0]], cell(0, 0));
        assert_eq!(laid[&ids[1]], cell(0, 0));
        assert_eq!(laid[&ids[2]], cell(0, 0));
        assert_eq!(laid[&ids[3]], cell(0, 2));
        // Membership is unchanged whatever the kind.
        let group = doc.group(&id).unwrap().clone();
        assert_eq!(
            notes_in_group(&doc, &group),
            vec![ids[0].clone(), ids[1].clone(), ids[2].clone()]
        );
        // A box too small for its notes leaves the rest at their cells.
        let (small, _) = add_group(&mut doc, cell(5, 5), cell(5, 5));
        set_group_kind(&mut doc, &small, GroupKind::Row);
        let moved = doc.create_page();
        doc.page_mut(&moved).unwrap().set_cell(Some(cell(5, 5)));
        let laid = kind_cells(&doc);
        assert_eq!(laid[&moved], cell(5, 5), "fits the one-cell box");
        let extra = doc.create_page();
        doc.page_mut(&extra).unwrap().set_cell(Some(cell(5, 5)));
        // cells() moves the second one below; it is outside the box and
        // stays put.
        let laid = kind_cells(&doc);
        assert_ne!(laid[&extra], cell(5, 5), "the box holds one, it stays out");
    }

    #[test]
    fn label_and_color_are_set_through_the_grid_api() {
        let (mut doc, _ids) = document();
        let (id, _) = add_group(&mut doc, cell(0, 0), cell(1, 1));
        set_group_label(&mut doc, &id, Some("Plans".into()));
        set_group_color(&mut doc, &id, Some("4".into()));
        let group = doc.group(&id).unwrap();
        assert_eq!(group.label.as_deref(), Some("Plans"));
        assert_eq!(group.color.as_deref(), Some("4"));
        set_group_label(&mut doc, &id, Some("  ".into()));
        set_group_color(&mut doc, &id, None);
        let group = doc.group(&id).unwrap();
        assert_eq!(
            (group.label.as_deref(), group.color.as_deref()),
            (None, None)
        );
        // An unknown group is left alone.
        set_group_label(&mut doc, &NodeId::from("nope"), Some("x".into()));
        assert_eq!(doc.groups().len(), 1);
    }
}
