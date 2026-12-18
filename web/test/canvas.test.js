// Tests for the web viewer's file model. Run with `node --test web/`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import * as model from "../canvas.js";
import { parseLocation } from "../github.js";
import { paragraph } from "../markdown.js";

const root = fileURLToPath(new URL("../../", import.meta.url));

const sample = () =>
  model.parse(
    JSON.stringify({
      nodes: [
        { id: "a", type: "text", x: 0, y: 0, title: "A", text: "one\ntwo\nthree" },
        { id: "b", type: "text", x: 640, y: 0, title: "B", text: "x\ny" },
        { id: "c", type: "text", x: 0, y: 828, title: "C", text: "" },
      ],
      edges: [
        { id: "e1", fromNode: "a", fromParagraph: 1, toNode: "b", toParagraph: 0 },
        { id: "e2", fromNode: "c", toNode: "a", toParagraph: 2, label: "see" },
      ],
      notegraph: { grid: { width: 640, height: 828 }, open: ["a"], edited: ["a"] },
      custom: { kept: true },
    }),
  );

test("files the app saved are written back byte for byte", () => {
  // The app's own files; older hand-written examples are formatted
  // differently, as the app would rewrite them too.
  for (const file of ["agent-worklog.canvas"]) {
    const text = readFileSync(`${root}${file}`, "utf8");
    assert.equal(model.serialize(model.parse(text)), text, file);
  }
});

test("whole floats keep their .0 and id lists stay on one line", () => {
  const text = '{\n  "edges": [],\n  "nodes": [],\n  "notegraph": {\n    "open": [ "a", "b"],\n    "state": {\n      "map": {\n        "x": 12.0,\n        "y": 0.5,\n        "zoom": 1\n      }\n    }\n  }\n}\n';
  assert.equal(model.serialize(model.parse(text)), text);
});

test("unknown fields survive an edit", () => {
  const doc = sample();
  model.setPage(doc, "a", "A", "one\ntwo");
  const out = JSON.parse(model.serialize(doc));
  assert.deepEqual(out.custom, { kept: true });
});

test("every canvas in the repository parses", () => {
  const files = readdirSync(root).filter((f) => f.endsWith(".canvas"));
  for (const dir of ["docs/examples", "worklogs"]) {
    for (const f of readdirSync(`${root}${dir}`)) if (f.endsWith(".canvas")) files.push(`${dir}/${f}`);
  }
  assert.ok(files.length > 2);
  for (const f of files) assert.ok(Array.isArray(model.parse(readFileSync(`${root}${f}`, "utf8")).nodes), f);
});

test("links follow their paragraphs when lines are inserted", () => {
  const doc = sample();
  model.setPage(doc, "a", "A", "zero\none\ntwo\nthree");
  assert.equal(doc.edges[0].fromParagraph, 2);
  assert.equal(doc.edges[1].toParagraph, 3);
});

test("an edited paragraph keeps its links; a deleted one loses them", () => {
  const doc = sample();
  const edited = model.setPage(doc, "a", "A", "one\nTWO, reworded\nthree");
  assert.equal(edited.removedLinks, 0);
  assert.equal(doc.edges[0].fromParagraph, 1);
  const deleted = model.setPage(doc, "a", "A", "one\nthree");
  assert.equal(deleted.removedLinks, 1);
  assert.deepEqual(doc.edges.map((e) => e.id), ["e2"]);
  assert.equal(doc.edges[0].toParagraph, 1);
});

test("lineMap pairs lines that were changed in place", () => {
  const map = model.lineMap(["a", "b", "c"], ["a", "B", "c", "d"]);
  assert.deepEqual([...map.entries()].sort(), [[0, 0], [1, 1], [2, 2]]);
});

test("titles are unique, ignoring case and outer spaces", () => {
  const doc = sample();
  assert.match(model.setPage(doc, "a", "  b ", "one").error, /already titled/);
  assert.equal(doc.nodes[0].title, "A");
});

test("linking a paragraph to a second paragraph of a note links the note", () => {
  const doc = sample();
  const { edge, existing } = model.addLink(doc, { node: "a", paragraph: 1 }, { node: "b", paragraph: 1 }, "");
  assert.equal(existing, false);
  assert.equal(edge.fromParagraph, 1);
  assert.equal(edge.toParagraph, undefined);
  assert.equal(doc.edges.filter((e) => e.fromNode === "a" && e.toNode === "b").length, 1);
});

test("a link already covering the request is kept and takes the label", () => {
  const doc = sample();
  const { edge, existing } = model.addLink(doc, { node: "b", paragraph: 0 }, { node: "a", paragraph: 1 }, "why");
  assert.equal(existing, true);
  assert.equal(edge.id, "e1");
  assert.equal(edge.label, "why");
});

test("a new link gets the app's id and sides", () => {
  const doc = sample();
  const { edge } = model.addLink(doc, { node: "c" }, { node: "b", paragraph: 1 }, " then ");
  assert.equal(edge.id, "c-p0-b-p2");
  assert.equal(edge.label, "then");
  assert.equal(edge.fromSide, "right");
  assert.equal("fromParagraph" in edge, false);
  assert.match(model.addLink(doc, { node: "c" }, { node: "c" }).error, /itself/);
});

test("moving onto a taken grid cell swaps the notes", () => {
  const doc = sample();
  model.movePage(doc, "c", 600, 40);
  assert.deepEqual([doc.nodes[2].x, doc.nodes[2].y], [640, 0]);
  assert.deepEqual([doc.nodes[1].x, doc.nodes[1].y], [0, 828]);
});

test("new notes take the nearest free cell", () => {
  const doc = sample();
  const node = model.addPage(doc, 10, 10);
  assert.deepEqual([node.x, node.y], [-640, 0]);
  assert.equal(doc.notegraph.open[0], node.id);
});

test("deleting a note removes its links and recency entries", () => {
  const doc = sample();
  model.deletePage(doc, "a");
  assert.equal(doc.edges.length, 0);
  assert.deepEqual(doc.notegraph.open, []);
});

test("checkboxes toggle", () => {
  const doc = sample();
  model.setPage(doc, "b", "B", "- [ ] task");
  model.toggleCheckbox(doc, "b", 0);
  assert.equal(doc.nodes[1].text, "- [x] task");
});

test("node heights follow the app's estimate", () => {
  assert.equal(model.nodeHeight("Title", []), 84);
  assert.equal(model.nodeHeight("T", ["x".repeat(46)]), 60 + 24 * 3);
});

test("GitHub locations parse in both forms", () => {
  assert.deepEqual(parseLocation("pauloday/notegraph@main:a/b.canvas"), {
    owner: "pauloday",
    repo: "notegraph",
    ref: "main",
    path: "a/b.canvas",
  });
  assert.equal(parseLocation("o/r:x.canvas").ref, "");
  assert.deepEqual(parseLocation("https://github.com/o/r/blob/feat/x/n.canvas"), {
    owner: "o",
    repo: "r",
    rest: ["feat", "x", "n.canvas"],
  });
  assert.equal(parseLocation("https://example.com/o/r/blob/main/x"), null);
});

test("markdown kinds", () => {
  assert.equal(paragraph("# Head").kind, "heading1");
  assert.equal(paragraph("- [x] done").kind, "done");
  assert.equal(paragraph("| a | b |").kind, "row");
  assert.equal(paragraph("|---|---|").kind, "rule");
  assert.equal(paragraph("<b>").html, "&lt;b&gt;");
  assert.match(paragraph("**bold**").html, /<strong>/);
});

test("a focused map shows the note and the notes linked to it", () => {
  const doc = sample();
  assert.deepEqual([...model.focusedIds(doc, "a")].sort(), ["a", "b", "c"]);
  assert.deepEqual([...model.focusedIds(doc, "b")].sort(), ["a", "b"]);
  assert.deepEqual([...model.focusedIds(doc, "c")].sort(), ["a", "c"]);
});

test("hidden links leave only the selected note's", () => {
  const doc = sample();
  const ends = (edges) => edges.map((e) => [e.fromNode, e.toNode].sort().join("-")).sort();
  assert.equal(model.shownEdges(doc, false, null), doc.edges);
  assert.deepEqual(model.shownEdges(doc, true, null), []);
  assert.deepEqual(ends(model.shownEdges(doc, true, "b")), ["a-b"]);
  assert.deepEqual(ends(model.shownEdges(doc, true, "a")), ["a-b", "a-c"]);
});

test("resizing a group keeps its top left cell and boxes the cells to the pointer", () => {
  const doc = sample();
  // The app's box round cell (0, 0) on a 640 x 828 grid.
  const group = { id: "g", type: "group", x: -120, y: -60, width: 640, height: 828 };
  doc.nodes.unshift(group);
  const grid = model.gridOf(doc);
  assert.deepEqual(model.groupCells(group, grid), { from: [0, 0], to: [0, 0] });
  assert.deepEqual(model.groupBox(grid, [0, 0], [0, 0]), { x: -120, y: -60, width: 640, height: 828 });
  // A point over B (cell 1, 0) and one below C (cell 0, 1).
  assert.deepEqual(model.groupResizeCell(doc, group, 700, 10), [1, 0]);
  assert.deepEqual(model.groupResizeCell(doc, group, 10, 900), [0, 1]);
  assert.deepEqual(model.groupResizeCell(doc, group, -2000, -2000), [0, 0], "never past its corner");
  assert.ok(model.resizeGroup(doc, "g", [1, 1]));
  assert.deepEqual(model.groupCells(group, grid), { from: [0, 0], to: [1, 1] });
  assert.deepEqual([group.x, group.y, group.width, group.height], [-120, -60, 1280, 1656]);
  assert.ok(!model.resizeGroup(doc, "g", [1, 1]), "unchanged");
  assert.ok(model.resizeGroup(doc, "g", [-4, -4]));
  assert.deepEqual(model.groupCells(group, grid), { from: [0, 0], to: [0, 0] });
  assert.ok(!model.resizeGroup(doc, "a", [2, 2]), "only groups");
});
