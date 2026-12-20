# notegraph

> **Try it in your browser:** [open a demo notes file](https://pauloday.github.io/notegraph/#gh=pauloday/notegraph@main:multicanvas.canvas)
> (this repository's own planning notes; edit freely, nothing is committed without a token that can write here) or
> [start a scratch pad](https://pauloday.github.io/notegraph/#scratch).
> It is the real app compiled to WebAssembly; see [In the browser](#in-the-browser).

A notepad.exe clone for Linux with higher-level organization and rendering
features — built for the absolute minimum RAM and disk usage.

- Launch into a blinking cursor; paragraphs wrap at ~90 columns with a live
  markdown preview.
- Paragraphs link to paragraphs or whole pages of other notes, and links
  can carry short labels.
- Storage is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with extensions
  for paragraph links.
- The core is frontend-agnostic: GUI first (Linux/KDE), TUI and other GUI
  frontends plug into the same core.

## Building

notegraph targets **Wayland** (X11 is not supported for now). Building
needs only a Rust toolchain and a C linker (`cc`); no system `-dev`
packages. At runtime it loads libwayland-client, libxkbcommon and
libfontconfig, which every Wayland desktop already has, and uses the
desktop's `monospace` font.

Build, test and run:

```bash
cargo test --workspace
cargo run --release
```

## Using it

```bash
notegraph [FILE]
notegraph layout FILE [--check]
notegraph scratch [TEXT...]
notegraph note add|append|color FILE ...
notegraph link FILE --from NOTE [--from-para N] --to NOTE [--to-para N] ...
notegraph tag FILE TAG NOTE...
notegraph log add|file add FILE --title TITLE --input PATH ...
notegraph group add FILE --label LABEL NOTE...
notegraph --version
```

Notes are kept in FILE (a [JSON Canvas](https://jsoncanvas.org/spec/1.0/)
file, created if missing), by default
the scratch pad, `$XDG_DATA_HOME/notegraph/scratch.canvas`. They
autosave as you type.

From the command line, `notegraph layout FILE` arranges the notes in FILE
on the map's grid (the same arrangement the map shows) and saves the file
back atomically, so layouts can be regenerated from scripts, cron or CI.
With `--check` it writes nothing and exits non-zero when FILE's notes are
not arranged yet.

The `note`, `link`, `tag`, `log`, `file` and `group` commands edit FILE
in place for scripts, such as an LLM's reply (see
[`docs/AGENT_NOTES.md`](docs/AGENT_NOTES.md)): add notes (by title, with
paragraphs from arguments or standard input, a color, beside another
note), append to them, link paragraphs (refusing links the app would
merge), tag notes, add log and file notes, and gather notes into a group,
which lays them out by their links and finds them free space so scripts
never deal in coordinates. A note is named by its id or title, a paragraph
by its number from 0 after the title; `notegraph --help` lists every
option.

`notegraph scratch` opens the scratch pad (below) on a new note, and
`notegraph scratch TEXT` adds TEXT to it as a note without opening a
window, so a desktop shortcut can jot an idea even while notegraph isn't
focused.

- **The scratch pad.** One canvas file for quick notes, the same whichever
  notes file is open (setting `scratch_file`; by default `scratch.canvas`,
  the file notegraph opens when given none). Ctrl+Shift+N, in the editor or on the
  map, opens a new scratch note in the main panel under a "Scratch pad"
  bar: the time (`mm-dd-yyyy HH:MM`) is on its second line and the cursor
  on its title, and it is linked to the note you were on (in insert mode,
  to the cursor's paragraph), which shows beside it. Esc goes back to
  exactly where you were; a note you typed nothing into is dropped. The
  link is kept in the scratch file only, and the scratch file links the
  canvases its notes point into, so opening it on its own shows them
  (canvases no scratch note points into any more are unlinked again).
  "Show scratch pad" in the right-click menu shows it on the map beside
  this file's canvases, like a linked canvas ("Open in new window" too)
  but without linking it; drag its notes into the canvas they belong to.
  With the setting `scratch_group` on, scratch notes go into a "Scratch"
  group on the file you opened instead: it is made if missing and grows
  as notes are added, and you can rename it, resize it and drag notes out
  like any group. "Show scratch pad" does nothing then.

- The first line of a page is its title; each Enter starts a new paragraph.
  Titles are unique within a file. While you type a title, other notes'
  titles holding what you typed show dimly below it: Tab fills in the
  first, Up/Down or a click choose one (Enter then fills it in). Enter on
  a title another note already has opens that note, so a new linked note
  given a tag's title becomes a link to the tag; a note with text cannot
  take a title that is taken.
  Editing works like any text editor: click, drag or Shift+arrows to
  select, Ctrl+A/C/X/V, Ctrl+Z undoes, Ctrl+Shift+Z or Ctrl+Y redoes,
  Ctrl+S saves immediately.
- Paragraphs are previewed as markdown while you type: `**bold**`,
  `*italic*`, headings `#` to `####` (the title, `#`, `##` and `###` drawn
  larger), `-`/`*`/`+` bullets and `1.`
  numbered items. The syntax characters stay visible, dimmed.
- Nested lists: Tab in a list item nests it a level deeper and Shift+Tab
  brings it back out (with a selection, every list item in it). Bullets
  are drawn by depth: `•`, then `–`, then `→`, then round again.
- Checkboxes: `- [ ] ` starts a task, drawn as a box. Click the box or
  press Ctrl+Enter to tick it (Ctrl+Enter on any other paragraph turns
  it into a task; with several paragraphs selected, each becomes a task).
  Ctrl+Shift+Enter sorts the checkbox list around the cursor, completed
  tasks last; again, completed first.
- Tables: start a paragraph with `|` and type cells separated by `|`.
  The text stays aligned as you type; Tab and Shift+Tab move between cells
  (Tab past the end adds a row), Enter adds a row and Enter on an empty
  last row leaves the table. Right-click a cell to add or delete rows and
  columns.
- **The map.** "Map" in the right-click menu (or Ctrl+M) shows every note
  on a 2D canvas, where the file places them, with their links and labels.
  - *Moving about.* Drag to pan (the middle button pans too); the wheel
    zooms (Ctrl+= / Ctrl+- from the keyboard, about the window's centre),
    notes shrinking whole. Middle-press a paragraph in the editor to jump
    there, centred under the pointer (keep holding to pan).
  - *Editing notes.* Click into a note to type; Esc returns. Double-click
    a note to edit it in the main panel. Notes are 30% of the window wide
    and at most 80% tall (settings `note_width` and `note_height`); longer
    ones scroll (the wheel over the note you're typing in scrolls it, and
    its scrollbar shows while it's selected).
  - *Focusing on a note.* Long-click a note (hold for half a second) to
    hide every note not linked to it; it stays selected. Click empty
    space to show them all again.
  - *Hiding links.* "Hide links" in the map's right-click menu hides
    every link but the selected note's; "Show links" brings them back.
  - *Zoom levels.* Past 42.5% the map becomes an overview: each note's
    title alone, as large as fits, the selected note framed in dashes.
    Past 15%, a group overview: each group a block filled in its color
    with its name on its upper left edge, every note a solid box of its
    color, and links without their labels. Past 10%, a canvas overview:
    every note and group a solid box, with the groups' and canvases'
    names against their borders.
  - *Arranging.* In the overviews, dragging a note moves it on a grid,
    shown while you drag (onto another, they swap; the file keeps the
    arrangement). Drag a group (or any note in it) to move it with its
    notes. In the canvas overview, drag anywhere else in a canvas to move
    the whole canvas: onto another canvas's middle they change places,
    onto its left or right it goes beside it, onto its top or bottom
    above or below it. On the map, `u` or Ctrl+Z undoes the last move
    made at that zoom, between files too.
  - *Selecting.* Shift-click adds or removes a note from a selection,
    Shift-drag from empty space selects a rubber-band area, Ctrl+Alt+G
    selects every note in the group under the pointer, and Esc clears it;
    dragging, moving or deleting acts on all selected notes.
  - *Groups.* In the overview, right-click and choose +Group, then drag
    across the grid to box notes in a group (a JSON Canvas group).
    Right-click inside a group to color, name, lay out, give a border
    style or its own background, resize it, or delete it (its notes
    stay). "Resize group" keeps the box's top left corner and moves its
    bottom right with the pointer, cell by cell; click to set it (the
    notes in the new box are the group's), Esc or right-click to cancel.
    A new note linked to a note in groups goes into all of them, the
    groups growing (or a column opening beside them) when they are full.
    A group's name sits across its border at full size, whatever the zoom; click it
    to type a new one.
  - *Notes' own menu.* Right-click a note to color it, give it a border
    style (rounded, square or chamfer), resize it, or Pin it: a pinned note
    keeps where it is on screen while the map moves under it, until you
    choose Unpin (its place in the file is unchanged).
  - *The background's menu.* Right-click the background for your recent
    notes and to size the notes (six widths and six heights); +Note there
    starts a new note in the cell under the pointer, ready to type into.
    Hovering a color or size in a right-click menu previews it.
  - *Linked canvases.* Other canvas files sit round this one at every
    zoom, in a grid of canvases, each with its own background, one grid
    space past its notes (the edge moves as they do); canvases with the
    same background are parted by an inverted border. In the overviews,
    drag a note across a border to move it into that canvas's file: links
    it had to notes left behind are kept as inter-canvas links in the
    moved note's file (other apps don't see them, but the map draws them),
    and become ordinary links again if the notes meet in one file. An
    inter-canvas link is kept only in the file that made it: open the
    other file alone and it isn't shown, until that file links this one. notegraph edits
    all these files at once: click a linked canvas's note and its file
    becomes the active one, with the same editor, menus and undo, saved to
    itself; the Index lists their notes too, and a paragraph links to a
    note of another file from the same list as any note. Right-click a
    linked canvas for "Open in new window", which opens its file in a
    window of its own, or "Unlink canvas".
- Hover the gutter beside a paragraph and click `+` to link it: pick
  a page (Tab completes) and it opens expanded, linked as a whole; or type
  a new title (or nothing) and press Enter to create a new page linked to
  it. While the picker is open the source paragraph stays highlighted;
  Esc cancels. The title and empty
  paragraphs cannot be linked. Esc on a still-empty page deletes it;
  empty pages are also discarded when you leave them.
- The right panel has tabs across its top: `recent` (the notes edited
  or opened last), `linked` (the default) and, while the note is in a
  group on the map, `group` (the group's other notes). The linked tab
  lists every page linked to the note: those linked to the current
  paragraph first, then those linked to the whole note, then the rest,
  paragraph by paragraph. A tab shows up to three notes in full (sharing
  the panel, each centred on its linked paragraph), the rest as
  titlebars. Each titlebar reads `title | label`. Beside each editor the
  border takes its note's color. A `focus` link in a section's
  titlebar shows only that one (the rest as titlebars), and its
  `context` link goes back. A titlebar's `pin` link pins its note: it
  stays in full at the top of the panel whichever tab is chosen, until
  its `unpin`. Up to three notes can be pinned at a time. Click a section to edit it in place: its label
  moves to a bar at the top. Click beside a paragraph on either side to move that end
  there (the title links the whole note), or beside the linked end to
  remove the link. Clicking the main panel or Esc collapses the section.
- Log notes (+Log in the menu) take their text from a file notegraph
  creates: pick the input file with the `input file:` link (or type a
  path after it; `./` is next to the notes file). If the file's folder
  does not exist, notegraph asks before creating it. Whatever writes the
  file fills the note's current session, and editing the note writes the
  file. Deleting or moving the file ends the session and starts a new
  one; `(n) session:` picks an older session to show, or the note's
  **default contents**: text written into the file each time notegraph
  creates it (not when something overwrites it). Keep a script there
  that writes its output over its own file, run it with `sh FILE`, and
  the output becomes the session. Tick `[ ] executable?` after the time
  and the file is created executable, with a **Run** link that runs it
  (starting a new session from the default contents first, if a run
  already replaced them). Beside Run, **add shortcut** records a chord
  (press it; Esc cancels) that runs the note as Run does, from
  anywhere; each shortcut is shown after Run as a link that records
  another chord in its place, with a **delete** link. The shortcuts are
  kept in the notes file's settings (not in the note), listed there
  above the command keys with a link that opens the note and a delete
  link, and go when the note is deleted. A dashed rule separates a log
  or file note's header from its text. Untitled, a log note goes by `log: `
  and its file's name.
- File notes (+File) show and edit a text file that already exists, both
  ways, without sessions; notegraph never creates or removes the file.
- Right-click for the menu: Map, Index (pages by last edit; an untitled note by its first paragraph) and
  Checklist in its
  top row, then a section of +Note, +Log and +File splitting the menu's
  width in three, then Cut, Copy, Paste, Create new note and Create new
  linked note (titled with the selected text, when there is some),
  Delete (with confirmation), Canvas: New | Link
  (makes a new canvas file at a chosen path, or picks one, and links it
  to this one, to sit beside it on the map), Open…
  (another canvas file),
  Settings and Help (every key and mouse binding). Its color rows give the note or link under the pointer one
  of the six canvas colors: a note's shows as its border, a link's as
  its dashes beside its section and its line on the map. On the map,
  a note's, label's or group's menu holds only what is for it, with
  "Group ›" (when it is in a group) and "Map ›" rows at its end that
  expand the menus for those beside it. A right-click with a menu open
  closes it.
- If the open notes file changes on disk (another editor, a sync tool, git),
  a dialog offers Reload (discard local edits), Keep mine (the next save
  overwrites the file) or Cancel (decide later). Until you answer, or
  save with Ctrl+S, nothing autosaves over the other program's change;
  closing the window meanwhile keeps your version beside the file as
  `<name>.mine.canvas`.
- Every menu works from the keyboard: Shift+F10 (or the Menu key) opens
  it at the cursor or on the map's selected note, the arrows choose,
  Enter runs, and typing finds any command, even ones the menu does not
  show ("set" finds Settings, "red" a red swatch). Ctrl+Shift+P opens
  the command palette: every command there, one a row, to find by
  typing. Keys: F1 help, Ctrl+N new note, Ctrl+P find a note, Ctrl+T the
  last note (held and pressed again: the index list, release to open),
  Ctrl+E the note edited last (again: back), Ctrl+G the checklist (every
  checkbox in every note: Space ticks or clears the highlighted one, Enter
  opens its note there), Ctrl+M the map and back, Ctrl+= / Ctrl+- zoom the
  map in and out, Ctrl+O open a file, Ctrl+, settings, Ctrl+D the current
  paragraph as its own note linked to this one, Ctrl+Shift+D the same
  unlinked (on a heading, its whole section goes, up to the next
  heading of its level), Ctrl+Shift+L a new blank note linked to the current
  paragraph, Ctrl+Shift+N a scratch note (Esc goes back), Ctrl+Alt+G
  selects every note in the group under the pointer,
  Ctrl+R focus mode (framed in the note's color, then in the wallpaper, and back);
  menus show each command's key beside it. Any of them can be remapped in Settings
  with a `keys.*` line: click the key, press the new chord (Esc cancels,
  Backspace restores the default). An executable log note's shortcuts
  (below) run after the command keys. Scripts run with your own permissions.
- Vim keys are on by default (setting `vim`): the editors start in
  normal mode, shown by the cursor: an inverted block in normal mode, a bar in insert
  mode and a highlighted block in visual mode. Motions,
  counts, operators, visual mode and `/` search (a small regex) work in
  the main panel, the expanded section and the note typed into on the
  map. Ctrl+H/J/K/L in the editor move the cursor focus between the panels:
  vim or not.
- On the map, keys get about without the mouse: `h j k l` select the
  note that way (the arrows too, vim or not), `H J K L` pan, `w b` and
  `gg G` go through notes in grid order, `] [` round the notes linked
  to the selected one, `/` finds a note by title, `zo` switches to the
  overview and back, Enter edits the selected note in normal mode (`i`
  `a` in insert mode), `o` adds a note in the grid cell under the
  pointer, `m` then `h j k l`
  moves it, `gp` pins it, `dd` deletes it. Esc steps back a level:
  insert, normal, selected, nothing, out of the map.
- Settings are saved in the notes file (its `settings` object, holding
  only what differs from your defaults) and apply as you type in the
  Settings view. Lines like `font_size: 16` are settings (only the value
  is editable); everything else is a comment.
  There are `font_size`, `font` (click the name to pick an installed
  font), `info_font`, `info_size`, `info_style` (click it for a dialog),
  `dim_others`, `vim` and `panel_help` (click a value to switch it),
  `settings_bg` (the map's background, in the spirit of old tiled
  desktops: `starfield` (the default, a fresh stretch each time the map
  opens), `weave`, `bubbles`, `arcs`, `granite`, `static` or the old
  `stipple`, or a plain color by name or `#rrggbb`; click it to pick
  one, or use "Background…" in the map's right-click menu), `border_width`,
  `note_width` and `note_height` (the map's notes, in percent of the
  window),
  `gpu_rendering` (off by default; draws with OpenGL instead of the CPU,
  and switching it restarts the app on the same file, as it was),
  `scratch_file` (the scratch pad's file: a path, `~/` for your home, from
  the notes file's folder if relative; empty for the default),
  `scratch_group` (off by default; scratch notes go in a group of the
  file opened instead of the scratch file), eight
  theme colors and six canvas colors (`red` to `purple`), related
  settings side by side in columns. `run.*` lines are log note shortcuts
  (added from the note, not typed);
  the header links also edit your default settings (kept in
  `~/.config/notegraph/defaults.json`, for every notes file), reset to
  defaults (with confirmation), close without saving, or close.
- Text follows the desktop's font settings (hinting and subpixel order
  from fontconfig, as set by KDE) and is drawn at the display's physical
  resolution, including fractional scales.

The workspace has three crates: `crates/notegraph-core` (UI-free document
model), `crates/notegraph-gui` (winit frontend drawing into `wl_shm` buffers, binary `notegraph`)
and `crates/spanprof` (opt-in CPU profiling, compiled in only with the `profiling` feature).

## In the browser

[`web/`](web/README.md) runs notegraph itself in the browser: the same
app, compiled to WebAssembly. It opens a `.canvas` file from a GitHub
repository and commits what you change back to its branch (with a token
that can write the repository), or keeps a scratch pad in the browser.
Log and file notes work on the repository's files; log notes cannot be
run there. Once GitHub Pages is turned on for the repository, it is
published at `https://pauloday.github.io/notegraph/`.

## Docs

- [Original prompt (verbatim)](docs/PROMPT.md)
- [Design document](docs/DESIGN.md)
- [Technology options](docs/TECH_OPTIONS.md)
- [Performance and memory](docs/PERFORMANCE.md)
- [Instructions for LLM agents writing notes files](docs/AGENT_NOTES.md)
- [Working on the code (agents and contributors)](AGENTS.md)
- [In the browser](web/README.md)
