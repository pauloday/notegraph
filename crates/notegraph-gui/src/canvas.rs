//! Minimal CPU drawing onto a `0RGB` `u32` framebuffer.
//!
//! This is all the 2D graphics the editor needs (solid rectangles and
//! anti-aliased glyph masks), so no 2D graphics library is pulled in.

/// A color packed as `0x00RRGGBB`, the pixel format softbuffer presents.
pub type Rgb = u32;

#[cfg(test)]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// A mutable view of a framebuffer. All drawing is clipped to its bounds
/// and to the current clip rectangle.
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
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
            pixels,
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
        self.pixels.fill(color);
    }

    /// Fills the rectangle at (`x`, `y`) of size `w`×`h`.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w, h) else {
            return;
        };
        for row in y0..y1 {
            self.pixels[row * self.width + x0..row * self.width + x1].fill(color);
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
        let (first_tx, last_tx) = (index(x0, origin.0), index(x1 - 1, origin.0));
        let mut colors = Vec::with_capacity((last_tx - first_tx + 1) as usize);
        let mut y = y0;
        while y < y1 {
            let ty = index(y, origin.1);
            // The pixel rows of this square's row, within the clip.
            let end = ((origin.1 as i64 + (ty + 1) * size) as usize).min(y1);
            colors.clear();
            colors.extend((first_tx..=last_tx).map(|tx| texel(tx, ty)));
            for row in y..end {
                let line = &mut self.pixels[row * self.width..(row + 1) * self.width];
                for (x, pixel) in line.iter_mut().enumerate().take(x1).skip(x0) {
                    *pixel = colors[(index(x, origin.0) - first_tx) as usize];
                }
            }
            y = end;
        }
    }

    /// Blends `color` onto the canvas through an 8-bit coverage `mask` of
    /// size `w`×`h` placed at (`x`, `y`).
    pub fn draw_mask(&mut self, x: i32, y: i32, w: usize, h: usize, mask: &[u8], color: Rgb) {
        debug_assert_eq!(mask.len(), w * h);
        let Some((x0, y0, x1, y1)) = self.clip_rect(x, y, w as i32, h as i32) else {
            return;
        };
        for row in y0..y1 {
            let mask_row = (row as i32 - y) as usize * w;
            for col in x0..x1 {
                let alpha = mask[mask_row + (col as i32 - x) as usize];
                if alpha > 0 {
                    let pixel = &mut self.pixels[row * self.width + col];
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
        for row in y0..y1 {
            let mask_row = (row as i32 - y) as usize * w;
            for col in x0..x1 {
                let i = (mask_row + (col as i32 - x) as usize) * 3;
                let (r, g, b) = (mask[i], mask[i + 1], mask[i + 2]);
                if r | g | b != 0 {
                    let pixel = &mut self.pixels[row * self.width + col];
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
        for row in y0..y1 {
            for pixel in &mut self.pixels[row * self.width + x0..row * self.width + x1] {
                *pixel ^= 0x00ff_ffff;
            }
        }
    }

    /// [`Canvas::dashed_hline`], its dashes inverting what is there.
    pub fn inverted_dashed_hline(&mut self, x0: i32, x1: i32, y: i32, h: i32, dash: i32) {
        let dash = dash.max(1);
        let mut x = x0.div_euclid(2 * dash) * 2 * dash;
        while x < x1 {
            let start = x.max(x0);
            self.invert_rect(start, y, (x + dash).min(x1) - start, h);
            x += 2 * dash;
        }
    }

    /// [`Canvas::dashed_vline`], its dashes inverting what is there.
    pub fn inverted_dashed_vline(&mut self, x: i32, y0: i32, y1: i32, w: i32, dash: i32) {
        let dash = dash.max(1);
        let mut y = y0.div_euclid(2 * dash) * 2 * dash;
        while y < y1 {
            let start = y.max(y0);
            self.invert_rect(x, start, w, (y + dash).min(y1) - start);
            y += 2 * dash;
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
    fn inverting_twice_restores_and_dashes_invert_only_their_pixels() {
        let mut pixels = vec![0x0012_3456; 20 * 4];
        let mut canvas = Canvas::new(&mut pixels, 20, 4);
        canvas.invert_rect(0, 0, 2, 1);
        assert_eq!(canvas.pixels[0], 0x00ed_cba9);
        canvas.invert_rect(0, 0, 1, 1);
        assert_eq!(canvas.pixels[0], 0x0012_3456);
        canvas.inverted_dashed_hline(0, 20, 2, 1, 4);
        let row: Vec<bool> = (0..20)
            .map(|x| canvas.pixels[40 + x] != 0x0012_3456)
            .collect();
        assert!(row[..4].iter().all(|&i| i) && row[4..8].iter().all(|&i| !i));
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
}
