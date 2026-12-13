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

## Profiling CPU time

Build with the `profiling` feature and the `profiling` cargo profile
(release, with symbols kept):

```bash
cargo build --profile profiling --features profiling
NOTEGRAPH_FLAMEGRAPH=/tmp/flame.svg target/profiling/notegraph work.canvas
```

- **Span timings.** The event loop times each key, pointer move, wheel
  turn, click and frame, and the steps inside a frame (`frame: map`,
  `map: backdrop`, `map: notes and links`, `frame: editors`, ...) and
  after input (`after input: hover`, `after input: completion`, ...).
  A table of count, mean, worst and total per span goes to stderr every
  10 seconds while the app is busy, and for the whole run at exit.
- **Slow events.** A key, frame or other event slower than
  `NOTEGRAPH_PROFILE_SLOW_MS` (default 16) is printed as it happens,
  with the steps inside it that took longest.
- **Timing box.** The window's top right corner shows the last and the
  worst recent (2 s) time of frames, keys, pointer moves and wheel
  turns. `NOTEGRAPH_PROFILE_HUD=0` hides it.
- **Flame graph.** With `NOTEGRAPH_FLAMEGRAPH=FILE.svg`, pprof samples
  every thread at 999 Hz and writes a flame graph when the window
  closes. Open it in a browser and click to zoom.

The profiler is its own crate, `crates/spanprof`, with no notegraph
types in it: the app gives it a name, an environment variable prefix
and the spans for the timing box (`PROFILE` in `main.rs`), and calls
`span`, `tick`, `hud_lines`, `start` and `finish`. The GUI's
`profiling` feature turns on its `enabled` feature.

Without the feature, `profile::span` returns a zero-sized value with no
destructor and pprof is not linked: the release binary is byte-for-byte
the same size as without the spans. `perf record -g` (or `cargo
flamegraph --profile profiling`) also works on the `profiling` profile
without the feature. To add a span, put `let _span =
profile::span("name");` at the top of the region; names are `&'static
str`, and a span inside another is reported as one of its steps.

### Wallpapers under a zoom-and-pan stress script

`cargo test --release -p notegraph-gui bench_wallpaper_zoom_pan --
--ignored --nocapture` flings a 120-note map around for each wallpaper:
quick pans, zooming in, zooming out through the overview and back,
with the zoom point moving about the window (`stress_step` in
`view.rs`). It prints each wallpaper's first frame, mean, mean while
panning and while zooming, 95th percentile and worst frame, and how
many frames missed 60 Hz, slowest first. `BENCH_FRAMES`, `BENCH_SIZE`
(`WxH`) and `BENCH_WALLPAPERS` (comma-separated names) narrow it.
`the_stress_script_draws_with_every_kind_of_wallpaper` runs a few
frames of it for every wallpaper in the normal test run.

December 2026, 1920×1080, 160 frames, 4 cores (ms). Before: every
missing tile painted in the frame, and tiles more than one out of view
dropped. After: the 32 MB tile cache and background painting described
in *Map background* in `DESIGN.md`. *Fill-in* counts frames that showed
some tiles still in the ground color.

| Wallpaper | Mean before | Worst before | Mean after | Worst after | Fill-in after |
| --- | ---: | ---: | ---: | ---: | ---: |
| fireball | 29.4 | 282 | 4.6 | 33 | 132 |
| marble | 22.6 | 188 | 4.1 | 21 | 119 |
| lyapunov | 22.3 | 192 | 4.3 | 28 | 134 |
| agate | 21.9 | 196 | 4.6 | 20 | 118 |
| warp | 21.7 | 216 | 4.1 | 27 | 128 |
| turing | 21.5 | 204 | 4.1 | 28 | 133 |
| fizz | 19.8 | 190 | 4.1 | 20 | 115 |
| stipple | 5.3 | 15 | 4.7 | 14 | 3 |
| plain color (surface) | 4.3 | 9 | 3.4 | 7 | 0 |

The script never lets up, so the costliest wallpapers spend most of it
partly in the ground color: their background threads paint about 150
tiles a second on three cores, and a zoom step can bring in a whole
screen (40 tiles). In use, a pause of a fraction of a second fills it
in, and ground seen before shows at once from the cache.

## Where the memory goes

At 1920×1080 (MB of RSS):

| | Editor | Map | Map, 500 notes |
| --- | ---: | ---: | ---: |
| Window buffers, softbuffer (2 × 7.9) | 15.8 | 15.8 | 15.8 |
| Window buffers, `present.rs`, idle | **7.9** | **7.9** | **7.9** |
| Binary (text, mostly shared) | 2.1 | 2.1 | 2.1 |
| Shared libraries | 3.2 | 3.3 | 3.3 |
| Heap and anonymous, before | 1.6 | 4.8–6.0 | — |
| Heap and anonymous, after | **0.7** | **4.4** | 6.2 |
| Total, first profile | 23.2 | 26.5–27.7 | — |
| **Total, now** | **14.8** | **18.7** | **20.5** |

Peak heap while the map first opens: 8.1 MB before, **3.5 MB** after.

For comparison, a bare winit + softbuffer window filled with one color
takes 18.7 MB at the same size (15.8 of it the buffers): notegraph now
takes less than that empty window did. Window buffers are still the
largest part, and they scale with the window: at 3840×2160 one is
~33 MB (two were ~66 MB).

- **Window buffers.** softbuffer's Wayland backend always kept a front
  and a back buffer of the full window, both `0RGB` (4 bytes a pixel).
  `present.rs` keeps one, and a second only while frames need it.
- **Map background tiles.** 256×256 tiles kept while the map shows, one
  byte a pixel into a palette: ~40 tiles, ~2.6 MB, at 1080p for those in
  view. Tiles out of view are kept too, up to 32 MB (`MAP_KEEP_MB` in
  `backdrop.rs`), so after a lot of panning and zooming the map can hold
  that much more; it is all freed when the map closes.
- **Heap otherwise.** The document, layouts and glyph caches: ~0.5 MB for
  40 notes, ~1.5 MB for 500.
- **Shared libraries.** libc and libm (~1.8 MB) as for any program; then
  libfontconfig with libexpat, libfreetype, libpng, libz, libbz2 and
  libbrotli that it pulls in (~0.9 MB), and its caches (~0.35 MB).
  They are shared with every other program that maps them.

## Linked canvases

- **Memory.** Each canvas file linked to the open one is read whole and
  kept while the file is open, to be drawn beside it: about as much heap
  as the open file's own document for each. A linked canvas whose
  background differs from the open file's keeps its own background
  tiles while it is in view.
- **Time.** `cargo test --release -p notegraph-gui bench_map_pan --
  --ignored --nocapture` (a quick pan at 2560×1440 over 81 notes) also runs
  with a copy of its notes linked beside them: a CPU frame takes about
  5.0 ms against 3.8 ms without, the extra being the full-size layout
  that sizes each canvas's slot. A pointer move stays at 1.2 ms: the
  linked canvases' notes are laid out to keep the view in frame only
  when none of the open file's is in frame already. With no linked
  canvas, the map does no extra layout at all.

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
- **Frames are presented by the app's own `present.rs`, not
  softbuffer.** It draws into `wl_shm` buffers on winit's own Wayland
  connection, as softbuffer did, so winit still handles the window and
  input. A frame reuses a buffer the compositor has released and makes a
  second only when the shown one is still held; a spare no frame has
  needed for a second is freed. Under headless sway (pixman, which holds
  buffers longest) a window has one buffer at rest, two during a burst of
  resizes, and one again within a second or two; the blinking cursor
  alone never needs a second. 8 MB less at 1080p, ~33 MB at 4K. It adds
  no dependencies: wayland-client, rustix and memmap2 were all built for
  winit already, and the binary shrank slightly.
- **Bug found on the way:** tile ids, which the GPU renderer uses to keep
  one texture per tile, were counted per backdrop. With a group showing
  its own background, two tiles could share an id and show each other's
  texture. They now come from one process-wide counter.

CPU time is not a problem: a 1920×1080 map frame of 500 notes takes
3.7 ms at full size and 4.8 ms in the overview, layout included.

## Automatic layout

How the automatic arrangement of a notes file costs and what it buys,
measured by `cargo test -p notegraph-core bench_layout -- --ignored
--nocapture` (a debug build computing `grid::cells`,
`table_layout` and the four `grid::metrics` numbers). The packing is
linear-ish in notes and links, keeps a few per-note maps (O(n) memory
beyond the document itself) and adds no dependencies. A 500-note,
1001-link dense cluster lays out and measures in about 3 ms; the
52-note `agent-worklog.canvas` in about 0.4 ms.

Quality of the arrangement on the benchmark set (synthetic chain, star
and dense cluster, plus the repo's own .canvas files with cells
cleared), total link length / aspect ratio of the used area /
compactness, before (the tree layout) and after (connected components
packed near-square, breadth-first and snake-seated):

| Benchmark | Link length | Aspect | Compactness |
| --- | --- | --- | --- |
| chain-16 | 9 600 → 8 340 | 100 → 3.1 | 1.00 → 1.00 |
| star-17 | 29 411 → 24 909 | 3.3 → 3.9 | 0.53 → 0.85 |
| dense-40 | 191 337 → 93 868 | 4.9 → 3.5 | 0.12 → 0.95 |
| agent-reply.canvas | 19 877 → 10 644 | 15.3 → 3.1 | 0.25 → 1.00 |
| agent-worklog.canvas | 96 481 → 62 922 | 1.2 → 1.7 | 0.18 → 0.87 |
| multicanvas.canvas | 48 690 → 45 570 | 6.9 → 3.0 | 0.18 → 0.72 |
| dense-500 | 32.7 M → 5.5 M | 5.0 → 3.1 | 0.02 → 0.99 |

Overlaps stay 0 throughout. The thresholds are asserted by
`grid::tests::the_automatic_layout_meets_the_benchmark_thresholds`.

## Further options, by saving

1. **Done (see above): present the window directly instead of through
   softbuffer** (~8 MB at 1080p, ~33 MB at 4K). With smithay-client-toolkit, which winit
   already uses, the app can draw into a single `wl_shm` buffer and
   allocate a second one only while the compositor still holds the first.
   GL-composited desktops (KWin, Mutter, wlroots with GLES) copy shm
   buffers on commit and release them almost at once, so one buffer
   usually suffices. The pixman renderer keeps the shown buffer, so a
   second one is needed while drawing, but it can be freed once idle.
   Firefox's software Wayland backend works this way (n-buffering that
   reuses a buffer the compositor has released). This also enables
   redrawing only damaged regions, which saves CPU, not memory.
   It turned out winit did not need replacing: softbuffer itself only
   borrows winit's connection, and so does `present.rs`.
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
| Before (winit + softbuffer) | 23–28 MB | Two full-window buffers. |
| **Now (winit + `present.rs`)** | **15–20 MB** | One buffer at rest. |
| SCTK instead of winit too | ~0.4 MB less | A bare SCTK window measured 2.5 MB without its buffer, against 2.9 MB for bare winit + softbuffer. Not worth redoing input, IME and fractional scale by hand. |
| Terminal UI (ratatui) | ~3–5 MB for the app | The terminal draws the text, so the terminal's own memory (often 20–60 MB) has to be counted unless one is already open. No wallpapers, fonts or freeform map; the map becomes an outline. Lowest cost when run in an existing terminal. |
| FLTK (fltk-rs) | ~23 MB measured earlier | Heavier than the current GUI once both were complete. |
| Slint, software renderer | ~30 MB reported | One public report of an app going from ~135 MB with egui to ~30 MB with Slint's CPU renderer. Most of it is again the framebuffer and font caches. |
| egui, iced, GPUI (GPU) | 30–135 MB | GPU driver stacks. Ruled out. |
| GTK 4, Qt 6 | 40–80 MB typical | Toolkit and theme engine. Ruled out. |

**Recommendation:** keep the current architecture, now with `present.rs`
in place of softbuffer. What remains is mostly the one window buffer,
which any GUI needs. A terminal frontend is the way to a single-digit-MB
process, for those who already live in a terminal.

Sources: [softbuffer's Wayland backend](https://docs.rs/crate/softbuffer/0.4.8/source/src/backends/wayland/mod.rs),
[Firefox: n-buffering for the software Wayland backend](https://bugzilla.mozilla.org/show_bug.cgi?id=1708416),
[a Rust GUI from 135 MB to 30 MB by dropping the GPU](https://dev.to/trystan_sarrade/how-i-took-my-rust-gui-from-135-mb-to-30-mb-by-ditching-the-gpu-2i7d),
[Weston: RGB565 shm buffers](https://lists.freedesktop.org/archives/wayland-devel/2013-August/010460.html),
[wlroots GLES2 pixel formats](https://sources.debian.org/src/wlroots/0.19.2-1/render/gles2/pixel_format.c).
