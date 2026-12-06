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

**Option 1 (Rust + FLTK) is confirmed** as the v1 stack, targeting
**Wayland only** (X11 ignored for now; see "Display server" in
`docs/DESIGN.md`).

First measurement (basic notepad milestone: one window, custom-drawn editor,
blinking cursor; release build, headless sway, 800×600 window):

| Metric | Value |
| --- | --- |
| Binary size (stripped, LTO) | ~0.9 MB |
| RSS total | ~23 MB |
| — private heap/anon | ~6 MB |
| — shared window buffers (wl_shm) | ~5 MB |
| — file-backed shared libraries | ~13 MB |

The file-backed part is mostly cairo/pango/glib/harfbuzz/fontconfig, which a
KDE/Wayland session already has mapped in other processes. Private memory
(anon + window buffers) is ~11 MB, so the < 10 MB target is not met yet;
reducing it (fontconfig/pango caches, buffer count) is follow-up work.
