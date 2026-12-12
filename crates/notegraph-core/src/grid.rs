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
mod tests {
    use super::*;
    use crate::jsoncanvas::NODE_WIDTH;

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
        let rects = group_rects(&[group], &cells, |_| 400, |id| heights[id]);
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
        let new = doc.create_page();
        doc.page_mut(&new).unwrap().insert("New");
        assert_eq!(
            cells(&doc)[&new],
            cell(0, 2),
            "the new note's automatic cell"
        );
        // A note pinned onto that cell keeps it, so the new note goes to
        // the first free cell below.
        doc.page_mut(&ids[3]).unwrap().set_cell(Some(cell(0, 2)));
        let cells = cells(&doc);
        assert_eq!(cells[&ids[3]], cell(0, 2), "the pinned cell is respected");
        assert_eq!(cells[&new], cell(0, 3));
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
        let rects = table_layout(&cells, |_| 400, |id| heights[id]);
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
        assert_eq!(layout[&ids[0]], cell(0, 0), "the automatic cell");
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
        assert_eq!(layout[&ids[0]], cell(0, 0), "the automatic cell");
        layout_document(&mut doc);
        assert_eq!(cells(&doc), layout, "running twice changes nothing");
    }

    #[test]
    fn layout_document_never_touches_already_arranged_notes() {
        let (mut doc, ids) = document();
        // One note arranged by hand, the rest not yet.
        doc.page_mut(&ids[3]).unwrap().set_cell(Some(cell(4, 2)));
        let before = cells(&doc);
        layout_document(&mut doc);
        assert!(arranged(&doc), "the rest are arranged now");
        let after = cells(&doc);
        assert_eq!(
            after[&ids[3]],
            cell(4, 2),
            "the arranged note keeps its cell"
        );
        for id in &ids[..3] {
            assert_eq!(after[id], before[id], "note {id} keeps its cell");
        }
        // A fully arranged document is left exactly as it is.
        let snapshot = cells(&doc);
        layout_document(&mut doc);
        assert_eq!(cells(&doc), snapshot);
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
        let at = |x, y| cell_at(&cells, |_| 400, height, Point { x, y });
        assert_eq!(at(0, 0), Some(cell(0, 0)));
        assert_eq!(at(399, 99), Some(cell(0, 0)));
        assert_eq!(at(400 + COLUMN_GAP, 10), Some(cell(1, 0)));
        // Row 2 starts below row 0 (300 tall) and the empty row 1 (as
        // short as the shortest note, 50).
        let rects = table_layout(&cells, |_| 400, height);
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
    fn a_wider_or_taller_note_widens_its_column_and_heightens_its_row() {
        let ids: Vec<NodeId> = ["a", "b", "c"].map(NodeId::from).to_vec();
        let cells = HashMap::from([
            (ids[0].clone(), cell(0, 0)),
            (ids[1].clone(), cell(1, 0)),
            (ids[2].clone(), cell(0, 1)),
        ]);
        // "a" resized to 900 by 500; the rest 400 by 100.
        let width = |id: &NodeId| if *id == ids[0] { 900 } else { 400 };
        let height = |id: &NodeId| if *id == ids[0] { 500 } else { 100 };
        let rects = table_layout(&cells, width, height);
        assert_eq!(rects[&ids[1]].x, 900 + COLUMN_GAP, "clear of the wide note");
        assert_eq!(rects[&ids[2]].y, 500 + ROW_GAP, "clear of the tall note");
        assert_eq!(metrics(&Document::new(), &rects).overlaps, 0);
        // Pointing goes by the same grid.
        let drop = |x, y| drop_cell(&cells, width, height, Point { x, y });
        assert_eq!(drop(899 + COLUMN_GAP / 2, 10), cell(0, 0));
        assert_eq!(drop(900 + COLUMN_GAP / 2, 10), cell(1, 0));
        assert_eq!(drop(10, 500 + ROW_GAP / 2), cell(0, 1));
        assert_eq!(
            cell_at(&cells, width, height, Point { x: 800, y: 400 }),
            Some(cell(0, 0))
        );
        // Columns past the last are as wide as the narrowest note.
        let grid = grid_layout(&cells, width, height);
        assert_eq!(grid.columns.start(2), 900 + 400 + 2 * COLUMN_GAP);
        assert_eq!(grid.columns.start(3), 900 + 2 * 400 + 3 * COLUMN_GAP);
        assert_eq!(grid.columns.start(-1), -(400 + COLUMN_GAP));
        // A group round the wide column is as wide as it.
        let group = Group::new(NodeId::from("g"), cell(0, 0), cell(0, 1));
        let (mx, _) = GROUP_MARGIN;
        let rect = group_rects(&[group], &cells, width, height)[0].1;
        assert_eq!(rect.width, 900 + 2 * mx);
    }

    #[test]
    fn tracks_find_the_nearest_start_and_the_span_a_range_touches() {
        let ids: Vec<NodeId> = ["a", "b"].map(NodeId::from).to_vec();
        let cells = HashMap::from([(ids[0].clone(), cell(0, 0)), (ids[1].clone(), cell(1, 0))]);
        let width = |id: &NodeId| if *id == ids[0] { 900 } else { 400 };
        let columns = grid_layout(&cells, width, |_| 100).columns;
        let second = (900 + COLUMN_GAP) as f64;
        assert_eq!(columns.nearest_start(0.0), 0);
        assert_eq!(columns.nearest_start(second / 2.0 - 1.0), 0);
        assert_eq!(columns.nearest_start(second / 2.0 + 1.0), 1);
        assert_eq!(columns.nearest_start(-400.0), -1);
        assert_eq!(columns.touching(10.0, 20.0), Some((0, 0)));
        assert_eq!(columns.touching(800.0, second + 10.0), Some((0, 1)));
        assert_eq!(
            columns.touching(901.0, second - 1.0),
            None,
            "within the gap"
        );
    }

    #[test]
    fn drop_cell_gives_the_snap_cell_under_the_point() {
        let ids: Vec<NodeId> = ["a", "b"].map(NodeId::from).to_vec();
        let cells = HashMap::from([(ids[0].clone(), cell(0, 0)), (ids[1].clone(), cell(1, 0))]);
        let heights = HashMap::from([(&ids[0], 100), (&ids[1], 100)]);
        let height = |id: &NodeId| heights[id];
        let drop = |x, y| drop_cell(&cells, |_| 400, height, Point { x, y });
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
                |_| 400,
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
        let width = |_: &NodeId| 400;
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
            let width = |_: &NodeId| 400;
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

    /// A chain of `n` notes, each linked to the one before it.
    fn chain(n: usize) -> Document {
        let mut doc = Document::new();
        let mut prev = doc.pages()[0].id().clone();
        for i in 1..n {
            let next = doc.create_linked_page(&prev, 0).unwrap();
            doc.page_mut(&next)
                .unwrap()
                .insert(&format!("Note {i}\nbody"));
            prev = next;
        }
        doc
    }

    /// A star: the root linked to `n - 1` other notes.
    fn star(n: usize) -> Document {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        for i in 1..n {
            let child = doc.create_linked_page(&root, i % 3).unwrap();
            doc.page_mut(&child)
                .unwrap()
                .insert(&format!("Note {i}\nbody"));
        }
        doc
    }

    /// A dense cluster of `n` notes: each new note links to up to three
    /// notes already there, so the graph is connected and bushy.
    fn dense(n: usize, seed: u64) -> Document {
        let mut rng = Rng(seed);
        let mut doc = Document::new();
        let mut ids = vec![doc.pages()[0].id().clone()];
        for i in 1..n {
            let id = doc.create_page();
            doc.page_mut(&id)
                .unwrap()
                .insert(&format!("Note {i}\nbody"));
            for _ in 0..1 + rng.below(3) {
                let from = ids[rng.below(ids.len() as i64) as usize].clone();
                doc.add_link((&from, 0), (&id, 0), "");
            }
            ids.push(id);
        }
        doc
    }

    /// The benchmark set: synthetic graphs (chain, star, dense cluster)
    /// and the repo's own .canvas files, each as saved and with its
    /// cells cleared (the automatic arrangement then places every note).
    fn benchmark_documents() -> Vec<(String, Document)> {
        let mut out: Vec<(String, Document)> = vec![
            ("chain-16".into(), chain(16)),
            ("star-17".into(), star(17)),
            ("dense-40".into(), dense(40, 0x1234_5678)),
        ];
        let files = [
            (
                "docs/examples/agent-reply.canvas",
                include_str!("../../../docs/examples/agent-reply.canvas"),
            ),
            (
                "agent-worklog.canvas",
                include_str!("../../../agent-worklog.canvas"),
            ),
            (
                "multicanvas.canvas",
                include_str!("../../../multicanvas.canvas"),
            ),
        ];
        for (name, json) in files {
            let canvas = crate::jsoncanvas::Canvas::from_json(json).unwrap();
            // Groups are not shown without a grid, so the unarranged
            // variant drops them too.
            let mut unarranged = canvas.document.clone();
            let ids: Vec<NodeId> = unarranged.pages().iter().map(|p| p.id().clone()).collect();
            for id in ids {
                if let Some(page) = unarranged.page_mut(&id) {
                    page.set_cell(None);
                }
            }
            let groups: Vec<NodeId> = unarranged.groups().iter().map(|g| g.id.clone()).collect();
            for id in groups {
                unarranged.remove_group(&id);
            }
            out.push((format!("{name} (as saved)"), canvas.document.clone()));
            out.push((format!("{name} (unarranged)"), unarranged));
        }
        out
    }

    /// The automatic arrangement of `doc` measured: its cells placed by
    /// [`table_layout`], then [`metrics`].
    fn auto_metrics(doc: &Document) -> (HashMap<NodeId, Cell>, LayoutMetrics) {
        let cells = cells(doc);
        let rects = table_layout(&cells, |_| NODE_WIDTH, |_| 100);
        let measured = metrics(doc, &rects);
        (cells, measured)
    }

    /// Every benchmark document's arrangement meets the thresholds:
    /// no overlaps ever, and link length, aspect ratio and compactness
    /// within the measured bounds (see `bench_layout_metrics`). The
    /// bounds start at the tree layout's values and each improvement to
    /// the automatic packing tightens them.
    #[test]
    fn the_automatic_layout_meets_the_benchmark_thresholds() {
        let thresholds: &[(&str, f64, f64, f64)] = &[
            // name, max link length, max aspect ratio, min compactness
            ("chain-16", 8_400.0, 3.1, 0.99),
            ("star-17", 25_000.0, 3.9, 0.85),
            ("dense-40", 94_000.0, 3.6, 0.94),
            (
                "docs/examples/agent-reply.canvas (as saved)",
                10_996.0,
                3.1,
                0.62,
            ),
            (
                "docs/examples/agent-reply.canvas (unarranged)",
                10_700.0,
                3.2,
                0.99,
            ),
            ("agent-worklog.canvas (as saved)", 55_798.0, 1.2, 0.83),
            ("agent-worklog.canvas (unarranged)", 63_000.0, 1.8, 0.86),
            ("multicanvas.canvas (as saved)", 43_447.0, 9.8, 0.54),
            ("multicanvas.canvas (unarranged)", 45_600.0, 3.1, 0.71),
        ];
        let docs = benchmark_documents();
        for (name, max_link_length, max_aspect, min_compactness) in thresholds {
            let (_, doc) = docs.iter().find(|(n, _)| n == name).unwrap();
            let (_, m) = auto_metrics(doc);
            assert_eq!(m.overlaps, 0, "{name}: no overlapping notes");
            assert!(
                m.link_length <= *max_link_length * 1.01,
                "{name}: link length {:.0} <= {max_link_length}",
                m.link_length
            );
            assert!(
                m.aspect_ratio <= *max_aspect,
                "{name}: aspect {:.2} <= {max_aspect}",
                m.aspect_ratio
            );
            assert!(
                m.compactness >= *min_compactness,
                "{name}: compactness {:.2} >= {min_compactness}",
                m.compactness
            );
        }
    }

    /// Prints the benchmark table and a 500-note timing, for the
    /// measurements noted in `docs/PERFORMANCE.md`:
    /// `cargo test -p notegraph-core bench_layout -- --ignored --nocapture`
    #[test]
    #[ignore = "prints the benchmark table"]
    fn bench_layout_metrics() {
        for (name, doc) in benchmark_documents() {
            let start = std::time::Instant::now();
            let (_, m) = auto_metrics(&doc);
            println!(
                "{name}: notes={} links={} overlaps={} link_length={:.0} aspect={:.2} compactness={:.2} in {:?}",
                doc.pages().len(),
                doc.links().len(),
                m.overlaps,
                m.link_length,
                m.aspect_ratio,
                m.compactness,
                start.elapsed()
            );
        }
        let big = dense(500, 0xbeef);
        let start = std::time::Instant::now();
        let (_, m) = auto_metrics(&big);
        println!(
            "dense-500: notes={} links={} overlaps={} link_length={:.0} aspect={:.2} compactness={:.2} in {:?}",
            big.pages().len(),
            big.links().len(),
            m.overlaps,
            m.link_length,
            m.aspect_ratio,
            m.compactness,
            start.elapsed()
        );
    }

    #[test]
    fn places_capture_and_restore_resized_dimensions() {
        let (mut doc, ids) = document();
        doc.page_mut(&ids[0]).unwrap().set_cell(Some(cell(0, 0)));
        doc.page_mut(&ids[1])
            .unwrap()
            .set_dimensions(Some((900, 300)));
        let before = places(&doc);
        assert_eq!(before.dimensions_of(&ids[1]), Some((900, 300)));
        assert_eq!(before.dimensions_of(&ids[0]), None);
        doc.page_mut(&ids[1])
            .unwrap()
            .set_dimensions(Some((400, 200)));
        doc.page_mut(&ids[0])
            .unwrap()
            .set_dimensions(Some((640, 400)));
        restore(&mut doc, &before);
        assert_eq!(doc.page(&ids[1]).unwrap().dimensions(), Some((900, 300)));
        assert_eq!(doc.page(&ids[0]).unwrap().dimensions(), None, "cleared");
    }
}
