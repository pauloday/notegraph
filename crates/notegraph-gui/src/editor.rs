//! Editor state and painting, independent of the windowing library.

use std::time::{Duration, Instant};

use notegraph_core::{column_at_x, Cursor, EditCommand, TextBuffer, Viewport};

use crate::canvas::{rgb, Canvas, Rgb};
use crate::text::FontFace;

/// Font size and spacing in logical pixels; multiplied by the scale factor.
pub const FONT_SIZE: f32 = 16.0;
const PADDING: f32 = 12.0;
const CURSOR_WIDTH: f32 = 2.0;
/// Half-period of the cursor blink (the common desktop default).
pub const BLINK_INTERVAL: Duration = Duration::from_millis(530);

const BACKGROUND: Rgb = rgb(0xff, 0xff, 0xff);
const TEXT_COLOR: Rgb = rgb(0x20, 0x20, 0x20);

/// A text editor: buffer, scroll position and cursor blink state.
pub struct Editor {
    buffer: TextBuffer,
    viewport: Viewport,
    focused: bool,
    cursor_visible: bool,
    next_blink: Instant,
    scale: f32,
}

impl Editor {
    pub fn new(now: Instant) -> Self {
        Self {
            buffer: TextBuffer::new(),
            viewport: Viewport::default(),
            focused: false,
            cursor_visible: false,
            next_blink: now + BLINK_INTERVAL,
            scale: 1.0,
        }
    }

    #[cfg(test)]
    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    #[cfg(test)]
    pub fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    pub fn set_focused(&mut self, focused: bool, now: Instant) {
        self.focused = focused;
        self.show_cursor(now);
    }

    pub fn apply(&mut self, command: EditCommand, now: Instant) {
        self.buffer.apply(command);
        self.show_cursor(now);
    }

    pub fn insert(&mut self, text: &str, now: Instant) {
        self.buffer.insert(text);
        self.show_cursor(now);
    }

    /// Moves the cursor to the character boundary nearest a pointer
    /// position given in physical pixels relative to the editor's origin.
    pub fn click(&mut self, x: f32, y: f32, font: &mut FontFace, now: Instant) {
        let padding = PADDING * self.scale;
        let row = ((y - padding).max(0.0) / font.line_height()) as usize;
        let line = (self.viewport.top + row).min(self.buffer.line_count() - 1);
        let x = f64::from(x - padding);
        let col = column_at_x(&self.buffer.lines()[line], x, |s| f64::from(font.width(s)));
        self.buffer.set_cursor(Cursor { line, col });
        self.show_cursor(now);
    }

    /// Advances the blink if due. Returns whether a redraw is needed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.focused || now < self.next_blink {
            return false;
        }
        self.cursor_visible = !self.cursor_visible;
        self.next_blink = now + BLINK_INTERVAL;
        true
    }

    /// When the next blink is due, or `None` when the cursor is not blinking.
    pub fn next_wakeup(&self) -> Option<Instant> {
        self.focused.then_some(self.next_blink)
    }

    /// Shows the cursor solid and restarts the blink, as after any input.
    fn show_cursor(&mut self, now: Instant) {
        self.cursor_visible = self.focused;
        self.next_blink = now + BLINK_INTERVAL;
    }

    /// Paints the whole editor onto `canvas`.
    pub fn draw(&mut self, canvas: &mut Canvas, height: usize, font: &mut FontFace) {
        let padding = (PADDING * self.scale).round();
        let line_height = font.line_height().round().max(1.0);
        let rows = ((height as f32 - 2.0 * padding) / line_height).max(1.0) as usize;
        self.viewport.scroll_to(self.buffer.cursor().line, rows);

        canvas.clear(BACKGROUND);
        let first = self.viewport.top;
        let ascent = font.ascent().round();
        let lines = self.buffer.lines().iter().skip(first).take(rows + 1);
        for (row, line) in lines.enumerate() {
            let baseline = padding + row as f32 * line_height + ascent;
            draw_line(canvas, font, line, padding, baseline as i32);
        }

        if self.cursor_visible {
            let Cursor { line, col } = self.buffer.cursor();
            let prefix: String = self.buffer.lines()[line].chars().take(col).collect();
            let x = padding + font.width(&prefix).round();
            let y = padding + (line - first) as f32 * line_height;
            let width = (CURSOR_WIDTH * self.scale).round().max(1.0);
            canvas.fill_rect(
                x as i32,
                y as i32,
                width as i32,
                line_height as i32,
                TEXT_COLOR,
            );
        }
    }
}

fn draw_line(canvas: &mut Canvas, font: &mut FontFace, line: &str, left: f32, baseline: i32) {
    let mut pen = left;
    for ch in line.chars() {
        let glyph = font.glyph(ch);
        if let Some(bitmap) = &glyph.bitmap {
            canvas.draw_mask(
                pen.round() as i32 + bitmap.left,
                baseline + bitmap.top,
                bitmap.width,
                bitmap.height,
                &bitmap.coverage,
                TEXT_COLOR,
            );
        }
        pen += glyph.advance;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focused_editor(now: Instant) -> Editor {
        let mut editor = Editor::new(now);
        editor.set_focused(true, now);
        editor
    }

    #[test]
    fn cursor_blinks_only_when_focused() {
        let start = Instant::now();
        let mut editor = Editor::new(start);
        assert!(!editor.tick(start + BLINK_INTERVAL));
        assert_eq!(editor.next_wakeup(), None);

        editor.set_focused(true, start);
        assert!(editor.cursor_visible());
        assert!(!editor.tick(start + BLINK_INTERVAL / 2));
        assert!(editor.tick(start + BLINK_INTERVAL));
        assert!(!editor.cursor_visible());
        assert!(editor.tick(start + BLINK_INTERVAL * 2));
        assert!(editor.cursor_visible());
    }

    #[test]
    fn input_keeps_cursor_solid() {
        let start = Instant::now();
        let mut editor = focused_editor(start);
        editor.tick(start + BLINK_INTERVAL);
        assert!(!editor.cursor_visible());

        let typed = start + BLINK_INTERVAL + Duration::from_millis(100);
        editor.apply(EditCommand::Insert("a".into()), typed);
        assert!(editor.cursor_visible());
        assert_eq!(editor.next_wakeup(), Some(typed + BLINK_INTERVAL));
        assert_eq!(editor.buffer().text(), "a");
    }

    #[test]
    fn losing_focus_hides_cursor() {
        let start = Instant::now();
        let mut editor = focused_editor(start);
        editor.set_focused(false, start);
        assert!(!editor.cursor_visible());
    }

    #[test]
    fn draw_paints_text_and_cursor() {
        let start = Instant::now();
        let mut font = FontFace::monospace(FONT_SIZE).expect("a monospace font must be installed");
        let mut editor = focused_editor(start);
        editor.insert("Hi", start);

        let (w, h) = (120, 60);
        let mut pixels = vec![0; w * h];
        editor.draw(&mut Canvas::new(&mut pixels, w, h), h, &mut font);

        assert!(pixels.contains(&BACKGROUND));
        assert!(
            pixels.contains(&TEXT_COLOR),
            "cursor or glyph cores are drawn"
        );
        // The far right of the canvas is past the text: only background.
        assert!((0..h).all(|y| pixels[y * w + w - 1] == BACKGROUND));
    }

    #[test]
    fn click_places_cursor() {
        let start = Instant::now();
        let mut font = FontFace::monospace(FONT_SIZE).expect("a monospace font must be installed");
        let mut editor = focused_editor(start);
        editor.insert("hello\nworld", start);

        let advance = font.glyph('x').advance;
        let line_height = font.line_height();
        let x = PADDING + 3.0 * advance + 1.0;
        let y = PADDING + 0.5 * line_height;
        editor.click(x, y, &mut font, start);
        assert_eq!(editor.buffer().cursor(), Cursor { line: 0, col: 3 });

        editor.click(1000.0, 1000.0, &mut font, start);
        assert_eq!(editor.buffer().cursor(), Cursor { line: 1, col: 5 });
    }
}
