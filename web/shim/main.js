// notegraph in the browser: the page around the app. Picks the notes
// file (a GitHub repository's, or the scratch pad kept in this browser),
// sets up the file system the app sees, starts the app (Rust compiled to
// WebAssembly, in ../pkg/), and commits what it saves back to GitHub.

import { Vfs, normalize } from "./vfs.js";
import { Repo, mountPrefix, parseMounted } from "./repo.js";
import { GitHub, parseLocation, formatLocation } from "./github.js";
import { makeHost, catchPastes } from "./host.js";

const TOKEN_KEY = "notegraph-web.github-token";
/// How long after the app's last write its changes are committed.
const COMMIT_DELAY = 15_000;
/// How often GitHub is asked whether the branch moved.
const SYNC_INTERVAL = 20_000;
const FONTS = ["DejaVuSansMono", "DejaVuSansMono-Bold", "DejaVuSansMono-Oblique", "DejaVuSansMono-BoldOblique"];

const $ = (sel) => document.querySelector(sel);

const vfs = new Vfs({ storage: safeLocalStorage() });
/// prefix → Repo, every repository mounted.
const repos = new Map();
let github = new GitHub(loadToken());
let commitTimer = null;
let lastError = "";

function safeLocalStorage() {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function loadToken() {
  return sessionStorage.getItem(TOKEN_KEY) || safeLocalStorage()?.getItem(TOKEN_KEY) || "";
}

function saveToken(token, remember) {
  sessionStorage.setItem(TOKEN_KEY, token);
  if (remember) safeLocalStorage()?.setItem(TOKEN_KEY, token);
  else safeLocalStorage()?.removeItem(TOKEN_KEY);
  github.token = token;
}

// ---------------------------------------------------------------------------
// Repositories

/// Mounts `owner/repo@branch`, once: lists its files.
async function mountRepo(owner, repo, branch) {
  branch ||= await github.defaultBranch(owner, repo);
  const prefix = mountPrefix(owner, repo, branch);
  if (repos.has(prefix)) return repos.get(prefix);
  const store = new Repo(vfs.clock, github, owner, repo, branch);
  await store.load();
  store.onPending = () => pendingChanged();
  vfs.mount(prefix, store);
  repos.set(prefix, store);
  return store;
}

/// A location typed or linked (`owner/repo@branch:path`, or a GitHub
/// URL) as a path in the file system, mounting its repository.
async function pathOfLocation(text) {
  let loc = parseLocation(text);
  if (!loc) return null;
  if (loc.rest) loc = await github.resolveBlobPath(loc);
  const store = await mountRepo(loc.owner, loc.repo, loc.ref);
  return normalize(`${store.prefix}/${loc.path}`);
}

function pending() {
  let count = 0;
  for (const repo of repos.values()) count += repo.pending().length;
  return count;
}

function pendingChanged() {
  clearTimeout(commitTimer);
  if (pending() && github.token) commitTimer = setTimeout(commitAll, COMMIT_DELAY);
  showBar();
}

async function commitAll() {
  clearTimeout(commitTimer);
  if (!github.token) {
    askToken("Committing to GitHub needs a token.");
    return;
  }
  showBar("Committing…");
  try {
    for (const repo of repos.values()) {
      const files = repo.pending().map((c) => c.rel.split("/").pop());
      if (!files.length) continue;
      await repo.commit(`Update ${[...new Set(files)].join(", ")} from notegraph web`);
    }
    lastError = "";
  } catch (err) {
    lastError = `Could not commit: ${err.message}`;
    console.error(err);
  }
  showBar();
}

async function syncAll() {
  if (document.hidden) return;
  for (const repo of repos.values()) {
    if (repo.committing) continue;
    try {
      const changed = await repo.sync();
      if (changed.length) console.log("notegraph: changed on GitHub:", changed.join(", "));
    } catch (err) {
      console.warn("notegraph: could not check GitHub for changes:", err.message);
    }
  }
}

// ---------------------------------------------------------------------------
// The bar: where the file is kept, and whether it is committed

function showBar(working) {
  const bar = $("#bar");
  const where = $("#bar-where");
  const state = $("#bar-state");
  const commit = $("#bar-commit");
  bar.hidden = false;
  const first = [...repos.values()][0];
  where.textContent = first ? `${first.owner}/${first.repo}@${first.branch}` : "This browser";
  const count = pending();
  commit.hidden = !count || Boolean(working);
  state.classList.toggle("error", Boolean(lastError) && !working);
  if (working) state.textContent = working;
  else if (lastError) state.textContent = lastError;
  else if (!repos.size) state.textContent = "saved in this browser";
  else if (!count) state.textContent = "committed";
  else if (!github.token) state.textContent = `${count} file${count > 1 ? "s" : ""} not committed: add a token`;
  else state.textContent = `${count} file${count > 1 ? "s" : ""} to commit`;
}

function canvas() {
  return document.querySelector("#notegraph canvas");
}

function refocus() {
  canvas()?.focus();
}

// ---------------------------------------------------------------------------
// Dialogs

function askToken(reason = "") {
  const dialog = $("#token-dialog");
  $("#token-reason").textContent = reason;
  $("#token").value = github.token;
  $("#token-remember").checked = Boolean(safeLocalStorage()?.getItem(TOKEN_KEY));
  dialog.showModal();
}

/// The app's file dialog: lists the files of the repository (or of this
/// browser) and resolves to the path chosen, or null.
function chooseFile({ title, save, canvasFilter, dir }) {
  const dialog = $("#file-dialog");
  const input = $("#file-path");
  const list = $("#file-list");
  $("#file-title").textContent = title;
  $("#file-ok").textContent = save ? "Save" : "Open";
  const mounted = parseMounted(normalize(dir));
  const root = mounted ? mountPrefix(mounted.owner, mounted.repo, mounted.ref) : "/";
  const base = normalize(dir);
  const files = vfs
    .listUnder(root)
    .filter((path) => !path.startsWith("/fonts/") && !path.startsWith("/gh/") === !mounted)
    .filter((path) => !canvasFilter || path.endsWith(".canvas"));
  list.replaceChildren(
    ...files.map((path) => {
      const item = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = path.startsWith(base + "/") ? path.slice(base.length + 1) : path;
      button.onclick = () => {
        input.value = button.textContent;
        if (!save) $("#file-ok").click();
      };
      item.append(button);
      return item;
    }),
  );
  $("#file-hint").textContent = mounted
    ? `In ${mounted.owner}/${mounted.repo}@${mounted.ref}. A path from /, or owner/repo@branch:path for another repository.`
    : "Kept in this browser. Or owner/repo@branch:path for a GitHub repository.";
  input.value = "";
  dialog.showModal();
  input.focus();
  return new Promise((resolve, reject) => {
    const finish = async (ok) => {
      $("#file-form").onsubmit = null;
      dialog.onclose = null;
      dialog.close();
      refocus();
      if (!ok) return resolve(null);
      const text = input.value.trim();
      if (!text) return resolve(null);
      try {
        let path = parseLocation(text) ? await pathOfLocation(text) : null;
        path ??= text.startsWith("/") && !mounted ? normalize(text) : normalize(text.startsWith("/") ? root + text : `${base}/${text}`);
        if (save && canvasFilter && vfs.stat(path) && !confirm(`${path} exists. Replace it?`)) return resolve(null);
        resolve(path);
      } catch (err) {
        reject(err);
      }
    };
    $("#file-form").onsubmit = (event) => {
      event.preventDefault();
      finish(true);
    };
    $("#file-cancel").onclick = () => finish(false);
    dialog.onclose = () => finish(false);
  });
}

// ---------------------------------------------------------------------------
// Starting

function fatal(message) {
  const box = $("#fatal");
  box.textContent = message;
  box.hidden = false;
}

async function loadFonts() {
  await Promise.all(
    FONTS.map(async (name) => {
      const res = await fetch(`fonts/${name}.ttf`);
      if (!res.ok) throw new Error(`could not load the font ${name} (${res.status})`);
      vfs.fonts.add(`${name}.ttf`, new Uint8Array(await res.arrayBuffer()));
    }),
  );
}

/// What the page's address names: `#gh=owner/repo@branch:path`, else the
/// scratch pad.
function requested() {
  const hash = new URLSearchParams(location.hash.slice(1));
  return hash.get("gh");
}

async function start() {
  const wanted = requested();
  let startPath = null;
  $("#start").hidden = true;
  $("#loading").hidden = false;
  try {
    const [path] = await Promise.all([wanted ? pathOfLocation(wanted) : null, loadFonts()]);
    if (wanted && !path) throw new Error(`not a GitHub file: ${wanted}`);
    startPath = path;
    if (startPath) {
      const at = parseMounted(startPath);
      document.title = `${at.path.split("/").pop()} — notegraph`;
    }
  } catch (err) {
    $("#loading").hidden = true;
    showStart(err.message);
    return;
  }
  globalThis.notegraphHost = makeHost(vfs, { startPath, chooseFile, fatal });
  catchPastes(canvas);
  const wasm = await import("../pkg/notegraph.js");
  await wasm.default();
  $("#loading").hidden = true;
  wasm.startNotegraph();
  showBar();
  setInterval(syncAll, SYNC_INTERVAL);
  window.addEventListener("focus", syncAll);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden && pending() && github.token) commitAll();
  });
  window.addEventListener("beforeunload", (event) => {
    if (pending()) event.preventDefault();
  });
}

function showStart(error = "") {
  $("#start").hidden = false;
  $("#start-error").textContent = error;
  $("#start-token").value = github.token;
  $("#start-location").value = requested() ?? "";
  $("#start-location").focus();
}

/// Opens `location` (a GitHub file) or, when empty, the scratch pad, by
/// changing the page's address and starting again.
function openLocation(text) {
  let hash = "#scratch";
  if (text) {
    const loc = parseLocation(text);
    hash = loc && !loc.rest ? `#gh=${formatLocation(loc)}` : `#gh=${text}`;
  }
  // A new address starts again through `hashchange`.
  if (location.hash === hash) location.reload();
  else location.hash = hash;
}

function wire() {
  $("#start-form").onsubmit = (event) => {
    event.preventDefault();
    const token = $("#start-token").value.trim();
    saveToken(token, $("#start-remember").checked);
    const text = $("#start-location").value.trim();
    if (!text) return showStart("Type a GitHub file, or open the scratch pad.");
    openLocation(text);
  };
  $("#start-scratch").onclick = () => openLocation("");
  $("#bar-commit").onclick = () => {
    commitAll();
    refocus();
  };
  $("#bar-token").onclick = () => askToken();
  $("#bar-open").onclick = () => {
    if (pending() && !confirm("Some changes are not committed yet. Open another file anyway?")) return;
    $("#loading").hidden = true;
    showStart();
  };
  $("#token-form").onsubmit = () => {
    saveToken($("#token").value.trim(), $("#token-remember").checked);
    pendingChanged();
    refocus();
  };
  $("#token-dialog").onclose = refocus;
}

wire();
// With a file named in the address, or a scratch pad used before, start
// straight away; otherwise ask.
if (requested() || location.hash === "#scratch") start();
else showStart();

window.addEventListener("hashchange", () => location.reload());
