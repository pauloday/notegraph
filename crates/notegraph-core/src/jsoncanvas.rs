//! Reading and writing documents as [JSON Canvas](https://jsoncanvas.org/spec/1.0/).
//!
//! Each page is a `text` node. notegraph extends the format with:
//!
//! - node `title` (string): the page title; `text` holds the paragraphs,
//!   one per line;
//! - edge `fromParagraph` / `toParagraph` (number): the zero-based
//!   paragraph of `fromNode` / `toNode` the link joins; absent means the
//!   whole node (its title). The standard edge `label` is the link label.
//!   Links have no direction: `from` and `to` are just its two ends;
//! - top-level `notegraph.open` (array of node ids): most recently opened
//!   first; `notegraph.edited`: most recently edited first;
//! - top-level `settings` (object): the user settings that differ from
//!   their defaults (see [`crate::settings`]). Optional.
//! - top-level `notegraph.grid` (object, `width` and `height`): present
//!   once notes are arranged by hand (see [`crate::grid`]); each page
//!   node's `x` and `y` are then its cell's column and row times these.
//!   A page node resized by hand carries `notegraphDimensions: true` and
//!   its own `width`/`height` in canvas units (see [`crate::grid`]); the
//!   flag keeps the map's width/height settings from resizing it again.
//! - top-level `notegraph.state` (object): what the app showed when it
//!   last closed (see [`crate::session`]); absent for a fresh start's.
//! - top-level `canvases`, `link_edges` and `canvasLayout` (arrays): the
//!   canvas files linked to this one, shown round it, the links that
//!   bridge two canvases, by the full paths of their files, and where
//!   each canvas sits in the grid of canvases (see
//!   [`crate::multicanvas`]). Optional.
//!
//! A log note (see [`crate::log`]) is a node of `type` `log`, which
//! other canvas viewers skip: its `title`, its `inputFile` (string) and
//! its `sessions` (object): each key the time a session started, as
//! [`crate::log::timestamp`] writes it, each value an object with the
//! session's `text` (string) and, once the user names it, its `name`.
//! A file note is a node of `type` `textfile` with its `title` and
//! `inputFile`: its text is the file's, so nothing more is kept.
//! Link ends in a log or file note count paragraphs from the first line of its
//! session's text.
//!
//! Standard `group` nodes are read as [`grid::Group`]s, boxes round
//! cells, when the file has a `notegraph.grid` (otherwise they are kept
//! as they are): written round their cells' notes with
//! [`grid::GROUP_MARGIN`] to spare, before the notes so they lie under
//! them, with their `color` and `label` (the name shown above the box),
//! keeping their other fields (`background`, ...). A
//! group's `notegraphBackground` (string) is its own map background, a
//! name `settings_bg` takes; the standard `background`, an image, is
//! left alone. A group's `notegraphKind` (string: `row`, `column` or
//! `stack`) is its layout [`grid::GroupKind`], written only when not the
//! default: absent or unknown reads as freeform, so files saved before
//! kinds existed, or by newer builds, still load. A note's or group's
//! `notegraphBorder` (string: `rounded`, `square` or `chamfer`; the old
//! `fancy` reads as `chamfer`) is its own
//! border theme, over the default (rounded); absent or unknown reads as
//! unset. This module is the one mapping layer between those node
//! fields and [`grid::Group`]'s, on top of the group queries in
//! [`crate::grid`] (`notes_in_group`, `group_at`, `groups_of`,
//! `set_group_label`, `set_group_color`).
//!
//! Every edge between two pages is read as a link. Anything else — other
//! node types, other edges, unknown fields — is kept and written back
//! unchanged. Node positions are recomputed on save: by [`layout`], or
//! from the notes' cells once arranged by hand (see
//! [`crate::grid::layout_document`], the entry point the `notegraph
//! layout` subcommand calls), so the file looks sensible in other canvas
//! viewers. [`Canvas::save`] and [`write_atomic`] are the file side of
//! that: saving a canvas to its path, atomically.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::document::{Document, End, Link, LinkId};
use crate::grid::{self, Cell, Group, GroupKind};
use crate::id::NodeId;
use crate::log::{self, Kind, Log, Session as LogSession};
use crate::page::Page;
use crate::session::Session;
use crate::settings::{BorderTheme, Values, Wallpaper};

/// Size and spacing of page nodes on the canvas, in canvas units.
/// Width of every node the layout places, in canvas units.
pub const NODE_WIDTH: i64 = 400;
/// Space between columns of nodes, in canvas units.
pub const COLUMN_GAP: i64 = 240;
/// Space between nodes one above another, in canvas units.
pub const ROW_GAP: i64 = 120;
const NODE_BASE_HEIGHT: i64 = 60;
const ROW_HEIGHT: i64 = 24;
/// Characters per row assumed when estimating node height.
const ROW_CHARS: usize = 45;

/// Fields notegraph writes on page nodes; other fields are passed through.
const PAGE_FIELDS: [&str; 13] = [
    "id",
    "type",
    "x",
    "y",
    "width",
    "height",
    "text",
    "title",
    "color",
    "inputFile",
    "sessions",
    "notegraphDimensions",
    "notegraphBorder",
];
/// Fields notegraph writes on group nodes; other fields are passed through.
const GROUP_FIELDS: [&str; 11] = [
    "id",
    "type",
    "x",
    "y",
    "width",
    "height",
    "color",
    "label",
    "notegraphBackground",
    "notegraphKind",
    "notegraphBorder",
];
/// Fields notegraph writes on link edges; other fields are passed through.
const LINK_FIELDS: [&str; 6] = [
    "fromNode",
    "toNode",
    "fromParagraph",
    "toParagraph",
    "label",
    "color",
];

/// A loaded canvas: the document plus everything notegraph does not model.
#[derive(Debug, Clone, Default)]
pub struct Canvas {
    pub document: Document,
    /// Pages, most recently opened first.
    pub open: Vec<NodeId>,
    /// Pages, most recently edited first.
    pub edited: Vec<NodeId>,
    /// The file's `settings` object; missing settings take their defaults.
    pub settings: Values,
    /// What the app showed when it last closed.
    pub session: Session,
    /// The canvas files linked to this one.
    pub canvases: Vec<crate::multicanvas::CanvasLink>,
    /// Links that bridge this canvas and another, in `link_edges`.
    pub link_edges: Vec<crate::multicanvas::LinkEdge>,
    /// Where each canvas sits in the grid of canvases, bottom first, once
    /// arranged by hand (`canvasLayout`).
    pub canvas_layout: Vec<crate::multicanvas::CanvasSlot>,
    extra_nodes: Vec<Value>,
    extra_edges: Vec<Value>,
    pub(crate) extra_page_fields: HashMap<NodeId, Map<String, Value>>,
    pub(crate) extra_group_fields: HashMap<NodeId, Map<String, Value>>,
    extra_link_fields: HashMap<LinkId, Map<String, Value>>,
    extra_top_level: Map<String, Value>,
    /// The fields of the top-level `notegraph` object notegraph does not
    /// know (a newer build's), written back unchanged.
    extra_notegraph: Map<String, Value>,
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
        let ids = |key: &str| -> Vec<NodeId> {
            top.get("notegraph")
                .and_then(|n| n.get(key))
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .map(NodeId::from)
                        .collect()
                })
                .unwrap_or_default()
        };
        let (open, edited) = (ids("open"), ids("edited"));
        let pitch = |key: &str| -> Option<f64> {
            let size = top.get("notegraph")?.get("grid")?.get(key)?.as_f64()?;
            (size > 0.0).then_some(size)
        };
        let grid = pitch("width").zip(pitch("height"));
        let session = top
            .get("notegraph")
            .and_then(|n| n.get("state"))
            .map(Session::from_value)
            .unwrap_or_default();
        let mut extra_notegraph = match top.remove("notegraph") {
            Some(Value::Object(fields)) => fields,
            _ => Map::new(),
        };
        for known in ["open", "edited", "grid", "state"] {
            extra_notegraph.remove(known);
        }
        let settings = match top.remove("settings") {
            Some(Value::Object(settings)) => settings,
            Some(_) => return Err(CanvasError::Format("settings is not an object")),
            None => Values::new(),
        };
        let (canvases, link_edges, canvas_layout) = crate::multicanvas::take_multicanvas(&mut top);

        let mut canvas = Self {
            open,
            edited,
            settings,
            session,
            canvases,
            link_edges,
            canvas_layout,
            extra_top_level: top,
            extra_notegraph,
            ..Self::default()
        };
        let mut pages = Vec::new();
        let mut groups = Vec::new();
        for node in nodes {
            if let Some((group, extra)) = grid.and_then(|pitch| parse_group(&node, pitch)) {
                canvas.extra_group_fields.insert(group.id.clone(), extra);
                groups.push(group);
                continue;
            }
            match parse_page(&node) {
                Some((mut page, extra)) => {
                    if let Some((width, height)) = grid {
                        let at = |key: &str| node.get(key).and_then(Value::as_f64);
                        let cell = at("x").zip(at("y")).map(|(x, y)| Cell {
                            col: (x / width).round() as i64,
                            row: (y / height).round() as i64,
                        });
                        page.set_cell(cell);
                    }
                    // A resized note is flagged and sized by its own
                    // width/height.
                    if node
                        .get("notegraphDimensions")
                        .is_some_and(|f| !f.is_null())
                    {
                        let dims = node
                            .get("width")
                            .and_then(Value::as_i64)
                            .zip(node.get("height").and_then(Value::as_i64))
                            .filter(|(w, h)| *w >= 1 && *h >= 1);
                        if let Some(dims) = dims {
                            page.set_dimensions(Some(dims));
                        }
                    }
                    canvas.extra_page_fields.insert(page.id().clone(), extra);
                    pages.push(page);
                }
                None => canvas.extra_nodes.push(node),
            }
        }
        canvas.document = Document::from_pages(pages);
        for group in groups {
            canvas.document.add_group(group);
        }
        for edge in edges {
            if !canvas.apply_link_edge(&edge) {
                canvas.extra_edges.push(edge);
            }
        }
        Ok(canvas)
    }

    /// Serializes to pretty-printed JSON Canvas.
    /// Empty pages are left out (see [`Page::is_empty`]).
    pub fn to_json(&self) -> String {
        let document = self.document.without_empty_pages();
        let grouped = !document.groups().is_empty();
        let grid = (grouped || grid::arranged(&document)).then(|| grid_pitch(&document));
        let positions = match grid {
            Some((width, height)) => grid::cells(&document)
                .into_iter()
                .map(|(id, cell)| {
                    let page = document.page(&id).expect("cells are of pages");
                    let rect = Rect {
                        x: cell.col * width,
                        y: cell.row * height,
                        width: NODE_WIDTH,
                        height: node_height(page),
                    };
                    (id, rect)
                })
                .collect(),
            None => layout(&document),
        };
        // Groups first, so other viewers draw them under the notes.
        let mut nodes: Vec<Value> = match grid {
            Some(pitch) => document
                .groups()
                .iter()
                .map(|group| self.group_node(group, pitch))
                .collect(),
            None => Vec::new(),
        };
        nodes.extend(
            document
                .pages()
                .iter()
                .map(|page| self.page_node(page, positions[page.id()])),
        );
        nodes.extend(self.extra_nodes.iter().cloned());

        let mut edges: Vec<Value> = document
            .links()
            .iter()
            .filter_map(|link| self.link_edge(&document, link))
            .collect();
        edges.extend(self.extra_edges.iter().cloned());

        let mut top = self.extra_top_level.clone();
        top.insert("nodes".into(), Value::Array(nodes));
        top.insert("edges".into(), Value::Array(edges));
        crate::multicanvas::put_multicanvas(
            &mut top,
            &self.canvases,
            &self.link_edges,
            &self.canvas_layout,
        );
        let existing = |ids: &[NodeId]| -> Vec<String> {
            ids.iter()
                .filter(|id| document.page(id).is_some())
                .take(crate::workspace::MAX_RECENT)
                .map(|id| id.as_str().to_owned())
                .collect()
        };
        let mut notegraph = Value::Object(self.extra_notegraph.clone());
        notegraph["open"] = json!(existing(&self.open));
        notegraph["edited"] = json!(existing(&self.edited));
        if let Some((width, height)) = grid {
            notegraph["grid"] = json!({ "width": width, "height": height });
        }
        if !self.session.is_fresh() {
            notegraph["state"] = self.session.to_value();
        }
        top.insert("notegraph".into(), notegraph);
        if !self.settings.is_empty() {
            top.insert("settings".into(), Value::Object(self.settings.clone()));
        }
        let pretty = serde_json::to_string_pretty(&Value::Object(top))
            .expect("JSON values always serialize");
        collapse_id_arrays(&pretty)
    }

    /// The node for `group` on a grid of `pitch`: round its cells' notes,
    /// [`grid::GROUP_MARGIN`] to spare.
    fn group_node(&self, group: &Group, (width, height): (i64, i64)) -> Value {
        let mut node = self
            .extra_group_fields
            .get(&group.id)
            .cloned()
            .unwrap_or_default();
        let (mx, my) = grid::GROUP_MARGIN;
        let x = group.from.col * width - mx;
        let y = group.from.row * height - my;
        let right = group.to.col * width + NODE_WIDTH + mx;
        let bottom = group.to.row * height + (height - ROW_GAP) + my;
        node.insert("id".into(), json!(group.id.as_str()));
        node.insert("type".into(), json!("group"));
        node.insert("x".into(), json!(x));
        node.insert("y".into(), json!(y));
        node.insert("width".into(), json!(right - x));
        node.insert("height".into(), json!(bottom - y));
        if let Some(color) = &group.color {
            node.insert("color".into(), json!(color));
        }
        if let Some(label) = &group.label {
            node.insert("label".into(), json!(label));
        }
        if let Some(background) = group.background {
            node.insert("notegraphBackground".into(), json!(background.name()));
        }
        if let Some(kind) = group.kind.name() {
            node.insert("notegraphKind".into(), json!(kind));
        }
        if let Some(border) = group.border {
            node.insert("notegraphBorder".into(), json!(border.name()));
        }
        Value::Object(node)
    }

    fn page_node(&self, page: &Page, rect: Rect) -> Value {
        let mut node = self
            .extra_page_fields
            .get(page.id())
            .cloned()
            .unwrap_or_default();
        node.insert("id".into(), json!(page.id().as_str()));
        match page.log() {
            Some(log) if log.kind == Kind::File => {
                node.insert("type".into(), json!("textfile"));
                node.insert("inputFile".into(), json!(log.input));
            }
            Some(log) => {
                node.insert("type".into(), json!("log"));
                node.insert("inputFile".into(), json!(log.input));
                let sessions: Map<String, Value> = page
                    .log_sessions()
                    .into_iter()
                    .map(|(key, session)| {
                        let mut fields = Map::new();
                        if let Some(name) = session.name {
                            fields.insert("name".into(), json!(name));
                        }
                        fields.insert("text".into(), json!(session.text));
                        (key, Value::Object(fields))
                    })
                    .collect();
                node.insert("sessions".into(), Value::Object(sessions));
            }
            None => {
                let text: Vec<&str> = page.paragraphs().collect();
                node.insert("type".into(), json!("text"));
                node.insert("text".into(), json!(text.join("\n")));
            }
        }
        node.insert("x".into(), json!(rect.x));
        node.insert("y".into(), json!(rect.y));
        // A resized note keeps its own size in the node's dimensions,
        // flagged so the map's width/height settings leave it alone.
        let (width, height) = match page.dimensions() {
            Some((w, h)) => (w, h),
            None => (rect.width, rect.height),
        };
        node.insert("width".into(), json!(width));
        node.insert("height".into(), json!(height));
        if page.dimensions().is_some() {
            node.insert("notegraphDimensions".into(), json!(true));
        }
        if !page.title().is_empty() {
            node.insert("title".into(), json!(page.title()));
        }
        if let Some(color) = page.color() {
            node.insert("color".into(), json!(color));
        }
        if let Some(border) = page.border() {
            node.insert("notegraphBorder".into(), json!(border.name()));
        }
        Value::Object(node)
    }

    /// The edge for `link`, or `None` if one of its pages is gone.
    fn link_edge(&self, document: &Document, link: &Link) -> Option<Value> {
        let [a, b] = &link.ends;
        let (from, to) = (document.line_of(a)?, document.line_of(b)?);
        let paragraph = |end: &End, line| document.page(&end.page)?.paragraph_index(line);
        let (from_paragraph, to_paragraph) = (paragraph(a, from), paragraph(b, to));
        let mut edge = self
            .extra_link_fields
            .get(&link.id)
            .cloned()
            .unwrap_or_default();
        if !edge.contains_key("id") {
            edge.insert(
                "id".into(),
                json!(format!("{}-p{from}-{}-p{to}", a.page, b.page)),
            );
        }
        edge.entry("fromSide").or_insert(json!("right"));
        edge.entry("toSide").or_insert(json!("left"));
        edge.insert("fromNode".into(), json!(a.page.as_str()));
        edge.insert("toNode".into(), json!(b.page.as_str()));
        // Paragraph indices count from the first paragraph after the title
        // (and a log note's header).
        if let Some(from) = from_paragraph {
            edge.insert("fromParagraph".into(), json!(from));
        }
        if let Some(to) = to_paragraph {
            edge.insert("toParagraph".into(), json!(to));
        }
        if !link.label.is_empty() {
            edge.insert("label".into(), json!(link.label));
        }
        if let Some(color) = &link.color {
            edge.insert("color".into(), json!(color));
        }
        Some(Value::Object(edge))
    }

    /// Adds the link an edge between two pages describes. Returns false
    /// if `edge` is not one (or repeats a link), so it is kept verbatim.
    fn apply_link_edge(&mut self, edge: &Value) -> bool {
        let Some(fields) = edge.as_object() else {
            return false;
        };
        let end = |node: &str, paragraph: &str| -> Option<(NodeId, usize)> {
            let page = NodeId::from(fields.get(node)?.as_str()?);
            let p = self.document.page(&page)?;
            let line = match fields.get(paragraph) {
                None => 0,
                Some(index) => p.line_of_paragraph(index.as_u64()? as usize),
            };
            let lines = p.buffer().line_count();
            (line < lines).then_some((page, line))
        };
        let (Some(a), Some(b)) = (
            end("fromNode", "fromParagraph"),
            end("toNode", "toParagraph"),
        ) else {
            return false;
        };
        let (a, b) = ((&a.0, a.1), (&b.0, b.1));
        if self.document.link_between(a, b).is_some() {
            return false;
        }
        let label = fields.get("label").and_then(Value::as_str).unwrap_or("");
        let Some(id) = self.document.add_link(a, b, label) else {
            return false;
        };
        let color = fields
            .get("color")
            .and_then(Value::as_str)
            .map(str::to_owned);
        self.document.set_link_color(id, color);
        let extra = fields
            .iter()
            .filter(|(key, _)| !LINK_FIELDS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        self.extra_link_fields.insert(id, extra);
        true
    }

    /// Writes the canvas to `path`, atomically (see [`write_atomic`]).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &self.to_json())
    }
}

/// Writes `text` to `path` atomically, creating its directory: a crash
/// or power loss mid-save leaves the old file intact. The text goes to a
/// temporary file beside the target, named for this process so two
/// running copies never share one, is flushed to disk, and is renamed
/// over the target. A symlink is followed, so the file it points to is
/// replaced and the link kept, and an existing file's permissions carry
/// over to the new one.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf);
    if let Some(dir) = &dir {
        std::fs::create_dir_all(dir)?;
    }
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        if let Ok(meta) = std::fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        std::fs::rename(&temp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return written;
    }
    // The rename itself is durable once the folder is flushed too.
    if let Some(dir) = dir {
        if let Ok(dir) = std::fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

fn take_array(top: &mut Map<String, Value>, key: &'static str) -> Result<Vec<Value>, CanvasError> {
    match top.remove(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(CanvasError::Format(key)),
    }
}

/// A group from a `group` node on a grid of `pitch` (see
/// [`Canvas::group_node`]), plus the node's fields notegraph does not use.
fn parse_group(node: &Value, (width, height): (f64, f64)) -> Option<(Group, Map<String, Value>)> {
    let fields = node.as_object()?;
    if fields.get("type")?.as_str()? != "group" {
        return None;
    }
    let id = NodeId::from(fields.get("id")?.as_str()?);
    let at = |key: &str| fields.get(key).and_then(Value::as_f64);
    let (x, y, w, h) = (at("x")?, at("y")?, at("width")?, at("height")?);
    let (mx, my) = (grid::GROUP_MARGIN.0 as f64, grid::GROUP_MARGIN.1 as f64);
    let cell = |x: f64, y: f64| Cell {
        col: (x / width).round() as i64,
        row: (y / height).round() as i64,
    };
    let from = cell(x + mx, y + my);
    let note_height = height - ROW_GAP as f64;
    let to = cell(x + w - mx - NODE_WIDTH as f64, y + h - my - note_height);
    let to = Cell {
        col: to.col.max(from.col),
        row: to.row.max(from.row),
    };
    let mut group = Group::new(id, from, to);
    group.color = fields
        .get("color")
        .and_then(Value::as_str)
        .map(str::to_owned);
    group.label = fields
        .get("label")
        .and_then(Value::as_str)
        .map(str::to_owned);
    group.background = fields
        .get("notegraphBackground")
        .and_then(Value::as_str)
        .and_then(Wallpaper::parse);
    group.kind = fields
        .get("notegraphKind")
        .and_then(Value::as_str)
        .map_or(GroupKind::Freeform, GroupKind::from_name);
    group.border = fields
        .get("notegraphBorder")
        .and_then(Value::as_str)
        .and_then(BorderTheme::parse);
    let extra = fields
        .iter()
        .filter(|(key, _)| !GROUP_FIELDS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some((group, extra))
}

/// A page from a `text` node, plus the node's fields notegraph does not use.
fn parse_page(node: &Value) -> Option<(Page, Map<String, Value>)> {
    let fields = node.as_object()?;
    let kind = fields.get("type")?.as_str()?;
    if !matches!(kind, "text" | "log" | "textfile") {
        return None;
    }
    let id = NodeId::from(fields.get("id")?.as_str()?);
    let title = fields.get("title").and_then(Value::as_str).unwrap_or("");
    let extra = || {
        fields
            .iter()
            .filter(|(key, _)| !PAGE_FIELDS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    if kind != "text" {
        let input = fields
            .get("inputFile")
            .and_then(Value::as_str)
            .unwrap_or("");
        let log = match kind {
            "log" => parse_log(fields),
            _ => log::file(input.to_owned()),
        };
        let mut page = Page::from_log(id, title.to_owned(), log);
        page.set_color(
            fields
                .get("color")
                .and_then(Value::as_str)
                .map(str::to_owned),
        );
        page.set_border(
            fields
                .get("notegraphBorder")
                .and_then(Value::as_str)
                .and_then(BorderTheme::parse),
        );
        return Some((page, extra()));
    }
    let text = fields.get("text").and_then(Value::as_str).unwrap_or("");
    let paragraphs = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n')
            .map(|p| p.strip_suffix('\r').unwrap_or(p).to_owned())
            .collect()
    };
    let mut page = Page::from_parts(id, title.to_owned(), paragraphs);
    let color = fields
        .get("color")
        .and_then(Value::as_str)
        .map(str::to_owned);
    page.set_color(color);
    page.set_border(
        fields
            .get("notegraphBorder")
            .and_then(Value::as_str)
            .and_then(BorderTheme::parse),
    );
    Some((page, extra()))
}

/// The input file and sessions of a `log` node.
fn parse_log(fields: &Map<String, Value>) -> Log {
    let input = fields
        .get("inputFile")
        .and_then(Value::as_str)
        .unwrap_or("");
    let sessions = fields
        .get("sessions")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, session)| {
            let session = session.as_object()?;
            let text = session.get("text").and_then(Value::as_str).unwrap_or("");
            let name = session.get("name").and_then(Value::as_str);
            Some((
                key.clone(),
                LogSession {
                    name: name.filter(|n| !n.is_empty()).map(str::to_owned),
                    text: text.to_owned(),
                },
            ))
        })
        .collect();
    Log::new(input.to_owned(), sessions)
}

/// A node's position and size on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// Places pages as left-to-right trees following links: each page's
/// linked pages not placed yet sit in the next column, starting level with
/// it. Each page not reached from an earlier one starts a new tree below
/// the previous one.
pub fn layout(document: &Document) -> HashMap<NodeId, Rect> {
    layout_with(document, NODE_WIDTH, node_height)
}

/// [`layout`] with nodes `width` wide and as tall as `height` says, for
/// views that show notes at a size of their own.
pub fn layout_with(
    document: &Document,
    width: i64,
    height: impl Fn(&Page) -> i64,
) -> HashMap<NodeId, Rect> {
    let pages = document.pages();
    let tree = Tree {
        pages,
        neighbours: neighbours(document),
        width,
        height: &height,
    };
    let mut placed = vec![None; pages.len()];
    let mut next_y = 0;
    for i in 0..pages.len() {
        if placed[i].is_none() {
            next_y = tree.place(i, 0, next_y, &mut placed);
        }
    }
    pages
        .iter()
        .zip(placed)
        .filter_map(|(page, rect)| Some((page.id().clone(), rect?)))
        .collect()
}

/// For each page, by index, the pages linked to it, in link order. Built
/// once, so laying out is linear in pages and links.
fn neighbours(document: &Document) -> Vec<Vec<usize>> {
    let pages = document.pages();
    let index: HashMap<&NodeId, usize> = pages
        .iter()
        .enumerate()
        .map(|(i, page)| (page.id(), i))
        .collect();
    let mut neighbours = vec![Vec::new(); pages.len()];
    for link in document.links() {
        let [a, b]: &[End; 2] = &link.ends;
        if let (Some(&i), Some(&j)) = (index.get(&a.page), index.get(&b.page)) {
            neighbours[i].push(j);
            if i != j {
                neighbours[j].push(i);
            }
        }
    }
    neighbours
}

/// What the tree layout places, and how big.
struct Tree<'a> {
    pages: &'a [Page],
    neighbours: Vec<Vec<usize>>,
    width: i64,
    height: &'a dyn Fn(&Page) -> i64,
}

impl Tree<'_> {
    /// Places page `i` at `depth`, `y` and its unplaced children to the
    /// right. Returns the y just below everything placed.
    fn place(&self, i: usize, depth: i64, y: i64, placed: &mut [Option<Rect>]) -> i64 {
        let height = (self.height)(&self.pages[i]);
        placed[i] = Some(Rect {
            x: depth * (self.width + COLUMN_GAP),
            y,
            width: self.width,
            height,
        });
        let mut child_y = y;
        for &child in &self.neighbours[i] {
            if placed[child].is_none() {
                child_y = self.place(child, depth + 1, child_y, placed);
            }
        }
        (y + height + ROW_GAP).max(child_y)
    }
}

/// The grid's column and row pitch in the file: a column a node and a
/// gap wide, a row the tallest node and a gap tall, so nodes never
/// overlap in other viewers.
fn grid_pitch(document: &Document) -> (i64, i64) {
    let tallest = document.pages().iter().map(node_height).max();
    (
        NODE_WIDTH + COLUMN_GAP,
        tallest.unwrap_or(NODE_BASE_HEIGHT) + ROW_GAP,
    )
}

fn node_height(page: &Page) -> i64 {
    let rows: usize = std::iter::once(page.title())
        .chain(page.paragraphs())
        .map(|line| line.chars().count().div_ceil(ROW_CHARS).max(1))
        .sum();
    NODE_BASE_HEIGHT + ROW_HEIGHT * rows as i64
}

/// Joins the `open` and `edited` id arrays onto one line each, so the
/// volatile recency lists diff as a single line. The pretty printer puts
/// each element on its own line; only these two keys' arrays are
/// collapsed.
fn collapse_id_arrays(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let mut lines = json.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let key = ["\"open\": [", "\"edited\": ["]
            .into_iter()
            .find(|k| trimmed == *k);
        if key.is_some() {
            let indent = &line[..line.len() - trimmed.len()];
            let mut items: Vec<&str> = Vec::new();
            let mut closer = "]";
            for l in lines.by_ref() {
                let lt = l.trim();
                if lt == "]" || lt == "]," {
                    closer = lt;
                    break;
                }
                items.push(lt.trim_end_matches(','));
            }
            out.push_str(indent);
            out.push_str(trimmed);
            if !items.is_empty() {
                out.push(' ');
                out.push_str(&items.join(", "));
            }
            out.push_str(closer);
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn the_open_and_edited_lists_save_capped_and_on_one_line() {
        let mut canvas = sample();
        // Pages must exist to be saved; open and edited list 15 of them.
        let mut document = Document::new();
        let mut ids = Vec::new();
        for i in 0..15 {
            let id = document.create_page();
            document.page_mut(&id).unwrap().insert(&format!("page {i}"));
            ids.push(id);
        }
        canvas.document = document;
        canvas.open = ids.clone();
        canvas.edited = ids;
        let json = canvas.to_json();
        let open_line = json.lines().find(|l| l.contains("\"open\":")).unwrap();
        // Two quotes around the key plus two per element.
        assert_eq!((open_line.matches('"').count() - 2) / 2, 10, "capped at 10");
        assert!(json.lines().filter(|l| l.contains("\"open\":")).count() == 1);
        assert_eq!(
            json.lines().filter(|l| l.contains("\"edited\":")).count(),
            1
        );
        // Still valid JSON, and loads back capped.
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.open.len(), 10);
    }

    fn sample() -> Canvas {
        let mut document = Document::new();
        let root = document.pages()[0].id().clone();
        let page = document.page_mut(&root).unwrap();
        page.insert("Root\nfirst thought\nsecond thought");
        let child = document.create_linked_page(&root, 2).unwrap();
        document.page_mut(&child).unwrap().insert("Child\nbody");
        let second = document.create_linked_page(&root, 2).unwrap();
        document.page_mut(&second).unwrap().insert("Second child");
        let link = document.add_link((&root, 1), (&child, 1), "").unwrap();
        document.set_label(link, "because");
        Canvas {
            open: vec![child.clone(), root],
            edited: vec![child],
            ..Canvas::new(document)
        }
    }

    fn titles<'d>(doc: &'d Document, page: &NodeId, line: usize) -> Vec<(&'d str, usize)> {
        doc.connections(page, line)
            .iter()
            .map(|c| (doc.page(&c.page).unwrap().title(), c.line))
            .collect()
    }

    /// The worked example in `docs/AGENT_NOTES.md` reads as the guide
    /// says: every edge a link between the paragraphs it names, the group
    /// round the plan and its steps, and the tag a title only.
    #[test]
    fn the_agent_guides_example_reads_as_described() {
        let json = include_str!("../../../docs/examples/agent-reply.canvas");
        let canvas = Canvas::from_json(json).unwrap();
        let doc = &canvas.document;
        assert!(canvas.extra_edges.is_empty(), "every edge is a link");
        assert_eq!(doc.links().len(), 14, "no link merged into another");
        let text = |id: &str, line: usize| {
            let page = doc.page(&NodeId::from(id)).unwrap();
            page.buffer().line(line).to_owned()
        };
        let ends = |link: &Link| {
            link.ends
                .clone()
                .map(|end| (end.page.as_str().to_owned(), doc.line_of(&end).unwrap()))
        };
        let joined = |a: (&str, usize), b: (&str, usize)| {
            doc.links().iter().any(|link| {
                let [x, y] = ends(link);
                let (a, b) = ((a.0.to_owned(), a.1), (b.0.to_owned(), b.1));
                (x == a && y == b) || (x == b && y == a)
            })
        };
        // Paragraph 3 of the user's note, after a blank one, is line 4.
        assert_eq!(text("kitchen", 4), "Not sure about flooring.");
        assert!(joined(("floor-q", 0), ("kitchen", 4)));
        assert_eq!(text("plan", 2), "1. Measure and sketch the layout");
        assert!(joined(("plan", 2), ("step-1", 0)));
        assert!(joined(("step-1", 0), ("step-2", 0)), "steps chained");
        assert!(joined(("step-3", 1), ("floor-q", 0)));
        assert!(doc.page(&NodeId::from("open-q")).unwrap().is_title_only());
        let [group] = doc.groups() else {
            panic!("one group")
        };
        let cell = |col, row| Cell { col, row };
        assert_eq!((group.from, group.to), (cell(3, 0), cell(4, 3)));
        assert_eq!(group.label.as_deref(), Some("Renovation Plan..."));
        let reply = doc.page(&NodeId::from("reply-1")).unwrap();
        assert_eq!(reply.cell(), Some(cell(2, 1)));
        assert_eq!(canvas.open[0].as_str(), "plan");
    }

    #[test]
    fn unknown_notegraph_fields_survive_a_load_and_save() {
        let json = r#"{"nodes":[],"edges":[],
            "notegraph":{"open":[],"future":{"x":1},"grid":{"width":640,"height":400}}}"#;
        let canvas = Canvas::from_json(json).unwrap();
        let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        assert_eq!(saved["notegraph"]["future"], json!({"x": 1}));
        assert!(saved["notegraph"]["open"].is_array(), "its own fields too");
    }

    #[test]
    fn groups_round_trip_round_their_cells_keeping_unknown_fields() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none");
        doc.create_linked_page(&root, 1).unwrap();
        let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 });
        doc.set_group_color(&id, Some("4".into()));
        doc.set_group_background(&id, Some(Wallpaper::Marble));
        doc.set_group_label(&id, Some("Ideas".into()));
        let json = Canvas::new(doc).to_json();
        let mut value: Value = serde_json::from_str(&json).unwrap();
        let nodes = value["nodes"].as_array_mut().unwrap();
        assert_eq!(nodes[0]["type"], "group", "groups come first");
        nodes[0]["label"] = json!("Ideas");
        let loaded = Canvas::from_json(&value.to_string()).unwrap();
        let group = &loaded.document.groups()[0];
        assert_eq!(
            (group.from, group.to),
            (Cell { col: 0, row: 0 }, Cell { col: 1, row: 0 })
        );
        assert_eq!(group.color.as_deref(), Some("4"));
        assert_eq!(group.background, Some(Wallpaper::Marble));
        assert_eq!(group.label.as_deref(), Some("Ideas"));
        assert_eq!(value["nodes"][0]["notegraphBackground"], "marble");
        let again: Value = serde_json::from_str(&loaded.to_json()).unwrap();
        assert_eq!(again["nodes"][0]["label"], "Ideas");
        assert_eq!(again["nodes"][0]["x"], value["nodes"][0]["x"]);
        assert_eq!(again["nodes"][0]["height"], value["nodes"][0]["height"]);
    }

    #[test]
    fn a_resized_notes_flag_and_dimensions_round_trip() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let a = doc.create_linked_page(&root, 1).unwrap();
        doc.page_mut(&a).unwrap().insert("A");
        grid::move_note(&mut doc, &a, Cell { col: 2, row: 0 });
        doc.page_mut(&root)
            .unwrap()
            .set_dimensions(Some((900, 300)));
        let json = Canvas::new(doc).to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        let node = value["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == root.as_str())
            .unwrap();
        assert_eq!(node["notegraphDimensions"], json!(true), "the flag");
        assert_eq!(node["width"], json!(900), "the size is the node's own");
        assert_eq!(node["height"], json!(300));
        let other = value["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == a.as_str())
            .unwrap();
        assert!(
            other.get("notegraphDimensions").is_none(),
            "unresized: no flag"
        );
        let loaded = Canvas::from_json(&json).unwrap();
        let page = loaded.document.page(&root).unwrap();
        assert_eq!(page.dimensions(), Some((900, 300)));
        assert_eq!(page.cell(), Some(Cell { col: 0, row: 0 }), "the cell stays");
        assert_eq!(loaded.document.page(&a).unwrap().dimensions(), None);
        // Writes back the same.
        let again: Value = serde_json::from_str(&loaded.to_json()).unwrap();
        let node = again["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == root.as_str())
            .unwrap();
        assert_eq!(node["notegraphDimensions"], json!(true));
        assert_eq!(node["width"], json!(900));
        assert_eq!(node["height"], json!(300));
        // Clearing the size drops the flag; a flag without valid
        // dimensions reads as unresized.
        let mut doc = loaded.document;
        doc.page_mut(&root).unwrap().set_dimensions(None);
        let plain: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
        let node = plain["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == root.as_str())
            .unwrap();
        assert!(node.get("notegraphDimensions").is_none());
        let mut value: Value = serde_json::from_str(&json).unwrap();
        value["nodes"][0]["width"] = json!(-5);
        let loaded = Canvas::from_json(&value.to_string()).unwrap();
        assert_eq!(
            loaded.document.page(&root).unwrap().dimensions(),
            None,
            "invalid dimensions are ignored"
        );
    }

    #[test]
    fn group_fields_set_through_the_grid_api_round_trip() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none");
        let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 0, row: 0 });
        grid::set_group_label(&mut doc, &id, Some("Solo".into()));
        grid::set_group_color(&mut doc, &id, Some("2".into()));
        let canvas = Canvas::new(doc);
        let json = canvas.to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["nodes"][0]["type"], "group");
        assert_eq!(value["nodes"][0]["label"], "Solo");
        assert_eq!(value["nodes"][0]["color"], "2");
        let loaded = Canvas::from_json(&json).unwrap();
        let group = &loaded.document.groups()[0];
        assert_eq!(group.label.as_deref(), Some("Solo"));
        assert_eq!(group.color.as_deref(), Some("2"));
        assert_eq!(grid::notes_in_group(&loaded.document, group), vec![root]);
        // A blank label clears it through the same API, and saves clear.
        let mut doc = loaded.document;
        grid::set_group_label(&mut doc, &id, Some("  ".into()));
        assert_eq!(doc.group(&id).unwrap().label, None);
        let value: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
        assert!(value["nodes"][0].get("label").is_none());
    }

    #[test]
    fn group_kinds_round_trip_and_missing_or_unknown_read_as_freeform() {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none");
        let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 });
        // The default kind is left out of the file, so old files load
        // the same way.
        let value: Value = serde_json::from_str(&Canvas::new(doc.clone()).to_json()).unwrap();
        assert!(
            value["nodes"][0].get("notegraphKind").is_none(),
            "freeform is not written"
        );
        assert_eq!(
            Canvas::from_json(&Canvas::new(doc.clone()).to_json())
                .unwrap()
                .document
                .group(&id)
                .unwrap()
                .kind,
            grid::GroupKind::Freeform
        );
        // Each kind is written under its name and reads back.
        for kind in grid::GroupKind::ALL {
            let mut doc = doc.clone();
            grid::set_group_kind(&mut doc, &id, kind);
            let json = Canvas::new(doc).to_json();
            let value: Value = serde_json::from_str(&json).unwrap();
            match kind.name() {
                Some(name) => assert_eq!(value["nodes"][0]["notegraphKind"], name),
                None => assert!(value["nodes"][0].get("notegraphKind").is_none()),
            }
            let loaded = Canvas::from_json(&json).unwrap();
            let group = loaded.document.group(&id).unwrap();
            assert_eq!(group.kind, kind);
            assert_eq!(
                grid::notes_in_group(&loaded.document, group),
                vec![root.clone()]
            );
        }
        // A file from before kinds existed (or a newer build's unknown
        // kind) reads as freeform.
        let old = r#"{"nodes":[
            {"id":"g","type":"group","x":-120,"y":-60,"width":1160,"height":400},
            {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"title":"A","text":""},
            {"id":"b","type":"text","x":640,"y":0,"width":400,"height":60,"title":"B","text":""}],
            "edges":[],"notegraph":{"grid":{"width":640,"height":400}}}"#;
        let canvas = Canvas::from_json(old).unwrap();
        assert_eq!(
            canvas.document.groups()[0].kind,
            grid::GroupKind::Freeform,
            "no notegraphKind: the default"
        );
        let mut weird = serde_json::from_str::<Value>(old).unwrap();
        weird["nodes"][0]["notegraphKind"] = json!("spiral");
        let canvas = Canvas::from_json(&weird.to_string()).unwrap();
        assert_eq!(
            canvas.document.groups()[0].kind,
            grid::GroupKind::Freeform,
            "an unknown kind: the default"
        );
    }

    #[test]
    fn note_and_group_borders_round_trip_and_missing_or_unknown_read_as_unset() {
        use crate::settings::BorderTheme;
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root).unwrap().insert("Root\none");
        let (id, _) = grid::add_group(&mut doc, Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 });
        // Every theme writes under its name and reads back, on notes and
        // groups alike.
        for theme in BorderTheme::ALL {
            let mut doc = doc.clone();
            doc.page_mut(&root).unwrap().set_border(Some(theme));
            doc.set_group_border(&id, Some(theme));
            let json = Canvas::new(doc).to_json();
            let value: Value = serde_json::from_str(&json).unwrap();
            let nodes = value["nodes"].as_array().unwrap();
            let group_node = nodes.iter().find(|n| n["type"] == "group").unwrap();
            let note_node = nodes.iter().find(|n| n["type"] == "text").unwrap();
            assert_eq!(group_node["notegraphBorder"], theme.name());
            assert_eq!(note_node["notegraphBorder"], theme.name());
            let loaded = Canvas::from_json(&json).unwrap();
            assert_eq!(loaded.document.page(&root).unwrap().border(), Some(theme));
            assert_eq!(loaded.document.group(&id).unwrap().border, Some(theme));
        }
        doc.page_mut(&root)
            .unwrap()
            .set_border(Some(BorderTheme::Square));
        doc.set_group_border(&id, Some(BorderTheme::Square));
        let json = Canvas::new(doc).to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        let nodes = value["nodes"].as_array().unwrap();
        let group_node = nodes.iter().find(|n| n["type"] == "group").unwrap();
        let note_node = nodes.iter().find(|n| n["type"] == "text").unwrap();
        assert_eq!(group_node["notegraphBorder"], "square");
        assert_eq!(note_node["notegraphBorder"], "square");
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(
            loaded.document.page(&root).unwrap().border(),
            Some(BorderTheme::Square)
        );
        assert_eq!(
            loaded.document.group(&id).unwrap().border,
            Some(BorderTheme::Square)
        );
        // Absent or unknown reads as unset; clearing is not written.
        let mut weird: Value = serde_json::from_str(&json).unwrap();
        for node in weird["nodes"].as_array_mut().unwrap() {
            node["notegraphBorder"] = json!("spiral");
        }
        let loaded = Canvas::from_json(&weird.to_string()).unwrap();
        assert_eq!(loaded.document.page(&root).unwrap().border(), None);
        assert_eq!(loaded.document.group(&id).unwrap().border, None);
        let mut doc = loaded.document;
        doc.page_mut(&root).unwrap().set_border(None);
        doc.set_group_border(&id, None);
        let value: Value = serde_json::from_str(&Canvas::new(doc).to_json()).unwrap();
        for node in value["nodes"].as_array().unwrap() {
            assert!(
                node.get("notegraphBorder").is_none(),
                "unset is not written"
            );
        }
    }

    #[test]
    fn groups_saved_with_the_old_row_gap_keep_their_cells() {
        // Rows were 80 apart and groups had 20 to spare above and below:
        // a group round cells (0, 0) to (1, 1) of 60-tall notes.
        let json = r#"{"nodes":[
            {"id":"g","type":"group","x":-60,"y":-20,"width":1160,"height":240},
            {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"title":"A","text":""},
            {"id":"b","type":"text","x":640,"y":140,"width":400,"height":60,"title":"B","text":""}],
            "edges":[],"notegraph":{"grid":{"width":640,"height":140}}}"#;
        let canvas = Canvas::from_json(json).unwrap();
        let group = &canvas.document.groups()[0];
        assert_eq!(
            (group.from, group.to),
            (Cell { col: 0, row: 0 }, Cell { col: 1, row: 1 })
        );
    }

    #[test]
    fn groups_without_a_notegraph_grid_are_kept_as_they_are() {
        let json = r#"{"nodes":[{"id":"g","type":"group","x":5,"y":6,"width":7,"height":8},
            {"id":"a","type":"text","x":0,"y":0,"width":400,"height":60,"text":"A"}],"edges":[]}"#;
        let canvas = Canvas::from_json(json).unwrap();
        assert!(canvas.document.groups().is_empty());
        let out: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        let group = out["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == "g")
            .unwrap();
        assert_eq!(group["x"], 5);
    }

    #[test]
    fn settings_are_optional_and_round_trip() {
        let json = sample().to_json();
        assert!(!json.contains("\"settings\""), "no settings, no object");
        assert!(Canvas::from_json(&json).unwrap().settings.is_empty());

        let mut canvas = sample();
        canvas.settings = serde_json::from_value(json!({"font_size": 20, "font": "Hack"})).unwrap();
        let loaded = Canvas::from_json(&canvas.to_json()).unwrap();
        assert_eq!(loaded.settings, canvas.settings);
        let mut top: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        assert_eq!(top["settings"]["font_size"], 20);
        top["settings"] = json!(3);
        assert!(Canvas::from_json(&top.to_string()).is_err());
    }

    #[test]
    fn round_trips_pages_links_labels_and_order() {
        let original = sample();
        let loaded = Canvas::from_json(&original.to_json()).unwrap();

        assert_eq!(loaded.open, original.open);
        assert_eq!(loaded.edited, original.edited);
        let doc = &loaded.document;
        let root = &doc.pages()[0];
        assert_eq!(root.title(), "Root");
        let paragraphs: Vec<_> = root.paragraphs().collect();
        assert_eq!(paragraphs, ["first thought", "second thought"]);
        assert_eq!(titles(doc, root.id(), 1), [("Child", 1)]);
        assert_eq!(
            titles(doc, root.id(), 2),
            [("Second child", 0), ("Child", 0)],
            "title-only pages first"
        );
        let labels: Vec<&str> = doc.links().iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["", "", "because"]);
    }

    #[test]
    fn an_edge_from_a_page_to_itself_is_not_a_link() {
        let mut json: Value = serde_json::from_str(&sample().to_json()).unwrap();
        let id = json["nodes"][0]["id"].clone();
        let edge = serde_json::json!({
            "id": "self", "fromNode": id, "toNode": id, "toParagraph": 1,
        });
        json["edges"].as_array_mut().unwrap().push(edge);
        let loaded = Canvas::from_json(&json.to_string()).unwrap();
        assert_eq!(loaded.document.links().len(), 3);
        let saved: Value = serde_json::from_str(&loaded.to_json()).unwrap();
        let kept = saved["edges"].as_array().unwrap();
        assert!(kept.iter().any(|e| e["id"] == "self"), "kept verbatim");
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

        let edge = &json["edges"][0];
        assert_eq!(edge["fromNode"], node["id"]);
        assert_eq!(edge["fromParagraph"], 1);
        assert!(edge.get("toParagraph").is_none(), "a whole-page end");
        assert_eq!(edge["fromSide"], "right");
        let labelled = &json["edges"][2];
        assert_eq!(labelled["toParagraph"], 0);
        assert_eq!(labelled["label"], "because");
    }

    #[test]
    fn the_session_is_kept_under_notegraph_state_only_when_not_fresh() {
        use crate::session::View;
        let fresh = sample();
        let value: Value = serde_json::from_str(&fresh.to_json()).unwrap();
        assert!(value["notegraph"].get("state").is_none(), "nothing to keep");

        let mut canvas = sample();
        canvas.session.view = View::Map;
        canvas.session.cursor = Some(crate::Cursor { line: 1, col: 4 });
        let json = canvas.to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["notegraph"]["state"]["view"], "map");
        let back = Canvas::from_json(&json).unwrap();
        assert_eq!(back.session, canvas.session);
    }

    #[test]
    fn foreign_content_is_preserved() {
        let json = r#"{
            "nodes": [
                {"id": "a", "type": "text", "x": 5, "y": 5, "width": 10, "height": 10,
                 "text": "line one\nline two", "color": "4", "subjects": ["s"]},
                {"id": "b", "type": "text", "x": 0, "y": 0, "width": 1, "height": 1,
                 "title": "B"},
                {"id": "g", "type": "group", "x": 0, "y": 0, "width": 1, "height": 1}
            ],
            "edges": [
                {"id": "e", "fromNode": "a", "toNode": "g"},
                {"id": "x", "fromNode": "a", "toNode": "b", "color": "1"}
            ],
            "custom": true
        }"#;
        let canvas = Canvas::from_json(json).unwrap();
        let page = &canvas.document.pages()[0];
        assert_eq!(page.title(), "");
        assert_eq!(page.paragraphs().count(), 2);
        assert_eq!(canvas.document.links().len(), 1, "a page-to-page edge");

        let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        assert_eq!(saved["nodes"][0]["color"], "4");
        assert_eq!(saved["nodes"][0]["subjects"], json!(["s"]));
        assert_eq!(saved["nodes"][0]["text"], "line one\nline two");
        assert!(saved["nodes"][0].get("title").is_none());
        assert_eq!(saved["nodes"][2]["type"], "group");
        let link = &saved["edges"][0];
        assert_eq!((&link["id"], &link["color"]), (&json!("x"), &json!("1")));
        assert!(link.get("fromParagraph").is_none());
        assert_eq!(saved["edges"][1]["id"], "e");
        assert_eq!(saved["custom"], true);
        // Colors are read into the notes and links, and written back.
        assert_eq!(page.color(), Some("4"));
        assert_eq!(canvas.document.links()[0].color.as_deref(), Some("1"));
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
    fn notes_arranged_by_hand_keep_their_cells_through_the_file() {
        let mut canvas = sample();
        let unarranged: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        assert!(unarranged["notegraph"].get("grid").is_none());
        let reread = Canvas::from_json(&canvas.to_json()).unwrap();
        assert!(!grid::arranged(&reread.document), "laid out, not arranged");

        let child = canvas.document.pages()[1].id().clone();
        grid::move_note(&mut canvas.document, &child, Cell { col: 3, row: 4 });
        let json = canvas.to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        let grid = &value["notegraph"]["grid"];
        let (width, height) = (
            grid["width"].as_i64().unwrap(),
            grid["height"].as_i64().unwrap(),
        );
        assert_eq!(width, NODE_WIDTH + COLUMN_GAP);
        let node = value["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == json!(child.as_str()))
            .unwrap();
        assert_eq!(
            (node["x"].as_i64(), node["y"].as_i64()),
            (Some(3 * width), Some(4 * height))
        );
        // Rows are taller than any node, so none overlap in other viewers.
        let tallest = value["nodes"].as_array().unwrap().iter();
        assert!(tallest
            .map(|n| n["height"].as_i64().unwrap())
            .all(|h| h < height));

        let reread = Canvas::from_json(&json).unwrap();
        assert_eq!(grid::cells(&reread.document), grid::cells(&canvas.document));
        assert_eq!(
            reread.document.page(&child).unwrap().cell(),
            Some(Cell { col: 3, row: 4 })
        );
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
    fn layout_with_uses_the_given_heights() {
        let canvas = sample();
        let positions = layout_with(&canvas.document, 300, |_| 10);
        let pages = canvas.document.pages();
        let (root, child, second) = (pages[0].id(), pages[1].id(), pages[2].id());
        assert_eq!((positions[root].width, positions[root].height), (300, 10));
        assert_eq!(positions[child].x, 300 + COLUMN_GAP);
        assert_eq!(positions[child].y, 0);
        assert_eq!(positions[second].y, 10 + ROW_GAP);
    }

    #[test]
    fn layout_stacks_children_in_link_order_whichever_end_they_are() {
        let mut document = Document::new();
        let root = document.pages()[0].id().clone();
        document.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let first = document.create_linked_page(&root, 1).unwrap();
        let second = document.create_page();
        document
            .page_mut(&second)
            .unwrap()
            .insert("Second\nto root");
        // Linked from the child's end, and a link of the root to itself.
        document.add_link((&second, 1), (&root, 2), "");
        document.add_link((&root, 1), (&root, 2), "");

        let positions = layout_with(&document, 100, |_| 10);
        let column = 100 + COLUMN_GAP;
        assert_eq!((positions[&root].x, positions[&root].y), (0, 0));
        assert_eq!((positions[&first].x, positions[&first].y), (column, 0));
        assert_eq!(
            (positions[&second].x, positions[&second].y),
            (column, 10 + ROW_GAP),
            "below the first child"
        );
    }

    #[test]
    fn layout_handles_cycles_and_separate_trees() {
        let mut document = Document::new();
        let a = document.pages()[0].id().clone();
        document.page_mut(&a).unwrap().insert("A\nto b");
        let b = document.create_linked_page(&a, 1).unwrap();
        document.page_mut(&b).unwrap().insert("B\nback to a");
        document.add_link((&b, 1), (&a, 0), "");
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
        let empty = canvas.document.create_linked_page(&root, 1).unwrap();
        canvas.open.insert(0, empty.clone());
        let json = canvas.to_json();
        assert!(!json.contains(empty.as_str()));
        let loaded = Canvas::from_json(&json).unwrap();
        assert_eq!(loaded.document.pages().len(), 3);
        assert_eq!(loaded.document.links().len(), 3);
    }

    #[test]
    fn log_notes_round_trip_with_their_sessions_and_links() {
        let json = r#"{"nodes":[
            {"id":"l","type":"log","title":"Build","inputFile":"./b.log","x":0,"y":0,"width":1,"height":1,
             "sessions":{"2026-01-01T09:00:00Z":{"name":"first","text":"a\nb"},
                         "2026-01-02T09:00:00Z":{"text":"c"}}},
            {"id":"n","type":"text","title":"Note","text":"x","x":0,"y":0,"width":1,"height":1}],
          "edges":[{"id":"e","fromNode":"n","fromParagraph":0,"toNode":"l","toParagraph":0}]}"#;
        let canvas = Canvas::from_json(json).unwrap();
        let log = canvas.document.page(&NodeId::from("l")).unwrap();
        assert_eq!(log.buffer().line(1), "(2) session:   input file: ./b.log");
        assert_eq!(
            log.paragraphs().collect::<Vec<_>>(),
            ["c"],
            "the newest shown"
        );
        assert_eq!(
            titles(&canvas.document, &NodeId::from("n"), 1),
            [("Build", 3)]
        );
        let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        let node = &saved["nodes"][0];
        assert_eq!(node["type"], "log");
        assert_eq!(node["inputFile"], "./b.log");
        assert_eq!(node.get("text"), None);
        assert_eq!(
            node["sessions"],
            json!({"2026-01-01T09:00:00Z": {"name": "first", "text": "a\nb"},
                   "2026-01-02T09:00:00Z": {"text": "c"}})
        );
        let edge = &saved["edges"][0];
        assert_eq!(
            (edge["fromParagraph"].clone(), edge["toParagraph"].clone()),
            (json!(0), json!(0))
        );
    }

    #[test]
    fn file_notes_keep_only_their_title_and_file() {
        let json = r#"{"nodes":[{"id":"f","type":"textfile","title":"Todo","inputFile":"./todo.md",
            "x":0,"y":0,"width":1,"height":1}],"edges":[]}"#;
        let canvas = Canvas::from_json(json).unwrap();
        let page = canvas.document.page(&NodeId::from("f")).unwrap();
        assert_eq!(page.buffer().line(1), "input file: ./todo.md");
        let saved: Value = serde_json::from_str(&canvas.to_json()).unwrap();
        let node = &saved["nodes"][0];
        assert_eq!(
            (node["type"].clone(), node["inputFile"].clone()),
            (json!("textfile"), json!("./todo.md"))
        );
        assert_eq!((node.get("text"), node.get("sessions")), (None, None));
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("notegraph-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn write_atomic_creates_directories_and_leaves_no_temp_file() {
        let dir = temp_dir("write-atomic");
        let path = dir.join("nested/notes.canvas");
        write_atomic(&path, "one").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
        write_atomic(&path, "two, longer").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two, longer");
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["notes.canvas"], "the temp file is renamed away");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_atomic_keeps_symlinks_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("write-atomic-link");
        std::fs::create_dir_all(dir.join("real")).unwrap();
        let real = dir.join("real/notes.canvas");
        let link = dir.join("notes.canvas");
        write_atomic(&real, "one").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "two").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "still a link"
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "two");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "permissions kept");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_round_trips_and_layout_document_makes_the_file_arranged() {
        let dir = temp_dir("save-layout");
        let path = dir.join("notes.canvas");
        // An unarranged file: no notegraph.grid, so no cells are read.
        let canvas = sample();
        assert!(!crate::grid::arranged(&canvas.document));
        canvas.save(&path).unwrap();
        let mut loaded = Canvas::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!crate::grid::arranged(&loaded.document));
        // Arranging and saving writes notegraph.grid and the cells, and
        // the saved file reads back arranged.
        crate::grid::layout_document(&mut loaded.document);
        assert!(crate::grid::arranged(&loaded.document));
        loaded.save(&path).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved["notegraph"]["grid"].is_object(), "grid pitch written");
        let again = Canvas::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(crate::grid::arranged(&again.document));
        assert_eq!(
            crate::grid::cells(&again.document),
            crate::grid::cells(&loaded.document)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
