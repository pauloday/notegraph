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

use super::{bayer, hash, unit, value_noise, Shade, Tones};

/// The texture for `wallpaper`, if it is one of these.
pub(super) fn shade(wallpaper: Wallpaper) -> Option<Shade> {
    Some(match wallpaper {
        Wallpaper::Woodgrain => woodgrain,
        Wallpaper::Stump => stump,
        Wallpaper::Topo => topo,
        Wallpaper::Circuit => circuit,
        Wallpaper::Metropolis => metropolis,
        Wallpaper::Arcade => arcade,
        Wallpaper::Ripples => ripples,
        Wallpaper::Newton => newton,
        Wallpaper::Maze => maze,
        Wallpaper::RipplesLight => ripples_light,
        Wallpaper::Warp => warp,
        Wallpaper::Lyapunov => lyapunov,
        Wallpaper::Chladni => chladni,
        Wallpaper::Bitfield => bitfield,
        Wallpaper::Ulam => ulam,
        Wallpaper::Turing => turing,
        Wallpaper::TuringLight => turing_light,
        Wallpaper::Fizz => fizz,
        Wallpaper::Truchet => truchet,
        Wallpaper::Terrazzo => terrazzo,
        Wallpaper::Parquet => parquet,
        Wallpaper::Dunes => dunes,
        Wallpaper::Craquelure => craquelure,
        Wallpaper::Marble => marble,
        Wallpaper::Linen => linen,
        Wallpaper::Treadplate => treadplate,
        Wallpaper::Residue => residue,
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

/// `t` with the light tones in the dark ones' places: the surface for the
/// text, and the blends toward the border for the steps toward dim, so a
/// texture drawn for a dark ground comes out light.
fn on_light(t: &Tones) -> Tones {
    Tones {
        ink: t.base,
        ink1: t.mid,
        ink2: t.dark,
        ink3: t.deep,
        ..*t
    }
}

/// A random number from 0 to 1 for cell (`i`, `j`) and `salt`.
fn rnd(i: i64, j: i64, salt: i64) -> f32 {
    unit(hash(i.wrapping_mul(31).wrapping_add(salt), j))
}

// ---------------------------------------------------------------- nature

/// The grid knots are scattered on, one or none to a cell, in texels:
/// wider than tall, as knots are drawn out along the grain.
const KNOT_CELL: (f32, f32) = (240.0, 110.0);

/// Woodgrain (light): one unbroken slab of pale timber, its growth rings running along it
/// in long wavering lines that part and flow round the knots as water
/// round a stone (the streamlines about a cylinder), each knot a tight
/// whorl of rings of its own.
fn woodgrain(x: i64, y: i64, t: &Tones) -> u8 {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let mut d = fy
        // Strong enough in places to fold the rings into the closed
        // loops and arches of flat-sawn figure.
        + 150.0 * fbm(fx / 460.0, fy / 240.0, 21, 3)
        + 6.0 * value_noise(fx / 130.0, fy / 70.0, 25)
        + 1.0 * value_noise(fx / 34.0, fy / 7.0, 22);
    let (gx, gy) = (
        (fx / KNOT_CELL.0).floor() as i64,
        (fy / KNOT_CELL.1).floor() as i64,
    );
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0x6b07, j);
            if unit(h) > 0.55 {
                continue;
            }
            let c = (
                (i as f32 + 0.2 + 0.6 * unit(h >> 16)) * KNOT_CELL.0,
                (j as f32 + 0.2 + 0.6 * unit(h >> 32)) * KNOT_CELL.1,
            );
            let size = 4.0 + 8.0 * unit(h >> 48).powi(2);
            let (dx, dy) = (fx - c.0, fy - c.1);
            // Stretched along the grain.
            let dk = ((dx / 2.2).powi(2) + dy * dy).sqrt();
            if dk < size {
                // The knot: rings of its own about its heart, darker.
                return if dk < size * 0.3 || (dk / 2.0).fract() < 0.5 {
                    t.dark
                } else {
                    t.mid
                };
            }
            if dk < size + 1.5 {
                return t.dark;
            }
            // Flow round it: the stream function of a cylinder of radius
            // `a`, faded to nothing within reach so neighbours stay smooth
            // (reach stays under a cell, all a 3×3 search can see).
            let a = size * 1.7;
            let reach = size * 8.5;
            let fade = (1.0 - dk / reach).max(0.0).powi(2);
            d -= dy * (a * a / (dk * dk)) * fade;
        }
    }
    // Rays: rare short streaks along the grain.
    if unit(hash(x.div_euclid(5) ^ 0x4a4a, y)) < 0.003 {
        return t.mid;
    }
    // Rings about eight texels apart, nudged wider and closer: the noise
    // shifts each ring rather than scaling the spacing, which would
    // crowd the rings ever tighter the further they lie from the origin.
    let rings = d / 8.0 + 0.8 * value_noise(fx / 500.0, fy / 60.0, 23);
    let f = rings.rem_euclid(1.0);
    // Paler and darker stretches of the slab, as in real timber.
    let pale = value_noise(fx / 420.0, fy / 140.0, 24) > 0.55;
    match (f < 0.16, f < 0.32, pale) {
        (true, _, _) => t.dark,
        (false, true, _) => t.mid,
        (false, false, true) => t.light,
        (false, false, false) => t.base,
    }
}

/// Side of the cells stumps are scattered on, one to a cell, in texels.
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

// ------------------------------------------------------ playful and busy

/// Arcade (dark): the carpet of an arcade or a paper cup of the 1990s:
/// big squiggles, zigzags, lightning bolts, solid and hollow triangles,
/// crescents, rings and confetti strewn every which way in muted tints
/// of the theme's accents, some squiggles with a second tint riding
/// beside them like the cup's swash.
fn arcade(x: i64, y: i64, t: &Tones) -> u8 {
    const CELL: i64 = 28;
    /// How far a shape reaches from its centre, in texels.
    const REACH: f32 = 26.0;
    let (gx, gy) = (x.div_euclid(CELL), y.div_euclid(CELL));
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let tints = [
        t.ink_info2,
        t.ink_imp,
        t.ink_sel,
        t.ink3,
        t.ink_info,
        t.ink_imp,
    ];
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let h = hash(i ^ 0xa4c, j);
            if unit(h) > 0.72 {
                continue;
            }
            let c = (
                (i as f32 + unit(h >> 8)) * CELL as f32,
                (j as f32 + unit(h >> 20)) * CELL as f32,
            );
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            if dx.abs() > REACH || dy.abs() > REACH {
                continue;
            }
            let angle = unit(h >> 32) * PI;
            let (ca, sa) = (angle.cos(), angle.sin());
            let (u, v) = (dx * ca + dy * sa, -dx * sa + dy * ca);
            let tint = tints[((h >> 44) % tints.len() as u64) as usize];
            let second = tints[((h >> 47) % tints.len() as u64) as usize];
            let size = 0.8 + 0.5 * rnd(i, j, 0xa4d);
            let (u, v) = (u / size, v / size);
            let hit = match (h >> 56) % 9 {
                // A squiggle, thick, with a thinner one of another tint
                // riding beside it.
                0 | 1 => {
                    let wave = 3.5 * sin_turns(u / 10.0);
                    if u.abs() < 16.0 && (v - wave).abs() < 1.2 {
                        Some(tint)
                    } else if u.abs() < 13.0 && (v - wave - 3.6).abs() < 0.6 {
                        Some(second)
                    } else {
                        None
                    }
                }
                // A zigzag.
                2 => {
                    let tri = ((u / 4.0).rem_euclid(2.0) - 1.0).abs() * 6.0 - 3.0;
                    (u.abs() < 14.0 && (v - tri).abs() < 1.0).then_some(tint)
                }
                // A lightning bolt: three strokes, the middle back across.
                3 => {
                    let stroke = |a: (f32, f32), b: (f32, f32)| {
                        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                        let k = (((u - a.0) * ex + (v - a.1) * ey) / (ex * ex + ey * ey))
                            .clamp(0.0, 1.0);
                        let (qx, qy) = (a.0 + k * ex - u, a.1 + k * ey - v);
                        qx * qx + qy * qy < 1.4
                    };
                    let bolt = stroke((-10.0, -6.0), (2.0, -1.0))
                        || stroke((2.0, -1.0), (-3.0, 2.0))
                        || stroke((-3.0, 2.0), (10.0, 7.0));
                    bolt.then_some(tint)
                }
                // A triangle, hollow or solid.
                4 | 5 => {
                    let r = 8.0;
                    let d = (0..3)
                        .map(|k| {
                            let a = k as f32 * TAU / 3.0;
                            u * a.cos() + v * a.sin()
                        })
                        .fold(f32::MIN, f32::max);
                    let solid = (h >> 56) % 9 == 5;
                    let inside = d < r * 0.5;
                    let edge = (d - r * 0.5).abs() < 0.9;
                    ((solid && inside) || edge).then_some(tint)
                }
                // A crescent.
                6 => {
                    let d1 = (u * u + v * v).sqrt();
                    let d2 = ((u - 3.0).powi(2) + v * v).sqrt();
                    (d1 < 7.0 && d2 > 6.2).then_some(tint)
                }
                // A ring with a dot in it.
                7 => {
                    let d = (u * u + v * v).sqrt();
                    ((d - 6.0).abs() < 0.9 || d < 1.6).then_some(tint)
                }
                // Confetti: a handful of chunky dots in two tints.
                _ => (0..6).find_map(|k| {
                    let ox = (rnd(i, j, k) - 0.5) * 30.0;
                    let oy = (rnd(j, i, k) - 0.5) * 30.0;
                    let near = (dx - ox).abs() < 1.5 && (dy - oy).abs() < 1.5;
                    near.then_some(if k % 2 == 0 { tint } else { second })
                }),
            };
            if let Some(tone) = hit {
                return tone;
            }
        }
    }
    if unit(hash(x ^ 0xa1a1, y)) < 0.008 {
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
            let stream = value_noise(cx / 40.0, j as f32 / 24.0, 111);
            let h = hash(i ^ 0xf122, j);
            // Streams thick with bubbles, and between them still a few:
            // no broad empty stretches.
            let density = (0.42 + (stream - 0.4) * 1.2).clamp(0.32, 0.85);
            if unit(h) > density {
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

/// Truchet (dark): the arcs again, quieter: each tile two pairs of thin
/// concentric quarter circles about opposite corners, so they join into
/// winding pipes.
fn truchet(x: i64, y: i64, t: &Tones) -> u8 {
    const TILE: i64 = 16;
    let (tx, ty) = (x.div_euclid(TILE), y.div_euclid(TILE));
    let (mut lx, ly) = (x.rem_euclid(TILE), y.rem_euclid(TILE));
    if hash(tx ^ 0x7c, ty) & 1 == 0 {
        lx = TILE - 1 - lx;
    }
    let size = TILE as f32;
    let (px, py) = (lx as f32 + 0.5, ly as f32 + 0.5);
    let d1 = (px * px + py * py).sqrt();
    let d2 = ((size - px).powi(2) + (size - py).powi(2)).sqrt();
    for d in [d1, d2] {
        for r in [size / 2.0 - 2.5, size / 2.0 + 2.5] {
            if (d - r).abs() < 0.5 {
                return t.ink2;
            }
        }
        if (d - size / 2.0).abs() < 2.0 {
            return t.ink1;
        }
    }
    t.ink
}

/// The height of the pond at (`x`, `y`) for [`ripples`]: rings spreading
/// from drops scattered one to a cell, each fading with distance, added
/// together.
fn ripple_height(x: i64, y: i64) -> f32 {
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
    sum
}

/// Ripples (dark): rings spreading from drops scattered over a pond,
/// their crests and troughs adding up where they cross into moire beats.
fn ripples(x: i64, y: i64, t: &Tones) -> u8 {
    match ripple_height(x, y) {
        h if h > 0.45 => t.ink2,
        h if h > 0.12 => t.ink1,
        _ => t.ink,
    }
}

/// Ripples, light: the same pond on the surface, crests in the border
/// color with their shoulders between, and the troughs lit.
fn ripples_light(x: i64, y: i64, t: &Tones) -> u8 {
    match ripple_height(x, y) {
        h if h > 0.45 => t.dark,
        h if h > 0.12 => t.mid,
        h if h < -0.55 => t.light,
        _ => t.base,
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
            // Full weight for most, so they compete evenly and their
            // borders fray into the fractal; fading only at the rim.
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

/// Turing, light: the same labyrinths on the surface, in the border's
/// blends.
fn turing_light(x: i64, y: i64, t: &Tones) -> u8 {
    turing(x, y, &on_light(t))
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

/// Side of a maze cell, wall included, in texels.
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
    let t = &on_light(t);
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
        t.ink
    } else if exponent < -1.1 {
        // The superstable seams, where the orbit locks on hardest.
        t.ink2
    } else if exponent > -0.12 || (exponent * 3.0).fract() < -0.88 {
        // The edge of chaos, and contours through the calm.
        t.ink1
    } else {
        t.ink
    }
}

/// Side of a Chladni plate, in texels.
const PLATE: f32 = 84.0;

/// Chladni (light): a mosaic of square plates, each ringing in its own pair
/// of modes, drawn where sand would gather: on the lines that stay still.
/// Every plate's edges are still too, so the plates join seamlessly.
fn chladni(x: i64, y: i64, t: &Tones) -> u8 {
    let t = &on_light(t);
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
        t.ink2
    } else if distance < 1.6 && unit(hash(x ^ 0xc5c5, y)) < 0.35 {
        // Loose sand beside the lines.
        t.ink1
    } else {
        t.ink
    }
}

/// Bitfield (light): the bits of (x xor y) times (x and y), shifted down:
/// arithmetic on the binary digits of the coordinates, which tiles the
/// plane with blocks of hatching, nested triangles and staircases that
/// change at every power of two.
fn bitfield(x: i64, y: i64, t: &Tones) -> u8 {
    let t = &on_light(t);
    let (a, b) = ((x + (1 << 20)) as u64, (y + (1 << 20)) as u64);
    let v = ((a ^ b).wrapping_mul(a & b) >> 9) & 3;
    match v {
        0 => t.ink1,
        3 if (a ^ b) % 9 == 0 => t.ink2,
        _ => t.ink,
    }
}

/// Whether `n` is prime: trial division by the small primes, then
/// Miller-Rabin with bases that decide every 64-bit number.
fn is_prime(n: u64) -> bool {
    const SMALL: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    if n < 2 {
        return false;
    }
    for p in SMALL {
        if n.is_multiple_of(p) {
            return n == p;
        }
    }
    let mul = |a: u64, b: u64| ((a as u128 * b as u128) % n as u128) as u64;
    let pow = |mut b: u64, mut e: u64| {
        let mut r = 1;
        while e > 0 {
            if e & 1 == 1 {
                r = mul(r, b);
            }
            b = mul(b, b);
            e >>= 1;
        }
        r
    };
    let (mut d, mut s) = (n - 1, 0);
    while d % 2 == 0 {
        d /= 2;
        s += 1;
    }
    SMALL.iter().all(|&base| {
        let mut v = pow(base, d);
        if v == 1 || v == n - 1 {
            return true;
        }
        for _ in 1..s {
            v = mul(v, v);
            if v == n - 1 {
                return true;
            }
        }
        false
    })
}

/// Where (`x`, `y`) falls on a square spiral wound out from the origin,
/// counting from 1.
fn spiral_index(x: i64, y: i64) -> u64 {
    let k = x.abs().max(y.abs());
    if k == 0 {
        return 1;
    }
    // The ring of side 2k + 1 starts after (2k − 1)² numbers.
    let start = (2 * k - 1) * (2 * k - 1);
    let offset = if x == k && y > -k {
        y + k
    } else if y == k {
        2 * k + (k - x)
    } else if x == -k {
        4 * k + (k - y)
    } else {
        6 * k + (x + k)
    };
    (start + offset) as u64
}

/// Ulam (light): the counting numbers wound in a square spiral, two texels
/// a number, the primes picked out. Nobody knows why they crowd onto
/// diagonals as they do; the plane is full of their streaks and gaps.
fn ulam(x: i64, y: i64, t: &Tones) -> u8 {
    let t = &on_light(t);
    let (i, j) = (x.div_euclid(2), y.div_euclid(2));
    let n = spiral_index(i, j);
    let corner = (x.rem_euclid(2), y.rem_euclid(2)) == (0, 0);
    if is_prime(n) {
        if corner {
            t.ink3
        } else {
            t.ink1
        }
    } else if is_prime(n + 2) && corner {
        // The partner of a twin prime, fainter.
        t.ink1
    } else {
        t.ink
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
    fn every_texture_but_the_old_ones_is_drawn_here() {
        let old = [
            Wallpaper::Stipple,
            Wallpaper::Arcs,
            Wallpaper::Starfield,
            Wallpaper::Granite,
        ];
        for wallpaper in Wallpaper::ALL {
            let here = shade(wallpaper).is_some();
            assert_eq!(here, !old.contains(&wallpaper), "{}", wallpaper.name());
        }
    }

    #[test]
    fn a_maze_block_is_one_passage_without_loops() {
        // A tree over every cell has one opening fewer than it has cells,
        // and reaches them all.
        let block = carve_maze(3, -7);
        let n = MAZE_BLOCK;
        let open: usize = (0..n * n)
            .map(|c| {
                let (x, y) = (c % n, c / n);
                let right = x + 1 < n && block[c as usize] & 1 == 0;
                let down = y + 1 < n && block[c as usize] & 2 == 0;
                right as usize + down as usize
            })
            .sum();
        assert_eq!(open as i64, n * n - 1);
        let mut seen = vec![false; (n * n) as usize];
        let mut stack = vec![0i64];
        seen[0] = true;
        while let Some(c) = stack.pop() {
            let (x, y) = (c % n, c / n);
            let mut go = |to: i64| {
                if !seen[to as usize] {
                    seen[to as usize] = true;
                    stack.push(to);
                }
            };
            if x + 1 < n && block[c as usize] & 1 == 0 {
                go(c + 1);
            }
            if y + 1 < n && block[c as usize] & 2 == 0 {
                go(c + n);
            }
            if x > 0 && block[(c - 1) as usize] & 1 == 0 {
                go(c - 1);
            }
            if y > 0 && block[(c - n) as usize] & 2 == 0 {
                go(c - n);
            }
        }
        assert!(seen.iter().all(|s| *s), "every cell reached");
        assert_eq!(carve_maze(3, -7), block, "the same block every time");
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
