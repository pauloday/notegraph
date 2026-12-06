# notegraph — Design Document

A notepad.exe clone for Linux with higher-level organization and rendering
features, built for the absolute minimum RAM and disk usage.

The source of truth for product intent is `docs/PROMPT.md` (the original
prompt, verbatim). This document summarizes the design derived from it.

## Design goals

1. **Minimal resource usage above all.** Target well under 10 MB RAM at
   runtime; under 3 MB is the stretch goal. Disk footprint should be a
   single small binary. No GPU rendering, no web engine.
2. **Notepad-like entry experience.** Launch straight into a blinking cursor
   with nothing else on screen. Complexity appears progressively as the user
   creates content, never up front.
3. **Text-first.** The GUI is fundamentally a text editor; the TUI and GUI
   share the same core and the same data.
4. **Portable architecture.** Core logic is frontend-agnostic so a TUI and
   multiple GUI frontends are cheap to add.

## Architecture

```
┌─────────────┐     ┌──────────────────────┐     ┌─────────┐
│ GUI frontend│     │                      │     │  TUI    │
│(winit+soft- │────▶│   core (notegraph)   │◀────│frontend │
│  buffer)    │     │  document model      │     │(ratatui)│
└─────────────┘     │  markdown rendering  │     └─────────┘
                    │  layout/index logic  │
                    │  JSON Canvas I/O     │
                    └──────────────────────┘
```

- **Core library** (`crates/notegraph-core`): pure document model, paragraph/page
  graph, subject links, JSON Canvas serialization, markdown parsing, text
  wrapping/layout math. No UI types, no windowing, no GPU. Fully unit-tested.
- **GUI frontend** (`crates/notegraph-gui`, binary `notegraph`): no widget
  toolkit. winit provides the window and input, softbuffer presents a
  CPU-drawn `0RGB` framebuffer over `wl_shm`, ab_glyph rasterizes glyphs from
  the fontconfig `monospace` font, and smithay-clipboard reads the Wayland
  clipboard. Modules: `canvas` (rect fill, glyph-mask blending), `text`
  (font loading, glyph cache, measurement), `keymap` (winit keys →
  `EditCommand`), `editor` (state, blink timer, painting; no winit types),
  `main` (event loop). Everything is painted by hand, so wrapping, paragraph
  blocks and markdown preview need no toolkit support.
- **Frontends**: thin shells that render core state and forward input.
  Initial target is a Linux GUI (KDE); a TUI (ratatui) and additional GUI
  frontends should be trivial to add because they only consume the core API.

## Data model

- Storage format is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with
  extensions: text nodes carry `title`, `text`, `subjects` (array of
  strings), and paragraph-level links from specific paragraphs to other
  node ids.
- A **page** is a text node. Its first paragraph is the **title** (shown in
  the editor with an uneditable `# ` prefix).
- A **paragraph** is a block of text separated by Enter. Each paragraph can
  link directionally to another page (paragraph → page, never
  paragraph → paragraph).
- A **subject** is a tag-like string on a page. If another page's title
  matches that string, the two pages become linked.
- Node `x`/`y` coordinates are computed by an automatic layout algorithm so
  the file renders sensibly in other JSON Canvas viewers. There is no
  drag-and-drop editor (a node viewer may come later).

## UI behavior (GUI)

- 1 page: single blank editor, like notepad.
- 2 pages: two editor panels.
- 3+ pages: two editor panels + an index column listing remaining pages in
  opened order.
- Left editor = most recently created/opened page; right = second most
  recent. Focus switching does not swap panels; only creating/opening a page
  shifts them. A page pushed out of focus goes to the top of the index.
- Typing wraps at ~90 columns regardless of window width; a border appears
  around the paragraph block once wrapping is active.
- Enter finalizes the current paragraph: it is de-emphasized (faded
  background) and becomes clickable. Clicking it shifts the current panel
  right and opens a new linked page editor on the left.
- Markdown live preview in the editor. Images and math (fractions,
  exponents) are out of scope for v1 but the architecture must allow them.

## Technology

**This branch: Rust + winit + softbuffer (hand-rolled)** — option 3 in
`docs/TECH_OPTIONS.md`, built as an alternative to the FLTK frontend (option
1) for comparison. `docs/TECH_OPTIONS.md` which lists the evaluated options (Rust/Go stacks,
GUI toolkits, software vs GPU rendering) and the rationale. Low RAM is the
deciding factor; GPU-based toolkits are ruled out.

## Display server: Wayland only (for now)

notegraph is a **Wayland-first** project. The GUI is built against Wayland
only; **X11 is intentionally ignored for now** — it is not built, tested or
supported. Do not spend effort on X11-specific behavior or fixes until this
section says otherwise.

- winit and softbuffer are built with only their `wayland` and
  `wayland-dlopen` features. libwayland, libxkbcommon and libfontconfig are
  loaded at runtime, so building needs no system `-dev` packages.
- No client-side decoration crate is enabled: KDE draws server-side
  decorations. Compositors that require client-side decorations (GNOME) get
  winit's minimal fallback frame.
- GUI tests run under a headless Wayland compositor (e.g. sway with
  `WLR_BACKENDS=headless`), not Xvfb.

## Out of scope for v1

- Node graph viewer / drag-and-drop canvas editor.
- Images and math rendering (must remain possible architecturally).
- TUI (architecture must make it trivial; implementation comes after GUI).
