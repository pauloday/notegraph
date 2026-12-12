//! The outline of the surface: the gutter, the top bar, the section
//! headers and the scrollbar thumbs, taken together as one shape. A
//! border runs inside it wherever it meets the background, once, however
//! the shape is made up, so surfaces that touch join without a seam. Its
//! corners are rounded: an outer corner is cut back to an arc, an inner
//! one (where two parts of the shape meet) is filled to one. In the fancy
//! theme they are square, and each inner corner — a corner of the
//! background, as a note's are — gets the fancy frame's bracket: the
//! border thickened along both edges near it, easing back along a smooth
//! curve, and filled square in the corner.
//!
//! Everything is drawn in whole pixels of the given colors, with no
//! blending, so the theme's colors stay exact.

use crate::canvas::{Canvas, Rgb};
use crate::view::Rect;

/// A rectangle in whole pixels, `x0..x1` by `y0..y1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Area {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Area {
    fn new(r: Rect) -> Self {
        Self {
            x0: r.x.round() as i32,
            y0: r.y.round() as i32,
            x1: r.right().round() as i32,
            y1: r.bottom().round() as i32,
        }
    }

    fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// A corner of the shape at the point between pixels (`x`, `y`): the
/// quadrant toward (`sx`, `sy`) differs from the other three. An outer
/// corner has only that quadrant inside the shape; an inner one has only
/// that quadrant outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Corner {
    x: i32,
    y: i32,
    sx: i32,
    sy: i32,
    outer: bool,
}

impl Corner {
    /// The offsets of pixel (`px`, `py`) into the odd quadrant: 0 for the
    /// first pixel inside it, negative on the other side.
    fn local(&self, px: i32, py: i32) -> (i32, i32) {
        let u = if self.sx > 0 {
            px - self.x
        } else {
            self.x - 1 - px
        };
        let v = if self.sy > 0 {
            py - self.y
        } else {
            self.y - 1 - py
        };
        (u, v)
    }

    /// The pixel at offsets (`u`, `v`).
    fn pixel(&self, u: i32, v: i32) -> (i32, i32) {
        let px = if self.sx > 0 {
            self.x + u
        } else {
            self.x - 1 - u
        };
        let py = if self.sy > 0 {
            self.y + v
        } else {
            self.y - 1 - v
        };
        (px, py)
    }

    /// The offsets this corner draws, for a border `width` thick rounded
    /// to `radius`. Straight runs of border stop where it starts.
    fn span(&self, width: i32, radius: i32) -> std::ops::Range<i32> {
        if self.outer {
            0..radius
        } else {
            -width..radius
        }
    }
}

/// The surface shape, ready to be outlined.
pub struct Outline {
    areas: Vec<Area>,
    bounds: Area,
    width: i32,
    radius: i32,
    /// How deep the fancy brackets at inner corners are; 0 for none.
    brackets: i32,
}

impl Outline {
    /// The union of `rects`, inside `bounds` (where the window ends there
    /// is no border), outlined `width` thick with corners of `radius`.
    pub fn new(rects: &[Rect], bounds: Rect, width: f32, radius: f32) -> Self {
        let width = width.round().max(1.0) as i32;
        Self {
            areas: rects
                .iter()
                .map(|&r| Area::new(r))
                .filter(|a| !a.is_empty())
                .collect(),
            bounds: Area::new(bounds),
            width,
            // A radius below 1 would draw no corner at all; any radius up
            // to the width is allowed, so a square theme can pass 0.
            radius: (radius.round() as i32).max(1),
            brackets: 0,
        }
    }

    /// This outline with the fancy frame's brackets, `depth` pixels deep
    /// beyond the border, at its inner corners.
    pub fn with_brackets(self, depth: i32) -> Self {
        Self {
            brackets: depth.max(0),
            ..self
        }
    }

    /// Whether pixel (`x`, `y`) is in the shape; `None` outside the bounds.
    fn at(&self, x: i32, y: i32) -> Option<bool> {
        self.bounds
            .has(x, y)
            .then(|| self.areas.iter().any(|a| a.has(x, y)))
    }

    fn corners(&self) -> Vec<Corner> {
        let mut points: Vec<(i32, i32)> = self
            .areas
            .iter()
            .flat_map(|a| [(a.x0, a.y0), (a.x1, a.y0), (a.x0, a.y1), (a.x1, a.y1)])
            .collect();
        points.sort_unstable();
        points.dedup();
        let mut corners = Vec::new();
        for (x, y) in points {
            let quadrants = [(-1, -1), (1, -1), (-1, 1), (1, 1)];
            let mut inside = [false; 4];
            let mut known = true;
            for (i, &(sx, sy)) in quadrants.iter().enumerate() {
                let px = if sx > 0 { x } else { x - 1 };
                let py = if sy > 0 { y } else { y - 1 };
                match self.at(px, py) {
                    Some(v) => inside[i] = v,
                    None => known = false,
                }
            }
            let count = inside.iter().filter(|&&v| v).count();
            if !known || !(count == 1 || count == 3) {
                continue;
            }
            let outer = count == 1;
            let odd = inside.iter().position(|&v| v == outer).unwrap_or(0);
            let (sx, sy) = quadrants[odd];
            corners.push(Corner {
                x,
                y,
                sx,
                sy,
                outer,
            });
        }
        corners
    }

    /// Draws the outline: border pixels in `color(x, y)`, the parts of
    /// the shape an outer corner cuts away in `background`, and the parts
    /// an inner corner fills in `surface`.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        surface: Rgb,
        background: Rgb,
        color: impl Fn(i32, i32) -> Rgb,
    ) {
        let corners = self.corners();
        let (w, r) = (self.width, self.radius);
        let in_corner = |px: i32, py: i32| {
            corners.iter().any(|c| {
                let (u, v) = c.local(px, py);
                let span = c.span(w, r);
                span.contains(&u) && span.contains(&v)
            })
        };
        let mut put = |x: i32, y: i32, c: Rgb| canvas.fill_rect(x, y, 1, 1, c);
        // Straight runs: each pixel of an area along a side that faces the
        // background starts a run `w` deep into the shape.
        for a in &self.areas {
            // Each side: its first pixel, the step along it, its length
            // and the direction into the area.
            let (w_len, h_len) = (a.x1 - a.x0, a.y1 - a.y0);
            let sides = [
                ((a.x0, a.y0), (1, 0), w_len, (0, 1)),
                ((a.x0, a.y1 - 1), (1, 0), w_len, (0, -1)),
                ((a.x0, a.y0), (0, 1), h_len, (1, 0)),
                ((a.x1 - 1, a.y0), (0, 1), h_len, (-1, 0)),
            ];
            for ((x0, y0), (ax, ay), len, (dx, dy)) in sides {
                for i in 0..len {
                    let (x, y) = (x0 + i * ax, y0 + i * ay);
                    if self.at(x - dx, y - dy) != Some(false) {
                        continue;
                    }
                    for k in 0..w {
                        let (px, py) = (x + k * dx, y + k * dy);
                        if self.at(px, py) == Some(true) && !in_corner(px, py) {
                            put(px, py, color(px, py));
                        }
                    }
                }
            }
        }
        if self.brackets > 0 {
            self.draw_brackets(&corners, &mut put, &color);
        }
        // Corners: an arc of radius `r` about a centre `r` into the odd
        // quadrant.
        let rf = r as f32;
        for c in &corners {
            let span = c.span(w, r);
            for v in span.clone() {
                for u in span.clone() {
                    let (px, py) = c.pixel(u, v);
                    if self.at(px, py).is_none() {
                        continue;
                    }
                    let d = (u as f32 + 0.5 - rf).hypot(v as f32 + 0.5 - rf);
                    let odd = u >= 0 && v >= 0;
                    if c.outer {
                        if d > rf {
                            put(px, py, background);
                        } else if d > rf - w as f32 {
                            put(px, py, color(px, py));
                        }
                    } else if odd && d <= rf {
                        // Still background.
                    } else if d <= rf + w as f32 {
                        put(px, py, color(px, py));
                    } else if odd {
                        put(px, py, surface);
                    }
                }
            }
        }
    }
}

impl Outline {
    /// The fancy brackets at the inner corners: beside each of the
    /// corner's two background edges, the border grows `brackets` deeper
    /// into the shape for an arm's length, then eases back to the border
    /// along a cosine; the square where the arms meet is filled.
    fn draw_brackets(
        &self,
        corners: &[Corner],
        put: &mut impl FnMut(i32, i32, Rgb),
        color: &impl Fn(i32, i32) -> Rgb,
    ) {
        let (w, b) = (self.width, self.brackets);
        let (arm, ease) = (20 * b, 4 * b);
        let depth = |along: i32| {
            if along < arm {
                b as f32
            } else if along < arm + ease {
                let t = (along - arm) as f32 / ease as f32;
                b as f32 * (1.0 + (std::f32::consts::PI * t).cos()) / 2.0
            } else {
                0.0
            }
        };
        for c in corners.iter().filter(|c| !c.outer) {
            let mut draw = |u: i32, v: i32| {
                let (px, py) = c.pixel(u, v);
                if self.at(px, py) == Some(true) {
                    put(px, py, color(px, py));
                }
            };
            // The square where the arms meet, beyond the border.
            for u in -(w + b)..0 {
                for v in -(w + b)..0 {
                    draw(u, v);
                }
            }
            // The arms: along each background edge while it lasts.
            for along in 0..arm + ease {
                let d = depth(along).round() as i32;
                let (bx, by) = c.pixel(along, 0);
                if self.at(bx, by) == Some(false) {
                    for k in 1..=w + d {
                        draw(along, -k);
                    }
                }
                let (bx, by) = c.pixel(0, along);
                if self.at(bx, by) == Some(false) {
                    for k in 1..=w + d {
                        draw(-k, along);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: Rgb = 0xffffff;
    const SURFACE: Rgb = 0xeeeeee;
    const BORDER: Rgb = 0x888888;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// Draws `rects` (filled with the surface first) on a `size` square.
    fn draw(rects: &[Rect], size: usize, radius: f32) -> Vec<u32> {
        let mut pixels = vec![BG; size * size];
        let mut canvas = Canvas::new(&mut pixels, size, size);
        for r in rects {
            r.fill(&mut canvas, SURFACE);
        }
        let bounds = rect(0.0, 0.0, size as f32, size as f32);
        Outline::new(rects, bounds, 2.0, radius).draw(&mut canvas, SURFACE, BG, |_, _| BORDER);
        pixels
    }

    #[test]
    fn a_rectangle_is_bordered_inside_once() {
        let pixels = draw(&[rect(10.0, 10.0, 20.0, 20.0)], 40, 2.0);
        let at = |x: usize, y: usize| pixels[y * 40 + x];
        assert_eq!(at(20, 10), BORDER);
        assert_eq!(at(20, 11), BORDER);
        assert_eq!(at(20, 12), SURFACE, "two pixels thick");
        assert_eq!(at(20, 9), BG);
        assert_eq!(at(29, 20), BORDER);
    }

    #[test]
    fn touching_rectangles_join_without_a_seam() {
        // Two stacked headers: no border between them.
        let rects = [rect(10.0, 10.0, 20.0, 10.0), rect(10.0, 20.0, 20.0, 10.0)];
        let pixels = draw(&rects, 40, 2.0);
        let at = |x: usize, y: usize| pixels[y * 40 + x];
        for y in 16..24 {
            assert_eq!(at(20, y), SURFACE, "row {y}");
        }
    }

    #[test]
    fn the_window_edge_has_no_border() {
        let pixels = draw(&[rect(0.0, 10.0, 40.0, 10.0)], 40, 2.0);
        assert_eq!(pixels[15 * 40], SURFACE);
        assert_eq!(pixels[10 * 40 + 20], BORDER);
    }

    #[test]
    fn outer_corners_are_cut_round_and_inner_ones_filled() {
        // A column with a tab sticking out to its left: an inner corner
        // above and below the tab, outer corners at the tab's ends.
        let column = rect(20.0, 0.0, 10.0, 40.0);
        let tab = rect(10.0, 15.0, 10.0, 10.0);
        let pixels = draw(&[column, tab], 40, 6.0);
        let at = |x: usize, y: usize| pixels[y * 40 + x];
        assert_eq!(at(10, 15), BG, "the tab's corner is cut away");
        // The inner corner: the border curves out of the column into the
        // corner instead of running straight down its edge.
        assert_eq!(at(19, 14), BORDER, "the border fills the corner");
        assert_eq!(at(16, 11), BG, "inside the curve");
        assert_eq!(at(20, 5), BORDER, "until past the curve");
        assert_eq!(at(19, 10), BG);
        // A straight run of border far from any corner.
        assert_eq!(at(10, 20), BORDER);
        assert_eq!(at(20, 35), BORDER);
        // No pixel but the given colors.
        assert!(pixels.iter().all(|p| [BG, SURFACE, BORDER].contains(p)));
    }

    #[test]
    fn fancy_inner_corners_get_brackets_into_the_shape() {
        // A tall column with a tab to its left, square and bracketed 2
        // deep.
        let rects = [rect(20.0, 0.0, 10.0, 120.0), rect(10.0, 100.0, 10.0, 10.0)];
        let mut pixels = vec![BG; 120 * 120];
        let mut canvas = Canvas::new(&mut pixels, 120, 120);
        for r in &rects {
            r.fill(&mut canvas, SURFACE);
        }
        let bounds = rect(0.0, 0.0, 120.0, 120.0);
        Outline::new(&rects, bounds, 2.0, 0.0)
            .with_brackets(2)
            .draw(&mut canvas, SURFACE, BG, |_, _| BORDER);
        let at = |x: usize, y: usize| pixels[y * 120 + x];
        // The inner corner above the tab, at (20, 100): the background is
        // up and left. Near it the column's left edge is bordered 2 + 2
        // deep, and the tab's top edge too.
        assert_eq!(at(23, 97), BORDER, "the column's edge, thickened");
        assert_eq!(at(24, 97), SURFACE, "2 deeper than the border, no more");
        assert_eq!(at(15, 103), BORDER, "the tab's top edge, thickened");
        assert_eq!(at(15, 104), SURFACE);
        assert_eq!(at(23, 103), BORDER, "the square where the arms meet");
        // Away from the corner it eases back to the plain border.
        assert_eq!(at(23, 40), SURFACE, "eased back far from the corner");
        assert_eq!(at(21, 40), BORDER, "where the plain border runs on");
        // The outer corners stay square: nothing cut away.
        assert_eq!(at(10, 100), BORDER);
    }

    #[test]
    fn corners_are_found_by_what_surrounds_them() {
        let outline = Outline::new(
            &[rect(20.0, 0.0, 10.0, 40.0), rect(10.0, 15.0, 10.0, 10.0)],
            rect(0.0, 0.0, 40.0, 40.0),
            2.0,
            6.0,
        );
        let corners = outline.corners();
        let outer: Vec<_> = corners
            .iter()
            .filter(|c| c.outer)
            .map(|c| (c.x, c.y))
            .collect();
        let inner: Vec<_> = corners
            .iter()
            .filter(|c| !c.outer)
            .map(|c| (c.x, c.y))
            .collect();
        assert_eq!(outer, [(10, 15), (10, 25)]);
        assert_eq!(inner, [(20, 15), (20, 25)]);
    }
}
