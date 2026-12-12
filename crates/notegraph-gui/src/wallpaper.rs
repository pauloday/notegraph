//! The map's background textures, after the tiled desktop wallpapers of
//! old: each a simple pattern (weave, bubbles, arcs, stars,
//! speckles, snow) with enough randomness from a hash of where it
//! is that it never visibly repeats. They are drawn on a grid of texels
//! (a logical pixel each, so chunky on dense displays) fixed to the
//! canvas, mostly in the theme's own colors:
//! mostly its surface, background and border, with ordered dithering for
//! the tones between; the starfield's sky is the text color, and granite
//! and static fleck in a little selection and info.

use notegraph_core::settings::{Lightness, Wallpaper};
use notegraph_core::Theme;

use crate::canvas::Canvas;

mod extra;

/// Side of a weave square, in texels.
const WEAVE_CELL: i64 = 15;
/// Width of a woven strand, gap included, in texels.
const WEAVE_STRAND: i64 = 5;
/// Spacing of the bubbles, in texels.
const BUBBLE_SPACING: f32 = 30.0;
/// Side of an arc tile, in texels.
const ARC_TILE: i64 = 14;
/// Size of the starfield's dim clouds' noise, in texels: the larger, the
/// further their clouds spread.
const CLOUD_SCALE: f32 = 140.0;

/// Side of the starfield's cells, each with at most one bright star.
const STAR_CELL: i64 = 30;

/// The tones a texture is drawn in, as indices into [`colors`]: the
/// background, surface and border colors, then the text, dim, info,
/// selection and important colors, then blends of them: steps from the
/// text toward the dim color, the surface toward the border, and the text
/// tinted toward info, selection and important. Only ever the theme's own
/// colors and mixes of them, never the canvas colors.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tones {
    pub light: u8,
    pub base: u8,
    pub dark: u8,
    pub ink: u8,
    pub faint: u8,
    pub info: u8,
    pub selection: u8,
    #[allow(dead_code)]
    pub important: u8,
    /// The text a little, more and about halfway toward the dim color.
    pub ink1: u8,
    pub ink2: u8,
    pub ink3: u8,
    /// Halfway from the surface to the border color.
    pub mid: u8,
    /// The border a third of the way toward the dim color.
    pub deep: u8,
    /// The text tinted toward info (twice as much for `ink_info2`),
    /// selection and important.
    pub ink_info: u8,
    pub ink_info2: u8,
    pub ink_sel: u8,
    pub ink_imp: u8,
}

pub(crate) const TONES: Tones = Tones {
    light: 0,
    base: 1,
    dark: 2,
    ink: 3,
    faint: 4,
    info: 5,
    selection: 6,
    important: 7,
    ink1: 8,
    ink2: 9,
    ink3: 10,
    mid: 11,
    deep: 12,
    ink_info: 13,
    ink_info2: 14,
    ink_sel: 15,
    ink_imp: 16,
};

/// How many tones there are: the theme's colors and blends of them, then
/// the six canvas preset colors (`"red"` to `"purple"`).
pub(crate) const TONE_COUNT: usize = 23;

/// Every tone's index, for textures that pick a color at random.
pub(crate) const ALL_TONES: [u8; TONE_COUNT] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
];

/// `a` mixed `amount` of the way toward `b`.
fn mix(a: u32, b: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xff) as f32, ((b >> shift) & 0xff) as f32);
        ((x + (y - x) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The theme's colors for [`TONES`], in index order.
fn colors(theme: &Theme) -> [u32; TONE_COUNT] {
    let (text, dim) = (theme.text.0, theme.dim.0);
    let mut colors = [
        theme.background.0,
        theme.surface.0,
        theme.border.0,
        text,
        dim,
        theme.info.0,
        theme.selection.0,
        theme.important.0,
        mix(text, dim, 0.12),
        mix(text, dim, 0.25),
        mix(text, dim, 0.45),
        mix(theme.surface.0, theme.border.0, 0.5),
        mix(theme.border.0, dim, 0.35),
        // The text's tints, filled in below.
        text,
        text,
        text,
        text,
        theme.canvas[0].0,
        theme.canvas[1].0,
        theme.canvas[2].0,
        theme.canvas[3].0,
        theme.canvas[4].0,
        theme.canvas[5].0,
    ];
    for (tone, accent, amount) in tints(theme) {
        colors[tone as usize] = mix(text, accent, amount);
    }
    colors
}

/// A texture: the tone of texel (`x`, `y`).
pub(crate) type Shade = fn(i64, i64, &Tones) -> u8;

/// The tones of a texture over a rectangle of texels, kept between
/// frames so panning only works out the texels newly in view.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    wallpaper: Option<Wallpaper>,
    /// How far the pattern is offset, in texels.
    shift: (i64, i64),
    /// The first texel column and row held, and how many of each.
    x: i64,
    y: i64,
    columns: usize,
    rows: usize,
    tones: Vec<u8>,
    /// A buffer kept for reuse, so panning does not free and reallocate
    /// a screen-sized one every time.
    spare: Vec<u8>,
}

impl Cache {
    /// The tone of texel (`x`, `y`), which must be held.
    fn get(&self, x: i64, y: i64) -> u8 {
        self.tones[(y - self.y) as usize * self.columns + (x - self.x) as usize]
    }

    fn holds(&self, x: i64, y: i64) -> bool {
        (self.x..self.x + self.columns as i64).contains(&x)
            && (self.y..self.y + self.rows as i64).contains(&y)
    }

    /// Makes the cache hold `columns`×`rows` texels of `wallpaper` from
    /// (`x`, `y`), keeping what it already holds of them.
    fn cover(
        &mut self,
        (wallpaper, shift): (Wallpaper, (i64, i64)),
        shade: Shade,
        (x, y): (i64, i64),
        (columns, rows): (usize, usize),
    ) {
        let same = self.wallpaper == Some(wallpaper) && self.shift == shift;
        if same && (x, y, columns, rows) == (self.x, self.y, self.columns, self.rows) {
            return;
        }
        // Build into the spare buffer, so the held tones stay readable
        // while the new ones are worked out, and the allocation is reused
        // from pan to pan instead of freed and reallocated each time.
        let mut tones = std::mem::take(&mut self.spare);
        tones.clear();
        tones.reserve(columns * rows);
        for ty in y..y + rows as i64 {
            for tx in x..x + columns as i64 {
                tones.push(if same && self.holds(tx, ty) {
                    self.get(tx, ty)
                } else {
                    shade(tx + shift.0, ty + shift.1, &TONES)
                });
            }
        }
        self.spare = std::mem::replace(&mut self.tones, tones);
        self.wallpaper = Some(wallpaper);
        self.shift = shift;
        self.x = x;
        self.y = y;
        self.columns = columns;
        self.rows = rows;
    }
}

/// Paints the canvas in `wallpaper` (a plain color, or a texture other
/// than stipple, which the graph draws itself), in texels of `texel` pixels laid from `origin`, the
/// pattern offset by `shift` texels, through `cache`.
pub fn draw(
    canvas: &mut Canvas,
    cache: &mut Cache,
    wallpaper: Wallpaper,
    theme: &Theme,
    texel: i32,
    (origin, shift): ((f32, f32), (i64, i64)),
) {
    let shade: Shade = match wallpaper.base() {
        Wallpaper::Weave => weave,
        Wallpaper::Bubbles => bubbles,
        Wallpaper::Arcs => arcs,
        Wallpaper::Starfield => starfield,
        Wallpaper::Granite => granite,
        Wallpaper::Stipple => return,
        Wallpaper::Solid(fill) => return canvas.clear(fill.color(theme).0),
        other => match extra::shade(other) {
            Some(shade) => shade,
            None => return,
        },
    };
    let mut colors = colors(theme);
    if let Some(lightness) = wallpaper.lightness() {
        if needs_swap(shade, lightness, theme) {
            swap_grounds(&mut colors, theme);
        }
    }
    let origin = (origin.0.round() as i32, origin.1.round() as i32);
    let size = texel.max(1) as i64;
    let (width, height) = canvas.size();
    // The texels the window shows, partly or wholly.
    let first = |o: i32| (-(o as i64)).div_euclid(size);
    let last = |pixels: usize, o: i32| (pixels as i64 - 1 - o as i64).div_euclid(size);
    let (x, y) = (first(origin.0), first(origin.1));
    let columns = (last(width, origin.0) - x + 1) as usize;
    let rows = (last(height, origin.1) - y + 1) as usize;
    cache.cover((wallpaper, shift), shade, (x, y), (columns, rows));
    canvas.fill_texels(texel, origin, |tx, ty| colors[cache.get(tx, ty) as usize]);
}

/// The pairs of tones a texture's light and dark versions trade: each
/// tone drawn on the surface with the one that plays its part on the
/// text, from the ground itself out to the strongest contrast.
const GROUND_PAIRS: [(u8, u8); 5] = [
    (TONES.base, TONES.ink),
    (TONES.light, TONES.ink1),
    (TONES.mid, TONES.ink2),
    (TONES.dark, TONES.ink3),
    (TONES.deep, TONES.faint),
];

/// Trades the surface-side tones in `colors` for the text-side ones and
/// back, which turns a texture laid on the surface into one laid on the
/// text, and the other way round; the text's tints toward the accent
/// colors become the surface's, so they keep to the ground they are on.
fn swap_grounds(colors: &mut [u32; TONE_COUNT], theme: &Theme) {
    for (a, b) in GROUND_PAIRS {
        colors.swap(a as usize, b as usize);
    }
    let surface = theme.surface.0;
    for (tone, accent, amount) in tints(theme) {
        colors[tone as usize] = mix(surface, accent, amount);
    }
}

/// The text's tints: each tone, the accent color it leans to and how far.
fn tints(theme: &Theme) -> [(u8, u32, f32); 4] {
    [
        (TONES.ink_info, theme.info.0, 0.3),
        (TONES.ink_info2, theme.info.0, 0.5),
        (TONES.ink_sel, theme.selection.0, 0.25),
        (TONES.ink_imp, theme.important.0, 0.35),
    ]
}

/// Whether `shade` is laid on the text color rather than the surface:
/// whether more of a sample of it is in text-side tones.
fn on_text(shade: Shade) -> bool {
    let mut text_side = 0i32;
    for j in 0..20 {
        for i in 0..20 {
            let tone = shade(i * 7 + 3, j * 7 + 1, &TONES);
            if GROUND_PAIRS.iter().any(|(_, b)| *b == tone) {
                text_side += 1;
            } else if GROUND_PAIRS.iter().any(|(a, _)| *a == tone) {
                text_side -= 1;
            }
        }
    }
    text_side > 0
}

/// How light a color looks, 0 to 1.
fn luminance(color: u32) -> f32 {
    let channel = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.0;
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// Whether `shade` must trade its grounds to come out in its `lightness`
/// version in `theme`: whether the ground it is laid on (the surface or
/// the text) is not the lighter or darker of the two as asked.
fn needs_swap(shade: Shade, lightness: Lightness, theme: &Theme) -> bool {
    let (surface, text) = (luminance(theme.surface.0), luminance(theme.text.0));
    let ground_lighter = if on_text(shade) {
        text > surface
    } else {
        surface >= text
    };
    ground_lighter != (lightness == Lightness::Light)
}

/// Basket weave: squares of three strands, across and down in turn,
/// each strand lit along one edge and shaded at its ends where it passes
/// under the next square, and mottled by its own random amount, like
/// straw.
fn weave(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(WEAVE_CELL), y.div_euclid(WEAVE_CELL));
    let across = (cx + cy) & 1 == 0;
    let (lx, ly) = (x.rem_euclid(WEAVE_CELL), y.rem_euclid(WEAVE_CELL));
    // Position across the strands and along them.
    let (a, b) = if across { (ly, lx) } else { (lx, ly) };
    let strand = a / WEAVE_STRAND;
    match a % WEAVE_STRAND {
        0 => return t.dark,
        1 => return t.light,
        _ => {}
    }
    let threshold = bayer(x, y);
    let end = b.min(WEAVE_CELL - 1 - b);
    if end == 0 && threshold < 0.5 {
        return t.dark;
    }
    let h = hash(cx * 3 + strand, cy);
    let mottle = unit(h) * 0.3;
    if threshold < mottle {
        t.light
    } else if unit(hash(x, y)) < 0.015 {
        t.dark
    } else {
        t.base
    }
}

/// Bubbles: about half the grid squares hold one, of a random size,
/// ringed in the border color with a light rim and highlight up and left.
fn bubbles(x: i64, y: i64, t: &Tones) -> u8 {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let s = BUBBLE_SPACING;
    let (gx, gy) = ((p.0 / s).floor() as i64, (p.1 / s).floor() as i64);
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0x2b, j);
            if unit(h) > 0.55 {
                continue;
            }
            let r = 3.0 + 10.0 * unit(h >> 16).powi(3);
            let c = (
                (i as f32 + 0.5) * s + (unit(h >> 32) - 0.5) * (s - 2.0 * r),
                (j as f32 + 0.5) * s + (unit(h >> 44) - 0.5) * (s - 2.0 * r),
            );
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let d = (dx * dx + dy * dy).sqrt();
            if d > r + 0.7 {
                continue;
            }
            // Up and left of the centre is towards the light.
            let toward = -(dx + dy) / (d.max(1e-3) * std::f32::consts::SQRT_2);
            if (d - r).abs() < 0.7 {
                return if toward > 0.35 { t.light } else { t.dark };
            }
            let spot = (r * 0.18).max(0.8);
            let (sx, sy) = (dx + 0.45 * r, dy + 0.45 * r);
            if sx * sx + sy * sy < spot * spot {
                return t.light;
            }
            return t.base;
        }
    }
    t.base
}

/// Arcs: square tiles each holding two quarter circles about opposite
/// corners, turned at random, so the arcs join into winding lines; each
/// is a groove with a lit edge beside it. The lines part the plane into
/// two kinds of region, and every other one is shaded in, so the winding
/// shapes read as ribbons.
fn arcs(x: i64, y: i64, t: &Tones) -> u8 {
    let (tx, ty) = (x.div_euclid(ARC_TILE), y.div_euclid(ARC_TILE));
    let (mut lx, ly) = (x.rem_euclid(ARC_TILE), y.rem_euclid(ARC_TILE));
    let flipped = hash(tx ^ 0x91, ty) & 1 == 0;
    if flipped {
        lx = ARC_TILE - 1 - lx;
    }
    let size = ARC_TILE as f32;
    let (px, py) = (lx as f32 + 0.5, ly as f32 + 0.5);
    let radius = size / 2.0;
    let d1 = (px * px + py * py).sqrt() - radius;
    let d2 = ((size - px).powi(2) + (size - py).powi(2)).sqrt() - radius;
    for d in [d1, d2] {
        if d.abs() < 0.6 {
            return t.dark;
        }
    }
    for d in [d1, d2] {
        if (d - 1.1).abs() < 0.5 {
            return t.light;
        }
    }
    // Every region holds tile corners of one parity only (a corner
    // region holds one, the band between the arcs the other two), so the
    // parity of the corners a texel's region holds colors the plane in
    // two.
    let between = d1 >= 0.0 && d2 >= 0.0;
    let parity = (tx + ty + i64::from(flipped) + i64::from(between)) & 1;
    if parity == 0 {
        pick_two(x, y, 0.5, t.base, t.mid)
    } else {
        t.base
    }
}

/// `a` or `b`, ordered-dithered so `level` (0 to 1) of texels are `b`.
fn pick_two(x: i64, y: i64, level: f32, a: u8, b: u8) -> u8 {
    if bayer(x, y) < level {
        b
    } else {
        a
    }
}

/// Starfield: a sky of the text color strewn with faint stars in the dim
/// color, thicker along a winding band like the Milky Way, and in about
/// half the cells one brighter star in the background color, of five sizes from a
/// single texel to a disc with a glow and long spikes, the bigger rarer.
fn starfield(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(STAR_CELL), y.div_euclid(STAR_CELL));
    let h = hash(cx ^ 0x5f, cy);
    if unit(h) < 0.45 {
        let star = (
            cx * STAR_CELL + 5 + (unit(h >> 16) * (STAR_CELL - 10) as f32) as i64,
            cy * STAR_CELL + 5 + (unit(h >> 32) * (STAR_CELL - 10) as f32) as i64,
        );
        let size = star_size(unit(h >> 48));
        if let Some(tone) = star_texel(size, x - star.0, y - star.1, t) {
            return tone;
        }
    }
    let band = value_noise(x as f32 / CLOUD_SCALE, y as f32 / CLOUD_SCALE, 7);
    let density = 0.002 + 0.012 * ((band - 0.45) / 0.3).clamp(0.0, 1.0);
    let speck = unit(hash(x ^ 0x3c3c, y));
    if speck < density * 0.12 {
        t.light
    } else if speck < density {
        t.faint
    } else {
        t.ink
    }
}

/// A bright star's size, 0 to 4, from a random `pick`: most are small.
fn star_size(pick: f32) -> u8 {
    match pick {
        p if p < 0.42 => 0,
        p if p < 0.72 => 1,
        p if p < 0.94 => 2,
        p if p < 0.99 => 3,
        _ => 4,
    }
}

/// The tone of the texel (`dx`, `dy`) from the centre of a star of
/// `size`, or `None` past it: a single texel; one with a dim glow; a
/// cross with a glow; a diamond with short spikes; a disc with a glow
/// and long spikes.
fn star_texel(size: u8, dx: i64, dy: i64, t: &Tones) -> Option<u8> {
    let (ax, ay) = (dx.abs(), dy.abs());
    let (manhattan, axis) = (ax + ay, ax == 0 || ay == 0);
    let (core, glow, spike) = match size {
        0 => (0, 0, 0),
        1 => (0, 1, 0),
        2 => (1, 2, 2),
        3 => (2, 3, 4),
        _ => (2, 4, 6),
    };
    if manhattan <= core && (axis || size >= 3) {
        Some(t.light)
    } else if (manhattan <= glow && ax.max(ay) <= glow - 1 + i64::from(axis))
        || (axis && manhattan <= spike)
    {
        Some(t.faint)
    } else {
        None
    }
}

/// Granite: grains scattered fine as noise, in the surface with border
/// and background crystals, gathered in broad patches thick with them
/// between sparse stretches, and the rare fleck of the selection color.
fn granite(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let grain = value_noise(fx / 2.2, fy / 2.2, 11);
    // Broad patches, some thick with grains and some nearly clear.
    let patch =
        value_noise(fx / 48.0, fy / 48.0, 12) * 0.7 + value_noise(fx / 19.0, fy / 19.0, 13) * 0.3;
    let white = unit(hash(x ^ 0x7a7a, y));
    if white < 0.0015 {
        return t.selection;
    }
    let level = 0.5 * grain + 0.5 * white;
    // The thicker the patch, the wider the band of levels that grain.
    let spread = 0.02 + 0.3 * ((patch - 0.35) / 0.4).clamp(0.0, 1.0);
    if level < 0.5 - spread * 0.9 - 0.12 {
        t.dark
    } else if level > 0.5 + spread + 0.12 {
        t.light
    } else if level < 0.5 - spread * 0.9 - 0.05 && patch > 0.55 {
        t.dark
    } else {
        t.base
    }
}

/// A 4×4 ordered-dither threshold for texel (`x`, `y`), 0 to 15/16.
pub(crate) fn bayer(x: i64, y: i64) -> f32 {
    const MATRIX: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    MATRIX[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize] as f32 / 16.0
}

/// Smooth noise at (`x`, `y`): random values at whole coordinates, eased
/// between, 0 to 1. `seed` picks the field.
pub(crate) fn value_noise(x: f32, y: f32, seed: i64) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (ux, uy) = (ease(fx), ease(fy));
    let [a, b, c, d] = lattice_corners(x0 as i64, y0 as i64, seed);
    let top = a + (b - a) * ux;
    let bottom = c + (d - c) * ux;
    top + (bottom - top) * uy
}

/// Slots in the lattice memo: one field (`seed`) to a slot, mostly.
const LATTICE_SLOTS: usize = 32;

/// A lattice cell of a noise field, and its corners.
type LatticeEntry = std::cell::Cell<((i64, i64, i64), [f32; 4])>;

thread_local! {
    /// The last lattice cell worked out per noise field: texels side by
    /// side mostly fall in the same cell, so its corners are kept rather
    /// than hashed again.
    static LATTICE: [LatticeEntry; LATTICE_SLOTS] =
        const { [const { std::cell::Cell::new(((i64::MIN, 0, 0), [0.0; 4])) }; LATTICE_SLOTS] };
}

/// The random values at the corners of lattice cell (`i`, `j`) of
/// field `seed`: top left, top right, bottom left, bottom right.
fn lattice_corners(i: i64, j: i64, seed: i64) -> [f32; 4] {
    let slot = seed.rem_euclid(LATTICE_SLOTS as i64) as usize;
    LATTICE.with(|memo| {
        let (key, corners) = memo[slot].get();
        if key == (i, j, seed) {
            return corners;
        }
        let at = |di: i64, dj: i64| unit(hash(i + di + seed * 0x10_0000, j + dj));
        let corners = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
        memo[slot].set(((i, j, seed), corners));
        corners
    })
}

/// The low 16 bits of `h` as a number from 0 to 1.
pub(crate) fn unit(h: u64) -> f32 {
    (h & 0xffff) as f32 / 65536.0
}

/// A well-mixed number for grid cell (`i`, `j`).
pub(crate) fn hash(i: i64, j: i64) -> u64 {
    let mut z = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The share of each tone over a `size`-texel square of `shade`.
    fn shares(shade: Shade, size: i64) -> [f32; TONE_COUNT] {
        let mut counts = [0usize; TONE_COUNT];
        for y in 0..size {
            for x in 0..size {
                counts[shade(x, y, &TONES) as usize] += 1;
            }
        }
        counts.map(|c| c as f32 / (size * size) as f32)
    }

    #[test]
    fn every_texture_is_mostly_surface_with_both_other_tones() {
        let textures: [(&str, Shade); 4] = [
            ("weave", weave),
            ("bubbles", bubbles),
            ("arcs", arcs),
            ("granite", granite),
        ];
        for (name, shade) in textures {
            let [light, base, dark, ..] = shares(shade, 200);
            assert!(base > 0.45, "{name}: surface {base}");
            assert!(
                light > 0.01 && dark > 0.01,
                "{name}: {light} light, {dark} dark"
            );
        }
    }

    #[test]
    fn arcs_shade_every_other_ribbon_whole() {
        // Whether the pair of texels from (x, y) is shaded: one of any two
        // side by side is, wherever the region is.
        let shaded = |x, y| arcs(x, y, &TONES) == TONES.mid || arcs(x + 1, y, &TONES) == TONES.mid;
        for ty in 0..20 {
            for tx in 0..20 {
                let (x, y) = (tx * ARC_TILE, ty * ARC_TILE);
                let (left, right) = (shaded(x, y), shaded(x + ARC_TILE - 2, y));
                // Of a tile's top corners one is in a corner region and
                // the other in the band between the arcs, shaded apart.
                assert_ne!(left, right, "tile {tx},{ty}");
                // A corner's region carries on into the next tile.
                assert_eq!(right, shaded(x + ARC_TILE, y), "tile {tx},{ty}");
            }
        }
        assert!(shares(arcs, 200)[TONES.mid as usize] > 0.1);
    }

    #[test]
    fn granite_flecks_a_little_of_one_bright_color() {
        let granite = shares(granite, 200);
        assert!(granite[TONES.selection as usize] > 0.001);
        assert!(granite[TONES.selection as usize] < 0.01, "subtly");
        assert_eq!(granite[TONES.info as usize], 0.0);
    }

    #[test]
    fn the_starfield_is_a_sky_of_text_with_background_stars() {
        let [light, base, dark, ink, faint, ..] = shares(starfield, 400);
        assert!(ink > 0.9, "sky {ink}");
        assert!(
            light > 0.0005 && faint > 0.002,
            "{light} bright, {faint} faint"
        );
        assert_eq!(base + dark, 0.0);
    }

    #[test]
    fn stars_come_in_five_sizes_each_bigger_and_rarer_than_the_last() {
        let texels = |size: u8| {
            (-8..=8)
                .flat_map(|y| (-8..=8).map(move |x| (x, y)))
                .filter(|&(x, y)| star_texel(size, x, y, &TONES).is_some())
                .count()
        };
        let counts: Vec<_> = (0..5).map(texels).collect();
        assert_eq!(counts[0], 1);
        assert!(counts.windows(2).all(|w| w[0] < w[1]), "{counts:?}");
        let sizes: std::collections::BTreeSet<u8> =
            (0..100).map(|i| star_size(i as f32 / 100.0)).collect();
        assert_eq!(sizes.len(), 5);
        let share = |size| {
            (0..1000)
                .filter(|&i| star_size(i as f32 / 1000.0) == size)
                .count()
        };
        let shares: Vec<_> = (0..5).map(share).collect();
        assert!(shares.windows(2).all(|w| w[0] > w[1]), "{shares:?}");
        assert_eq!((shares[3], shares[4]), (50, 10), "5% and 1%");
    }

    #[test]
    fn textures_do_not_repeat_from_tile_to_tile() {
        // A row of tiles differs somewhere from the same row a tile on.
        let differs = |shade: Shade, step: i64| {
            (0..step)
                .any(|y| (0..8 * step).any(|x| shade(x, y, &TONES) != shade(x + step, y, &TONES)))
        };
        assert!(differs(weave, WEAVE_CELL * 2), "strands are mottled apart");
        assert!(differs(arcs, ARC_TILE));
        assert!(differs(bubbles, BUBBLE_SPACING as i64));
        assert!(differs(starfield, STAR_CELL));
    }

    #[test]
    fn textures_use_only_the_themes_own_colors() {
        for theme in [Theme::default(), dark_theme()] {
            let (w, h) = (300, 200);
            let mut pixels = vec![0; w * h];
            // The palette is the base theme colors and blends of them,
            // plus the six canvas colors (the red..purple settings), which
            // the mandala's accent dots use.
            let mut allowed = colors(&theme).to_vec();
            allowed.extend(theme.canvas.iter().map(|c| c.0));
            // And the same with the grounds traded, for the versions
            // drawn on the other ground.
            let mut swapped = colors(&theme);
            swap_grounds(&mut swapped, &theme);
            allowed.extend(swapped);
            let versions = Wallpaper::ALL
                .into_iter()
                .flat_map(|w| [w, w.toned(Lightness::Light), w.toned(Lightness::Dark)]);
            for wallpaper in versions {
                let mut canvas = Canvas::new(&mut pixels, w, h);
                canvas.clear(theme.surface.0);
                let mut cache = Cache::default();
                draw(
                    &mut canvas,
                    &mut cache,
                    wallpaper,
                    &theme,
                    2,
                    ((-37.0, 11.0), (5, -9)),
                );
                let stray = pixels.iter().find(|p| !allowed.contains(p));
                assert_eq!(stray, None, "{}", wallpaper.name());
            }
        }
    }

    #[test]
    fn every_texture_comes_out_light_or_dark_as_asked_in_either_theme() {
        let (w, h) = (120, 90);
        let render = |wallpaper: Wallpaper, theme: &Theme| {
            let mut pixels = vec![0; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            let at = ((0.0, 0.0), (0, 0));
            draw(&mut canvas, &mut Cache::default(), wallpaper, theme, 1, at);
            pixels
        };
        let brightness = |pixels: &[u32]| {
            pixels.iter().map(|p| luminance(*p)).sum::<f32>() / pixels.len() as f32
        };
        for theme in [Theme::default(), dark_theme()] {
            for texture in Wallpaper::ALL {
                if texture == Wallpaper::Stipple {
                    continue;
                }
                let name = texture.name();
                let light = render(texture.toned(Lightness::Light), &theme);
                let dark = render(texture.toned(Lightness::Dark), &theme);
                // The fireball is all flame, in the canvas colors: it has
                // no ground to trade, so both its versions are the same.
                if texture == Wallpaper::Fireball {
                    assert!(light == dark);
                    continue;
                }
                assert!(
                    brightness(&light) > brightness(&dark) + 0.3,
                    "{name}: light {} dark {}",
                    brightness(&light),
                    brightness(&dark)
                );
                // One of the two is the texture as it always was.
                let native = render(texture, &theme);
                assert!(native == light || native == dark, "{name}");
            }
        }
    }

    #[test]
    fn a_plain_color_fills_the_canvas() {
        use notegraph_core::settings::Fill;
        let theme = Theme::default();
        let mut pixels = vec![0; 40 * 30];
        for (fill, color) in [
            (Fill::Named("text"), theme.text.0),
            (Fill::Hex(notegraph_core::Color(0x123456)), 0x123456),
        ] {
            let mut canvas = Canvas::new(&mut pixels, 40, 30);
            let wallpaper = Wallpaper::Solid(fill);
            draw(
                &mut canvas,
                &mut Cache::default(),
                wallpaper,
                &theme,
                2,
                ((0.0, 0.0), (0, 0)),
            );
            assert!(pixels.iter().all(|p| *p == color));
        }
    }

    #[test]
    fn panning_reuses_the_texels_already_worked_out() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn counted(x: i64, y: i64, t: &Tones) -> u8 {
            CALLS.fetch_add(1, Ordering::Relaxed);
            bubbles(x, y, t)
        }
        let mut cache = Cache::default();
        cache.cover((Wallpaper::Bubbles, (0, 0)), counted, (0, 0), (10, 10));
        assert_eq!(CALLS.swap(0, Ordering::Relaxed), 100);
        let before = cache.get(5, 5);
        cache.cover((Wallpaper::Bubbles, (0, 0)), counted, (2, 1), (10, 10));
        assert_eq!(
            CALLS.swap(0, Ordering::Relaxed),
            100 - 8 * 9,
            "only the new strip"
        );
        assert_eq!(cache.get(5, 5), before);
        assert_eq!(cache.get(11, 10), bubbles(11, 10, &TONES));
        cache.cover((Wallpaper::Arcs, (0, 0)), counted, (2, 1), (10, 10));
        assert_eq!(
            CALLS.swap(0, Ordering::Relaxed),
            100,
            "another texture starts over"
        );
        cache.cover((Wallpaper::Arcs, (40, 7)), counted, (2, 1), (10, 10));
        assert_eq!(
            CALLS.swap(0, Ordering::Relaxed),
            100,
            "so does another stretch of it"
        );
        assert_eq!(cache.get(2, 1), bubbles(42, 8, &TONES));
    }

    #[test]
    fn the_drawn_texture_matches_its_tones_from_any_origin() {
        let theme = Theme::default();
        let (w, h) = (40, 30);
        let mut pixels = vec![0; w * h];
        let mut cache = Cache::default();
        let colors = colors(&theme);
        for origin in [(0.0, 0.0), (-13.0, 7.0), (5.0, -21.0)] {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(
                &mut canvas,
                &mut cache,
                Wallpaper::Arcs,
                &theme,
                3,
                (origin, (0, 0)),
            );
            for (py, px) in [(0, 0), (29, 39), (12, 17)] {
                let tx = (px as i64 - origin.0 as i64).div_euclid(3);
                let ty = (py as i64 - origin.1 as i64).div_euclid(3);
                let want = colors[arcs(tx, ty, &TONES) as usize];
                assert_eq!(pixels[py * w + px], want, "{origin:?} at {px},{py}");
            }
        }
    }

    /// A dark theme to preview the textures on, besides the default.
    pub(crate) fn dark_theme() -> Theme {
        use notegraph_core::Color;
        Theme {
            background: Color(0x16_1718),
            surface: Color(0x1f_2022),
            text: Color(0xd8_d6d0),
            dim: Color(0x8a_8a86),
            border: Color(0x38_3a3e),
            info: Color(0x6c_9be0),
            selection: Color(0x2f_4a73),
            important: Color(0xe0_6c5c),
            ..Theme::default()
        }
    }

    /// Writes a swatch of every texture, on the default theme and a dark
    /// one, as PPM images into `$SWATCH_DIR`; run with `--ignored`.
    #[test]
    #[ignore]
    fn dump_swatches() {
        let Ok(dir) = std::env::var("SWATCH_DIR") else {
            return;
        };
        let (w, h) = (360, 240);
        // An optional "x,y" texel offset, to sample a world-anchored
        // scene from another stretch of it.
        let shift = std::env::var("SWATCH_SHIFT")
            .ok()
            .and_then(|s| {
                s.split(',')
                    .map(|v| v.trim().parse().ok())
                    .collect::<Option<Vec<i64>>>()
            })
            .and_then(|v| (v.len() == 2).then_some((v[0], v[1])))
            .unwrap_or((0, 0));
        for (label, theme) in [("light", Theme::default()), ("dark", dark_theme())] {
            for wallpaper in Wallpaper::ALL {
                let mut pixels = vec![0; w * h];
                if wallpaper == Wallpaper::Stipple {
                    continue;
                }
                let mut canvas = Canvas::new(&mut pixels, w, h);
                canvas.clear(theme.surface.0);
                let started = std::time::Instant::now();
                draw(
                    &mut canvas,
                    &mut Cache::default(),
                    wallpaper,
                    &theme,
                    2,
                    ((0.0, 0.0), shift),
                );
                let took = started.elapsed();
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in &pixels {
                    out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
                }
                let name = wallpaper.name();
                std::fs::write(format!("{dir}/{label}-{name}.ppm"), out).unwrap();
                std::fs::write(
                    format!("{dir}/{label}-{name}.us"),
                    took.as_micros().to_string(),
                )
                .unwrap();
            }
        }
    }

    /// Prints how long a 256-texel tile of each texture takes; run with
    /// `cargo test --release -p notegraph-gui time_tiles -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn time_tiles() {
        let mut rows = Vec::new();
        for wallpaper in Wallpaper::ALL {
            let shade: Shade = match wallpaper {
                Wallpaper::Weave => weave,
                Wallpaper::Bubbles => bubbles,
                Wallpaper::Arcs => arcs,
                Wallpaper::Starfield => starfield,
                Wallpaper::Granite => granite,
                other => match extra::shade(other) {
                    Some(shade) => shade,
                    None => continue,
                },
            };
            let started = std::time::Instant::now();
            let mut sum = 0u64;
            for tile in 0..8i64 {
                for y in 0..256 {
                    for x in 0..256 {
                        sum += u64::from(shade(x + tile * 256, y + tile * 97, &TONES));
                    }
                }
            }
            let ms = started.elapsed().as_secs_f64() * 1000.0 / 8.0;
            rows.push((ms, wallpaper.name(), sum));
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (ms, name, _) in rows {
            println!("{ms:7.2} ms  {name}");
        }
    }

    #[test]
    fn noise_and_dither_stay_between_zero_and_one() {
        for i in 0..500 {
            let v = value_noise(i as f32 * 0.37, i as f32 * 0.11, 1);
            assert!((0.0..=1.0).contains(&v));
        }
        let all: std::collections::BTreeSet<u32> = (0..4)
            .flat_map(|y| (0..4).map(move |x| (bayer(x, y) * 16.0) as u32))
            .collect();
        assert_eq!(all.len(), 16, "each threshold once");
    }
}
