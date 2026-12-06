# notegraph

A notepad.exe clone for Linux with higher-level organization and rendering
features — built for the absolute minimum RAM and disk usage.

- Launch into a blinking cursor; paragraphs wrap at ~90 columns with a live
  markdown preview.
- Paragraphs link directionally to pages, and pages carry tag-like
  **subjects**.
- Storage is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with extensions
  for paragraph→page links and subjects.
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
```

Notes are kept in FILE (a [JSON Canvas](https://jsoncanvas.org/spec/1.0/)
file, created if missing), by default
`$XDG_DATA_HOME/notegraph/notes.canvas`. They autosave as you type.

- The first line of a page is its title; each Enter starts a new paragraph.
  Editing works like any text editor: click, drag or Shift+arrows to
  select, Ctrl+A/C/X/V, Ctrl+S saves immediately.
- The "link" beside a paragraph creates a new page linked from it; a
  paragraph can link to any number of pages.
- The middle column lists the paragraphs that link to the current page,
  with their context; click one to edit that page in place.
- The right column lists every other page; click one to open it. Empty
  pages are discarded when you leave them.
- Right-click for the menu: Cut, Copy, Paste, Add subject…, Delete
  (with confirmation), Open… (another
  canvas file), Settings, and the page's subjects (click one to open its
  page). Add subject… suggests subjects used elsewhere: type to search,
  Tab to complete, Enter to add.
- Settings live in `$XDG_CONFIG_HOME/notegraph/settings.toml` and apply as
  you type in the Settings editor. Lines like `$font_size = 16` are
  settings (only the value is editable); everything else is a comment.
  There are `font_size`, `font` (click the name to pick an installed
  font), `link_font`, `link_size`, `link_style` (bold, italic, underline
  or plain) and nine colors. The header links reset to defaults (with
  confirmation), close without saving, or close.
- Text follows the desktop's font settings (hinting and subpixel order
  from fontconfig, as set by KDE) and is drawn at the display's physical
  resolution, including fractional scales.

The workspace has two crates: `crates/notegraph-core` (UI-free document
model) and `crates/notegraph-gui` (winit + softbuffer frontend, binary `notegraph`).

## Docs

- [Original prompt (verbatim)](docs/PROMPT.md)
- [Design document](docs/DESIGN.md)
- [Technology options](docs/TECH_OPTIONS.md)
- [Agent workflow](AGENTS.md)
