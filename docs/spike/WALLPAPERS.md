# Spike: twenty more map backgrounds

Every texture is in the `settings_bg` list, so they can all be tried in the
app. `wallpaper-swatches.png` shows each on the default (light) theme and
on a dark theme, with how long a 180×120-texel swatch takes to work out in
a release build (each texel is worked out once and cached, so panning only
costs the strips newly in view).

Regenerate the sheet with:

    SWATCH_DIR=/some/dir cargo test --release -p notegraph-gui dump_swatches -- --ignored

and lay the PPMs out with any image tool.

Colors: only the theme's own colors (background, surface, border, text,
dim, info, selection, important) and fixed blends of them, never the six
canvas colors. "Dark" textures are laid on the text color and drawn in
steps toward dim, so on a dark theme they come out light; "light" ones
are laid on the surface.

| name | kind | idea |
|---|---|---|
| woodgrain | nature, dark | staggered boards, growth rings, knots, rays |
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
| quasicrystal | crazy-subtle, dark | five plane waves, tenfold order, never repeats |
| turing | crazy-subtle, dark | reaction-diffusion mazes and spots |
| residue | the unthinkable one | x²+y² mod a prime: number theory draws rosettes |

Eight more, one per kind, on `vibe/wallpapers-8cb397`:

| name | kind | idea |
|---|---|---|
| agate | nature, light | wavy closed bands round wandering centres |
| cobbles | city, light | rounded stones in dark mortar, lit from above |
| tartan | textile, light | twill-woven plaid bands with info and important pinstripes |
| gears | machine, light | toothed gears meshed on a bare plate |
| synthwave | 90s, dark | striped sun and perspective grid, fixed in the world |
| fireflies | dark | warm glowing specks with wide halos in swarms |
| moire | crazy-subtle, dark | two gratings a few degrees apart beating into fringes |
| ulam | the unthinkable one | primes lit on the Ulam spiral, a Fermat test per texel |

Nine more whose only color is a quiet accent of `info` and/or `important`
(a test keeps their accent share between 0.4% and 12% of texels):

| name | accent | idea |
|---|---|---|
| aurora | info | swaying curtains of light on a night sky |
| sprinkles | info | sparse one-texel dashes on the surface |
| signal | info | sonar rings from scattered sources |
| embers | important | sparks drifting up on a night ground |
| berries | important | stems with clusters of berries |
| poppies | important | sparse poppy heads in a pale field |
| neon | both | the odd glowing shop sign |
| sunset | both | a thin glow band under a faint sky |
| holly | both | leaf sprigs with berries |

Four intricate floral ornate ones:

| name | kind | idea |
|---|---|---|
| damask | light | classic mirrored motif: eight-petal flower, ring, corner sprigs |
| briar | light | scrolling sine vines with alternating leaves and blossoms |
| posy | light | scattered double-petalled blossoms with leaf pairs |
| mandala | dark | radial medallion per tile: petal rings, dots, heart |

And lightning and color:

| name | kind | idea |
|---|---|---|
| storm | dark, info | fractal midpoint-displacement bolts glowing on a night sky |
| fulgurite | light | the same fractal bolts as dark cracks in a pale surface |
| mosaic | light, every color | voronoi tiles in all eight base theme colors, in dark grout |

`briar`'s leaves grew more varied: per-leaf size, angle and lean, a vein,
tendril curls and buds along the stem.

Ported from `spike/wallpapers` round 5 (without its light-ground variants
and default-colors toggle):

| name | kind | idea |
|---|---|---|
| stump | nature, light | Voronoi parcels filled with each tree's wobbling growth rings |
| maze | pattern, dark | perfect mazes carved per block, opened into their neighbours |
| newton | math, dark | Newton's-method basins, fractal lace at their borders |
| warp | math, dark | triple-warped noise drawn as contours |
| lyapunov | math, light | logistic-map Lyapunov exponents, chaos vs. calm spurs |
| chladni | math, light | vibrating-plate nodal lines in a mosaic of plates |
| bitfield | math, light | bitwise arithmetic of the coordinates |

Granite was also changed: bigger patches of grains, sparser between them,
fewer selection flecks.
