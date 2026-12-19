// The shim's file system and its GitHub store, under Node with a fake
// GitHub client.

import test from "node:test";
import assert from "node:assert/strict";

import { Vfs, normalize } from "../shim/vfs.js";
import { Repo, mountPrefix, parseMounted } from "../shim/repo.js";

const text = (bytes) => new TextDecoder().decode(bytes);
const bytes = (s) => new TextEncoder().encode(s);

/// A localStorage stand-in.
class MemoryStorage {
  constructor() {
    this.map = new Map();
  }
  get length() {
    return this.map.size;
  }
  key(i) {
    return [...this.map.keys()][i] ?? null;
  }
  getItem(k) {
    return this.map.get(k) ?? null;
  }
  setItem(k, v) {
    this.map.set(k, String(v));
  }
  removeItem(k) {
    this.map.delete(k);
  }
}

/// A GitHub with one branch, whose commits are trees of path → text.
class FakeClient {
  constructor(files) {
    this.blobs = new Map();
    this.commits = new Map();
    this.n = 0;
    this.head = this.makeCommit(files, null);
    this.reads = [];
  }
  blob(content) {
    const sha = `b${this.n++}`;
    this.blobs.set(sha, typeof content === "string" ? bytes(content) : content);
    return sha;
  }
  makeCommit(files, parent) {
    const tree = new Map();
    for (const [path, content] of Object.entries(files)) {
      tree.set(path, { sha: this.blob(content), mode: "100644", size: bytes(content).length });
    }
    return this.storeCommit(tree, parent);
  }
  storeCommit(tree, parent, message = "") {
    const sha = `c${this.n++}`;
    this.commits.set(sha, { tree, treeSha: `t${sha}`, parent, message });
    return sha;
  }
  /// Someone else commits `path` = `content` (null removes it).
  push(path, content) {
    const tree = new Map(this.commits.get(this.head).tree);
    if (content === null) tree.delete(path);
    else tree.set(path, { sha: this.blob(content), mode: "100644", size: bytes(content).length });
    this.head = this.storeCommit(tree, this.head);
  }
  text(path) {
    const entry = this.commits.get(this.head).tree.get(path);
    return entry ? text(this.blobs.get(entry.sha)) : null;
  }
  async headSha() {
    return this.head;
  }
  async tree(_o, _r, commit) {
    const c = this.commits.get(commit);
    return { sha: c.treeSha, files: new Map(c.tree) };
  }
  async readBlob(_o, _r, sha) {
    return this.blobs.get(sha);
  }
  readBlobSync(_o, _r, sha, _commit, path) {
    this.reads.push(path);
    return this.blobs.get(sha);
  }
  async createBlob(_o, _r, data) {
    this.onBlob?.();
    return this.blob(data);
  }
  async createTree(_o, _r, base, entries) {
    const from = [...this.commits.values()].find((c) => c.treeSha === base);
    const tree = new Map(from.tree);
    for (const e of entries) {
      if (e.sha === null) tree.delete(e.path);
      else tree.set(e.path, { sha: e.sha, mode: e.mode, size: this.blobs.get(e.sha).length });
    }
    this.pendingTree = tree;
    return `pending${this.n++}`;
  }
  async createCommit(_o, _r, message, tree, parents) {
    const sha = this.storeCommit(this.pendingTree, parents[0], message);
    this.commits.get(sha).treeSha = tree;
    return sha;
  }
  async updateRef(_o, _r, _branch, sha) {
    if (this.commits.get(sha).parent !== this.head) throw Object.assign(new Error("not a fast forward"), { status: 422 });
    this.head = sha;
  }
}

async function mounted(files) {
  const vfs = new Vfs({ storage: new MemoryStorage() });
  const client = new FakeClient(files);
  const repo = new Repo(vfs.clock, client, "o", "r", "main");
  await repo.load();
  vfs.mount(repo.prefix, repo);
  return { vfs, client, repo, root: repo.prefix };
}

test("paths are made absolute and normal", () => {
  assert.equal(normalize("notegraph/scratch.canvas"), "/notegraph/scratch.canvas");
  assert.equal(normalize("./a//b/../c/"), "/a/c");
  assert.equal(mountPrefix("o", "r", "feat/x"), "/gh/o/r@feat%2Fx");
  assert.deepEqual(parseMounted("/gh/o/r@feat%2Fx/notes/a.canvas"), { owner: "o", repo: "r", ref: "feat/x", path: "notes/a.canvas" });
  assert.equal(parseMounted("/notegraph/a.canvas"), null);
});

test("the browser's files outlive a reload, but session files do not", () => {
  const storage = new MemoryStorage();
  const vfs = new Vfs({ storage });
  vfs.mkdirp("notegraph");
  vfs.write("notegraph/scratch.canvas", "{}");
  vfs.write("notegraph/run.log", "", true);
  assert.throws(() => vfs.write("notegraph/run.log", "", true), /^EEXIST/);
  assert.throws(() => vfs.write("nowhere/x.log", ""), /^ENOENT/);

  const again = new Vfs({ storage });
  assert.equal(again.readText("/notegraph/scratch.canvas"), "{}");
  assert.equal(again.stat("/notegraph/run.log"), null, "a log note's file is gone, as after the app closes");
  assert.equal(again.stat("/notegraph")[0], 2, "a folder");
});

test("a write changes the modified time and keeps the inode", () => {
  const vfs = new Vfs({ now: () => 1000 });
  vfs.write("a.txt", "one");
  const [, len, mtime, , ino] = vfs.stat("a.txt");
  vfs.write("a.txt", "two, longer");
  const after = vfs.stat("a.txt");
  assert.equal(len, 3);
  assert.ok(after[2] > mtime, "a later time, even in the same millisecond");
  assert.equal(after[4], ino);
  vfs.remove("a.txt");
  vfs.write("a.txt", "new");
  assert.notEqual(vfs.stat("a.txt")[4], ino, "a new file is a new inode");
});

test("a repository's files are listed at once and read when first asked for", async () => {
  const { vfs, client, root } = await mounted({ "notes/work.canvas": "{}", "README.md": "hi" });
  assert.equal(vfs.stat(`${root}/notes`)[0], 2);
  assert.equal(vfs.stat(`${root}/notes/work.canvas`)[1], 2);
  assert.equal(vfs.stat(`${root}/notes/none.canvas`), null);
  assert.deepEqual(client.reads, [], "nothing read for a stat");
  assert.equal(vfs.readText(`${root}/notes/work.canvas`), "{}");
  vfs.readText(`${root}/notes/work.canvas`);
  assert.deepEqual(client.reads, ["notes/work.canvas"], "read once");
  assert.equal(vfs.stat("/gh/o")[0], 2, "the folders above a mount are there");
});

test("what the app writes is committed, but not session files", async () => {
  const { vfs, client, repo, root } = await mounted({ "notes/work.canvas": "{}" });
  vfs.write(`${root}/notes/work.canvas`, "{\"edited\":1}");
  vfs.write(`${root}/notes/new.canvas`, "{}");
  vfs.write(`${root}/notes/run.log`, "", true);
  vfs.write(`${root}/notes/run.log`, "output");
  assert.deepEqual(repo.pending().map((c) => c.rel).sort(), ["notes/new.canvas", "notes/work.canvas"]);
  const commit = await repo.commit("Update");
  assert.equal(client.head, commit);
  assert.equal(client.text("notes/work.canvas"), "{\"edited\":1}");
  assert.equal(client.text("notes/new.canvas"), "{}");
  assert.equal(client.text("notes/run.log"), null);
  assert.deepEqual(repo.pending(), []);
  assert.equal(await repo.commit("again"), null, "nothing left to commit");
});

test("a file written back unchanged is not committed", async () => {
  const { vfs, repo, root } = await mounted({ "a.canvas": "{}" });
  vfs.write(`${root}/a.canvas`, vfs.read(`${root}/a.canvas`));
  assert.deepEqual(repo.pending(), []);
});

test("removing and making executable are committed", async () => {
  const { vfs, client, repo, root } = await mounted({ "a.txt": "a", "run.sh": "echo hi" });
  vfs.remove(`${root}/a.txt`);
  vfs.chmod(`${root}/run.sh`, 0o755);
  assert.equal(vfs.stat(`${root}/a.txt`), null);
  await repo.commit("Update");
  assert.equal(client.text("a.txt"), null);
  assert.equal(client.commits.get(client.head).tree.get("run.sh").mode, "100755");
});

test("commits made elsewhere show as changes on disk", async () => {
  const { vfs, client, repo, root } = await mounted({ "work.canvas": "one", "log.txt": "" });
  const path = `${root}/work.canvas`;
  vfs.read(path);
  const [, , mtime, , ino] = vfs.stat(path);
  client.push("work.canvas", "two");
  client.push("other.canvas", "{}");
  const changed = await repo.sync();
  assert.deepEqual(changed.sort(), ["other.canvas", "work.canvas"]);
  assert.equal(vfs.readText(path), "two");
  assert.ok(vfs.stat(path)[2] > mtime, "the app sees it change");
  assert.equal(vfs.stat(path)[4], ino, "the same file, written");
  assert.equal(vfs.readText(`${root}/other.canvas`), "{}");
  assert.deepEqual(await repo.sync(), [], "nothing new");
});

test("a session file GitHub gets becomes an ordinary file", async () => {
  const { vfs, client, repo, root } = await mounted({ "work.canvas": "{}" });
  vfs.write(`${root}/out.log`, "", true);
  client.push("out.log", "from an agent");
  await repo.sync();
  assert.equal(vfs.readText(`${root}/out.log`), "from an agent");
  vfs.write(`${root}/out.log`, "edited");
  assert.deepEqual(repo.pending().map((c) => c.rel), ["out.log"]);
});

test("a commit goes on top of commits made elsewhere", async () => {
  const { vfs, client, repo, root } = await mounted({ "a.canvas": "a", "b.canvas": "b" });
  vfs.write(`${root}/a.canvas`, "mine");
  client.push("b.canvas", "theirs");
  await repo.commit("Update");
  assert.equal(client.text("a.canvas"), "mine");
  assert.equal(client.text("b.canvas"), "theirs", "their change kept");
});

test("a write while committing is still to commit afterwards", async () => {
  const { vfs, client, repo, root } = await mounted({ "a.canvas": "a" });
  vfs.write(`${root}/a.canvas`, "one");
  client.onBlob = () => vfs.write(`${root}/a.canvas`, "two");
  await repo.commit("first");
  assert.equal(client.text("a.canvas"), "one");
  assert.deepEqual(repo.pending().map((c) => c.rel), ["a.canvas"]);
});

test("a notes file whose view alone changed is not committed", async () => {
  const notes = (extra) => JSON.stringify({ nodes: [{ id: "a", text: "A" }], notegraph: { edited: ["a"], ...extra } }, null, 2);
  const { vfs, client, repo, root } = await mounted({ "work.canvas": notes({ open: ["a"] }) });
  const path = `${root}/work.canvas`;
  vfs.read(path);
  vfs.write(path, notes({ open: ["a"], state: { view: "map", map: { x: 3, y: 4, zoom: 0.4 } } }));
  vfs.write(path, notes({ open: [], state: { view: "map", map: { x: 9, y: 1, zoom: 0.7 } } }));
  assert.deepEqual(repo.pending(), [], "panned and closed a note: nothing to commit");

  const edited = JSON.parse(notes({ state: { view: "map" } }));
  edited.nodes[0].text = "A, edited";
  vfs.write(path, JSON.stringify(edited));
  assert.deepEqual(repo.pending().map((c) => c.rel), ["work.canvas"]);
  await repo.commit("Update");
  assert.equal(JSON.parse(client.text("work.canvas")).notegraph.state.view, "map", "the view goes along with an edit");
});
