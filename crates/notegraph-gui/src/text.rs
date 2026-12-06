//! Font loading, glyph rasterization and text measurement.

use std::collections::HashMap;
use std::fmt;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};

/// A rasterized glyph: an 8-bit coverage mask placed relative to the pen
/// position on the baseline.
pub struct Bitmap {
    pub left: i32,
    /// Offset from the baseline to the top row (negative is above).
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

pub struct Glyph {
    /// Horizontal pen advance in pixels.
    pub advance: f32,
    /// `None` for glyphs with no outline, such as space.
    pub bitmap: Option<Bitmap>,
}

#[derive(Debug)]
pub enum FontError {
    NoFontconfig,
    NotFound(String),
    Read(std::io::Error),
    Parse,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFontconfig => write!(f, "could not initialize fontconfig"),
            Self::NotFound(family) => write!(f, "no font found for family {family:?}"),
            Self::Read(err) => write!(f, "could not read font file: {err}"),
            Self::Parse => write!(f, "font file is not a usable OpenType font"),
        }
    }
}

impl std::error::Error for FontError {}

/// One font at one pixel size, with a cache of rasterized glyphs.
pub struct FontFace {
    font: FontVec,
    scale: PxScale,
    glyphs: HashMap<char, Glyph>,
}

impl FontFace {
    /// Loads the desktop's default monospace font via fontconfig.
    pub fn monospace(px: f32) -> Result<Self, FontError> {
        Self::find("monospace", None, px)
    }

    /// Loads the bold variant of the desktop's monospace font.
    pub fn monospace_bold(px: f32) -> Result<Self, FontError> {
        Self::find("monospace", Some("Bold"), px)
    }

    fn find(family: &str, style: Option<&str>, px: f32) -> Result<Self, FontError> {
        let fontconfig = fontconfig::Fontconfig::new().ok_or(FontError::NoFontconfig)?;
        let found = fontconfig
            .find(family, style)
            .map_err(|_| FontError::NotFound(family.into()))?;
        let data = std::fs::read(&found.path).map_err(FontError::Read)?;
        let index = found.index.unwrap_or(0).max(0) as u32;
        Self::from_bytes(data, index, px)
    }

    pub fn from_bytes(data: Vec<u8>, index: u32, px: f32) -> Result<Self, FontError> {
        let font = FontVec::try_from_vec_and_index(data, index).map_err(|_| FontError::Parse)?;
        Ok(Self {
            font,
            scale: PxScale::from(px),
            glyphs: HashMap::new(),
        })
    }

    /// Changes the pixel size, dropping cached glyphs.
    pub fn set_size(&mut self, px: f32) {
        if self.scale != PxScale::from(px) {
            self.scale = PxScale::from(px);
            self.glyphs.clear();
        }
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&self) -> f32 {
        self.font.as_scaled(self.scale).ascent()
    }

    /// Height of one line of text, including the font's line gap.
    pub fn line_height(&self) -> f32 {
        let scaled = self.font.as_scaled(self.scale);
        scaled.height() + scaled.line_gap()
    }

    /// The rasterized glyph for `ch`, rendering and caching it on first use.
    pub fn glyph(&mut self, ch: char) -> &Glyph {
        let (font, scale) = (&self.font, self.scale);
        self.glyphs
            .entry(ch)
            .or_insert_with(|| rasterize(font, scale, ch))
    }
}

fn rasterize(font: &FontVec, scale: PxScale, ch: char) -> Glyph {
    let id = font.glyph_id(ch);
    let advance = font.as_scaled(scale).h_advance(id);
    let bitmap = font
        .outline_glyph(id.with_scale_and_position(scale, point(0.0, 0.0)))
        .map(|outlined| {
            let bounds = outlined.px_bounds();
            let width = bounds.width() as usize;
            let height = bounds.height() as usize;
            let mut coverage = vec![0; width * height];
            outlined.draw(|x, y, c| {
                if let Some(cell) = coverage.get_mut(y as usize * width + x as usize) {
                    *cell = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
            Bitmap {
                left: bounds.min.x as i32,
                top: bounds.min.y as i32,
                width,
                height,
                coverage,
            }
        });
    Glyph { advance, bitmap }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These tests need a monospace font installed, as the app itself does.
    fn face() -> FontFace {
        FontFace::monospace(16.0).expect("a monospace font must be installed")
    }

    #[test]
    fn monospace_chars_share_one_advance() {
        let mut face = face();
        let i = face.glyph('i').advance;
        assert!(i > 0.0);
        assert_eq!(face.glyph('W').advance, i);
        assert_eq!(face.glyph('#').advance, i);
    }

    #[test]
    fn space_has_advance_but_no_bitmap() {
        let mut face = face();
        let space = face.glyph(' ');
        assert!(space.advance > 0.0);
        assert!(space.bitmap.is_none());
    }

    #[test]
    fn visible_glyph_sits_above_baseline() {
        let mut face = face();
        let bitmap = face.glyph('H').bitmap.as_ref().expect("H has an outline");
        assert!(bitmap.top < 0);
        assert!(bitmap.coverage.iter().any(|&c| c > 0));
        assert_eq!(bitmap.coverage.len(), bitmap.width * bitmap.height);
    }

    #[test]
    fn resizing_rerasterizes() {
        let mut face = face();
        let small = face.glyph('m').advance;
        face.set_size(32.0);
        assert!((face.glyph('m').advance - 2.0 * small).abs() < 0.01);
        assert!(face.line_height() > face.ascent());
    }
}
