# Spike: twenty-eight more map backgrounds

Every texture is in the `settings_bg` list, so they can all be tried in the
app. `wallpaper-swatches.png` shows each on the default (light) theme and
on a dark theme, with how long a 180×120-texel swatch takes to work out in
a release build (each texel is worked out once and cached, so panning only
costs the strips newly in view).

Regenerate the sheet with (`SWATCH_SIZE=1400x800` for bigger swatches):

    SWATCH_DIR=/some/dir cargo test --release -p notegraph-gui dump_swatches -- --ignored

and lay the PPMs out with any image tool.

Colors: only the theme's own colors (background, surface, border, text,
dim, info, selection, important) and fixed blends of them, never the six
canvas colors. "Dark" textures are laid on the text color and drawn in
steps toward dim, so on a dark theme they come out light; "light" ones
are laid on the surface.

| name | kind | idea |
|---|---|---|
| woodgrain | nature, dark | one seamless slab, grain flowing round knots (cylinder streamlines) |
| stump | nature, dark | a felled tree's cut face per ~screen: rings, off-centre pith, checks, bark, ground |
| topo | nature, dark | contour lines, every fifth an index line |
| dunes | nature, light | wind ripples with crests and lee shading |
| craquelure | nature, light | crackle glaze plates with finer crazing |
| marble | nature, light | long forking veins |
| terrazzo | city, light | stone chips in a pale floor |
| parquet | city, light | chevron planks, each its own shade |
| linen | textile, light | slubby plain weave |
| denim | textile, dark/info | 3/1 twill, faded where worn |
| circuit | machine, dark | traces in buses, vias, chips |
| metropolis | city, dark | night city from above: roofs, lamps, parks |
| blueprint | machine, info | drafting grid with circles and frames |
| treadplate | machine, light | diamond plate |
| arcade | 90s, dark | cup/arcade-carpet squiggles and triangles |
| fizz | dark | bubble streams (a keepable bubbles?) |
| truchet | dark | quieter double-line arcs (a better arcs?) |
| ripples | crazy-subtle, dark | interfering rings from scattered drops |
| ripples_light | crazy-subtle, light | the same pond on the surface |
| turing | crazy-subtle, dark | reaction-diffusion mazes and spots |
| residue | the unthinkable one | x²+y² mod a prime: number theory draws rosettes |
| maze | generated, dark | a perfect maze per block, by recursive division, worked out per texel |
| newton | fractal, dark | Newton's method among scattered roots; basins with fractal borders |
| warp | complex, dark | noise looked up where noise says, where noise says (three deep) |
| lyapunov | complex, dark | stability of a logistic map forced AB, over a folded parameter plane |
| chladni | complex, dark | mosaic of vibrating-plate nodal figures |
| bitfield | complex, dark | bits of (x xor y)·(x and y) |
| ulam | complex, dark | primes on a square spiral (and twin-prime partners) |

Granite was also changed: bigger patches of grains, sparser between them,
fewer selection flecks.
