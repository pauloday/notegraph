//! The map's background textures, after the tiled desktop wallpapers of
//! old: each a simple pattern (grain, weave, cobbles, bubbles, arcs) with
//! enough randomness from a hash of where it is that it never visibly
//! repeats. They are drawn on a grid of texels (a logical pixel each, so
//! chunky on dense displays) fixed to the canvas, only in the theme's
//! surface, background and border colors, with ordered dithering for the
//! tones between.

use notegraph_core::settings::Wallpaper;
use notegraph_core::Theme;

use crate::canvas::Canvas;

/// Side of a sandstone cloud, in texels.
const SANDSTONE_SCALE: f32 = 23.0;
/// Side of a weave square, in texels.
const WEAVE_CELL: i64 = 15;
/// Width of a woven strand, gap included, in texels.
const WEAVE_STRAND: i64 = 5;
/// Spacing of the cobbles, in texels.
const STONE_SPACING: f32 = 26.0;
/// Spacing of the bubbles, in texels.
const BUBBLE_SPACING: f32 = 30.0;
/// Side of an arc tile, in texels.
const ARC_TILE: i64 = 14;

/// The three tones a texture is drawn in, as indices: the background,
/// surface and border colors.
#[derive(Debug, Clone, Copy)]
struct Tones {
    light: u8,
    base: u8,
    dark: u8,
}

const TONES: Tones = Tones {
    light: 0,
    base: 1,
    dark: 2,
};

/// A texture: the tone of texel (`x`, `y`).
type Shade = fn(i64, i64, &Tones) -> u8;

/// The tones of a texture over a rectangle of texels, kept between
/// frames so panning only works out the texels newly in view.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    wallpaper: Option<Wallpaper>,
    /// The first texel column and row held, and how many of each.
    x: i64,
    y: i64,
    columns: usize,
    rows: usize,
    tones: Vec<u8>,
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
        wallpaper: Wallpaper,
        shade: Shade,
        (x, y): (i64, i64),
        (columns, rows): (usize, usize),
    ) {
        let same = self.wallpaper == Some(wallpaper);
        if same && (x, y, columns, rows) == (self.x, self.y, self.columns, self.rows) {
            return;
        }
        let mut tones = Vec::with_capacity(columns * rows);
        for ty in y..y + rows as i64 {
            for tx in x..x + columns as i64 {
                tones.push(if same && self.holds(tx, ty) {
                    self.get(tx, ty)
                } else {
                    shade(tx, ty, &TONES)
                });
            }
        }
        *self = Self {
            wallpaper: Some(wallpaper),
            x,
            y,
            columns,
            rows,
            tones,
        };
    }
}

/// Paints the canvas in `wallpaper` (other than stipple, which the graph
/// draws itself), in texels of `texel` pixels laid from `origin`, through
/// `cache`.
pub fn draw(
    canvas: &mut Canvas,
    cache: &mut Cache,
    wallpaper: Wallpaper,
    theme: &Theme,
    texel: i32,
    origin: (f32, f32),
) {
    let shade: Shade = match wallpaper {
        Wallpaper::Sandstone => sandstone,
        Wallpaper::Weave => weave,
        Wallpaper::Stone => stone,
        Wallpaper::Bubbles => bubbles,
        Wallpaper::Arcs => arcs,
        Wallpaper::Stipple => return,
    };
    let colors = [theme.background.0, theme.surface.0, theme.border.0];
    let origin = (origin.0.round() as i32, origin.1.round() as i32);
    let size = texel.max(1) as i64;
    let (width, height) = canvas.size();
    // The texels the window shows, partly or wholly.
    let first = |o: i32| (-(o as i64)).div_euclid(size);
    let last = |pixels: usize, o: i32| (pixels as i64 - 1 - o as i64).div_euclid(size);
    let (x, y) = (first(origin.0), first(origin.1));
    let columns = (last(width, origin.0) - x + 1) as usize;
    let rows = (last(height, origin.1) - y + 1) as usize;
    cache.cover(wallpaper, shade, (x, y), (columns, rows));
    canvas.fill_texels(texel, origin, |tx, ty| colors[cache.get(tx, ty) as usize]);
}

/// Cloudy grain: smooth noise at three sizes, dithered into the three
/// tones, mostly the surface, with a sprinkle of single grains.
fn sandstone(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let noise = 0.6 * value_noise(fx / SANDSTONE_SCALE, fy / SANDSTONE_SCALE, 1)
        + 0.3 * value_noise(fx / 9.0, fy / 9.0, 2)
        + 0.1 * value_noise(fx / 3.0, fy / 3.0, 3);
    let grain = unit(hash(x, y ^ 0x5a5a));
    let level = noise + (grain - 0.5) * 0.06;
    // Past each threshold the dither fills in, to half for the dark tone
    // and three quarters for the light one: no solid blotches.
    let threshold = bayer(x, y);
    if grain < 0.004 || threshold < ((0.34 - level) / 0.12).min(0.5) {
        t.dark
    } else if threshold < ((level - 0.66) / 0.12).min(0.75) {
        t.light
    } else {
        t.base
    }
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

/// Cobbles: the cells of points scattered one to a grid square (a
/// Voronoi pattern), each edge a groove lit on the side facing up and
/// left, and some stones a shade lighter or darker.
fn stone(x: i64, y: i64, t: &Tones) -> u8 {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let s = STONE_SPACING;
    let (gx, gy) = ((p.0 / s).floor() as i64, (p.1 / s).floor() as i64);
    let mut nearest = (f32::MAX, (0.0, 0.0), 0u64);
    let mut second = (f32::MAX, (0.0, 0.0));
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i, j);
            let point = (
                (i as f32 + 0.15 + 0.7 * unit(h)) * s,
                (j as f32 + 0.15 + 0.7 * unit(h >> 20)) * s,
            );
            let d = (p.0 - point.0).powi(2) + (p.1 - point.1).powi(2);
            if d < nearest.0 {
                second = (nearest.0, nearest.1);
                nearest = (d, point, h);
            } else if d < second.0 {
                second = (d, point);
            }
        }
    }
    let (f1, f2) = (nearest.1, second.1);
    let between = ((f2.0 - f1.0).powi(2) + (f2.1 - f1.1).powi(2))
        .sqrt()
        .max(1e-3);
    // Distance to the edge between the two nearest stones.
    let edge = (second.0 - nearest.0) / (2.0 * between);
    if edge < 0.7 {
        return t.dark;
    }
    if edge < 1.7 {
        // The stone's rim: lit where it faces up and left, half shaded
        // where it faces away.
        let facing_up_left = (f2.0 - f1.0) + (f2.1 - f1.1) < 0.0;
        return match facing_up_left {
            true => t.light,
            false if bayer(x, y) < 0.5 => t.dark,
            false => t.base,
        };
    }
    match (nearest.2 >> 40) & 7 {
        0 | 1 if bayer(x, y) < 0.19 => t.light,
        2 if bayer(x, y) < 0.07 => t.dark,
        _ => t.base,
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
/// is a groove with a lit edge beside it.
fn arcs(x: i64, y: i64, t: &Tones) -> u8 {
    let (tx, ty) = (x.div_euclid(ARC_TILE), y.div_euclid(ARC_TILE));
    let (mut lx, ly) = (x.rem_euclid(ARC_TILE), y.rem_euclid(ARC_TILE));
    if hash(tx ^ 0x91, ty) & 1 == 0 {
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
    t.base
}

/// A 4×4 ordered-dither threshold for texel (`x`, `y`), 0 to 15/16.
fn bayer(x: i64, y: i64) -> f32 {
    const MATRIX: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    MATRIX[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize] as f32 / 16.0
}

/// Smooth noise at (`x`, `y`): random values at whole coordinates, eased
/// between, 0 to 1. `seed` picks the field.
fn value_noise(x: f32, y: f32, seed: i64) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (ux, uy) = (ease(fx), ease(fy));
    let (i, j) = (x0 as i64, y0 as i64);
    let at = |di: i64, dj: i64| unit(hash(i + di + seed * 0x10_0000, j + dj));
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * ux;
    let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * ux;
    top + (bottom - top) * uy
}

/// The low 16 bits of `h` as a number from 0 to 1.
fn unit(h: u64) -> f32 {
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
    fn shares(shade: Shade, size: i64) -> [f32; 3] {
        let mut counts = [0usize; 3];
        for y in 0..size {
            for x in 0..size {
                counts[shade(x, y, &TONES) as usize] += 1;
            }
        }
        counts.map(|c| c as f32 / (size * size) as f32)
    }

    #[test]
    fn every_texture_is_mostly_surface_with_both_other_tones() {
        let textures: [(&str, Shade); 5] = [
            ("sandstone", sandstone),
            ("weave", weave),
            ("stone", stone),
            ("bubbles", bubbles),
            ("arcs", arcs),
        ];
        for (name, shade) in textures {
            let [light, base, dark] = shares(shade, 200);
            assert!(base > 0.45, "{name}: surface {base}");
            assert!(
                light > 0.01 && dark > 0.01,
                "{name}: {light} light, {dark} dark"
            );
        }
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
        assert!(differs(stone, STONE_SPACING as i64));
        assert!(differs(bubbles, BUBBLE_SPACING as i64));
    }

    #[test]
    fn textures_use_only_the_surface_background_and_border_colors() {
        let theme = Theme::default();
        let (w, h) = (300, 200);
        let mut pixels = vec![0; w * h];
        let allowed = [theme.surface.0, theme.background.0, theme.border.0];
        for wallpaper in Wallpaper::ALL {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            canvas.clear(theme.surface.0);
            let mut cache = Cache::default();
            draw(&mut canvas, &mut cache, wallpaper, &theme, 2, (-37.0, 11.0));
            let stray = pixels.iter().find(|p| !allowed.contains(p));
            assert_eq!(stray, None, "{}", wallpaper.name());
        }
    }

    #[test]
    fn panning_reuses_the_texels_already_worked_out() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn counted(x: i64, y: i64, t: &Tones) -> u8 {
            CALLS.fetch_add(1, Ordering::Relaxed);
            stone(x, y, t)
        }
        let mut cache = Cache::default();
        cache.cover(Wallpaper::Stone, counted, (0, 0), (10, 10));
        assert_eq!(CALLS.swap(0, Ordering::Relaxed), 100);
        let before = cache.get(5, 5);
        cache.cover(Wallpaper::Stone, counted, (2, 1), (10, 10));
        assert_eq!(
            CALLS.swap(0, Ordering::Relaxed),
            100 - 8 * 9,
            "only the new strip"
        );
        assert_eq!(cache.get(5, 5), before);
        assert_eq!(cache.get(11, 10), stone(11, 10, &TONES));
        cache.cover(Wallpaper::Arcs, counted, (2, 1), (10, 10));
        assert_eq!(
            CALLS.swap(0, Ordering::Relaxed),
            100,
            "another texture starts over"
        );
    }

    #[test]
    fn the_drawn_texture_matches_its_tones_from_any_origin() {
        let theme = Theme::default();
        let (w, h) = (40, 30);
        let mut pixels = vec![0; w * h];
        let mut cache = Cache::default();
        let colors = [theme.background.0, theme.surface.0, theme.border.0];
        for origin in [(0.0, 0.0), (-13.0, 7.0), (5.0, -21.0)] {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, &mut cache, Wallpaper::Arcs, &theme, 3, origin);
            for (py, px) in [(0, 0), (29, 39), (12, 17)] {
                let tx = (px as i64 - origin.0 as i64).div_euclid(3);
                let ty = (py as i64 - origin.1 as i64).div_euclid(3);
                let want = colors[arcs(tx, ty, &TONES) as usize];
                assert_eq!(pixels[py * w + px], want, "{origin:?} at {px},{py}");
            }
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
