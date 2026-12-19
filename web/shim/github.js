// Reading and committing notes files in a GitHub repository, through the
// REST API from the browser. Reads of a public repository need no token;
// saving needs a token that may write the repository's contents.

const API = "https://api.github.com";

/// Where a file lives: `{owner, repo, ref, path}`.
/// Written as `owner/repo@ref:path` in the page's address.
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
    return { owner: short[1], repo: short[2], ref: short[3] ?? "", path: short[4] };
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

export class GitHub {
  /// `token` may be empty, for reading public repositories.
  constructor(token) {
    this.token = token || "";
  }

  async request(method, url, body) {
    const headers = { Accept: "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28" };
    if (this.token) headers.Authorization = `Bearer ${this.token}`;
    if (body) headers["Content-Type"] = "application/json";
    const res = await fetch(url.startsWith("http") ? url : `${API}${url}`, {
      method,
      headers,
      body: body ? JSON.stringify(body) : undefined,
      cache: "no-store",
    });
    if (!res.ok) {
      let message = res.statusText;
      try {
        message = (await res.json()).message ?? message;
      } catch {
        /* not JSON */
      }
      const err = new Error(explain(res.status, message, Boolean(this.token)));
      err.status = res.status;
      throw err;
    }
    return res.json();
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
        await this.request("GET", `/repos/${owner}/${repo}/commits/${encodeURIComponent(ref)}`);
        return { owner, repo, ref, path: rest.slice(n).join("/") };
      } catch (err) {
        if (err.status !== 404 && err.status !== 422) throw err;
      }
    }
    return { owner, repo, ref: rest[0], path: rest.slice(1).join("/") };
  }

  /// Reads a file: `{text, sha}`, `sha` being the blob it was read at,
  /// which `write` needs to commit over it.
  async read({ owner, repo, ref, path }) {
    const query = ref ? `?ref=${encodeURIComponent(ref)}` : "";
    const info = await this.request("GET", `/repos/${owner}/${repo}/contents/${encodePath(path)}${query}`);
    if (Array.isArray(info) || info.type !== "file") throw new Error(`${path} is not a file.`);
    let base64 = info.content;
    if (!base64 || info.encoding !== "base64") {
      // Files over 1 MB come without their content; fetch the blob.
      base64 = (await this.request("GET", `/repos/${owner}/${repo}/git/blobs/${info.sha}`)).content;
    }
    return { text: decodeBase64(base64), sha: info.sha };
  }

  /// Commits `text` as the file's new contents over blob `sha`. Returns
  /// the new blob's sha. Fails with status 409 when the file changed on
  /// GitHub since it was read.
  async write({ owner, repo, ref, path }, text, sha, message) {
    const body = { message, content: encodeBase64(text) };
    if (sha) body.sha = sha;
    if (ref) body.branch = ref;
    const res = await this.request("PUT", `/repos/${owner}/${repo}/contents/${encodePath(path)}`, body);
    return { sha: res.content.sha, commit: res.commit };
  }

  /// The paths of every `.canvas` file on `ref`.
  async listCanvases(owner, repo, ref) {
    ref ||= await this.defaultBranch(owner, repo);
    const tree = await this.request("GET", `/repos/${owner}/${repo}/git/trees/${encodeURIComponent(ref)}?recursive=1`);
    return {
      ref,
      paths: tree.tree.filter((t) => t.type === "blob" && t.path.endsWith(".canvas")).map((t) => t.path),
    };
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
  if (status === 403) return `GitHub refused (${message}). Saving needs a token with Contents: read and write.`;
  if (status === 409) return "The file changed on GitHub since it was opened.";
  return `GitHub: ${status} ${message}`;
}

const encodePath = (path) => path.split("/").map(encodeURIComponent).join("/");

function decodeBase64(base64) {
  const bin = atob(base64.replace(/\s/g, ""));
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

function encodeBase64(text) {
  const bytes = new TextEncoder().encode(text);
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}
