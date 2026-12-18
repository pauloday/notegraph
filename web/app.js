// notegraph web: the page. Shows a notes file as the map does (notes where
// the file places them, groups, links between paragraphs) and edits it
// through canvas.js. Files come from this computer or a GitHub repository.

import * as model from "./canvas.js";
import { paragraph as renderParagraph, inline } from "./markdown.js";
import { GitHub, parseLocation, formatLocation } from "./github.js";

const $ = (sel) => document.querySelector(sel);
const viewport = $("#viewport");
const world = $("#world");
const groupsLayer = $("#groups");
const edgesLayer = $("#edges");
const notesLayer = $("#notes");
const labelsLayer = $("#labels");
const menu = $("#menu");
const popover = $("#popover");

const TOKEN_KEY = "notegraph-web.github-token";
const SVG = "http://www.w3.org/2000/svg";
/// Below this zoom notes show only their titles (the app's is 42.5%).
const OVERVIEW_ZOOM = 0.425;

const state = {
  doc: null,
  /// `{kind: "github", loc, sha}`, `{kind: "local", name, handle}`.
  source: null,
  dirty: false,
  view: { x: 0, y: 0, zoom: 1 }, // screen = world * zoom + (x, y)
  selected: null,
  editing: null,
  linkFrom: null, // {node, paragraph}
  /// The note the map is focused on: only it and the notes linked to it
  /// show, until a click on empty space.
  focus: null,
  /// Whether links are hidden: only the selected note's are drawn.
  linksHidden: false,
  /// The group being resized from its menu: `{id, to}`, the bottom right
  /// cell the pointer previews, until a click sets it.
  resizing: null,
};

// ---------------------------------------------------------------------------
// Status and file state

let statusTimer;
function status(text, { error = false, sticky = false } = {}) {
  const el = $("#status");
  el.textContent = text;
  el.classList.toggle("error", error);
  clearTimeout(statusTimer);
  if (!sticky && text) statusTimer = setTimeout(() => (el.textContent = ""), error ? 8000 : 4000);
}

function setDirty(dirty) {
  state.dirty = dirty;
  $("#file-name").classList.toggle("dirty", dirty);
}

function changed() {
  setDirty(true);
  render();
}

function sourceName() {
  const s = state.source;
  if (!s) return "";
  return s.kind === "github" ? formatLocation(s.loc) : s.name;
}

function load(text, source) {
  let doc;
  try {
    doc = model.parse(text);
  } catch (err) {
    status(err.message, { error: true });
    return false;
  }
  state.doc = doc;
  state.source = source;
  state.selected = null;
  state.editing = null;
  state.linkFrom = null;
  state.focus = null;
  state.resizing = null;
  viewport.classList.remove("linking");
  setDirty(false);
  $("#file-name").textContent = sourceName();
  $("#file-name").title = sourceName();
  document.title = `${sourceName().split(/[/:]/).at(-1)} · notegraph web`;
  $("#empty").classList.add("hidden");
  for (const id of ["#save", "#new-note", "#fit"]) $(id).disabled = false;
  render();
  showSavedView(doc) || fit();
  const pages = doc.nodes.filter(model.isPage).length;
  status(`${pages} note${pages === 1 ? "" : "s"}, ${doc.edges.length} link${doc.edges.length === 1 ? "" : "s"}`);
  return true;
}

function confirmDiscard() {
  return !state.dirty || confirm("Discard unsaved changes?");
}

window.addEventListener("beforeunload", (e) => {
  if (state.dirty) e.preventDefault();
});

// ---------------------------------------------------------------------------
// View: pan and zoom

function applyView() {
  const { x, y, zoom } = state.view;
  world.style.transform = `translate(${x}px, ${y}px) scale(${zoom})`;
  world.style.setProperty("--inv-zoom", 1 / zoom);
  // Zoomed out, notes show their titles alone, as the map's overview does.
  const overview = zoom < OVERVIEW_ZOOM;
  if (overview !== viewport.classList.contains("overview")) {
    viewport.classList.toggle("overview", overview);
    renderEdges();
  }
  $("#zoom-level").textContent = state.doc ? `${Math.round(zoom * 100)}%` : "";
}

function toWorld(clientX, clientY) {
  const r = viewport.getBoundingClientRect();
  return {
    x: (clientX - r.left - state.view.x) / state.view.zoom,
    y: (clientY - r.top - state.view.y) / state.view.zoom,
  };
}

function zoomAt(clientX, clientY, factor) {
  const r = viewport.getBoundingClientRect();
  const zoom = Math.min(3, Math.max(0.03, state.view.zoom * factor));
  const p = toWorld(clientX, clientY);
  state.view.zoom = zoom;
  state.view.x = clientX - r.left - p.x * zoom;
  state.view.y = clientY - r.top - p.y * zoom;
  applyView();
}

function fit() {
  if (!state.doc) return;
  const nodes = state.doc.nodes.filter((n) => model.isPage(n) || model.isGroup(n));
  const r = viewport.getBoundingClientRect();
  if (!nodes.length) {
    state.view = { x: r.width / 2, y: r.height / 2, zoom: 1 };
    applyView();
    return;
  }
  const left = Math.min(...nodes.map((n) => n.x));
  const top = Math.min(...nodes.map((n) => n.y)) - 40;
  const right = Math.max(...nodes.map((n) => n.x + (n.width ?? model.NODE_WIDTH)));
  const bottom = Math.max(...nodes.map((n) => n.y + (n.height ?? 200)));
  const zoom = Math.min(1, (r.width - 60) / (right - left), (r.height - 60) / (bottom - top));
  state.view = {
    zoom,
    x: (r.width - (right - left) * zoom) / 2 - left * zoom,
    y: (r.height - (bottom - top) * zoom) / 2 - top * zoom,
  };
  applyView();
}

/// Shows the map where the app last showed it (`notegraph.state.map`: the
/// canvas point at the window's centre and the zoom). False when the file
/// has none.
function showSavedView(doc) {
  const map = doc.notegraph?.state?.map;
  if (!map || !Number.isFinite(map.x) || !Number.isFinite(map.y) || !(map.zoom > 0)) return false;
  const r = viewport.getBoundingClientRect();
  const zoom = Math.min(3, Math.max(0.03, map.zoom));
  state.view = { zoom, x: r.width / 2 - map.x * zoom, y: r.height / 2 - map.y * zoom };
  applyView();
  return true;
}

function centerOn(node) {
  const r = viewport.getBoundingClientRect();
  const z = state.view.zoom;
  state.view.x = r.width / 2 - (node.x + (node.width ?? model.NODE_WIDTH) / 2) * z;
  state.view.y = r.height / 2 - (node.y + 100) * z;
  applyView();
}

viewport.addEventListener(
  "wheel",
  (e) => {
    if (!state.doc) return;
    // Let a note being edited, or the selected note, scroll its own text.
    const body = e.target.closest(".note .body, .note textarea");
    const note = e.target.closest(".note");
    if (body && note && (note.dataset.id === state.selected || note.dataset.id === state.editing) && !e.ctrlKey) {
      if (body.scrollHeight > body.clientHeight) return;
    }
    e.preventDefault();
    const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    zoomAt(e.clientX, e.clientY, Math.exp(-delta * (e.ctrlKey ? 0.01 : 0.0015)));
  },
  { passive: false },
);

// ---------------------------------------------------------------------------
// Rendering

function render() {
  const doc = state.doc;
  if (!doc) return;
  const grid = model.gridOf(doc);
  groupsLayer.replaceChildren();
  notesLayer.replaceChildren();
  if (grid) {
    for (const node of doc.nodes.filter(model.isGroup)) groupsLayer.append(renderGroup(node));
  }
  const linked = linkedParagraphs(doc);
  if (state.focus && !model.nodeById(doc, state.focus)) state.focus = null;
  const shown = state.focus ? model.focusedIds(doc, state.focus) : null;
  for (const node of doc.nodes.filter(model.isPage)) {
    if (shown && !shown.has(node.id)) continue;
    notesLayer.append(node.id === state.editing ? renderEditor(node) : renderNote(node, linked.get(node.id)));
  }
  renderEdges();
  applyView();
}

function renderGroup(node) {
  const el = document.createElement("div");
  el.className = "group";
  el.dataset.id = node.id;
  // While it is resized, the box the pointer previews.
  const grid = model.gridOf(state.doc);
  const box = state.resizing?.id === node.id && grid ? model.groupBox(grid, model.groupCells(node, grid).from, state.resizing.to) : node;
  Object.assign(el.style, { left: `${box.x}px`, top: `${box.y}px`, width: `${box.width}px`, height: `${box.height}px` });
  const color = model.cssColor(node.color);
  if (color) el.style.setProperty("--group-color", color);
  if (node.notegraphBorder) el.dataset.border = node.notegraphBorder;
  if (node.label) {
    const label = document.createElement("div");
    label.className = "group-label";
    label.textContent = node.label;
    el.append(label);
  }
  return el;
}

/// Which paragraphs of each note have links: id -> Set of paragraph
/// numbers, -1 for the title.
function linkedParagraphs(doc) {
  const map = new Map();
  const add = (id, p) => {
    if (!map.has(id)) map.set(id, new Set());
    map.get(id).add(p ?? -1);
  };
  for (const e of doc.edges) {
    add(e.fromNode, e.fromParagraph);
    add(e.toNode, e.toParagraph);
  }
  return map;
}

function noteShell(node) {
  const el = document.createElement("div");
  el.className = "note";
  el.dataset.id = node.id;
  const height = node.height ?? model.nodeHeight(node.title ?? "", model.paragraphs(node));
  Object.assign(el.style, {
    left: `${node.x}px`,
    top: `${node.y}px`,
    width: `${node.width ?? model.NODE_WIDTH}px`,
    height: `${Math.max(height, 64)}px`,
  });
  const color = model.cssColor(node.color);
  if (color) el.style.setProperty("--note-color", color);
  if (node.notegraphBorder) el.dataset.border = node.notegraphBorder;
  if (node.id === state.selected) el.classList.add("selected");
  // The note the map is focused on is selected, without the dashes.
  if (node.id === state.focus) el.classList.add("focus");
  if (state.linkFrom?.node === node.id) el.classList.add("link-source-note");
  const body = document.createElement("div");
  body.className = "body";
  el.append(body);
  return { el, body };
}

function renderNote(node, linked) {
  const { el, body } = noteShell(node);
  const title = model.displayTitle(node);
  const titleEl = line(-1, title ? inline(title) : "untitled", "title" + (title ? "" : " untitled"));
  body.append(titleEl);
  if (node.type === "log" || node.type === "textfile") {
    const header = document.createElement("div");
    header.className = "log-header";
    const session = model.newestSession(node);
    header.textContent = `${node.type === "log" ? "log" : "file"}: ${node.inputFile ?? ""}${
      session && node.type === "log" ? ` · ${session.name ?? session.key}` : ""
    } (read-only here)`;
    body.append(header);
  }
  model.paragraphs(node).forEach((text, i) => {
    const { kind, html } = renderParagraph(text);
    body.append(line(i, html, kind));
  });
  for (const child of body.querySelectorAll(".line")) {
    const p = Number(child.dataset.p);
    if (linked?.has(p)) child.classList.add("linked");
    if (state.linkFrom?.node === node.id && state.linkFrom.paragraph === (p < 0 ? undefined : p)) {
      child.classList.add("link-source");
    }
  }
  body.addEventListener("scroll", renderEdges, { passive: true });
  return el;

  function line(p, html, kind) {
    const div = document.createElement("div");
    div.className = `line ${kind}`;
    div.dataset.p = p;
    div.innerHTML = html;
    if (kind !== "empty") {
      const gutter = document.createElement("span");
      gutter.className = "gutter";
      gutter.textContent = "+";
      gutter.title = "Link this to another note";
      div.prepend(gutter);
    }
    return div;
  }
}

function renderEditor(node) {
  const { el, body } = noteShell(node);
  el.classList.add("editing");
  el.style.height = `${Math.max(parseFloat(el.style.height), 260)}px`;
  const title = document.createElement("input");
  title.className = "title-input";
  title.value = node.title ?? "";
  title.placeholder = "Title";
  const text = document.createElement("textarea");
  text.value = node.text ?? "";
  text.placeholder = "One paragraph per line";
  text.spellcheck = true;
  const hint = document.createElement("div");
  hint.className = "edit-hint";
  hint.textContent = "Each line is a paragraph. Esc or click away to finish.";
  body.append(title, text, hint);
  const finish = () => finishEditing(node.id, title.value, text.value);
  for (const input of [title, text]) {
    input.addEventListener("keydown", (e) => {
      if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) {
        e.preventDefault();
        finish();
      } else if (e.key === "Enter" && input === title) {
        e.preventDefault();
        text.focus();
        text.setSelectionRange(0, 0);
      }
    });
  }
  el.addEventListener("focusout", () => {
    // Finish when focus leaves the note entirely.
    setTimeout(() => {
      if (state.editing === node.id && !el.contains(document.activeElement)) finish();
    });
  });
  requestAnimationFrame(() => (node.title ? text : title).focus());
  return el;
}

function startEditing(id) {
  const node = model.nodeById(state.doc, id);
  if (!node) return;
  if (!model.isEditable(node)) {
    status("Log and file notes take their text from files on your machine, so they can't be edited here.", { error: true });
    return;
  }
  state.editing = id;
  state.selected = id;
  render();
}

function finishEditing(id, title, text) {
  if (state.editing !== id) return;
  const node = model.nodeById(state.doc, id);
  if (title.trim() === "" && text.trim() === "") {
    // The app discards empty pages.
    state.editing = null;
    model.deletePage(state.doc, id);
    state.selected = null;
    changed();
    return;
  }
  if (node.title === title && (node.text ?? "") === text) {
    state.editing = null;
    render();
    return;
  }
  const result = model.setPage(state.doc, id, title, text);
  if (result.error) {
    status(result.error, { error: true });
    const input = notesLayer.querySelector(`.note[data-id="${id}"] .title-input`);
    input?.focus();
    return;
  }
  state.editing = null;
  if (result.removedLinks) {
    status(`Removed ${result.removedLinks} link${result.removedLinks === 1 ? "" : "s"} from deleted paragraphs.`);
  }
  changed();
}

/// Where a link meets a note: the middle of its paragraph's line (the
/// title for the whole note), on the note's left or right side, kept
/// inside the note when the paragraph is scrolled out of sight.
function anchor(noteEl, node, paragraph, side) {
  const width = node.width ?? model.NODE_WIDTH;
  const x = node.x + (side === "right" ? width : 0);
  const body = noteEl.querySelector(".body");
  const lineEl = noteEl.querySelector(`.line[data-p="${paragraph ?? -1}"]`) ?? noteEl.querySelector(".line, .title-input");
  let y = 20;
  if (lineEl && body) {
    const top = lineEl.offsetTop - body.scrollTop + body.offsetTop;
    y = top + Math.min(lineEl.offsetHeight, 26) / 2 + 3;
    y = Math.max(14, Math.min(noteEl.offsetHeight - 10, y));
  }
  return { x, y: node.y + y };
}

function renderEdges() {
  const doc = state.doc;
  edgesLayer.replaceChildren();
  labelsLayer.replaceChildren();
  if (!doc) return;
  const els = new Map([...notesLayer.children].map((el) => [el.dataset.id, el]));
  for (const edge of model.shownEdges(doc, state.linksHidden, state.selected)) {
    const a = model.nodeById(doc, edge.fromNode);
    const b = model.nodeById(doc, edge.toNode);
    const aEl = els.get(edge.fromNode);
    const bEl = els.get(edge.toNode);
    if (!a || !b || !aEl || !bEl) continue;
    const aw = a.width ?? model.NODE_WIDTH;
    const bw = b.width ?? model.NODE_WIDTH;
    let aSide = "right";
    let bSide = "left";
    if (b.x + bw <= a.x) [aSide, bSide] = ["left", "right"];
    else if (b.x < a.x + aw) [aSide, bSide] = ["right", "right"];
    const p = anchor(aEl, a, edge.fromParagraph, aSide);
    const q = anchor(bEl, b, edge.toParagraph, bSide);
    const reach = Math.max(60, Math.abs(q.x - p.x) / 2);
    const c1 = { x: p.x + (aSide === "right" ? reach : -reach), y: p.y };
    const c2 = { x: q.x + (bSide === "right" ? reach : -reach), y: q.y };
    const d = `M${p.x},${p.y} C${c1.x},${c1.y} ${c2.x},${c2.y} ${q.x},${q.y}`;
    const color = model.cssColor(edge.color) ?? "#9a968c";
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    path.setAttribute("stroke", color);
    if (edge.color) path.setAttribute("stroke-dasharray", "10 6");
    const hit = document.createElementNS(SVG, "path");
    hit.setAttribute("d", d);
    hit.classList.add("hit");
    hit.addEventListener("contextmenu", (e) => edgeMenu(e, edge));
    hit.addEventListener("dblclick", (e) => editLabel(e.clientX, e.clientY, edge));
    edgesLayer.append(path, hit);
    if (edge.label) {
      // The curve's midpoint.
      const mx = (p.x + 3 * c1.x + 3 * c2.x + q.x) / 8;
      const my = (p.y + 3 * c1.y + 3 * c2.y + q.y) / 8;
      const label = document.createElement("div");
      label.className = "label";
      label.textContent = edge.label;
      label.style.left = `${mx}px`;
      label.style.top = `${my}px`;
      if (edge.color) label.style.setProperty("--edge-color", color);
      label.addEventListener("contextmenu", (e) => edgeMenu(e, edge));
      label.addEventListener("click", (e) => editLabel(e.clientX, e.clientY, edge));
      labelsLayer.append(label);
    }
  }
}

// ---------------------------------------------------------------------------
// Pointer: pan, select, drag notes, link

let drag = null;
/// Whether the last press was used up (a checkbox, a gutter, a link's
/// end), so its double-click does not also open the note.
let pressConsumed = false;

viewport.addEventListener("pointerdown", (e) => {
  if (!state.doc || e.button !== 0) return;
  pressConsumed = false;
  if (state.resizing) {
    e.preventDefault();
    pressConsumed = true;
    finishGroupResize();
    return;
  }
  const noteEl = e.target.closest(".note");
  if (e.target.closest(".label, #edges path, #empty button")) return;
  if (noteEl?.classList.contains("editing")) return;

  if (noteEl) {
    const id = noteEl.dataset.id;
    const lineEl = e.target.closest(".line");
    if (e.target.classList.contains("check")) {
      e.preventDefault();
      pressConsumed = true;
      model.toggleCheckbox(state.doc, id, Number(lineEl.dataset.p));
      changed();
      return;
    }
    if (e.target.classList.contains("gutter")) {
      e.preventDefault();
      pressConsumed = true;
      startLink(id, Number(lineEl.dataset.p));
      return;
    }
    if (state.linkFrom) {
      e.preventDefault();
      pressConsumed = true;
      finishLink(id, lineEl ? Number(lineEl.dataset.p) : -1, e);
      return;
    }
    // Let text be selected inside a note that is already selected.
    if (state.selected === id && e.target.closest(".body") && e.detail < 2) {
      drag = { kind: "maybe-note", id, el: noteEl, start: e, moved: false, textSelect: true };
    } else {
      drag = { kind: "maybe-note", id, el: noteEl, start: e, moved: false };
    }
    return;
  }
  if (state.linkFrom) {
    cancelLink();
    return;
  }
  if (state.editing) return; // focusout finishes the edit
  drag = { kind: "pan", start: e, view: { ...state.view } };
  viewport.setPointerCapture(e.pointerId);
  viewport.classList.add("panning");
});

viewport.addEventListener("pointermove", (e) => {
  if (state.resizing) {
    previewGroupResize(e);
    return;
  }
  if (!drag) return;
  const dx = e.clientX - drag.start.clientX;
  const dy = e.clientY - drag.start.clientY;
  if (drag.kind === "pan") {
    state.view.x = drag.view.x + dx;
    state.view.y = drag.view.y + dy;
    applyView();
    drag.moved ||= Math.hypot(dx, dy) > 3;
    return;
  }
  if (drag.kind === "maybe-note" && Math.hypot(dx, dy) > 5) {
    if (drag.textSelect) {
      drag = null;
      return;
    }
    const node = model.nodeById(state.doc, drag.id);
    drag = { kind: "note", id: drag.id, el: drag.el, start: drag.start, origin: { x: node.x, y: node.y } };
    drag.el.classList.add("dragging");
    viewport.setPointerCapture(e.pointerId);
    window.getSelection()?.removeAllRanges();
  }
  if (drag.kind === "note") {
    const z = state.view.zoom;
    drag.el.style.left = `${drag.origin.x + dx / z}px`;
    drag.el.style.top = `${drag.origin.y + dy / z}px`;
    const node = model.nodeById(state.doc, drag.id);
    const saved = { x: node.x, y: node.y };
    node.x = drag.origin.x + dx / z;
    node.y = drag.origin.y + dy / z;
    renderEdges();
    Object.assign(node, saved);
  }
});

viewport.addEventListener("pointerup", (e) => {
  const d = drag;
  drag = null;
  viewport.classList.remove("panning");
  if (!d) return;
  if (d.kind === "pan" && !d.moved) {
    // On a focused map, empty space shows every note again, the
    // selected note still selected.
    if (state.focus) {
      unfocus();
    } else if (state.selected) {
      state.selected = null;
      render();
    }
  } else if (d.kind === "maybe-note") {
    if (state.selected !== d.id) {
      state.selected = d.id;
      render();
    }
  } else if (d.kind === "note") {
    const z = state.view.zoom;
    model.movePage(state.doc, d.id, d.origin.x + (e.clientX - d.start.clientX) / z, d.origin.y + (e.clientY - d.start.clientY) / z);
    state.selected = d.id;
    changed();
  }
});

viewport.addEventListener("dblclick", (e) => {
  const noteEl = e.target.closest(".note");
  if (!noteEl || noteEl.classList.contains("editing") || pressConsumed) return;
  startEditing(noteEl.dataset.id);
});

function startLink(id, p) {
  state.linkFrom = { node: id, paragraph: p < 0 ? undefined : p };
  viewport.classList.add("linking");
  status("Click a paragraph or title of another note to link to it. Esc cancels.", { sticky: true });
  render();
}

function cancelLink() {
  state.linkFrom = null;
  viewport.classList.remove("linking");
  status("");
  render();
}

function finishLink(id, p, e) {
  const from = state.linkFrom;
  const result = model.addLink(state.doc, from, { node: id, paragraph: p < 0 ? undefined : p });
  state.linkFrom = null;
  viewport.classList.remove("linking");
  if (result.error) {
    status(result.error, { error: true });
    render();
    return;
  }
  const { edge, existing } = result;
  const merged = edge.fromParagraph === undefined || edge.toParagraph === undefined;
  status(existing ? "Already linked." : merged && (from.paragraph !== undefined && p >= 0) ? "Linked to the whole note: a paragraph links to one paragraph of a note." : "Linked.");
  changed();
  if (!existing) editLabel(e.clientX, e.clientY, edge);
}

// ---------------------------------------------------------------------------
// Resizing a group: its top left cell stays, its bottom right follows the
// pointer, and a click sets it, as on the app's map.

function startGroupResize(group) {
  const to = model.groupCells(group, model.gridOf(state.doc)).to;
  state.resizing = { id: group.id, to };
  viewport.classList.add("linking");
  status("Move the pointer to size the group; click to set it. Esc or right-click cancels.", { sticky: true });
}

function previewGroupResize(e) {
  const group = model.nodeById(state.doc, state.resizing.id);
  const at = toWorld(e.clientX, e.clientY);
  const to = group && model.groupResizeCell(state.doc, group, at.x, at.y);
  if (!to) return cancelGroupResize();
  if (to[0] === state.resizing.to[0] && to[1] === state.resizing.to[1]) return;
  state.resizing.to = to;
  render();
}

function finishGroupResize() {
  const { id, to } = state.resizing;
  endGroupResize();
  if (model.resizeGroup(state.doc, id, to)) changed();
  else render();
}

function cancelGroupResize() {
  endGroupResize();
  render();
}

function endGroupResize() {
  state.resizing = null;
  viewport.classList.remove("linking");
  status("");
}

// ---------------------------------------------------------------------------
// Menus

function hideMenus() {
  menu.hidden = true;
  popover.hidden = true;
}

function showAt(el, x, y) {
  el.hidden = false;
  const r = el.getBoundingClientRect();
  el.style.left = `${Math.min(x, innerWidth - r.width - 8)}px`;
  el.style.top = `${Math.min(y, innerHeight - r.height - 8)}px`;
}

function openMenu(e, items) {
  e.preventDefault();
  e.stopPropagation();
  popover.hidden = true;
  menu.replaceChildren();
  for (const item of items) {
    if (item === "-") {
      menu.append(document.createElement("hr"));
    } else if (item.colors) {
      const row = document.createElement("div");
      row.className = "swatches";
      for (const c of [null, "1", "2", "3", "4", "5", "6"]) {
        const sw = document.createElement("span");
        sw.className = `swatch${c ? "" : " none"}${(item.current ?? null) === c ? " current" : ""}`;
        sw.title = c ? model.COLOR_NAMES[c - 1] : "no color";
        if (c) sw.style.background = model.CANVAS_COLORS[c];
        sw.addEventListener("click", () => {
          hideMenus();
          item.colors(c);
        });
        row.append(sw);
      }
      menu.append(row);
    } else {
      const div = document.createElement("div");
      div.className = `item${item.danger ? " danger" : ""}`;
      div.textContent = item.label;
      div.addEventListener("click", () => {
        hideMenus();
        item.run();
      });
      menu.append(div);
    }
  }
  showAt(menu, e.clientX, e.clientY);
}

viewport.addEventListener("contextmenu", (e) => {
  if (!state.doc) return;
  if (state.resizing) {
    e.preventDefault();
    cancelGroupResize();
    return;
  }
  if (e.target.closest(".label, #edges path")) return;
  const noteEl = e.target.closest(".note");
  if (noteEl?.classList.contains("editing")) return;
  if (noteEl) {
    noteMenu(e, noteEl.dataset.id, e.target.closest(".line"));
    return;
  }
  const groupEl = [...groupsLayer.children].reverse().find((g) => {
    const r = g.getBoundingClientRect();
    return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
  });
  const at = toWorld(e.clientX, e.clientY);
  const items = [{ label: "+ Note here", run: () => newNote(at.x, at.y) }];
  if (state.focus) items.push({ label: "Show every note", run: unfocus });
  if (groupEl) {
    const group = model.nodeById(state.doc, groupEl.dataset.id);
    items.push("-", { colors: (c) => (model.setColor(group, c), changed()), current: group.color });
    items.push({ label: `Rename group “${group.label ?? ""}”…`, run: () => renameGroup(e.clientX, e.clientY, group) });
    if (model.gridOf(state.doc)) items.push({ label: "Resize group", run: () => startGroupResize(group) });
  }
  items.push("-", {
    label: state.linksHidden ? "Show links" : "Hide links",
    run: () => {
      state.linksHidden = !state.linksHidden;
      renderEdges();
    },
  });
  items.push({ label: "Fit every note", run: fit });
  openMenu(e, items);
});

function noteMenu(e, id, lineEl) {
  const node = model.nodeById(state.doc, id);
  state.selected = id;
  render();
  const p = lineEl ? Number(lineEl.dataset.p) : -1;
  const items = [{ colors: (c) => (model.setColor(node, c), changed()), current: node.color ?? null }];
  if (model.isEditable(node)) items.push({ label: "Edit", run: () => startEditing(id) });
  if (state.focus === id) items.push({ label: "Show every note", run: unfocus });
  else items.push({ label: "Focus: show only linked notes", run: () => focusOn(id) });
  items.push({ label: p >= 0 ? "Link this paragraph…" : "Link this note…", run: () => startLink(id, p) });
  const links = model.linksOf(state.doc, id);
  if (links.length) {
    items.push("-");
    for (const edge of links.slice(0, 12)) {
      const other = model.nodeById(state.doc, edge.fromNode === id ? edge.toNode : edge.fromNode);
      const name = other ? model.displayTitle(other) || "untitled" : "?";
      items.push({ label: `Go to “${truncate(name, 32)}”${edge.label ? ` (${edge.label})` : ""}`, run: () => goTo(other) });
    }
  }
  items.push("-", {
    label: "Delete note",
    danger: true,
    run: () => {
      if (!confirm(`Delete “${model.displayTitle(node) || "untitled"}” and its ${links.length} link(s)?`)) return;
      model.deletePage(state.doc, id);
      state.selected = null;
      changed();
    },
  });
  openMenu(e, items);
}

function edgeMenu(e, edge) {
  openMenu(e, [
    { colors: (c) => (model.setColor(edge, c), changed()), current: edge.color ?? null },
    { label: edge.label ? "Rename link…" : "Name link…", run: () => editLabel(e.clientX, e.clientY, edge) },
    "-",
    { label: "Delete link", danger: true, run: () => (model.deleteLink(state.doc, edge), changed()) },
  ]);
}

function ask(x, y, value, hint, done) {
  popover.replaceChildren();
  const input = document.createElement("input");
  input.value = value;
  const small = document.createElement("div");
  small.className = "small dim";
  small.textContent = hint;
  popover.append(input, small);
  showAt(popover, x + 8, y + 8);
  input.focus();
  input.select();
  let closed = false;
  const close = (ok) => {
    if (closed) return;
    closed = true;
    popover.hidden = true;
    if (ok) done(input.value);
  };
  input.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter") close(true);
    if (e.key === "Escape") close(false);
  });
  input.addEventListener("blur", () => close(true));
}

function editLabel(x, y, edge) {
  ask(x, y, edge.label ?? "", "Link label (a word or three). Enter to keep, empty for none.", (v) => {
    if ((edge.label ?? "") === v.trim()) return;
    model.setLabel(edge, v);
    changed();
  });
}

function renameGroup(x, y, group) {
  ask(x, y, group.label ?? "", "Group name", (v) => {
    if ((group.label ?? "") === v) return;
    if (v.trim()) group.label = v;
    else delete group.label;
    changed();
  });
}

function focusOn(id) {
  state.focus = id;
  state.selected = id;
  render();
}

function unfocus() {
  state.focus = null;
  render();
}

function goTo(node) {
  if (!node) return;
  state.selected = node.id;
  centerOn(node);
  render();
}

function newNote(x, y) {
  // A new note is linked to nothing: show every note so it stays in sight.
  state.focus = null;
  const node = model.addPage(state.doc, x, y);
  setDirty(true);
  startEditing(node.id);
}

const truncate = (s, n) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

// In the capture phase, so a menu or popover a press opens stays open.
document.addEventListener(
  "pointerdown",
  (e) => {
    if (!e.target.closest(".menu, .popover")) hideMenus();
  },
  true,
);

// ---------------------------------------------------------------------------
// Keys

document.addEventListener("keydown", (e) => {
  const typing = e.target.closest?.("input, textarea, dialog");
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    if (state.doc) save();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") {
    e.preventDefault();
    openLocal();
    return;
  }
  if (typing || !state.doc) return;
  if (e.key === "Escape") {
    hideMenus();
    if (state.resizing) cancelGroupResize();
    else if (state.linkFrom) cancelLink();
    else if (state.selected) {
      state.selected = null;
      render();
    }
  } else if (e.key === "Enter" && state.selected) {
    e.preventDefault();
    startEditing(state.selected);
  } else if (e.key === "f" || e.key === "F") {
    fit();
  } else if (e.key === "n" || e.key === "N") {
    newNoteInView();
  } else if (e.key === "?") {
    $("#help-dialog").showModal();
  } else if ((e.key === "Delete" || e.key === "Backspace") && state.selected) {
    const node = model.nodeById(state.doc, state.selected);
    if (node && confirm(`Delete “${model.displayTitle(node) || "untitled"}”?`)) {
      model.deletePage(state.doc, node.id);
      state.selected = null;
      changed();
    }
  } else if (e.key === "+" || e.key === "=") {
    const r = viewport.getBoundingClientRect();
    zoomAt(r.left + r.width / 2, r.top + r.height / 2, 1.2);
  } else if (e.key === "-") {
    const r = viewport.getBoundingClientRect();
    zoomAt(r.left + r.width / 2, r.top + r.height / 2, 1 / 1.2);
  }
});

function newNoteInView() {
  const r = viewport.getBoundingClientRect();
  const p = toWorld(r.left + r.width / 2, r.top + r.height / 2);
  newNote(p.x, p.y);
}

// ---------------------------------------------------------------------------
// Opening and saving: local files

async function openLocal() {
  if (!confirmDiscard()) return;
  if (window.showOpenFilePicker) {
    try {
      const [handle] = await window.showOpenFilePicker({
        types: [{ description: "Canvas files", accept: { "application/json": [".canvas"] } }],
      });
      const file = await handle.getFile();
      if (load(await file.text(), { kind: "local", name: file.name, handle })) setHash("");
    } catch (err) {
      if (err.name !== "AbortError") status(err.message, { error: true });
    }
    return;
  }
  $("#file-input").click();
}

$("#file-input").addEventListener("change", async (e) => {
  const file = e.target.files[0];
  e.target.value = "";
  if (file && load(await file.text(), { kind: "local", name: file.name, handle: null })) setHash("");
});

viewport.addEventListener("dragover", (e) => e.preventDefault());
viewport.addEventListener("drop", async (e) => {
  e.preventDefault();
  const item = [...e.dataTransfer.items].find((i) => i.kind === "file");
  if (!item || !confirmDiscard()) return;
  const handle = item.getAsFileSystemHandle ? await item.getAsFileSystemHandle() : null;
  const file = item.getAsFile();
  if (load(await file.text(), { kind: "local", name: file.name, handle: handle?.kind === "file" ? handle : null })) setHash("");
});

async function saveLocal() {
  const text = model.serialize(state.doc);
  const s = state.source;
  try {
    if (!s.handle && window.showSaveFilePicker) {
      s.handle = await window.showSaveFilePicker({
        suggestedName: s.name,
        types: [{ description: "Canvas files", accept: { "application/json": [".canvas"] } }],
      });
      s.name = s.handle.name;
    }
    if (s.handle) {
      const writable = await s.handle.createWritable();
      await writable.write(text);
      await writable.close();
      setDirty(false);
      status(`Saved ${s.name}.`);
      return;
    }
  } catch (err) {
    if (err.name === "AbortError") return;
    status(`${err.message} Downloading instead.`, { error: true });
  }
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  a.download = s.name;
  a.click();
  URL.revokeObjectURL(a.href);
  setDirty(false);
  status(`Downloaded ${s.name}.`);
}

// ---------------------------------------------------------------------------
// Opening and saving: GitHub

function storedToken() {
  return sessionStorage.getItem(TOKEN_KEY) || localStorage.getItem(TOKEN_KEY) || "";
}

function keepToken(token, remember) {
  sessionStorage.setItem(TOKEN_KEY, token);
  if (remember && token) localStorage.setItem(TOKEN_KEY, token);
  else localStorage.removeItem(TOKEN_KEY);
}

function setHash(hash) {
  history.replaceState(null, "", hash ? `#${hash}` : location.pathname + location.search);
}

async function resolve(text, gh) {
  const parsed = parseLocation(text);
  if (!parsed) throw new Error("Give owner/repo@branch:path, or a github.com link to the file.");
  const loc = parsed.rest ? await gh.resolveBlobPath(parsed) : parsed;
  if (!loc.ref) loc.ref = await gh.defaultBranch(loc.owner, loc.repo);
  return loc;
}

async function openGitHub(loc, token) {
  const gh = new GitHub(token);
  status(`Opening ${formatLocation(loc)}…`, { sticky: true });
  const { text, sha } = await gh.read(loc);
  if (load(text, { kind: "github", loc, sha })) setHash(`gh=${formatLocation(loc)}`);
}

function showGitHubDialog() {
  const dialog = $("#github-dialog");
  const form = dialog.querySelector("form");
  if (state.source?.kind === "github") form.location.value = formatLocation(state.source.loc);
  form.token.value = storedToken();
  form.remember.checked = Boolean(localStorage.getItem(TOKEN_KEY));
  $("#gh-error").textContent = "";
  $("#gh-files").replaceChildren();
  $("#gh-list-status").textContent = "";
  dialog.showModal();
}

$("#gh-list").addEventListener("click", async () => {
  const form = $("#github-dialog form");
  const list = $("#gh-files");
  const note = $("#gh-list-status");
  list.replaceChildren();
  $("#gh-error").textContent = "";
  const text = form.location.value.trim();
  const m = /^([\w.-]+)\/([\w.-]+)(?:@([^:]+))?/.exec(text.replace(/^https:\/\/github\.com\//, ""));
  if (!m) {
    $("#gh-error").textContent = "Type the repository first, as owner/repo (or owner/repo@branch).";
    return;
  }
  note.textContent = "Listing…";
  try {
    const gh = new GitHub(form.token.value.trim());
    const { ref, paths } = await gh.listCanvases(m[1], m[2], m[3]);
    note.textContent = paths.length ? `${paths.length} on ${ref}` : `No .canvas files on ${ref}.`;
    for (const path of paths) {
      const li = document.createElement("li");
      li.textContent = path;
      li.addEventListener("click", () => {
        form.location.value = formatLocation({ owner: m[1], repo: m[2], ref, path });
        list.replaceChildren();
        note.textContent = "";
      });
      list.append(li);
    }
  } catch (err) {
    note.textContent = "";
    $("#gh-error").textContent = err.message;
  }
});

$("#github-dialog").addEventListener("close", () => {});
$("#gh-open").addEventListener("click", async (e) => {
  e.preventDefault();
  const form = $("#github-dialog form");
  if (!form.reportValidity() || !confirmDiscard()) return;
  const token = form.token.value.trim();
  keepToken(token, form.remember.checked);
  $("#gh-error").textContent = "";
  try {
    const gh = new GitHub(token);
    const loc = await resolve(form.location.value, gh);
    await openGitHub(loc, token);
    $("#github-dialog").close();
  } catch (err) {
    status("");
    $("#gh-error").textContent = err.message;
  }
});

async function saveGitHub() {
  const s = state.source;
  let token = storedToken();
  if (!token) {
    showGitHubDialog();
    $("#gh-error").textContent = "Add a token that can write this repository, then Open, and save again.";
    return;
  }
  const dialog = $("#commit-dialog");
  const form = dialog.querySelector("form");
  $("#commit-where").textContent = `${s.loc.owner}/${s.loc.repo}, branch ${s.loc.ref}, ${s.loc.path}`;
  form.message.value ||= `Edit ${s.loc.path.split("/").at(-1)} in notegraph web`;
  $("#commit-error").textContent = "";
  dialog.showModal();
  const answer = await new Promise((done) => dialog.addEventListener("close", () => done(dialog.returnValue), { once: true }));
  if (answer !== "commit") return;
  const gh = new GitHub(token);
  const text = model.serialize(state.doc);
  status("Committing…", { sticky: true });
  try {
    const { sha, commit } = await gh.write(s.loc, text, s.sha, form.message.value);
    s.sha = sha;
    setDirty(false);
    status(`Committed ${commit.sha.slice(0, 7)} to ${s.loc.ref}.`);
    form.message.value = "";
  } catch (err) {
    if (err.status === 409 || err.status === 422) {
      const overwrite = confirm(
        "The file changed on GitHub since you opened it. OK commits your version over it (their change stays in the history); Cancel leaves it, so you can save a copy with Ctrl+S after opening it locally.",
      );
      if (overwrite) {
        try {
          const latest = await gh.read(s.loc);
          const { sha, commit } = await gh.write(s.loc, text, latest.sha, form.message.value);
          s.sha = sha;
          setDirty(false);
          status(`Committed ${commit.sha.slice(0, 7)} to ${s.loc.ref}.`);
          return;
        } catch (err2) {
          status(err2.message, { error: true });
          return;
        }
      }
      status("Not saved.", { error: true });
      return;
    }
    status(err.message, { error: true });
  }
}

function save() {
  if (state.editing) {
    const el = notesLayer.querySelector(".note.editing");
    finishEditing(state.editing, el.querySelector(".title-input").value, el.querySelector("textarea").value);
    if (state.editing) return;
  }
  if (state.source?.kind === "github") saveGitHub();
  else saveLocal();
}

// ---------------------------------------------------------------------------
// Wiring

for (const [sel, run] of [
  ["#open-local", openLocal],
  ["#open-github", showGitHubDialog],
  ["#save", save],
  ["#new-note", newNoteInView],
  ["#fit", fit],
  ["#help-button", () => $("#help-dialog").showModal()],
]) {
  $(sel).addEventListener("click", run);
}
$("#empty").addEventListener("click", (e) => {
  const action = e.target.dataset?.action;
  if (action === "open-local") openLocal();
  if (action === "open-github") showGitHubDialog();
});

$("#bookmarklet").href = `javascript:location.href=${JSON.stringify(
  `${location.origin}${location.pathname}#url=`,
)}+encodeURIComponent(location.href)`;
$("#bookmarklet").addEventListener("click", (e) => e.preventDefault());

window.addEventListener("resize", renderEdges);

async function openFromHash() {
  const params = new URLSearchParams(location.hash.slice(1));
  const where = params.get("gh") ?? params.get("url");
  if (!where) return;
  const token = storedToken();
  try {
    const gh = new GitHub(token);
    await openGitHub(await resolve(where, gh), token);
  } catch (err) {
    status(err.message, { error: true });
    showGitHubDialog();
    $("#github-dialog form").location.value = where;
    $("#gh-error").textContent = err.message;
  }
}

applyView();
openFromHash();
