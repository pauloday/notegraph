//! The scratch pad: one canvas file for quick notes, the same whichever
//! notes file is open. A note is jotted into it from anywhere (the
//! scratch key, or `notegraph scratch`), stamped with the time and
//! linked to the note or paragraph that was focused, and later dragged
//! out into the canvas it belongs to.
//!
//! The scratch file is an ordinary canvas file. Each scratch note's link
//! back is an inter-canvas link kept only in the scratch file (see
//! [`crate::multicanvas`]), and the canvas it points into is linked from
//! the scratch file's `canvases`, so opening the scratch file on its own
//! shows every canvas a scratch note still points into. A canvas no
//! scratch link points into any more is unlinked again
//! ([`prune_canvases`]).
//!
//! With the `scratch_group` setting on, scratch notes go into a group of
//! the file opened instead ([`add_to_group`]): the group marked
//! [`Group::scratch`], made when there is none and grown as notes are
//! added. It is otherwise an ordinary group, renamed, resized or emptied
//! by hand like any.
//!
//! The frontend decides where the file lives and supplies the time and
//! the local time zone's offset; nothing here touches the disk.

use std::time::{SystemTime, UNIX_EPOCH};

use std::collections::HashSet;

use crate::cli;
use crate::document::Document;
use crate::grid::{self, Cell, Group, GroupKind};
use crate::id::NodeId;
use crate::jsoncanvas::Canvas;
use crate::multicanvas::{CanvasLink, LinkEdge, LinkEnd};
use crate::page::Page;

/// The scratch file's name when no `scratch_file` setting names one, in
/// the app's data folder. It is also the file notegraph opens when given
/// none.
pub const DEFAULT_FILE_NAME: &str = "scratch.canvas";

/// Columns a scratch pad fills before starting a new row, at least.
pub const MIN_COLUMNS: i64 = 3;

/// `time` as a scratch note stamps it, `offset` seconds east of UTC (the
/// local time zone's): `mm-dd-yyyy HH:MM`, such as `12-12-2026 15:22`.
pub fn timestamp(time: SystemTime, offset: i64) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
        + offset;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (year, month, day) = crate::log::civil_from_days(days);
    format!(
        "{month:02}-{day:02}-{year:04} {:02}:{:02}",
        rest / 3600,
        rest / 60 % 60
    )
}

/// Reads a UTC offset as `date +%z` prints it (`-0600`, `+0530`) into
/// seconds east of UTC.
pub fn parse_offset(text: &str) -> Option<i64> {
    let text = text.trim();
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// The next free cell of the scratch pad's grid: reading its rows left to
/// right from the top, the first cell with no note and no group in it,
/// over the grid's width or [`MIN_COLUMNS`], whichever is more.
pub fn next_free_cell(canvas: &Canvas) -> Cell {
    let document = &canvas.document;
    let Some((first, last)) = grid::bounds(document) else {
        return Cell { col: 0, row: 0 };
    };
    let taken: std::collections::HashSet<Cell> = grid::cells(document).into_values().collect();
    let width = (last.col - first.col + 1).max(MIN_COLUMNS);
    let free = |cell: Cell| !taken.contains(&cell) && grid::group_at(document, cell).is_none();
    for row in first.row..=last.row + 1 {
        for col in first.col..first.col + width {
            let cell = Cell { col, row };
            if free(cell) {
                return cell;
            }
        }
    }
    Cell {
        col: first.col,
        row: last.row + 2,
    }
}

/// Adds a note titled `title` with `paragraphs` to the scratch pad, in
/// its next free cell ([`next_free_cell`]), the notes already there
/// keeping theirs. Empty notes, which are never saved (a fresh file's
/// blank page), are dropped first so they take no cell. Returns its id.
pub fn add_note(canvas: &mut Canvas, title: &str, paragraphs: Vec<String>) -> NodeId {
    let empty: Vec<NodeId> = canvas
        .document
        .pages()
        .iter()
        .filter(|p| p.is_empty())
        .map(|p| p.id().clone())
        .collect();
    for id in &empty {
        canvas.document.delete_page(id);
    }
    let cell = next_free_cell(canvas);
    grid::pin(&mut canvas.document);
    let id = NodeId::generate();
    let mut page = Page::from_parts(id.clone(), title.to_owned(), paragraphs);
    page.set_cell(Some(cell));
    canvas.document.add_page(page);
    id
}

/// The label the scratch group is made with.
pub const GROUP_LABEL: &str = "Scratch";

/// The scratch group of `document`: the box scratch notes go in while
/// the `scratch_group` setting is on, if there is one.
pub fn group(document: &Document) -> Option<&Group> {
    document.groups().iter().find(|g| g.scratch)
}

/// Adds a note titled `title` with `paragraphs` to the scratch group
/// ([`group`]), returning its id. With no scratch group, one labelled
/// [`GROUP_LABEL`] is made round the note, in the nearest blank space a
/// cell right of `near` (else of the grid's top left), as `notegraph
/// group add` makes one. Otherwise the note takes the group's first free
/// cell, its rows read left to right; when none is free the group grows,
/// by a column while narrower than [`MIN_COLUMNS`], else by a row, and if
/// the grown box would cover other notes or come within a cell of another
/// group it moves, with its notes, to the nearest blank space.
pub fn add_to_group(
    document: &mut Document,
    title: &str,
    paragraphs: Vec<String>,
    near: Option<&NodeId>,
) -> NodeId {
    grid::pin(document);
    let id = NodeId::generate();
    let mut page = Page::from_parts(id.clone(), title.to_owned(), paragraphs);
    let Some(scratch) = group(document).cloned() else {
        let target = near
            .and_then(|n| document.page(n))
            .and_then(Page::cell)
            .map_or(Cell { col: 0, row: 0 }, |c| Cell {
                col: c.col + 1,
                row: c.row,
            });
        page.set_cell(Some(cli::free_cell_near(document, target)));
        document.add_page(page);
        let made = cli::add_group(
            document,
            std::slice::from_ref(&id),
            GROUP_LABEL,
            None,
            GroupKind::Freeform,
            near,
        )
        .expect("one note to group");
        if let Some(g) = document.groups_mut().iter_mut().find(|g| g.id == made) {
            g.scratch = true;
        }
        return id;
    };
    let cells = grid::cells(document);
    let taken: HashSet<Cell> = cells.values().copied().collect();
    let free = (scratch.from.row..=scratch.to.row)
        .flat_map(|row| (scratch.from.col..=scratch.to.col).map(move |col| Cell { col, row }))
        .find(|&c| {
            !taken.contains(&c) && grid::group_at(document, c).is_some_and(|g| g.id == scratch.id)
        });
    if let Some(cell) = free {
        page.set_cell(Some(cell));
        document.add_page(page);
        return id;
    }
    let width = scratch.to.col - scratch.from.col + 1;
    let height = scratch.to.row - scratch.from.row + 1;
    let (width, height, new) = if width < MIN_COLUMNS {
        (width + 1, height, Cell { col: width, row: 0 })
    } else {
        (
            width,
            height + 1,
            Cell {
                col: 0,
                row: height,
            },
        )
    };
    let members: Vec<NodeId> = cells
        .iter()
        .filter(|(_, c)| scratch.contains(**c))
        .map(|(id, _)| id.clone())
        .collect();
    let blocked: HashSet<Cell> = cells
        .iter()
        .filter(|(id, _)| !members.contains(id))
        .map(|(_, c)| *c)
        .collect();
    let at = cli::blank_rect(
        document,
        width,
        height,
        scratch.from,
        &blocked,
        Some(&scratch.id),
    );
    let delta = Cell {
        col: at.col - scratch.from.col,
        row: at.row - scratch.from.row,
    };
    for member in &members {
        let cell = cells[member];
        if let Some(p) = document.page_mut(member) {
            p.set_cell(Some(Cell {
                col: cell.col + delta.col,
                row: cell.row + delta.row,
            }));
        }
    }
    if let Some(g) = document
        .groups_mut()
        .iter_mut()
        .find(|g| g.id == scratch.id)
    {
        g.from = at;
        g.to = Cell {
            col: at.col + width - 1,
            row: at.row + height - 1,
        };
    }
    page.set_cell(Some(Cell {
        col: at.col + new.col,
        row: at.row + new.row,
    }));
    document.add_page(page);
    grid::normalize(document);
    id
}

/// The title and paragraphs of a note made of `text` (as `notegraph
/// scratch TEXT` gets it): its first line is the title, each further
/// line a paragraph, and `stamp` the last paragraph.
pub fn text_note(text: &str, stamp: &str) -> (String, Vec<String>) {
    let mut lines = text.trim_end().lines();
    let title = lines.next().unwrap_or_default().to_owned();
    let mut paragraphs: Vec<String> = lines.map(str::to_owned).collect();
    paragraphs.push(stamp.to_owned());
    (title, paragraphs)
}

/// Links scratch note `note` (in the scratch file, at full path
/// `scratch_path`) as a whole to `source`, a note or paragraph of
/// another canvas file: an inter-canvas link kept in the scratch file
/// only. That canvas is linked from the scratch file too, as
/// `source_file` (its path as the scratch file's `canvases` name it:
/// from the scratch file's folder, or in full), unless it already is or
/// is the scratch file itself.
pub fn link_source(
    canvas: &mut Canvas,
    scratch_path: &str,
    note: &NodeId,
    source: LinkEnd,
    source_file: &str,
) {
    if source.file == scratch_path {
        return;
    }
    canvas.link_edges.push(LinkEdge {
        id: format!("x{}", NodeId::generate().as_str()),
        from: LinkEnd {
            file: scratch_path.to_owned(),
            note: note.clone(),
            line: 0,
        },
        to: source,
        label: String::new(),
    });
    if !canvas.canvases.iter().any(|c| c.file == source_file) {
        canvas.canvases.push(CanvasLink {
            id: NodeId::generate(),
            file: source_file.to_owned(),
            scratch: true,
        });
    }
}

/// Whether scratch note `page` is as it was made, stamped `stamp`:
/// nothing typed in its title and no paragraph but empty ones and the
/// stamp.
pub fn is_untouched(page: &Page, stamp: &str) -> bool {
    page.title().trim().is_empty()
        && page
            .paragraphs()
            .all(|p| p.trim().is_empty() || p.trim() == stamp)
}

/// Removes scratch note `note` and the inter-canvas links from it, as if
/// it was never made. Returns whether it was there.
pub fn discard_note(canvas: &mut Canvas, note: &NodeId) -> bool {
    let had = canvas.document.delete_page(note);
    canvas
        .link_edges
        .retain(|e| e.from.note != *note && e.to.note != *note);
    canvas.open.retain(|id| id != note);
    canvas.edited.retain(|id| id != note);
    had
}

/// Unlinks from the scratch file every canvas it linked for its notes'
/// links ([`CanvasLink::scratch`]) that no inter-canvas link of it points
/// into any more, so its `canvases` do not grow for ever; canvases linked
/// by hand stay. `full` gives a `canvases` entry's file in full, as links
/// name files. Returns whether any was unlinked.
pub fn prune_canvases(canvas: &mut Canvas, full: impl Fn(&str) -> String) -> bool {
    let before = canvas.canvases.len();
    let edges = &canvas.link_edges;
    let mut unlinked = Vec::new();
    canvas.canvases.retain(|link| {
        let file = full(&link.file);
        let used = !link.scratch || edges.iter().any(|e| e.touches_file(&file));
        if !used {
            unlinked.push(link.id.clone());
        }
        used
    });
    canvas
        .canvas_layout
        .retain(|slot| !unlinked.iter().any(|id| slot.canvas == id.as_str()));
    canvas.canvases.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use std::time::Duration;

    const SCRATCH: &str = "/notes/scratch.canvas";
    const A: &str = "/notes/a.canvas";

    fn end(file: &str, note: &NodeId, line: usize) -> LinkEnd {
        LinkEnd {
            file: file.into(),
            note: note.clone(),
            line,
        }
    }

    #[test]
    fn timestamps_are_month_day_year_in_local_time() {
        let at = |secs, offset| timestamp(UNIX_EPOCH + Duration::from_secs(secs), offset);
        assert_eq!(at(0, 0), "01-01-1970 00:00");
        // 2026-12-12 21:22:40 UTC, six hours west.
        assert_eq!(at(1_797_110_560, -6 * 3600), "12-12-2026 15:22");
        assert_eq!(at(1_797_110_560, 0), "12-12-2026 21:22");
        assert_eq!(
            at(1_797_110_560, 3 * 3600),
            "12-13-2026 00:22",
            "past midnight"
        );
    }

    #[test]
    fn offsets_parse_as_date_prints_them() {
        assert_eq!(parse_offset("-0600\n"), Some(-21_600));
        assert_eq!(parse_offset("+0530"), Some(19_800));
        assert_eq!(parse_offset("+0000"), Some(0));
        assert_eq!(parse_offset("UTC"), None);
        assert_eq!(parse_offset("+06"), None);
    }

    #[test]
    fn notes_fill_the_next_free_cell_row_by_row() {
        let mut canvas = Canvas::new(Document::new());
        let cells: Vec<Cell> = (0..4)
            .map(|i| {
                let id = add_note(&mut canvas, &format!("n{i}"), vec![]);
                canvas.document.page(&id).unwrap().cell().unwrap()
            })
            .collect();
        let cell = |col, row| Cell { col, row };
        assert_eq!(cells, [cell(0, 0), cell(1, 0), cell(2, 0), cell(0, 1)]);
        // A gap left by a note dragged out is filled first.
        let first = canvas.document.pages()[0].id().clone();
        canvas.document.delete_page(&first);
        let id = add_note(&mut canvas, "again", vec![]);
        assert_eq!(canvas.document.page(&id).unwrap().cell(), Some(cell(0, 0)));
    }

    #[test]
    fn text_becomes_a_titled_note_stamped_last() {
        let (title, paragraphs) = text_note("Idea\nmore\n", "12-12-2026 15:22");
        assert_eq!(title, "Idea");
        assert_eq!(paragraphs, ["more", "12-12-2026 15:22"]);
        let (title, paragraphs) = text_note("", "s");
        assert_eq!((title.as_str(), paragraphs), ("", vec!["s".to_owned()]));
    }

    #[test]
    fn a_source_link_is_kept_in_the_scratch_file_with_its_canvas_linked_once() {
        let mut canvas = Canvas::new(Document::new());
        let source = NodeId::from("src");
        let one = add_note(&mut canvas, "", vec!["s".into()]);
        let two = add_note(&mut canvas, "", vec!["s".into()]);
        link_source(&mut canvas, SCRATCH, &one, end(A, &source, 2), "a.canvas");
        link_source(&mut canvas, SCRATCH, &two, end(A, &source, 0), "a.canvas");
        assert_eq!(canvas.link_edges.len(), 2);
        let edge = &canvas.link_edges[0];
        assert_eq!(
            edge.from,
            end(SCRATCH, &one, 0),
            "from the whole scratch note"
        );
        assert_eq!(edge.to, end(A, &source, 2), "to the paragraph");
        assert_eq!(canvas.canvases.len(), 1, "the source canvas linked once");
        assert_eq!(canvas.canvases[0].file, "a.canvas");
        assert!(canvas.canvases[0].scratch, "marked as the scratch pad's");
        // A note of the scratch file itself gets no link.
        link_source(&mut canvas, SCRATCH, &two, end(SCRATCH, &one, 0), "x");
        assert_eq!(canvas.link_edges.len(), 2);
    }

    #[test]
    fn an_untouched_note_is_discarded_with_its_link_and_its_canvas_pruned() {
        let mut canvas = Canvas::new(Document::new());
        let stamp = "12-12-2026 15:22";
        let note = add_note(&mut canvas, "", vec![stamp.into()]);
        link_source(
            &mut canvas,
            SCRATCH,
            &note,
            end(A, &"s".into(), 0),
            "a.canvas",
        );
        let page = canvas.document.page(&note).unwrap();
        assert!(is_untouched(page, stamp));
        assert!(discard_note(&mut canvas, &note));
        assert!(canvas.document.pages().is_empty() && canvas.link_edges.is_empty());
        let full = |file: &str| format!("/notes/{file}");
        assert!(prune_canvases(&mut canvas, full));
        assert!(canvas.canvases.is_empty());
    }

    #[test]
    fn a_note_with_any_text_is_touched() {
        let stamp = "12-12-2026 15:22";
        let page = |title: &str, paragraphs: &[&str]| {
            let paragraphs = paragraphs.iter().map(|p| (*p).to_owned()).collect();
            Page::from_parts(NodeId::from("n"), title.into(), paragraphs)
        };
        assert!(is_untouched(&page("", &[stamp]), stamp));
        assert!(is_untouched(&page(" ", &["", stamp]), stamp));
        assert!(
            !is_untouched(&page("Idea", &[stamp]), stamp),
            "a title alone"
        );
        assert!(!is_untouched(&page("", &["x", stamp]), stamp));
    }

    #[test]
    fn canvases_still_pointed_into_are_kept() {
        let mut canvas = Canvas::new(Document::new());
        let note = add_note(&mut canvas, "Idea", vec![]);
        link_source(
            &mut canvas,
            SCRATCH,
            &note,
            end(A, &"s".into(), 0),
            "a.canvas",
        );
        for (file, scratch) in [("b.canvas", true), ("c.canvas", false)] {
            canvas.canvases.push(CanvasLink {
                id: NodeId::from(file),
                file: file.into(),
                scratch,
            });
        }
        let full = |file: &str| format!("/notes/{file}");
        assert!(prune_canvases(&mut canvas, full));
        let files: Vec<&str> = canvas.canvases.iter().map(|c| c.file.as_str()).collect();
        assert_eq!(files, ["a.canvas", "c.canvas"], "one linked by hand stays");
        assert!(!prune_canvases(&mut canvas, full), "nothing more to unlink");
    }

    fn cell(col: i64, row: i64) -> Cell {
        Cell { col, row }
    }

    fn cell_of(document: &Document, id: &NodeId) -> Cell {
        grid::cells(document)[id]
    }

    #[test]
    fn the_scratch_group_is_made_beside_the_note_given_and_fills_three_wide() {
        let mut document = Document::new();
        let anchor = NodeId::from("anchor");
        let mut page = Page::from_parts(anchor.clone(), "Anchor".into(), vec![]);
        page.set_cell(Some(cell(0, 0)));
        document.add_page(page);
        let first = add_to_group(&mut document, "", vec!["s".into()], Some(&anchor));
        let made = group(&document).expect("made").clone();
        assert_eq!(made.label.as_deref(), Some(GROUP_LABEL));
        assert_eq!((made.from, made.to), (cell(1, 0), cell(1, 0)));
        assert_eq!(cell_of(&document, &first), cell(1, 0));
        let notes: Vec<NodeId> = (0..3)
            .map(|_| add_to_group(&mut document, "", vec![], Some(&anchor)))
            .collect();
        assert_eq!(document.groups().len(), 1, "the one group grows");
        let grown = group(&document).unwrap();
        assert_eq!((grown.from, grown.to), (cell(1, 0), cell(3, 1)));
        let at: Vec<Cell> = notes.iter().map(|n| cell_of(&document, n)).collect();
        assert_eq!(at, [cell(2, 0), cell(3, 0), cell(1, 1)]);
        assert_eq!(cell_of(&document, &anchor), cell(0, 0), "others stay");
    }

    #[test]
    fn a_gap_left_by_a_note_moved_out_is_filled_first() {
        let mut document = Document::new();
        let notes: Vec<NodeId> = (0..3)
            .map(|_| add_to_group(&mut document, "", vec![], None))
            .collect();
        let box_ = group(&document).unwrap().clone();
        assert_eq!(box_.to.col - box_.from.col, 2);
        grid::move_note(&mut document, &notes[1], cell(0, 5));
        let box_ = group(&document).unwrap().clone();
        let again = add_to_group(&mut document, "", vec![], None);
        assert_eq!(
            cell_of(&document, &again),
            Cell {
                col: box_.from.col + 1,
                row: box_.from.row
            }
        );
        assert_eq!(group(&document).unwrap().to, box_.to, "not grown");
    }

    #[test]
    fn a_group_with_no_room_to_grow_moves_with_its_notes() {
        let mut document = Document::new();
        let notes: Vec<NodeId> = (0..3)
            .map(|_| add_to_group(&mut document, "", vec![], None))
            .collect();
        let box_ = group(&document).unwrap().clone();
        // A note right under the group's box blocks the next row.
        let below = NodeId::from("below");
        let mut page = Page::from_parts(below.clone(), "Below".into(), vec![]);
        page.set_cell(Some(Cell {
            col: box_.from.col,
            row: box_.to.row + 1,
        }));
        document.add_page(page);
        let added = add_to_group(&mut document, "", vec![], None);
        let grown = group(&document).unwrap().clone();
        assert_eq!(grown.to.row - grown.from.row, 1, "a row taller");
        assert_eq!(grown.to.col - grown.from.col, 2);
        assert!(!grown.contains(cell_of(&document, &below)), "left out");
        for note in notes.iter().chain([&added]) {
            assert!(grown.contains(cell_of(&document, note)));
        }
        let rel = |n: &NodeId| {
            let c = cell_of(&document, n);
            (c.col - grown.from.col, c.row - grown.from.row)
        };
        assert_eq!(rel(&notes[0]), (0, 0), "kept in place in the box");
        assert_eq!(rel(&added), (0, 1));
    }

    #[test]
    fn the_scratch_mark_is_saved_and_read_back() {
        let mut canvas = Canvas::new(Document::new());
        add_to_group(&mut canvas.document, "Idea", vec![], None);
        let json = canvas.to_json();
        assert!(json.contains("\"notegraphScratch\": true"), "{json}");
        let back = Canvas::from_json(&json).unwrap();
        assert!(group(&back.document).is_some());
        // A group renamed by hand is still the scratch group.
        let mut renamed = back.clone();
        let id = group(&renamed.document).unwrap().id.clone();
        grid::set_group_label(&mut renamed.document, &id, Some("Inbox".into()));
        add_to_group(&mut renamed.document, "More", vec![], None);
        assert_eq!(renamed.document.groups().len(), 1);
    }
}
