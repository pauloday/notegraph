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
  graph, labelled links, JSON Canvas serialization, markdown parsing, text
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
- **Core modules**: `buffer` (text + stable per-line paragraph keys +
  cursor), `page` (title + paragraphs, wrapped cursor movement), `document`
  (pages and undirected, labelled paragraph links), `workspace`
  (most-recently-opened and most-recently-edited orders), `wrap` (word wrap
  in columns), `jsoncanvas` (file format and node layout).
- **Frontends**: thin shells that render core state and forward input.
  Initial target is a Linux GUI (KDE); a TUI (ratatui) and additional GUI
  frontends should be trivial to add because they only consume the core API.

## Data model

- Storage format is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with
  these extensions (see `crates/notegraph-core/src/jsoncanvas.rs`):
  - text node `title`: the page title; `text` holds the paragraphs, one
    per line;
  - every edge between two pages is a link. Edge `fromParagraph` and
    `toParagraph` give the zero-based paragraph (below the title) at each
    end; a missing one means the whole page. The standard `label` field
    holds the link's label. Edges also carry `fromSide: right`,
    `toSide: left` so other viewers draw them sensibly, and have ids
    `{from}-p{line}-{to}-p{line}` (line 0 is the title);
  - top-level `notegraph.open` and `notegraph.edited`: page ids in
    most-recently-opened and most-recently-edited order.
  Other nodes, edges and fields from other apps are preserved on save. Text
  nodes without `title` load as untitled pages.
- A **page** is a text node. Its first paragraph is the **title** (shown in
  the editor with an uneditable `# ` prefix).
- A **paragraph** is a block of text separated by Enter. A **link**
  joins two paragraphs of different pages and has no direction; a link to
  a page's title is a link to the whole page. A paragraph can have any
  number of links, but at most one to each other page: linking it to a
  second paragraph of a page links that page's title (the whole page)
  instead, replacing the paragraph link and keeping its label. A link to
  the title covers every paragraph, so linking one of them again keeps
  it. A page never links to itself (an edge from a node to itself in the
  file is kept as is but is not a link). A link can carry a short text
  **label**.
- A page that is only a title works like a tag (what earlier versions
  called a subject): it is listed first among a paragraph's links.
- Node `x`/`y` coordinates are computed on every save: pages form a
  left-to-right tree along links (linked pages one column to the
  right, starting level with their source), unlinked pages start new trees
  below. There is no
  drag-and-drop editor (a node viewer may come later).

## UI behavior (GUI)

- **Layout**, left to right: the **main panel** (the primary page), the
  **gutter** and the **right panel** (the current paragraph's links). With
  a single page only the main panel and the gutter are shown, like
  notepad. Each panel has a blocky scrollbar on its right edge in the
  `control` color, shown only when there is something to scroll to. The
  main panel scrolls until its text is gone.
- The editor behaves like a regular text editor: clicking places the
  cursor, dragging or Shift+click selects, a double-click selects a word,
  Shift+arrows extend the selection, Ctrl+arrows move by word and
  Ctrl+Home/End go to the start or end of the page. Typing, Backspace,
  Delete, Enter and paste replace the selection. Ctrl+A selects all,
  Ctrl+C/X/V copy, cut and paste through the Wayland clipboard.
- **The gutter** beside the main panel: hovering it highlights the
  paragraph at that height across the main panel and shows an accent `+`
  in the gutter beside it. Clicking adds a link from that paragraph (see
  *Add link* below). Esc on a page that is still empty closes and deletes
  it, links and all.
- **Text links, not buttons or icons.** Every clickable command drawn in
  the window (dialog choices, the settings header, font and style values
  in settings) is a text link: accent color, italic by default,
  underlined while hovered. Destructive ones use the important color.
  There are no image icons: text needs no extra assets, scales with the
  font and says what it does. Menus and pickers are lists of plain
  entries.
- **Right panel.** One section per page linked to the main page's current
  paragraph or to the page as a whole (a whole-page link shows for every
  paragraph). Order: title-only pages linked to the paragraph, then those
  linked to the page, then other pages linked to the paragraph, then to
  the page. Two links that would show the same paragraph share one
  section, the first in that order. Sections split the height evenly, but are never shorter than
  their linked paragraph: the panel scrolls instead. A section shows the
  linked page's title, then its linked paragraph centred, with as much of
  the surrounding page in dim text as fits.
- **Labels.** Each section has a label box in the gutter, level with its
  linked paragraph, with an even `control` border. An accent bar runs
  down the gutter's edge beside the linked paragraph and turns under the
  box at a right angle, tying the label to its section. When the section
  shows a whole note (a link to its title), the bar runs the full height
  of the section and the box sits in its middle. It starts 4 characters wide and one line tall, grows to
  30 characters, then wraps; the gutter is as wide as the widest label.
  Clicking the box edits the label (Enter or Esc stops). While a section
  is expanded only its label is shown. Longer labels
  are allowed, just not designed for: they belong in a paragraph.
- Clicking a section **expands** it into an editor for that page with the
  cursor at the end of its linked paragraph; the other sections shrink to
  a header line. While expanded, the main panel steps back: it turns the
  surface color, under a dim italic
  hint, "Editing linked note, Esc to exit". Main paragraphs linked to the section's
  current paragraph are tinted red: clicking one removes that link (after
  confirmation if it has a label); while the main title is linked the
  whole note is red and a click anywhere in it removes that link. Clicking
  any other main paragraph links it. Removing every link leaves the note open (without a label) until Esc
  or opening another page collapses the section.
- **The title stands for the whole note.** Wherever a title is hovered,
  highlighted or marked for unlinking (the main panel, the gutter, pick
  mode), the whole note is marked.
- **Index…** (in the right-click menu) lists every other page, most
  recently edited first, in a picker; choosing one opens it.
- **Add link** (the gutter `+`) keeps the paragraph highlighted, then asks
  for a page in a picker (most recently edited first). The field has no
  prompt; while empty it shows a dim italic hint, "Enter: new note, titled
  as typed · Tab completes". Enter on text matching no page (or on an
  empty field) creates a new page with that title, linked as a whole to
  the paragraph, and opens it. Otherwise the chosen page appears in the right panel in pick mode: clicking one of its
  paragraphs links it (its title links the whole page) and shows the new
  section, scrolled into view; any other click cancels and restores the
  right panel.
- **Empty notes are not kept.** A page with no text is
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
  selection), Paste, Delete "title"…, Index…, Open…, Settings.
  The page and paragraph are the ones under the pointer (main panel or a
  section), else the primary page. The menu is drawn inside the window
  rather than as a native Qt/GTK menu: a native menu needs
  a toolkit, and winit has no Wayland popup surfaces. Esc or a click outside
  closes it.
- **Delete "title"…** asks for confirmation in a centred dialog (the links
  Cancel, and Delete in the important color; Enter confirms, Esc
  cancels). The page and
  every link to it are removed; the next most recently opened page takes
  its place in the editor.
- **Pickers.** Add link, Index… and the font settings share one control: a
  search field at the top of the window over a scrollable list. Typing
  filters the list fuzzily (characters in order, word starts and runs rank
  first), Up/Down move the selection, Tab fills in the top (or selected)
  suggestion, Enter chooses, a click on an entry chooses it, the wheel
  scrolls, Esc or a click outside cancels.
- **Open…** shows the desktop's file dialog (`kdialog`, else `zenity`) and
  switches to the chosen `.canvas` file after saving the current one. With
  neither installed, a status message says so.
- **Settings** belong to the notes file: they are saved in it as the
  top-level `settings` object (`{"font_size": 18, "accent": "#aa3377"}`),
  holding only the settings that differ from their defaults. A file need
  not have any; each missing setting takes its default, and opening
  another file switches to its settings.
- **The settings view** is a full-window editor built on the same text
  editor as pages (layout, drawing, clicks, drag selection). Its text is
  fixed by the app: comments, then one `name: value` line per setting,
  filled in from the file or with the default. Every keypress stores the
  values in the file (saved with the notes, by autosave) and applies them;
  Esc closes it. The header holds three links: Reset to defaults (asks for
  confirmation first), Close without saving (puts back the settings as
  they were when opened) and Close (esc).
  - Invalid or out-of-range values are ignored, keeping the last valid
    one, so half-typed values never break the view.
  - Only values can be edited: comments and `name: ` are drawn dim, and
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
    `underline`, or `plain` (default `italic`). The style is drawn as a
    link that opens a small dialog of toggles with a sample link. A family
    without an italic face gets slanted glyphs instead.
  - `dim_others` (`true` or `false`, default `true`): dim the main note's
    paragraphs other than the cursor's. A true/false setting is not typed:
    its value is drawn as a link and a click anywhere on its line switches
    it.
  - Nine colors (`#rrggbb` or `#rgb`), each with a swatch at the start of
    its line that shows it as you type (crossed out while invalid):
    `background`, `surface` (gutters, headers), `text`, `dim`
    (secondary text, comments, setting names, hints), `control` (borders,
    scrollbars, label boxes; a slightly darker, lavender-tinted grey that
    replaced `line`, keeping a customised value),
    `accent` (links, the expanded section), `highlight` (hover),
    `selection` and `important` (destructive actions). Colors are reused
    across roles where contrast allows; `dim` replaced the former `faint`.
  - The former `settings.toml` in `$XDG_CONFIG_HOME/notegraph` is no
    longer read.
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
