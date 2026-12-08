//! Minimal 2D drawing: solid rectangles and anti-aliased glyph masks.
//!
//! This is all the 2D graphics the editor needs, so no 2D graphics library
//! is pulled in. A [`Canvas`] either draws straight onto a `0RGB` `u32`
//! framebuffer (software rendering), or records the draws in a
//! [`Recording`] for the GPU renderer to replay.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// A color packed as `0x00RRGGBB`, the pixel format softbuffer presents.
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
        let (first_tx, last_tx) = (index(x0, origin.0), index(x1 - 1, origin.0));
        let pixels = match &mut self.target {
            Target::Pixels(pixels) => pixels,
            Target::Record(recording) => {
                // A pixel a texel, stretched over the clip by the GPU.
                let (first_ty, last_ty) = (index(y0, origin.1), index(y1 - 1, origin.1));
                let image = TexelImage {
                    width: (last_tx - first_tx + 1) as usize,
                    height: (last_ty - first_ty + 1) as usize,
                    rgba: (first_ty..=last_ty)
                        .flat_map(|ty| (first_tx..=last_tx).map(move |tx| (tx, ty)))
                        .flat_map(|(tx, ty)| {
                            let c = texel(tx, ty);
                            [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
                        })
                        .collect(),
                };
                recording.images.push(image);
                // Where the clip starts in the image, in pixels of the
                // canvas: the first texel's corner is this far before it.
                let corner = |p: usize, o: i32, first: i64| p as i64 - (o as i64 + first * size);
                recording.ops.push(Op::Texels {
                    rect: [x0, y0, x1, y1].map(|v| v as i32),
                    image: recording.images.len() - 1,
                    offset: [
                        corner(x0, origin.0, first_tx) as i32,
                        corner(y0, origin.1, first_ty) as i32,
                    ],
                    size: size as i32,
                });
                return;
            }
        };
        let mut colors = Vec::with_capacity((last_tx - first_tx + 1) as usize);
        let mut y = y0;
        while y < y1 {
            let ty = index(y, origin.1);
            // The pixel rows of this square's row, within the clip.
            let end = ((origin.1 as i64 + (ty + 1) * size) as usize).min(y1);
            colors.clear();
            colors.extend((first_tx..=last_tx).map(|tx| texel(tx, ty)));
            for row in y..end {
                let line = &mut pixels[row * self.width..(row + 1) * self.width];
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
    /// The recording's texel image `image`, each of its pixels a square
    /// `size` canvas pixels across, its top left corner `offset` pixels
    /// before `rect`'s.
    Texels {
        rect: [i32; 4],
        image: usize,
        offset: [i32; 2],
        size: i32,
    },
}

/// Texels recorded by [`Canvas::fill_texels`]: a pixel each, as RGBA.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TexelImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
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
    /// The texel images [`Op::Texels`] draws, by index.
    pub images: Vec<TexelImage>,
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
        self.images.clear();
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
    fn inverting_twice_restores_and_dashes_invert_only_their_pixels() {
        let mut pixels = vec![0x0012_3456; 20 * 4];
        let mut canvas = Canvas::new(&mut pixels, 20, 4);
        canvas.invert_rect(0, 0, 2, 1);
        canvas.invert_rect(0, 0, 1, 1);
        canvas.inverted_dashed_hline(0, 20, 2, 1, 4);
        assert_eq!(pixels[0], 0x0012_3456, "inverted twice");
        assert_eq!(pixels[1], 0x00ed_cba9);
        let row: Vec<bool> = (0..20).map(|x| pixels[40 + x] != 0x0012_3456).collect();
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
                Op::Texels {
                    rect,
                    image,
                    offset,
                    size,
                } => {
                    // As the GPU samples it: each pixel's centre, nearest.
                    let image = &recording.images[image];
                    let [x0, y0, x1, y1] = rect.map(|v| v as usize);
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let tx = (x - x0) as i32 + offset[0];
                            let ty = (y - y0) as i32 + offset[1];
                            let (tx, ty) = ((tx / size) as usize, (ty / size) as usize);
                            let i = (ty * image.width + tx) * 4;
                            let c = &image.rgba[i..i + 3];
                            pixels[y * recording.width + x] =
                                (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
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
    fn recorded_texels_and_inversions_replay_as_drawn() {
        let draw = |canvas: &mut Canvas| {
            canvas.clear(rgb(250, 240, 230));
            canvas.set_clip(1, 2, 9, 5);
            let texel = |tx: i64, ty: i64| rgb((tx * 40 + 100) as u8, (ty * 30 + 90) as u8, 7);
            canvas.fill_texels(3, (-2, 1), texel);
            canvas.reset_clip();
            canvas.invert_rect(2, 1, 5, 4);
            canvas.inverted_dashed_hline(0, 12, 8, 1, 2);
        };
        let (w, h) = (12, 9);
        let mut pixels = vec![0; w * h];
        draw(&mut Canvas::new(&mut pixels, w, h));
        let mut recording = Recording::default();
        draw(&mut Canvas::record(&mut recording, w, h));
        assert_eq!(recording.images.len(), 1);
        let image = &recording.images[0];
        assert_eq!(image.rgba.len(), image.width * image.height * 4);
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
