//! Several canvas files side by side: a canvas links other canvas files,
//! the canvas overview shows them as boxes next to each other, and notes
//! and groups can be dragged from one canvas into another.
//!
//! The file format additions, all optional:
//! - top-level `"color"`: this canvas's color, shown as its border in the
//!   canvas overview;
//! - top-level `"canvases"`: `{"id": ..., "file": ...}` entries, the linked
//!   canvas files (paths relative to this file);
//! - top-level `"link_edges"`: links that bridge two canvases, as
//!   `{"id", "from": {"canvas", "note", "line"}, "to": {...}, "label"}`.
//!   They live in their own array so other programs never see them as
//!   ordinary edges: to them the bridged link simply disappeared with the
//!   moved note.

use serde_json::{json, Value};

use crate::id::NodeId;
use crate::jsoncanvas::Canvas;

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
    /// The canvas the note is in: a linked canvas's id, or `""` for this
    /// file itself.
    pub canvas: String,
    pub note: NodeId,
    pub line: usize,
}

/// A link that bridges two canvases, kept in the files' `link_edges`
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
            "canvas": self.canvas,
            "note": self.note.as_str(),
            "line": self.line,
        })
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            canvas: value.get("canvas")?.as_str()?.to_owned(),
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
}

/// Parses the top-level `canvases`, `link_edges` and `color` a JSON Canvas
/// file may carry; returns them and leaves the rest of the object alone.
pub fn take_multicanvas(
    top: &mut serde_json::Map<String, Value>,
) -> (Option<String>, Vec<CanvasLink>, Vec<LinkEdge>) {
    let color = top
        .remove("color")
        .and_then(|c| c.as_str().map(str::to_owned));
    let canvases = match top.remove("canvases") {
        Some(Value::Array(list)) => list.iter().filter_map(CanvasLink::from_value).collect(),
        _ => Vec::new(),
    };
    let link_edges = match top.remove("link_edges") {
        Some(Value::Array(list)) => list.iter().filter_map(LinkEdge::from_value).collect(),
        _ => Vec::new(),
    };
    (color, canvases, link_edges)
}

/// Writes the multicanvas fields back into the top-level object.
pub fn put_multicanvas(
    top: &mut serde_json::Map<String, Value>,
    color: &Option<String>,
    canvases: &[CanvasLink],
    link_edges: &[LinkEdge],
) {
    if let Some(color) = color {
        top.insert("color".into(), json!(color));
    }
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

/// Moves note `page` from canvas `src` into canvas `dst`, keeping its id
/// and fields. Every link that touched it is removed (it now bridges two
/// canvases) and recorded as a [`LinkEdge`] in both files' `link_edges`.
/// `src_canvas` and `dst_canvas` name the two files in those edges: the
/// linked canvas's id, or `""` for the current file.
pub fn move_note_between(
    src: &mut Canvas,
    src_canvas: &str,
    dst: &mut Canvas,
    dst_canvas: &str,
    page: &NodeId,
) -> Option<Vec<LinkEdge>> {
    let Some(page_data) = src.document.page(page).cloned() else {
        return None;
    };
    let links: Vec<(String, crate::document::End, usize)> = src
        .document
        .links()
        .iter()
        .filter(|l| l.ends.iter().any(|e| e.page == *page))
        .map(|l| {
            let other = l
                .ends
                .iter()
                .find(|e| e.page != *page)
                .cloned()
                .unwrap_or_else(|| l.ends[0].clone());
            let line = src.document.line_of(&other).unwrap_or(0);
            (l.label.clone(), other, line)
        })
        .collect();
    let extra = src.extra_page_fields.remove(page);
    src.document.delete_page(page);
    if let Some(extra) = extra {
        dst.extra_page_fields.insert(page.clone(), extra);
    }
    dst.document.add_page(page_data);
    let mut made = Vec::new();
    for (label, other, other_line) in links {
        let edge = LinkEdge {
            id: format!("x{}", NodeId::generate().as_str()),
            from: LinkEnd {
                canvas: dst_canvas.to_owned(),
                note: page.clone(),
                line: 0,
            },
            to: LinkEnd {
                canvas: src_canvas.to_owned(),
                note: other.page.clone(),
                line: other_line,
            },
            label,
        };
        made.push(edge);
    }
    for edge in &made {
        src.link_edges.push(edge.clone());
        dst.link_edges.push(edge.clone());
    }
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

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

    #[test]
    fn moving_a_note_removes_its_links_and_records_link_edges_in_both() {
        let (mut a, root, child) = canvas_with_note();
        let (mut b, _, _) = canvas_with_note();
        let made = move_note_between(&mut a, "", &mut b, "link1", &child).unwrap();
        assert!(a.document.page(&child).is_none(), "gone from the source");
        assert!(b.document.page(&child).is_some(), "added to the target");
        assert!(a.document.links().is_empty(), "the bridged link is removed");
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].from.canvas, "link1");
        assert_eq!(made[0].from.note, child);
        assert_eq!(made[0].to.canvas, "");
        assert_eq!(made[0].to.note, root);
        assert_eq!(made[0].label, "because");
        assert_eq!(a.link_edges, made, "recorded in the source");
        assert_eq!(b.link_edges, made, "and in the target");
        // The note keeps its text in the new file.
        assert_eq!(b.document.page(&child).unwrap().title(), "Child");
    }

    #[test]
    fn multicanvas_fields_round_trip_through_json() {
        let (mut canvas, ..) = canvas_with_note();
        canvas.color = Some("3".into());
        canvas.canvases = vec![CanvasLink {
            id: NodeId::from("abc123"),
            file: "other.canvas".into(),
        }];
        canvas.link_edges = vec![LinkEdge {
            id: "x1".into(),
            from: LinkEnd {
                canvas: "abc123".into(),
                note: NodeId::from("n1"),
                line: 2,
            },
            to: LinkEnd {
                canvas: String::new(),
                note: NodeId::from("n2"),
                line: 0,
            },
            label: "then".into(),
        }];
        let json = canvas.to_json();
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.color.as_deref(), Some("3"));
        assert_eq!(loaded.canvases, canvas.canvases);
        assert_eq!(loaded.link_edges, canvas.link_edges);
    }
}
