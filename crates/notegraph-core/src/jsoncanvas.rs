//! Reading and writing documents as [JSON Canvas](https://jsoncanvas.org/spec/1.0/).
//!
//! Each page is a `text` node. notegraph extends the format with:
//!
//! - node `title` (string): the page title; `text` holds the paragraphs,
//!   one per line;
//! - edge `fromParagraph` / `toParagraph` (number): the zero-based
//!   paragraph of `fromNode` / `toNode` the link joins; absent means the
//!   whole node (its title). The standard edge `label` is the link label.
//! - edge `fromLines` / `toLines` (array of two numbers, `[first, last]`):
//!   on an end at a file note, the range of the file's lines it names,
//!   counted from 1 as editors do, inclusive; the end is otherwise the
//!   whole note, and any paragraph beside it is ignored. Kept unchanged on
//!   an end at any other note (see [`crate::document::Lines`]).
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
//! session's `text` (string) and, once the user names it, its `name`;
//! and, when set, its `defaults` (string): the default contents written
//! into the input file whenever the app creates it, and `executable`
//! (`true`): the file is made executable, to run from the note.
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
//! unset. A group's `notegraphScratch` (`true`, written only then) marks
//! the box scratch notes go in when the `scratch_group` setting is on.
//! This module is the one mapping layer between those node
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

use crate::document::{Document, End, Lines, Link, LinkId};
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
const PAGE_FIELDS: [&str; 15] = [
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
    "defaults",
    "executable",
    "notegraphDimensions",
    "notegraphBorder",
];
/// Fields notegraph writes on group nodes; other fields are passed through.
const GROUP_FIELDS: [&str; 12] = [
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
    "notegraphScratch",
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
/// The fields naming each end's file lines, in the order of a link's
/// ends; kept with the other fields where they don't apply.
const LINES_FIELDS: [&str; 2] = ["fromLines", "toLines"];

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
        if group.scratch {
            node.insert("notegraphScratch".into(), json!(true));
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
                    .filter(|(key, _)| key != log::DEFAULTS)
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
                let defaults = page.log_defaults();
                if !defaults.is_empty() {
                    node.insert("defaults".into(), json!(defaults));
                }
                if log.executable {
                    node.insert("executable".into(), json!(true));
                }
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
        for (field, lines) in LINES_FIELDS.iter().zip(link.lines) {
            if let Some(lines) = lines {
                edge.insert((*field).into(), json!([lines.first, lines.last]));
            }
        }
        Some(Value::Object(edge))
    }

    /// Adds the link an edge between two pages describes. Returns false
    /// if `edge` is not one (or repeats a link), so it is kept verbatim.
    fn apply_link_edge(&mut self, edge: &Value) -> bool {
        let Some(fields) = edge.as_object() else {
            return false;
        };
        // An end's file lines, where its node is a file note.
        let lines = |node: &str, field: &str| -> Option<Lines> {
            let page = NodeId::from(fields.get(node)?.as_str()?);
            if !self.document.page(&page)?.is_file_note() {
                return None;
            }
            let pair = fields.get(field)?.as_array()?;
            let [first, last] = pair.as_slice() else {
                return None;
            };
            Lines::new(first.as_u64()? as usize, last.as_u64()? as usize)
        };
        let ranges = [
            lines("fromNode", LINES_FIELDS[0]),
            lines("toNode", LINES_FIELDS[1]),
        ];
        let end = |node: &str, paragraph: &str, whole: bool| -> Option<(NodeId, usize)> {
            let page = NodeId::from(fields.get(node)?.as_str()?);
            let p = self.document.page(&page)?;
            let line = match fields.get(paragraph) {
                _ if whole => 0,
                None => 0,
                Some(index) => p.line_of_paragraph(index.as_u64()? as usize),
            };
            let lines = p.buffer().line_count();
            (line < lines).then_some((page, line))
        };
        let (Some(a), Some(b)) = (
            end("fromNode", "fromParagraph", ranges[0].is_some()),
            end("toNode", "toParagraph", ranges[1].is_some()),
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
        let pages = [&a.0, &b.0];
        let mut used = Vec::new();
        for ((field, range), page) in LINES_FIELDS.iter().zip(ranges).zip(pages) {
            if range.is_some() && self.document.set_link_lines(id, page, range) {
                used.push(*field);
            }
        }
        let extra = fields
            .iter()
            .filter(|(key, _)| !LINK_FIELDS.contains(&key.as_str()))
            .filter(|(key, _)| !used.contains(&key.as_str()))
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
    group.scratch = fields
        .get("notegraphScratch")
        .and_then(Value::as_bool)
        .unwrap_or(false);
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
        .filter(|(key, _)| key.as_str() != log::DEFAULTS)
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
    let defaults = fields.get("defaults").and_then(Value::as_str).unwrap_or("");
    let mut log = Log::new(input.to_owned(), sessions, defaults.to_owned());
    log.executable = fields.get("executable").and_then(Value::as_bool) == Some(true);
    log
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
mod tests;
