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

## Building

notegraph targets **Wayland** (X11 is not supported for now). On
Debian/Ubuntu, install the build dependencies:

```bash
sudo apt install build-essential cmake libwayland-dev wayland-protocols libxkbcommon-dev libdbus-1-dev libegl-dev libpango1.0-dev libcairo2-dev
```

On Fedora (including atomic variants such as Bazzite, inside a
`toolbox`/`distrobox` container):

```bash
sudo dnf install gcc-c++ libstdc++-static cmake wayland-devel wayland-protocols-devel libxkbcommon-devel dbus-devel mesa-libEGL-devel pango-devel cairo-devel fontconfig-devel
```

`libstdc++-static` provides `libsupc++.a`, which fltk links statically;
without it linking fails with `unable to find library -lsupc++`.

Then build, test and run:

```bash
cargo test --workspace
cargo run --release
```

The workspace has two crates: `crates/notegraph-core` (UI-free document
model) and `crates/notegraph-gui` (FLTK frontend, binary `notegraph`).

## Docs

- [Original prompt (verbatim)](docs/PROMPT.md)
- [Design document](docs/DESIGN.md)
- [Technology options](docs/TECH_OPTIONS.md)
- [Agent workflow](AGENTS.md)
