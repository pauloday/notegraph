//! Text links: clickable words such as "link", "Cancel" or a font name,
//! drawn in their own font, size and style (italic by default) instead of
//! buttons. Links sit on the baseline of the text row they are in.

use notegraph_core::TextStyle;

use crate::canvas::{Canvas, Rgb};
use crate::fonts;
use crate::text::{FontError, FontFace};
use crate::view::{draw_glyph, Metrics, Rect};

/// Gap below the baseline to the underline, and its thickness, in logical
/// pixels.
pub(crate) const UNDERLINE_OFFSET: f32 = 2.0;
pub(crate) const UNDERLINE_WIDTH: f32 = 1.0;
/// Extra room around a link that still counts as clicking it.
const HIT_SLOP: f32 = 3.0;

/// The face links are drawn in.
pub struct LinkFont {
    face: FontFace,
    underline: bool,
}

impl LinkFont {
    /// Loads `family` (the system font if empty) at `px` in `style`. A
    /// family without an italic face gets slanted glyphs instead.
    pub fn load(family: &str, px: f32, style: TextStyle) -> Result<Self, FontError> {
        let files = fonts::locate(family).ok_or_else(|| FontError::NotFound(family.into()))?;
        let (file, real) = files.face(style.bold, style.italic);
        let face = FontFace::load(file, px, files.options)?;
        let face = if style.italic && !real {
            face.slanted()
        } else {
            face
        };
        Ok(Self {
            face,
            underline: style.underline,
        })
    }

    pub fn set_size(&mut self, px: f32) {
        self.face.set_size(px);
    }

    /// The face links are drawn in, for text laid out in it.
    pub fn face_mut(&mut self) -> &mut FontFace {
        &mut self.face
    }

    /// Width of `text` in pixels.
    pub fn width(&mut self, text: &str) -> f32 {
        text.chars().map(|ch| self.face.glyph(ch).advance).sum()
    }

    pub fn ascent(&self) -> f32 {
        self.face.ascent().round()
    }

    pub fn line_height(&self) -> f32 {
        self.face.line_height().round()
    }
}

/// Where a link drawn at `x` in the text row whose top is `row_top` sits,
/// and the area that counts as clicking it.
pub fn link_rect(m: &Metrics, width: f32, x: f32, row_top: f32) -> Rect {
    let baseline = row_top + m.ascent();
    let slop = m.px(HIT_SLOP);
    Rect {
        x: x - slop,
        y: baseline - m.info_ascent() - slop,
        w: width + 2.0 * slop,
        h: m.info_line_height() + 2.0 * slop,
    }
}

/// Draws link `text` at `x` in the text row whose top is `row_top`, and
/// returns its clickable area. Hovered links are underlined.
#[allow(clippy::too_many_arguments)]
pub fn draw_link(
    canvas: &mut Canvas,
    font: &mut LinkFont,
    m: &Metrics,
    text: &str,
    x: f32,
    row_top: f32,
    color: Rgb,
    hovered: bool,
) -> Rect {
    let baseline = (row_top + m.ascent()).round() as i32;
    let mut pen = x;
    for ch in text.chars() {
        let glyph = font.face.glyph(ch);
        if let Some(bitmap) = &glyph.bitmap {
            draw_glyph(canvas, bitmap, pen.round() as i32, baseline, color);
        }
        pen += glyph.advance;
    }
    if font.underline || hovered {
        let y = baseline + m.px(UNDERLINE_OFFSET) as i32;
        let h = m.px(UNDERLINE_WIDTH).max(1.0) as i32;
        canvas.fill_rect(x.round() as i32, y, (pen - x).round() as i32, h, color);
    }
    link_rect(m, pen - x, x, row_top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::FONT_SIZE;

    fn italic() -> TextStyle {
        TextStyle {
            italic: true,
            ..TextStyle::default()
        }
    }

    #[test]
    fn links_measure_and_draw_with_an_underline_when_hovered() {
        let mut font = LinkFont::load("", FONT_SIZE, italic()).expect("a monospace font");
        let width = font.width("link");
        assert!(width > 0.0);
        assert_eq!(font.width(""), 0.0);
        let m = crate::view::test_metrics();
        let (w, h) = (100, 40);
        let draw = |hovered| {
            let mut font = LinkFont::load("", FONT_SIZE, italic()).unwrap();
            let mut pixels = vec![0; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            let rect = draw_link(
                &mut canvas,
                &mut font,
                &m,
                "link",
                10.0,
                5.0,
                0xffffff,
                hovered,
            );
            (pixels, rect)
        };
        let (plain, rect) = draw(false);
        let (hovered, _) = draw(true);
        assert!(plain.contains(&0xffffff), "text drawn");
        let lit = |p: &[u32]| p.iter().filter(|&&c| c == 0xffffff).count();
        assert!(lit(&hovered) > lit(&plain), "underlined");
        assert!(rect.contains(10.0 + width / 2.0, 5.0 + m.ascent() - 2.0));
        assert!(!rect.contains(10.0 + width + 20.0, 10.0));
    }
}
