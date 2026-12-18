// The markdown notegraph previews in paragraphs, as HTML: `**bold**`,
// `*italic*`, `` `code` ``, headings `#` to `####`, bullets, numbered
// items, checkboxes and pipe tables (one row per paragraph). The app keeps
// the syntax characters visible, dimmed; the viewer does the same.

const escape = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/// Inline markup of one line of text, as HTML.
export function inline(text) {
  let out = "";
  const re = /(`[^`]+`)|(\*\*[^*]+\*\*)|(\*[^*\s][^*]*\*)/g;
  let last = 0;
  for (const m of text.matchAll(re)) {
    out += escape(text.slice(last, m.index));
    const [tok] = m;
    if (m[1]) out += `<code><span class="syn">\`</span>${escape(tok.slice(1, -1))}<span class="syn">\`</span></code>`;
    else if (m[2]) out += `<strong><span class="syn">**</span>${escape(tok.slice(2, -2))}<span class="syn">**</span></strong>`;
    else out += `<em><span class="syn">*</span>${escape(tok.slice(1, -1))}<span class="syn">*</span></em>`;
    last = m.index + tok.length;
  }
  return out + escape(text.slice(last));
}

/// What kind of line a paragraph is: `{kind, html}` with kind one of
/// `heading1`..`heading4`, `task`, `done`, `bullet`, `number`, `row`,
/// `text` or `empty`.
export function paragraph(text) {
  if (text.trim() === "") return { kind: "empty", html: "&nbsp;" };
  let m = /^(#{1,4}) (.*)$/.exec(text);
  if (m) return { kind: `heading${m[1].length}`, html: `<span class="syn">${m[1]} </span>${inline(m[2])}` };
  m = /^(\s*)([-*+]) \[([ xX])\] (.*)$/.exec(text);
  if (m) {
    const done = m[3] !== " ";
    return {
      kind: done ? "done" : "task",
      html: `${m[1]}<input type="checkbox" class="check"${done ? " checked" : ""}> ${inline(m[4])}`,
    };
  }
  m = /^(\s*)([-*+]) (.*)$/.exec(text);
  if (m) return { kind: "bullet", html: `${escape(m[1])}<span class="bullet">•</span> ${inline(m[3])}` };
  m = /^(\s*)(\d+[.)]) (.*)$/.exec(text);
  if (m) return { kind: "number", html: `${escape(m[1])}<span class="syn">${m[2]}</span> ${inline(m[3])}` };
  if (text.trimStart().startsWith("|")) {
    const cells = text.trim().replace(/^\|/, "").replace(/\|$/, "").split("|");
    if (cells.every((c) => /^\s*:?-{2,}:?\s*$/.test(c))) return { kind: "rule", html: "" };
    return { kind: "row", html: cells.map((c) => `<span class="cell">${inline(c.trim())}</span>`).join("") };
  }
  return { kind: "text", html: inline(text) };
}
