# notegraph — Design Document

A notepad.exe clone for Linux with higher-level organization and rendering
features, built for the absolute minimum RAM and disk usage.

The source of truth for product intent is `docs/PROMPT.md` (the original
prompt, verbatim). This document summarizes the design derived from it.

## Design goals

1. **Minimal resource usage above all.** Target well under 10 MB RAM at
   runtime; under 3 MB is the stretch goal. Disk footprint should be a
   single small binary. No web engine, and no GPU rendering unless the
   user turns on the `gpu_rendering` setting (see *GPU rendering*).
   Measurements are in `docs/PERFORMANCE.md`.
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
│(winit +     │────▶│   core (notegraph)   │◀────│frontend │
│ wl_shm)     │     │  document model      │     │(planned)│
└─────────────┘     │  markdown rendering  │     └─────────┘
                    │  layout/index logic  │
                    │  JSON Canvas I/O     │
                    └──────────────────────┘
```

- **Core library** (`crates/notegraph-core`): pure document model, paragraph/page
  graph, labelled links, JSON Canvas serialization, markdown parsing, text
  wrapping/layout math. No UI types, no windowing, no GPU. Fully unit-tested.
- **GUI frontend** (`crates/notegraph-gui`, binary `notegraph`): no widget
  toolkit. winit provides the window and input, `present` shows a
  CPU-drawn `0RGB` framebuffer through `wl_shm` buffers on winit's own
  Wayland connection (see *Memory*), ab_glyph rasterizes glyphs from
  the fontconfig `monospace` font (bold for titles), and smithay-clipboard
  reads the Wayland clipboard. Modules: `canvas` (rects, clipping,
  glyph-mask blending, tiles; or a recording for the GPU), `text` (font
  loading, glyph cache), `fonts` (fontconfig lookup), `editor` (the text
  editor shared by notes and settings), `view` (column layout, painting
  and hit testing; no winit types), `outline` (the surface's outline),
  `link` (text links), `overlay` (right-click menu, pickers, dialogs),
  `help`, `settings_view`, `present` (frames to the compositor), `graph`
  (the map; `graph/canvases` the linked canvases on it), `backdrop` (the map's
  cached background tiles), `wallpaper` (its textures), `gpu` (optional
  OpenGL replay), `keymap` (winit keys → commands, and the table of
  command keys the help and menus are made from), `blink`, `dialog` (the
  desktop's file chooser and yes/no questions), `logfiles` (log and file notes' input files,
  polled), `storage` (file location, defaults, watching the open file;
  atomic saves live in core `jsoncanvas`) and
  `app` (event loop, input routing, menus, autosave; split into
  `app/*` by area: links and menus, linked canvases, log notes, map
  keys, vim keys, the settings editor and the saved view state).
- **Core modules**: `buffer` (text + stable per-line paragraph keys +
  cursor), `page` (title + paragraphs, wrapped cursor movement), `document`
  (pages and undirected, labelled paragraph links), `multicanvas` (linked
  canvas files, the grid of canvases, inter-canvas links, moving
  notes and groups between files), `workspace`
  (most-recently-opened and most-recently-edited orders), `wrap` (word wrap
  in columns, with a hanging indent), `markdown` (a paragraph's block kind
  and styled runs), `table` (pipe tables kept aligned), `jsoncanvas` (file
  format and node layout), `grid` (the grid of cells and groups,
  hand-arranged or automatic — unarranged notes get their cell from
  connected components of the link graph packed near-square, linked
  notes close; the one pure layout engine — `layout_document`/`arrange`,
  `cells`, `table_layout`/`group_rects`, `cell_at`, `notes_in_group`,
  `bounds` — that the map, a board view, the
  `layout` CLI subcommand and note-under-cursor all call, so they cannot
  disagree), `session` (the view state kept in the file), `settings` (user
  groups; the one pure layout engine — `arrange`, `cells`, `kind_cells`,
  `table_layout`/`group_rects`, `cell_at`, `notes_in_group`, `bounds` —
  that the map, a board view, a CLI and note-under-cursor all call, so
  they cannot disagree), `session` (the view state kept in the file), `settings` (user
  settings and their text view), `log` (log and file notes), `vim`
  (modal keys to editing actions, and the search patterns), `map_keys`
  (vim keys on the map), `fuzzy` (pick-list matching), `viewport`
  (scrolling math) and `id` (node ids).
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
  - the standard `color` field of nodes and edges is a note's or link's
    color, read and written;
  - a node's `notegraphBorder` (`rounded`, `square` or `chamfer`; the
    old name `fancy` reads as `chamfer`): the
    note's or group's own border theme, over the default (rounded);
    absent or unknown: unset;
  - top-level `notegraph.open` and `notegraph.edited`: page ids in
    most-recently-opened and most-recently-edited order. The saved lists
    keep at most the 10 most recent ids and are written on a single line
    each, so the volatile recency lists diff as one line.
  - top-level `canvases`: `{"id", "file"}` entries linking other canvas
    files (paths relative to this file's), shown round it on the map
    (see *Linked canvases*); `"scratch": true` marks one the scratch pad
    linked for a note's link, unlinked again once none points into it
    (see *Scratch pad*).
  - top-level `canvasLayout`: `{"canvas", "col", "row"}` entries, each
    canvas's slot in the grid of canvases (`canvas` a linked canvas's
    id, `""` for this file), bottom first, so the last is on top;
    written once canvases are arranged by hand.
  - top-level `link_edges`: links that bridge two canvases, as
    `{"id", "from": {"file", "note", "line"}, "to": {…}, "label"}`,
    `file` being the full path of the canvas file the note is in (older
    files named it by the canvas link's id in `canvas`, read the same)
    and `line` the paragraph counted from 1 after the title (0: the
    whole note). Only the file that made the link keeps it (the one its
    `from` end is in; older files kept a copy in both, read the same), in
    its own array so other programs never see it as an ordinary edge: to
    them a bridged link simply disappeared with the moved note. A file
    opened alone shows the links it keeps to canvases it links; links
    other files made to it show once those files are loaded too.
  - top-level `notegraph.grid` (`width`, `height`): written once notes
    are arranged by hand on the map. Each page node's `x` and `y` are
    then its grid cell's column and row times these (a node plus 240
    wide; the tallest node plus 120 tall, so none overlap in other
    viewers), and are read back as cells; without it positions come
    from the tree layout and are not read. The `notegraph layout FILE`
    subcommand writes this arrangement for a file whose notes have
    none, via `grid::layout_document`, and saves the file atomically
    (core `jsoncanvas::write_atomic`); `notegraph layout FILE --check`
    only reports whether the file is arranged, exiting non-zero when it
    is not, for CI. The editing subcommands (`note add`, `note append`,
    `note color`, `link`, `tag`, `log add`, `file add`, `group add`;
    core `cli`) load the file, make one change through the same document
    calls the app uses, and save it atomically. New notes take the
    nearest free cell (outside every group) to the right of `--near` or
    of the most recently open note when the file is arranged, and are
    left to the automatic layout when it is not. `link` refuses, with a
    message, what `Document::add_link` would merge (a paragraph to a
    second paragraph of the same note, a paragraph beside a title link).
    `group add` lays its notes out alone (a row or column in the order
    given, else `grid::cells` on a copy holding only them), finds the
    nearest rectangle that size with no other note in it and a cell's
    clearance from other groups, moves them there and adds the box.
  - standard `group` nodes, with a `notegraph.grid`, are groups: boxes
    round a rectangle of grid cells. Written first (so other viewers
    draw them under the notes) round their cells' nodes with a quarter
    of the gap between columns and a third of the gap between rows to
    spare (60 across, 40 down), and read back as the cells they wrap
    (rounded, so files saved when rows were 80 apart with 20 to spare
    read the same); their `color` and `label` (the name shown above
    the box) are theirs, and so is `notegraphBackground`, a background
    of their own (a name `settings_bg` takes; absent: the map's), and
    `notegraphKind`, the group's layout kind (`row`, `column` or
    `stack`; absent or unknown: freeform, so files saved before kinds
    existed still load), and `notegraphBorder`, the box's own border
    theme (absent or unknown: the default, rounded), and
    `notegraphScratch` (`true`, written only then), the box scratch notes
    go in while `scratch_group` is on (see *Scratch pad*); other
    fields (the standard image `background`, ...) are kept. Without a `notegraph.grid`, groups are
    kept as they are and not shown. A group is exactly the set of notes
    whose cells its rectangle holds: all group queries and operations go
    through `notegraph_core::grid` (`notes_in_group`, `group_at`,
    `groups_of`, `set_group_label`, `set_group_color`), and when two
    boxes overlap the last added is the topmost.
    boxes overlap the last added is the topmost.
    `groups_of`, `set_group_label`, `set_group_color`, `set_group_kind`),
    and when two boxes overlap the last added is the topmost. A group's
    kind never changes its members, only how they are placed within the
    box: `grid::kind_cells` seats a `row` group's notes across the box's
    top left-to-right by their cell columns, a `column` group's down its
    left top-to-bottom by their cell rows, a `stack` group's all at the
    box's top left cell; freeform notes stay at their own cells.
  - top-level `notegraph.state`: what the app showed when it last
    closed, so it opens the same way (`notegraph_core::session`). Only
    what differs from a fresh start is written, e.g.
    `{"view": "map", "map": {"x": 500, "y": 120, "zoom": 0.8, "note": "a"}}`:
    `view` (`map`, `checklist`, `settings` or `default_settings`; absent
    for the editor; a name a build does not know reads as the editor, so files
    from newer or older builds still open — a new view adds its name in
    one place, `session::View`), the main note's `cursor` (`[line, col]`),
    the `expanded`
    section (`page`, `main_line`, `line`), the `map` (the canvas
    point at the window's centre, the zoom, the selected `note` and each
    scrolled note's `scroll`), the settings view's `settings_cursor`,
    the map's `pins` (`[{"note": "a", "x": 0.25, "y": 0.5}]`: each
    pinned note's top left corner as a fraction of the window), and the
    editor's `focus` (`on`; absent when
    off — editor-local state, not a `view` of its own), the side
    panel's `side_tab` (`recent` or `group`; absent for `linked`) and
    its `side_pins` (the ids of the notes pinned to it, at most three).
    It is written when the app closes, restarts to switch renderers, or
    opens another file, and shown once the window has its size; notes or
    links that are gone are left out, and what is missing or malformed
    reads as a fresh start.
  - nodes of `type` `log` are log notes (below), which other viewers
    skip: `title`, `inputFile` (the path as typed) and `sessions`, an
    object keyed by each session's start time (RFC 3339 in UTC, such as
    `2026-12-08T09:30:00Z`) whose values hold the session's `text` and,
    once the user gives one, its `name`; `defaults`, the note's
    default contents (left out when empty); and `executable: true` when
    its file is made executable (left out when not). Sessions with no name and
    no text but the default contents are not written (but for the live
    one). Link ends in a log
    note count paragraphs from the first line of the shown session's
    text; its header is the whole note.
  - nodes of `type` `textfile` are file notes (below): only `title` and
    `inputFile`; the text stays in the file.
  Other nodes, edges and fields from other apps are preserved on save. Text
  nodes without `title` load as untitled pages.
- A **log note** (`notegraph_core::log`) is fed from outside, a session
  at a time. For now the only feed is a file: its **input file**, which
  notegraph creates. Whatever is written to the file is the text of the
  note's **live session**, and editing that text in notegraph writes the
  file, so editing the file in vim is editing the note. Deleting or
  moving the file ends the session; notegraph creates it again at once,
  starting a new session, keyed by the file's creation time. Each time
  notegraph creates the file it writes the note's **default contents**
  into it, so a new session starts out holding them; a program that
  overwrites the file (rather than removing it) feeds the same session
  and the defaults are not written again. The default contents are
  listed in the session picker as `default contents`, after the
  sessions, and shown and edited like one (never live; editing them
  does not touch the file). A script kept there can run as
  `sh FILE` and overwrite the file with its own output, so a notes file
  can carry the commands whose output it wants. Opening the
  notes file creates every log note's file (a new session each time);
  closing notegraph removes them, silently ignoring failures (a
  permission changed, say). A file that already exists is never taken
  over: the note shows the conflict until another path is chosen, and
  two log notes cannot share a file. A file whose folder does not exist
  is not created at once: a dialog names the missing folders (all that
  are waiting, once each) and asks to create them; on yes they are made
  (`create_dir_all`) and the notes start their sessions, on no the notes
  stay without input files and those folders are not asked about again
  until the app restarts. The question waits while another dialog or
  menu is open, and is asked again after the saved session is restored
  at start. The files are polled every half
  second (their inode, size and modification time; no watcher thread or
  library). In the editor a log note is its title, then a header, then
  the shown session's text, which is edited like any paragraphs. An
  untitled log note goes by `log: ` and its input file's name (no
  folders), drawn as a dim italic hint in the empty title and used in
  headers and the index. The header:
  - only while the input file already existed: `That file already
    exists…` in the info face and `info`;
  - one line of two links, two spaces apart: `(n) session: ` and the
    shown session's name, then `input file: ` and the path, each typed
    after its label. `n` counts the sessions, and the session label
    opens a picker of them, newest first, the live one marked, and the
    default contents last. The
    input label (a click, or Enter on it) opens the desktop's save
    dialog (`kdialog`, else `zenity`); `./` is relative to the notes
    file's folder, `~/` the home folder. A typed path is taken when
    Enter is pressed on the line or the cursor leaves it; the path is
    drawn in `important` while its file already existed;
  - the time the shown session started, in the info face and the text's
    color (`default contents: …` while they are shown), then, two spaces
    on, the `[ ] executable?` checkbox in the info face and `dim`, and
    while it is ticked a `Run` link, then each of the note's shortcuts
    (its chord, a link that records another in its place, and a
    `delete` link in `important`), then an `add shortcut` link. The
    recorder is a dialog that takes the next chord pressed (Esc or
    Cancel stops it); a chord a command key, the menu or another
    note's shortcut uses is refused in the dialog, which waits for
    another. The shortcuts are not part of the note: they are the
    notes file's `run.<chord>` settings (see *Settings*), shown on the
    header, and deleting the note removes them. Ticked, the note keeps
    `executable: true`, its input file is created with execute bits
    (added for whoever may read it; unticking removes them from the file
    there now). Run runs the file in the background from the notes
    file's folder, directly if it starts with `#!`, else with `sh`, its
    output discarded (a script writes its own file). If the live session
    no longer holds the default contents, Run first ends it and starts a
    new one from them (removing and recreating the file), so it always
    runs the script.
  A dashed rule (`border`, the border width) runs across the gap
  between a log or file note's header and its text in the editors.
  The labels and the time are locked: an edit that would change them,
  or join or split the header's lines, is rolled back before it shows.
  A log note with no session yet shows its default contents, ready to
  type into. Enter on the title goes to the text.
- A **file note** (+File) is a log note that keeps no sessions and only
  opens a file that already exists: its text is the file's text, edited
  both ways like a live session, and its header is just the
  `input file: ` link, which opens the desktop's open dialog. notegraph
  never creates or removes its file. An editor that saves by writing a
  new file and renaming it over the old one (a new inode) still counts
  as the same file. While the file is missing (never there, deleted or
  moved), or holds bytes that are not UTF-8 text (which writing the note
  back would lose), the note shows `That file does not exist: choose
  another.` and its text is locked until another path is chosen.
  An untitled file note goes by its file's name.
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
- A non-list paragraph directly above a list is the list's **parent
  paragraph**: as a link end it covers the whole list (nested and
  checkbox items included; a blank line breaks the list), while each list
  entry stays its own paragraph — a link end on an entry covers that
  entry (and its own nested items) only. See
  `notegraph_core::page::Page::paragraph_range`.
- A page that is only a title works like a tag (what earlier versions
  called a subject): it is listed first among a paragraph's links.
- **Titles are unique within a file** (ignoring case and spaces at
  either end; untitled notes aside): typing a title another note has
  leads to that note (see *Title completion*), so a tag is one note
  however many notes link to it. A file written elsewhere with two
  notes of one title still loads; nothing is merged on load.
- Node `x`/`y` coordinates are computed on every save: pages form a
  left-to-right tree along links (linked pages one column to the
  right, starting level with their source), unlinked pages start new trees
  below, until notes are arranged by hand on the map's overview grid
  (see *Moving notes*), when their grid cells place them instead.

## UI behavior (GUI)

- **Layout**, left to right: the **main panel** (the primary page), the
  **gutter** and the **right panel** (the current paragraph's links). With
  a single page only the main panel and the gutter are shown, like
  notepad. Each panel, the expanded section and the settings view has a
  blocky scrollbar, 16 pixels wide, shown only when there is something
  to scroll to. Both panels' scrollbars sit against the gutter: the main
  panel's on its right edge, the right panel's (and the expanded
  section's, in the same column) on its left edge; the settings view's
  is on its right edge. It is a `surface` thumb on a `background` track,
  never highlighted, hovered or dragged. The main panel scrolls until
  its text is gone.
- **Focus mode** (Ctrl+R or Esc toggles it off): the gutter,
  the right panel, the top bar and the
  scrollbars are hidden, and the main note's text column is centred in
  the window at a comfortable measure (70 columns, narrower in a small
  window) and scrolls with the wheel as usual. The column runs the
  window's full height on nothing but the `background` color - no
  frame or border. Hit
  testing follows the same branch, so only the column's text
  is clickable. The mode stays until Ctrl+R or Esc is pressed — editing and
  navigation do not leave it — and it is kept in `notegraph.state` as
  `focus` (`on`; older `framed`/`wallpaper` values read as `on`).
- **Borders.** The gutter, the top bar, the section headers (which run
  across the right scrollbar's column from the gutter) and the scrollbar
  thumbs are drawn as one surface shape.
  It is outlined once, `border_width` pixels thick (default 2) in
  `border`, wherever it meets the `background`, so parts that touch join
  without a seam or a doubled line: stacked headers, a header and the
  gutter, the top bar and the gutter, a thumb and the gutter (a tab). Its corners are rounded (6 pixels):
  outer corners are cut back to an arc and inner corners filled to one,
  in whole pixels of the theme's colors — or square, or chamfered (cut
  back and filled across at 45 degrees, a border's width further), as the
  primary note's border (its `notegraphBorder`) is. Scrollbar thumbs
  follow it too, their corners cut back to the track the same way. A thumb within a corner's reach
  of its track's end is drawn reaching it, and a section stack that
  nearly fills the panel starts at its top, so no sliver of background
  is left too thin to outline. Menus, pickers and dialogs are framed in
  `border` too, as thick as `border_width`; label boxes are not (see
  *Labels*). Separators in menus and dialogs are dashed `border` lines
  as thick as `border_width`. Every dashed line in the app shares one pattern: 10-pixel
  dashes and gaps, aligned to the window so lines that meet line up.
- The editor behaves like a regular text editor: clicking places the
  cursor, dragging or Shift+click selects, a double-click selects a word,
  Shift+arrows extend the selection, Ctrl+arrows move by word and
  Ctrl+Home/End go to the start or end of the page. Typing, Backspace,
  Delete, Enter and paste replace the selection. Ctrl+A selects all,
  Ctrl+C/X/V copy, cut and paste through the Wayland clipboard.
- Mouse gestures: a double-click on a note in the right panel opens it
  in the main panel, a linked canvas's note exactly like one of this
  file's (its file becomes the active one first); in the canvas view a
  double-click on a note — at any zoom, in a linked canvas too — opens
  the note in the editor (see below). A middle-button press on a note in the editors switches to
  the canvas view at full size, typing into that note, with the
  paragraph under the pointer centred on the pointer, and pans while the
  button is held.
- Ctrl+Z undoes and Ctrl+Shift+Z or Ctrl+Y redoes, in every editor (notes,
  link labels, settings, pickers). Each editor keeps its own history in
  the core `TextBuffer`: typing undoes a word (with its trailing spaces)
  at a time, a run of Backspace or Delete undoes at once, and any cursor
  movement starts a new step. Paragraph keys are restored with the text,
  so links follow undone and redone edits. History is capped at 200 steps
  and 512 KiB of text per editor. Linking, unlinking and deleting notes
  are not undone.
- **The gutter** between the panels is one column wide (room for its
  `+`), three while a section is expanded (a half for each side), plus a
  strip at each side for the outline, kept clear of the marks and buttons by a
  small gap. Around each editor the outline takes that note's color:
  the main note's on the left of the gutter (its side, and the top bar's
  edge above it), each section's all round its body on the right (beside
  it, and its header's edge above and the next header's below, corners
  included), and `border` for a note without one and everywhere else. Linked
  paragraphs and marks do not color it (which note a section is linked
  from shows in the side panel instead; see *Right panel*).

  Hovering the gutter beside a main paragraph marks that paragraph in the
  gutter and shows an info `+` button there; clicking adds a link from
  that paragraph (see *Add link* below). While a link from a paragraph is
  being picked, its mark stays too. A mark fills the gutter from
  border to border (from its side's border to the middle while a section
  is expanded), and a scrollbar thumb joined to the gutter there along
  the same rows. The mark is edged in solid `selection` across the
  gutter at its top and bottom. Beyond it, dashed `selection` lines, as thick as the border, run on across
  the empty scrollbar track (not over a thumb) and the editor above and
  below a marked paragraph. Esc on a page
  that is still empty closes and deletes it, links and all.
- **Text links, not buttons or icons.** Every clickable command drawn in
  the window (dialog choices, the settings header, font and style values
  in settings) is a text link in the info face (`info_font`,
  `info_size`, `info_style`; italic by default) and info color,
  underlined while hovered. Every other italic (hints, "not linked") is
  drawn in the info face too, never a separate italic face. Destructive ones use the important color.
  There are no image icons: text needs no extra assets, scales with the
  font and says what it does. Menus and pickers are lists of plain
  entries.
- **Right panel.** A row of **tabs** runs across its top (and its
  scrollbar column), in the surface like a titlebar: `recent | linked`,
  then `| group` while the main note is in a group on the map with
  other notes. The chosen tab is drawn in the text color; the others
  are info links. Choosing one goes back to context mode and scrolls
  the panel to its top. The tab is kept in the session; a `group` tab
  kept for a note in no group shows the linked tab.
  - **Linked** (the default): one section per note linked to the main
    note: first those linked to the current paragraph, then those
    linked to the whole note (its title, linked from every paragraph),
    together its *current* sections; then the rest, titlebars only,
    paragraph by paragraph. Within a paragraph, title-only pages come
    first, then the rest; a link to another canvas file comes after the
    paragraph's own; two links there that would show the same paragraph
    share one section.
  - **Recent**: the other notes most recently edited, then opened
    (`Workspace::recent`), up to ten, each from the top of the note.
  - **Group**: the other notes in the main note's group (the topmost,
    if it is in several), in page order, each from the top.

  A tab shows at most three sections in full: the first three it lists
  (in the linked tab, of the current ones); the rest are titlebars. A
  recent or group note has no link, so its titlebar has no label box;
  clicking it expands it with the top bar saying "not linked", and a
  click in the gutter links it, as for a removed link.

  **Pinned notes** come first, above the tab's sections, in full,
  whichever tab is chosen; a tab does not list a pinned note again. A
  pinned note linked to the main note shows on its link (one to the
  current paragraph first), else from its top. Up to three notes can be
  pinned at a time: pinning a fourth says so on the status line and
  changes nothing. Pins are kept in the session, and a deleted note
  loses its pin.

  The panel has two modes:
  - **Context** (the default): the pinned sections and those the tab
    shows in full share the panel evenly, each centred on its linked
    paragraph with as much of its note around it as fits, the others'
    titlebars between them in the list's order. Each of the tab's full
    sections has a `focus` link in its header.
  - **Focus**: clicking a section's `focus` link shows only that
    section (and the pinned ones) in full, sharing what the titlebars
    leave; every other section is a titlebar. Its link reads `context`,
    and clicking it goes back to context mode; the tab's other full
    sections keep their `focus` link, which focuses them instead. A
    focused section the tab would no longer show in full (the cursor
    moved) leaves the panel in context mode until it would again.

  A section is never shorter than its linked paragraph: the panel
  scrolls instead. The sections run from the top of the panel.
  A section shows a header with the linked page's title, then its linked
  paragraph centred, with as much of the surrounding page in dim text as
  fits.
- **Titlebars.** A section's header (its titlebar) gives its title as
  much room as it can: the title is cut only to leave a label box room
  for its `+label` hint and the links their room. A dim ` | ` separates
  the title from the label box, and the `focus` (or `context`) link from
  `pin` (`unpin` on a pinned section, which has no focus link).
- **Labels.** A section's label box follows its title and the
  separator in the header. It
  is `surface` with no frame, and its text is in the info face and size,
  in the text color. While empty and not being edited it shows a `+label`
  hint in the info face, size and color. In a header it is as wide as
  its text (at least its hint), up to 40 info columns or what the title
  leaves, then wraps and the header grows with it; in the top bar it
  starts 20 info columns wide and grows to 40. Clicking the box edits the label (Enter or Esc
  stops). Longer labels are allowed, just not designed for: they belong
  in a paragraph.
- Clicking a section **expands** it into an editor for that page with the
  cursor at the end of its linked paragraph. The main panel is left as it
  is. The expanded section loses its header; the other sections shrink to
  their headers. A bar appears across the top of the window with the
  link's label box in the middle, over the gutter, bridging the two notes.
  The right panel keeps following the link's main paragraph rather than
  the main cursor. The expanded section keeps its place in the list and
  fills what the others' headers leave; they are titlebars only, without
  their focus and pin links.
  - Nothing in the gutter is highlighted until hovered.
    The other sections' label boxes are hidden; only the expanded
    link's shows, in the top bar.
  - Hovering either side of the gutter beside a paragraph marks it in
    that side's half of the gutter (the left half for the main note, the
    right half for the section), with dashed lines across that editor and
    a `+` in the middle; clicking moves the link's end
    on that side there, keeping its label. The whole note is chosen only
    by the title's gutter. Over the linked end itself the button is `-`:
    clicking removes the link (after confirmation if it has a label). The
    note stays open, the top bar says "not linked", and a click on either
    side links it again.
  - Clicking the main panel (leaving the section), Esc or opening another
    page collapses the section.
  - **Pinning.** Each collapsed section's header ends in a `pin` link,
    which pins its note to the side panel (see *Right panel*), or
    `unpin` once it is pinned. The top bar has the same link at its
    right end for the expanded note.
  - **Opening a section's note.** Double-clicking a section opens its
    note in the main panel (there is no separate `edit` link).
- **The title stands for the whole note.** Wherever a title is hovered
  or marked in the gutter, the whole note is marked.
- **Index** (in the right-click menu) lists every other page, most
  recently edited first, in a picker; choosing one opens it. Lists of
  notes (the index, the pickers, the checklist) name an untitled note
  `Untitled: ` and the start of its first paragraph with text
  (`Document::list_label`), so untitled notes can be told apart and
  found by typing.
- **Add link** (the gutter `+`, anchored at the clicked paragraph's
  `ParagraphKey`) keeps the
  paragraph marked, then asks
  for a page in a picker (most recently edited first). The title and
  empty paragraphs refuse, with a status line; Esc closes the picker.
  Like every
  picker, the field has no colon prompt; while empty it shows a dim
  italic reminder, here "Enter: new note, titled as typed · Tab
  completes" (elsewhere e.g. "type a title to open a note", "choose a
  background"). Enter on text matching no page (or on an
  empty field) creates a new page with that title, linked as a whole to
  the paragraph, and opens it ready to type (in vim's insert mode). Otherwise the paragraph is linked to the
  whole chosen page (or keeps its link if it already has one into it),
  and that section opens expanded, as above: a click in the gutter beside
  one of its paragraphs moves the link there.
- **Title completion** (core `completion`, GUI `app/title_complete.rs`).
  While the focused editor's cursor is in its note's title and typing
  goes there (insert mode with vim keys), the titles of other notes that
  hold what is typed, in any case (`Document::titles_holding`: the same
  title, then those starting with it, then the rest; at most 8), are
  shown below the title, one row each in the info face and `dim`, over
  the text there. Nothing is chosen at first. Tab fills the first (or
  the chosen) title in; Down and Up choose one (Up from the first
  chooses none again), shown in `text`; a click on one fills it in, and
  hovering underlines it. Enter adds a newline as usual, ignoring the
  list, unless a title was chosen with the keys: then it fills that in.
  Without vim keys, Esc hides the list until the title changes.
  Enter on a title another note already has (`Document::page_titled`)
  opens that note: a title-only note (a tag, such as a new linked note
  given a tag's title) folds into it (`Document::merge_into`: its links
  move to the existing note's title, keeping labels and colors, and it is
  deleted), and the existing note takes its place in the main panel or
  as the expanded section on the moved link. A note with text keeps its
  title and Enter does nothing but say on the status line that the
  title is taken. Typing on the map has no completion.
- **Empty notes are not kept.** A page with no text is
  deleted (with any link to it) when another page replaces it in the
  editor, and is never written to the file.
- Typing wraps at ~90 columns regardless of window width, or narrower when
  a column is too small for that.
- The `# ` title prefix appears once the page has any text, so a brand new
  notepad shows nothing but the cursor.
- Up/Down move by wrapped row and keep the screen column.
- Notes autosave one second after the last change, on Ctrl+S and on exit,
  to `notegraph [FILE]` or by default the scratch pad,
  `$XDG_DATA_HOME/notegraph/scratch.canvas`. Saves are atomic (temp file +
  rename). A file that exists but fails to parse is never overwritten: the
  app refuses to start.
- **Right-click menu** holds the editor's commands: a top row
  "Map | Index", then a section of its own whose row the new-note
  commands "+Note", "+Log" and "+File" split evenly, each label centred
  in its third of the menu's width, with no key hints (+Note makes an
  empty page, opened in the main panel), Cut, Copy (the selection), Paste, then, with text selected, a
  row "Create new note | Create new linked note" (a note titled with
  the selection's words on one line, opened in the main panel ready to
  type; the second also links it as a whole to the paragraph the
  selection starts in; the selection is dropped, its text kept), Delete
  "title"…, the "Canvas:" row (New | Link), Open…,
  Help, Settings (Settings is last in
  every right-click menu). Above Delete, a row
  "none ■ ■ ■ ■ ■ ■" recolors the note under the pointer (a canvas
  preset, or none; the current one is framed or bracketed), and the same
  row for the link of the section (or label) under the pointer, or the
  expanded one. A note's color is the edge of the outline beside it:
  the main panel's side of the gutter, and each section's side beside
  its body (the expanded note's while one is), only where the edge runs
  straight: it stops a corner radius short of where the outline turns. A link's color takes the place of
  `info` in the dashes beside its linked paragraphs; the selected
  paragraph and a hovered gutter mark still dash in the selection. Colors are saved as
  JSON Canvas `color` fields on nodes and edges (`"1"` to `"6"`, or a
  `#rrggbb` color from another app, drawn as given). Hovering a swatch
  previews it: the note or link is drawn in it while the menu is open
  (`Scene::recolor`), and keeps its own unless the swatch is clicked.
  The page and paragraph are the ones under the pointer (main panel or a
  section), else the primary page. The menu is drawn inside the window
  rather than as a native Qt/GTK menu: a native menu needs
  a toolkit, and winit has no Wayland popup surfaces. Esc or a click outside
  closes it.
- **Menus from the keyboard.** Shift+F10 or the Menu key opens the menu
  for the cursor's place (in the editor, under the cursor; on the map,
  for the selected note, else the background), its first command
  chosen. In any menu Up and Down (or Ctrl+J and Ctrl+K) choose by row,
  keeping as far along it as they can; Left and Right move along a row
  (a color or size row); Tab and Shift+Tab go through every command,
  round from the last; Enter runs the chosen one. The pointer chooses
  only once it moves, so a choice made with keys stays until then; a
  chosen color or size is previewed as a hovered one is.
- **Typing in a menu finds commands.** The first key typed adds a line
  for what is typed at the top (with a text cursor), and the menu
  shows only rows with a command whose words hold every word typed,
  in any order and case, choosing the first such command. A command's
  words are its label, its row's heading ("Width:"), its key
  ("ctrl+o") and, for a color swatch, the JSON Canvas name of its
  preset (red, orange, yellow, green, cyan, purple) and "color". It
  also finds the commands a menu does not show: on the map, a note's,
  label's or group's menu finds the background's (Settings, Help,
  sizes...). Backspace edits what is typed; Esc clears it, then closes
  the menu. The menu keeps its width while it is filtered.
- **Command palette** (Ctrl+Shift+P): every command the menu for the
  cursor's place offers or finds, one a row (commands that share a row
  in the menu get one each; color and size rows stay whole), centred at
  the top of the window as wide as a picker, below a line to type into.
  It finds commands as menus do.
- **Views.** The window shows one mode at a time: the panels, the map,
  the checklist, the settings view, or an overlay on them (a menu,
  picker, dialog or the help page). The mode changes in one place — `App::enter_mode` in
  `app.rs`, where an overlay opened over the map keeps the map aside to
  close back to — and each mode's keys are one arm of the input routing
  there, so a new view plugs in one transition and one key arm. What was
  shown is kept in `notegraph.state` (above).
- **Command keys** (`keymap::COMMAND_KEYS`), wherever the editor or map
  has the keyboard: F1 help, Ctrl+Shift+P the palette, Ctrl+N a new
  note, Ctrl+P the index (on the map, the picker that centres a note),
  Ctrl+T the index switcher (below), Ctrl+E the note edited most recently
  besides the main one, in the main
  panel (from the map too; pressed again, back: vim's alternate file),
  Ctrl+G the checklist (every checkbox in every note, below), Ctrl+M the
  map (and, on it, back to the editor), Ctrl+= / Ctrl+- zoom
  the map in and out about the window's centre (one wheel notch each,
  through the same `zoom_at` path, so the overview thresholds behave
  identically; elsewhere they do nothing), Ctrl+O open a file,
  Ctrl+, settings, Ctrl+D the current paragraph as its own note, linked
  back to the source note, Ctrl+Shift+D the same but unlinked (the
  paragraph moves into the new note's title, and a linked extraction
  keeps a link on the old key, which follows the removal to the
  neighbouring line; on a heading, the whole section moves: the heading
  and every line up to the next heading of its level or a higher one,
  or the page's end, as one undo step, the heading's text titling the
  new note, trailing blank lines left out, and links to the section's
  other paragraphs moving with them), Ctrl+Shift+L a new blank note linked to the
  current paragraph, Ctrl+Shift+N a scratch note (see *Scratch pad*),
  Ctrl+Alt+G select every note in the group under the pointer
  (on the map), Ctrl+R focus mode (on, and back; Esc leaves it too).
  Menus show a command's key at the right of its row
  (in a row of several, the chosen command's); the same table makes
  the help page's key list, so neither can drift from the keys.
  - Each command can be remapped with a `keys.<action>` setting (see
    *Settings*), a chord such as `ctrl+alt+s` (canonical form
    `Ctrl+Alt+S`). Resolution (`keymap::resolve`) is: a user override
    first, else the `COMMAND_KEYS` default; the help page and the
    menus' hints are made from the resolved keys, so they always match
    what the keys do. An action with an override no longer answers to
    its default chord. When two actions resolve to the same chord, the
    first in `COMMAND_KEYS` order wins (deterministically) and the app
    says so in the status line. After all of them, a **log note
    shortcut**'s chord (a `run.<chord>` setting, see *Settings* and
    *log note* above) runs its note as the note's Run link does, if it
    is loaded and executable (else the status line says why). Scripts
    run with the user's own permissions.
- **Delete "title"…** asks for confirmation in a centred dialog (the links
  Cancel, and Delete in the important color; Enter confirms, Esc
  cancels). The page and
  every link to it are removed; the next most recently opened page takes
  its place in the editor.
- **Pickers.** Add link, Index and the font settings share one control: a
  search field at the top of the window over a scrollable list. Typing
  filters the list fuzzily (characters in order, word starts and runs rank
  first), Up/Down move the selection, Tab fills in the top (or selected)
  suggestion, Enter chooses, a click on an entry chooses it, the wheel
  scrolls, Esc or a click outside cancels.
- **List picker.** Views that list things (the index switcher, the global
  checklist) share one control, `overlay::ListPicker`: a fuzzy filter field
  over a scrollable single-column list of (label, payload) items, with the
  highlight moved by Up/Down (wrapping), Enter choosing the highlighted
  item, Esc closing, and an optional per-item action key (e.g. toggling a
  checklist entry) that acts without closing. Its item list is built when
  the picker opens and dropped when it closes — no cached global index.
- **Index switcher** (Ctrl+T): a quick tap swaps to the last note — the
  most recent note besides the current one (`workspace::last`) — without
  showing anything, alt-tab style. Hold the key's chord and press the key
  again: the list picker then opens over every other note in the index's
  order (most recently edited first, then by how recently opened, so its
  top entry is the last note; `workspace::index`), the highlight on the
  top. Each further distinct press (auto-repeat does not count) moves the
  highlight one note down, wrapping, live, as do Up/Down; releasing the
  chord's modifiers opens the highlighted note and closes the list, and
  so does Enter; Esc closes without opening, the wheel scrolls, a click on
  an entry opens it. Opening a note goes the same path as the index
  picker's (`open_page`, so the workspace's open/edited lists stay
  consistent), leaving the map if it was open.
- **Checklist** (Ctrl+T, "Checklist" in the menus): every checkbox
  paragraph in every note, in document order, in a list picker built on
  open from `Document::checkboxes`, each row labelled with its tick and
  its note's title, with the open/total counts in a header above the
  list. Space ticks or clears the highlighted checkbox, writing through
  `Page::toggle_check` to its note (the list is then rebuilt, keeping
  what was typed); Enter or a click on a row opens its note in the
  editor, the cursor on that paragraph; Esc or a click outside closes.
  Opened from the map it keeps the map aside like any overlay, and it
  is the `checklist` view in `notegraph.state`.
- **Open…** shows the desktop's file dialog (`kdialog`, else `zenity`) and
  switches to the chosen `.canvas` file after saving the current one. With
  neither installed, a status message says so.
- **Canvas: New | Link** (a row in every right-click menu, after Delete)
  links another canvas file to this one (see *Linked canvases*). New shows
  the desktop's save dialog (zenity asks before overwriting; kdialog's
  `--confirm-overwrite` is not portable), makes a fresh empty `.canvas`
  file at the chosen path (an existing file is never clobbered), links it
  and, on the map, zooms out to the canvas overview. Link shows the open
  dialog and links the chosen file (once).
- **File changed on disk.** The open notes file is stat-ed (mtime and size)
  on window focus, about once a second while running, and before autosaving.
  A change the app did not make — its own atomic saves record the mtime they
  wrote — opens a centred dialog: **Reload** (discard local edits and load the
  file), **Keep mine** (the next save overwrites the file on disk), or
  **Cancel** (decide later). A change is reported once. Until it is
  answered with Reload, Keep mine or an explicit save (the save key),
  autosave waits, so the outside change is never overwritten; a save
  that cannot wait (closing the window, opening another file) writes
  the open version beside the file as `<name>.mine.canvas` instead and
  says so. Switching the active canvas carries the unanswered change
  along, as a linked canvas's *Changed elsewhere* question. No watcher
  library: one stat call per second.
- **Settings** belong to the notes file: they are saved in it as the
  top-level `settings` object (`{"font_size": 18, "info": "#aa3377"}`),
  holding only the settings that differ from the user's defaults. A file
  need not have any; each missing setting takes the user's default, and
  opening another file switches to its settings.
- **Default settings** are the user's own, for every notes file: kept in
  `$XDG_CONFIG_HOME/notegraph/defaults.json` (`~/.config/...`), holding
  only what differs from the built-in defaults. A setting a file leaves
  out takes its default from there, else the built-in one.
- **The settings view** is a full-window editor built on the same text
  editor as pages (layout, drawing, clicks, drag selection). Its text is
  fixed by the app: comments, then `name: value` settings, filled in from
  the file or with the default. Related settings sit side by side in
  columns: the text font, size beside the info font, size and style;
  the theme colors beside the six canvas colors. The columns are not a
  table, but are aligned with the table code's column widths
  (`table::column_widths`), 8 spaces apart (room for a color's swatch),
  and realigned as you type; a font's column keeps room for its link
  (cut with `…` past 24 columns). Every keypress stores the
  values in the file (saved with the notes, by autosave) and applies them;
  Esc closes it. The header holds four links: Edit defaults (switches
  the view to the default settings, titled "Default settings"; there the
  link reads Edit file settings and switches back), Reset to defaults
  (asks for confirmation first; a file's settings go back to the user's
  defaults, the defaults to the built-in ones), Close without saving
  (puts back the settings as they were when opened) and Close (esc).
  Edits to the defaults are saved to their file as you type and apply to
  whatever the open file leaves out.
  - Invalid or out-of-range values are ignored, keeping the last valid
    one, so half-typed values never break the view.
  - Only values can be edited: comments and `name: ` are drawn dim (the
    name in bold), and
    clicks, drags and selections stay inside one value. Enter moves to
    the next value in reading order, Up and Down to the nearest value in
    the same column above or below; Home/End go to the ends of the
    value.
  - `font_size`: the em size in pixels before display scaling (6–96,
    default 16), the same unit as font sizes in KDE, FreeType and CSS.
  - `font`: a font family. Empty means the system's monospace font: KDE's
    "Fixed width" font (`fixed=` in `kdeglobals`), else fontconfig's
    `monospace`. The value is drawn as a link (the family name, or "System
    default (family)"); clicking it opens a picker of the installed
    monospace families with the current one filled in and selected, so
    typing replaces it. A name that is not installed keeps the current
    font.
  - `info_font` (empty: the text font, picked the same way), `info_size`
    (empty: the text size) and `info_style`: any of `bold`, `italic` and
    `underline`, or `plain` (default `italic`). The style is drawn as a
    link that opens a small dialog of toggles with a sample link. A family
    without an italic face gets slanted glyphs instead.
  - `dim_others` (`true` or `false`, default `true`): dim the paragraphs
    other than the cursor's in the text being typed in only (the main
    note, an expanded section, or the note typed into on the map), and
    only while the cursor blinks, that is while the window has the
    keyboard; other panels and collapsed sections are never dimmed. A true/false setting is not typed:
    its value is drawn as a link and a click anywhere on its line switches
    it.
  - `vim` (`true` or `false`, default `true`, beside `dim_others`): edit
    the main note and sections with vim keys; see **Vim keys** below.
  - `panel_help` (`true` or `false`, default `false`, beside `vim`): show
    the whole help in the right panel while it has no sections; off,
    only its hint and "F1: help".
  - `settings_bg`: the map's background (see
    **Canvas view**), a texture (`stipple`, `weave`, `bubbles`, `arcs`,
    `starfield`, `granite` or `static`, default `starfield`) or a plain
    color: a color setting's name (`background`, `text`, `color_3`, …) or
    a `#rrggbb` / `#rgb` code (`rrggbb` alone too); a texture's name
    can end in `_light` or `_dark` for one of its versions. A click on
    its value opens a list of the textures and the colors, with a
    "Light | Dark" switch, as the map's "Background…" does;
    its hint says another color can be typed by name or code, and Enter
    uses it.
  - `border_width` (1–8 pixels, default 2): thickness of the outline and
    of the dashed lines beside a gutter mark, and of menu, picker and
    dialog frames.
  - There is no border style setting: the map's notes and groups take
    theirs from their own `notegraphBorder` node field, rounded by
    default, and the editor (its panels and scrollbars) takes the
    primary note's — rounded, square or chamfered. Menus, pickers,
    dialogs, help and the settings view are always square.
    `rounded` cuts corners back to arcs, `square` keeps them sharp;
    scrollbar thumbs match. See *Canvas view* and *Editor*.
  - `note_width` and `note_height` (10–100 percent of the window,
    default 30 and 80): the map's notes at full size, their width and
    the most they are tall before they scroll. See *Map*.
  - `gpu_rendering` (`true` or `false`, default `false`): draw with the
    GPU (OpenGL ES 2.0 through EGL) instead of the CPU. Like every setting
    it is saved in the notes file (or the defaults). The renderer is
    chosen once, when the window opens, so whenever the setting in effect
    changes (switched in either settings view, reset, or by opening a file
    that sets it differently) the app saves, closes its window and starts
    again in place on the same file, showing what it showed (see
    `notegraph.state`). If the GPU cannot be used the app
    draws on the CPU and says why in the status line. See "GPU rendering".
  - `scratch_file` (a path, default empty): the scratch pad's canvas
    file (see *Scratch pad*). `~/` is the home folder and a relative path
    is read from the notes file's folder; empty is the default file,
    `scratch.canvas`, which notegraph opens when given none. The command line reads it from the
    default settings.
  - `scratch_group` (default `false`): scratch notes go in a group of the
    file opened (its scratch group) instead of the scratch file (see
    *Scratch pad*). Read from the file opened's settings, like
    `scratch_file`.
  - Eight theme colors (`#rrggbb` or `#rgb`), each with a swatch before
    its name that shows it as you type (crossed out while invalid):
    `background`, `surface` (gutters, headers, scrollbar thumbs), `text`,
    `dim` (secondary text, comments, setting names, hints), `border`
    (borders, frames, rules and the gaps of dashed lines; a light grey with a slight
    cream tint, between `surface` and `dim`), `info` (links, link marks,
    the edge beside linked paragraphs), `selection` (selected text,
    anything hovered such as a gutter mark, and the outline beside the
    selected and linked paragraphs; it absorbed the former
    `highlight`) and `important` (destructive actions). Beside them,
    `red` to `purple`: the colors notes and links can be given, for
    a canvas file's preset colors (the spec's `"1"` to `"6"`; red, orange,
    green, cyan, purple by default). Everything is drawn in exactly
    these colors, with no tints or transparency; only glyph edges are
    antialiased. The former `control` and `highlight` colors are gone;
    stored values for them are ignored. Colors are reused
    across roles where contrast allows; `dim` replaced the former `faint`.
  - `keys.<action>` (a chord such as `Ctrl+N` or `F1`, one line per
    command, after the colors): the key that runs the command anywhere,
    overriding its default in `keymap::COMMAND_KEYS`. The value is drawn
    as a link: clicking it starts a capture — the next chord pressed
    becomes the value, Esc cancels, Backspace restores the default (an
    override equal to the default is not stored). Invalid chords are
    ignored. See **Command keys** above.
  - `run.<chord>` (a line per shortcut, above the keys, in a notes
    file's settings only, never the defaults): a log note shortcut, the
    value the id of the log note the chord runs. Never typed: the line
    shows the note's title as a link that closes the settings and opens
    the note, and a `delete` link that removes the line. Added and
    changed from the note (see *log note*); the chord is stored in
    canonical form, and one whose key is `:` cannot be one (the colon
    ends a setting's name). The former `script.<name>` shortcuts are
    gone; such entries are kept in the file but do nothing.
  - The former `settings.toml` in `$XDG_CONFIG_HOME/notegraph` is no
    longer read.
- **Markdown live preview** in every note editor (the main panel, the
  expanded section and the collapsed sections' context), per paragraph.
  The text stays raw: syntax characters keep their place and are drawn
  in `dim`, so cursor movement, selection and wrapping are unchanged and a
  TUI can do the same. The title is not markdown.
  - Emphasis: `**bold**` / `__bold__`, `*italic*` / `_italic_`,
    `***both***`, nested freely (`**a *b* c**`). Unmatched delimiters, ones
    followed by a space and `_` inside a word (`snake_case`) are text.
  - Headings `# ` to `#### ` at the start of a paragraph:

    | Level | Style | Size |
    | --- | --- | --- |
    | h1 | bold, underlined | 1.5× |
    | h2 | bold | 1.3× |
    | h3 | underlined | 1.15× |
    | h4 | italic | 1× |

    Deeper levels are plain text. Emphasis adds to the heading's style.
    The title is drawn at the h1 size too, so headings stand out when the
    map is zoomed out. A larger line has its own row height and fewer
    columns (it wraps sooner); the faces at each size share one copy of
    the font data (`FontArc`) and are cached per size until the next
    resize or zoom.
  - List items, after optional leading spaces:
    - `- `, `* ` and `+ ` bullets, the marker drawn dim by the item's
      depth (`markdown::list_depth`, one level per two leading spaces):
      `•`, `–`, `→`, then round again;
    - `1. ` and `1) ` numbers.

    Tab in a list item (in either vim mode) nests it one level
    deeper by adding two spaces before its marker; Shift+Tab takes up to
    two away. With a selection, every list item it touches moves and the
    selection stays on the same text (`Page::indent_list`). In a table
    row, Tab and Shift+Tab still move between cells; elsewhere they do
    nothing.

    Wrapped rows of a heading or list item hang under its text. Enter
    after a list item's marker starts the next item with the same marker
    and indent (the next number); Enter on an empty item removes its
    marker, ending the list.
  - Checkboxes: a list item whose text starts `[ ] ` or `[x] ` (`[X]`
    too) is a task. Its box is drawn in place of the three characters,
    empty in `text` while open; ticked, it is filled and the item's text
    turns `dim`. Ctrl+Enter (with vim on or off) ticks or clears the
    cursor's task; on a list item without a box it adds an open one
    after the marker, and on a plain paragraph it makes an open task
    (`- [ ] `). With a selection spanning several paragraphs, Ctrl+Enter
    turns each of them into an open task instead (`Page::checklist_lines`),
    leaving tasks already ticked alone. A click on the box toggles it.
    Enter after a task starts an open one. Ctrl+Shift+Enter sorts the
    run of unordered tasks around the cursor, open ones first and
    completed ones last (`Page::sort_checks`), or the other way round on
    the next press; within each group, by text. Paragraph keys move with
    their lines, so links follow them. The text stays plain markdown
    task-list syntax.
  - Italic and bold italic use the family's own faces (else its upright
    ones, slanted). They are loaded the first time a note draws them,
    about 0.5 MB with both, so notes without emphasis never pay for them.
  - The parser is the core's `markdown` module; the GUI only maps its
    runs to faces, colors and underlines.
  - Images and math (fractions, exponents) are out of scope for v1, but
    the architecture must allow them.
- **Tables.** A run of paragraphs starting with `|` is a markdown pipe
  table, one paragraph per row, so rows can be linked like any paragraph.
  Typing as much as possible is automated, org-mode style (the core's
  `table` module and `Page`):
  - The stored text is kept aligned: after every edit in a row the whole
    table is re-padded so its pipes line up, and every row gets the same
    cells. The cursor stays in its cell, and a space just typed at the end
    of a cell is kept while the cursor is there. Realigning is part of the
    edit's undo step.
  - `|` starts a row; typing `|name|qty` gives `| name | qty |`, and a `|`
    typed in a row adds a column. Tab and Shift+Tab move to the next and
    previous cell (to the end of its text); Tab past the last cell adds a
    row, with the `|---|` separator first if the table is only a header.
    Enter adds a row below; Enter on an empty last row ends the table, the
    row becoming an empty paragraph. Enter before the first pipe splits
    as usual.
  - Backspace and Delete never delete pipes or padding, nor join rows.
    Backspace at the start of a cell moves to the end of the previous one,
    and at the start of a row to the end of the row above, deleting the
    row if it is empty; an empty header goes with its separator, leaving
    an empty paragraph. So holding Backspace from the end of a table
    deletes all of it. Delete at the end of a cell's text moves to the
    start of the next, and does nothing at the end of a row. Up and Down
    step over the separator.
  - Right-clicking a cell moves the cursor there (unless text is selected)
    and the menu offers Add row, Delete row, Add column and Delete column
    (not for the last column).
  - Drawn with dim rules over the text: `│` for pipes, `├──┼──┤` for the
    separator; the header row (the one above a separator) is bold, and
    cells take inline emphasis. Rows stack with no paragraph gap between
    them and never wrap: what does not fit is cut with a `…`, and while
    the cursor is in the table it scrolls sideways as one to keep the
    cursor in view.

- **Canvas view (experimental).** "Map", in the right-click menu's top
  row (between "+Note" and "Index", bars between them), replaces the
  window with the canvas, drawn on the background the `settings_bg`
  setting picks (default `starfield`). The textures are in the spirit of
  old tiled desktop wallpapers: a pattern, randomized by a hash of where
  it is, so it never visibly repeats. Each time the map opens it gets a
  new seed (from the clock), which offsets the pattern by up to 2^23
  cells either way, so the background is different every time. They are
  fixed to the canvas, so they pan with it, and don't scale with zoom. Except stipple, each is
  drawn in texels of one logical pixel (chunky on dense displays), only
  in the theme's own colors (never the canvas colors): mostly `surface`,
  `background` and `border`, with 4×4 ordered dithering for the tones
  between:
  - `weave`: a basket weave of three-strand squares, across and down in
    turn, each strand lit on one edge, shaded where it passes under, and
    mottled by its own random amount.
  - `bubbles`: about half the squares of a 30-texel grid hold a bubble
    of random size, ringed with a lit rim and a highlight.
  - `arcs`: Truchet tiles 14 texels square, two quarter circles each,
    turned at random so they join into winding grooves with a lit edge.
  - `starfield`: a sky of `text` with faint `dim` stars, thicker along
    a winding band of smooth noise 140 texels across, so its clouds
    spread wide, and in about half the 30-texel cells
    one bright star of `background`, of five sizes, the bigger rarer
    (about 42%, 30%, 22%, 5% and 1% of them): a
    texel, one with a `dim` glow, a cross with a glow, a diamond with
    short spikes, a disc with a glow and long spikes.
  - `granite`: dense grains, fine noise mixed with smooth noise at two
    sizes, in `border` and `background` crystals, with flecks of
    `selection` in about one texel in 250.
  - `static`: television snow, each texel random, the rows faintly
    lighter or darker by turns like scanlines, and rare short streaks of
    `info` along a row.
  - Every texture also has a light and a dark version, named with
    `_light` or `_dark` after it (`arcs_dark`, `starfield_light`): the
    light one laid on the lighter of `surface` and `text`, the dark one
    on the darker, whatever the theme. A texture is laid on `surface` or
    on `text` (whichever more of a sample of it is drawn in); a version
    that wants the other ground trades each surface-side tone for the
    text-side one that plays its part (`surface` for `text`, `background`
    for the text a little toward `dim`, the surface-to-border blend and
    `border` for the text further toward `dim`, the deep border for
    `dim`), and its tints of `text` toward `info`, `selection` and
    `important` become the same tints of `surface`. The plain name draws
    the texture as it always was. Stipple ignores the suffix, and
    `fireball`, all flame in the canvas colors, looks the same both ways.
    The background pickers (the map's "Background…", a group's and the
    `settings_bg` list) list the patterns alphabetically in three
    columns under "Patterns", then the colors under "Colors", with a
    "Light | Dark" switch under the field, left aligned: the patterns are listed by
    name alone, and flipping it previews the selected pattern's version
    at once; choosing a pattern sets its `_light` or `_dark` name, by
    the side that is on. The switch itself is
    never saved; it opens on the side of the current value's suffix, or
    Light.
  - `stipple`: the earlier texture, dots of `important`, `info`, `border`,
  `selection` and `background`, a layer
  per color on a grid fixed to the canvas, drawn
  from the color that stands out most from the surface to the one that
  stands out least, each over the last: the boldest layer is sparsest
  (a quarter of the base density), the faintest densest (one and a half
  times it; the two boldest a quarter sparser again). The two boldest
  layers draw dots of one pixel, two, three in an L or a 2×2 square; the
  third straight lines 1–20 px long at any angle, the fourth rings 1–20
  px across, the last both — mostly small, and fewer of them than dots,
  for about the same ink.

  The background (any texture, stipple included) is drawn into tiles of
  256×256 pixels fixed to the canvas (`backdrop.rs`), kept while the map
  shows and dropped when it closes: a frame copies the tiles in view, and
  panning draws only tiles newly in view, on up to eight threads, each
  painting into one reused buffer and keeping each tile in its palette as
  it goes (so a screenful of new tiles never holds them all at full size).
  The map's own background keeps up to 32 MB of tiles out of view
  (about eleven screens at 1080p), dropping the ones shown longest ago
  first, so panning or zooming back over ground already seen paints
  nothing. A frame paints itself only the new tiles that fit in 6 ms at
  the last tile's cost (all of them for a first screenful); the rest are
  painted on background threads (one fewer than the cores, at most
  eight), nearest the middle of the window first, and show the
  wallpaper's most common color until each arrives and asks for a frame,
  so zooming and panning never wait on a costly wallpaper. Groups' and
  linked canvases' own backgrounds still paint every tile in the frame
  and drop tiles more than one tile out of view. Tile ids are unique
  across every backdrop (the map's and groups'), as the GPU renderer
  keeps a texture per id. A tile keeps one byte a pixel into its own palette of
  up to 256 colors (backgrounds use a few theme colors), a quarter of
  the memory of its pixels; one of more colors keeps its pixels. The
  wallpaper, theme, display scale and seed are the cache's key: changing
  any of them draws the tiles afresh. Notes keep the arrangement
  the file is saved with (their grid cells, `grid::cells` placed by
  `table_layout`, each note's slot as tall as the note at full
  size, whatever the zoom shows of it, so zooming only scales where
  notes are and never rearranges them; in the overview, as tall as an
  overview note; see *Moving notes*), one
  canvas unit to a logical pixel at full size, each note as wide as
  `note_width` percent of the window (at least 120; the saved layout's
  notes are 400), notes 240 apart across and 120 down. It opens at full size, centred on the
  main note (the exit note). Notes are framed in their color, else
  `border`; frames are twice `border_width` thick and links `border_width`, the frame
  drawn in the note's own `notegraphBorder` style if the file gives it
  one, else the default (rounded). The
  selected note's frame stays its color, but beside the paragraph
  holding its cursor its left and right edges (the thumb's side, where
  the scrollbar's thumb juts there) are dashed in `selection`. Beside
  a paragraph of a single row, too short to dash well, these marks and
  a linked paragraph's are drawn solid instead. At full size every note is drawn as the editor draws it
  (markdown and tables included).
  - *Zoom.* The wheel zooms about the pointer (over the note typed
    into, when it is taller than it shows, it scrolls the note instead);
    the command keys Ctrl+= / Ctrl+- zoom one wheel notch in or out about
    the window's centre, by the same `GraphView::zoom_at` call, so the
    overview thresholds behave identically; dragging the background
    (or anywhere with the middle button) pans. Panning
    (and zooming) stops while a tenth of some note, across and down (60
    logical pixels at least, all of a smaller note), is still in the
    window, so the notes never leave it entirely. When notes move under
    the view without it moving (the window resizes, or the note width or
    height changes or is previewed in the menu), the view follows them:
    the point at the window's centre stays at its centre, held to the
    note nearest it (at the same share of its frame, or as far beyond its
    edge), so the notes in frame spread out or draw in about the middle
    and stay in view as far as they fit, and undoing the change brings the
    view back (`GraphView::follow_layout`). Zooming
    out, notes and their text shrink with the canvas, each note keeping
    all of its text, wrapped as at full size, down to the *overview
    zoom*, 42.5%. Below that, the one change of size, the map is an
    overview, where notes are moved: text is 1.25 times the canvas's
    scale. Every note is the same size, as tall as a title and three
    one-row paragraphs, and shows its title alone, centred, as large as
    fits: the largest of a few sizes (4, 3.2, 2.5, 2, 1.6, 1.25 and 1
    times a first-level heading, so few sizes of font are kept) at which
    each of its words fits on a row after the title's `# ` (so no word
    is broken while a smaller size keeps it whole) and its rows fit the
    box; at the smallest, as many rows as fit, cut with a `…`
    (`view::overview_title_layout`). An untitled log or file note shows
    its title hint the same way, in dim italic, and none of its text. The selected note's whole frame is
    dashed in `selection`, between its own color or, for a note with
    none, `info`, as its links are. Notes sit on a
    uniform
    grid of their cells (see *Moving notes*), rearranged on crossing
    into it. Crossing either way keeps the note nearest the pointer
    where the zoom alone would put it: across, at the same share of its
    frame against the pointer; down, by its title, since its height
    changes most. So the note under the pointer keeps its title in
    place, and the notes in its row theirs, while rows elsewhere spread
    out or draw in about it (they are as tall as their notes at full
    size, alike in the overview). Zooming out and back in returns to the
    same place. Its text shrinks with the canvas, so nothing moves
    while zooming within it, down to 4 logical pixels; in the canvas
    overview no note text is drawn, so zooming out stops at half the
    canvas overview zoom. Full size caps the zoom in. Smaller
    text loads no other font: the faces are resized in place
    (`Fonts::zoom`), so only their glyph caches start over, and they
    return to full size when the view closes. Below the *group overview
    zoom*, 15%, the map is a *group overview*: groups become blocks,
    filled in their color with their name on the upper left edge of the
    block, outside it, and
    every note is a solid box of its color, as in the canvas overview,
    those in groups over their block (the selected one framed in dashes
    as in the overview); a note the color of its group's block is drawn
    `dim` on it, and so is a link the color of the block one of its
    notes is on. Links are drawn, but not their labels. Every
    file goes through it, with groups or not.
    Groups are moved only in the canvas overview (below).

    *Linked canvases.* At every zoom the canvases linked in the
    `canvases` array are shown round this file, in a grid of canvases
    (`notegraph_core::multicanvas`, `GraphView::canvas_map`): each
    canvas has a slot, a cell of that grid, kept in the file's
    `canvasLayout` once arranged by hand; until then this file is first
    in a row and each canvas linked goes on its right. A canvas takes
    its notes and groups and one free grid space round them; each
    column of slots is as wide as its widest canvas and each row as
    tall as its tallest, a canvas in the top left of its slot. Slots
    with no canvas, and the outer slots, which go on for ever, belong
    to the nearest canvas (counting slots across and down; the one on
    top, placed last, where two are as near), so there is no background
    but the canvases'. Each canvas keeps its own grid, notes, groups,
    links and background, drawn as this file's are (without selection
    or editing); their columns and, in the overviews, rows line up on
    one snap grid, and every slot's edges lie on its lines. Borders are
    drawn wherever two canvases' slots meet, so moving a note redraws
    them and a note or group dropped on one pushes it out. A border is
    a band one `border_width` thick each side of the line (two in all)
    that inverts
    what is under it, so it shows on any background; it is drawn only
    between canvases with the same background (different backgrounds
    part them already), and where two borders meet no pixel is
    inverted twice. Panning keeps a note of any canvas in frame. In the
    overviews a linked canvas's notes are dragged as this file's are,
    and a note dropped with its top left corner over another canvas
    moves to that file at the cell it was dropped on
    (`multicanvas::move_between`): it keeps its id and fields, and
    every link of it to a note left behind is removed and recorded, from
    the moved note, in the new file's `link_edges` only. A note dropped
    on a taken cell there goes to the first free one below it. An
    inter-canvas link whose two notes end up in one canvas is an
    ordinary link again, one made from a moved note goes with it to its
    new file, and a third loaded canvas that made a link to a moved note
    has its link pointed at the new file.
    Inter-canvas links also appear as sections in the right panel of a
    note they touch, and clicking one makes its canvas the active file
    and opens the note in the editor; their labels are edited like any
    link's, on the map or in the panel, and written to every file that
    keeps the link at once. Both
    files (and any such third one) are saved at once, each linked file
    read again from disk first, so changes made to it elsewhere since it
    was opened are not lost. Log and file notes move too, their `./`
    input paths written anew from the new file's folder (`./` where the
    file is in it or below). A refused move says why in the status box.

    *The active file.* notegraph edits several files at once: one at a
    time is the *active* one, which the editor, the menus and every
    command work on, as on a file opened alone, and the others stay
    loaded. A click on a linked canvas's note (or, but in the canvas
    overview, anywhere in it), a right-click anywhere in a linked canvas
    at any zoom, or a double-click opening one of its notes, makes its
    file the active one first. So linked notes open in the editor, keep
    their own undo and their file its own recent lists, and are saved
    to their own file, and the canvas has the menus the file opened has
    at that zoom, every command in them (its background and note sizes
    too) working on that canvas. The map keeps the
    arrangement of the file opened, which keeps the map's state and the
    canvas links, and stays where it is when the active file changes;
    linking, unlinking and arranging canvases, and moving between files,
    make the file opened the active one again first. The log notes of
    every loaded canvas run, and its file notes have their files open,
    each `./` path from its own file's folder, whichever file is active;
    a linked file read again keeps its notes' live sessions.

    *Undo on the map.* Each zoom past full size has its own chain of
    moves to undo, with `u` (vim) or Ctrl+Z while no note is typed into:
    the overview its notes moved, the group overview what was moved in
    it, the canvas overview its groups and canvases moved. An entry
    names each canvas it changed by its file's path, so it goes back to
    the right file whichever is active; undoing a move between files
    moves the note or group back. Only places are undone, never text:
    each note keeps its own undo (`map_undo`).

    *Linking across files.* Linking a paragraph to a note (the gutter's
    +) also offers the linked canvases' notes, named with their files;
    choosing one makes an inter-canvas link, kept only in the file that
    made it (the active one): the other file, opened alone, does not
    show it, and shows it again once it links this one.

    *Changed elsewhere.* A linked file changed on disk after its notes
    were edited here is not saved over: a box over its canvas on the map
    asks whether to read it again (Reload), keep these edits (Keep mine,
    saving them over it) or put the question off (Cancel), without
    stopping anything; it is asked again at the next save or when the
    window is focused.

    Every file's `link_edges` are drawn between the two notes they join
    when both canvases are on the map, as links within a canvas are
    (`info` touching the main note, else `dim`, dashed in `selection`
    touching the selected note), with their labels; not in the canvas
    overview, and without labels in the group overview. At full size a
    click in a linked canvas's note types into it as into this file's
    (selection, vim, its own undo, the cursor kept in sight); the edited
    file is saved with this one, by autosave. Linked files are watched
    as this one is: one changed elsewhere is read again, unless its
    notes were edited here since, when the status box says so and the
    next save keeps these edits. The map's Index lists the linked
    canvases' notes after this file's, each with its file's name, and
    centres the one chosen.

    Below the *canvas overview zoom*, 10%, the map is the *canvas
    overview*. The canvases are drawn as at other zooms, each with its
    own background and the borders between them, and every
    note and group is a solid box of its color with no text; a note
    the color of its group's block is drawn `dim` on it; groups'
    names sit over their upper left corners, at full size at 10% and
    shrinking with the map to half that. Each canvas's file name is shown here once, at full
    size, in a box framed in `info` (this file) or `border`, against one
    of its borders and inside it: the longest border in sight first,
    two canvases named at the same border opposite each other, slid
    along it from its middle to the first place clear of every note and
    name (`GraphView::canvas_labels`). Here groups are dragged, by
    their block or by any note in them, the notes seated in them moving
    with them (`grid::move_group`), into any canvas: a group goes to
    the canvas under its top left corner, taking the links between its
    notes, and one whose cells there would cover another canvas's notes
    or groups is put back, so groups never bridge canvases. Dragging
    anywhere else in a canvas moves the whole canvas (the middle button
    pans): dropped over the middle third of another canvas the two
    change places, over its left or right third (or past it) it goes
    into the slot left or right of that canvas, over its top or bottom
    third (or past it) into the slot above or below it — crossing a
    vertical border moves it across columns, a horizontal one across
    rows — the canvases in the way moving one slot along if the target
    slot is taken. The canvas dropped goes on top. While it is
    dragged the map shows every canvas where the drop would leave it,
    so dropping changes nothing on screen. The map menu's "Canvas: New"
    makes a new canvas file, links it, and zooms out to here.
    Right-clicking a linked canvas, at any zoom, shows the menu the file
    opened shows there, working on that canvas, its map commands adding
    "Open in new window" and "Unlink canvas" (after the "Canvas:" row).
    "Open in new window" saves, then opens that canvas's file in a
    window of its own, leaving it linked; "Unlink canvas" unlinks it and
    opens it in a window of its own.

    *Scratch pad.* One canvas file for quick notes, the same whichever
    notes file is open (`scratch_file`; core `scratch`, GUI
    `app/scratch.rs`). The scratch key (Ctrl+Shift+N, `keys.scratch`)
    works wherever command keys do (the editor and the map, never over
    another overlay): the scratch file becomes the active canvas (loaded
    for the purpose when the map does not have it) and a new note opens
    in the main panel, under a bar titled "Scratch pad" (`Scene::banner`),
    in the scratch grid's next free cell (rows read left to right, at
    least three cells wide). Its first paragraph is the time stamp,
    `mm-dd-yyyy HH:MM` in local time (the offset from `date +%z`), and
    the cursor is on its title in insert mode, so typing naturally leaves
    the stamp last. It is linked as a whole to what was focused: the
    whole note when the cursor is on its title or vim is in normal mode
    (on the map: the selected note, unless typed into in insert mode),
    else the cursor's paragraph; a selection makes no difference. The
    link is an inter-canvas link kept in the scratch file only, and the
    scratch file links that canvas in its own `canvases`, so the scratch
    file opened alone shows every canvas its notes point into. The note
    linked shows in the right panel (a lone note with a link to another
    file has the panel too). Esc (from vim's normal mode) goes back to
    exactly where the key was pressed (active file, mode, map view and
    selection, focus, expanded section, vim mode). A note with nothing
    but the stamp is dropped with its link; the scratch file is saved,
    unless nothing is left and it did not exist. The canvases the scratch
    file links for its notes' links are marked `"scratch": true` in its
    `canvases`; when the scratch file is opened, put away or a scratch
    note is dropped, those none of its links point into any more are
    unlinked (`scratch::prune_canvases`). Never on an ordinary save, so a
    canvas stays on the map while a note is moved in from it; canvases
    linked by hand are never unlinked. "Show scratch pad" (in the editor's
    menu and the map's) loads the scratch file beside the file opened's
    canvases as a linked canvas, without adding it to `canvases` or
    `canvasLayout`: it takes the next slot of the row, and is
    arranged in the canvas overview like any canvas, its slot kept while
    the app runs (also while hidden) but left out of every save
    (`scratch::save_canvas`); its menu offers "Open in new window" and
    "Hide scratch pad" instead of "Unlink canvas". Its notes are dragged
    out like any linked canvas's. `notegraph scratch` opens the scratch
    file on a new note; `notegraph scratch TEXT` adds a note (the first
    line its title, the stamp last) and saves the file atomically, a
    running notegraph reading it again as any file changed elsewhere.
    With `scratch_group` on, the scratch file is not used: the scratch
    key adds the note to the file opened's scratch group instead, the
    group marked `notegraphScratch` (`scratch::add_to_group`), switching
    to the file opened if a linked canvas was active. With no such group
    one labelled "Scratch" is made round the note, in the nearest blank
    space a cell right of the note it links to (else of the grid's top
    left), as `notegraph group add` places a group. Otherwise the note
    takes the group's first free cell, rows read left to right; with none
    free the group grows, by a column while narrower than three cells,
    else by a row, and when the grown box would cover another note or come
    within a cell of another group it moves with its notes to the nearest
    blank space that fits. That mark is the only tracking: the group is
    otherwise ordinary, so it can be renamed, recolored, resized and
    have notes dragged out, and is made again if deleted. The link to
    what was focused is an ordinary link when that is in the file opened
    (an inter-canvas link from it otherwise), and a note dropped untouched
    puts the notes and the group back as they were (the group removed if
    it was made for that note). "Show scratch pad" is greyed out in the
    menus and does nothing from its key (it can still hide a scratch pad
    already shown).
  - *Selecting notes.* Several notes can be selected at once: Shift-click
    adds a note to the selection or removes it, a plain click collapses
    the selection to that note, Shift-drag from empty space selects the
    notes a rubber-band rectangle touches on release, and Ctrl+Alt+G selects
    every note seated in the group under the pointer (`grid::notes_in_group`).
    Selected notes are framed in dashes in the selection color, at every
    zoom. Esc clears the selection (before stepping out as usual), and
    dragging a selected note — or `m` + direction keys — moves the whole
    selection together, as does `dd`, which asks before deleting them all.
  - *Resizing notes.* A note's right-click menu offers "Resize". Choosing
    it starts a live preview: the note itself grows and shrinks from its
    top left corner as the pointer moves, snapped to a grid of 10 canvas
    units, within 20 of the note's regular size for the current
    width/height settings snapped to that size exactly, and never below
    half it; a click sets the size (and only then writes the file), Esc or
    right-click cancels. Once a note has been resized, "Reset" beside
    "Resize" gives it its regular size again, dropping its own
    `width`/`height` (saved at once, undone like a move). Resizing changes the node's JSON Canvas `width`/`height`
    directly (never its grid cell), marked with a `notegraphDimensions`
    flag that keeps the map's Width:/Height: percent options from
    resizing it again. A resized note keeps its own size at every zoom,
    the overviews included: its column grows as wide and its row as tall
    as it is (while a resize is dragged too), so it never overlaps other
    notes, and the highlight shown while it is dragged covers its own
    size. Groups are unaffected: a group is still exactly the notes whose
    cells its box holds, its box growing with their columns and rows. The file is saved immediately,
    and the change undoes like a move.
  - *Resizing groups.* A group's menu offers "Resize group", at any
    zoom. Choosing it starts a live preview: the box keeps its top left
    cell and reaches to the grid cell whose band (the cell and half the
    gap round it) holds the pointer, never left of or above that corner,
    so it always spans at least one cell
    (`GraphView::group_resize_preview`); a click sets it (and only then
    writes the file), Esc or right-click cancels. Setting it fixes every
    note's cell, as adding a group does, and changes only the group's
    `to` cell (`grid::resize_group`): the notes it grows over join it,
    those it shrinks off leave it, and no note moves. The change undoes
    like a move.
  - *Linked notes join their source's groups.* A note made linked to a
    note seated in one or more groups (a new linked note, from the menu,
    the link picker or a selection, or a paragraph extracted with a
    link) is seated in all of those groups and no other
    (`grid::seat_with`, called by `Document::create_linked_page` and
    `Document::extract_paragraph`). It takes the free cell nearest its
    source among the cells the groups share and no other group holds;
    with none, the groups grow by a cell beside those shared cells, by a
    column while they span fewer than three, else by a row, where that
    covers no other note and reaches no group they did not already
    touch; when nowhere fits, a column is inserted right of the shared
    cells (every note and box right of it moves a column right, boxes
    across it widen) and the groups grow into it. Every note's cell is
    fixed, as after a move. A note linked to one in no group is placed
    as any new note is.
  - *Moving notes.* In the overview, dragging a note moves it: it
    follows the pointer, over the others, its links with it, and on
    release drops into the grid cell nearest its top left corner;
    dropped on another note, the two swap. The grid always starts at
    column 0 and row 0: after a move every cell is shifted so the first
    column and row holding a note are 0 (a note dropped left of or
    above all the others moves them instead, and one leaving the first
    row or column empty moves them back), and the view pans by as much,
    so nothing jumps on screen. While a note or group is dragged the
    grid shows, but no dashed lines are drawn at all: the groups'
    borders are the grid. A group's box leaves half a gap round its
    cells, and its border is always drawn the same way, whether or not
    anything is dragged: solid segments in the group's own color exactly
    on its box's edges; where
    two groups' borders lie on the same line, the overlap is a dashed
    line in their two colors; the group being dragged has no border —
    the highlight shows where it would land. The cells the drag
    would land on are one box inverting the pixels under it,
    extending half a gap past the outer cells plus half a frame width;
    the box
    is drawn over the groups' backgrounds and borders, inverting them
    too, and under the links and notes, so the dragged note sits on top
    of it. A dragged group
    takes its label with it. Every note has a cell
    (`notegraph_core::grid`): until a note is first moved, its automatic
    cell — each connected component of the link graph packed as a
    near-square block, breadth-first so linked notes sit close, the
    blocks shelved into a near-square grid overall; the first move gives
    every note its current cell, so nothing is rearranged automatically
    again, and a note made later takes its automatic cell, or the first
    free one below it in its column. Every zoom places notes by their
    cells, each column as wide as its widest note and each row as tall
    as its tallest note's slot (an empty one as the smallest), so a note
    resized by hand never overlaps its neighbours, and the file
    saves them so once arranged (`notegraph.grid`, see the file format),
    the change saved like an edit.
  - *Links.* Each link is a curve from the row its paragraph is shown on
    (the title's, for a whole-note link) leaving the side of the note
    facing the other end (both on the right for notes in one column).
    A paragraph with a link has dashed lines in its link's color
    (`info` if none) across the note above and below it, and the frame
    beside it is dashed in that color between the note's.
    Links of the main note are `info`, the rest `dim`; those of the
    selected note (the one typed into) are dashed in `selection` between
    that color, and so are their label boxes' frames. They are drawn
    under the notes; a label sits beside its curve in a box framed in the
    link's color, padded by 8 logical pixels, in the info face and
    `text`. Each frame gathers the note rects and every label rect —
    the links' and the groups' — in one pass, and places each link label
    at the first free candidate along its curve: a small set of places
    out from the middle, each tried on alternating sides of the curve,
    clear of every note by 16 logical pixels and of every label placed
    already (`graph::place_labels`). The label wraps (at 8 to 40
    columns) to the room between the notes it joins. If no candidate is
    free, the label sits at the least-overlapping one, drawn `dim`.
    Placement is deterministic — a pure function of the layout and zoom,
    recomputed each frame at trivial cost — so frames and tests are
    stable.
    under the notes; a label sits over the middle of its curve in a box
    framed in the link's color, padded by 8 logical pixels, in the info
    face and `text`. A label keeps 16 logical pixels clear of every note:
    it wraps (at 8 to 40 columns) to the room between the notes it joins,
    and should it still touch a note it moves up or down, in half-box
    steps, to the nearest place clear of them all. A label that would
    then be out of the window, or on an earlier label, slides along its
    curve, out from the middle, to the first place wholly in the window
    clear of notes and other labels, so a link in sight shows its label
    when it can (`graph::place_labels`).
    At full size all the links between the same two notes share one
    curve, drawn between the pair's closest paragraph anchors in the
    first of those links' color (`graph::pair_curves`); a pair of more
    than one link carries a small `×N` badge over the middle of the
    curve, and the labels keep clear of it. Every link's label is still
    drawn and placed on its own curve as above. A click on a shared
    curve steps to the next of its links' labels, cycling round
    (`graph::cycle_link`), so each link stays reachable without its
    label; a click on a label edits that link directly. In the overviews
    every link keeps its own curve, as before.
  - *Menu.* Right-click shows the menu for the innermost thing under
    the pointer: a note or label, else a group's background, else the
    map's background. What else is there gets a row at the menu's end,
    after a separator, that expands its menu beside it ("Group ›" for
    the group a note or label is in, then "Map ›" for the map's
    background menu, anywhere but the background): hovering or clicking
    the row, or Right or Enter on it, expands it (to the left where the
    window has no room on the right), choosing another of the menu's
    own rows folds it, and Left at the start of a row or Esc goes back
    out of it. Typing finds every level's commands (see *Typing in a
    menu*). A right-click while any menu is open only closes it. On
    the background: Index, then a section whose row "+Note", "+Log",
    "+File" (and "+Group" in the overview) split evenly: +Note makes a
    note in the grid cell under the pointer, selected and ready to type
    into; Index is a picker
    whose choice is centred in the view; +Group draws a group (below).
    On a note or label, the
    color rows of the editor's menu for it; for a group (its background,
    or "Group ›" from a note or label in it) a "Group:" color row, "Group
    name…" (types into its label in place, the old name selected so
    typing replaces it; emptied, the group has none), "Group
    background…" (the backgrounds picker, led by "same as the map",
    the hovered or typed one shown in the group until chosen),
    the hovered or typed one shown in the group until chosen), a "Kind:" row
    (freeform, row, column, stack; the current one in brackets), a "Border:" row
    (rounded, square, chamfer; the current one in brackets), "Resize
    group" (see *Resizing groups*), and
    "Delete group", which removes the box and never its notes; and on a note
    a "Border:" row the same, then
    "Pin" ("Unpin" once pinned), "Resize" (with "Reset" beside it once
    the note has been resized; see *Resizing notes*) and
    "Delete "title"…" (confirmed in a
    dialog over the map). The "Border:" row sets the note's or group's own
    `notegraphBorder` field; `chamfer` cuts each corner across at 45
    degrees, four times the border's width back from it. The background's menu goes on with a "Width:" row of six note widths (20, 25, 30, 40, 50,
    60) and a "Height:" row of six greatest heights (50 to 100; not in
    the overview, where height has no effect), the current one in
    brackets: hovering one shows the map at that size
    behind the menu, and choosing it sets the file's `note_width` or
    `note_height`; then "Hide links" (or "Show links"), "Background…", the "Canvas:" row (New | Link), "Open…" (the file opens in the canvas view), "Help"
    and "Settings". "Hide links" sets `GraphView::links_hidden` (kept
    by the app across the map's openings while it runs, not saved):
    only the selected note's links, within a file or between canvases,
    are then drawn and hit, labels and all; with no note selected, none
    are. "Show links" draws them all again. "Background…" lists the backgrounds (see
    `settings_bg`); the hovered or selected one, or a color typed, is
    shown behind the list until one is chosen (it becomes the file's
    `settings_bg`) or the list closes. The "Canvas:" choice row is drawn
    with its choices centred in the space after the title, a bar between
    them. Closing any
    returns to the canvas. A colored note is framed in its color, and a
    colored link's curve and label box are drawn in it.
  - *Pins.* A pinned note stays where it was on screen, its top left
    corner kept as a fraction of the window, while the canvas pans and
    zooms under it: it is drawn at the current zoom, over the other
    notes, its links following it, and at least
    `MIN_VISIBLE_PX` of it stays in the window. Panning keeps the other
    notes in frame, not it. Its `x` and `y` in the file never change:
    dragging it in the overview moves its pin, not its cell. Pins last
    until unpinned (in the session state), and a note deleted loses its pin.
    Pins are the map's, kept in the file opened: a note of any canvas
    can be pinned, and pinned notes are drawn over every canvas.
  - *Groups.* Boxes round rectangles of the overview's cells, framed
    in their color (else `border`) under the links and notes, at every
    zoom, in the style of their kind — freeform a solid line, row a
    double line, column dashed, stack dotted — 60 canvas units outside
    their notes across and 40 down (rows
    are 120 apart, leaving 40 between boxes one above the other, where
    the lower one's name sits). +Group shows the
    snap grid (the pointer a crosshair); dragging a rectangle across it
    highlights the cells it touches (filled, and outlined just outside
    any note in them), and releasing makes the group round them. Esc,
    a right-click or a click outside the overview gives up. Adding a
    group fixes every note's cell, as moving one does, so the box keeps
    round the same notes; groups move with the grid when it shifts. A
    group's kind (its menu's "Kind:" row) only re-places its notes
    within the box on screen — row across the top left-to-right, column
    down the left top-to-bottom, stack piled at the top left cell;
    freeform, the default, leaves them at their own cells.
    A group with a background of its own is filled with it inside its
    frame, from tiles kept between frames like the map's (one set per
    background shown, dropped when no group shows it). A group's label
    is a text box across its frame, always at full size whatever the
    zoom and drawn over everything else, framed in the group's color
    like a link's label (the text in `info_font`, one line, never cut
    short). It always goes across the top edge, two paddings in from the
    left corner (`graph::GraphView::group_tags`), anchored to the group's
    box, so it stays on the same edge while the map pans and zooms and a
    dragged group takes it with the box, pinned to the same corner. A
    click on it types into it in place, as a link's label; Enter or Esc
    finishes, a click elsewhere too.
  - *Editing.* Above the overview, a click in a note's text or
    in a label puts the cursor there to type, as in the editor. The note
    becomes the main note, the one Esc returns to, and its frame is
    dashed in `selection` between its own color meanwhile. Dragging
    selects and Shift+click extends.
  - *Tall notes.* At full size a note is at most `note_height` percent
    of the window's height (80 by default: a tenth left free above and
    below), and is placed by that
    capped height; the rest of its text scrolls inside its frame. Only
    a note taller than that cap scrolls (or has a scrollbar), at any
    zoom: the canvas pans for everything else. Each
    note keeps how far it is scrolled. The wheel over the note typed
    into scrolls it; typing or moving its cursor scrolls it the least
    needed to keep the cursor's row in it, then pans the canvas the
    least needed to keep the cursor 48 logical pixels clear of every
    edge of the window, across or down (a click into a note never
    pans). Its scrollbar shows only while it is selected and never
    moves its text: a 14-pixel-wide thumb in the frame color jutting
    from the note's right edge into the empty space beside it, with no
    track or tray drawn, travelling up and down that strip as the note
    scrolls. Note and thumb are one shape: no border runs between them,
    and the thumb's outer corners match the note's — cut round or
    chamfered as the note's are (a chamfer no deeper than a third of the
    thumb, so it keeps a straight side); square on a square note. Within
    reach of the note's own corner the thumb runs on to the note's top or
    bottom, the note's corner beside it filled in, so the two make one
    corner. On a rounded note the inner corners where the thumb meets the
    note's side are filled to an arc; on a chamfered one they stay
    square. The thumb is part
    of the note's edge, so a link whose end is beside it leaves from
    the thumb's side instead, moving out and back as the thumb passes.
    Dragging the thumb scrolls the note; a click in the strip above or
    below it scrolls a page. Clicks there keep the note selected. Links to a paragraph scrolled out of sight
    meet the note's top or bottom edge. The overview never scrolls.
  - *Long-click* on a note, at any zoom (the press held still, within
    6 logical pixels, for half a second), focuses the map on it:
    `GraphView::focus` names the note, and only it and the notes linked
    to it (in its own file, another canvas's, or by a link between
    canvases) are laid out, drawn and hit; the rest keep their places,
    hidden, and links to them are not drawn. The note is selected as
    after a click, but neither its selection frame nor the dashes round
    its current paragraph are drawn. The long click fires while the
    button is still held (a wakeup at its deadline), and ends any drag
    it started, so letting go moves nothing. A click on empty space
    shows every note again, the note still selected; a click on a
    shown note selects it as usual, and a long click on it focuses
    there. The focus is not saved in the file.
  - *Double-click* on a note, at any zoom, leaves the canvas with that
    note open in the editor, the cursor where it was clicked (or kept,
    in the overview). In the overview the selected
    note stays selected but is not typed into, and a click on a note
    selects it (a drag from it moves it).
  - *Keys.* A note is selected (keys act on it) or typed into (keys go
    to its text, at full size only). Esc steps out a level at a time:
    from insert to the note's normal mode (with vim), then to the note
    merely selected, then to nothing selected, then out of the map.
    With vim on, a note typed into takes vim's keys as in the editor
    (its cursor shows the mode the same way), and the map itself takes
    these, turned into actions by the core `map_keys` module
    (`MapKeys::key`), counts repeating them (`3l`):
    - `h j k l` (and the arrows): select the nearest note that way,
      its centre past the selected one's, distance across counting
      double (`graph::nearest`); with nothing selected, the note
      nearest the window's middle. The canvas pans the least needed to
      show the selected note (`GraphView::reveal`).
    - `H J K L` (and Shift+arrows): pan a quarter of the window.
    - `w b`: the next and previous note in grid order (row by row);
      `gg G`: the first and last.
    - `] [`: go round the notes linked to the selected one, either way
      along the link, in grid order; going on from one of them keeps
      going round the same note's links.
    - `zz` centres the selected note; `+ -` zoom about it by a quarter;
      `zo` switches between the overview and full size.
    - `/text`, `?text`: select the next (previous) note whose title
      matches, as it is typed, from the selected note; Enter keeps the
      search for `n N`, Esc gives it up. The same small regex as the
      editor's search. The search shows in the status box.
    - Enter types into the selected note in normal mode, `i` and `a` in
      insert mode (before or after the cursor); from the overview they
      zoom to full size first. `gd` opens it in the editor.
    - `o`: a new note in the grid cell under the pointer (the snap
      cell holding it, the inverse of the layout's math,
      `GraphView::cell_under` over `grid::drop_cell`), typed into in
      insert mode at full size. Over a note's box the new note swaps
      with it; over empty space it takes the free cell under the
      pointer, the grid extending as far as needed; inside a group's
      box it joins the group. With the pointer never seen, in the
      first free cell right of the selected one in its row instead.
    - `m`, then `h j k l`: move the selected note a cell at a time on
      the grid, swapping as dragging does (the map goes to the overview
      first); Enter, Esc or `m` again finish. The status box says so
      meanwhile. A pinned note is not moved.
    - `u` undoes the last move made at this zoom (see *Undo on the
      map*).
    - `gp` pins or unpins the selected note, `dd` deletes it (asking
      first), `:` opens the command palette.
    Without vim, only the arrows (select), Shift+arrows (pan), Enter
    (type into the selected note) and Esc work this way; typing into a
    note takes plain keys.
- **Vim keys** (setting `vim`, on by default) apply to the main panel,
  the expanded section and the note typed into on the map (for the map's
  own keys see *Keys* under the canvas view); labels, pickers and the
  settings view keep plain keys. The cursor shows the mode: in normal
  mode a block of `text` over its character cell with the character in
  `background`, in insert mode a bar, in visual mode a block of
  `selection` with the character in `text`. Each blinks like the bar.
  There is no other mode indicator. The keys are turned into actions by the core
  `vim` module (`Vim::key`), which the app carries out with its own
  editing commands, clipboard and Escape:
  - normal mode: `h j k l`, `w b e`, `0 ^ $`, `gg G`, with a count
    (`3w`; in the main panel `G` also scrolls so the last line sits
    halfway down); `i a I A o O` insert; `x X D C s`; `r` and a character to
    replace the one under the cursor (`3rx` three); `p P` put (after `yy` or
    `dd`, as a paragraph of its own below or above); `u` (redo is Ctrl+Y
    or Ctrl+Shift+Z, as without vim; Ctrl+R is focus mode); `d`,
    `c`, `y` with a motion, or doubled for whole paragraphs; Esc is the
    app's Escape (collapse a section, drop an empty note). Other keys and
    Ctrl chords (Ctrl+C, Ctrl+S, the arrows) work as without vim.
  - visual mode (`v`): motions extend the selection; `y d x c s p` act on
    it.
  - `/` and `?` search forward and back from the cursor, wrapping; `n`
    and `N` repeat. The pattern, shown in the status box while typed, is a
    small regex with no library: `.` any character, `*` repeats the one
    before, `^` and `$` anchor to the paragraph, `\` escapes; it ignores
    case unless it has a capital.
  - Ctrl+H, Ctrl+J, Ctrl+K and Ctrl+L move the cursor focus between the
    editor's panels geometrically, never via links: H and L to the panel
    left and right (the main note, the expanded section), J and K down
    and up the right panel's sections (vim on or off).
- **Help** (F1, or above Settings in the editor's and map background's
  menus) shows the mouse and key
  bindings in a centred box; the wheel, `j`/`k` or the arrows scroll it,
  and any other key or a click closes it. The text is an item to a line,
  wrapped to fit (further rows hang two columns under their item); it
  starts with the command keys, made from `keymap::COMMAND_KEYS`. While
  the main paragraph has no links the right panel shows "Notes linked
  to this paragraph appear here." and, below, "F1: help", all `dim` and
  italic; with `panel_help` on, the help text itself (bold headings) in
  place of that line, scrolling with the panel's scrollbar when it does
  not fit.

## Text rendering

Text is drawn by the app (ab_glyph rasterizes outlines; no FreeType), so it
follows the desktop's font settings itself. Font files are memory-mapped,
once each, not read into the heap: only the tables and outlines used are
paged in, as clean pages shared with other programs using the font.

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

## GPU rendering (optional, off by default)

Software rendering stays the default and the reference. With
`gpu_rendering` on, the same drawing code runs against a `Canvas` that
records its draws instead of writing pixels (`canvas::Recording`), and
`gpu.rs` replays the recording with OpenGL:

- **Recording.** Rectangles are kept as clipped quads. Draws are
  replayed in runs of one kind, a draw call a run. Glyph masks are
  packed, once per distinct mask per frame, into one RGBA coverage atlas
  (1024 pixels wide, shelf-packed), so a frame is one texture upload and
  a few draw calls. `clear` drops everything recorded before it.
- **Blending.** Each color channel blends through its own coverage
  (`dst * (1 - m) + color * m`), as on the CPU, which subpixel text
  needs. GLES 2.0 has no per-channel alpha, so each run of glyphs is drawn
  twice: once with `ZERO, ONE_MINUS_SRC_COLOR` to darken by the coverage,
  once with `ONE, ONE` to add the color. A test replays a recording with
  these formulas and checks it matches CPU drawing to within one level.
- **The map.** Its background tiles (see the map's background above)
  are recorded as quads, each tile a texture on a second texture unit,
  uploaded the first time it is drawn and deleted once a frame no longer
  draws it, so panning uploads only tiles newly in view. (Recording the
  stipple's marks one quad a pixel, or the wallpaper as a window-sized
  image a frame, made quick pans choppy: about 1.4 million quads, or a
  15 MB upload, a frame at 2560×1440.) Texels drawn straight onto a
  recording, which the map no longer does, fall back to a rectangle a
  texel. The grid's
  inverting dashes (`invert_rect`) are white quads blended with
  `ONE_MINUS_DST_COLOR, ZERO`, which is `1 - dst`, exactly the CPU's
  inversion. A test replays tiles, texels and inversions and checks they
  match CPU drawing pixel for pixel.
- **Footprint.** glutin (EGL only) and glow add ~100 KB to the binary and
  no build-time or link-time system libraries: libEGL and the GL driver
  are loaded at runtime, and only when the setting is on, so the CPU path
  costs nothing more at runtime. With it on, the GPU driver stack is
  loaded and RAM use rises well past the < 10 MB target; that is the
  trade the user opts into.
- **Swapping.** Buffers swap without waiting for vsync so the event loop
  never blocks on the compositor. Instead every frame, CPU or GPU, asks
  the compositor for a frame callback before it is shown
  (`pre_present_notify`), and winit holds further redraws until it
  comes, so frames keep to the display's pace rather than being drawn
  and thrown away.

## Frame pacing and input

Pointers can report hundreds of times a second, far more often than
frames are drawn, so pointer moves only record where the pointer is:

- **Panning** the map applies the distance moved since the last frame
  once, when the next frame is drawn (and when the button is released),
  rather than on every move. Each pan keeps a note in frame, which lays
  out every note.
- **Hovering** (what the pointer is over, and its shape) is worked out
  once a frame too, and before any click, wheel or key, so they act on
  where the pointer is now. Nothing is hovered while the map is dragged.
- **Measuring.** `cargo test --release -p notegraph-gui bench_map_pan --
  --ignored --nocapture` times a quick pan (40 px a frame) over 81 notes
  at 2560×1440 for each renderer. Before these changes: about 55 ms a CPU
  frame and 45–65 ms to record a GPU one with the stipple or starfield.
  After: about 8 ms a CPU frame and 1.5 ms to record a GPU frame, the
  layout of every note (about 0.8 ms each time) included.

## Technology

**Chosen stack: Rust + winit + softbuffer (hand-rolled rendering)** —
option 3 in `docs/TECH_OPTIONS.md`, which lists the evaluated options and
the measurements behind the choice. softbuffer has since been replaced by
the app's own `present` module, for memory (see *Memory*). Low RAM is the deciding factor;
GPU-based toolkits are ruled out. GPU rendering exists only as an opt-in
setting (see "GPU rendering") on top of the CPU renderer.

## Memory

Measured breakdowns, what was reduced and the options for going further
(including other frontends) are in `docs/PERFORMANCE.md`. At 1920×1080
the app takes ~15 MB in the editor and ~19 MB on the map, half of it
the window's buffer.

Frames are presented by `present.rs` (it replaced softbuffer, which
always kept two full-window buffers). A frame reuses a buffer the
compositor has released; only when none is released is a second made
(at most two; with both held, the frame waits). Compositors that copy
shm buffers on commit (KWin, Mutter, wlroots with a GPU) release them at
once, so one buffer is the rule. A spare no frame has needed for a
second is freed (`about_to_wait` wakes for it), so an idle window keeps
one buffer, whatever the compositor. A resized window remakes a
released buffer at the new size.

## Display server: Wayland only (for now)

notegraph is a **Wayland-first** project. The GUI is built against Wayland
only; **X11 is intentionally ignored for now** — it is not built, tested or
supported. Do not spend effort on X11-specific behavior or fixes until this
section says otherwise.

- winit is built with only its `wayland` and `wayland-dlopen` features,
  and `present` uses wayland-client's system backend, also loaded at
  runtime. libwayland, libxkbcommon and libfontconfig are
  loaded at runtime, so building needs no system `-dev` packages.
- No client-side decoration crate is enabled: KDE draws server-side
  decorations. Compositors that require client-side decorations (GNOME) get
  winit's minimal fallback frame.
- GUI tests run under a headless Wayland compositor (e.g. sway with
  `WLR_BACKENDS=headless`), not Xvfb.

## In the browser

`web/` runs the app itself in a browser: the GUI crate compiled to
WebAssembly (`wasm32-unknown-unknown`, with winit's web backend), in a
page whose JavaScript shim (`web/shim/`) stands in for the desktop. The
app does not know where it runs: it reads and writes paths, polls them
for changes and asks for dialogs as on the desktop, and the shim answers.

- *The platform layer* is small: `sys.rs` routes files (`sys::fs`, std's
  own on the desktop) and the clock, and `web/` holds the browser's side
  of each thing the desktop gets from the system: files (`web/fs.rs`,
  over the shim's file system), the clipboard, file dialogs, frames
  (`web/present.rs`, drawn on the CPU as ever and copied to the page's
  canvas with `putImageData`), fonts (DejaVu Sans Mono, served with the
  page; there is no fontconfig) and a stub for GPU rendering, which falls
  back to the CPU. `Instant` is `web_time`'s, which is std's on the
  desktop. With no threads, the map's background tiles are all painted
  in the frame that needs them, and dialogs answer through a callback
  (`dialog.rs`) instead of a thread.
- *Files* (`web/shim/vfs.js`): `/gh/OWNER/REPO@BRANCH/...` is a GitHub
  repository's branch (`repo.js`): its files are listed when it is
  mounted and fetched the first time the app reads one (a synchronous
  request, as a disk read blocks). `/fonts/` holds the shipped fonts.
  Every other path is kept in the browser's localStorage: the scratch pad
  (`/notegraph/scratch.canvas`, as `$XDG_DATA_HOME` is unset) and the
  default settings live there. A file made with an exclusive create (a
  log note's input file, which the desktop app removes when it closes) is
  a *session file*: kept in memory only, never stored or committed, so a
  reload starts a new session as a restart does.
- *Committing*: what the app writes to a repository is committed by the
  shim (one commit for every file changed, through the Git data API) 15
  seconds after the last write, when the tab is hidden, or from the
  page's Commit button. A token with Contents: read and write is needed;
  public repositories open without one. The commit goes on top of the
  branch as it is then. A notes file whose only changes are to the view
  (`notegraph.state` and `notegraph.open`) is not committed: the view
  goes along with the next edit.
- *Changes made elsewhere*: the shim asks GitHub every 20 seconds (and
  when the window gets focus) whether the branch moved, with the last
  answer's ETag so an unchanged answer costs nothing. A file the app has
  read that changed takes GitHub's version and a new modified time, so
  the app sees it change on disk: the notes file asks to reload or keep
  yours, and a log or file note shows the new text, as on the desktop.
- *Not available*: running a log note (Run and its shortcuts report that
  it cannot run), the desktop's fonts, and reading the system clipboard
  outside Ctrl+V (the shim catches the browser's paste event and hands
  the key on to the app; `p` in vim pastes what was last copied or
  pasted in the page).

`scripts/build-web.sh` builds it into `web/pkg/` and `web/fonts/`; the
shim's tests run with `node --test web/test/*.test.js`.
`.github/workflows/pages.yml` publishes it to GitHub Pages. None of this
is compiled into the desktop app: its dependencies are only for
`wasm32`.

## Out of scope for v1

- Images and math rendering (must remain possible architecturally).
- TUI (architecture must make it trivial; implementation comes after GUI).
