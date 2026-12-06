//! Software rendering: tiny-skia pixmap for blocks/borders/cursor, cosmic-text
//! for shaping and glyph masks. No GPU anywhere.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use notegraph_core::layout::{layout_paragraph, WRAP_COLUMNS};
use notegraph_core::markdown::{parse_paragraph, Span, Style};
use tiny_skia::{Color, Paint, Pixmap, Rect, Transform};

use crate::editor::Editor;

pub const FONT_SIZE: f32 = 16.0;
pub const LINE_HEIGHT: f32 = 22.0;
pub const MARGIN: f32 = 16.0;

type Rgb = (u8, u8, u8);

fn col((r, g, b): Rgb) -> Color {
    Color::from_rgba8(r, g, b, 0xff)
}

const BG: Rgb = (0xfb, 0xfb, 0xfb);
const TEXT: Rgb = (0x1a, 0x1a, 0x1a);
const FADED_BG: Rgb = (0xef, 0xef, 0xef);
const BORDER: Rgb = (0xb8, 0xb8, 0xb8);
const CURSOR: Rgb = (0x11, 0x11, 0x11);
const TITLE_PREFIX: Rgb = (0x8a, 0x8a, 0x8a);
const HEADING: Rgb = (0x0b, 0x3d, 0x91);
const LINK: Rgb = (0x0b, 0x5a, 0xa8);
const MENU_BG: Rgb = (0xff, 0xff, 0xff);
const MENU_BORDER: Rgb = (0x99, 0x99, 0x99);
const MENU_HOVER: Rgb = (0xd8, 0xe6, 0xf5);

/// Where a rendered visual line sits, for mouse hit-testing.
#[derive(Debug, Clone)]
pub struct LineHit {
    pub para: usize,
    pub line: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub chars: usize,
}

pub struct RenderResult {
    pub pixmap: Pixmap,
    pub line_hits: Vec<LineHit>,
}

pub struct Renderer {
    pub font_system: FontSystem,
    pub swash: SwashCache,
}

impl Renderer {
    pub fn new() -> Self {
        Renderer { font_system: FontSystem::new(), swash: SwashCache::new() }
    }

    /// Render one frame. `menu` is an optional open context menu.
    pub fn render(
        &mut self,
        editor: &Editor,
        menu: Option<&MenuView>,
        show_cursor: bool,
        width: u32,
        height: u32,
    ) -> RenderResult {
        let mut pixmap = Pixmap::new(width, height).expect("pixmap size");
        pixmap.fill(col(BG));

        let content_w = (width as f32 - 2.0 * MARGIN).max(50.0);
        let mut line_hits = Vec::new();
        let mut cursor_pos: Option<(f32, f32)> = None;

        let paras = editor.paragraphs();
        let (cursor_para, cursor_line, cursor_col) = editor.visual_position(WRAP_COLUMNS);

        let mut y = MARGIN;
        for (pi, para) in paras.iter().enumerate() {
            let layout = layout_paragraph(para, WRAP_COLUMNS);
            let block_h = layout.lines.len() as f32 * LINE_HEIGHT + 8.0;
            let is_title = pi == 0;
            let active = pi == cursor_para;

            // De-emphasized background for finalized (non-active) paragraphs,
            // and a border once a paragraph wraps.
            if !active {
                fill_rect(&mut pixmap, MARGIN - 6.0, y - 4.0, content_w + 12.0, block_h, col(FADED_BG));
            }
            if layout.wraps() || is_title {
                stroke_rect(&mut pixmap, MARGIN - 6.0, y - 4.0, content_w + 12.0, block_h, col(BORDER));
            }

            for (li, line) in layout.lines.iter().enumerate() {
                let line_y = y + li as f32 * LINE_HEIGHT;
                let mut x = MARGIN;
                if is_title {
                    x = self.draw_text(&mut pixmap, "# ", MARGIN, line_y, FONT_SIZE, &Attrs::new().family(Family::SansSerif), TITLE_PREFIX);
                }
                let spans: Vec<Span> = if is_title {
                    vec![Span { text: line.clone(), style: Style::Heading }]
                } else {
                    parse_paragraph(line)
                };
                for span in spans {
                    let (attrs, size) = span_attrs(&span.style);
                    x = self.draw_text(&mut pixmap, &span.text, x, line_y, size, &attrs, span_color(span.style));
                }
                line_hits.push(LineHit {
                    para: pi,
                    line: li,
                    x: MARGIN,
                    y: line_y,
                    w: x - MARGIN,
                    chars: line.chars().count(),
                });
                if pi == cursor_para && li == cursor_line {
                    let col_px = self.measure(&line.chars().take(cursor_col).collect::<String>());
                    let title_off = if is_title { self.measure("# ") } else { 0.0 };
                    cursor_pos = Some((MARGIN + title_off + col_px, line_y));
                }
            }
            y += block_h + 4.0;
        }

        if show_cursor {
            if let Some((cx, cy)) = cursor_pos {
                fill_rect(&mut pixmap, cx, cy, 2.0, LINE_HEIGHT, col(CURSOR));
            } else {
                fill_rect(&mut pixmap, MARGIN, MARGIN, 2.0, LINE_HEIGHT, col(CURSOR));
            }
        }

        if let Some(m) = menu {
            let mw = 180.0f32;
            let mh = m.items.len() as f32 * 24.0 + 8.0;
            fill_rect(&mut pixmap, m.x, m.y, mw, mh, col(MENU_BG));
            stroke_rect(&mut pixmap, m.x, m.y, mw, mh, col(MENU_BORDER));
            for (i, item) in m.items.iter().enumerate() {
                let iy = m.y + 4.0 + i as f32 * 24.0;
                if m.hover == Some(i) {
                    fill_rect(&mut pixmap, m.x + 2.0, iy, mw - 4.0, 24.0, col(MENU_HOVER));
                }
                self.draw_text(&mut pixmap, item, m.x + 8.0, iy + 3.0, 14.0, &Attrs::new().family(Family::SansSerif), TEXT);
            }
        }

        RenderResult { pixmap, line_hits }
    }

    fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        font_size: f32,
        attrs: &Attrs,
        color: Rgb,
    ) -> f32 {
        if text.is_empty() {
            return x;
        }
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(font_size, LINE_HEIGHT));
        buffer.set_size(&mut self.font_system, Some(pixmap.width() as f32), Some(LINE_HEIGHT + 4.0));
        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let (r, g, b) = color;
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical((x, y), 1.0);
                if let Some(img) = self.swash.get_image(&mut self.font_system, physical.cache_key) {
                    let px = physical.x + img.placement.left;
                    let py = physical.y + img.placement.top;
                    draw_mask(pixmap, px, py, img.placement.width as usize, img.placement.height as usize, &img.data, r, g, b);
                }
            }
        }
        x + buffer.layout_runs().next().map(|r| r.line_w).unwrap_or(0.0)
    }

    fn measure(&mut self, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        buffer.set_size(&mut self.font_system, Some(4096.0), Some(LINE_HEIGHT + 4.0));
        buffer.set_text(&mut self.font_system, text, &Attrs::new().family(Family::SansSerif), Shaping::Advanced);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer.layout_runs().next().map(|r| r.line_w).unwrap_or(0.0)
    }
}

pub struct MenuView {
    pub x: f32,
    pub y: f32,
    pub items: Vec<String>,
    pub hover: Option<usize>,
}

impl MenuView {
    pub fn item_at(&self, mx: f32, my: f32) -> Option<usize> {
        let mw = 180.0f32;
        let mh = self.items.len() as f32 * 24.0 + 8.0;
        if mx < self.x || mx > self.x + mw || my < self.y || my > self.y + mh {
            return None;
        }
        let i = ((my - self.y - 4.0) / 24.0) as usize;
        (i < self.items.len()).then_some(i)
    }
}

fn span_attrs(style: &Style) -> (Attrs<'static>, f32) {
    let mut attrs = Attrs::new().family(Family::SansSerif);
    let mut size = FONT_SIZE;
    if matches!(style, Style::Bold | Style::BoldItalic) {
        attrs = attrs.weight(Weight::BOLD);
    }
    if matches!(style, Style::Italic | Style::BoldItalic) {
        attrs = attrs.style(cosmic_text::Style::Italic);
    }
    if matches!(style, Style::Heading) {
        attrs = attrs.weight(Weight::BOLD);
        size = FONT_SIZE + 2.0;
    }
    if matches!(style, Style::Code) {
        attrs = attrs.family(Family::Monospace);
    }
    (attrs, size)
}

fn span_color(style: Style) -> Rgb {
    match style {
        Style::Heading => HEADING,
        Style::Link => LINK,
        _ => TEXT,
    }
}

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    pixmap.fill_rect(Rect::from_xywh(x, y, w, h).unwrap(), &paint, Transform::default(), None);
}

fn stroke_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    let mut stroke = tiny_skia::Stroke::default();
    stroke.width = 1.0;
    let mut builder = tiny_skia::PathBuilder::new();
    builder.push_rect(Rect::from_xywh(x, y, w, h).unwrap());
    if let Some(path) = builder.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::default(), None);
    }
}

/// Blend an 8-bit glyph mask into the RGBA pixmap with the given color.
fn draw_mask(pixmap: &mut Pixmap, x: i32, y: i32, w: usize, h: usize, data: &[u8], r: u8, g: u8, b: u8) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.data_mut();
    for row in 0..h as i32 {
        for col in 0..w as i32 {
            let a = data[(row as usize) * w + col as usize];
            if a == 0 {
                continue;
            }
            let px = x + col;
            let py = y + row;
            if px < 0 || py < 0 || px >= pw || py >= ph {
                continue;
            }
            let idx = ((py * pw + px) * 4) as usize;
            let inv = 255 - a;
            pixels[idx] = (r as u16 * a as u16 + pixels[idx] as u16 * inv as u16) as u8 / 255;
            pixels[idx + 1] = (g as u16 * a as u16 + pixels[idx + 1] as u16 * inv as u16) as u8 / 255;
            pixels[idx + 2] = (b as u16 * a as u16 + pixels[idx + 2] as u16 * inv as u16) as u8 / 255;
            pixels[idx + 3] = 255;
        }
    }
}
