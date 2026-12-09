# Spike: more map backgrounds

Every texture is in the `settings_bg` list, so they can all be tried in the
app. The background picker lists them in named columns (nature, city,
pattern, math) beside a color column that holds every color; scrolling
the picker scrolls every column together (`background-picker.png`).

`wallpaper-swatches.png` shows each texture on the default (light) theme
and on a dark theme, with how long a 180×120-texel swatch takes to work
out in a release build. Each texel is worked out once and cached, so
panning only costs the strips newly in view. `round5-large.png` shows the
textures changed in the latest round at a larger size.

Regenerate the sheet with (`SWATCH_SIZE=1400x800` for bigger swatches):

    SWATCH_DIR=/some/dir cargo test --release -p notegraph-gui dump_swatches -- --ignored

and lay the PPMs out with any image tool.

Colors: only the theme's own colors (background, surface, border, text,
dim, info, selection, important) and fixed blends of them, never the six
canvas colors. "Dark" textures are laid on the text color and drawn in
steps toward dim, so on a dark theme they come out light; "light" ones
are laid on the surface. The `bg_default_colors` setting draws any
background in the built-in theme's colors instead.

| name | column | tone | idea |
|---|---|---|---|
| starfield | nature | dark | stars, a few bright ones with spikes |
| granite | nature | light | grains in patches |
| woodgrain | nature | light | one seamless slab, grain flowing round knots (cylinder streamlines) |
| stump | nature | light | a Voronoi mosaic of cut faces: each region filled by its own rings and pith |
| topo | nature | dark | contour lines, every fifth an index line |
| dunes | nature | light | wind ripples with crests and lee shading |
| craquelure | nature | light | crackle glaze plates with finer crazing |
| marble | nature | light | long forking veins |
| circuit | city | dark | traces in buses, vias, chips |
| metropolis | city | dark | night city from above: roofs, lamps, parks |
| maze | city | dark | a close-up, winding perfect maze per block (depth-first), joined across blocks |
| treadplate | city | light | diamond plate |
| parquet | city | light | chevron planks, each its own shade |
| terrazzo | city | light | stone chips in a pale floor |
| stipple | pattern | | the old dots |
| arcs | pattern | | the old arcs |
| truchet | pattern | dark | quieter double-line arcs |
| arcade | pattern | dark | 90s cup/arcade carpet: big squiggles, bolts, zigzags, triangles, crescents, confetti |
| fizz | pattern | dark | bubble streams, with only small gaps between them |
| linen | pattern | light | slubby plain weave |
| ripples | math | dark | interfering rings from scattered drops |
| ripples_light | math | light | the same pond on the surface |
| turing | math | dark | reaction-diffusion mazes and spots |
| turing_light | math | light | the same on the surface |
| newton | math | dark | Newton's method among scattered roots; basins with fractal borders |
| warp | math | dark | noise looked up where noise says, where noise says (three deep) |
| lyapunov | math | light | stability of a logistic map forced AB, over a folded parameter plane |
| chladni | math | light | mosaic of vibrating-plate nodal figures |
| bitfield | math | light | bits of (x xor y)·(x and y) |
| ulam | math | light | primes on a square spiral (and twin-prime partners) |
| residue | math | dark | the unthinkable one: x²+y² mod a prime draws rosettes |

Dropped after review: bubbles, weave, blueprint, static, denim, and
quasicrystal (replaced by newton). Saved settings naming one fall back to
the default background.
