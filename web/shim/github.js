// GitHub's REST API from the browser: what the shim needs to read a
// repository's files and commit changes back. Reads of a public
// repository need no token; committing needs one that may write the
// repository's contents.

const API = "https://api.github.com";
const RAW = "https://raw.githubusercontent.com";

/// Where a file lives: `{owner, repo, ref, path}`, written
/// `owner/repo@ref:path` in the page's address.
export function formatLocation({ owner, repo, ref, path }) {
  return `${owner}/${repo}${ref ? `@${ref}` : ""}:${path}`;
}

/// Parses `owner/repo@ref:path` or `owner/repo:path`, or a github.com
/// blob URL (`https://github.com/owner/repo/blob/ref/path`). A URL's ref
/// may hold slashes, so it comes back as `{owner, repo, rest}` for
/// `resolveBlobPath` to split. Returns null when it is neither.
export function parseLocation(text) {
  text = text.trim();
  const short = /^([\w.-]+)\/([\w.-]+)(?:@([^:]+))?:(.+)$/.exec(text);
  if (short && !text.startsWith("http")) {
    return { owner: short[1], repo: short[2], ref: short[3] ?? "", path: short[4].replace(/^\/+/, "") };
  }
  let url;
  try {
    url = new URL(text);
  } catch {
    return null;
  }
  const parts = url.pathname.split("/").filter(Boolean).map(decodeURIComponent);
  if (url.hostname === "raw.githubusercontent.com" && parts.length >= 4) {
    return { owner: parts[0], repo: parts[1], rest: parts.slice(2) };
  }
  if (url.hostname !== "github.com" || parts.length < 5) return null;
  if (parts[2] !== "blob" && parts[2] !== "edit" && parts[2] !== "raw") return null;
  return { owner: parts[0], repo: parts[1], rest: parts.slice(3) };
}

export class GitHubError extends Error {
  constructor(status, message, hasToken) {
    super(explain(status, message, hasToken));
    this.status = status;
  }
}

export class GitHub {
  /// `token` may be empty, for reading public repositories.
  constructor(token, fetchImpl = (...args) => fetch(...args)) {
    this.token = token || "";
    this.fetch = fetchImpl;
    /// ETags and answers of conditional requests, by URL.
    this.etags = new Map();
  }

  headers(accept = "application/vnd.github+json") {
    const headers = { Accept: accept, "X-GitHub-Api-Version": "2022-11-28" };
    if (this.token) headers.Authorization = `Bearer ${this.token}`;
    return headers;
  }

  async request(method, path, body, { accept, conditional = false } = {}) {
    const url = path.startsWith("http") ? path : `${API}${path}`;
    const headers = this.headers(accept);
    if (body) headers["Content-Type"] = "application/json";
    const cached = conditional ? this.etags.get(url) : null;
    if (cached) headers["If-None-Match"] = cached.etag;
    const res = await this.fetch(url, {
      method,
      headers,
      body: body ? JSON.stringify(body) : undefined,
      cache: "no-store",
    });
    // A 304 does not count against the rate limit: polling is free.
    if (res.status === 304 && cached) return cached.value;
    if (!res.ok) {
      let message = res.statusText;
      try {
        message = (await res.json()).message ?? message;
      } catch {
        /* not JSON */
      }
      throw new GitHubError(res.status, message, Boolean(this.token));
    }
    const value = accept?.endsWith(".sha") ? (await res.text()).trim() : await res.json();
    const etag = res.headers.get("ETag");
    if (conditional && etag) this.etags.set(url, { etag, value });
    return value;
  }

  /// The repository's default branch.
  async defaultBranch(owner, repo) {
    return (await this.request("GET", `/repos/${owner}/${repo}`)).default_branch;
  }

  /// Splits a URL's `ref/path...` into ref and path by asking which
  /// prefix names a branch or tag, longest first.
  async resolveBlobPath({ owner, repo, rest }) {
    for (let n = rest.length - 1; n >= 1; n--) {
      const ref = rest.slice(0, n).join("/");
      try {
        await this.headSha(owner, repo, ref);
        return { owner, repo, ref, path: rest.slice(n).join("/") };
      } catch (err) {
        if (err.status !== 404 && err.status !== 422) throw err;
      }
    }
    return { owner, repo, ref: rest[0], path: rest.slice(1).join("/") };
  }

  /// The commit `ref` (a branch) points at. Asked with the last answer's
  /// ETag, so asking again while nothing changed costs nothing.
  async headSha(owner, repo, ref) {
    return this.request("GET", `/repos/${owner}/${repo}/commits/${encodeURIComponent(ref)}`, null, {
      accept: "application/vnd.github.sha",
      conditional: true,
    });
  }

  /// The files of commit `commit`: `{sha (the tree's), files: Map(path →
  /// {sha, mode, size})}`.
  async tree(owner, repo, commit) {
    const tree = await this.request("GET", `/repos/${owner}/${repo}/git/trees/${commit}?recursive=1`);
    if (tree.truncated) console.warn("notegraph: the repository is too big to list whole; some files may be missing");
    const files = new Map();
    for (const item of tree.tree) {
      if (item.type === "blob") files.set(item.path, { sha: item.sha, mode: item.mode, size: item.size ?? 0 });
    }
    return { sha: tree.sha, files };
  }

  /// A file's bytes: blob `sha`, at `path` in `commit`.
  async readBlob(owner, repo, sha, commit, path) {
    if (!this.token) {
      // Public repositories, through the CDN: no rate limit.
      const res = await this.fetch(`${RAW}/${owner}/${repo}/${commit}/${encodePath(path)}`);
      if (!res.ok) throw new GitHubError(res.status, res.statusText, false);
      return new Uint8Array(await res.arrayBuffer());
    }
    const blob = await this.request("GET", `/repos/${owner}/${repo}/git/blobs/${sha}`);
    return decodeBase64(blob.content);
  }

  /// `readBlob`, synchronously: the app reads files when it needs them
  /// and waits for the answer, as it does from a disk.
  readBlobSync(owner, repo, sha, commit, path) {
    const xhr = new XMLHttpRequest();
    if (this.token) {
      xhr.open("GET", `${API}/repos/${owner}/${repo}/git/blobs/${sha}`, false);
      for (const [name, value] of Object.entries(this.headers("application/vnd.github.raw"))) {
        xhr.setRequestHeader(name, value);
      }
    } else {
      xhr.open("GET", `${RAW}/${owner}/${repo}/${commit}/${encodePath(path)}`, false);
    }
    // Bytes through a synchronous request: each char is one byte.
    xhr.overrideMimeType("text/plain; charset=x-user-defined");
    xhr.send();
    if (xhr.status < 200 || xhr.status >= 300) throw new GitHubError(xhr.status, xhr.statusText, Boolean(this.token));
    const text = xhr.responseText;
    const bytes = new Uint8Array(text.length);
    for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i) & 0xff;
    return bytes;
  }

  async createBlob(owner, repo, bytes) {
    const body = { content: encodeBase64(bytes), encoding: "base64" };
    return (await this.request("POST", `/repos/${owner}/${repo}/git/blobs`, body)).sha;
  }

  /// A tree: `base` with `entries` (`{path, mode, type, sha}`, a null sha
  /// removing the path) changed.
  async createTree(owner, repo, base, entries) {
    return (await this.request("POST", `/repos/${owner}/${repo}/git/trees`, { base_tree: base, tree: entries })).sha;
  }

  async createCommit(owner, repo, message, tree, parents) {
    return (await this.request("POST", `/repos/${owner}/${repo}/git/commits`, { message, tree, parents })).sha;
  }

  /// Moves `branch` to `sha`; fails (422) if that is not a fast-forward.
  async updateRef(owner, repo, branch, sha) {
    await this.request("PATCH", `/repos/${owner}/${repo}/git/refs/heads/${encodePath(branch)}`, { sha, force: false });
  }
}

function explain(status, message, hasToken) {
  if (status === 404) {
    return hasToken
      ? `Not found (${message}). Check the repository, branch and path, and that the token can read this repository.`
      : `Not found (${message}). For a private repository, add a token.`;
  }
  if (status === 401) return `GitHub refused the token (${message}).`;
  if (status === 403 && /rate limit/i.test(message)) return `GitHub's rate limit was reached (${message}). A token raises it.`;
  if (status === 403) return `GitHub refused (${message}). Committing needs a token with Contents: read and write.`;
  if (status === 422) return `GitHub refused the change (${message}).`;
  return `GitHub: ${status} ${message}`;
}

const encodePath = (path) => path.split("/").map(encodeURIComponent).join("/");

export function decodeBase64(base64) {
  const bin = atob(base64.replace(/\s/g, ""));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

export function encodeBase64(bytes) {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}
