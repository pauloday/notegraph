// The notes file model for the web viewer: reading, editing and writing
// notegraph's JSON Canvas files (see crates/notegraph-core/src/jsoncanvas.rs
// for the format). It works on the parsed JSON itself, so every field the
// viewer does not know is kept and written back unchanged. No DOM here, so
// it runs under `node --test` too.

/// Canvas units, as the app lays notes out (jsoncanvas.rs).
export const NODE_WIDTH = 400;
export const COLUMN_GAP = 240;
export const ROW_GAP = 120;
const NODE_BASE_HEIGHT = 60;
const ROW_HEIGHT = 24;
const ROW_CHARS = 45;

/// The six canvas colors, `"1"` to `"6"`, as the app's defaults draw them.
export const CANVAS_COLORS = {
  1: "#e03e3e",
  2: "#d9730d",
  3: "#c29b00",
  4: "#2e9d4f",
  5: "#0f9ba8",
  6: "#8250df",
};
export const COLOR_NAMES = ["red", "orange", "yellow", "green", "cyan", "purple"];

/// The CSS color of a node's or edge's `color` field, or null.
export function cssColor(color) {
  if (!color) return null;
  if (CANVAS_COLORS[color]) return CANVAS_COLORS[color];
  return /^#?[0-9a-f]{3}([0-9a-f]{3})?$/i.test(color)
    ? color.startsWith("#") ? color : `#${color}`
    : null;
}

/// Parses a notes file, throwing an Error with a readable message.
export function parse(text) {
  let doc;
  try {
    doc = JSON.parse(text, function (key, value, context) {
      // serde_json writes a whole float as `1108.0`; remember which
      // numbers were written so, to write them back the same way.
      if (typeof value === "number" && Number.isInteger(value) && /[.eE]/.test(context?.source ?? "")) {
        if (!floatKeys.has(this)) floatKeys.set(this, new Set());
        floatKeys.get(this).add(key);
      }
      return value;
    });
  } catch (err) {
    throw new Error(`invalid JSON: ${err.message}`);
  }
  if (!doc || typeof doc !== "object" || Array.isArray(doc)) {
    throw new Error("not a JSON Canvas file: the top level is not an object");
  }
  doc.nodes ??= [];
  doc.edges ??= [];
  if (!Array.isArray(doc.nodes) || !Array.isArray(doc.edges)) {
    throw new Error("not a JSON Canvas file: nodes and edges must be arrays");
  }
  return doc;
}

/// Writes a notes file the way the app does: pretty-printed with sorted
/// keys (serde_json's maps are sorted), `notegraph.open` and
/// `notegraph.edited` on one line each, and a final newline. So a file the
/// app saved and the viewer saves again diffs only where it was edited.
export function serialize(doc) {
  const pretty = JSON.stringify(sortKeys(doc), null, 2).replace(
    new RegExp(`"${FLOAT_MARK}(-?\\d+)"`, "g"),
    "$1.0",
  );
  return collapseIdArrays(pretty);
}

/// The keys of each parsed object (or array) whose whole-number value was
/// written as a float, so `serialize` keeps the `.0`.
const floatKeys = new WeakMap();
const FLOAT_MARK = "@@notegraph-float@@";

function sortKeys(value) {
  const floats = floatKeys.get(value);
  const keep = (key, v) =>
    floats?.has(String(key)) && Number.isInteger(v) && Math.abs(v) < 1e15 ? `${FLOAT_MARK}${v}` : sortKeys(v);
  if (Array.isArray(value)) return value.map((v, i) => keep(i, v));
  if (value && typeof value === "object") {
    const out = {};
    for (const key of Object.keys(value).sort()) out[key] = keep(key, value[key]);
    return out;
  }
  return value;
}

function collapseIdArrays(json) {
  const lines = json.split("\n");
  const out = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const trimmed = line.trimStart();
    if (trimmed === '"open": [' || trimmed === '"edited": [') {
      const items = [];
      let closer = "]";
      for (i++; i < lines.length; i++) {
        const t = lines[i].trim();
        if (t === "]" || t === "],") {
          closer = t;
          break;
        }
        items.push(t.replace(/,$/, ""));
      }
      const indent = line.slice(0, line.length - trimmed.length);
      out.push(`${indent}${trimmed}${items.length ? ` ${items.join(", ")}` : ""}${closer}`);
    } else {
      // JSON.stringify writes an empty array or object as `[]` / `{}`, as
      // serde_json does, so nothing else needs adjusting.
      out.push(line);
    }
  }
  return `${out.join("\n")}\n`;
}

// ---------------------------------------------------------------------------
// Queries

export const isPage = (node) => node.type === "text" || node.type === "log" || node.type === "textfile";
export const isGroup = (node) => node.type === "group";

export function nodeById(doc, id) {
  return doc.nodes.find((n) => n.id === id) ?? null;
}

/// The grid pitch (`notegraph.grid`), or null when notes are not arranged.
export function gridOf(doc) {
  const grid = doc.notegraph?.grid;
  return grid && grid.width > 0 && grid.height > 0 ? grid : null;
}

/// A page's paragraphs: its `text` split into lines, for a log note the
/// newest session's. A note with no text (a tag) has none.
export function paragraphs(node) {
  const text = pageText(node);
  return text === "" ? [] : text.split("\n");
}

function pageText(node) {
  if (node.type === "log" || node.type === "textfile") {
    const session = newestSession(node);
    return session?.text ?? "";
  }
  return typeof node.text === "string" ? node.text : "";
}

/// A log note's newest session as `{key, name, text}`, or null.
export function newestSession(node) {
  const sessions = node.sessions;
  if (!sessions || typeof sessions !== "object") return null;
  const keys = Object.keys(sessions).filter((k) => k !== "").sort();
  const key = keys.at(-1);
  if (key === undefined) return null;
  return { key, ...sessions[key] };
}

/// What a page is called: its title, else a log note's `log: <file>`, else
/// its first paragraph.
export function displayTitle(node) {
  if (node.title) return node.title;
  if (node.type === "log" || node.type === "textfile") {
    const file = (node.inputFile ?? "").split("/").at(-1);
    return `${node.type === "log" ? "log" : "file"}: ${file}`;
  }
  return "";
}

/// Whether a page's text can be edited here: log and file notes take their
/// text from files on the user's machine, so only text notes can.
export const isEditable = (node) => node.type === "text";

const normalTitle = (title) => title.trim().toLowerCase();

/// The page other than `exceptId` already titled `title` (ignoring case
/// and outer spaces), or null. Titles are unique within a file.
export function titleTaken(doc, title, exceptId) {
  if (normalTitle(title) === "") return null;
  return (
    doc.nodes.find(
      (n) => isPage(n) && n.id !== exceptId && normalTitle(n.title ?? "") === normalTitle(title),
    ) ?? null
  );
}

/// The app's estimate of a page node's height, in canvas units.
export function nodeHeight(title, paras) {
  const rows = [title, ...paras]
    .map((line) => Math.max(1, Math.ceil([...line].length / ROW_CHARS)))
    .reduce((a, b) => a + b, 0);
  return NODE_BASE_HEIGHT + ROW_HEIGHT * rows;
}

/// The links touching a page, as edges.
export function linksOf(doc, id) {
  return doc.edges.filter((e) => e.fromNode === id || e.toNode === id);
}

/// The notes a map focused on note `id` shows: it and every note linked
/// to it, as a Set of ids.
export function focusedIds(doc, id) {
  const ids = new Set([id]);
  for (const e of linksOf(doc, id)) ids.add(e.fromNode === id ? e.toNode : e.fromNode);
  return ids;
}

/// The links drawn: every one, or while links are `hidden`, only those
/// of the `selected` note (none with no note selected).
export function shownEdges(doc, hidden, selected) {
  if (!hidden) return doc.edges;
  return doc.edges.filter((e) => selected != null && (e.fromNode === selected || e.toNode === selected));
}

// ---------------------------------------------------------------------------
// Edits. Each changes `doc` in place and returns what the UI needs to say.

/// Maps each old line's index to its new index, for the lines a
/// longest-common-subsequence diff keeps; dropped lines are absent.
export function lineMap(oldLines, newLines) {
  const n = oldLines.length;
  const m = newLines.length;
  // dp[i][j]: LCS length of oldLines[i..] and newLines[j..].
  const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      dp[i][j] =
        oldLines[i] === newLines[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const map = new Map();
  const unmatchedOld = [];
  const unmatchedNew = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (oldLines[i] === newLines[j]) {
      map.set(i++, j++);
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      unmatchedOld.push(i++);
    } else {
      unmatchedNew.push(j++);
    }
  }
  while (i < n) unmatchedOld.push(i++);
  while (j < m) unmatchedNew.push(j++);
  // A line edited in place (one old line out, one new line in, between
  // the same kept neighbours) is the same paragraph changed: keep its
  // links. Pair unmatched lines that sit in the same gap, in order.
  const gapOf = (index, kept) => {
    let gap = 0;
    for (const k of kept) if (k < index) gap++;
    return gap;
  };
  const keptOld = [...map.keys()];
  const keptNew = [...map.values()];
  const byGap = new Map();
  for (const o of unmatchedOld) {
    const g = gapOf(o, keptOld);
    if (!byGap.has(g)) byGap.set(g, { old: [], new: [] });
    byGap.get(g).old.push(o);
  }
  for (const nw of unmatchedNew) {
    const g = gapOf(nw, keptNew);
    if (!byGap.has(g)) byGap.set(g, { old: [], new: [] });
    byGap.get(g).new.push(nw);
  }
  for (const { old, new: added } of byGap.values()) {
    for (let k = 0; k < Math.min(old.length, added.length); k++) map.set(old[k], added[k]);
  }
  return map;
}

/// Sets a text note's title and paragraphs. Links keep to their
/// paragraphs as lines move; links from deleted paragraphs are removed.
/// Returns `{removedLinks}`, or `{error}` when the title is taken.
export function setPage(doc, id, title, text) {
  const node = nodeById(doc, id);
  if (!node || !isEditable(node)) return { error: "This note can't be edited here." };
  title = title.replace(/\n/g, " ");
  const taken = titleTaken(doc, title, id);
  if (taken) return { error: `Another note is already titled “${taken.title}”.` };
  const oldParas = paragraphs(node);
  const newParas = text === "" ? [] : text.split("\n");
  const map = lineMap(oldParas, newParas);
  let removedLinks = 0;
  const remap = (edge, side) => {
    const key = `${side}Paragraph`;
    if (edge[`${side}Node`] !== id || edge[key] === undefined) return true;
    if (!map.has(edge[key])) return false;
    edge[key] = map.get(edge[key]);
    return true;
  };
  doc.edges = doc.edges.filter((edge) => {
    const keep = remap(edge, "from") & remap(edge, "to");
    if (!keep) removedLinks++;
    else renameEdge(edge);
    return keep;
  });
  if (Array.isArray(doc.link_edges)) {
    doc.link_edges = doc.link_edges.filter((le) => {
      for (const end of [le.from, le.to]) {
        if (end?.note !== id || !end.line) continue;
        if (!map.has(end.line - 1)) {
          removedLinks++;
          return false;
        }
        end.line = map.get(end.line - 1) + 1;
      }
      return true;
    });
  }
  node.title = title;
  node.text = newParas.join("\n");
  if (!node.notegraphDimensions) node.height = nodeHeight(title, newParas);
  touch(doc, id, "edited");
  return { removedLinks };
}

/// Gives an edge the app's id, `{from}-p{line}-{to}-p{line}` (line 0 the
/// title), when it already has one of that shape.
function renameEdge(edge) {
  if (!/^.+-p\d+-.+-p\d+$/.test(edge.id ?? "")) return;
  const line = (p) => (p === undefined ? 0 : p + 1);
  edge.id = `${edge.fromNode}-p${line(edge.fromParagraph)}-${edge.toNode}-p${line(edge.toParagraph)}`;
}

/// Puts `id` first in `notegraph.open` or `notegraph.edited`.
export function touch(doc, id, list) {
  doc.notegraph ??= {};
  const ids = (doc.notegraph[list] ?? []).filter((x) => x !== id);
  doc.notegraph[list] = [id, ...ids].slice(0, 10);
}

/// A fresh node id: 16 hex digits, as the app makes them.
export function newId() {
  const bytes = new Uint8Array(8);
  globalThis.crypto.getRandomValues(bytes);
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/// The grid cell `[col, row]` of a page node on an arranged file.
export function cellOf(node, grid) {
  return [Math.round(node.x / grid.width), Math.round(node.y / grid.height)];
}

/// The page sitting in grid cell `[col, row]`, or null.
export function pageAtCell(doc, grid, [col, row], exceptId) {
  return (
    doc.nodes.find((n) => {
      if (!isPage(n) || n.id === exceptId) return false;
      const [c, r] = cellOf(n, grid);
      return c === col && r === row;
    }) ?? null
  );
}

/// Adds an empty text note at canvas point (x, y), in the free grid cell
/// nearest it when the file is arranged. Returns the node.
export function addPage(doc, x, y) {
  const grid = gridOf(doc);
  const node = { id: newId(), type: "text", title: "", text: "", x: 0, y: 0, width: NODE_WIDTH, height: nodeHeight("", []) };
  if (grid) {
    const [col, row] = nearestFreeCell(doc, grid, [Math.floor(x / grid.width), Math.floor(y / grid.height)]);
    node.x = col * grid.width;
    node.y = row * grid.height;
  } else {
    node.x = Math.round(x - NODE_WIDTH / 2);
    node.y = Math.round(y - 30);
  }
  // Pages come after the groups, so other viewers draw groups under them.
  doc.nodes.push(node);
  touch(doc, node.id, "open");
  return node;
}

function nearestFreeCell(doc, grid, [col, row]) {
  // Ring by ring outwards; within a ring, the same row first, then the
  // right before the left.
  for (let r = 0; r < 200; r++) {
    const ring = [];
    for (let dc = -r; dc <= r; dc++) {
      for (let dr = -r; dr <= r; dr++) {
        if (Math.max(Math.abs(dc), Math.abs(dr)) === r) ring.push([dc, dr]);
      }
    }
    ring.sort(([c1, r1], [c2, r2]) => Math.abs(r1) - Math.abs(r2) || (c1 < 0) - (c2 < 0) || Math.abs(c1) - Math.abs(c2));
    for (const [dc, dr] of ring) {
      const cell = [col + dc + 0, row + dr + 0]; // + 0: never -0
      if (!pageAtCell(doc, grid, cell)) return cell;
    }
  }
  return [col, row];
}

/// Moves a page to canvas point (x, y), its top left corner. On an
/// arranged file it snaps to the nearest cell, swapping with a note
/// already there, as the map does.
export function movePage(doc, id, x, y) {
  const node = nodeById(doc, id);
  if (!node) return;
  const grid = gridOf(doc);
  if (!grid) {
    node.x = Math.round(x);
    node.y = Math.round(y);
    return;
  }
  const cell = [Math.round(x / grid.width), Math.round(y / grid.height)];
  const other = pageAtCell(doc, grid, cell, id);
  if (other) {
    other.x = node.x;
    other.y = node.y;
  }
  node.x = cell[0] * grid.width;
  node.y = cell[1] * grid.height;
}

/// Margins a group's box leaves round its cells, across and down: half
/// the gaps between columns and rows (the app's `grid::GROUP_MARGIN`).
export const GROUP_MARGIN = [COLUMN_GAP / 2, ROW_GAP / 2];

/// The cells a group node boxes on an arranged file, `{from, to}` as
/// `[col, row]`, read as the app reads them (`jsoncanvas::parse_group`).
export function groupCells(group, grid) {
  const [mx, my] = GROUP_MARGIN;
  const cell = (x, y) => [Math.round(x / grid.width), Math.round(y / grid.height)];
  const from = cell(group.x + mx, group.y + my);
  const to = cell(group.x + group.width - mx - NODE_WIDTH, group.y + group.height - my - (grid.height - ROW_GAP));
  return { from, to: [Math.max(to[0], from[0]), Math.max(to[1], from[1])] };
}

/// A group's box round the cells from `from` to `to`, as the app writes
/// it: `{x, y, width, height}`.
export function groupBox(grid, [c0, r0], [c1, r1]) {
  const [mx, my] = GROUP_MARGIN;
  const x = c0 * grid.width - mx;
  const y = r0 * grid.height - my;
  const right = c1 * grid.width + NODE_WIDTH + mx;
  const bottom = r1 * grid.height + (grid.height - ROW_GAP) + my;
  return { x, y, width: right - x, height: bottom - y };
}

/// The grid cell `[col, row]` whose band holds canvas point (x, y): the
/// cell and half the gap round it, so the bands tile the canvas.
export function cellBandAt(grid, x, y) {
  return [
    Math.floor((x + (grid.width - NODE_WIDTH) / 2) / grid.width),
    Math.floor((y + ROW_GAP / 2) / grid.height),
  ];
}

/// The bottom right cell a group resized to canvas point (x, y) would
/// reach: the cell whose band holds it, never left of or above the
/// group's top left cell. Null when the file is not arranged.
export function groupResizeCell(doc, group, x, y) {
  const grid = gridOf(doc);
  if (!grid) return null;
  const { from } = groupCells(group, grid);
  const [col, row] = cellBandAt(grid, x, y);
  return [Math.max(col, from[0]), Math.max(row, from[1])];
}

/// Resizes group `id` so its bottom right cell is `to`, its top left cell
/// kept, as the map's "Resize group" does: the notes in its new box are
/// its notes. Returns whether the box changed.
export function resizeGroup(doc, id, to) {
  const grid = gridOf(doc);
  const group = nodeById(doc, id);
  if (!grid || !group || !isGroup(group)) return false;
  const cells = groupCells(group, grid);
  const end = [Math.max(to[0], cells.from[0]), Math.max(to[1], cells.from[1])];
  if (end[0] === cells.to[0] && end[1] === cells.to[1]) return false;
  Object.assign(group, groupBox(grid, cells.from, end));
  return true;
}

/// Deletes a page and every link to it.
export function deletePage(doc, id) {
  doc.nodes = doc.nodes.filter((n) => n.id !== id);
  doc.edges = doc.edges.filter((e) => e.fromNode !== id && e.toNode !== id);
  if (Array.isArray(doc.link_edges)) {
    doc.link_edges = doc.link_edges.filter((le) => le.from?.note !== id && le.to?.note !== id);
  }
  for (const list of ["open", "edited"]) {
    if (doc.notegraph?.[list]) doc.notegraph[list] = doc.notegraph[list].filter((x) => x !== id);
  }
}

/// Sets a node's or edge's color: `"1"`..`"6"`, `#rrggbb`, or null for none.
export function setColor(target, color) {
  if (color) target.color = color;
  else delete target.color;
}

/// Links end `a` to end `b`, each `{node, paragraph}` (paragraph undefined
/// for the whole note), merging as the app's `Document::add_link` does:
/// a link already covering the request (the same, or one to either note's
/// title) is kept, taking `label` if it has none; and a paragraph links to
/// at most one paragraph of another note, so linking it to a second
/// replaces both with one link to that note's title. Returns
/// `{edge, existing}`, or `{error}` for a note linked to itself.
export function addLink(doc, a, b, label = "") {
  if (a.node === b.node) return { error: "A note can't link to itself." };
  a = { ...a };
  b = { ...b };
  const at = (e, side, end) => e[`${side}Node`] === end.node && e[`${side}Paragraph`] === end.paragraph;
  const between = (x, y) => doc.edges.find((e) => (at(e, "from", x) && at(e, "to", y)) || (at(e, "from", y) && at(e, "to", x)));
  // Links from end `x` to a paragraph of `y`'s note other than `y`'s.
  const rivals = (x, y) =>
    doc.edges.filter((e) =>
      [["from", "to"], ["to", "from"]].some(
        ([s, o]) => at(e, s, x) && e[`${o}Node`] === y.node && e[`${o}Paragraph`] !== y.paragraph,
      ),
    );
  const title = (end) => ({ node: end.node, paragraph: undefined });
  for (;;) {
    const covering = between(a, b) ?? between(a, title(b)) ?? between(title(a), b);
    if (covering) {
      if (!covering.label?.trim() && label.trim()) covering.label = label.trim();
      return { edge: covering, existing: true };
    }
    const forward = rivals(a, b);
    const back = rivals(b, a);
    if (!forward.length && !back.length) break;
    for (const [found, widen] of [[forward, b], [back, a]]) {
      if (!found.length) continue;
      widen.paragraph = undefined;
      for (const edge of found) {
        if (!label.trim() && edge.label) label = edge.label;
        deleteLink(doc, edge);
      }
    }
  }
  const edge = { id: "", fromNode: a.node, fromSide: "right", toNode: b.node, toSide: "left" };
  if (a.paragraph !== undefined) edge.fromParagraph = a.paragraph;
  if (b.paragraph !== undefined) edge.toParagraph = b.paragraph;
  if (label.trim()) edge.label = label.trim();
  const line = (p) => (p === undefined ? 0 : p + 1);
  edge.id = `${a.node}-p${line(a.paragraph)}-${b.node}-p${line(b.paragraph)}`;
  doc.edges.push(edge);
  return { edge, existing: false };
}

/// Removes an edge.
export function deleteLink(doc, edge) {
  doc.edges = doc.edges.filter((e) => e !== edge);
}

/// Sets an edge's label, removing it when empty.
export function setLabel(edge, label) {
  label = label.trim();
  if (label) edge.label = label;
  else delete edge.label;
}

/// Ticks or clears the checkbox at the start of paragraph `index`.
export function toggleCheckbox(doc, id, index) {
  const node = nodeById(doc, id);
  const paras = paragraphs(node);
  const para = paras[index];
  const m = /^(\s*[-*+] \[)([ xX])(\] )/.exec(para ?? "");
  if (!m) return;
  paras[index] = m[1] + (m[2] === " " ? "x" : " ") + m[3] + para.slice(m[0].length);
  node.text = paras.join("\n");
  touch(doc, id, "edited");
}
