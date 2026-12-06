# notegraph

A notepad.exe clone for Linux with higher-level organization and rendering
features — built for the absolute minimum RAM and disk usage.

- Launch into a blinking cursor; paragraphs wrap at ~90 columns with a live
  markdown preview.
- Enter finalizes a paragraph; paragraphs link directionally to pages, and
  pages carry tag-like **subjects**.
- Storage is [JSON Canvas](https://jsoncanvas.org/spec/1.0/) with extensions
  for paragraph→page links and subjects.
- The core is frontend-agnostic: GUI first (Linux/KDE), TUI and other GUI
  frontends plug into the same core.

## Docs

- [Original prompt (verbatim)](docs/PROMPT.md)
- [Design document](docs/DESIGN.md)
- [Technology options](docs/TECH_OPTIONS.md)
- [Agent workflow](AGENTS.md)
