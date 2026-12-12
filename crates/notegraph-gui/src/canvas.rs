//! Minimal 2D drawing: solid rectangles and anti-aliased glyph masks.
//!
//! This is all the 2D graphics the editor needs, so no 2D graphics library
//! is pulled in. A [`Canvas`] either draws straight onto a `0RGB` `u32`
//! framebuffer (software rendering), or records the draws in a
//! [`Recording`] for the GPU renderer to replay.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use notegraph_core::settings::BorderTheme;

use crate::backdrop::Tile;

/// A color packed as `0x00RRGGBB`, the pixel format frames are presented in.
pub type Rgb = u32;

#[cfg(test)]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// Where a canvas's drawing goes.
enum Target<'a> {
    Pixels(&'a mut [u32]),
    Record(&'a mut Recording),
}

/// A mutable view of a framebuffer, or of a recording of one. All drawing
/// is clipped to its bounds and to the current clip rectangle.
pub struct Canvas<'a> {
    target: Target<'a>,
    width: usize,
    height: usize,
    /// Half-open pixel bounds drawing is limited to: (x0, y0, x1, y1).
    clip: (usize, usize, usize, usize),
}

impl<'a> Canvas<'a> {
    /// Wraps `pixels`, which must hold exactly `width * height` pixels in
    /// row-major order.
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Self {
        assert_eq!(pixels.len(), width * height, "framebuffer size mismatch");
        Self {
            target: Target::Pixels(pixels),
            width,
            height,
            clip: (0, 0, width, height),
        }
    }

    /// Records drawing into `recording`, which is emptied first and sized
    /// `width`×`height`.
    pub fn record(recording: &'a mut Recording, width: usize, height: usize) -> Self {
        recording.reset(width, height);
        Self {
            target: Target::Record(recording),
            width,
            height,
            clip: (0, 0, width, height),
        }
    }

    /// The canvas's width and height, in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Limits drawing to the given rectangle (within the canvas).
    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = (0, 0, self.width, self.height);
        self.clip = self.clip_rect(x, y, w, h).unwrap_or((0, 0, 0, 0));
    }

    /// Removes the clip rectangle.
    pub fn reset_clip(&mut self) {
        self.clip = (0, 0, self.width, self.height);
    }

    /// Fills the whole canvas, ignoring the clip rectangle.
    pub fn clear(&mut self, color: Rgb) {
        match &mut self.target {
            Target::Pixels(pixels) => pixels.fill(color),
            Target::Record(recording) => {
                // Everything drawn so far is covered.
                recording.ops.clear();
                let (w, h) = (self.width as i32, self.height as i32);
                recording.ops.push(Op::Fill {
                    rect: [0, 0, w, h],
                    color,
                });
            }
        }
    }

    /// Fills the rectangle at (`x`, `y`) of size `w`×`h`.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w, h) else {
            return;
        };
        match &mut self.target {
            Target::Pixels(pixels) => {
                for row in y0..y1 {
                    pixels[row * self.width + x0..row * self.width + x1].fill(color);
                }
            }
            Target::Record(recording) => recording.ops.push(Op::Fill {
                rect: [x0, y0, x1, y1].map(|v| v as i32),
                color,
            }),
        }
    }

    /// Paints everything inside the clip in squares of `size` pixels laid
    /// from `origin`: square (`tx`, `ty`), counted from the one whose
    /// top-left corner is `origin`, takes `texel(tx, ty)`, called once per
    /// square drawn.
    pub fn fill_texels(
        &mut self,
        size: i32,
        origin: (i32, i32),
        mut texel: impl FnMut(i64, i64) -> Rgb,
    ) {
        let size = size.max(1) as i64;
        let (x0, y0, x1, y1) = self.clip;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let index = |p: usize, o: i32| (p as i64 - o as i64).div_euclid(size);
        // Where square `t` starts along an axis, in pixels.
        let start = |t: i64, o: i32| o as i64 + t * size;
        let (first_tx, last_tx) = (index(x0, origin.0), index(x1 - 1, origin.0));
        let mut y = y0;
        while y < y1 {
            let ty = index(y, origin.1);
            // The pixel rows of this square's row, within the clip.
            let end = (start(ty + 1, origin.1) as usize).min(y1);
            match &mut self.target {
                Target::Pixels(pixels) => {
                    // Lay out the first row once, then copy it down.
                    let first = y * self.width;
                    for tx in first_tx..=last_tx {
                        let left = (start(tx, origin.0).max(x0 as i64)) as usize;
                        let right = (start(tx + 1, origin.0).min(x1 as i64)) as usize;
                        pixels[first + left..first + right].fill(texel(tx, ty));
                    }
                    for row in y + 1..end {
                        pixels.copy_within(first + x0..first + x1, row * self.width + x0);
                    }
                }
                Target::Record(recording) => {
                    // Drawn on the GPU as tiles instead; this is only a
                    // fallback, a rectangle a square.
                    for tx in first_tx..=last_tx {
                        let left = start(tx, origin.0).max(x0 as i64) as i32;
                        let right = start(tx + 1, origin.0).min(x1 as i64) as i32;
                        recording.ops.push(Op::Fill {
                            rect: [left, y as i32, right, end as i32],
                            color: texel(tx, ty),
                        });
                    }
                }
            }
            y = end;
        }
    }

    /// Copies `tile` to (`x`, `y`), clipped.
    pub fn draw_tile(&mut self, x: i32, y: i32, tile: &Rc<Tile>) {
        let size = tile.size as i32;
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, size, size) else {
            return;
        };
        // Where the clipped part starts in the tile.
        let (u, v) = ((x0 as i32 - x) as usize, (y0 as i32 - y) as usize);
        match &mut self.target {
            Target::Pixels(pixels) => {
                for row in y0..y1 {
                    let from = (v + row - y0) * tile.size + u;
                    tile.copy_row(
                        from,
                        &mut pixels[row * self.width + x0..row * self.width + x1],
                    );
                }
            }
            Target::Record(recording) => {
                recording.tiles.push(Rc::clone(tile));
                recording.ops.push(Op::Tile {
                    rect: [x0, y0, x1, y1].map(|v| v as i32),
                    uv: [u as i32, v as i32],
                    tile: recording.tiles.len() - 1,
                });
            }
        }
    }

    /// Blends `color` onto the canvas through an 8-bit coverage `mask` of
    /// size `w`×`h` placed at (`x`, `y`).
    pub fn draw_mask(&mut self, x: i32, y: i32, w: usize, h: usize, mask: &[u8], color: Rgb) {
        debug_assert_eq!(mask.len(), w * h);
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w as i32, h as i32) else {
            return;
        };
        let pixels = match &mut self.target {
            Target::Pixels(pixels) => pixels,
            Target::Record(recording) => {
                let mask = MaskRef::Gray(mask);
                return recording.glyph((x, y), (w, h), (x0, y0, x1, y1), mask, color);
            }
        };
        for row in y0..y1 {
            let mask_row = (row as i32 - y) as usize * w;
            for col in x0..x1 {
                let alpha = mask[mask_row + (col as i32 - x) as usize];
                if alpha > 0 {
                    let pixel = &mut pixels[row * self.width + col];
                    *pixel = blend(*pixel, color, alpha);
                }
            }
        }
    }

    /// Like [`Canvas::draw_mask`], but `mask` holds red, green and blue
    /// coverage for each pixel (subpixel-rendered text).
    pub fn draw_subpixel_mask(
        &mut self,
        x: i32,
        y: i32,
        w: usize,
        h: usize,
        mask: &[u8],
        color: Rgb,
    ) {
        debug_assert_eq!(mask.len(), w * h * 3);
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w as i32, h as i32) else {
            return;
        };
        let pixels = match &mut self.target {
            Target::Pixels(pixels) => pixels,
            Target::Record(recording) => {
                let mask = MaskRef::Subpixel(mask);
                return recording.glyph((x, y), (w, h), (x0, y0, x1, y1), mask, color);
            }
        };
        for row in y0..y1 {
            let mask_row = (row as i32 - y) as usize * w;
            for col in x0..x1 {
                let i = (mask_row + (col as i32 - x) as usize) * 3;
                let (r, g, b) = (mask[i], mask[i + 1], mask[i + 2]);
                if r | g | b != 0 {
                    let pixel = &mut pixels[row * self.width + col];
                    *pixel = blend_channels(*pixel, color, [r, g, b]);
                }
            }
        }
    }

    /// Draws an outline `t` pixels thick just inside the rectangle.
    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, color: Rgb) {
        let t = t.max(1);
        self.fill_rect(x, y, w, t, color);
        self.fill_rect(x, y + h - t, w, t, color);
        self.fill_rect(x, y, t, h, color);
        self.fill_rect(x + w - t, y, t, h, color);
    }

    /// A horizontal dashed line `h` pixels thick from `x0` up to `x1` at
    /// `y`: dashes `dash` pixels long with gaps as long, placed by the
    /// window's columns so every dashed line shares one pattern.
    pub fn dashed_hline(&mut self, x0: i32, x1: i32, y: i32, h: i32, dash: i32, color: Rgb) {
        let dash = dash.max(1);
        let mut x = x0.div_euclid(2 * dash) * 2 * dash;
        while x < x1 {
            let start = x.max(x0);
            self.fill_rect(start, y, (x + dash).min(x1) - start, h, color);
            x += 2 * dash;
        }
    }

    /// A vertical dashed line `w` pixels thick from `y0` up to `y1` at
    /// `x`, its dashes placed by the window's rows like
    /// [`Canvas::dashed_hline`]'s.
    pub fn dashed_vline(&mut self, x: i32, y0: i32, y1: i32, w: i32, dash: i32, color: Rgb) {
        let dash = dash.max(1);
        let mut y = y0.div_euclid(2 * dash) * 2 * dash;
        while y < y1 {
            let start = y.max(y0);
            self.fill_rect(x, start, w, (y + dash).min(y1) - start, color);
            y += 2 * dash;
        }
    }

    /// Inverts every pixel of the rectangle: each channel becomes its
    /// opposite, so it shows against whatever is there.
    pub fn invert_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w, h) else {
            return;
        };
        match &mut self.target {
            Target::Pixels(pixels) => {
                for row in y0..y1 {
                    for pixel in &mut pixels[row * self.width + x0..row * self.width + x1] {
                        *pixel ^= 0x00ff_ffff;
                    }
                }
            }
            Target::Record(recording) => recording.ops.push(Op::Invert {
                rect: [x0, y0, x1, y1].map(|v| v as i32),
            }),
        }
    }

    /// An outline `t` pixels thick just inside the rectangle, in dashes
    /// of `on` and gaps of `off`.
    pub fn dashed_rect(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        t: i32,
        dash: i32,
        on: Rgb,
        off: Rgb,
    ) {
        let t = t.max(1);
        self.stroke_rect(x, y, w, h, t, off);
        self.dashed_hline(x, x + w, y, t, dash, on);
        self.dashed_hline(x, x + w, y + h - t, t, dash, on);
        self.dashed_vline(x, y, y + h, t, dash, on);
        self.dashed_vline(x + w - t, y, y + h, t, dash, on);
    }

    /// Draws a border `t` pixels thick just inside the rectangle
    /// `(x, y, w, h)`, in the style of `theme`: corners cut to arcs
    /// (rounded) or plain (square). See [`border_geometry`].
    pub fn stroke_border(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        t: i32,
        theme: BorderTheme,
        color: Rgb,
    ) {
        let geometry = border_geometry(theme, x, y, w, h, t);
        for &(rx, ry, rw, rh) in &geometry.rects {
            self.fill_rect(rx, ry, rw, rh, color);
        }
        for &(px, py) in &geometry.pixels {
            self.fill_rect(px, py, 1, 1, color);
        }
    }

    /// Fills the rectangle `(x, y, w, h)` in `color`, shaped by `theme`:
    /// square, or with its corners cut back to arcs of `radius` (the cut
    /// pixels painted in `around`) for rounded.
    pub fn fill_shaped_rect(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        radius: i32,
        color: Rgb,
        around: Rgb,
        theme: BorderTheme,
    ) {
        self.fill_rect(x, y, w, h, color);
        if theme == BorderTheme::Rounded {
            for (px, py) in corner_cut(x, y, w, h, radius) {
                self.fill_rect(px, py, 1, 1, around);
            }
        }
    }

    /// The part of a rectangle inside the clip rectangle, as half-open
    /// pixel ranges.
    fn clip_rect(&self, x: i32, y: i32, w: i32, h: i32) -> Option<(usize, usize, usize, usize)> {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = x.clamp(cx0 as i32, cx1 as i32) as usize;
        let y0 = y.clamp(cy0 as i32, cy1 as i32) as usize;
        let x1 = x.saturating_add(w).clamp(cx0 as i32, cx1 as i32) as usize;
        let y1 = y.saturating_add(h).clamp(cy0 as i32, cy1 as i32) as usize;
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }
}

/// The geometry of a border drawn in a [`BorderTheme`], before any color
/// is applied: the rectangles and the single pixels that make it up, and
/// for a rounded border the corner pixels it cuts away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorderGeometry {
    /// Filled rectangles as (x, y, w, h).
    pub rects: Vec<(i32, i32, i32, i32)>,
    /// Single pixels as (x, y).
    pub pixels: Vec<(i32, i32)>,
    /// Corner pixels a rounded border leaves out, as (x, y).
    pub cut: Vec<(i32, i32)>,
}

/// The radius of a rounded border's corner arcs for a border `t` pixels
/// thick in a `w`×`h` rectangle: three times the thickness, at least 4,
/// and never more than half the rectangle.
fn corner_radius(w: i32, h: i32, t: i32) -> i32 {
    (3 * t).max(4).min(w / 2).min(h / 2).max(1)
}

/// The geometry of the border `t` pixels thick just inside the rectangle
/// at (`x`, `y`) of size `w`×`h`, in the style of `theme`: square is the
/// four straight edges, rounded stops them short of the corners and arcs
/// round them, fancy is square with a spike at each corner and a wide
/// triangle on each edge, all outside the rectangle — never inside the
/// border.
pub fn border_geometry(
    theme: BorderTheme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    t: i32,
) -> BorderGeometry {
    let t = t.max(1);
    let mut geometry = BorderGeometry::default();
    let edges = |g: &mut BorderGeometry| {
        g.rects.push((x, y, w, t));
        g.rects.push((x, y + h - t, w, t));
        g.rects.push((x, y, t, h));
        g.rects.push((x + w - t, y, t, h));
    };
    match theme {
        BorderTheme::Square => edges(&mut geometry),
        BorderTheme::Fancy => {
            // Square corners, each with a spike and a small round dot
            // touching it, and a tooth on each edge (base corner to
            // corner, two asymptotic sides meeting in a spike at the
            // middle, a dot on the spike's tip) — an ornate picture
            // frame.
            // Every ornament lies strictly outside the rectangle, so
            // nothing is drawn inside the border.
            edges(&mut geometry);
            let outside = |px: i32, py: i32| px < x || px >= x + w || py < y || py >= y + h;
            let r = (t / 2).max(1);
            // The teeth's spike is about as tall as the corner dots.
            let f = 2 * r + 1;
            let corners = [
                (x, y, -1, -1),
                (x + w - 1, y, 1, -1),
                (x, y + h - 1, -1, 1),
                (x + w - 1, y + h - 1, 1, 1),
            ];
            // Corner spikes: apex `f` out along the corner's diagonal,
            // tip angle 30 degrees (half-angle 15 from the diagonal).
            for &(cx, cy, dx, dy) in &corners {
                for k in 0..=f {
                    let half = ((f - k) as f32 * (15.0_f32).tan()).round() as i32;
                    for j in -half..=half {
                        let (px, py) = (cx + dx * k - dy * j, cy + dy * k + dx * j);
                        if outside(px, py) {
                            geometry.pixels.push((px, py));
                        }
                    }
                }
            }
            // A small round dot at each corner, just touching it from
            // outside.
            for &(cx, cy, dx, dy) in &corners {
                let (ccx, ccy) = (cx + dx * r, cy + dy * r);
                for ddx in -r..=r {
                    for ddy in -r..=r {
                        if ddx * ddx + ddy * ddy <= r * r {
                            let (px, py) = (ccx + ddx, ccy + ddy);
                            if outside(px, py) {
                                geometry.pixels.push((px, py));
                            }
                        }
                    }
                }
            }
            // Edge teeth: base the whole edge, and two asymptotic
            // (exponential) sides meeting in a spike at its middle — each
            // half's depth rises as (e^(k(1-u)) - 1) / (e^k - 1) of its
            // approach to the middle: flat along the corner, shooting up
            // only near the middle, where the halves meet in a point.
            let mid_x = x + w / 2;
            let mid_y = y + h / 2;
            let k = 6.0_f32;
            let tooth = |p: i32, lo: i32, mid: i32, hi: i32| {
                let (u, half) = if p <= mid {
                    (mid - p, mid - lo)
                } else {
                    (p - mid, hi - mid)
                };
                let u = u as f32 / half.max(1) as f32;
                (f as f32 * (k * (1.0 - u)).exp_m1() / k.exp_m1())
                    .ceil()
                    .max(0.0) as i32
            };
            for px in x..x + w {
                for d in 0..tooth(px, x, mid_x, x + w - 1) {
                    for (px, py) in [(px, y - 1 - d), (px, y + h + d)] {
                        if outside(px, py) {
                            geometry.pixels.push((px, py));
                        }
                    }
                }
            }
            for py in y..y + h {
                for d in 0..tooth(py, y, mid_y, y + h - 1) {
                    for (px, py) in [(x - 1 - d, py), (x + w + d, py)] {
                        if outside(px, py) {
                            geometry.pixels.push((px, py));
                        }
                    }
                }
            }
            // A round dot on the tip of each edge's spike, same size as
            // the corner dots.
            let mut dot_at = |cx: i32, cy: i32, dx: i32, dy: i32| {
                let (ccx, ccy) = (cx + dx * (f + r), cy + dy * (f + r));
                for ddx in -r..=r {
                    for ddy in -r..=r {
                        if ddx * ddx + ddy * ddy <= r * r {
                            let (px, py) = (ccx + ddx, ccy + ddy);
                            if outside(px, py) {
                                geometry.pixels.push((px, py));
                            }
                        }
                    }
                }
            };
            dot_at(mid_x, y, 0, -1);
            dot_at(mid_x, y + h - 1, 0, 1);
            dot_at(x, mid_y, -1, 0);
            dot_at(x + w - 1, mid_y, 1, 0);
        }
        BorderTheme::Greek | BorderTheme::Bracket | BorderTheme::Steps | BorderTheme::Sweep => {
            edges(&mut geometry);
            frame_ornaments(theme, x, y, w, h, t, &mut geometry.pixels);
        }
        BorderTheme::Rounded => {
            let r = corner_radius(w, h, t);
            geometry.rects.push((x + r, y, w - 2 * r, t));
            geometry.rects.push((x + r, y + h - t, w - 2 * r, t));
            geometry.rects.push((x, y + r, t, h - 2 * r));
            geometry.rects.push((x + w - t, y + r, t, h - 2 * r));
            let rf = r as f32;
            for &(cx, cy, sx, sy) in &[
                (x, y, 1, 1),
                (x + w - 1, y, -1, 1),
                (x, y + h - 1, 1, -1),
                (x + w - 1, y + h - 1, -1, -1),
            ] {
                for u in 0..r {
                    for v in 0..r {
                        let d = (u as f32 + 0.5 - rf).hypot(v as f32 + 0.5 - rf);
                        let (px, py) = (cx + sx * u, cy + sy * v);
                        if d > rf {
                            geometry.cut.push((px, py));
                        } else if d > rf - t as f32 {
                            geometry.pixels.push((px, py));
                        }
                    }
                }
            }
        }
    }
    geometry
}

/// How far the ornate themes' ornaments reach outside a border `t`
/// pixels thick, as fancy's do: its dots' radius `r`, and the reach
/// `4r + 1`.
fn ornament_reach(t: i32) -> (i32, i32) {
    let r = (t / 2).max(1);
    (r, 4 * r + 1)
}

/// The ornaments of the greek, bracket, steps and sweep themes, pushed onto
/// `pixels`: all strictly outside the rectangle, and the same on every
/// edge and corner, mirrored about each edge's middle.
///
/// Each theme is two shapes. Along an edge `len` long, a pixel `along`
/// from its start and `out` (0 the first row) outside it is drawn if the
/// edge's shape holds there; it sees only the distance to the nearer end
/// and to the middle, so the two halves mirror. In the square just off
/// each corner (along its diagonal), a pixel `i` and `j` out from the
/// corner's two edges is drawn if the corner's shape holds, given the
/// lengths of the edges `i` and `j` run beside.
fn frame_ornaments(
    theme: BorderTheme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    t: i32,
    pixels: &mut Vec<(i32, i32)>,
) {
    let t = t.max(1);
    let (r, reach) = ornament_reach(t);
    // The distance from the nearer end, and twice the distance from the
    // middle (exact on even and odd lengths alike).
    let end = |along: i32, len: i32| along.min(len - 1 - along);
    let mid2 = |along: i32, len: i32| (2 * along - (len - 1)).abs();
    type EdgeShape<'a> = Box<dyn Fn(i32, i32, i32) -> bool + 'a>;
    type CornerShape<'a> = Box<dyn Fn(i32, i32, i32, i32) -> bool + 'a>;
    let (edge, corner): (EdgeShape, CornerShape) = match theme {
        BorderTheme::Greek => {
            // A meander band three modules deep: from each end inward, a
            // gap, then whole periods of a key (a hook, its top, a stem
            // down to the border, a gap), so the keys on either half turn
            // toward the middle; a hollow square block at the middle and
            // at each corner.
            let u = ((reach + 1) / 3).max(1);
            let key = |col: i32, row: i32| match col {
                0 => row <= 1,
                1 => row == 0,
                2 => true,
                _ => false,
            };
            let block = move |a: i32, b: i32| {
                (0..3 * u).contains(&a)
                    && (0..3 * u).contains(&b)
                    && !((u..2 * u).contains(&a) && (u..2 * u).contains(&b))
            };
            (
                Box::new(move |along, len, out| {
                    if out >= 3 * u {
                        return false;
                    }
                    let row = 2 - out / u;
                    let m = mid2(along, len);
                    if m < 3 * u {
                        // The middle block: 3u wide, hollow at its centre.
                        return !(m < u && (u..2 * u).contains(&out));
                    }
                    let e = end(along, len) - u;
                    if e < 0 {
                        return false;
                    }
                    // Only whole periods, clear of the middle block.
                    let periods = ((len / 2 - 2 * u - (3 * u + 1) / 2) / (4 * u)).max(0);
                    e < periods * 4 * u && key(e / u % 4, row)
                }),
                Box::new(move |i, j, _, _| block(i, j)),
            )
        }
        BorderTheme::Bracket => {
            // A solid bracket hugging each corner, its arms a fifth of the
            // edge, each easing back into the border along a smooth
            // (cosine) curve; a round tab at each edge's middle.
            let b = r + 1;
            (
                Box::new(move |along, len, out| {
                    let arm = (len / 5).max(b);
                    let ease = 3 * b;
                    let e = end(along, len);
                    let depth = if e < arm {
                        b as f32
                    } else if e < arm + ease {
                        let u = (e - arm) as f32 / ease as f32;
                        b as f32 * (1.0 + (std::f32::consts::PI * u).cos()) / 2.0
                    } else {
                        0.0
                    };
                    let m = mid2(along, len);
                    // The tab: half a disk of radius b + 1, centred on the
                    // edge's middle.
                    let rr = 2 * (b + 1);
                    let tab = m * m + (2 * out + 1) * (2 * out + 1) <= rr * rr;
                    (out as f32) < depth.round() || tab
                }),
                Box::new(move |i, j, _, _| i < b && j < b),
            )
        }
        BorderTheme::Steps => {
            // Steps: a stepped pyramid three tiers high centred on each
            // corner, and a stepped ziggurat at each edge's middle, its
            // tiers twice as wide as they are high.
            let s = ((reach + 1) / 3).max(1);
            (
                Box::new(move |along, len, out| {
                    let tiers = |run: i32| 3 - run / s;
                    let e = end(along, len);
                    let m = mid2(along, len);
                    // The middle's tiers are twice as wide as they are
                    // high, narrower on a short edge so the ziggurat keeps
                    // clear of the corners; m is twice the distance from
                    // the middle.
                    let wide = (len / 16).clamp(1, 2 * s);
                    out / s < tiers(e) || out / s < 3 - m / 2 / wide
                }),
                Box::new(move |i, j, _, _| i / s + j / s < 3),
            )
        }
        BorderTheme::Sweep => {
            // A thin curve outside each edge, touching the border at the
            // middle and sweeping out past the corner, where it ends at
            // the middle of a ball: the two curves from a corner's edges
            // meet in its ball.
            let s = (t / 2).max(1);
            let ball = r + 1;
            // The ball's centre, a little past fancy's reach so the
            // curve has room to sweep.
            let c = reach - 1;
            // How far out the curve is along an edge `len` long, `along`
            // from its start (beyond the end too, to the ball): a power
            // curve from the middle, leaving the border soon after it
            // and `c` out at the ball's centre.
            let curve = move |along: i32, len: i32, out: i32| {
                let span = (len - 1) as f32 / 2.0 + 1.0 + c as f32;
                let dist = (2 * along - (len - 1)).abs() as f32 / 2.0;
                let o = (c as f32 * (dist / span).powf(1.5)).round() as i32;
                (o..o + s).contains(&out)
            };
            (
                Box::new(curve),
                Box::new(move |i, j, w, h| {
                    let in_ball = (i - c).pow(2) + (j - c).pow(2) < ball * ball + ball;
                    in_ball || (i <= c && curve(-1 - i, w, j)) || (j <= c && curve(-1 - j, h, i))
                }),
            )
        }
        // Not ornate: nothing outside the border.
        BorderTheme::Rounded | BorderTheme::Square | BorderTheme::Fancy => return,
    };
    let outward = 3 * reach;
    for along in 0..w {
        for out in 0..outward {
            if edge(along, w, out) {
                pixels.push((x + along, y - 1 - out));
                pixels.push((x + along, y + h + out));
            }
        }
    }
    for along in 0..h {
        for out in 0..outward {
            if edge(along, h, out) {
                pixels.push((x - 1 - out, y + along));
                pixels.push((x + w + out, y + along));
            }
        }
    }
    for (cx, cy, dx, dy) in [
        (x - 1, y - 1, -1, -1),
        (x + w, y - 1, 1, -1),
        (x - 1, y + h, -1, 1),
        (x + w, y + h, 1, 1),
    ] {
        for i in 0..outward {
            for j in 0..outward {
                if corner(i, j, w, h) {
                    pixels.push((cx + dx * i, cy + dy * j));
                }
            }
        }
    }
}

/// The pixels of the rectangle's four corners outside quarter circles of
/// `radius` about the points `radius` in from each corner: what a rounded
/// fill of the rectangle cuts away, to paint in the surrounding color.
pub fn corner_cut(x: i32, y: i32, w: i32, h: i32, radius: i32) -> Vec<(i32, i32)> {
    let r = radius.max(1).min(w / 2).min(h / 2).max(1);
    let rf = r as f32;
    let mut cut = Vec::new();
    for &(cx, cy, sx, sy) in &[
        (x, y, 1, 1),
        (x + w - 1, y, -1, 1),
        (x, y + h - 1, 1, -1),
        (x + w - 1, y + h - 1, -1, -1),
    ] {
        for u in 0..r {
            for v in 0..r {
                let d = (u as f32 + 0.5 - rf).hypot(v as f32 + 0.5 - rf);
                if d > rf {
                    cut.push((cx + sx * u, cy + sy * v));
                }
            }
        }
    }
    cut
}

/// Width in pixels of a recording's mask atlas.
pub const ATLAS_WIDTH: usize = 1024;

/// One recorded draw, in pixels, already clipped. Rectangles are
/// `[x0, y0, x1, y1]`, half-open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// An opaque rectangle.
    Fill { rect: [i32; 4], color: Rgb },
    /// `color` blended through the atlas's coverage at `uv` (the same
    /// size as `rect`), each channel separately: `dst * (1 - m) + color * m`.
    Glyph {
        rect: [i32; 4],
        uv: [i32; 4],
        color: Rgb,
    },
    /// Every pixel's channels turned to their opposites.
    Invert { rect: [i32; 4] },
    /// Part of the recording's tile `tile`, copied: its pixels from `uv`
    /// (in tile pixels) onwards, as large as `rect`.
    Tile {
        rect: [i32; 4],
        uv: [i32; 2],
        tile: usize,
    },
}

/// A mask passed to the canvas, before it is put in the atlas.
enum MaskRef<'m> {
    Gray(&'m [u8]),
    /// Red, green and blue coverage for each pixel.
    Subpixel(&'m [u8]),
}

/// A frame's drawing, for the GPU renderer: the draws in order, and every
/// distinct mask they use packed into one RGBA coverage atlas
/// ([`ATLAS_WIDTH`] wide) so the whole frame needs one texture upload.
/// Kept between frames to reuse its allocations.
#[derive(Debug, Default)]
pub struct Recording {
    pub width: usize,
    pub height: usize,
    pub ops: Vec<Op>,
    /// Coverage per pixel as RGBA (alpha unused), [`ATLAS_WIDTH`] wide.
    pub atlas: Vec<u8>,
    pub atlas_height: usize,
    /// The tiles [`Op::Tile`] draws, by index.
    pub tiles: Vec<Rc<Tile>>,
    /// Where each mask already in the atlas is, by its content.
    placed: HashMap<MaskKey, (usize, usize)>,
    /// The shelf masks are being added to: its left edge and top, and the
    /// tallest mask on it.
    shelf: (usize, usize, usize),
}

/// Identifies a mask by its size, kind and a hash of its coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MaskKey {
    w: usize,
    h: usize,
    subpixel: bool,
    hash: u64,
}

impl Recording {
    fn reset(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.ops.clear();
        self.tiles.clear();
        self.atlas.clear();
        self.atlas_height = 0;
        self.placed.clear();
        self.shelf = (0, 0, 0);
    }

    /// Records a glyph: a `w`×`h` mask placed at `origin`, of which only
    /// the clipped part `(x0, y0, x1, y1)` is drawn.
    fn glyph(
        &mut self,
        origin: (i32, i32),
        (w, h): (usize, usize),
        (x0, y0, x1, y1): (usize, usize, usize, usize),
        mask: MaskRef,
        color: Rgb,
    ) {
        let Some((ax, ay)) = self.place(w, h, &mask) else {
            return;
        };
        // The clipped part's offset inside the mask.
        let dx = x0 as i32 - origin.0;
        let dy = y0 as i32 - origin.1;
        let (ax, ay) = (ax as i32 + dx, ay as i32 + dy);
        let (cw, ch) = ((x1 - x0) as i32, (y1 - y0) as i32);
        self.ops.push(Op::Glyph {
            rect: [x0, y0, x1, y1].map(|v| v as i32),
            uv: [ax, ay, ax + cw, ay + ch],
            color,
        });
    }

    /// Where `mask` is in the atlas, adding it if it is not there yet.
    /// `None` if it is wider than the atlas.
    fn place(&mut self, w: usize, h: usize, mask: &MaskRef) -> Option<(usize, usize)> {
        if w > ATLAS_WIDTH {
            return None;
        }
        let (bytes, subpixel) = match mask {
            MaskRef::Gray(bytes) => (*bytes, false),
            MaskRef::Subpixel(bytes) => (*bytes, true),
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let key = MaskKey {
            w,
            h,
            subpixel,
            hash: hasher.finish(),
        };
        if let Some(&at) = self.placed.get(&key) {
            return Some(at);
        }
        let (mut x, mut y, mut tallest) = self.shelf;
        if x + w > ATLAS_WIDTH {
            // Start a new shelf below the current one.
            (x, y, tallest) = (0, y + tallest, 0);
        }
        // One pixel of padding keeps texture sampling from ever touching a
        // neighbour.
        self.shelf = (x + w + 1, y, tallest.max(h + 1));
        let bottom = y + h + 1;
        if bottom > self.atlas_height {
            self.atlas_height = bottom;
            self.atlas.resize(ATLAS_WIDTH * bottom * 4, 0);
        }
        for row in 0..h {
            for col in 0..w {
                let rgb = if subpixel {
                    let i = (row * w + col) * 3;
                    [bytes[i], bytes[i + 1], bytes[i + 2]]
                } else {
                    [bytes[row * w + col]; 3]
                };
                let i = ((y + row) * ATLAS_WIDTH + x + col) * 4;
                self.atlas[i..i + 3].copy_from_slice(&rgb);
            }
        }
        self.placed.insert(key, (x, y));
        Some((x, y))
    }
}

/// Linear blend of `src` over `dst` with coverage `alpha` (0–255).
fn blend(dst: Rgb, src: Rgb, alpha: u8) -> Rgb {
    let a = u32::from(alpha);
    let channel = |shift: u32| {
        let d = (dst >> shift) & 0xff;
        let s = (src >> shift) & 0xff;
        ((s * a + d * (255 - a) + 127) / 255) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Blends each channel of `src` over `dst` with its own coverage.
fn blend_channels(dst: Rgb, src: Rgb, alpha: [u8; 3]) -> Rgb {
    let channel = |shift: u32, a: u8| {
        let a = u32::from(a);
        let d = (dst >> shift) & 0xff;
        let s = (src >> shift) & 0xff;
        ((s * a + d * (255 - a) + 127) / 255) << shift
    };
    channel(16, alpha[0]) | channel(8, alpha[1]) | channel(0, alpha[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgb = rgb(255, 255, 255);
    const BLACK: Rgb = rgb(0, 0, 0);

    #[test]
    fn dashed_rects_alternate_their_colors_round_the_edge() {
        let mut pixels = vec![0; 8 * 8];
        let mut canvas = Canvas::new(&mut pixels, 8, 8);
        canvas.dashed_rect((0, 0, 8, 8), 1, 2, WHITE, BLACK);
        // Along the top, short of the corner the right side's dash takes.
        let top: Vec<_> = pixels[..7].to_vec();
        assert_eq!(top, [WHITE, WHITE, BLACK, BLACK, WHITE, WHITE, BLACK]);
        // Down the sides; the bottom row is the bottom edge's.
        let left: Vec<_> = (0..7).map(|y| pixels[y * 8]).collect();
        assert_eq!(left, top);
        let right: Vec<_> = (0..7).map(|y| pixels[y * 8 + 7]).collect();
        assert_eq!(right, top);
        assert_eq!(pixels[3 * 8 + 3], 0, "the inside is left alone");
    }

    #[test]
    fn texels_fill_squares_from_the_origin_within_the_clip() {
        let mut pixels = vec![0; 5 * 3];
        let mut canvas = Canvas::new(&mut pixels, 5, 3);
        canvas.set_clip(0, 0, 4, 3);
        let mut calls = 0;
        canvas.fill_texels(2, (1, -1), |tx, ty| {
            calls += 1;
            (10 * (ty + 5) + tx + 5) as Rgb
        });
        // Columns: x 0 is square -1, x 1-2 square 0, x 3-4 square 1;
        // rows: y 0 is square 0, y 1-2 square 1. Column 4 is clipped.
        assert_eq!(&pixels[..5], &[54, 55, 55, 56, 0]);
        assert_eq!(&pixels[5..10], &[64, 65, 65, 66, 0]);
        assert_eq!(&pixels[10..], &[64, 65, 65, 66, 0]);
        assert_eq!(calls, 6, "once per square drawn");
    }

    #[test]
    fn rgb_packs_channels() {
        assert_eq!(rgb(0x12, 0x34, 0x56), 0x00123456);
    }

    #[test]
    fn fill_rect_is_clipped_to_canvas() {
        let mut pixels = vec![WHITE; 4 * 3];
        let mut canvas = Canvas::new(&mut pixels, 4, 3);
        canvas.fill_rect(-1, 1, 3, 10, BLACK);
        #[rustfmt::skip]
        let expected = [
            WHITE, WHITE, WHITE, WHITE,
            BLACK, BLACK, WHITE, WHITE,
            BLACK, BLACK, WHITE, WHITE,
        ];
        assert_eq!(pixels, expected);
    }

    #[test]
    fn fill_rect_entirely_outside_draws_nothing() {
        let mut pixels = vec![WHITE; 4];
        let mut canvas = Canvas::new(&mut pixels, 2, 2);
        canvas.fill_rect(5, 5, 2, 2, BLACK);
        canvas.fill_rect(0, 0, 0, 2, BLACK);
        assert_eq!(pixels, [WHITE; 4]);
    }

    #[test]
    fn draw_mask_blends_by_coverage() {
        let mut pixels = vec![WHITE; 3];
        let mut canvas = Canvas::new(&mut pixels, 3, 1);
        canvas.draw_mask(0, 0, 3, 1, &[0, 128, 255], BLACK);
        assert_eq!(pixels, [WHITE, rgb(127, 127, 127), BLACK]);
    }

    #[test]
    fn inverting_twice_restores() {
        let mut pixels = vec![0x0012_3456; 4];
        let mut canvas = Canvas::new(&mut pixels, 2, 2);
        canvas.invert_rect(0, 0, 2, 2);
        canvas.invert_rect(0, 0, 1, 1);
        assert_eq!(pixels[0], 0x0012_3456, "inverted twice");
        assert_eq!(pixels[1], 0x00ed_cba9);
    }

    #[test]
    fn clip_rectangle_limits_drawing() {
        let mut pixels = vec![WHITE; 4];
        let mut canvas = Canvas::new(&mut pixels, 4, 1);
        canvas.set_clip(1, 0, 2, 1);
        canvas.fill_rect(0, 0, 4, 1, BLACK);
        canvas.draw_mask(0, 0, 4, 1, &[255; 4], BLACK);
        assert_eq!(pixels, [WHITE, BLACK, BLACK, WHITE]);
    }

    #[test]
    fn reset_clip_restores_full_canvas() {
        let mut pixels = vec![WHITE; 2];
        let mut canvas = Canvas::new(&mut pixels, 2, 1);
        canvas.set_clip(0, 0, 1, 1);
        canvas.reset_clip();
        canvas.fill_rect(0, 0, 2, 1, BLACK);
        assert_eq!(pixels, [BLACK, BLACK]);
    }

    #[test]
    fn stroke_rect_outlines() {
        let mut pixels = vec![WHITE; 9];
        let mut canvas = Canvas::new(&mut pixels, 3, 3);
        canvas.stroke_rect(0, 0, 3, 3, 1, BLACK);
        assert_eq!(pixels[4], WHITE);
        assert_eq!(pixels.iter().filter(|&&p| p == BLACK).count(), 8);
        // Thicker, it fills in from the edges.
        let mut pixels = vec![WHITE; 25];
        let mut canvas = Canvas::new(&mut pixels, 5, 5);
        canvas.stroke_rect(0, 0, 5, 5, 2, BLACK);
        assert_eq!(pixels.iter().filter(|&&p| p == WHITE).count(), 1);
    }

    #[test]
    fn border_geometry_is_distinct_per_theme() {
        let square = border_geometry(BorderTheme::Square, 0, 0, 20, 12, 2);
        assert_eq!(square.rects.len(), 4, "the four straight edges");
        assert!(square.pixels.is_empty() && square.cut.is_empty());

        let rounded = border_geometry(BorderTheme::Rounded, 0, 0, 20, 12, 2);
        assert_eq!(
            rounded.rects.len(),
            4,
            "the edges stop short of the corners"
        );
        assert!(!rounded.pixels.is_empty(), "the corner arcs");
        assert!(!rounded.cut.is_empty(), "the corners are cut away");
        assert!(rounded.cut.contains(&(0, 0)), "the very corner is cut");
        assert!(!square.cut.contains(&(0, 0)));
        // The arcs keep the edge pixels one in from the corner.
        let r = corner_radius(20, 12, 2);
        assert!(rounded.pixels.contains(&(r - 1, 0)) || rounded.pixels.contains(&(0, r - 1)));

        assert_ne!(square, rounded);
    }

    #[test]
    fn border_geometry_keeps_to_the_rectangle() {
        for theme in BorderTheme::ALL {
            let g = border_geometry(theme, 3, 4, 15, 9, 2);
            for &(x, y, w, h) in &g.rects {
                assert!(
                    x >= 3 && y >= 4 && x + w <= 18 && y + h <= 13,
                    "{theme:?} rect"
                );
            }
            // The ornate themes are the exception: their ornaments sit outside the
            // rectangle on purpose.
            let finial = !matches!(theme, BorderTheme::Rounded | BorderTheme::Square);
            for &(x, y) in g.pixels.iter().chain(&g.cut) {
                let inside = (3..18).contains(&x) && (4..13).contains(&y);
                assert!(
                    inside || finial,
                    "{theme:?} pixel ({x}, {y}) outside the rectangle"
                );
            }
        }
    }

    #[test]
    fn fancy_is_square_with_corner_spikes_and_wide_edge_triangles_outside() {
        let (x, y, w, h, t) = (3, 4, 15, 9, 2);
        let fancy = border_geometry(BorderTheme::Fancy, x, y, w, h, t);
        let square = border_geometry(BorderTheme::Square, x, y, w, h, t);
        // The border itself is square: the four straight edges, no cuts.
        assert_eq!(fancy.rects, square.rects);
        assert!(fancy.cut.is_empty(), "square corners, not rounded");
        let inside = |&(px, py): &(i32, i32)| (x..x + w).contains(&px) && (y..y + h).contains(&py);
        assert!(
            fancy.pixels.iter().all(|p| !inside(p)),
            "every ornament pixel is strictly outside: nothing inside the border"
        );
        let r = (t / 2).max(1);
        let f = 2 * r + 1;
        let at = |px: i32, py: i32| fancy.pixels.contains(&(px, py));
        // A single-point spike at each corner, apex f out along the diagonal.
        assert!(at(x - f, y - f), "the top left spike's apex");
        assert!(
            at(x + w - 1 + f, y + h - 1 + f),
            "the bottom right spike's apex"
        );
        // A wide triangle on each edge: base corner to corner, apex out at
        // the middle.
        assert!(at(x + w / 2, y - f), "the top edge triangle's apex");
        assert!(at(x + w / 4, y - 1), "the top triangle's base is wide");
        assert!(at(x - f, y + h / 2), "the left edge triangle's apex");
        assert!(
            at(x + w - 1 + f, y + h / 2),
            "the right edge triangle's apex"
        );
        // The tooth's sides are asymptotic (exponential), meeting in a
        // spike at the middle: the apex is a single pixel at full depth —
        // the next column over is shallower, which a dome would not be —
        // nothing lies beyond the tip, and away from the middle the curve
        // hugs the edge (a quarter along, only one pixel deep).
        assert!(at(x + w / 2, y - f), "the spike at the top edge's middle");
        assert!(
            !at(x + w / 2 - 1, y - f),
            "pointed: the next column is shallower"
        );
        assert!(at(x + w / 2 - 1, y - f + 1), "the spike tapers");
        assert!(at(x + w / 4, y - 1), "the base still spans to the corner");
        assert!(
            !at(x + w / 4, y - 2),
            "asymptotic: shallow away from the middle"
        );
        // A round dot caps the spike's tip, same size as the corner dots.
        assert!(at(x + w / 2, y - f - 1), "the dot on the spike's tip");
        assert!(at(x + w / 2 + 1, y - f - 1), "the tip dot is round");
        assert!(
            !at(x + w / 2, y - f - 3),
            "the dot caps the tip: nothing beyond it"
        );
        // A small round dot touches each corner from outside (r = 1 here,
        // centred at (x-1, y-1); (x-2, y-1) is dot-only — the spike never
        // reaches it — and the dot ends there).
        assert!(at(x - 2, y - 1), "the round dot at the top left corner");
        assert!(!at(x - 3, y - 1), "the dot is small");
        assert!(
            at(x + w - 1 + 1, y + h - 1 + 2),
            "the round dot at the bottom right corner"
        );
    }

    #[test]
    fn greek_bracket_and_steps_stay_outside_and_mirror() {
        let (x, y, t) = (40, 30, 2);
        for theme in [
            BorderTheme::Greek,
            BorderTheme::Bracket,
            BorderTheme::Steps,
            BorderTheme::Sweep,
        ] {
            for (w, h) in [(61, 33), (170, 96), (20, 12)] {
                let g = border_geometry(theme, x, y, w, h, t);
                let square = border_geometry(BorderTheme::Square, x, y, w, h, t);
                assert_eq!(g.rects, square.rects, "{theme:?}: the border is square");
                assert!(g.cut.is_empty());
                let set: std::collections::HashSet<_> = g.pixels.iter().copied().collect();
                let (_, reach) = ornament_reach(t);
                for &(px, py) in &set {
                    let inside = (x..x + w).contains(&px) && (y..y + h).contains(&py);
                    assert!(!inside, "{theme:?} {w}x{h}: ({px}, {py}) is inside");
                    let out = (x - px)
                        .max(px - (x + w - 1))
                        .max(y - py)
                        .max(py - (y + h - 1));
                    assert!(
                        out <= reach + (t / 2).max(1) + 1,
                        "{theme:?} {w}x{h}: ({px}, {py}) reaches {out}"
                    );
                    // Mirrored left to right and top to bottom.
                    assert!(set.contains(&(2 * x + w - 1 - px, py)), "{theme:?} {w}x{h}");
                    assert!(set.contains(&(px, 2 * y + h - 1 - py)), "{theme:?} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn greek_bracket_and_steps_shapes() {
        let (x, y, w, h, t) = (40, 30, 61, 33, 2);
        let (r, reach) = ornament_reach(t);
        let at = |theme, px, py| {
            border_geometry(theme, x, y, w, h, t)
                .pixels
                .contains(&(px, py))
        };
        let mid = x + w / 2;
        // Greek: a hollow block at each edge's middle and off each corner.
        let u = (reach + 1) / 3;
        assert!(at(BorderTheme::Greek, mid, y - 1), "the middle block");
        assert!(
            !at(BorderTheme::Greek, mid, y - 1 - u),
            "hollow at its centre"
        );
        assert!(
            at(BorderTheme::Greek, mid, y - 3 * u),
            "the middle block's top"
        );
        assert!(at(BorderTheme::Greek, x - 1, y - 1), "the corner block");
        assert!(
            !at(BorderTheme::Greek, x - 1 - u, y - 1 - u),
            "hollow at its centre"
        );
        // A key's stem stands on the border, its hook clear of it.
        assert!(
            at(BorderTheme::Greek, x + 3 * u, y - 1),
            "the first key's stem"
        );
        assert!(
            !at(BorderTheme::Greek, x + u, y - 1),
            "the hook clears the border"
        );
        assert!(at(BorderTheme::Greek, x + u, y - 3 * u), "the hook's top");
        // Bracket: solid along the corner, eased away by the middle, with
        // a round tab there.
        let b = r + 1;
        assert!(
            at(BorderTheme::Bracket, x - 1, y - 1),
            "the bracket fills the corner"
        );
        assert!(
            at(BorderTheme::Bracket, x + w / 10, y - b),
            "the arm is b deep"
        );
        assert!(
            !at(BorderTheme::Bracket, x + w / 10, y - b - 1),
            "and no deeper"
        );
        assert!(
            !at(BorderTheme::Bracket, mid - 5, y - 1),
            "the arm has eased away"
        );
        assert!(at(BorderTheme::Bracket, mid, y - b - 1), "the middle's tab");
        // Steps: a pyramid three tiers high on each corner, a ziggurat at
        // the middle.
        let s = (reach + 1) / 3;
        assert!(
            at(BorderTheme::Steps, x - 1, y - 3 * s),
            "the corner pyramid's top"
        );
        assert!(
            !at(BorderTheme::Steps, x - 1, y - 3 * s - 1),
            "three tiers high"
        );
        assert!(
            at(BorderTheme::Steps, x - 1 - s, y - 2 * s),
            "the next tier down"
        );
        assert!(
            !at(BorderTheme::Steps, x - 1 - s, y - 2 * s - 1),
            "is stepped"
        );
        assert!(at(BorderTheme::Steps, mid, y - 3 * s), "the ziggurat's top");
        assert!(!at(BorderTheme::Steps, mid, y - 3 * s - 1));
        assert!(
            !at(BorderTheme::Steps, x + w / 4, y - 1),
            "plain between them"
        );
    }

    #[test]
    fn stroke_border_draws_each_theme_inside_the_rect() {
        let at = |theme: BorderTheme| {
            let mut pixels = vec![WHITE; 14 * 14];
            let mut canvas = Canvas::new(&mut pixels, 14, 14);
            canvas.stroke_border((1, 1, 12, 12), 2, theme, BLACK);
            pixels
        };
        let square = at(BorderTheme::Square);
        let rounded = at(BorderTheme::Rounded);
        // Square corners are drawn; rounded cuts the corner pixel away.
        assert_eq!(square[14 + 1], BLACK);
        assert_eq!(rounded[14 + 1], WHITE, "the corner is cut");
        // Both stay inside the rectangle: row 0 untouched.
        for pixels in [&square, &rounded] {
            assert!(pixels[..14].iter().all(|&p| p == WHITE));
        }
    }

    #[test]
    fn fill_shaped_rect_cuts_rounded_corners_only() {
        let mut pixels = vec![WHITE; 8 * 8];
        let mut canvas = Canvas::new(&mut pixels, 8, 8);
        canvas.fill_shaped_rect((1, 1, 6, 6), 3, BLACK, WHITE, BorderTheme::Rounded);
        assert_eq!(pixels[8 + 1], WHITE, "the corner is cut to the surround");
        assert_eq!(pixels[4 * 8 + 4], BLACK, "the middle is filled");
        let mut pixels = vec![WHITE; 8 * 8];
        let mut canvas = Canvas::new(&mut pixels, 8, 8);
        canvas.fill_shaped_rect((1, 1, 6, 6), 3, BLACK, WHITE, BorderTheme::Square);
        assert_eq!(pixels[8 + 1], BLACK, "square keeps the corner");
        // The cut pixels are exactly the corner arc's outside.
        let r = 3;
        let kept = (0..r)
            .flat_map(|u| (0..r).map(move |v| (u, v)))
            .filter(|&(u, v)| {
                let d = (u as f32 + 0.5 - r as f32).hypot(v as f32 + 0.5 - r as f32);
                d <= r as f32
            })
            .count();
        assert_eq!(corner_cut(1, 1, 6, 6, 3).len(), 4 * r - kept);
    }

    #[test]
    fn dashed_lines_alternate_dashes_and_gaps_on_one_grid() {
        let mut pixels = vec![WHITE; 14];
        let mut canvas = Canvas::new(&mut pixels, 7, 2);
        canvas.dashed_hline(0, 7, 0, 2, 2, BLACK);
        let row = [BLACK, BLACK, WHITE, WHITE, BLACK, BLACK, WHITE];
        assert_eq!(pixels[..7], row);
        assert_eq!(pixels[7..], row, "two pixels thick");
        // Started mid-pattern, it keeps the window's phase.
        let mut pixels = vec![WHITE; 7];
        let mut canvas = Canvas::new(&mut pixels, 7, 1);
        canvas.dashed_hline(1, 7, 0, 1, 2, BLACK);
        assert_eq!(pixels, [WHITE, BLACK, WHITE, WHITE, BLACK, BLACK, WHITE]);
    }

    #[test]
    fn draw_mask_is_clipped_to_canvas() {
        let mut pixels = vec![WHITE; 2];
        let mut canvas = Canvas::new(&mut pixels, 2, 1);
        canvas.draw_mask(-1, 0, 2, 2, &[255, 255, 255, 255], BLACK);
        assert_eq!(pixels, [BLACK, WHITE]);
    }

    #[test]
    fn subpixel_mask_blends_each_channel_separately() {
        let mut pixels = vec![WHITE; 2];
        let mut canvas = Canvas::new(&mut pixels, 2, 1);
        canvas.draw_subpixel_mask(0, 0, 2, 1, &[255, 0, 0, 255, 255, 255], BLACK);
        assert_eq!(pixels, [rgb(0, 255, 255), BLACK]);
    }

    fn atlas_rgb(recording: &Recording, x: usize, y: usize) -> [u8; 3] {
        let i = (y * ATLAS_WIDTH + x) * 4;
        recording.atlas[i..i + 3].try_into().unwrap()
    }

    #[test]
    fn recording_keeps_clipped_fills_in_order() {
        let mut recording = Recording::default();
        let mut canvas = Canvas::record(&mut recording, 4, 3);
        canvas.fill_rect(-1, 1, 3, 10, BLACK);
        canvas.set_clip(1, 0, 2, 1);
        canvas.fill_rect(0, 0, 4, 4, WHITE);
        canvas.fill_rect(9, 9, 1, 1, WHITE);
        assert_eq!(
            recording.ops,
            [
                Op::Fill {
                    rect: [0, 1, 2, 3],
                    color: BLACK
                },
                Op::Fill {
                    rect: [1, 0, 3, 1],
                    color: WHITE
                },
            ]
        );
    }

    #[test]
    fn clear_drops_what_it_covers() {
        let mut recording = Recording::default();
        let mut canvas = Canvas::record(&mut recording, 2, 2);
        canvas.fill_rect(0, 0, 1, 1, BLACK);
        canvas.clear(WHITE);
        assert_eq!(
            recording.ops,
            [Op::Fill {
                rect: [0, 0, 2, 2],
                color: WHITE
            }]
        );
    }

    #[test]
    fn recording_puts_each_distinct_mask_in_the_atlas_once() {
        let mut recording = Recording::default();
        let mut canvas = Canvas::record(&mut recording, 10, 10);
        canvas.draw_mask(0, 0, 2, 1, &[10, 20], BLACK);
        canvas.draw_mask(5, 5, 2, 1, &[10, 20], WHITE);
        canvas.draw_mask(0, 5, 2, 1, &[30, 40], BLACK);
        let uvs: Vec<_> = recording
            .ops
            .iter()
            .map(|op| match op {
                Op::Glyph { uv, .. } => *uv,
                _ => panic!("only glyphs drawn"),
            })
            .collect();
        assert_eq!(uvs[0], uvs[1], "same mask, same place");
        assert_ne!(uvs[0], uvs[2]);
        assert_eq!(atlas_rgb(&recording, 0, 0), [10, 10, 10], "gray to RGB");
        assert_eq!(atlas_rgb(&recording, 1, 0), [20, 20, 20]);
        let [x, y, ..] = uvs[2];
        assert_eq!(atlas_rgb(&recording, x as usize, y as usize), [30, 30, 30]);
    }

    #[test]
    fn recorded_glyphs_are_clipped_with_their_atlas_area() {
        let mut recording = Recording::default();
        let mut canvas = Canvas::record(&mut recording, 2, 1);
        canvas.draw_subpixel_mask(-1, 0, 2, 1, &[1, 2, 3, 4, 5, 6], BLACK);
        let Op::Glyph { rect, uv, .. } = recording.ops[0] else {
            panic!("a glyph");
        };
        assert_eq!(rect, [0, 0, 1, 1]);
        assert_eq!(uv, [1, 0, 2, 1], "only the mask's right pixel shows");
        assert_eq!(atlas_rgb(&recording, 1, 0), [4, 5, 6]);
    }

    #[test]
    fn atlas_starts_a_new_shelf_when_a_row_is_full() {
        let mut recording = Recording::default();
        let mut canvas = Canvas::record(&mut recording, 1, 1);
        let wide = vec![1; ATLAS_WIDTH - 1];
        canvas.draw_mask(0, 0, ATLAS_WIDTH - 1, 1, &wide, BLACK);
        canvas.draw_mask(0, 0, 2, 2, &[2; 4], BLACK);
        let Op::Glyph { uv, .. } = recording.ops[1] else {
            panic!("a glyph");
        };
        assert_eq!(uv[..2], [0, 2], "below the first shelf and its padding");
        assert_eq!(recording.atlas_height, 5);
        assert_eq!(recording.atlas.len(), ATLAS_WIDTH * 5 * 4);
    }

    /// Replays `recording` the way the GPU renderer's shaders and blend
    /// functions do, in floating point.
    fn replay(recording: &Recording) -> Vec<Rgb> {
        let mut pixels = vec![0; recording.width * recording.height];
        let channels = |c: Rgb| [16, 8, 0].map(|s| ((c >> s) & 0xff) as f32 / 255.0);
        for op in &recording.ops {
            let (rect, uv, color) = match *op {
                Op::Fill { rect, color } => (rect, None, color),
                Op::Glyph { rect, uv, color } => (rect, Some(uv), color),
                Op::Invert { rect } => {
                    let [x0, y0, x1, y1] = rect.map(|v| v as usize);
                    for y in y0..y1 {
                        for x in x0..x1 {
                            pixels[y * recording.width + x] ^= 0x00ff_ffff;
                        }
                    }
                    continue;
                }
                Op::Tile { rect, uv, tile } => {
                    // As the GPU samples it: each pixel's centre, nearest.
                    let tile = &recording.tiles[tile];
                    let [x0, y0, x1, y1] = rect.map(|v| v as usize);
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let u = uv[0] as usize + x - x0;
                            let v = uv[1] as usize + y - y0;
                            pixels[y * recording.width + x] = tile.pixel(v * tile.size + u);
                        }
                    }
                    continue;
                }
            };
            let [x0, y0, x1, y1] = rect.map(|v| v as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let pixel = &mut pixels[y * recording.width + x];
                    let Some(uv) = uv else {
                        *pixel = color;
                        continue;
                    };
                    let (u, v) = (uv[0] as usize + x - x0, uv[1] as usize + y - y0);
                    let i = (v * ATLAS_WIDTH + u) * 4;
                    let (dst, src) = (channels(*pixel), channels(color));
                    let mut out = 0;
                    for c in 0..3 {
                        let m = recording.atlas[i + c] as f32 / 255.0;
                        let value = dst[c] * (1.0 - m) + src[c] * m;
                        out = out << 8 | (value * 255.0).round() as u32;
                    }
                    *pixel = out;
                }
            }
        }
        pixels
    }

    #[test]
    fn recorded_texels_and_tiles_replay_as_drawn() {
        let pixels: Vec<_> = (0..16).map(|i| rgb(i * 15, 255 - i * 15, 9)).collect();
        let tile = Rc::new(Tile::new(1, 4, &pixels));
        let draw = |canvas: &mut Canvas| {
            canvas.clear(rgb(250, 240, 230));
            canvas.set_clip(1, 2, 9, 5);
            let texel = |tx: i64, ty: i64| rgb((tx * 40 + 100) as u8, (ty * 30 + 90) as u8, 7);
            canvas.fill_texels(3, (-2, 1), texel);
            canvas.reset_clip();
            canvas.draw_tile(-1, 6, &tile);
            canvas.draw_tile(10, 0, &tile);
            canvas.invert_rect(2, 1, 5, 4);
        };
        let (w, h) = (12, 9);
        let mut pixels = vec![0; w * h];
        draw(&mut Canvas::new(&mut pixels, w, h));
        let mut recording = Recording::default();
        draw(&mut Canvas::record(&mut recording, w, h));
        assert_eq!(recording.tiles.len(), 2);
        assert_eq!(replay(&recording), pixels);
    }

    #[test]
    fn gpu_blending_matches_software_drawing() {
        let draw = |canvas: &mut Canvas| {
            canvas.clear(rgb(250, 240, 230));
            canvas.fill_rect(1, 1, 4, 2, rgb(10, 100, 200));
            canvas.set_clip(0, 0, 5, 3);
            canvas.draw_mask(2, 0, 3, 2, &[0, 64, 128, 192, 255, 30], rgb(200, 30, 60));
            canvas.reset_clip();
            let sub = [255, 128, 0, 0, 128, 255, 40, 40, 40, 7, 99, 250];
            canvas.draw_subpixel_mask(0, 1, 2, 2, &sub, rgb(0, 0, 0));
        };
        let mut pixels = vec![0; 6 * 3];
        draw(&mut Canvas::new(&mut pixels, 6, 3));
        let mut recording = Recording::default();
        draw(&mut Canvas::record(&mut recording, 6, 3));
        let replayed = replay(&recording);
        for (cpu, gpu) in pixels.iter().zip(&replayed) {
            for shift in [16, 8, 0] {
                let (a, b) = ((cpu >> shift) & 0xff, (gpu >> shift) & 0xff);
                assert!(a.abs_diff(b) <= 1, "{cpu:06x} vs {gpu:06x}");
            }
        }
    }
}
