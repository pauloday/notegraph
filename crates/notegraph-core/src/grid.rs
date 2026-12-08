//! The grid notes are arranged on by hand.
//!
//! Every note has a [`Cell`]: a column and a row. Until a note is moved,
//! notes take the cells of the tree layout (see
//! [`crate::jsoncanvas::layout`]), each note one row. Moving a note gives
//! every note its current cell, so nothing is rearranged again; a note
//! moved onto another swaps places with it. Notes made later go to their
//! tree cell, or the first free one below it in its column.

use std::collections::{HashMap, HashSet};

use crate::document::Document;
use crate::id::NodeId;
use crate::jsoncanvas::{tree_cells, Rect, COLUMN_GAP, ROW_GAP};

/// A place on the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell {
    pub col: i64,
    pub row: i64,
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
    let shift = Cell {
        col: -cells.values().map(|c| c.col).min().unwrap_or(0),
        row: -cells.values().map(|c| c.row).min().unwrap_or(0),
    };
    for (id, cell) in &cells {
        if let Some(p) = document.page_mut(id) {
            p.set_cell(Some(Cell {
                col: cell.col + shift.col,
                row: cell.row + shift.row,
            }));
        }
    }
    Some(shift)
}

/// Notes `width` wide placed at `cells`, columns [`COLUMN_GAP`] apart and
/// rows [`ROW_GAP`] apart, each row as tall as its tallest note by
/// `height` (an empty row as the shortest note).
pub fn table_layout(
    cells: &HashMap<NodeId, Cell>,
    width: i64,
    height: impl Fn(&NodeId) -> i64,
) -> HashMap<NodeId, Rect> {
    let mut rows: HashMap<i64, i64> = HashMap::new();
    for (id, cell) in cells {
        let h = rows.entry(cell.row).or_default();
        *h = (*h).max(height(id));
    }
    let empty = cells.keys().map(&height).min().unwrap_or(0);
    let last = rows.keys().copied().max().unwrap_or(0);
    let mut tops = Vec::new();
    let mut y = 0;
    for row in 0..=last {
        tops.push(y);
        y += rows.get(&row).copied().unwrap_or(empty) + ROW_GAP;
    }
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
