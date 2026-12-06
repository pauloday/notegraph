//! Reading and writing documents as [JSON Canvas](https://jsoncanvas.org/spec/1.0/).
//!
//! Each page is a `text` node. notegraph extends the format with:
//!
//! - node `title` (string): the page title; `text` holds the paragraphs,
//!   one per line;
//! - node `subjects` (array of strings): the page's subjects;
//! - edge `fromParagraph` (number): the zero-based paragraph of `fromNode`
//!   that links to `toNode`;
//! - top-level `notegraph.open` (array of node ids): the panel order.
//!
//! Anything else — other node types, other edges, unknown fields — is kept
//! and written back unchanged. Node positions are recomputed on save by
//! [`layout`], so the file looks sensible in other canvas viewers.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde_json::{json, Map, Value};

use crate::document::Document;
use crate::id::NodeId;
use crate::page::Page;

/// Size and spacing of page nodes on the canvas, in canvas units.
const NODE_WIDTH: i64 = 400;
const COLUMN_GAP: i64 = 200;
const ROW_GAP: i64 = 60;
const NODE_BASE_HEIGHT: i64 = 60;
const ROW_HEIGHT: i64 = 24;
/// Characters per row assumed when estimating node height.
const ROW_CHARS: usize = 45;

/// Fields notegraph writes on page nodes; other fields are passed through.
const PAGE_FIELDS: [&str; 9] = [
    "id", "type", "x", "y", "width", "height", "text", "title", "subjects",
];

/// A loaded canvas: the document plus everything notegraph does not model.
#[derive(Debug, Clone, Default)]
pub struct Canvas {
    pub document: Document,
    /// Panel order, most recently opened first.
    pub open: Vec<NodeId>,
    extra_nodes: Vec<Value>,
    extra_edges: Vec<Value>,
    extra_page_fields: HashMap<NodeId, Map<String, Value>>,
    extra_top_level: Map<String, Value>,
}

#[derive(Debug)]
pub enum CanvasError {
    Json(serde_json::Error),
    Format(&'static str),
}

impl fmt::Display for CanvasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid JSON: {err}"),
            Self::Format(what) => write!(f, "not a JSON Canvas file: {what}"),
        }
    }
}

impl std::error::Error for CanvasError {}

impl Canvas {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            ..Self::default()
        }
    }

    /// Parses a JSON Canvas file.
    pub fn from_json(json: &str) -> Result<Self, CanvasError> {
        let Value::Object(mut top) = serde_json::from_str(json).map_err(CanvasError::Json)? else {
            return Err(CanvasError::Format("top level is not an object"));
        };
        let nodes = take_array(&mut top, "nodes")?;
        let edges = take_array(&mut top, "edges")?;
        let open = top
            .get("notegraph")
            .and_then(|n| n.get("open"))
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(NodeId::from)
                    .collect()
            })
            .unwrap_or_default();
        top.remove("notegraph");

        let mut canvas = Self {
            open,
            extra_top_level: top,
            ..Self::default()
        };
        let mut pages = Vec::new();
        for node in nodes {
            match parse_page(&node) {
                Some((page, extra)) => {
                    canvas.extra_page_fields.insert(page.id().clone(), extra);
                    pages.push(page);
                }
                None => canvas.extra_nodes.push(node),
            }
        }
        canvas.document = Document::from_pages(pages);
        for edge in edges {
            if !canvas.apply_paragraph_edge(&edge) {
                canvas.extra_edges.push(edge);
            }
        }
        Ok(canvas)
    }

    /// Serializes to pretty-printed JSON Canvas.
    /// Empty pages are left out (see [`Page::is_empty`]).
    pub fn to_json(&self) -> String {
        let document = self.document.without_empty_pages();
        let positions = layout(&document);
        let mut nodes: Vec<Value> = document
            .pages()
            .iter()
            .map(|page| self.page_node(page, positions[page.id()]))
            .collect();
        nodes.extend(self.extra_nodes.iter().cloned());

        let mut edges = paragraph_edges(&document);
        edges.extend(self.extra_edges.iter().cloned());

        let mut top = self.extra_top_level.clone();
        top.insert("nodes".into(), Value::Array(nodes));
        top.insert("edges".into(), Value::Array(edges));
        let open: Vec<&str> = self
            .open
            .iter()
            .filter(|id| document.page(id).is_some())
            .map(NodeId::as_str)
            .collect();
        top.insert("notegraph".into(), json!({ "open": open }));
        serde_json::to_string_pretty(&Value::Object(top)).expect("JSON values always serialize")
    }

    fn page_node(&self, page: &Page, rect: Rect) -> Value {
        let mut node = self
            .extra_page_fields
            .get(page.id())
            .cloned()
            .unwrap_or_default();
        let text: Vec<&str> = page.paragraphs().map(|(text, _)| text).collect();
        node.insert("id".into(), json!(page.id().as_str()));
        node.insert("type".into(), json!("text"));
        node.insert("x".into(), json!(rect.x));
        node.insert("y".into(), json!(rect.y));
        node.insert("width".into(), json!(rect.width));
        node.insert("height".into(), json!(rect.height));
        node.insert("text".into(), json!(text.join("\n")));
        if !page.title().is_empty() {
            node.insert("title".into(), json!(page.title()));
        }
        if !page.subjects().is_empty() {
            node.insert("subjects".into(), json!(page.subjects()));
        }
        Value::Object(node)
    }

    /// Applies a paragraph-link edge to its page. Returns false if `edge`
    /// is not one (or does not fit the document), so it is kept verbatim.
    fn apply_paragraph_edge(&mut self, edge: &Value) -> bool {
        let (Some(from), Some(to), Some(paragraph)) = (
            edge.get("fromNode").and_then(Value::as_str),
            edge.get("toNode").and_then(Value::as_str),
            edge.get("fromParagraph").and_then(Value::as_u64),
        ) else {
            return false;
        };
        let to = NodeId::from(to);
        let line = paragraph as usize + 1;
        if self.document.page(&to).is_none() {
            return false;
        }
        match self.document.page_mut(&NodeId::from(from)) {
            Some(page) if line < page.buffer().line_count() => {
                page.add_link(line, to);
                true
            }
            _ => false,
        }
    }
}

fn take_array(top: &mut Map<String, Value>, key: &'static str) -> Result<Vec<Value>, CanvasError> {
    match top.remove(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(CanvasError::Format(key)),
    }
}

/// A page from a `text` node, plus the node's fields notegraph does not use.
fn parse_page(node: &Value) -> Option<(Page, Map<String, Value>)> {
    let fields = node.as_object()?;
    if fields.get("type")?.as_str()? != "text" {
        return None;
    }
    let id = NodeId::from(fields.get("id")?.as_str()?);
    let title = fields.get("title").and_then(Value::as_str).unwrap_or("");
    let text = fields.get("text").and_then(Value::as_str).unwrap_or("");
    let paragraphs = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n')
            .map(|p| (p.strip_suffix('\r').unwrap_or(p).to_owned(), Vec::new()))
            .collect()
    };
    let mut page = Page::from_parts(id, title.to_owned(), paragraphs);
    for subject in fields
        .get("subjects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        page.add_subject(subject);
    }
    let extra = fields
        .iter()
        .filter(|(key, _)| !PAGE_FIELDS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some((page, extra))
}

fn paragraph_edges(document: &Document) -> Vec<Value> {
    let mut edges = Vec::new();
    for page in document.pages() {
        for (index, (_, links)) in page.paragraphs().enumerate() {
            let targets = links.iter().filter(|t| document.page(t).is_some());
            for (k, target) in targets.enumerate() {
                // The first link of a paragraph keeps the id it always had.
                let id = match k {
                    0 => format!("{}-p{index}", page.id()),
                    k => format!("{}-p{index}-{k}", page.id()),
                };
                edges.push(json!({
                    "id": id,
                    "fromNode": page.id().as_str(),
                    "fromSide": "right",
                    "toNode": target.as_str(),
                    "toSide": "left",
                    "fromParagraph": index,
                }));
            }
        }
    }
    edges
}

/// A node's position and size on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// Places pages as a left-to-right tree following paragraph links: each
/// page's linked pages sit in the next column, starting level with it.
/// Pages not linked from anywhere start new trees below the previous one.
pub fn layout(document: &Document) -> HashMap<NodeId, Rect> {
    let linked: HashSet<&NodeId> = document
        .pages()
        .iter()
        .flat_map(|p| p.paragraphs().flat_map(|(_, links)| links))
        .collect();
    let roots = document.pages().iter().filter(|p| !linked.contains(p.id()));
    // Pages only reachable through a cycle are placed as roots afterwards.
    let all = document.pages().iter();

    let mut placed = HashMap::new();
    let mut next_y = 0;
    for page in roots.chain(all) {
        if !placed.contains_key(page.id()) {
            next_y = place(document, page, 0, next_y, &mut placed);
        }
    }
    placed
}

/// Places `page` at `depth`, `y` and its unplaced children to the right.
/// Returns the y just below everything placed.
fn place(
    document: &Document,
    page: &Page,
    depth: i64,
    y: i64,
    placed: &mut HashMap<NodeId, Rect>,
) -> i64 {
    let height = node_height(page);
    placed.insert(
        page.id().clone(),
        Rect {
            x: depth * (NODE_WIDTH + COLUMN_GAP),
            y,
            width: NODE_WIDTH,
            height,
        },
    );
    let mut child_y = y;
    let children = page
        .paragraphs()
        .flat_map(|(_, links)| links)
        .filter_map(|id| document.page(id));
    for child in children {
        if !placed.contains_key(child.id()) {
            child_y = place(document, child, depth + 1, child_y, placed);
        }
    }
    (y + height + ROW_GAP).max(child_y)
}

fn node_height(page: &Page) -> i64 {
    let rows: usize = std::iter::once(page.title())
        .chain(page.paragraphs().map(|(text, _)| text))
        .map(|line| line.chars().count().div_ceil(ROW_CHARS).max(1))
        .sum();
    NODE_BASE_HEIGHT + ROW_HEIGHT * rows as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Canvas {
        let mut document = Document::new();
        let root = document.pages()[0].id().clone();
        let page = document.page_mut(&root).unwrap();
        page.insert("Root\nfirst thought\nsecond thought");
        page.add_subject("ideas");
        let child = document.create_link(&root, 2).unwrap();
        document.page_mut(&child).unwrap().insert("Child");
        let second = document.create_link(&root, 2).unwrap();
        document.page_mut(&second).unwrap().insert("Second child");
        let open = vec![child, root];
        Canvas {
            open,
            ..Canvas::new(document)
        }
    }

    #[test]
    fn round_trips_pages_links_subjects_and_order() {
        let original = sample();
        let loaded = Canvas::from_json(&original.to_json()).unwrap();

        assert_eq!(loaded.open, original.open);
        let root = &loaded.document.pages()[0];
        assert_eq!(root.title(), "Root");
        let paragraphs: Vec<_> = root.paragraphs().map(|(t, _)| t).collect();
        assert_eq!(paragraphs, ["first thought", "second thought"]);
        assert!(root.links(1).is_empty());
        let titles: Vec<_> = root
            .links(2)
            .iter()
            .map(|id| loaded.document.page(id).unwrap().title())
            .collect();
        assert_eq!(titles, ["Child", "Second child"], "links survive in order");
        assert_eq!(root.subjects(), ["ideas"]);
    }

    #[test]
    fn writes_spec_fields_and_extensions() {
        let json: Value = serde_json::from_str(&sample().to_json()).unwrap();
        let node = &json["nodes"][0];
        for key in ["id", "type", "x", "y", "width", "height", "text"] {
            assert!(node.get(key).is_some(), "node is missing {key}");
        }
        assert_eq!(node["title"], "Root");
        assert_eq!(node["text"], "first thought\nsecond thought");
        assert_eq!(node["subjects"], json!(["ideas"]));

        let edge = &json["edges"][0];
        assert_eq!(edge["fromNode"], node["id"]);
        assert_eq!(edge["fromParagraph"], 1);
        assert_eq!(edge["fromSide"], "right");
    }

    #[test]
    fn foreign_content_is_preserved() {
        let json = r#"{
            "nodes": [
                {"id": "a", "type": "text", "x": 5, "y": 5, "width": 10, "height": 10,
                 "text": "line one\nline two", "color": "4"},
                {"id": "g", "type": "group", "x": 0, "y": 0, "width": 1, "height": 1}
            ],
            "edges": [{"id": "e", "fromNode": "a", "toNode": "g"}],
            "custom": true
        }"#;
        let canvas = Canvas::from_json(json).unwrap();
        let page = &canvas.document.pages()[0];
        assert_eq!(page.title(), "");
        assert_eq!(page.paragraphs().count(), 2);

        let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        assert_eq!(saved["nodes"][0]["color"], "4");
        assert_eq!(saved["nodes"][0]["text"], "line one\nline two");
        assert!(saved["nodes"][0].get("title").is_none());
        assert_eq!(saved["nodes"][1]["type"], "group");
        assert_eq!(saved["edges"][0]["id"], "e");
        assert_eq!(saved["custom"], true);
    }

    #[test]
    fn empty_canvas_gets_one_page() {
        let canvas = Canvas::from_json("{}").unwrap();
        assert_eq!(canvas.document.pages().len(), 1);
    }

    #[test]
    fn rejects_non_canvas_json() {
        assert!(Canvas::from_json("[1, 2]").is_err());
        assert!(Canvas::from_json(r#"{"nodes": 3}"#).is_err());
        assert!(Canvas::from_json("not json").is_err());
    }

    #[test]
    fn layout_puts_linked_pages_in_the_next_column() {
        let canvas = sample();
        let positions = layout(&canvas.document);
        let root = canvas.document.pages()[0].id();
        let child = canvas.document.pages()[1].id();
        assert_eq!(positions[root].x, 0);
        assert_eq!(positions[child].x, NODE_WIDTH + COLUMN_GAP);
        assert_eq!(positions[child].y, positions[root].y);
    }

    #[test]
    fn layout_handles_cycles_and_separate_trees() {
        let mut document = Document::new();
        let a = document.pages()[0].id().clone();
        document.page_mut(&a).unwrap().insert("A\nto b");
        let b = document.create_link(&a, 1).unwrap();
        document.page_mut(&b).unwrap().insert("B\nback to a");
        document.page_mut(&b).unwrap().add_link(1, a.clone());
        let lone = document.create_page();

        let positions = layout(&document);
        assert_eq!(positions.len(), 3);
        let rects = [positions[&a], positions[&b], positions[&lone]];
        for (i, r) in rects.iter().enumerate() {
            for s in &rects[i + 1..] {
                let apart = r.x + r.width <= s.x
                    || s.x + s.width <= r.x
                    || r.y + r.height <= s.y
                    || s.y + s.height <= r.y;
                assert!(apart, "{r:?} overlaps {s:?}");
            }
        }
    }

    #[test]
    fn empty_pages_and_links_to_them_are_not_written() {
        let mut canvas = sample();
        let root = canvas.document.pages()[0].id().clone();
        let empty = canvas.document.create_link(&root, 1).unwrap();
        canvas.open.insert(0, empty.clone());
        let json = canvas.to_json();
        assert!(!json.contains(empty.as_str()));
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.document.pages().len(), 3);
        assert!(loaded.document.page(&root).unwrap().links(1).is_empty());
    }
}
