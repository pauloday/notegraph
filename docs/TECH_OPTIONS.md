# Technology Options

Constraint that decides everything: **minimal RAM** (target < 10 MB, stretch
< 3 MB), minimal disk, no GPU rendering, Linux/KDE first, but the stack must
make Windows/macOS/TUI/Qt/GTK frontends possible later. Rust or Go preferred
over C/C++.

## Option 1 — Rust + FLTK (fltk-rs)

- **Stack**: Rust core + [fltk-rs](https://github.com/fltk-rs/fltk-rs)
  bindings to FLTK (C++ toolkit, software rendering, X11/Wayland/Windows/macOS).
- **RAM**: measured ~6 MB RSS for a plain window (FLTK 1.3); hello-world
  binary ~1.1 MB. Comfortably inside the < 10 MB target, close to the 3 MB
  stretch goal once the editor is in.
- **Pros**: mature, stable, truly lightweight, cross-platform including
  Wayland, static linking keeps disk tiny, rich enough widget set
  (Fl_Multiline_Input etc.) for a text editor.
- **Cons**: non-native look (not KDE-styled); Rust text editing widgets are
  basic, so the custom editor (wrap, paragraphs, markdown preview) is
  hand-rolled on top.
- **TUI**: core stays UI-free; add ratatui later.

## Option 2 — Rust + Slint (winit backend, software renderer)

- **Stack**: Rust core + [Slint](https://slint.dev) with the winit backend
  and the CPU software renderer (no skia/GPU).
- **RAM**: Slint runtime itself < 300 KiB; a full desktop process with the
  software renderer measured ~30 MB RSS (driver/allocator overhead), runtime
  portion far smaller. Likely lands at the top of, not under, the 10 MB
  target on a full desktop session.
- **Pros**: declarative `.slint` UI, reactive properties, excellent
  cross-platform story (Linux/Windows/macOS), polished text rendering,
  actively maintained, Rust-native.
- **Cons**: heavier than FLTK for a desktop process; custom text-editor
  behavior still needs custom widget work; software renderer redraw cost for
  a live markdown preview needs measuring.

## Option 3 — Rust + winit + softbuffer + tiny-skia + cosmic-text (hand-rolled)

- **Stack**: Rust core + [winit](https://github.com/rust-windowing/winit)
  for windowing/input, [softbuffer](https://github.com/rust-windowing/softbuffer)
  for zero-copy CPU framebuffer presentation, [tiny-skia](https://github.com/linebender/tiny-skia)
  (or raqote) for 2D drawing, [cosmic-text](https://github.com/linebender/cosmic-text)
  for shaping/rendering text.
- **RAM**: pure CPU pipeline, no GPU stack; a minimal window + text app can
  run in single-digit MB RSS. Best shot at the < 3 MB stretch goal.
- **Pros**: absolute minimum RAM and disk; total control over editor
  rendering (wrapping, paragraph blocks, markdown preview) which this app
  needs anyway; winit gives Windows/macOS/Wayland/X11 for free.
- **Cons**: most engineering effort — you build widgets, hit-testing,
  scrolling, and the blinking cursor yourself. Maintenance burden of a
  bespoke UI layer.

## Option 4 — Go + Gio (gioui.org)

- **Stack**: pure-Go core + [Gio](https://gioui.org) immediate-mode GUI.
- **RAM**: Gio's desktop renderer is GPU-based (OpenGL ES / D3D11, moving to
  piet-gpu compute shaders); a sample Gio app measured ~85 MB RSS. **Fails
  the < 10 MB target** on desktop despite being a single static binary.
- **Pros**: one language for core and GUI, excellent portability, great text
  handling, single small binary.
- **Cons**: GPU-dependent renderer contradicts the no-GPU constraint; RAM
  target missed by an order of magnitude.

## Option 5 — Rust + egui / iced (GPU immediate/retained mode)

- Both render via wgpu; even minimal apps pull in the full GPU/driver stack
  (measured 30–135 MB RSS depending on app). **Ruled out** by the no-GPU /
  < 10 MB constraint. Listed for completeness.

## Recommendation

**Option 1 (Rust + FLTK)** as the primary GUI for v1: it is the only mature
option already proven at ~6 MB RSS on a plain window, with software
rendering and cross-platform support, leaving headroom for markdown parsing
inside 10 MB. Keep the core UI-free so **Option 3** (hand-rolled
winit/softbuffer) remains a drop-in alternative frontend if FLTK's look or
widget limits bite, and the same core drives a future ratatui TUI.

## Decision

**Option 3 (Rust + winit + softbuffer, hand-rolled rendering) is the v1
stack**, targeting **Wayland only** (X11 ignored for now; see "Display
server" in `docs/DESIGN.md`). Option 1 (FLTK) was built first and measured;
option 3 replaced it after the comparison below roughly halved RSS and
removed every build-time system dependency.

## Option 1 vs option 3 measurements

The same notepad milestone rebuilt without FLTK, to compare against option 1.
Deviations from option 3 as listed above, both for RAM:

- **ab_glyph** instead of cosmic-text. cosmic-text indexes every installed
  font and brings a full shaping stack; ab_glyph parses one font lazily.
  Complex-script shaping and font fallback are not available yet.
  ab_glyph has no hinting or LCD filtering, so the app adds what the
  desktop asks for itself (x-height snapping, FreeType's LCD filter; see
  "Text rendering" in `DESIGN.md`) instead of linking FreeType, which
  would need build-time system headers.
- **No tiny-skia**: filled rectangles and glyph-mask blending are a few
  lines of code (`canvas.rs`).

Measured under identical conditions (release build, headless sway,
window tiled to 1024×768):

| Metric | FLTK (option 1) | winit + softbuffer (option 3) |
| --- | --- | --- |
| Binary size (stripped, LTO) | ~0.9 MB | ~1.5 MB |
| RSS total | ~23.4 MB | ~12.9 MB |
| — private heap/anon | ~5.7 MB | ~1.7 MB |
| — window buffers (wl_shm) | ~4.9 MB | ~6.1 MB |
| — file-backed shared libraries | ~12.7 MB | ~5.0 MB |
| Build-time system packages | C++ toolchain, cmake, wayland/pango/cairo `-dev` | none (Rust + linker) |

Private memory (anon + window buffers) is ~7.8 MB for option 3 against
~10.6 MB for FLTK, inside the < 10 MB target. Most of what remains is the
two full-window framebuffers, which scale with window size; drawing only
damaged regions into a single buffer is the next lever.

With the full v1 editor (three pages, two editors and the index on screen)
RSS stays at ~13.2 MB (~1.9 MB private heap); the binary is ~1.6 MB with
serde_json added for the file format.

## Optional GPU rendering

Requested after v1: an opt-in `gpu_rendering` setting, off by default,
that replays the CPU renderer's draws with OpenGL ES 2.0 (glutin with only
its EGL/Wayland backend, plus glow). It does not change the decision
above: the CPU path is still the default, and the GPU libraries are
dlopened only when the setting is on, so they cost ~100 KB of binary and
nothing at runtime otherwise. wgpu was not used: it would bring a far
larger dependency tree and binary for what is a handful of textured
quads.

## Later measurements

A memory profile of the finished app, the changes it led to and a survey
of lower-RAM frontends are in `docs/PERFORMANCE.md`.
