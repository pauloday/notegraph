//! Spike: twenty more map backgrounds, to try side by side. Each is a
//! function of the texel alone (with hashes and smooth noise for its
//! randomness), worked out once per texel and kept by the wallpaper
//! cache, so panning costs only the strips newly in view.
//!
//! The "dark" ones are laid on the text color and drawn in steps from it
//! toward the dim color, so on a light theme they are dark and on a dark
//! theme light; the "light" ones are laid on the surface and drawn in the
//! surface, border and background colors.

use std::f32::consts::{PI, TAU};

use notegraph_core::settings::Wallpaper;

use super::{bayer, hash, unit, value_noise, Shade, Tones, ALL_TONES, TONE_COUNT};

/// The texture for `wallpaper`, if it is one of these.
pub(super) fn shade(wallpaper: Wallpaper) -> Option<Shade> {
    Some(match wallpaper {
        Wallpaper::Topo => topo,
        Wallpaper::Circuit => circuit,
        Wallpaper::Metropolis => metropolis,
        Wallpaper::Arcade => arcade_zoomed,
        Wallpaper::Ripples => ripples,
        Wallpaper::Turing => turing,
        Wallpaper::Fizz => fizz,
        Wallpaper::Terrazzo => terrazzo,
        Wallpaper::Parquet => parquet,
        Wallpaper::Dunes => dunes,
        Wallpaper::Craquelure => craquelure,
        Wallpaper::Marble => marble,
        Wallpaper::Linen => linen,
        Wallpaper::Treadplate => treadplate,
        Wallpaper::Residue => residue,
        Wallpaper::Agate => agate,
        Wallpaper::Cobbles => cobbles,
        Wallpaper::Tartan => tartan,
        Wallpaper::Gears => gears,
        Wallpaper::Moire => moire,
        Wallpaper::Damask => damask,
        Wallpaper::Mandala => mandala,
        Wallpaper::Mosaic => mosaic,
        Wallpaper::Stump => stump,
        Wallpaper::Maze => maze,
        Wallpaper::Newton => newton,
        Wallpaper::Warp => warp,
        Wallpaper::Lyapunov => lyapunov,
        Wallpaper::Chladni => chladni,
        Wallpaper::Bitfield => bitfield,
        Wallpaper::Carbon => carbon,
        Wallpaper::Pegboard => pegboard,
        Wallpaper::Carpet => carpet,
        Wallpaper::Fireball => fireball,
        Wallpaper::Shell => shell,
        Wallpaper::Leaf => leaf,
        _ => return None,
    })
}

/// `level` (0 to 1) as one of `tones`, from first to last, ordered
/// dithering between neighbours for the levels between.
fn pick(x: i64, y: i64, level: f32, tones: &[u8]) -> u8 {
    let steps = (tones.len() - 1) as f32;
    let at = level.clamp(0.0, 0.9999) * steps;
    let i = at.floor() as usize;
    if bayer(x, y) < at - i as f32 {
        tones[i + 1]
    } else {
        tones[i]
    }
}

/// Fractal noise: `octaves` of [`value_noise`], each twice as fine and
/// half as strong, 0 to 1.
fn fbm(x: f32, y: f32, seed: i64, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value_noise(x * freq, y * freq, seed + o as i64);
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

/// `sin(TAU * turns)`, to within about 0.001: a parabola refined once,
/// several times cheaper than `f32::sin` and plenty for textures that
/// only compare it against thresholds.
fn sin_turns(turns: f32) -> f32 {
    // -PI..PI, where sin(x) = -sin(TAU * turns).
    let x = (turns - turns.floor() - 0.5) * TAU;
    const B: f32 = 4.0 / PI;
    const C: f32 = -4.0 / (PI * PI);
    let y = B * x + C * x * x.abs();
    -(0.225 * (y * y.abs() - y) + y)
}

/// `cos(TAU * turns)`, as [`sin_turns`].
fn cos_turns(turns: f32) -> f32 {
    sin_turns(turns + 0.25)
}

/// A random number from 0 to 1 for cell (`i`, `j`) and `salt`.
fn rnd(i: i64, j: i64, salt: i64) -> f32 {
    unit(hash(i.wrapping_mul(31).wrapping_add(salt), j))
}

// ---------------------------------------------------------------- nature

/// Board width of the wood grain, in texels.
/// Topo (dark): contour lines of a rolling relief, every fifth an index
/// line, kept thin on steep ground and gentle alike by their slope.
fn topo(x: i64, y: i64, t: &Tones) -> u8 {
    let height = |x: f32, y: f32| fbm(x / 110.0, y / 110.0, 31, 3) * 26.0;
    let (fx, fy) = (x as f32, y as f32);
    let h = height(fx, fy);
    let gx = height(fx + 1.0, fy) - h;
    let gy = height(fx, fy + 1.0) - h;
    let slope = (gx * gx + gy * gy).sqrt().max(0.02);
    let f = h.fract();
    let distance = f.min(1.0 - f) / slope;
    let index = (h.round() as i64).rem_euclid(5) == 0;
    if distance < 0.55 {
        if index {
            t.ink2
        } else {
            t.ink1
        }
    } else if (index && distance < 1.1) || unit(hash(x ^ 0x2e2e, y)) < 0.004 {
        t.ink1
    } else {
        t.ink
    }
}

/// Dunes (light): wind ripples in sand, each a sharp crest with a shaded
/// lee and a long lit slope, bent by the wind, over fine grains.
fn dunes(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let bend = 16.0 * fbm(fx / 140.0, fy / 90.0, 41, 3) + 2.5 * (fx / 23.0).sin();
    let v = (fy + bend + 0.15 * fx) / 8.0;
    let f = v.fract();
    let grain = unit(hash(x ^ 0x5a5a, y));
    if grain < 0.02 {
        return t.mid;
    }
    if grain > 0.985 {
        return t.light;
    }
    if f < 0.1 {
        t.dark
    } else if f < 0.35 {
        pick(x, y, 1.0 - (f - 0.1) / 0.25, &[t.base, t.mid])
    } else if f > 0.85 {
        pick(x, y, (f - 0.85) / 0.15 * 0.6, &[t.base, t.light])
    } else {
        t.base
    }
}

/// The distances from `p` to the nearest and second-nearest of a
/// jittered grid's points (one per `cell`-sized square), and the nearest
/// one's cell.
fn voronoi(p: (f32, f32), cell: f32, seed: i64) -> (f32, f32, (i64, i64)) {
    let (gx, gy) = ((p.0 / cell).floor() as i64, (p.1 / cell).floor() as i64);
    let (mut d1, mut d2, mut nearest) = (f32::MAX, f32::MAX, (0, 0));
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ seed, j);
            let cx = (i as f32 + 0.1 + 0.8 * unit(h)) * cell;
            let cy = (j as f32 + 0.1 + 0.8 * unit(h >> 16)) * cell;
            let d = ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt();
            if d < d1 {
                (d2, d1, nearest) = (d1, d, (i, j));
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    (d1, d2, nearest)
}

/// Craquelure (light): the crackle of an old glaze, large plates split by
/// wandering cracks with finer crazing inside some of them.
fn craquelure(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let w = (
        fx + 5.0 * value_noise(fx / 13.0, fy / 13.0, 51),
        fy + 5.0 * value_noise(fx / 13.0, fy / 13.0, 52),
    );
    let (d1, d2, plate) = voronoi(w, 46.0, 0x5151);
    if d2 - d1 < 0.8 {
        return t.deep;
    }
    if d2 - d1 < 1.5 {
        return t.dark;
    }
    let crazed = rnd(plate.0, plate.1, 53) < 0.5;
    if crazed {
        let (e1, e2, _) = voronoi(w, 13.0, 0x5353);
        if e2 - e1 < 0.8 {
            return t.mid;
        }
    }
    if rnd(plate.0, plate.1, 54) < 0.25 {
        t.mid
    } else {
        t.base
    }
}

/// Marble (light): soft clouds in the surface, crossed by long veins of
/// the border color that fork and fade.
fn marble(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let n = fbm(fx / 80.0, fy / 80.0, 61, 4);
    // sin(k * PI) is sin_turns(k / 2).
    let vein = sin_turns((fx * 0.011 + fy * 0.006 + 5.0 * n) / 2.0).abs();
    if vein < 0.025 {
        return t.deep;
    }
    if vein < 0.08 {
        return t.dark;
    }
    let fine = fbm(fx / 50.0, fy / 50.0, 62, 3);
    if sin_turns((fx * 0.004 - fy * 0.017 + 7.0 * fine) / 2.0).abs() < 0.02 {
        return t.dark;
    }
    if vein < 0.16 {
        return pick(x, y, 0.5, &[t.base, t.mid]);
    }
    let cloud = fbm(fx / 35.0, fy / 35.0, 63, 2);
    if cloud > 0.68 {
        pick(x, y, (cloud - 0.68) * 3.0, &[t.base, t.light])
    } else {
        t.base
    }
}

/// Linen (light): a plain weave of slubby threads, across and down by
/// turns, each thread thicker and paler along its own stretches.
fn linen(x: i64, y: i64, t: &Tones) -> u8 {
    let across = (x + y) & 1 == 0;
    let (along, thread) = if across { (x, y) } else { (y, x) };
    let seed = if across { 71 } else { 72 };
    let slub = value_noise(along as f32 / 26.0, thread as f32 * 7.31, seed);
    let fleck = unit(hash(x ^ 0x7171, y));
    if fleck < 0.003 {
        return t.dark;
    }
    if slub > 0.78 {
        t.light
    } else if slub < 0.22 {
        t.mid
    } else {
        t.base
    }
}

/// Terrazzo (light): chips of stone of every size and a few colors set
/// in a pale floor, each chip its own angular shape.
fn terrazzo(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: i64 = 11;
    let (gx, gy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0x7e77, j);
            if unit(h) > 0.55 {
                continue;
            }
            let size = 1.0 + 3.5 * unit(h >> 16).powi(3);
            let cx = (i * CELL) as f32 + unit(h >> 24) * CELL as f32;
            let cy = (j * CELL) as f32 + unit(h >> 40) * CELL as f32;
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            if dx.abs() > size * 1.6 || dy.abs() > size * 1.6 {
                continue;
            }
            // A convex chip: inside every one of a few random edges.
            let turn = unit(h >> 48) * TAU;
            let sides = 3 + (h >> 56) as i32 % 3;
            let inside = (0..sides).all(|k| {
                let a = turn + k as f32 * TAU / sides as f32 + 0.4 * rnd(i, j, k as i64);
                dx * a.cos() + dy * a.sin() < size * (0.7 + 0.5 * rnd(j, i, k as i64))
            });
            if inside {
                let palette = [
                    t.dark,
                    t.mid,
                    t.mid,
                    t.dark,
                    t.light,
                    t.light,
                    t.deep,
                    t.selection,
                ];
                return palette[(hash(i, j ^ 0x99) % palette.len() as u64) as usize];
            }
        }
    }
    if unit(hash(x ^ 0x7373, y)) < 0.01 {
        t.mid
    } else {
        t.base
    }
}

// ------------------------------------------------------- machine and city

/// Pitch of the circuit's traces, in texels.
const TRACE: i64 = 7;

/// Circuit (dark): traces on a grid, running in buses that turn with the
/// board's regions, ending in vias, past the odd chip with its pins.
fn circuit(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(TRACE), y.div_euclid(TRACE));
    let (lx, ly) = (x.rem_euclid(TRACE), y.rem_euclid(TRACE));
    let mid = TRACE / 2;
    // A chip: a dark package with pins down two sides.
    let (bx, by) = (cx.div_euclid(12), cy.div_euclid(12));
    let hb = hash(bx ^ 0xc41, by);
    if unit(hb) < 0.25 {
        let (x0, y0) = (bx * 12 * TRACE + 2 * TRACE, by * 12 * TRACE + 3 * TRACE);
        let (w, h) = (
            (4 + (hb >> 20) % 5) as i64 * TRACE,
            (3 + (hb >> 28) % 4) as i64 * TRACE,
        );
        let (px, py) = (x - x0, y - y0);
        if (0..w).contains(&px) && (0..h).contains(&py) {
            return if px == 0 || py == 0 || px == w - 1 || py == h - 1 {
                t.ink2
            } else if (px - 3, py - 3) == (0, 0) {
                t.ink3
            } else {
                t.ink1
            };
        }
        let pin = (px.rem_euclid(TRACE) - mid).abs() <= 1;
        if (0..w).contains(&px) && (py == -1 || py == -2 || py == h || py == h + 1) && pin {
            return t.ink3;
        }
    }
    // Whether cell (i, j) joins the next to its right (or below): along
    // its region's way often, across it rarely, and in quiet regions not.
    let joins = |i: i64, j: i64, right: bool| {
        let reg = hash(i.div_euclid(9) ^ 0xb05, j.div_euclid(9));
        if unit(reg >> 32) >= 0.75 {
            return false;
        }
        let along = (reg & 1 == 0) == right;
        let p = if along { 0.88 } else { 0.08 };
        rnd(i, j, if right { 0x11 } else { 0x12 }) < p
    };
    let right = joins(cx, cy, true);
    let left = joins(cx - 1, cy, true);
    let down = joins(cx, cy, false);
    let up = joins(cx, cy - 1, false);
    let degree = [right, left, down, up].iter().filter(|b| **b).count();
    let (ax, ay) = ((lx - mid).abs(), (ly - mid).abs());
    if degree == 1 && ax.max(ay) <= 2 {
        // A via: a ring with a hole.
        return match ax.max(ay) {
            0 => t.ink,
            1 => {
                if rnd(cx, cy, 0x13) < 0.08 {
                    t.ink_info2
                } else {
                    t.ink3
                }
            }
            _ => t.ink2,
        };
    }
    let on_row = ly == mid && ((lx >= mid && right) || (lx <= mid && left));
    let on_column = lx == mid && ((ly >= mid && down) || (ly <= mid && up));
    if on_row || on_column {
        t.ink2
    } else if unit(hash(x ^ 0xc1c1, y)) < 0.003 {
        t.ink1
    } else {
        t.ink
    }
}

/// Side of a city block, street included, in texels.
const BLOCK: i64 = 44;

/// Metropolis (dark): a night city from above: blocks of flat roofs of
/// several shades, with rooftop plant, between streets dotted with lamps,
/// avenues brighter, and the odd park.
fn metropolis(x: i64, y: i64, t: &Tones) -> u8 {
    let (bx, by) = (x.div_euclid(BLOCK), y.div_euclid(BLOCK));
    let (lx, ly) = (x.rem_euclid(BLOCK), y.rem_euclid(BLOCK));
    let avenue_x = bx.rem_euclid(4) == 0;
    let avenue_y = by.rem_euclid(3) == 0;
    let street_x = if avenue_x { 5 } else { 3 };
    let street_y = if avenue_y { 5 } else { 3 };
    if lx < street_x || ly < street_y {
        // Lamps along the middle of the street.
        let lamp_x = lx < street_x && lx == street_x / 2 && y.rem_euclid(6) == 0;
        let lamp_y = ly < street_y && ly == street_y / 2 && x.rem_euclid(6) == 0;
        if lamp_x || lamp_y {
            let avenue = (lamp_x && avenue_x) || (lamp_y && avenue_y);
            return if avenue { t.ink_imp } else { t.ink3 };
        }
        return t.ink1;
    }
    let hb = hash(bx ^ 0xc17, by);
    let (inner_x, inner_y) = (lx - street_x, ly - street_y);
    let (w, h) = (BLOCK - street_x, BLOCK - street_y);
    if unit(hb) < 0.06 {
        // A park: trees as soft clumps.
        let tree = value_noise(x as f32 / 3.0, y as f32 / 3.0, 81);
        return if tree > 0.6 { t.ink1 } else { t.ink };
    }
    // Lots: the block split once or twice each way.
    let split_x = 6 + (hb >> 8) as i64 % (w - 12).max(1);
    let split_y = 6 + (hb >> 20) as i64 % (h - 12).max(1);
    let lot = ((inner_x >= split_x) as i64, (inner_y >= split_y) as i64);
    let (lot_x0, lot_x1) = if lot.0 == 0 {
        (0, split_x)
    } else {
        (split_x, w)
    };
    let (lot_y0, lot_y1) = if lot.1 == 0 {
        (0, split_y)
    } else {
        (split_y, h)
    };
    let (px, py) = (inner_x - lot_x0, inner_y - lot_y0);
    let (lw, lh) = (lot_x1 - lot_x0, lot_y1 - lot_y0);
    if px == 0 || py == 0 {
        return t.ink;
    }
    let hl = hash((bx * 4 + lot.0) ^ 0xc18, by * 4 + lot.1);
    // Rooftop plant: a box or two.
    let (ux, uy) = (
        1 + (hl >> 8) as i64 % (lw - 4).max(1),
        1 + (hl >> 16) as i64 % (lh - 4).max(1),
    );
    if (ux..ux + 3).contains(&px) && (uy..uy + 2).contains(&py) {
        return t.ink3;
    }
    // A lit window light on the roof edge, now and then.
    if (px == lw - 1 || py == lh - 1) && rnd(x, y, 0x83) < 0.05 {
        return t.ink_sel;
    }
    // Flat roofs of a few shades, a few with a lighter parapet.
    let roof = [t.ink, t.ink, t.ink1, t.ink1, t.ink2][(hl >> 40) as usize % 5];
    if (px == 1 || py == 1 || px == lw - 1 || py == lh - 1) && hl & 3 == 0 {
        return t.ink2;
    }
    roof
}
/// Treadplate (light): diamond plate, raised lozenges in two directions
/// by turns, each lit along its upper edge and shadowed below.
fn treadplate(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: i64 = 12;
    let (cx, cy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    let (lx, ly) = (
        x.rem_euclid(CELL) as f32 - 5.5,
        y.rem_euclid(CELL) as f32 - 5.5,
    );
    let flip = (cx + cy) & 1 == 0;
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let (u, v) = if flip {
        ((lx + ly) * s, (ly - lx) * s)
    } else {
        ((lx - ly) * s, (lx + ly) * s)
    };
    let shape = (u / 5.0).powi(2) + (v / 1.6).powi(2);
    // Wear: a few texels of each lozenge rubbed flat.
    let worn = value_noise(x as f32 / 30.0, y as f32 / 30.0, 91) > 0.75;
    if shape < 1.0 {
        if shape > 0.45 {
            let up = if flip { v < 0.0 } else { u + v < 0.0 };
            if up {
                return if worn { t.base } else { t.light };
            }
            return t.dark;
        }
        return t.mid;
    }
    if unit(hash(x ^ 0x9191, y)) < 0.01 {
        t.mid
    } else {
        t.base
    }
}

/// Parquet (light): chevron parquet, columns of planks slanting up and
/// down by turns, each plank its own shade with a grain along it.
fn parquet(x: i64, y: i64, t: &Tones) -> u8 {
    const LENGTH: i64 = 24;
    const WIDTH: i64 = 8;
    let column = x.div_euclid(LENGTH);
    let lx = x.rem_euclid(LENGTH);
    let slant = if column & 1 == 0 { lx } else { LENGTH - 1 - lx };
    let v = y + slant;
    let plank = v.div_euclid(WIDTH);
    let across = v.rem_euclid(WIDTH);
    if across == 0 || lx == 0 {
        return t.dark;
    }
    let h = hash(column ^ 0x9a, plank);
    let grain = value_noise(
        lx as f32 / 9.0,
        across as f32 * 1.7 + plank as f32 * 3.3,
        92,
    );
    let level = 0.15 + 0.5 * unit(h) + 0.4 * (grain - 0.5);
    pick(x, y, level, &[t.light, t.base, t.mid])
}

// ------------------------------------------------------------- textiles
// ------------------------------------------------------ playful and busy

/// Arcade zoomed in: the same carpet with each texel half as far across,
/// so the motifs come out twice as large.
fn arcade_zoomed(x: i64, y: i64, t: &Tones) -> u8 {
    arcade(x.div_euclid(2), y.div_euclid(2), t)
}

/// Arcade (dark): the carpet of an arcade or a paper cup of the 1990s:
/// squiggles, zigzags, triangles and confetti strewn every which way in
/// muted tints of the theme's accents.
fn arcade(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: i64 = 16;
    let (gx, gy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let tints = [t.ink_info2, t.ink_imp, t.ink_sel, t.ink3, t.ink_info];
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0xa4c, j);
            if unit(h) > 0.55 {
                continue;
            }
            let c = (
                (i as f32 + unit(h >> 8)) * CELL as f32,
                (j as f32 + unit(h >> 20)) * CELL as f32,
            );
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            if dx.abs() > 14.0 || dy.abs() > 14.0 {
                continue;
            }
            let angle = unit(h >> 32) * PI;
            let (ca, sa) = (angle.cos(), angle.sin());
            let (u, v) = (dx * ca + dy * sa, -dx * sa + dy * ca);
            let tint = tints[((h >> 48) % tints.len() as u64) as usize];
            let hit = match (h >> 56) % 6 {
                // A squiggle.
                0 | 1 => u.abs() < 9.0 && (v - 2.2 * (u * 0.7).sin()).abs() < 0.75,
                // A zigzag.
                2 => {
                    let tri = ((u / 3.0).rem_euclid(2.0) - 1.0).abs() * 4.0 - 2.0;
                    u.abs() < 8.0 && (v - tri).abs() < 0.7
                }
                // A triangle's outline.
                3 => {
                    let r = 4.5;
                    let edges = (0..3).map(|k| {
                        let a = k as f32 * TAU / 3.0;
                        u * a.cos() + v * a.sin()
                    });
                    let d = edges.fold(f32::MIN, f32::max);
                    (d - r * 0.5).abs() < 0.6 && d < r
                }
                // A crescent.
                4 => {
                    let d1 = (u * u + v * v).sqrt();
                    let d2 = ((u - 1.8).powi(2) + v * v).sqrt();
                    d1 < 4.0 && d2 > 3.6
                }
                // Confetti: a few dots.
                _ => (0..4).any(|k| {
                    let ox = (rnd(i, j, k) - 0.5) * 14.0;
                    let oy = (rnd(j, i, k) - 0.5) * 14.0;
                    (dx - ox).abs() < 1.0 && (dy - oy).abs() < 1.0
                }),
            };
            if hit {
                return tint;
            }
        }
    }
    if unit(hash(x ^ 0xa1a1, y)) < 0.006 {
        t.ink2
    } else {
        t.ink
    }
}

/// Fizz (dark): bubbles rising in streams, small and many near the
/// bottom of a stream and fewer and larger above, each a thin ring with
/// a glint.
fn fizz(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: i64 = 10;
    let (gx, gy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let cx = (i as f32 + 0.5) * CELL as f32;
            // Streams: bands across, wavering as they rise.
            let stream = value_noise(cx / 70.0, j as f32 / 40.0, 111);
            let h = hash(i ^ 0xf122, j);
            if unit(h) > (stream - 0.45) * 2.2 {
                continue;
            }
            let r = 1.2 + 4.5 * unit(h >> 16).powi(2);
            let c = (
                cx + (unit(h >> 24) - 0.5) * 6.0,
                (j as f32 + 0.5) * CELL as f32 + (unit(h >> 40) - 0.5) * 6.0,
            );
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let d = (dx * dx + dy * dy).sqrt();
            if d > r + 0.6 {
                continue;
            }
            if (d - r).abs() < 0.55 {
                return t.ink2;
            }
            if r > 2.5 && (dx + r * 0.4).abs() < 0.7 && (dy + r * 0.4).abs() < 0.7 {
                return t.ink3;
            }
            return t.ink;
        }
    }
    let dust = value_noise(x as f32 / 70.0, y as f32 / 300.0, 111);
    if unit(hash(x ^ 0xf1f1, y)) < 0.015 * dust {
        t.ink1
    } else {
        t.ink
    }
}

/// Ripples (dark): rings spreading from drops scattered over a pond,
/// each fading with distance, their crests and troughs adding up where
/// they cross into moire beats.
fn ripples(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: f32 = 90.0;
    const PITCH: f32 = 5.0;
    let p = (x as f32, y as f32);
    let (gx, gy) = ((p.0 / CELL).floor() as i64, (p.1 / CELL).floor() as i64);
    const REACH: f32 = CELL * 1.4;
    let mut sum = 0.0;
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0x41b, j);
            let c = (
                (i as f32 + unit(h)) * CELL,
                (j as f32 + unit(h >> 16)) * CELL,
            );
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let d2 = dx * dx + dy * dy;
            // Past its reach a drop's rings have faded out.
            if d2 >= REACH * REACH {
                continue;
            }
            let d = d2.sqrt();
            let fade = 1.0 - d / REACH;
            sum += fade * fade * cos_turns(d / PITCH + unit(h >> 32));
        }
    }
    if sum > 0.45 {
        t.ink2
    } else if sum > 0.12 {
        t.ink1
    } else {
        t.ink
    }
}

/// The wave directions of [`turing`]: twelve, a twelfth of a turn apart
/// and slightly irregular, with their phases.
const TURING_WAVES: [(f32, f32, f32); 12] = [
    (1.0, 0.0, 0.3),
    (0.87, 0.49, 1.9),
    (0.52, 0.85, 4.1),
    (0.02, 1.0, 2.2),
    (-0.49, 0.87, 5.3),
    (-0.85, 0.53, 0.7),
    (-1.0, 0.03, 3.6),
    (-0.86, -0.51, 1.1),
    (-0.5, -0.87, 2.8),
    (0.04, -1.0, 4.9),
    (0.51, -0.86, 0.1),
    (0.88, -0.47, 3.3),
];

/// Turing (dark): the labyrinths and spots of a reaction-diffusion,
/// as one wavelength of many waves thresholded; where the threshold
/// drifts the maze breaks up into spots.
fn turing(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    // Bend the space so the waves do not line up across the screen.
    let wx = fx + 30.0 * value_noise(fx / 160.0, fy / 160.0, 121);
    let wy = fy + 30.0 * value_noise(fx / 160.0, fy / 160.0, 122);
    let k = TAU / 11.0;
    let sum: f32 = TURING_WAVES
        .iter()
        .map(|(c, s, phase)| (k * (wx * c + wy * s) + phase).cos())
        .sum();
    let bias = (value_noise(fx / 220.0, fy / 220.0, 123) - 0.5) * 5.0;
    let v = sum - bias;
    if v > 0.6 {
        t.ink1
    } else if v > 0.0 {
        pick(x, y, v / 0.6, &[t.ink, t.ink1])
    } else {
        t.ink
    }
}

/// Residue (dark): whether x² + y² is a quadratic residue of a large
/// prime, drawn texel by texel. Nobody draws this: the arithmetic of
/// squares alone lays out its nested rosettes, lattices of rings and
/// sudden parallel lines, which change as you pan and repeat only after
/// thousands of texels.
fn residue(x: i64, y: i64, t: &Tones) -> u8 {
    const P: i64 = 2003;
    let n = (x * x + y * y).rem_euclid(P);
    // Euler's criterion would cost a modular power per texel; the residue
    // of the scaled square is as good a rhythm and much cheaper.
    let phase = (n * 977).rem_euclid(P) as f32 / P as f32;
    let m = (x * y).rem_euclid(P) as f32 / P as f32;
    let level = if phase < 0.5 { 0.0 } else { 0.5 } + if m < 0.08 { 0.5 } else { 0.0 };
    if level >= 1.0 {
        t.ink2
    } else if level > 0.0 {
        t.ink1
    } else {
        t.ink
    }
}

// ------------------------------------------- the next eight, one per kind

/// Side of an agate's centre grid, in texels.
const AGATE_CELL: f32 = 90.0;

/// Agate (nature, light): a slice of banded stone, wavy closed rings
/// round a few wandering centres, in alternating pale and mid bands with
/// a dark seam between, over fine grain.
fn agate(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    // Warp space once for every centre alike, so the bands never seam.
    let wx = fx + 24.0 * fbm(fx / 70.0, fy / 70.0, 131, 3);
    let wy = fy + 24.0 * fbm(fx / 70.0, fy / 70.0, 132, 3);
    let (gx, gy) = (
        (wx / AGATE_CELL).floor() as i64,
        (wy / AGATE_CELL).floor() as i64,
    );
    let mut best = f32::MAX;
    let mut centre = (0, 0);
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0xa6a, j);
            let c = (
                (i as f32 + 0.5 + (unit(h) - 0.5) * 0.7) * AGATE_CELL,
                (j as f32 + 0.5 + (unit(h >> 16) - 0.5) * 0.7) * AGATE_CELL,
            );
            let d = ((wx - c.0).powi(2) + (wy - c.1).powi(2)).sqrt();
            if d < best {
                best = d;
                centre = (i, j);
            }
        }
    }
    let band = best / 6.5;
    let seam = band.fract();
    // A few slices are darker overall.
    let tone = if rnd(centre.0, centre.1, 133) < 0.3 {
        [t.mid, t.dark]
    } else {
        [t.base, t.mid]
    };
    if seam < 0.1 {
        return t.dark;
    }
    if seam < 0.2 {
        return t.light;
    }
    if unit(hash(x ^ 0xa6b6, y)) < 0.012 {
        return t.mid;
    }
    tone[(band as i64) as usize % 2]
}

/// Side of a cobblestone's cell, in texels.
const COBBLE: i64 = 14;

/// Cobbles (city, light): a street of rounded-square stones, each its own
/// shade, lit along its top edge and shadowed below, set in wide dark
/// mortar.
fn cobbles(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(COBBLE), y.div_euclid(COBBLE));
    let (lx, ly) = (x.rem_euclid(COBBLE), y.rem_euclid(COBBLE));
    let h = hash(cx ^ 0xc0b, cy);
    let (jx, jy) = ((unit(h) - 0.5) * 3.0, (unit(h >> 16) - 0.5) * 3.0);
    let (dx, dy) = (
        lx as f32 - (COBBLE - 1) as f32 / 2.0 - jx,
        ly as f32 - (COBBLE - 1) as f32 / 2.0 - jy,
    );
    // A rounded-square distance, so the stones' corners are soft.
    let d = (dx.powi(4) + dy.powi(4)).sqrt().sqrt();
    let edge = 4.3;
    if d > edge + 0.7 {
        // The mortar, speckled.
        return if unit(hash(x ^ 0xc0c, y)) < 0.12 {
            t.deep
        } else {
            t.dark
        };
    }
    if (d - edge).abs() <= 0.65 {
        // The rim, lit from above.
        return if dy < 0.0 { t.light } else { t.mid };
    }
    if unit(h >> 32) < 0.3 {
        pick(x, y, 0.5, &[t.mid, t.base])
    } else {
        t.base
    }
}

/// Period of the tartan's bands, in texels.
const PLAID: i64 = 28;

/// Tartan (textile, light): a plaid of crossing bands in the border color
/// with a pale hairline at each band's edge, on the surface ground.
fn tartan(x: i64, y: i64, t: &Tones) -> u8 {
    let band = |v: i64| {
        let r = v.rem_euclid(PLAID);
        if r < 3 || (14..17).contains(&r) {
            1
        } else if r == 3 || r == 17 {
            2
        } else {
            0
        }
    };
    let (bx, by) = (band(x), band(y));
    if bx == 2 || by == 2 {
        return t.light;
    }
    if bx == 1 && by == 1 {
        return t.dark;
    }
    if bx == 1 || by == 1 {
        return pick(x, y, 0.55, &[t.mid, t.dark]);
    }
    if unit(hash(x ^ 0x7a7, y ^ 0x7b7)) < 0.05 {
        t.mid
    } else {
        t.base
    }
}

/// Side of a gear's cell, in texels.
const GEAR_CELL: i64 = 40;

/// Gears (machine, light): one gear per cell on a hexagonal packing
/// (alternate rows shifted half a cell across), its tooth count and turn
/// its own, meshed with its neighbours: toothed rim, lit on the upper
/// left, a hub and an axle hole, on the bare plate between.
fn gears(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let (gx, gy) = (x.div_euclid(GEAR_CELL), y.div_euclid(GEAR_CELL));
    // The nearest gear centre, among the cells around.
    let mut best = f32::MAX;
    let mut c = (0.0f32, 0.0f32);
    let mut h = 0u64;
    for j in gy - 1..=gy + 1 {
        // A hexagonal grid: odd rows sit half a cell across.
        let off = (j.rem_euclid(2) == 1) as i64 * GEAR_CELL / 2;
        for i in gx - 1..=gx + 1 {
            let hh = hash(i ^ 0x6ea, j);
            let cc = (
                (i as f32 + 0.5 + (unit(hh) - 0.5) * 0.3) * GEAR_CELL as f32 + off as f32,
                (j as f32 + 0.5 + (unit(hh >> 16) - 0.5) * 0.3) * GEAR_CELL as f32,
            );
            let d = ((fx - cc.0).powi(2) + (fy - cc.1).powi(2)).sqrt();
            if d < best {
                best = d;
                c = cc;
                h = hh;
            }
        }
    }
    let (dx, dy) = (fx - c.0, fy - c.1);
    let r = (dx * dx + dy * dy).sqrt();
    let teeth = 9 + (h >> 32) as i64 % 5;
    let turn = unit(h >> 40) * TAU;
    // The rim's radius: a flat-topped tooth every tooth-countth of a turn.
    let phase = ((dy.atan2(dx) - turn) * teeth as f32 / TAU).rem_euclid(1.0);
    let rise = (phase / 0.08).min(1.0);
    let fall = ((0.5 - phase) / 0.08).clamp(0.0, 1.0);
    let tooth = rise * fall;
    let rim = 14.0 + 4.5 * tooth;
    if r > rim + 0.8 {
        // The plate between gears, with the odd scuff.
        return if unit(hash(x ^ 0x6eb, y)) < 0.01 {
            t.mid
        } else {
            t.base
        };
    }
    if (r - rim).abs() < 0.9 {
        return t.dark;
    }
    if r > rim - 1.8 && tooth < 0.5 {
        // The side of a tooth, in shade.
        return t.mid;
    }
    if r < 7.5 {
        // The hub, around the axle hole.
        return if r < 4.5 {
            if r < 1.2 {
                t.light
            } else {
                t.dark
            }
        } else {
            t.mid
        };
    }
    // The valley between two teeth is shaded.
    if tooth < 0.3 {
        return t.mid;
    }
    // Brushed metal: lit toward the upper left, shaded lower right.
    let lit = (-(dx + dy) / (r.max(1e-3) * std::f32::consts::SQRT_2)).clamp(-1.0, 1.0);
    let brush = 0.5 + 0.25 * value_noise(fx / 3.0, fy / 3.0, 141);
    pick(
        x,
        y,
        ((lit + 1.0) * 0.5 * 0.8 + brush * 0.2).clamp(0.0, 1.0),
        &[t.mid, t.base, t.light],
    )
}

/// Moire (crazy-subtle, dark): two fine line gratings a breath apart in
/// angle, beating into broad rosettes of interference that never repeat.
fn moire(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    let a = cos_turns((fx + fy * 0.055) / 8.0);
    let b = cos_turns((fx * 0.055 + fy) / 8.0 + 0.7);
    let v = a + b;
    if v > 1.8 {
        t.ink2
    } else if v > 1.15 {
        pick(x, y, (v - 1.15) / 0.65, &[t.ink, t.ink1])
    } else {
        t.ink
    }
}

// ------------------------------- quiet accents of the info and important colors
// ------------------------------------------------- intricate floral ornate

/// Side of a damask tile, in texels.
const DAMASK: i64 = 44;

/// Damask (light): a classic woven motif tiled and mirrored each way: an
/// eight-petal flower at each tile's centre, a ring round it, and
/// quarter-sprigs meeting at the tile corners.
fn damask(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(DAMASK), y.div_euclid(DAMASK));
    let h = hash(cx ^ 0xda5c, cy);
    let wobble = (unit(h >> 8) - 0.5) * 2.0;
    // Folded into the quadrant about the tile's centre.
    let u = (x.rem_euclid(DAMASK) - DAMASK / 2).abs() as f32;
    let v = (y.rem_euclid(DAMASK) - DAMASK / 2).abs() as f32;
    let rr = (u * u + v * v).sqrt();
    let th = v.atan2(u);
    // Eight petals round the centre.
    let phase = (th * 8.0 / TAU).rem_euclid(1.0);
    let petal = rr - (9.0 + wobble + 4.5 * (1.0 - (phase * 2.0 - 1.0).abs()));
    if petal.abs() < 0.8 {
        return t.dark;
    }
    if (-3.0..0.0).contains(&petal) {
        return t.mid;
    }
    if (rr - 5.5).abs() < 0.7 {
        return t.dark;
    }
    if rr < 4.0 {
        return t.mid;
    }
    if rr < 1.2 {
        return t.light;
    }
    // Quarter-sprigs at the tile corners.
    let cr = ((u - 20.0).powi(2) + (v - 20.0).powi(2)).sqrt();
    if u > 13.0 && v > 13.0 {
        if (cr - 3.5).abs() < 0.8 {
            return t.dark;
        }
        if cr < 3.5 {
            return t.mid;
        }
    }
    if unit(hash(x ^ 0xda01, y)) < 0.02 {
        t.mid
    } else {
        t.base
    }
}

/// Side of a mandala tile, in texels.
const MANDALA: i64 = 72;

/// Mandala (light): an ornate radial medallion per tile on a hexagonal
/// packing (alternate rows shifted half a tile across), each turned a
/// little: a twelve-petal outer ring, a scalloped ring, a ring of dots,
/// inner eight petals and a heart, drawn in the border and mid tones on
/// the surface; the second-biggest ring, the smooth circle, is one of
/// the border, background or selection colors, chosen at random per
/// tile, and the heart and the ring of dots inside it take a random one
/// of the six canvas preset colors (`"red"` to `"purple"`), per tile.
fn mandala(x: i64, y: i64, t: &Tones) -> u8 {
    let cy = y.div_euclid(MANDALA);
    let off = (cy.rem_euclid(2) == 1) as i64 * MANDALA / 2;
    let cx = (x + off).div_euclid(MANDALA);
    let h = hash(cx ^ 0x1a4d, cy);
    // This tile's accent for the dots and heart: one of the six canvas
    // preset colors (the last six tones), at random.
    let accent = ALL_TONES[TONE_COUNT - 6 + ((h >> 24) as usize) % 6];
    // The smooth circle (the second-biggest ring): border, background
    // or selection, chosen at random.
    let circle = [t.dark, t.light, t.selection][((h >> 32) as usize) % 3];
    let c = (
        (cx as f32 + 0.5) * MANDALA as f32 - off as f32 + (unit(h) - 0.5) * 6.0,
        (cy as f32 + 0.5) * MANDALA as f32 + (unit(h >> 8) - 0.5) * 6.0,
    );
    let (dx, dy) = (x as f32 + 0.5 - c.0, y as f32 + 0.5 - c.1);
    let rr = (dx * dx + dy * dy).sqrt();
    let th = dy.atan2(dx) + unit(h >> 16) * TAU;
    // The twelve-petal outer ring.
    let p12 = (th * 12.0 / TAU).rem_euclid(1.0);
    let outer = rr - (24.0 + 5.0 * (1.0 - (p12 * 2.0 - 1.0).abs()));
    if outer.abs() < 0.8 {
        return t.dark;
    }
    if (-4.5..0.0).contains(&outer) {
        return t.mid;
    }
    // The scalloped (smooth) ring.
    if (rr - 17.5).abs() < 0.7 {
        return circle;
    }
    // A ring of dots, one per outer petal, in the tile's accent color.
    if (rr - 13.5).abs() < 1.0 && (p12 - 0.5).abs() < 0.09 {
        return accent;
    }
    // The inner eight petals.
    let p8 = (th * 8.0 / TAU).rem_euclid(1.0);
    let inner = rr - (8.5 + 2.5 * (1.0 - (p8 * 2.0 - 1.0).abs()));
    if inner.abs() < 0.7 {
        return t.mid;
    }
    if (-2.5..0.0).contains(&inner) {
        return t.dark;
    }
    // The heart, in the same accent color.
    if rr < 3.0 {
        return accent;
    }
    if rr < 1.2 {
        return t.dark;
    }
    t.base
}

/// Circumradius of the carpet's kagome hexagons, in texels: big, so the
/// lattice reads zoomed well in.
const KAGOME_R: f32 = 64.0;

/// Carpet (light): a kagome lattice over the whole plane - the edges of
/// a hexagonal tiling, so hexagons with triangles between them. The
/// hexagons are mostly the surface color, with thin concentric hex rings
/// alternating green and purple round a small solid yellow core; the
/// lattice border is the mid tone, the triangle pockets between hexagons
/// are ink-info, and each kagome vertex gets a small hot dot: intricate,
/// on a surface ground.
fn carpet(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    // Nearest two hexagon centers of the flat-top hex tiling.
    const AP: f32 = KAGOME_R * 0.8660254;
    let (sx, sy) = (1.5 * KAGOME_R, KAGOME_R * 1.7320508);
    let i0 = (fx / sx).round() as i64;
    let j0 = (fy / sy - 0.5 * (i0 & 1) as f32).round() as i64;
    let (mut best, mut second, mut h) = (f32::MAX, f32::MAX, 0u64);
    for di in -1..=1 {
        for dj in -1..=1 {
            let (i, j) = (i0 + di, j0 + dj);
            let (dx, dy) = (
                fx - sx * i as f32,
                fy - sy * (j as f32 + 0.5 * (i & 1) as f32),
            );
            let hr = dx
                .abs()
                .max((0.5 * dx + 0.8660254 * dy).abs())
                .max((0.5 * dx - 0.8660254 * dy).abs());
            if hr < best {
                (second, best, h) = (best, hr, hash(i ^ 0xc0ffee, j));
            } else if hr < second {
                second = hr;
            }
        }
    }
    // The lattice border: a double hexagon edge in the mid tone.
    if (best - AP).abs() < 1.6 || (best - (AP - 6.0)).abs() < 1.2 {
        return t.mid;
    }
    // The kagome vertices, where three hexagons meet: a small hot dot.
    if second - best < 1.2 && best > AP - 3.0 && best < AP + 0.6 {
        return t.important;
    }
    // The triangle pockets between the hexagons.
    if second - best < 3.5 && best > AP - 9.0 {
        return t.ink_info;
    }
    // The hexagon interior: a small solid yellow core, then thin
    // concentric hex rings alternating green and purple on the surface
    // ground.
    let green = ALL_TONES[TONE_COUNT - 6 + 3];
    let yellow = ALL_TONES[TONE_COUNT - 6 + 2];
    let purple = ALL_TONES[TONE_COUNT - 6 + 5];
    if best < AP * 0.0896 {
        return yellow;
    }
    let ring = best / (AP * 0.22);
    let frac = ring - ring.floor();
    if frac < 0.09 {
        let ring = ring.floor() as i64;
        let green_first = unit(h) < 0.5;
        return if (ring % 2 == 0) == green_first {
            green
        } else {
            purple
        };
    }
    t.base
}

// ------------------------------------------------- fractal lightning and more
/// Mosaic (light): stone tiles in every one of the theme's base colors,
/// set in dark grout.
fn mosaic(x: i64, y: i64, t: &Tones) -> u8 {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let (d1, d2, cell) = voronoi(p, 16.0, 0x1605);
    if d2 - d1 < 0.9 {
        return t.deep;
    }
    // The surface color leads, then every other base color.
    let palette = [
        t.base,
        t.base,
        t.base,
        t.base,
        t.light,
        t.dark,
        t.faint,
        t.mid,
        t.info,
        t.selection,
        t.important,
    ];
    palette[(hash(cell.0 ^ 0x1606, cell.1) % palette.len() as u64) as usize]
}

// ------------------------- more textures: boards, signs and night skies

/// Side of a carbon-fiber tow, in texels.
const TOW: i64 = 4;

/// Carbon (artificial, dark): carbon fiber cloth, a two-by-two twill of
/// tows, each bundle crossing over and under its neighbours, a sheen
/// running along one diagonal of each.
fn carbon(x: i64, y: i64, t: &Tones) -> u8 {
    let (tx, ty) = (x.div_euclid(TOW), y.div_euclid(TOW));
    let (lx, ly) = (x.rem_euclid(TOW), y.rem_euclid(TOW));
    if lx == 0 || ly == 0 {
        return t.dark;
    }
    let bundle = (tx.div_euclid(2) + ty.div_euclid(2)) & 1 == 0;
    let diag = if bundle { lx + ly } else { lx + (TOW - 1 - ly) };
    let sheen = diag as f32 / (2 * TOW - 2) as f32;
    // Each bundle's own brightness, so the cloth never repeats visibly.
    let mottle = unit(hash(tx.div_euclid(2) ^ 0xcab, ty.div_euclid(2))) * 0.35;
    pick(x, y, 0.2 + sheen * 0.55 + mottle, &[t.dark, t.mid, t.light])
}

/// Spacing of the pegboard's holes, in texels.
const PEG: i64 = 18;

/// Pegboard (artificial, light): a pale workshop board pierced by a
/// regular grid of holes, each a dark pit with a lit rim below it.
fn pegboard(x: i64, y: i64, t: &Tones) -> u8 {
    let (lx, ly) = (
        x.rem_euclid(PEG) as f32 - (PEG - 1) as f32 / 2.0,
        y.rem_euclid(PEG) as f32 - (PEG - 1) as f32 / 2.0,
    );
    let d = (lx * lx + ly * ly).sqrt();
    if d < 2.6 {
        return t.dark;
    }
    if (d - 2.6).abs() < 0.8 && ly > 0.0 {
        return t.light;
    }
    if unit(hash(x ^ 0x9e9, y)) < 0.03 {
        t.mid
    } else {
        t.base
    }
}

// ------------------------------------- ported from spike/wallpapers (round 5)

/// Side of a stump's Voronoi parcel, in texels.
const STUMP_CELL: f32 = 300.0;

/// Stump (light): the plane parcelled out among scattered trees, as a
/// Voronoi mosaic, each parcel filled to its edges with the rings of the
/// tree at its heart: a bullseye about its pith, wide in good years and
/// close in bad, wobbling round the trunk; where two trees' rings meet
/// they simply stop against each other.
fn stump(x: i64, y: i64, t: &Tones) -> u8 {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let (d1, d2, (i, j)) = voronoi(p, STUMP_CELL, 0x57a);
    if d2 - d1 < 1.0 {
        return t.mid;
    }
    // The pith, as `voronoi` placed it.
    let h = hash(i ^ 0x57a, j);
    let c = (
        (i as f32 + 0.1 + 0.8 * unit(h)) * STUMP_CELL,
        (j as f32 + 0.1 + 0.8 * unit(h >> 16)) * STUMP_CELL,
    );
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    let r = d1.max(1e-3);
    if r < 2.5 {
        return t.deep;
    }
    let (ux, uy) = (dx / r, dy / r);
    // The rings wobble round the trunk, each tree its own way.
    let seed = 166 + (h % 7) as i64;
    let wobble = |size: f32| value_noise(ux * size + 17.0, uy * size + 17.0, seed) - 0.5;
    let wobbled = r * (1.0 + 0.06 * wobble(3.0)) + 3.0 * wobble(9.0);
    let years = wobbled / (5.5 + 2.0 * unit(h >> 32));
    let year = years.floor();
    let width = 0.45 + 1.1 * value_noise(year * 0.3, i as f32 * 3.1 + j as f32, 168);
    let f = (years - year) / width;
    if (0.0..0.22).contains(&f) {
        t.dark
    } else if (f < 0.5 && f > 0.0) || unit(hash(x ^ 0x5757, y)) < 0.004 {
        t.mid
    } else {
        t.light
    }
}

/// Side of a shell's Voronoi cell, in texels.
const SHELL_CELL: f32 = 90.0;

/// The fern's cell, in texels: one big fern per cell.
const FERN: (f32, f32) = (320.0, 420.0);

/// One branch of the frond: a segment from (`x`, `y`) at `ang` (0 is
/// up), then two shorter child branches at `depth` levels down.
fn branch(
    segs: &mut [(f32, f32, f32, f32); 320],
    n: &mut usize,
    x: f32,
    y: f32,
    ang: f32,
    len: f32,
    depth: u32,
) {
    let (x1, y1) = (x + len * ang.sin(), y - len * ang.cos());
    if *n < segs.len() {
        segs[*n] = (x, y, x1, y1);
        *n += 1;
    }
    if depth == 0 {
        return;
    }
    branch(segs, n, x1, y1, ang - 0.85, len * 0.55, depth - 1);
    branch(segs, n, x1, y1, ang + 0.85, len * 0.55, depth - 1);
}

/// Distance from (`px`, `py`) to the segment (`a`, `b`).
fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    ((px - (a.0 + t * dx)).powi(2) + (py - (a.1 + t * dy)).powi(2)).sqrt()
}

/// Leaf (light): one big fern fractal per cell - a stem with leaflets
/// branching off both sides, each leaflet itself branched - drawn green
/// (canvas color `"green"`) on a selection-colored background.
fn leaf(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (
        x.rem_euclid(FERN.0 as i64) as f32,
        y.rem_euclid(FERN.1 as i64) as f32,
    );
    let mut segs = [(0.0f32, 0.0, 0.0, 0.0); 320];
    let mut n = 0;
    let (cx, base, top) = (FERN.0 * 0.5, FERN.1 * 0.92, FERN.1 * 0.08);
    let steps = 12;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let y0 = base + (top - base) * t;
        let y1 = base + (top - base) * (t + 1.0 / steps as f32);
        // The stem.
        branch(&mut segs, &mut n, cx, y0, 0.0, (y1 - y0).abs(), 0);
        // A leaflet pair, longer near the base.
        let len = 165.0 * (1.0 - t).powf(0.7) + 14.0;
        branch(&mut segs, &mut n, cx, y0, 0.75, len, 2);
        branch(&mut segs, &mut n, cx, y0, -0.75, len, 2);
    }
    let d = segs[..n]
        .iter()
        .map(|&(a, b, c, d)| seg_dist(fx, fy, (a, b), (c, d)))
        .fold(f32::MAX, f32::min);
    if d < 7.0 {
        ALL_TONES[TONE_COUNT - 6 + 3]
    } else {
        t.selection
    }
}

/// Shell (light): a spiral shell in every Voronoi area, like the stumps
/// but each cell a nautilus: an arm of a logarithmic spiral wound round
/// the cell's own centre, banded in the dark and mid tones on a pale
/// ground, with a dark core.
fn shell(x: i64, y: i64, t: &Tones) -> u8 {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let (d1, d2, (i, j)) = voronoi(p, SHELL_CELL, 0x5e11);
    if d2 - d1 < 1.0 {
        return t.mid;
    }
    // The shell's centre, as `voronoi` placed it.
    let h = hash(i ^ 0x5e11, j);
    let c = (
        (i as f32 + 0.1 + 0.8 * unit(h)) * SHELL_CELL,
        (j as f32 + 0.1 + 0.8 * unit(h >> 16)) * SHELL_CELL,
    );
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    let r = d1.max(1.0);
    if r < 2.0 {
        return t.deep;
    }
    let th = dy.atan2(dx) + unit(h >> 24) * TAU;
    // The spiral arm: in log-radius against angle space it is a line,
    // so band on (ln r - growth * theta) and wobble it a little.
    let growth = 0.22 + 0.08 * unit(h >> 32);
    let wob = 0.25 * value_noise(th.cos() * 2.0 + 5.0, th.sin() * 2.0, 191);
    let s = r.ln() - growth * th + wob;
    let band = s.rem_euclid(0.55);
    if band < 0.16 {
        t.dark
    } else if band < 0.3 {
        t.mid
    } else {
        t.light
    }
}

/// Newton (dark): Newton's method run from every texel towards the
/// roots scattered about it, one to a cell, each weighed down the further
/// it lies, so the plane splits into the basins of the roots it is drawn
/// to, shaded by root, and where basins meet their borders break into
/// the fractal lace of points that cannot decide.
fn newton(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: f32 = 64.0;
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let (gx, gy) = ((p.0 / CELL).floor() as i64, (p.1 / CELL).floor() as i64);
    // The roots near enough to pull, with their weights and names.
    let mut roots = [(0.0f32, 0.0f32, 0.0f32, 0u64); 9];
    let mut count = 0;
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0x2e7, j);
            let r = (
                (i as f32 + unit(h)) * CELL,
                (j as f32 + unit(h >> 16)) * CELL,
            );
            let d = ((p.0 - r.0).powi(2) + (p.1 - r.1).powi(2)).sqrt();
            // Fading to nothing a cell away keeps the field smooth as
            // roots come into and out of reach.
            let w = ((1.0 - d / CELL) * 3.0).clamp(0.0, 1.0);
            if w > 0.0 {
                roots[count] = (r.0, r.1, w, h);
                count += 1;
            }
        }
    }
    let roots = &roots[..count];
    let mut z = p;
    for step in 0..32 {
        // Newton's step for the product of (z - r)^w: z -= 1 / Σ w/(z - r).
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (rx, ry, w, h) in roots {
            let (dx, dy) = (z.0 - rx, z.1 - ry);
            let d2 = dx * dx + dy * dy;
            if d2 < 1.5 {
                // Shade by root, and step by step, so the slow points
                // along the basins' borders show their lace.
                let tone = [t.ink, t.ink1][(h >> 40) as usize % 2];
                return match step {
                    0..=3 => tone,
                    s if s % 2 == 0 => t.ink2,
                    _ => tone,
                };
            }
            a += w * dx / d2;
            b -= w * dy / d2;
        }
        let s2 = a * a + b * b;
        if s2 < 1e-12 {
            break;
        }
        z = (z.0 - a / s2, z.1 + b / s2);
    }
    t.ink3
}

/// Side of a maze cell, in texels.
const MAZE_CELL: i64 = 20;
/// Thickness of a maze wall, in texels.
const MAZE_WALL: i64 = 4;
/// Side of a maze block, in cells: each block is a maze of its own,
/// opened to its neighbours through gaps in the walls between.
const MAZE_BLOCK: i64 = 14;
/// Blocks of maze kept worked out per thread.
const MAZE_KEPT: usize = 16;

/// A block of maze: per cell, whether its wall to the right (bit 0) and
/// below (bit 1) stand.
type MazeBlock = [u8; (MAZE_BLOCK * MAZE_BLOCK) as usize];

/// The maze blocks kept, each with its block coordinates.
type MazeBlocks = Vec<((i64, i64), Box<MazeBlock>)>;

thread_local! {
    /// The blocks worked out lately, by block: texels side by side mostly
    /// fall in the same block, so it is carved once, not per texel.
    static MAZES: std::cell::RefCell<MazeBlocks> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Carves block (`bx`, `by`) by a random walk that backtracks when it is
/// boxed in (depth first), which makes long winding passages with few
/// short dead ends; the same block every time.
fn carve_maze(bx: i64, by: i64) -> Box<MazeBlock> {
    const N: i64 = MAZE_BLOCK;
    let mut walls = Box::new([3u8; (N * N) as usize]);
    let mut seen = [false; (N * N) as usize];
    let mut rng = hash(bx ^ 0x3a5, by) | 1;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let start = (next() % (N * N) as u64) as i64;
    let mut stack = vec![start];
    seen[start as usize] = true;
    while let Some(&cell) = stack.last() {
        let (cx, cy) = (cell % N, cell / N);
        let mut options = [(0i64, 0i64); 4];
        let mut count = 0;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (cx + dx, cy + dy);
            if (0..N).contains(&nx) && (0..N).contains(&ny) && !seen[(ny * N + nx) as usize] {
                options[count] = (dx, dy);
                count += 1;
            }
        }
        if count == 0 {
            stack.pop();
            continue;
        }
        let (dx, dy) = options[(next() % count as u64) as usize];
        let (nx, ny) = (cx + dx, cy + dy);
        // Knock down the wall between: it belongs to the left or upper cell.
        match (dx, dy) {
            (1, 0) => walls[cell as usize] &= !1,
            (-1, 0) => walls[(ny * N + nx) as usize] &= !1,
            (0, 1) => walls[cell as usize] &= !2,
            _ => walls[(ny * N + nx) as usize] &= !2,
        }
        let id = ny * N + nx;
        seen[id as usize] = true;
        stack.push(id);
    }
    walls
}

/// The walls of cell (`cx`, `cy`) in its block: right (bit 0) and below
/// (bit 1), with the gaps between blocks opened.
fn maze_walls(cx: i64, cy: i64) -> u8 {
    let (bx, by) = (cx.div_euclid(MAZE_BLOCK), cy.div_euclid(MAZE_BLOCK));
    let (lx, ly) = (cx.rem_euclid(MAZE_BLOCK), cy.rem_euclid(MAZE_BLOCK));
    let mut walls = MAZES.with(|kept| {
        let mut kept = kept.borrow_mut();
        if let Some((_, block)) = kept.iter().find(|(key, _)| *key == (bx, by)) {
            return block[(ly * MAZE_BLOCK + lx) as usize];
        }
        let block = carve_maze(bx, by);
        let walls = block[(ly * MAZE_BLOCK + lx) as usize];
        if kept.len() == MAZE_KEPT {
            kept.remove(0);
        }
        kept.push(((bx, by), block));
        walls
    });
    // Between blocks: two gaps a side, agreed by both blocks.
    let gaps = |salt: i64, i: i64, j: i64, at: i64| {
        let h = hash(i ^ salt, j);
        at == (h % MAZE_BLOCK as u64) as i64 || at == ((h >> 20) % MAZE_BLOCK as u64) as i64
    };
    if lx == MAZE_BLOCK - 1 {
        walls = if gaps(0x3a1, bx, by, ly) {
            walls & !1
        } else {
            walls | 1
        };
    }
    if ly == MAZE_BLOCK - 1 {
        walls = if gaps(0x3a2, bx, by, lx) {
            walls & !2
        } else {
            walls | 2
        };
    }
    walls
}

/// Maze (dark): a perfect, winding maze in every block, carved by a
/// random walk that backtracks, with thick walls and wide passages; the
/// blocks open into each other, so the maze runs on without end.
fn maze(x: i64, y: i64, t: &Tones) -> u8 {
    let (cx, cy) = (x.div_euclid(MAZE_CELL), y.div_euclid(MAZE_CELL));
    let (lx, ly) = (x.rem_euclid(MAZE_CELL), y.rem_euclid(MAZE_CELL));
    // Walls sit at the right and bottom of a cell.
    let edge = MAZE_CELL - MAZE_WALL;
    let (right, below) = (lx >= edge, ly >= edge);
    if !right && !below {
        return t.ink;
    }
    let wall = if right && below {
        // The post at the corner always stands.
        true
    } else if right {
        maze_walls(cx, cy) & 1 != 0
    } else {
        maze_walls(cx, cy) & 2 != 0
    };
    if !wall {
        return t.ink;
    }
    // Lit along the top and left of each wall, as if raised.
    let lit = (right && lx == edge) || (below && ly == edge);
    if lit {
        t.ink3
    } else {
        t.ink2
    }
}

/// Warp (dark): smooth noise looked up not where the texel is but where a
/// second noise sends it, which is itself looked up where a third sends
/// it, drawn as contours: marbling no fluid made, folding over itself
/// with no scale or direction to it.
fn warp(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32 / 110.0, y as f32 / 110.0);
    let f = |x: f32, y: f32, seed: i64| fbm(x, y, seed, 3);
    let q = (f(fx, fy, 131), f(fx + 5.2, fy + 1.3, 135));
    let r = (
        f(fx + 4.0 * q.0 + 1.7, fy + 4.0 * q.1 + 9.2, 139),
        f(fx + 4.0 * q.0 + 8.3, fy + 4.0 * q.1 + 2.8, 143),
    );
    let v = f(fx + 4.0 * r.0, fy + 4.0 * r.1, 147);
    let band = (v * 14.0).fract();
    if band < 0.12 {
        t.ink2
    } else if (r.0 - r.1).abs() < 0.04 || q.0 > 0.62 {
        t.ink1
    } else {
        t.ink
    }
}

/// The logistic map's growth rates along the plane, folded back and
/// forth between the edges of its most tangled stretch so the plane never
/// runs out of it, and bent so the folds never line up.
fn lyapunov_rates(x: i64, y: i64) -> (f32, f32) {
    let (fx, fy) = (x as f32, y as f32);
    let fold = |v: f32, period: f32| ((v / period).rem_euclid(2.0) - 1.0).abs();
    let bend = 260.0 * fbm(fx / 500.0, fy / 500.0, 151, 2);
    let a = 2.7 + 1.28 * fold(fx + bend, 733.0);
    let b = 2.7 + 1.28 * fold(fy - bend * 0.7, 547.0);
    (a, b)
}

/// Lyapunov (light): each texel a logistic map x → r·x·(1 − x) whose rate
/// r swaps between two values by turns, the texel's position
/// choosing the two; shaded by whether the orbit settles (and how fast)
/// or goes chaotic, which carves out sharp spurs and shells in no shape
/// anyone would draw.
fn lyapunov(x: i64, y: i64, t: &Tones) -> u8 {
    const PATTERN: [bool; 2] = [true, false];
    let (a, b) = lyapunov_rates(x, y);
    let mut v = 0.5f32;
    // Settle first, then measure the mean log of the slope, a few
    // factors at a time.
    for n in 0..20 {
        let r = if PATTERN[n % 2] { a } else { b };
        v = r * v * (1.0 - v);
    }
    let (mut sum, mut product) = (0.0f32, 1.0f32);
    for n in 0..30 {
        let r = if PATTERN[n % 2] { a } else { b };
        product *= (r * (1.0 - 2.0 * v)).abs().max(1e-6);
        v = r * v * (1.0 - v);
        if n % 5 == 4 {
            sum += product.ln();
            product = 1.0;
        }
    }
    let exponent = sum / 30.0;
    if exponent > 0.0 {
        // Chaos: the plain ground.
        t.base
    } else if exponent < -1.1 {
        // The superstable seams, where the orbit locks on hardest.
        t.dark
    } else if exponent > -0.12 || (exponent * 3.0).fract() < -0.88 {
        // The edge of chaos, and contours through the calm.
        t.mid
    } else {
        t.base
    }
}

/// Side of a Chladni plate, in texels.
const PLATE: f32 = 84.0;

/// Chladni (light): a mosaic of square plates, each ringing in its own pair
/// of modes, drawn where sand would gather: on the lines that stay still.
/// Every plate's edges are still too, so the plates join seamlessly.
fn chladni(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let (i, j) = ((fx / PLATE).floor() as i64, (fy / PLATE).floor() as i64);
    let (u, v) = (fx / PLATE - i as f32, fy / PLATE - j as f32);
    let h = hash(i ^ 0xc4d, j);
    let n = 1.0 + (h % 7) as f32;
    let m = n + 1.0 + ((h >> 8) % 5) as f32;
    let sign = if h & 0x10000 == 0 { 1.0 } else { -1.0 };
    let (nu, nv, mu, mv) = (n * PI * u, n * PI * v, m * PI * u, m * PI * v);
    let f = nu.sin() * mv.sin() + sign * mu.sin() * nv.sin();
    // The slope across the plate, to keep the lines one texel wide.
    let du = n * PI * nu.cos() * mv.sin() + sign * m * PI * mu.cos() * nv.sin();
    let dv = m * PI * nu.sin() * mv.cos() + sign * n * PI * mu.sin() * nv.cos();
    let slope = (du * du + dv * dv).sqrt() / PLATE;
    let distance = f.abs() / slope.max(1e-4);
    if distance < 0.6 {
        t.dark
    } else if distance < 1.6 && unit(hash(x ^ 0xc5c5, y)) < 0.35 {
        // Loose sand beside the lines.
        t.mid
    } else {
        t.base
    }
}

/// Fireball (dark): a continuous cloudy firestorm rather than a grid:
/// seven octaves of self-warped noise, banded from the surface color at
/// the hot core through dithered and solid octaves of yellow, orange and
/// red down to the ink ground, never getting light again.
fn fireball(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32, y as f32);
    // Billows warped by themselves, so the fire stays cloudy and
    // continuous across the whole plane.
    let w = (
        fx + 18.0 * value_noise(fx / 90.0, fy / 90.0, 31),
        fy + 18.0 * value_noise(fx / 90.0, fy / 90.0, 32),
    );
    let n = fbm(w.0 / 110.0, w.1 / 110.0, 77, 7);
    let glow = fbm(fx / 34.0, fy / 34.0, 78, 5);
    // One brightness axis, lightest to darkest; the glow only nudges it.
    let n = n * 0.85 + glow * 0.15;
    // The fire's colors from the hot core out: surface, then the
    // canvas yellow, orange and red, down to the ink ground. Each color
    // is a solid octave a third the size of the dithered octave that
    // follows it into the next color; surface's share is about 10%
    // smaller than the others'.
    let red = ALL_TONES[TONE_COUNT - 6];
    let orange = ALL_TONES[TONE_COUNT - 6 + 1];
    let yellow = ALL_TONES[TONE_COUNT - 6 + 2];
    let segs: [(f32, u8, u8); 4] = [
        (0.9, t.base, yellow),
        (1.0, yellow, orange),
        (1.0, orange, red),
        (1.0, red, t.ink),
    ];
    let ground = 0.75f32;
    let total: f32 = segs.iter().map(|(w, _, _)| w).sum::<f32>() + ground;
    // Cold coordinate: 0 at the hottest, `total` at the end of the ink.
    let c = (1.0 - n.clamp(0.0, 1.0)) * total;
    let mut acc = 0.0;
    for (w, solid, next) in segs {
        if c < acc + w {
            let f = (c - acc) / w;
            if f < 0.25 || bayer(x, y) < (f - 0.25) / 0.75 {
                return solid;
            }
            return next;
        }
        acc += w;
    }
    t.ink
}

/// Bitfield (light): the bits of (x xor y) times (x and y), shifted down:
/// arithmetic on the binary digits of the coordinates, which tiles the
/// plane with blocks of hatching, nested triangles and staircases that
/// change at every power of two; zoomed in two texels and drawn in the
/// darkest and lightest tones over the surface.
fn bitfield(x: i64, y: i64, t: &Tones) -> u8 {
    let (a, b) = (((x + (1 << 20)) >> 1) as u64, ((y + (1 << 20)) >> 1) as u64);
    let v = ((a ^ b).wrapping_mul(a & b) >> 8) & 3;
    match v {
        0 => t.dark,
        3 if (a ^ b) % 9 == 0 => t.light,
        _ => t.base,
    }
}

#[cfg(test)]
mod tests {
    use super::super::TONES;
    use super::*;

    /// The share of the most common tone over a square of `shade`, and
    /// how many tones it uses.
    fn spread(shade: Shade) -> (f32, usize) {
        let mut counts = [0usize; 32];
        let size = 240;
        for y in -size / 2..size / 2 {
            for x in -size / 2..size / 2 {
                counts[shade(x * 3 + 1000, y * 2 - 500, &TONES) as usize] += 1;
                counts[shade(x, y, &TONES) as usize] += 1;
            }
        }
        let total: usize = counts.iter().sum();
        let top = *counts.iter().max().unwrap() as f32 / total as f32;
        (top, counts.iter().filter(|c| **c > 0).count())
    }

    #[test]
    fn every_new_texture_has_a_ground_and_a_pattern() {
        for wallpaper in Wallpaper::ALL {
            let Some(shade) = shade(wallpaper) else {
                continue;
            };
            let (top, tones) = spread(shade);
            assert!(top > 0.3, "{}: ground only {top}", wallpaper.name());
            assert!(top < 0.97, "{}: nearly plain, {top}", wallpaper.name());
            assert!(tones >= 2, "{}", wallpaper.name());
        }
    }

    #[test]
    fn the_extra_textures_are_all_listed() {
        let count = Wallpaper::ALL
            .iter()
            .filter(|w| shade(**w).is_some())
            .count();
        assert_eq!(count, 36);
    }

    /// The mosaic really does use every one of the theme's base colors.
    #[test]
    fn the_mosaic_uses_every_base_theme_color() {
        let shade = shade(Wallpaper::Mosaic).unwrap();
        let size = 240;
        let mut counts = [0usize; 32];
        for y in -size / 2..size / 2 {
            for x in -size / 2..size / 2 {
                counts[shade(x, y, &TONES) as usize] += 1;
            }
        }
        for tone in [
            TONES.light,
            TONES.base,
            TONES.dark,
            TONES.faint,
            TONES.info,
            TONES.selection,
            TONES.important,
        ] {
            assert!(counts[tone as usize] > 0, "tone {tone} never used");
        }
    }

    /// The accent wallpapers keep their info and important colors subtle:
    /// present enough to read as colored, never enough to distract.
    #[test]
    fn accent_wallpapers_keep_info_and_important_subtle() {
        let accents = [
            TONES.info,
            TONES.important,
            TONES.ink_info,
            TONES.ink_info2,
            TONES.ink_imp,
        ];
        for name in ["arcade"] {
            let wallpaper = Wallpaper::parse(name).unwrap();
            let shade = shade(wallpaper).unwrap();
            let size = 240;
            let mut count = 0usize;
            for y in -size / 2..size / 2 {
                for x in -size / 2..size / 2 {
                    if accents.contains(&shade(x, y, &TONES)) {
                        count += 1;
                    }
                }
            }
            let share = count as f32 / (size * size) as f32;
            assert!(share > 0.004, "{name}: accent share {share}, invisible");
            assert!(share < 0.12, "{name}: accent share {share}, distracting");
        }
    }

    #[test]
    fn new_textures_do_not_repeat_over_a_screen() {
        for wallpaper in Wallpaper::ALL {
            let Some(shade) = shade(wallpaper) else {
                continue;
            };
            for step in [64, 128, 256] {
                let differs = (0..64)
                    .any(|y| (0..64).any(|x| shade(x, y, &TONES) != shade(x + step, y, &TONES)));
                assert!(differs, "{} repeats every {step}", wallpaper.name());
            }
        }
    }

    #[test]
    fn dithering_picks_between_neighbouring_tones() {
        let tones = [3, 8, 9];
        assert_eq!(pick(0, 0, 0.0, &tones), 3);
        assert_eq!(pick(1, 3, 1.0, &tones), 9);
        let half: Vec<u8> = (0..16).map(|i| pick(i % 4, i / 4, 0.25, &tones)).collect();
        assert!(half.iter().all(|t| *t == 3 || *t == 8));
        assert_eq!(half.iter().filter(|t| **t == 8).count(), 8);
    }
}

#[cfg(test)]
mod trig_tests {
    use super::*;

    #[test]
    fn the_cheap_sine_and_cosine_are_within_a_thousandth() {
        for i in -2000..2000 {
            let turns = i as f32 / 997.0;
            let (sin, cos) = ((turns * TAU).sin(), (turns * TAU).cos());
            assert!((sin_turns(turns) - sin).abs() < 0.0011, "sin {turns}");
            assert!((cos_turns(turns) - cos).abs() < 0.0011, "cos {turns}");
        }
    }
}
