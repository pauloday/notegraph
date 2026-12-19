// The files the app sees in the browser: one synchronous file system over
// three kinds of storage, so the Rust app reads and writes paths exactly
// as it does on the desktop.
//
// - `/gh/OWNER/REPO@BRANCH/...` is a GitHub repository (a `Repo`, see
//   repo.js): read from GitHub, and committed back by the shim.
// - `/fonts/...` holds the fonts the page ships, read-only.
// - Every other path is the browser's own storage (localStorage), which
//   is where the scratch pad and the default settings live.
//
// A file made with an exclusive create (`File::create_new`: how a log
// note makes its input file, which the desktop app removes when it
// closes) is a *session file*: it lives in memory only, is never saved to
// the browser's storage or committed, and is gone after a reload, as the
// desktop's are gone after the app closes. If GitHub gets a file at that
// path, GitHub's version wins and it is an ordinary file from then on.

const encoder = new TextEncoder();

/// An error the Rust side maps to an `io::ErrorKind`: `"CODE message"`.
export function fsError(code, message) {
  return `${code} ${message}`;
}

/// `path` made absolute ("/" is the working folder) with `.`, `..` and
/// repeated slashes resolved, and no trailing slash.
export function normalize(path) {
  const out = [];
  for (const part of String(path).split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") out.pop();
    else out.push(part);
  }
  return "/" + out.join("/");
}

/// The folder holding `path` ("/" for a top-level one).
export function dirname(path) {
  const at = path.lastIndexOf("/");
  return at <= 0 ? "/" : path.slice(0, at);
}

/// Every folder above `path`, nearest last, without "/".
function ancestors(path) {
  const parts = path.split("/").filter(Boolean);
  const out = [];
  for (let n = 1; n < parts.length; n++) out.push("/" + parts.slice(0, n).join("/"));
  return out;
}

const FILE = 1;
const DIR = 2;

/// Files kept in memory, with what the app sees of each: its bytes,
/// times, inode and mode. The base for every kind of storage.
export class Store {
  constructor(clock) {
    this.clock = clock;
    /// path (relative to the store, no leading slash) → entry
    this.files = new Map();
    /// Folders made with `mkdirp`, beyond those holding files.
    this.dirs = new Set();
  }

  /// A time later than any handed out before, so two writes in the same
  /// millisecond still look different to the app's polling.
  stamp() {
    return this.clock.stamp();
  }

  isDir(rel) {
    if (rel === "") return true;
    if (this.dirs.has(rel)) return true;
    const prefix = rel + "/";
    for (const path of this.files.keys()) if (path.startsWith(prefix)) return true;
    return false;
  }

  /// The entry for `rel`, loading it if the store loads lazily; null
  /// when there is no file.
  entry(rel) {
    return this.files.get(rel) ?? null;
  }

  /// Whether there is a file at `rel`, without reading it.
  hasFile(rel) {
    return this.files.has(rel);
  }

  /// `[kind, len, mtime, ctime, ino, mode]` or null.
  stat(rel) {
    const file = this.statFile(rel);
    if (file) return [FILE, file.size, file.mtime, file.ctime, file.ino, file.mode];
    if (this.isDir(rel)) return [DIR, 0, this.clock.started, this.clock.started, 0, 0o755];
    return null;
  }

  /// What `stat` shows of a file: its size and times, without its
  /// bytes where the store can tell them apart.
  statFile(rel) {
    const entry = this.files.get(rel);
    return entry ? { ...entry, size: entry.data.length } : null;
  }

  read(rel) {
    const entry = this.entry(rel);
    if (entry) return entry.data;
    if (this.isDir(rel)) throw fsError("EISDIR", "is a folder");
    return null;
  }

  write(rel, data, createNew) {
    if (this.isDir(rel) && rel !== "") throw fsError("EISDIR", "is a folder");
    const parent = rel.includes("/") ? rel.slice(0, rel.lastIndexOf("/")) : "";
    if (!this.isDir(parent)) throw fsError("ENOENT", "no such folder");
    const old = this.hasFile(rel) ? this.entry(rel) : null;
    if (old && createNew) throw fsError("EEXIST", "file exists");
    const now = this.stamp();
    // Keeps what a store knows of the file besides (repo.js: GitHub's
    // copy of it).
    const entry = {
      ...old,
      data: Uint8Array.from(data),
      mtime: now,
      ctime: old?.ctime ?? now,
      ino: old?.ino ?? this.clock.inode(),
      mode: old?.mode ?? 0o644,
      session: old ? old.session : Boolean(createNew),
    };
    this.files.set(rel, entry);
    this.changed(rel, entry);
  }

  remove(rel) {
    if (!this.hasFile(rel)) throw fsError("ENOENT", "no such file");
    this.files.delete(rel);
    this.changed(rel, null);
  }

  mkdirp(rel) {
    if (this.hasFile(rel)) throw fsError("EEXIST", "a file is there");
    if (rel !== "") this.dirs.add(rel);
    this.changed(rel, undefined);
  }

  chmod(rel, mode) {
    const entry = this.entry(rel);
    if (!entry) throw fsError("ENOENT", "no such file");
    entry.mode = mode & 0o7777;
    this.changed(rel, entry);
  }

  /// Every file path in the store.
  list() {
    return [...this.files.keys()];
  }

  /// Called after every change; `entry` is null for a removal and
  /// undefined for a new folder.
  changed() {}
}

/// The browser's own storage: kept in localStorage under one key per
/// file, except session files.
export class LocalStore extends Store {
  constructor(clock, storage, prefix = "notegraph-vfs:") {
    super(clock);
    this.storage = storage;
    this.prefix = prefix;
    this.load();
  }

  load() {
    if (!this.storage) return;
    for (let i = 0; i < this.storage.length; i++) {
      const key = this.storage.key(i);
      if (!key?.startsWith(this.prefix)) continue;
      try {
        const saved = JSON.parse(this.storage.getItem(key));
        const rel = key.slice(this.prefix.length);
        if (saved.dir) {
          this.dirs.add(rel);
          continue;
        }
        this.files.set(rel, {
          data: encoder.encode(saved.text),
          mtime: saved.mtime,
          ctime: saved.ctime ?? saved.mtime,
          ino: this.clock.inode(),
          mode: saved.mode ?? 0o644,
          session: false,
        });
      } catch {
        /* not ours, or damaged: skipped */
      }
    }
  }

  changed(rel, entry) {
    if (!this.storage) return;
    const key = this.prefix + rel;
    try {
      if (entry === null) this.storage.removeItem(key);
      else if (entry === undefined) {
        if (rel !== "") this.storage.setItem(key, JSON.stringify({ dir: true }));
      } else if (!entry.session) {
        const text = new TextDecoder().decode(entry.data);
        this.storage.setItem(key, JSON.stringify({ text, mtime: entry.mtime, ctime: entry.ctime, mode: entry.mode }));
      }
    } catch (err) {
      console.warn("notegraph: could not keep", rel, "in the browser's storage:", err);
    }
  }
}

/// Files the page serves (the fonts), read-only, loaded before the app
/// starts.
export class StaticStore extends Store {
  add(rel, data) {
    const now = this.clock.started;
    this.files.set(rel, { data, mtime: now, ctime: now, ino: this.clock.inode(), mode: 0o444, session: false });
  }

  write() {
    throw fsError("EACCES", "read-only");
  }

  remove() {
    throw fsError("EACCES", "read-only");
  }

  mkdirp() {
    throw fsError("EACCES", "read-only");
  }

  chmod() {
    throw fsError("EACCES", "read-only");
  }
}

/// Times and inode numbers for every store.
export class Clock {
  constructor(now = () => Date.now()) {
    this.now = now;
    this.started = now();
    this.last = this.started;
    this.nextInode = 1;
  }

  stamp() {
    this.last = Math.max(this.now(), this.last + 1);
    return this.last;
  }

  inode() {
    return this.nextInode++;
  }
}

/// The whole file system: paths routed to the store mounted at the
/// longest matching prefix, else to the browser's storage.
export class Vfs {
  constructor({ storage = null, now } = {}) {
    this.clock = new Clock(now);
    this.local = new LocalStore(this.clock, storage);
    this.fonts = new StaticStore(this.clock);
    /// prefix (e.g. "/gh/o/r@main") → store
    this.mounts = new Map([["/fonts", this.fonts]]);
  }

  mount(prefix, store) {
    this.mounts.set(normalize(prefix), store);
  }

  /// The store holding `path`, and the path within it.
  route(path) {
    const full = normalize(path);
    let best = null;
    for (const prefix of this.mounts.keys()) {
      if ((full === prefix || full.startsWith(prefix + "/")) && (!best || prefix.length > best.length)) best = prefix;
    }
    if (best) return { store: this.mounts.get(best), rel: full.slice(best.length + 1), prefix: best };
    // The folders above every mount exist, so `/gh` can be listed.
    return { store: this.local, rel: full.slice(1), prefix: "" };
  }

  stat(path) {
    const { store, rel } = this.route(path);
    const stat = store.stat(rel);
    if (stat) return stat;
    const full = normalize(path);
    for (const prefix of this.mounts.keys()) {
      if (prefix.startsWith(full + "/")) return [DIR, 0, this.clock.started, this.clock.started, 0, 0o755];
    }
    return null;
  }

  read(path) {
    const { store, rel } = this.route(path);
    return store.read(rel);
  }

  readText(path) {
    const data = this.read(path);
    return data && new TextDecoder().decode(data);
  }

  write(path, data, createNew = false) {
    if (typeof data === "string") data = encoder.encode(data);
    const { store, rel } = this.route(path);
    if (rel === "") throw fsError("EISDIR", "is a folder");
    store.write(rel, data, createNew);
  }

  remove(path) {
    const { store, rel } = this.route(path);
    store.remove(rel);
  }

  mkdirp(path) {
    const { store, rel } = this.route(path);
    // Folders on the way to a mount are there already.
    if (store === this.local && this.stat(path)) return;
    for (const dir of ancestors("/" + rel)) if (!store.isDir(dir.slice(1))) store.mkdirp(dir.slice(1));
    if (!store.isDir(rel)) store.mkdirp(rel);
  }

  rename(from, to) {
    const data = this.read(from);
    if (!data) throw fsError("ENOENT", "no such file");
    const mode = this.stat(from)[5];
    this.write(to, data);
    const { store, rel } = this.route(to);
    if (mode !== 0o644) store.chmod(rel, mode);
    this.remove(from);
  }

  chmod(path, mode) {
    const { store, rel } = this.route(path);
    store.chmod(rel, mode);
  }

  realpath(path) {
    return this.stat(path) ? normalize(path) : null;
  }

  /// Every file under `dir` (a full path), as full paths.
  listUnder(dir) {
    const full = normalize(dir);
    const out = [];
    const stores = [["", this.local], ...this.mounts.entries()];
    for (const [prefix, store] of stores) {
      for (const rel of store.list()) {
        const path = `${prefix}/${rel}`;
        if (full === "/" || path.startsWith(full + "/")) out.push(path);
      }
    }
    return out.sort();
  }
}
