# Performance and memory

Where notegraph's memory goes, what has been done about it, and what could
be done next, including other frontends. Measured December 2026.

## How it was measured

- Release build (`opt-level = "s"`, LTO, stripped), under headless sway
  (`WLR_BACKENDS=headless`, pixman renderer), the window tiled to
  1920×1080. RSS is read from `/proc/<pid>/smaps` four seconds after start
  and grouped by mapping: window buffers (`memfd:softbuffer`), the binary,
  shared libraries, heap and anonymous memory.
- Heap contents come from valgrind's massif on a build with debug info.
- Test files are generated: 40 notes of six wrapped paragraphs linked as a
  tree, opened in the editor, on the map at full size and in the overview,
  with a plain and a textured (marble) background; and the same with 500
  notes (a 355 KB file).
- Frame time: `cargo test --release -p notegraph-gui time_map_frames --
  --ignored --nocapture` draws the map of 500 notes at 1920×1080.

## Where the memory goes

At 1920×1080 (MB of RSS):

| | Editor | Map | Map, 500 notes |
| --- | ---: | ---: | ---: |
| Window buffers (2 × 7.9) | 15.8 | 15.8 | 15.8 |
| Binary (text, mostly shared) | 2.1 | 2.1 | 2.1 |
| Shared libraries | 3.2 | 3.3 | 3.3 |
| Heap and anonymous, before | 1.6 | 4.8–6.0 | — |
| Heap and anonymous, after | **0.7** | **4.4** | 6.2 |
| **Total, after** | **22.8** | **26.6** | 28.4 |

Peak heap while the map first opens: 8.1 MB before, **3.5 MB** after.

For comparison, a bare winit + softbuffer window filled with one color
takes 18.7 MB at the same size (15.8 of it the buffers). notegraph's own
share is therefore ~4 MB in the editor and ~8 MB on the map. Window
buffers are by far the largest part, and they scale with the window:
at 3840×2160 they alone are ~66 MB.

- **Window buffers.** softbuffer's Wayland backend always keeps a front
  and a back buffer of the full window, both `0RGB` (4 bytes a pixel).
- **Map background tiles.** 256×256 tiles kept while the map shows, one
  byte a pixel into a palette: ~40 tiles, ~2.6 MB, at 1080p.
- **Heap otherwise.** The document, layouts and glyph caches: ~0.5 MB for
  40 notes, ~1.5 MB for 500.
- **Shared libraries.** libc and libm (~1.8 MB) as for any program; then
  libfontconfig with libexpat, libfreetype, libpng, libz, libbz2 and
  libbrotli that it pulls in (~0.9 MB), and its caches (~0.35 MB).
  They are shared with every other program that maps them.

## What was changed

- **Tiles are kept in their palette as they are painted.** Each painting
  thread used to keep the full 32-bit pixels of every tile it painted until
  all of them were done (~5 MB for a screenful), and only then were they
  reduced to palettes. Now each thread paints into one reused buffer and
  reduces each tile at once. This cut peak heap from 8.1 to 3.5 MB, and
  the fragmentation it left behind (~1.5 MB of heap RSS).
- **Font files are memory-mapped, once each.** They used to be read whole
  into the heap, the same file again for each face that used it (the text
  and the link font, for example): ~1.2 MB. They are now mapped (memmap2,
  already built for winit), so only the parts used are paged in, as clean
  pages shared with other programs and evictable.
- **Bug found on the way:** tile ids, which the GPU renderer uses to keep
  one texture per tile, were counted per backdrop. With a group showing
  its own background, two tiles could share an id and show each other's
  texture. They now come from one process-wide counter.

CPU time is not a problem: a 1920×1080 map frame of 500 notes takes
3.7 ms at full size and 4.8 ms in the overview, layout included.

## Further options, by saving

1. **Present the window directly instead of through softbuffer** (~8 MB
   at 1080p, ~33 MB at 4K). With smithay-client-toolkit, which winit
   already uses, the app can draw into a single `wl_shm` buffer and
   allocate a second one only while the compositor still holds the first.
   GL-composited desktops (KWin, Mutter, wlroots with GLES) copy shm
   buffers on commit and release them almost at once, so one buffer
   usually suffices. The pixman renderer keeps the shown buffer, so a
   second one is needed while drawing, but it can be freed once idle.
   Firefox's software Wayland backend works this way (n-buffering that
   reuses a buffer the compositor has released). This also enables
   redrawing only damaged regions, which saves CPU, not memory.
2. **16-bit buffers** (`wl_shm` RGB565, ~4 MB at 1080p on top of the
   above). Only ARGB8888 and XRGB8888 are guaranteed by the protocol;
   Weston and wlroots support RGB565, KWin and Mutter were not
   confirmed. Text antialiasing and the textures would visibly band.
   Not recommended.
3. **4-bit tiles** for backgrounds of 16 colors or fewer (stipple and
   most textures): halves the tiles' ~2.6 MB.
4. **Asking fontconfig through `fc-match`/`fc-list` instead of the
   library** (~1.2 MB of RSS: ~0.9 MB of libraries, its caches and
   ~0.3 MB of heap). The libraries are shared with nearly every desktop
   program, so the saving to the system is small. Not worth it.
5. **Smaller binary.** It grew from 1.6 to 2.3 MB with the map, wallpapers
   and GPU path. Its pages are shared and clean, so it matters less than
   private memory.

## Other frontends

The core is UI-free, so any of these could sit beside the current GUI.
Earlier measurements (FLTK, Slint, Gio, egui/iced) are in
`docs/TECH_OPTIONS.md`.

| Frontend | Expected RSS at 1080p | Notes |
| --- | --- | --- |
| Current (winit + softbuffer) | 23–28 MB | Two full-window buffers. |
| **SCTK + own `wl_shm` buffers** | **~15–20 MB** | Same drawing code; replaces winit's event loop and softbuffer. A bare SCTK window measured 2.5 MB without its buffer, against 2.9 MB for bare winit + softbuffer, so winit itself costs little: the saving is the second buffer. Most engineering (keyboard repeat, IME, pointer, clipboard and fractional scale, now from winit, would be done by hand). |
| Terminal UI (ratatui) | ~3–5 MB for the app | The terminal draws the text, so the terminal's own memory (often 20–60 MB) has to be counted unless one is already open. No wallpapers, fonts or freeform map; the map becomes an outline. Lowest cost when run in an existing terminal. |
| FLTK (fltk-rs) | ~23 MB measured earlier | Heavier than the current GUI once both were complete. |
| Slint, software renderer | ~30 MB reported | One public report of an app going from ~135 MB with egui to ~30 MB with Slint's CPU renderer. Most of it is again the framebuffer and font caches. |
| egui, iced, GPUI (GPU) | 30–135 MB | GPU driver stacks. Ruled out. |
| GTK 4, Qt 6 | 40–80 MB typical | Toolkit and theme engine. Ruled out. |

**Recommendation:** keep the current architecture. If memory is to go
lower, replace softbuffer (and then winit) with a small presentation layer
on smithay-client-toolkit that keeps a single buffer when the compositor
allows it. A terminal frontend is the way to a single-digit-MB process,
for those who already live in a terminal.

Sources: [softbuffer's Wayland backend](https://docs.rs/crate/softbuffer/0.4.8/source/src/backends/wayland/mod.rs),
[Firefox: n-buffering for the software Wayland backend](https://bugzilla.mozilla.org/show_bug.cgi?id=1708416),
[a Rust GUI from 135 MB to 30 MB by dropping the GPU](https://dev.to/trystan_sarrade/how-i-took-my-rust-gui-from-135-mb-to-30-mb-by-ditching-the-gpu-2i7d),
[Weston: RGB565 shm buffers](https://lists.freedesktop.org/archives/wayland-devel/2013-August/010460.html),
[wlroots GLES2 pixel formats](https://sources.debian.org/src/wlroots/0.19.2-1/render/gles2/pixel_format.c).
