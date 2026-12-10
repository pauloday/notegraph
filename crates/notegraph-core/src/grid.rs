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

/// The group note `page` is seated in, the last (topmost) if several.
pub fn group_of(document: &Document, page: &NodeId) -> Option<NodeId> {
    let cell = *cells(document).get(page)?;
    let group = document.groups().iter().rev().find(|g| g.contains(cell))?;
    Some(group.id.clone())
}

/// Whether notes have been arranged by hand: any note has a cell of its
/// own.
pub fn arranged(document: &Document) -> bool {
    document.pages().iter().any(|p| p.cell().is_some())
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
}
