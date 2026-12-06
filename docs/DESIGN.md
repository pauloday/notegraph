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
  the fontconfig `monospace` font (bold for titles), and smithay-clipboard
  reads the Wayland clipboard. Modules: `canvas` (rects, clipping,
  glyph-mask blending), `text` (font loading, glyph cache), `view` (column
  layout, painting and hit testing; no winit types), `keymap` (winit keys →
  commands), `blink`, `storage` (file location, atomic saves) and `app`
  (event loop).
- **Core modules**: `buffer` (text + per-line links + cursor), `page`
  (title + paragraphs, wrapped cursor movement), `document` (pages, links,
  subjects), `workspace` (most-recently-opened order: primary page and index), `wrap` (word wrap in
  columns), `jsoncanvas` (file format and node layout).
- **Frontends**: thin shells that render core state and forward input.
  Initial target is a Linux GUI (KDE); a TUI (ratatui) and additional GUI
  frontends should be trivial to add because they only consume the core API.

## Data model

- Storage format is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with
  these extensions (see `crates/notegraph-core/src/jsoncanvas.rs`):
  - text node `title`: the page title; `text` holds the paragraphs, one
    per line;
  - text node `subjects`: array of subject strings;
  - edge `fromParagraph`: zero-based paragraph index of `fromNode` that
    links to `toNode` (edges also carry `fromSide: right`, `toSide: left`
    so other viewers draw them sensibly). A paragraph's edges have ids
    `{page}-p{index}`, then `{page}-p{index}-1`, `-2`, ...;
  - top-level `notegraph.open`: page ids in most-recently-opened order.
  Other nodes, edges and fields from other apps are preserved on save. Text
  nodes without `title` load as untitled pages.
- A **page** is a text node. Its first paragraph is the **title** (shown in
  the editor with an uneditable `# ` prefix).
- A **paragraph** is a block of text separated by Enter. Each paragraph can
  link directionally to any number of pages (paragraph → page, never
  paragraph → paragraph).
- A **subject** is a tag-like string on a page. If another page's title
  matches that string, the two pages become linked.
- Node `x`/`y` coordinates are computed on every save: pages form a
  left-to-right tree along paragraph links (linked pages one column to the
  right, starting level with their source), unlinked pages start new trees
  below. There is no
  drag-and-drop editor (a node viewer may come later).

## UI behavior (GUI)

- **Layout**, left to right: the **editor** (the primary page), a **link
  gutter**, the **backlinks** panel and the **index**. With a single page
  only the editor and its gutter are shown, like notepad. The editor and
  backlinks share the width evenly; the index is a fixed-width column.
- The editor behaves like a regular text editor: clicking places the
  cursor, dragging or Shift+click selects, a double-click selects a word,
  Shift+arrows extend the selection, Ctrl+arrows move by word and
  Ctrl+Home/End go to the start or end of the page. Typing, Backspace,
  Delete, Enter and paste replace the selection. Ctrl+A selects all,
  Ctrl+C/X/V copy, cut and paste through the Wayland clipboard.
- **Link gutter.** Beside each non-empty paragraph sits a text link,
  "link". Clicking it always creates a new page linked from that paragraph
  and opens it in the editor, so a paragraph can link to many pages; the
  linked pages are reached through their backlinks and the index. A dim
  dotted line separates paragraphs and runs on into the gutter, so it is
  clear which paragraph each "link" belongs to.
- **Text links, not buttons or icons.** Every clickable command drawn in
  the window (gutter links, dialog choices, the settings header, font
  names in settings) is a text link: accent color, italic by default,
  underlined while hovered. Destructive ones use the important color.
  There are no image icons: text needs no extra assets, scales with the
  font and says what it does. Menus and pickers are lists of plain
  entries.
- **Backlinks.** The middle panel lists every paragraph (in any page) that
  links to the primary page, one section each, splitting the height evenly
  (with a minimum height, scrolling beyond it). A section shows the source
  page's title, then the linking paragraph centred, marked with an accent
  bar, with as much of the surrounding page in dim text as fits.
- Clicking a section **expands** it into an editor for that page, with the
  cursor at the end of the linking paragraph; the other sections shrink to
  a header line (title · paragraph). While a section is expanded a second
  link gutter appears between the backlinks and the index with links for
  that page's paragraphs. Clicking the primary editor, pressing Esc or
  opening another page collapses it.
- **Index.** Every other page, most recently opened first. Clicking one
  opens it in the editor; the page it replaces goes to the top of the
  index.
- **Empty notes are not kept.** A page with no text and no subjects is
  deleted (with any link to it) when another page replaces it in the
  editor, and is never written to the file.
- Typing wraps at ~90 columns regardless of window width, or narrower when
  a column is too small for that.
- The `# ` title prefix appears once the page has any text, so a brand new
  notepad shows nothing but the cursor.
- Up/Down move by wrapped row and keep the screen column.
- Notes autosave one second after the last change, on Ctrl+S and on exit,
  to `notegraph [FILE]` or by default
  `$XDG_DATA_HOME/notegraph/notes.canvas`. Saves are atomic (temp file +
  rename). A file that exists but fails to parse is never overwritten: the
  app refuses to start.
- **Right-click menu** holds every command for now: Cut, Copy (the
  selection), Paste, Add subject…, Delete "title"…, Open…, Settings, and a
  "Subjects" list of the page's subjects. The page is the one under the
  pointer (editor, backlink section or index entry), else the primary page.
  Clicking a subject opens that subject's page (a page titled with the
  subject), creating it if none exists. The menu is drawn inside the window
  rather than as a native Qt/GTK menu: a native menu needs
  a toolkit, and winit has no Wayland popup surfaces. Esc or a click outside
  closes it.
- **Delete "title"…** asks for confirmation in a centred dialog (the links
  Cancel, and Delete in the important color; Enter confirms, Esc
  cancels). The page and
  every link to it are removed; the next most recently opened page takes
  its place in the editor.
- **Pickers.** Add subject… and the font settings share one control: a
  search field at the top of the window over a scrollable list. Typing
  filters the list fuzzily (characters in order, word starts and runs rank
  first), Up/Down move the selection, Tab fills in the top (or selected)
  suggestion, Enter chooses, a click on an entry chooses it, the wheel
  scrolls, Esc or a click outside cancels.
- **Add subject…** lists every subject used on other pages that the focused
  page does not have yet. Enter adds the typed text, so new subjects need
  no extra step; picking a suggestion (arrows or Tab) reuses its spelling.
- **Open…** shows the desktop's file dialog (`kdialog`, else `zenity`) and
  switches to the chosen `.canvas` file after saving the current one. With
  neither installed, a status message says so.
- **Settings** opens `$XDG_CONFIG_HOME/notegraph/settings.toml` in a
  full-window editor built on the same text editor as pages (layout,
  drawing, clicks, drag selection). The file is created with every setting
  at its default; settings added in later versions are appended when it is
  opened, and settings no longer used are dropped. Every keypress saves the
  file and applies it; Esc closes it. The header holds three links: Reset
  to defaults (asks for confirmation first), Close without saving (puts
  back the file as it was when opened) and Close.
  - A line starting with `$` followed by a name is a setting:
    `$name = value`, the value running to the end of the line. Every other
    line is a comment; no `#` is needed. Only the first line for a name
    counts. Invalid or out-of-range values are ignored, keeping the last
    valid one, so half-typed values never break the view.
  - Only values can be edited: comments and `$name = ` are drawn dim, and
    clicks, drags and selections stay inside one value. Enter, Up and Down
    move between values; Home/End go to the ends of the value.
  - `font_size`: the em size in pixels before display scaling (6–96,
    default 16), the same unit as font sizes in KDE, FreeType and CSS.
  - `font`: a font family. Empty means the system's monospace font: KDE's
    "Fixed width" font (`fixed=` in `kdeglobals`), else fontconfig's
    `monospace`. The value is drawn as a link (the family name, or "System
    default (family)"); clicking it opens a picker of the installed
    monospace families with the current one filled in and selected, so
    typing replaces it. A name that is not installed keeps the current
    font.
  - `link_font` (empty: the text font, picked the same way), `link_size`
    (empty: the text size) and `link_style`: any of `bold`, `italic` and
    `underline`, or `plain` (default `italic`). A family without an italic
    face gets slanted glyphs instead.
  - Nine colors (`#rrggbb` or `#rgb`), each with a swatch between `=` and
    the value that shows it as you type (crossed out while invalid):
    `background`, `surface` (gutters, headers, index), `text`, `dim`
    (secondary text, comments, setting names, hints), `line` (borders),
    `accent` (links, the expanded section), `highlight` (hover),
    `selection` and `important` (destructive actions). Colors are reused
    across roles where contrast allows; `dim` replaced the former `faint`.
  - A file from before `$` settings (`name = value` lines) is read as such
    at startup and rewritten in the new format when Settings is opened.
- Markdown live preview in the editor. Images and math (fractions,
  exponents) are out of scope for v1 but the architecture must allow them.

## Text rendering

Text is drawn by the app (ab_glyph rasterizes outlines; no FreeType), so it
follows the desktop's font settings itself:

- **Physical pixels.** winit uses the Wayland fractional-scale protocol
  with a viewport, and the app draws its buffer at the window's physical
  size, so nothing is resampled by the compositor at 125%, 150%, ... Font
  sizes and spacing are multiplied by the scale and rounded to whole
  pixels.
- **Pixel grid.** Every character cell is a whole number of pixels wide
  and every baseline sits on a pixel row, so all glyphs are drawn at the
  same subpixel phase and look identical wherever they appear.
- **Hinting.** When fontconfig's `hintstyle` is slight or stronger (KDE's
  default), glyphs are stretched vertically by up to 12% so the x-height
  lands on a whole pixel, which keeps the tops of lowercase letters sharp.
- **Subpixel rendering.** When fontconfig's `rgba` is `rgb` or `bgr`,
  glyphs are rasterized at triple horizontal resolution and filtered with
  FreeType's LCD filter (`lcdfilter`: default, light or none), and each
  color channel is blended separately. Vertical layouts fall back to
  grayscale.

## Technology

**Chosen stack: Rust + winit + softbuffer (hand-rolled rendering)** —
option 3 in `docs/TECH_OPTIONS.md`, which lists the evaluated options and
the measurements behind the choice. Low RAM is the deciding factor;
GPU-based toolkits are ruled out.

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
