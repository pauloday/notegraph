//! Several canvas files side by side: a canvas links other canvas files,
//! and the map lays them out as vertical strips next to each other, from
//! which notes and groups can be dragged from one canvas into another.
//!
//! The file format additions, all optional:
//! - top-level `"canvases"`: `{"id": ..., "file": ...}` entries, the linked
//!   canvas files (paths relative to this file);
//! - top-level `"link_edges"`: links that bridge two canvases, as
//!   `{"id", "from": {"file", "note", "line"}, "to": {...}, "label"}`,
//!   `file` being the full path of the canvas file the note is in. They
//!   live in their own array, in both files, so other programs never see
//!   them as ordinary edges: to them the bridged link simply disappeared
//!   with the moved note. (Older files named the canvas by its link id in
//!   `canvas`; that is read as the path.)
//!
//! Strips: every canvas is a strip of grid columns, unbounded up and
//! down, the open file's first and then each linked canvas. A strip's
//! border lies [`MARGIN_COLUMNS`] free columns past its last note or
//! group, and the next canvas's notes start as many columns past the
//! border, so the border moves as notes do and a note dropped near it
//! pushes it out.

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::document::Document;
use crate::grid::{self, Cell};
use crate::id::NodeId;
use crate::jsoncanvas::Canvas;

/// Free grid columns between a canvas's notes and its border.
pub const MARGIN_COLUMNS: i64 = 3;

/// A canvas file linked to this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasLink {
    pub id: NodeId,
    /// The canvas file's path, relative to this file's.
    pub file: String,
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

/// A link that bridges two canvases, kept in both files' `link_edges`
/// arrays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEdge {
    pub id: String,
    pub from: LinkEnd,
    pub to: LinkEnd,
    pub label: String,
}

impl CanvasLink {
    pub fn to_value(&self) -> Value {
        json!({ "id": self.id.as_str(), "file": self.file })
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            id: NodeId::from(value.get("id")?.as_str()?),
            file: value.get("file")?.as_str()?.to_owned(),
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

/// Parses the top-level `canvases` and `link_edges` a JSON Canvas file may
/// carry, discarding a `color` if an older file had one, and leaves the
/// rest of the object alone.
pub fn take_multicanvas(
    top: &mut serde_json::Map<String, Value>,
) -> (Vec<CanvasLink>, Vec<LinkEdge>) {
    top.remove("color");
    let canvases = match top.remove("canvases") {
        Some(Value::Array(list)) => list.iter().filter_map(CanvasLink::from_value).collect(),
        _ => Vec::new(),
    };
    let link_edges = match top.remove("link_edges") {
        Some(Value::Array(list)) => list.iter().filter_map(LinkEdge::from_value).collect(),
        _ => Vec::new(),
    };
    (canvases, link_edges)
}

/// Writes the multicanvas fields back into the top-level object.
pub fn put_multicanvas(
    top: &mut serde_json::Map<String, Value>,
    canvases: &[CanvasLink],
    link_edges: &[LinkEdge],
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
}

/// How many grid columns `document`'s notes and groups take, from column
/// 0: one past the last used, at least 1.
pub fn columns(document: &Document) -> i64 {
    let notes = grid::cells(document).into_values().map(|c| c.col);
    let groups = document.groups().iter().map(|g| g.to.col);
    notes.chain(groups).max().map_or(1, |last| last + 1).max(1)
}

/// One canvas's strip of grid columns, counted from the first canvas's
/// column 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strip {
    /// The canvas's own column 0.
    pub start: i64,
    /// The column just right of its left border; `None` for the first
    /// strip, which goes on for ever to the left.
    pub left: Option<i64>,
    /// The column just right of its right border, where the next strip
    /// begins; `None` for the last, which goes on for ever to the right.
    pub right: Option<i64>,
}

impl Strip {
    /// Whether column `col` lies in this strip.
    pub fn holds(&self, col: i64) -> bool {
        self.left.is_none_or(|l| col >= l) && self.right.is_none_or(|r| col < r)
    }
}

/// The strips of canvases `widths` columns wide (see [`columns`]), side
/// by side: each border [`MARGIN_COLUMNS`] past one canvas's last column,
/// and the next canvas's column 0 as far past the border.
pub fn strips(widths: &[i64]) -> Vec<Strip> {
    let mut out = Vec::with_capacity(widths.len());
    let mut left = None;
    for (i, width) in widths.iter().enumerate() {
        let start = left.map_or(0, |l| l + MARGIN_COLUMNS);
        let last = i + 1 == widths.len();
        let right = (!last).then_some(start + width.max(&1) + MARGIN_COLUMNS);
        out.push(Strip { start, left, right });
        left = right;
    }
    out
}

/// The strip holding column `col`, by index.
pub fn strip_at(strips: &[Strip], col: i64) -> Option<usize> {
    strips.iter().position(|s| s.holds(col))
}

/// What is moved from one canvas to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moving<'a> {
    /// A note, alone.
    Note(&'a NodeId),
    /// A group, with every note seated in its cells.
    Group(&'a NodeId),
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
/// is recorded as a [`LinkEdge`] in both files. An inter-canvas link
/// whose two notes are now in `dst` becomes an ordinary link again, and
/// one that followed a moved note to `dst` is moved to `dst`'s list. A
/// note dropped on a taken cell goes to the first free one below it.
///
/// Returns `None`, changing nothing, if there is no such note or group,
/// `dst` already has a note with a moved id, or a group's cells in `dst`
/// would cover a note or another group there.
pub fn move_between(
    src: &mut Canvas,
    src_file: &str,
    dst: &mut Canvas,
    dst_file: &str,
    what: Moving,
    to: Cell,
) -> Option<Moved> {
    grid::pin(&mut src.document);
    let cells = grid::cells(&src.document);
    let (pages, group, anchor) = match what {
        Moving::Note(page) => (vec![page.clone()], None, *cells.get(page)?),
        Moving::Group(id) => {
            let group = src.document.group(id)?.clone();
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
        return None;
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
            return None;
        }
    }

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

    // The inter-canvas links both files keep.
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

    Some(Moved {
        notes,
        bridged,
        restored,
        src_shift: grid::normalize(&mut src.document),
        dst_shift: grid::normalize(&mut dst.document),
    })
}

/// The inter-canvas links of `edges` canvas file `file` keeps: those
/// with an end in it, and those it `had` that name neither of the two
/// canvases a move was between (`moved`), which are not this module's to
/// drop.
fn kept_in(edges: &[LinkEdge], file: &str, had: &[LinkEdge], moved: [&str; 2]) -> Vec<LinkEdge> {
    let foreign =
        |e: &LinkEdge| had.iter().any(|h| h.id == e.id) && !moved.iter().any(|f| e.touches_file(f));
    edges
        .iter()
        .filter(|e| e.touches_file(file) || foreign(e))
        .cloned()
        .collect()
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

    #[test]
    fn strips_leave_three_free_columns_each_side_of_a_border() {
        let s = strips(&[2, 1, 4]);
        assert_eq!(
            s[0],
            Strip {
                start: 0,
                left: None,
                right: Some(5)
            }
        );
        assert_eq!(
            s[1],
            Strip {
                start: 8,
                left: Some(5),
                right: Some(12)
            }
        );
        assert_eq!(
            s[2],
            Strip {
                start: 15,
                left: Some(12),
                right: None
            }
        );
        assert_eq!(strip_at(&s, -40), Some(0), "the first goes on to the left");
        assert_eq!(strip_at(&s, 4), Some(0));
        assert_eq!(strip_at(&s, 5), Some(1));
        assert_eq!(strip_at(&s, 11), Some(1));
        assert_eq!(strip_at(&s, 400), Some(2), "the last goes on to the right");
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
    fn moving_a_note_bridges_its_links_in_both_files_by_full_path() {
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
        assert_eq!(a.link_edges, moved.bridged, "recorded in the source");
        assert_eq!(b.link_edges, moved.bridged, "and in the target");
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
        assert!(
            retarget(&mut a.link_edges, std::slice::from_ref(&child), B, C),
            "a's copy follows"
        );
        assert_eq!(a.link_edges, c.link_edges);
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
        assert!(move_between(&mut a, A, &mut b, B, Moving::Group(&group), origin()).is_none());
        assert!(a.document.group(&group).is_some());
        assert_eq!(a.document.pages().len(), before.document.pages().len());
    }

    #[test]
    fn multicanvas_fields_round_trip_through_json() {
        let (mut canvas, ..) = canvas_with_note();
        canvas.canvases = vec![CanvasLink {
            id: NodeId::from("abc123"),
            file: "other.canvas".into(),
        }];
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
