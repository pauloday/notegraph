// A GitHub repository's branch as a store of the shim's file system: its
// files are listed when it is mounted and read when the app first asks
// for them; what the app writes is kept until it is committed. GitHub is
// the "disk" other programs write to: `sync` brings their commits in, and
// a file they changed looks changed on disk to the app, which handles it
// as on the desktop (it reloads, or asks when it has edits of its own).

import { Store, fsError } from "./vfs.js";

const EXECUTABLE = "100755";
const REGULAR = "100644";

const modeOf = (gitMode) => (gitMode === EXECUTABLE ? 0o755 : 0o644);
const gitModeOf = (mode) => (mode & 0o111 ? EXECUTABLE : REGULAR);

/// The path under which a repository's branch is mounted: `/gh/OWNER/
/// REPO@BRANCH`, a slash in the branch written `%2F`.
export function mountPrefix(owner, repo, branch) {
  return `/gh/${owner}/${repo}@${branch.replaceAll("/", "%2F")}`;
}

/// The repository, branch and path a mounted path names, or null.
export function parseMounted(path) {
  const match = /^\/gh\/([^/]+)\/([^/@]+)@([^/]+)(?:\/(.*))?$/.exec(path);
  if (!match) return null;
  return { owner: match[1], repo: match[2], ref: match[3].replaceAll("%2F", "/"), path: match[4] ?? "" };
}

export class Repo extends Store {
  constructor(clock, client, owner, repo, branch) {
    super(clock);
    this.client = client;
    this.owner = owner;
    this.repo = repo;
    this.branch = branch;
    /// The commit the files were last brought up to, and its tree.
    this.base = null;
    this.baseTree = null;
    /// path → {sha, mode, size}: the files of `base`.
    this.tree = new Map();
    this.treeDirs = new Set();
    /// Files of `base` the app removed, to remove in the next commit.
    this.deleted = new Set();
    /// Inode numbers handed out for files not read yet.
    this.inodes = new Map();
    this.committing = null;
    /// Called after any change to what is waiting to be committed.
    this.onPending = () => {};
  }

  get prefix() {
    return mountPrefix(this.owner, this.repo, this.branch);
  }

  /// Lists the branch's files.
  async load() {
    const head = await this.client.headSha(this.owner, this.repo, this.branch);
    await this.adopt(head, await this.client.tree(this.owner, this.repo, head));
  }

  adopt(head, tree) {
    this.base = head;
    this.baseTree = tree.sha;
    this.tree = tree.files;
    this.treeDirs = new Set();
    for (const path of this.tree.keys()) {
      const parts = path.split("/");
      for (let n = 1; n < parts.length; n++) this.treeDirs.add(parts.slice(0, n).join("/"));
    }
  }

  inode(rel) {
    if (!this.inodes.has(rel)) this.inodes.set(rel, this.clock.inode());
    return this.inodes.get(rel);
  }

  remote(rel) {
    return this.deleted.has(rel) ? null : (this.tree.get(rel) ?? null);
  }

  isDir(rel) {
    return super.isDir(rel) || this.treeDirs.has(rel);
  }

  hasFile(rel) {
    return this.files.has(rel) || Boolean(this.remote(rel));
  }

  statFile(rel) {
    const loaded = super.statFile(rel);
    if (loaded) return loaded;
    const remote = this.remote(rel);
    if (!remote) return null;
    const at = this.clock.started;
    return { size: remote.size, mtime: at, ctime: at, ino: this.inode(rel), mode: modeOf(remote.mode) };
  }

  entry(rel) {
    const loaded = this.files.get(rel);
    if (loaded) return loaded;
    const remote = this.remote(rel);
    if (!remote) return null;
    let data;
    try {
      data = this.client.readBlobSync(this.owner, this.repo, remote.sha, this.base, rel);
    } catch (err) {
      throw fsError("EIO", err.message);
    }
    const at = this.clock.started;
    const entry = { data, mtime: at, ctime: at, ino: this.inode(rel), mode: modeOf(remote.mode), session: false };
    entry.dirty = false;
    entry.version = 0;
    entry.remoteData = data;
    this.files.set(rel, entry);
    return entry;
  }

  changed(rel, entry) {
    if (entry) entry.rel = rel;
    if (entry === null) {
      if (this.tree.has(rel)) this.deleted.add(rel);
    } else if (entry) {
      this.deleted.delete(rel);
      entry.version = (entry.version ?? 0) + 1;
      const remote = this.tree.get(rel);
      // A session file is the app's own, until GitHub has it.
      entry.dirty = !entry.session;
      if (entry.dirty && remote && remote.mode === gitModeOf(entry.mode) && this.sameAsRemote(entry, remote)) {
        entry.dirty = false;
      }
    }
    this.onPending();
  }

  /// Whether `entry` holds what GitHub has, as far as a commit goes: the
  /// same bytes, or, for a notes file, the same notes with only the view
  /// changed (see `withoutView`).
  sameAsRemote(entry, remote) {
    if (entry.remoteData === undefined) return false;
    if (entry.data.length === remote.size && equal(entry.data, entry.remoteData)) return true;
    return entry.rel?.endsWith(".canvas") && withoutView(entry.data) !== null && withoutView(entry.data) === withoutView(entry.remoteData);
  }

  /// What the next commit would change: `[{rel, data, mode, entry,
  /// version}]`, `data` null for a removal.
  pending() {
    const out = [];
    for (const [rel, entry] of this.files) {
      if (entry.dirty) out.push({ rel, data: entry.data, mode: entry.mode, entry, version: entry.version });
    }
    for (const rel of this.deleted) out.push({ rel, data: null });
    return out;
  }

  /// Brings in commits made elsewhere. Files the app has read take
  /// GitHub's version and a new modified time (so the app sees them
  /// change on disk), keeping their inode; a session file GitHub now has
  /// becomes an ordinary file. Returns the paths that changed.
  async sync() {
    const head = await this.client.headSha(this.owner, this.repo, this.branch);
    if (head === this.base) return [];
    return this.bringIn(head);
  }

  async bringIn(head) {
    const tree = await this.client.tree(this.owner, this.repo, head);
    const paths = new Set([...this.files.keys(), ...this.tree.keys(), ...tree.files.keys()]);
    const changed = [];
    const fetched = new Map();
    for (const rel of paths) {
      const before = this.tree.get(rel)?.sha;
      const after = tree.files.get(rel);
      if (before === after?.sha) continue;
      changed.push(rel);
      if (after && this.files.has(rel)) {
        fetched.set(rel, await this.client.readBlob(this.owner, this.repo, after.sha, head, rel));
      }
    }
    // All fetched: now change everything at once, between two frames.
    for (const rel of changed) {
      const after = tree.files.get(rel);
      const entry = this.files.get(rel);
      this.deleted.delete(rel);
      if (!entry) continue;
      if (after) {
        entry.data = fetched.get(rel);
        entry.remoteData = entry.data;
        entry.mtime = this.clock.stamp();
        entry.mode = modeOf(after.mode);
        entry.session = false;
        entry.dirty = false;
      } else if (!entry.dirty) {
        this.files.delete(rel);
      }
    }
    this.adopt(head, tree);
    if (changed.length) this.onPending();
    return changed;
  }

  /// Commits what the app changed, on top of the branch as it is now
  /// (bringing in commits made elsewhere first). Resolves to the commit,
  /// or null when there was nothing to commit.
  commit(message) {
    this.committing ??= this.commitOnce(message).finally(() => {
      this.committing = null;
      this.onPending();
    });
    return this.committing;
  }

  async commitOnce(message) {
    const head = await this.client.headSha(this.owner, this.repo, this.branch);
    if (head !== this.base) await this.bringIn(head);
    const changes = this.pending();
    if (!changes.length) return null;
    const entries = [];
    for (const change of changes) {
      if (change.data === null) {
        entries.push({ path: change.rel, mode: REGULAR, type: "blob", sha: null });
        continue;
      }
      change.sha = await this.client.createBlob(this.owner, this.repo, change.data);
      entries.push({ path: change.rel, mode: gitModeOf(change.mode), type: "blob", sha: change.sha });
    }
    const tree = await this.client.createTree(this.owner, this.repo, this.baseTree, entries);
    const commit = await this.client.createCommit(this.owner, this.repo, message, tree, [this.base]);
    await this.client.updateRef(this.owner, this.repo, this.branch, commit);
    this.base = commit;
    this.baseTree = tree;
    for (const change of changes) {
      if (change.data === null) {
        this.tree.delete(change.rel);
        this.deleted.delete(change.rel);
        continue;
      }
      this.tree.set(change.rel, { sha: change.sha, mode: gitModeOf(change.mode), size: change.data.length });
      const parts = change.rel.split("/");
      for (let n = 1; n < parts.length; n++) this.treeDirs.add(parts.slice(0, n).join("/"));
      // Written again while committing: still to commit.
      if (this.files.get(change.rel) === change.entry && change.entry.version === change.version) {
        change.entry.dirty = false;
        change.entry.remoteData = change.data;
      }
    }
    return commit;
  }

  /// Every file path in the repository, as the app sees it.
  list() {
    const paths = new Set(this.files.keys());
    for (const rel of this.tree.keys()) if (!this.deleted.has(rel)) paths.add(rel);
    return [...paths];
  }
}

/// A notes file's text without what only records the view: the session
/// (`notegraph.state`: the view shown, the map's position and zoom, the
/// focus) and the notes open in the panels (`notegraph.open`). Saving
/// after panning the map or opening a note changes only these, which is
/// not worth a commit. Null when the file is not JSON.
export function withoutView(bytes) {
  let json;
  try {
    json = JSON.parse(new TextDecoder().decode(bytes));
  } catch {
    return null;
  }
  if (json && typeof json.notegraph === "object" && json.notegraph) {
    delete json.notegraph.state;
    delete json.notegraph.open;
  }
  return JSON.stringify(json);
}

function equal(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}
