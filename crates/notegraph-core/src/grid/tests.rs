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
fn resizing_a_group_keeps_its_corner_and_changes_its_notes() {
    let (mut doc, ids) = document();
    let (id, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
    let group = doc.group(&id).unwrap().clone();
    assert_eq!(notes_in_group(&doc, &group), vec![ids[0].clone()]);
    // Grown over the notes beside and below it: they join it.
    assert!(resize_group(&mut doc, &id, cell(1, 2)));
    let group = doc.group(&id).unwrap().clone();
    assert_eq!((group.from, group.to), (cell(0, 0), cell(1, 2)));
    let mut seated = notes_in_group(&doc, &group);
    seated.sort();
    let mut all = ids.clone();
    all.sort();
    assert_eq!(seated, all);
    // Shrunk past its corner: one cell, and the notes stay where they are.
    let before = cells(&doc);
    assert!(resize_group(&mut doc, &id, cell(-3, -1)));
    let group = doc.group(&id).unwrap().clone();
    assert_eq!((group.from, group.to), (cell(0, 0), cell(0, 0)));
    assert_eq!(cells(&doc), before);
    assert!(!resize_group(&mut doc, &id, cell(0, 0)), "unchanged");
    assert!(!resize_group(&mut doc, &NodeId::generate(), cell(2, 2)));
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
            include_str!("../../../../docs/examples/agent-reply.canvas"),
        ),
        (
            "agent-worklog.canvas",
            include_str!("../../../../agent-worklog.canvas"),
        ),
        (
            "multicanvas.canvas",
            include_str!("../../../../multicanvas.canvas"),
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
        // Remeasured when the worked example was redone (14 notes, 23
        // links, up from 10 and 14).
        (
            "docs/examples/agent-reply.canvas (as saved)",
            17_784.0,
            2.4,
            0.99,
        ),
        (
            "docs/examples/agent-reply.canvas (unarranged)",
            25_002.0,
            3.1,
            0.87,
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

/// A note titled `title` at `at`, with a cell of its own.
fn note_at(doc: &mut Document, title: &str, at: Cell) -> NodeId {
    let id = doc.create_page();
    let page = doc.page_mut(&id).unwrap();
    page.insert(title);
    page.set_cell(Some(at));
    id
}

/// A titled source note at (0, 0) and nothing else.
fn source_doc() -> (Document, NodeId) {
    let mut doc = Document::new();
    let root = doc.pages()[0].id().clone();
    let page = doc.page_mut(&root).unwrap();
    page.insert("Source\none");
    page.set_cell(Some(cell(0, 0)));
    (doc, root)
}

fn groups_holding(doc: &Document, id: &NodeId) -> Vec<NodeId> {
    groups_of(doc, id)
        .into_iter()
        .map(|g| g.id.clone())
        .collect()
}

#[test]
fn a_linked_note_takes_the_free_cell_nearest_its_source_in_its_group() {
    let (mut doc, root) = source_doc();
    note_at(&mut doc, "Below", cell(0, 1));
    let (group, _) = add_group(&mut doc, cell(0, 0), cell(1, 1));
    let new = doc.create_linked_page(&root, 1).unwrap();
    assert_eq!(cells(&doc)[&new], cell(1, 0), "right of the source");
    assert_eq!(groups_holding(&doc, &new), vec![group.clone()]);
    let g = doc.group(&group).unwrap();
    assert_eq!((g.from, g.to), (cell(0, 0), cell(1, 1)), "not grown");
}

#[test]
fn a_full_group_grows_a_column_while_narrow_then_a_row() {
    let (mut doc, root) = source_doc();
    let (group, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
    let mut made = Vec::new();
    for _ in 0..4 {
        made.push(doc.create_linked_page(&root, 1).unwrap());
    }
    let seated: Vec<Cell> = made.iter().map(|id| cells(&doc)[id]).collect();
    assert_eq!(seated, vec![cell(1, 0), cell(2, 0), cell(0, 1), cell(1, 1)]);
    let g = doc.group(&group).unwrap();
    assert_eq!((g.from, g.to), (cell(0, 0), cell(2, 1)));
    for id in &made {
        assert_eq!(groups_holding(&doc, id), vec![group.clone()]);
    }
}

#[test]
fn a_linked_note_joins_every_group_of_its_source_and_no_other() {
    let (mut doc, root) = source_doc();
    note_at(&mut doc, "Beside", cell(1, 0));
    note_at(&mut doc, "Far", cell(3, 0));
    let (outer, _) = add_group(&mut doc, cell(0, 0), cell(3, 0));
    let (inner, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
    let (other, _) = add_group(&mut doc, cell(2, 0), cell(2, 0));
    let new = doc.create_linked_page(&root, 1).unwrap();
    // (2, 0) is free but in another group: the inner one grows down
    // instead, the outer one with it.
    assert_eq!(cells(&doc)[&new], cell(0, 1));
    assert_eq!(
        groups_holding(&doc, &new),
        vec![outer.clone(), inner.clone()]
    );
    assert_eq!(doc.group(&outer).unwrap().to, cell(3, 1));
    assert_eq!(doc.group(&inner).unwrap().to, cell(0, 1));
    let o = doc.group(&other).unwrap();
    assert_eq!((o.from, o.to), (cell(2, 0), cell(2, 0)), "untouched");
}

#[test]
fn with_no_room_to_grow_a_column_is_inserted_beside_the_group() {
    let (mut doc, root) = source_doc();
    let right = note_at(&mut doc, "Right", cell(1, 0));
    let below = note_at(&mut doc, "Below", cell(0, 1));
    let (group, _) = add_group(&mut doc, cell(0, 0), cell(0, 0));
    let (across, _) = add_group(&mut doc, cell(0, 1), cell(1, 1));
    let new = doc.create_linked_page(&root, 1).unwrap();
    assert_eq!(cells(&doc)[&new], cell(1, 0));
    assert_eq!(cells(&doc)[&right], cell(2, 0), "pushed right");
    assert_eq!(cells(&doc)[&below], cell(0, 1), "left of the column, kept");
    assert_eq!(groups_holding(&doc, &new), vec![group.clone()]);
    assert_eq!(doc.group(&group).unwrap().to, cell(1, 0));
    let a = doc.group(&across).unwrap();
    assert_eq!(
        (a.from, a.to),
        (cell(0, 1), cell(2, 1)),
        "widened across it"
    );
}

#[test]
fn a_linked_note_of_an_ungrouped_note_is_placed_as_before() {
    let (mut doc, ids) = document();
    assert!(!arranged(&doc));
    let new = doc.create_linked_page(&ids[0], 1).unwrap();
    assert!(!arranged(&doc), "no cell fixed");
    assert!(doc.page(&new).unwrap().cell().is_none());
}

#[test]
fn an_extracted_linked_paragraph_lands_in_its_sources_group() {
    let (mut doc, root) = source_doc();
    note_at(&mut doc, "Right", cell(1, 0));
    let (group, _) = add_group(&mut doc, cell(0, 0), cell(1, 0));
    let key = doc.page(&root).unwrap().key(1);
    let linked = doc.extract_paragraph(&root, key, true).unwrap();
    assert_eq!(groups_holding(&doc, &linked), vec![group.clone()]);
    let unlinked_key = {
        let page = doc.page_mut(&root).unwrap();
        page.set_cursor(crate::buffer::Cursor { line: 0, col: 6 });
        page.insert("\nmore");
        page.key(1)
    };
    let unlinked = doc.extract_paragraph(&root, unlinked_key, false).unwrap();
    assert!(groups_holding(&doc, &unlinked).is_empty());
}
