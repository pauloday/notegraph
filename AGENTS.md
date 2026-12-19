# AGENTS.md — notegraph

notegraph is a note-taking app for Wayland, written in Rust, whose
defining constraint is minimal RAM and disk use. Notes are paragraphs
linked into a graph and stored as JSON Canvas. This file is for agents
(and people) changing the code. If you were given a *notes file* to
work in rather than this code, read `docs/AGENT_NOTES.md` instead.

## Read first

Before doing any work in this repository, read these files in this order:

1. `docs/PROMPT.md` — the original project prompt, verbatim. It is the
   source of product intent. Later decisions recorded in `docs/DESIGN.md`
   refine it where they differ: for example, links are undirected and
   there are no separate "subjects" (title-only notes play that part).
2. `docs/DESIGN.md` — the living design document: goals, architecture,
   data model, UI behavior. It is long; read *Design goals*,
   *Architecture* and *Data model* in full, then search *UI behavior*
   for the feature you are touching.
3. `docs/TECH_OPTIONS.md` — the evaluated technology options and the
   chosen stack.

`docs/PERFORMANCE.md` explains where memory goes and how it is measured:
read it before any change that could add memory. `README.md` is the
user-facing description. `docs/AGENT_NOTES.md` tells an LLM how to read
a notes file and reply with a script of `notegraph` CLI commands, with a
worked example.

If any of these files conflict with a task you are given, the task wins,
but update the docs in the same change.

## How to work

- **Branches**: never commit directly to `main`. Create a short-lived
  branch per change (e.g. `vibe/<slug>` or `feat/<slug>`) and open a
  pull request against `main`.
- **Issues and PRs**: document every change via a pull request. If the
  change implements or fixes a tracked issue, reference it in the PR body
  (e.g. `Closes #12`). Create an issue first for any non-trivial piece of
  work so intent and discussion live in one place.
- **Tests**: every change that adds or alters behavior must include
  tests. Run the full checks (below) before opening or updating a PR, and
  include the commands run in the PR description.
- **Code style**: write idiomatic, readable code in the language of the
  surrounding code. Prefer clarity over cleverness, small focused
  functions over long ones, and descriptive names. Keep the core library
  free of any UI dependencies.
- **Commits**: small, focused commits with clear messages. Do not mix
  unrelated changes.
- **Memory budget**: this project's defining constraint is minimal RAM
  and disk usage. Do not add dependencies that pull in GPU stacks, web
  engines, or heavyweight frameworks. The one exception is the opt-in
  `gpu_rendering` setting (off by default; see "GPU rendering" in
  `docs/DESIGN.md`), whose GL libraries must stay loaded at runtime only
  when it is on. If a dependency is needed, justify its footprint in the
  PR description.

## Checks

Run these from the repository root before every commit. There is no CI,
so nothing else will run them.

```bash
cargo fmt --all
cargo clippy --all-targets -q -- -D warnings
cargo clippy --all-targets -q --features profiling -- -D warnings
cargo test -q
cargo test -q --features profiling
RUSTDOCFLAGS=-Dwarnings cargo doc -q --no-deps
```

For a change under `web/`, also run `node --test web/test/*.test.js`.
The GUI crate also builds for the browser: after a GUI change, check
`cargo clippy --target wasm32-unknown-unknown -p notegraph-gui -q -- -D warnings`
(it needs `rustup target add wasm32-unknown-unknown`). Read and write
files through `crate::sys::fs` rather than `std::fs`, take the time from
`web_time::Instant` and `crate::sys::now()`, and do not start threads in
code the browser runs.

Building needs only a Rust toolchain and `cc`; Wayland, xkbcommon and
fontconfig are loaded at runtime, so all tests run without a display.

## Where things are

Three crates: `crates/notegraph-core` (the document model and editing
logic; depends on `serde_json` only, and must never depend on UI crates),
`crates/notegraph-gui` (binary `notegraph`) and `crates/spanprof`
(opt-in CPU profiling, with no notegraph types). Every module starts
with a `//!` comment saying what it holds; read it first.

| To change… | Look in |
| --- | --- |
| Text editing, cursor, selection, undo | core `buffer.rs` (lines, paragraph keys, undo), `page.rs` (title + paragraphs, wrapped movement, tables, checkboxes, log note headers) |
| Notes and links between paragraphs | core `document.rs` |
| The file format | core `jsoncanvas.rs` (with `session.rs` for `notegraph.state` and `grid.rs` for cells and groups) |
| Settings, their text view and defaults | core `settings.rs` |
| Markdown, tables, word wrap | core `markdown.rs`, `table.rs`, `wrap.rs` |
| Vim keys | core `vim.rs` (editors), `map_keys.rs` (the map); GUI `app/vim_keys.rs`, `app/map_keys.rs` |
| Linked canvases (several files on one map) | core `multicanvas.rs` (file format, the grid of canvases, moving notes between files); GUI `graph/canvases.rs` (layout, borders, canvas overview) and `app/canvases.rs` (linking, dragging, saving) |
| Log and file notes | core `log.rs` and the log section of `page.rs`; GUI `logfiles.rs` (the files) and `app/log_notes.rs` |
| Which note is open, recent notes | core `workspace.rs` |
| Layout, painting and hit testing of the editors | GUI `view.rs` (no winit types; tests in `view/tests.rs`), `editor.rs` (the shared text area), `outline.rs` |
| The map (canvas view, overview) | GUI `graph.rs`; backgrounds in `backdrop.rs`, `wallpaper.rs` |
| Menus, pickers, dialogs over the editors | GUI `overlay.rs` (`MenuAction`, menu specs) |
| Keys and shortcuts | GUI `keymap.rs`: `COMMAND_KEYS` is the one table of command keys; the help page and menu hints are generated from it |
| Help text | GUI `help.rs` (`SECTIONS`, plus `COMMAND_KEYS`) |
| Input routing, autosave, the event loop | GUI `app.rs`, split by area into `app/*.rs` |
| Drawing primitives, fonts, presenting frames | GUI `canvas.rs`, `text.rs`, `fonts.rs`, `present.rs`, `gpu.rs` (opt-in) |
| CPU profiling (spans, timing box, flame graphs) | `crates/spanprof` (used in the GUI as `profile`), behind the GUI's `profiling` feature; see *Profiling CPU time* in `docs/PERFORMANCE.md` |
| Settings editor | GUI `settings_view.rs`, `app/settings_mode.rs` |
| Where files live, atomic saves | GUI `storage.rs` |
| The browser build (the app in WebAssembly) | GUI `sys.rs` (files and clock, std's on the desktop) and `web/` (the Rust side of the shim); the page and shim in `web/` (`shim/vfs.js` files, `shim/repo.js` GitHub, `shim/main.js` the page); see `web/README.md` |
| Command line editing (`note add`, `link`, `group add`, ...) | core `cli.rs`; dispatched from GUI `main.rs`; the worked example is run end to end by GUI `tests/agent_example.rs` |

Prefer putting logic in core, where it can be unit-tested without a
window, and keep the GUI to layout, drawing and input routing.

## Conventions worth knowing

- **Paragraphs are lines.** Line 0 of a page's buffer is its title, and
  every further line is a paragraph. Links keep to paragraphs through
  stable per-line keys (`ParagraphKey`), not line numbers. In the file,
  link ends count paragraphs from 0 after the title.
- **Docs and code change together.** A behavior change updates
  `docs/DESIGN.md` and, if users see it, `README.md` and the help text
  (`help.rs`, `keymap.rs`). A file format change updates the data model
  section of `DESIGN.md`, `jsoncanvas.rs`'s module docs and, where notes
  authors need it, `docs/AGENT_NOTES.md`. The worked example in
  `docs/examples/` is loaded by a test in `jsoncanvas/tests.rs`.
- **Doc comments** say what a thing is or does, in plain sentences; the
  existing ones are a good guide to tone and detail.
- **Tests** live in a `mod tests` at the bottom of each module; in
  the long modules (`view`, `graph`, `overlay`, `settings`, `page`,
  `grid`, `jsoncanvas`) it is its own file, `<module>/tests.rs`. GUI
  layout tests use `view::test_metrics()` and build a `Scene` by hand;
  look at a nearby test before writing one.
- **Locked text** (log note headers, settings names) is protected by
  checkpointing the buffer before an edit and rolling back afterwards
  (see `Page::guarded`), not by filtering keys.
- **The file format is shared.** Fields and nodes notegraph does not
  know must survive a load and save unchanged.

## Checking the UI

Unit tests cover most behavior. To see the real app, run it headless:
`scripts/headless.sh` starts a headless sway session, runs the app on a
file, runs each step you give it and saves a screenshot after each one.
It needs `sway`, `grim` and `wtype`.

```bash
cargo build --release
scripts/headless.sh /tmp/t/work.canvas /tmp/t/shots "sleep 1" "wtype -s 150 i -s 150 hello -k Escape"
```

Things that will trip you up:

- **Vim mode is on by default**, so typed letters are normal-mode
  commands. Press `i` before typing text, and `Escape` after. Arrow
  keys work in both modes (but `End` in normal mode leaves the cursor
  past the last character, so a following `a` starts the next line).
- Put several keys in **one** `wtype` call with `-s` delays between
  them; keys from separate calls in quick succession can be lost.
- Pointer clicks from `swaymsg seat - cursor …` do not reach the app in
  this setup, so check mouse behavior with unit tests.
- The app saves on close. To check what it wrote, close it as a user
  would with `swaymsg '[app_id=notegraph] kill'`, then read the file.
- A file without `notegraph.state` opens in the editor. To open on the
  map, give it a state such as
  `"notegraph": {"state": {"view": "map", "map": {"x": 0, "y": 0, "zoom": 0.3, "note": "<id>"}}}`
  (below a zoom of 0.5 the map is the overview).

To measure memory, follow *How it was measured* in `docs/PERFORMANCE.md`.
