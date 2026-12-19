//! Font loading, glyph rasterization and text measurement.
//!
//! Text is laid out on a grid of whole pixels so every glyph is drawn at
//! the same subpixel phase, which keeps it crisp at any display scale.
//! When the desktop asks for hinting, the x-height is also snapped to the
//! pixel grid (like FreeType's "slight" hinting), and when it asks for
//! subpixel rendering, glyphs are rendered at three times the horizontal
//! resolution and filtered like FreeType does for LCD screens.

use std::collections::HashMap;
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ab_glyph::{point, Font, FontArc, FontRef, OutlinedGlyph, PxScale, ScaleFont};
#[cfg(not(target_arch = "wasm32"))]
use memmap2::Mmap;

use crate::fonts::{FontFile, LcdFilter, RenderOptions, Subpixel};

/// How far x-height snapping may stretch glyphs vertically.
const MAX_HINT_STRETCH: f32 = 0.12;
/// Horizontal shift per pixel of height for slanted (faux italic) text.
const SLANT: f32 = 0.2;

/// A rasterized glyph placed relative to the pen position on the baseline:
/// 8-bit coverage, one value per pixel or (for subpixel rendering) three,
/// in red, green, blue order.
pub struct Bitmap {
    pub left: i32,
    /// Offset from the baseline to the top row (negative is above).
    pub top: i32,
    pub width: usize,
    pub height: usize,
    /// Whether `coverage` holds three values per pixel.
    pub subpixel: bool,
    pub coverage: Vec<u8>,
}

pub struct Glyph {
    /// Horizontal pen advance in whole pixels.
    pub advance: f32,
    /// `None` for glyphs with no outline, such as space.
    pub bitmap: Option<Bitmap>,
}

#[derive(Debug)]
pub enum FontError {
    NotFound(String),
    Read(std::io::Error),
    Parse,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(family) if family.is_empty() => {
                write!(f, "no monospace font found (is fontconfig installed?)")
            }
            Self::NotFound(family) => write!(f, "font {family:?} is not installed"),
            Self::Read(err) => write!(f, "could not read font file: {err}"),
            Self::Parse => write!(f, "font file is not a usable OpenType font"),
        }
    }
}

impl std::error::Error for FontError {}

/// The bytes of the font file at `path`, mapped into memory rather than
/// read: only the parts used (the tables, the outlines of the glyphs
/// drawn) are paged in, as clean pages shared with every other program
/// using the font, instead of a private copy of the whole file. Each
/// file is mapped once and kept for the life of the process, however
/// many faces and sizes use it.
fn mapped_font(path: &Path) -> Result<&'static [u8], FontError> {
    static MAPPED: Mutex<Vec<(PathBuf, &'static [u8])>> = Mutex::new(Vec::new());
    let mut mapped = MAPPED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, data)) = mapped.iter().find(|(p, _)| p == path) {
        return Ok(data);
    }
    let data = font_data(path)?;
    mapped.push((path.to_owned(), data));
    Ok(data)
}

/// The font file at `path`, mapped and kept for the life of the process.
#[cfg(not(target_arch = "wasm32"))]
fn font_data(path: &Path) -> Result<&'static [u8], FontError> {
    let file = File::open(path).map_err(FontError::Read)?;
    // SAFETY: the mapping is read-only. Font files are not rewritten in
    // place while installed (package managers replace them by renaming,
    // which leaves this mapping on the old file); if one were truncated
    // underneath us, reading past its end would fault.
    let map = unsafe { Mmap::map(&file) }.map_err(FontError::Read)?;
    Ok(Box::leak(Box::new(map)))
}

/// The font file at `path`, read (the browser has no mapped files) and
/// kept for the life of the process.
#[cfg(target_arch = "wasm32")]
fn font_data(path: &Path) -> Result<&'static [u8], FontError> {
    let bytes = crate::sys::fs::read(path).map_err(FontError::Read)?;
    Ok(Box::leak(bytes.into_boxed_slice()))
}

/// One font at one pixel size, with a cache of rasterized glyphs.
pub struct FontFace {
    /// The font's data, shared by its copies at other sizes.
    font: FontArc,
    px: f32,
    options: RenderOptions,
    /// The scale glyphs are rasterized at: `px`, stretched vertically by
    /// hinting and horizontally for subpixel rendering.
    raster: PxScale,
    /// Slant glyphs, for italic text in a family without an italic face.
    slant: bool,
    glyphs: HashMap<char, Glyph>,
}

impl FontFace {
    pub fn load(file: &FontFile, px: f32, options: RenderOptions) -> Result<Self, FontError> {
        let data = mapped_font(&file.path)?;
        let font =
            FontRef::try_from_slice_and_index(data, file.index).map_err(|_| FontError::Parse)?;
        let font = FontArc::new(font);
        let raster = raster_scale(&font, px, options);
        Ok(Self {
            font,
            px,
            options,
            raster,
            slant: false,
            glyphs: HashMap::new(),
        })
    }

    /// This face at `px`, sharing its font data, with no glyphs cached.
    pub fn at_size(&self, px: f32) -> Self {
        Self {
            font: self.font.clone(),
            px,
            options: self.options,
            raster: raster_scale(&self.font, px, self.options),
            slant: self.slant,
            glyphs: HashMap::new(),
        }
    }

    /// This face with its glyphs slanted like italics.
    pub fn slanted(mut self) -> Self {
        self.slant = true;
        self.glyphs.clear();
        self
    }

    /// Changes the pixel size, dropping cached glyphs.
    /// The text size, in pixels.
    pub fn px(&self) -> f32 {
        self.px
    }

    pub fn set_size(&mut self, px: f32) {
        if self.px != px {
            self.px = px;
            self.raster = raster_scale(&self.font, px, self.options);
            self.glyphs.clear();
        }
    }

    fn scale(&self) -> PxScale {
        em_scale(&self.font, self.px)
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&self) -> f32 {
        self.font.as_scaled(self.scale()).ascent()
    }

    /// Height of one line of text, including the font's line gap.
    pub fn line_height(&self) -> f32 {
        let scaled = self.font.as_scaled(self.scale());
        scaled.height() + scaled.line_gap()
    }

    /// The rasterized glyph for `ch`, rendering and caching it on first use.
    pub fn glyph(&mut self, ch: char) -> &Glyph {
        let Self {
            font,
            px,
            options,
            raster,
            slant,
            glyphs,
        } = self;
        glyphs.entry(ch).or_insert_with(|| {
            let mut glyph = rasterize(font, *px, *raster, *options, ch);
            if *slant {
                glyph.bitmap = glyph.bitmap.map(slanted);
            }
            glyph
        })
    }
}

/// The scale to rasterize at for `px`: with hinting, the height is
/// stretched slightly so the x-height is a whole number of pixels, and
/// with subpixel rendering the width is tripled.
fn raster_scale(font: &FontArc, px: f32, options: RenderOptions) -> PxScale {
    let PxScale { x, mut y } = em_scale(font, px);
    if options.hinting {
        if let Some(x_height) = x_height(font, px).filter(|&h| h >= 1.0) {
            let stretch =
                (x_height.round() / x_height).clamp(1.0 - MAX_HINT_STRETCH, 1.0 + MAX_HINT_STRETCH);
            y *= stretch;
        }
    }
    let x = if options.subpixel == Subpixel::None {
        x
    } else {
        x * 3.0
    };
    PxScale { x, y }
}

/// The ab_glyph scale for an em size of `px` pixels. Font sizes everywhere
/// else (FreeType, KDE, CSS) give the em size; ab_glyph's scale is the
/// height from descent to ascent, which is usually larger.
fn em_scale(font: &FontArc, px: f32) -> PxScale {
    let em = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(px * font.height_unscaled() / em)
}

/// Height of a lowercase `x` in pixels at em size `px`.
fn x_height(font: &FontArc, px: f32) -> Option<f32> {
    x_height_at(font, em_scale(font, px))
}

/// Height of a lowercase `x` in pixels when drawn at `scale`.
fn x_height_at(font: &FontArc, scale: PxScale) -> Option<f32> {
    let outline = font.outline(font.glyph_id('x'))?;
    let units = outline.bounds.max.y.abs().max(outline.bounds.min.y.abs());
    Some(units * font.as_scaled(scale).v_scale_factor())
}

fn rasterize(font: &FontArc, px: f32, raster: PxScale, options: RenderOptions, ch: char) -> Glyph {
    let id = font.glyph_id(ch);
    let advance = font
        .as_scaled(em_scale(font, px))
        .h_advance(id)
        .round()
        .max(0.0);
    let bitmap = font
        .outline_glyph(id.with_scale_and_position(raster, point(0.0, 0.0)))
        .map(|outlined| match options.subpixel {
            Subpixel::None => grayscale(&outlined),
            order => subpixel(&outlined, order, options.filter),
        });
    Glyph { advance, bitmap }
}

/// `bitmap` sheared to lean right, by [`SLANT`] pixels per pixel above the
/// baseline, sampling between pixels so edges stay smooth.
fn slanted(bitmap: Bitmap) -> Bitmap {
    let channels = if bitmap.subpixel { 3 } else { 1 };
    let shift = |row: usize| -((bitmap.top + row as i32) as f32 + 0.5) * SLANT;
    let (lowest, highest) = (shift(bitmap.height.saturating_sub(1)), shift(0));
    let offset = lowest.floor() as i32;
    let width = bitmap.width + (highest.ceil() as i32 - offset) as usize;
    let mut coverage = vec![0u8; width * bitmap.height * channels];
    for row in 0..bitmap.height {
        let source_row =
            &bitmap.coverage[row * bitmap.width * channels..][..bitmap.width * channels];
        let sample = |x: i32, c: usize| -> f32 {
            usize::try_from(x)
                .ok()
                .filter(|&x| x < bitmap.width)
                .map_or(0.0, |x| f32::from(source_row[x * channels + c]))
        };
        for x in 0..width {
            let from = x as f32 + offset as f32 - shift(row);
            let (whole, frac) = (from.floor(), from - from.floor());
            for c in 0..channels {
                let value =
                    sample(whole as i32, c) * (1.0 - frac) + sample(whole as i32 + 1, c) * frac;
                coverage[(row * width + x) * channels + c] = value.round() as u8;
            }
        }
    }
    Bitmap {
        left: bitmap.left + offset,
        width,
        coverage,
        ..bitmap
    }
}

/// Coverage of `outlined` as an `f32` per raster pixel, with its bounds.
fn coverage(outlined: &OutlinedGlyph) -> (i32, i32, usize, usize, Vec<f32>) {
    let bounds = outlined.px_bounds();
    let width = bounds.width() as usize;
    let height = bounds.height() as usize;
    let mut cells = vec![0.0; width * height];
    outlined.draw(|x, y, c| {
        if let Some(cell) = cells.get_mut(y as usize * width + x as usize) {
            *cell = c.clamp(0.0, 1.0);
        }
    });
    (
        bounds.min.x as i32,
        bounds.min.y as i32,
        width,
        height,
        cells,
    )
}

fn grayscale(outlined: &OutlinedGlyph) -> Bitmap {
    let (left, top, width, height, cells) = coverage(outlined);
    Bitmap {
        left,
        top,
        width,
        height,
        subpixel: false,
        coverage: cells.iter().map(|&c| to_byte(c)).collect(),
    }
}

/// FreeType's LCD filter weights (out of 256) for five neighbouring
/// subpixels.
fn filter_weights(filter: LcdFilter) -> [u32; 5] {
    match filter {
        LcdFilter::Default => [0x08, 0x4d, 0x56, 0x4d, 0x08],
        LcdFilter::Light => [0x00, 0x55, 0x56, 0x55, 0x00],
        LcdFilter::None => [0x00, 0x00, 0x100, 0x00, 0x00],
    }
}

/// Turns a glyph rasterized at triple horizontal resolution into one
/// coverage value per color stripe, filtered to limit color fringes.
fn subpixel(outlined: &OutlinedGlyph, order: Subpixel, filter: LcdFilter) -> Bitmap {
    let (sub_left, top, sub_width, height, cells) = coverage(outlined);
    let weights = filter_weights(filter);
    // The filter spreads coverage two subpixels to each side.
    let first = sub_left - 2;
    let last = sub_left + sub_width as i32 + 1;
    let left = first.div_euclid(3);
    let width = (last.div_euclid(3) - left + 1) as usize;
    let mut out = vec![0u8; width * height * 3];
    for row in 0..height {
        let line = &cells[row * sub_width..(row + 1) * sub_width];
        let at = |s: i32| -> f32 {
            let i = s - sub_left;
            if (0..sub_width as i32).contains(&i) {
                line[i as usize]
            } else {
                0.0
            }
        };
        for s in first..=last {
            let filtered: f32 = weights
                .iter()
                .enumerate()
                .map(|(k, &w)| at(s + k as i32 - 2) * w as f32)
                .sum::<f32>()
                / 256.0;
            let pixel = (s.div_euclid(3) - left) as usize;
            let stripe = s.rem_euclid(3) as usize;
            let channel = if order == Subpixel::Bgr {
                2 - stripe
            } else {
                stripe
            };
            out[(row * width + pixel) * 3 + channel] = to_byte(filtered);
        }
    }
    Bitmap {
        left,
        top,
        width,
        height,
        subpixel: true,
        coverage: out,
    }
}

fn to_byte(coverage: f32) -> u8 {
    (coverage.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::locate;

    // These tests need a monospace font installed, as the app itself does.
    fn face(options: RenderOptions) -> FontFace {
        let files = locate("").expect("a monospace font must be installed");
        FontFace::load(&files.regular, 16.0, options).unwrap()
    }

    fn plain() -> FontFace {
        face(RenderOptions::default())
    }

    #[test]
    fn a_font_file_is_mapped_once_for_every_face_using_it() {
        let files = locate("").expect("a monospace font must be installed");
        let first = mapped_font(&files.regular.path).unwrap();
        let again = mapped_font(&files.regular.path).unwrap();
        assert!(std::ptr::eq(first, again));
        assert_eq!(first, std::fs::read(&files.regular.path).unwrap());
        let missing = Path::new("/nonexistent/font.ttf");
        assert!(matches!(mapped_font(missing), Err(FontError::Read(_))));
    }

    #[test]
    fn monospace_chars_share_one_whole_pixel_advance() {
        let mut face = plain();
        let i = face.glyph('i').advance;
        assert!(i > 0.0);
        assert_eq!(i.fract(), 0.0);
        assert_eq!(face.glyph('W').advance, i);
        assert_eq!(face.glyph('#').advance, i);
    }

    #[test]
    fn space_has_advance_but_no_bitmap() {
        let mut face = plain();
        let space = face.glyph(' ');
        assert!(space.advance > 0.0);
        assert!(space.bitmap.is_none());
    }

    #[test]
    fn visible_glyph_sits_above_baseline() {
        let mut face = plain();
        let bitmap = face.glyph('H').bitmap.as_ref().expect("H has an outline");
        assert!(bitmap.top < 0);
        assert!(bitmap.coverage.iter().any(|&c| c > 0));
        assert_eq!(bitmap.coverage.len(), bitmap.width * bitmap.height);
        assert!(!bitmap.subpixel);
    }

    #[test]
    fn resizing_rerasterizes() {
        let mut face = plain();
        let small = face.glyph('m').advance;
        face.set_size(32.0);
        assert!((face.glyph('m').advance - 2.0 * small).abs() <= 1.0);
        assert!(face.line_height() > face.ascent());
    }

    #[test]
    fn hinting_snaps_the_x_height_to_whole_pixels() {
        for px in [13.0, 16.0, 17.5, 20.0, 22.5] {
            let mut face = face(RenderOptions {
                hinting: true,
                ..RenderOptions::default()
            });
            face.set_size(px);
            let x_height = x_height_at(&face.font, face.raster).unwrap();
            assert!(
                (x_height - x_height.round()).abs() < 0.01,
                "{px}px: x-height {x_height}"
            );
            // The top of a flat-topped 'x' then lands on a pixel edge, so
            // its top row is (nearly) fully covered.
            let x = face.glyph('x').bitmap.as_ref().unwrap();
            let top_row = x
                .coverage
                .chunks(x.width)
                .find(|row| row.iter().any(|&c| c > 0))
                .unwrap();
            assert!(top_row.iter().any(|&c| c > 150), "{px}px: {top_row:?}");
        }
    }

    #[test]
    fn subpixel_glyphs_have_three_channels_with_color_fringes() {
        let mut face = face(RenderOptions {
            subpixel: Subpixel::Rgb,
            ..RenderOptions::default()
        });
        let advance = face.glyph('l').advance;
        let bitmap = face.glyph('l').bitmap.as_ref().unwrap();
        assert!(bitmap.subpixel);
        assert_eq!(bitmap.coverage.len(), bitmap.width * bitmap.height * 3);
        // Same advance as grayscale rendering: layout does not change.
        assert_eq!(advance, plain().glyph('l').advance);
        let fringe = bitmap
            .coverage
            .chunks(3)
            .any(|px| px[0] != px[1] || px[1] != px[2]);
        assert!(fringe, "channels differ at the edges of strokes");
    }

    #[test]
    fn bgr_mirrors_rgb_channels() {
        let render = |subpixel| {
            let mut face = face(RenderOptions {
                subpixel,
                ..RenderOptions::default()
            });
            face.glyph('k').bitmap.as_ref().unwrap().coverage.clone()
        };
        let (rgb, bgr) = (render(Subpixel::Rgb), render(Subpixel::Bgr));
        let swapped: Vec<u8> = rgb.chunks(3).flat_map(|p| [p[2], p[1], p[0]]).collect();
        assert_eq!(swapped, bgr);
    }

    #[test]
    fn sizes_are_em_sizes_like_other_apps() {
        let mut face = plain();
        let em = face.font.units_per_em().unwrap();
        let id = face.font.glyph_id('M');
        let expected = face.font.h_advance_unscaled(id) * 16.0 / em;
        assert_eq!(face.glyph('M').advance, expected.round());
    }

    #[test]
    fn lcd_filter_weights_sum_to_one() {
        for filter in [LcdFilter::Default, LcdFilter::Light, LcdFilter::None] {
            assert_eq!(filter_weights(filter).iter().sum::<u32>(), 256);
        }
    }

    #[test]
    fn slanting_leans_the_top_to_the_right() {
        // A one-pixel vertical bar from 4 pixels above the baseline to it.
        let bar = Bitmap {
            left: 0,
            top: -4,
            width: 1,
            height: 4,
            subpixel: false,
            coverage: vec![255; 4],
        };
        let slanted = slanted(bar);
        let centre = |row: usize| {
            let cells = &slanted.coverage[row * slanted.width..][..slanted.width];
            let total: f32 = cells.iter().map(|&c| f32::from(c)).sum();
            let weighted: f32 = cells
                .iter()
                .enumerate()
                .map(|(x, &c)| x as f32 * f32::from(c))
                .sum();
            slanted.left as f32 + weighted / total
        };
        assert!(centre(0) > centre(3) + 0.5, "the top row is further right");
        let ink: u32 = slanted.coverage.iter().map(|&c| u32::from(c)).sum();
        assert!((ink as i32 - 4 * 255).abs() <= 8, "coverage is kept");
    }
}
