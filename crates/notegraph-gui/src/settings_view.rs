//! The settings editor: the settings file in a full-window editor built on
//! the same [`TextArea`] as the note editors. Comments and setting names
//! are dim and cannot be edited; values are in the text color. Colors show
//! a swatch between the `=` and the value, and a font value is a link that
//! opens a font picker. The header has links to reset everything to the
//! defaults, to close without saving and to close.

use std::path::{Path, PathBuf};

use notegraph_core::settings::{default_settings, Kind, Line, FONT, LINK_FONT};
use notegraph_core::{Color, Cursor, EditCommand, SettingsText, Theme, WRAP_COLUMNS};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Inset, LineSpec, LineStyle, TextArea, TextLayout};
use crate::link::draw_link;
use crate::overlay::{Confirm, Picker};
use crate::view::{draw_chars, truncate, Fonts, Metrics, Rect, PADDING};

/// Width of a color swatch, in columns; one more blank column follows it.
const SWATCH_COLUMNS: usize = 4;
/// Narrowest wrap width.
const MIN_COLUMNS: usize = 20;

/// What is under a point in the settings editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsHit {
    /// A text position (inside or outside the editable values).
    Text(Cursor),
    /// The value of a font setting, which opens the font picker.
    FontLink(&'static str),
    Reset,
    /// Close without saving: put back the file as it was when opened.
    Discard,
    Close,
    Nothing,
}

/// Where things were last drawn, for hit testing.
#[derive(Debug, Clone, Default)]
struct Drawn {
    layout: Option<TextLayout>,
    x: f32,
    origin: f32,
    clip: Rect,
    links: Vec<(SettingsHit, Rect)>,
}

#[derive(Debug, Clone)]
pub struct SettingsEditor {
    path: PathBuf,
    text: SettingsText,
    /// The file as it was when opened, for "Close without saving".
    original: String,
    scroll: f32,
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// cursor into view.
    pub follow_cursor: bool,
    /// The font picker while open, with the setting it sets.
    pub picker: Option<(&'static str, Picker)>,
    /// "Reset to defaults?", while asking.
    pub confirm: Option<Confirm>,
    pub hover: SettingsHit,
    drawn: Drawn,
}

impl SettingsEditor {
    pub fn new(path: PathBuf, text: &str) -> Self {
        Self {
            path,
            text: SettingsText::new(text),
            original: text.to_owned(),
            scroll: 0.0,
            follow_cursor: true,
            picker: None,
            confirm: None,
            hover: SettingsHit::Nothing,
            drawn: Drawn::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn text(&self) -> String {
        self.text.text()
    }

    /// The file as it was when the editor opened.
    pub fn original(&self) -> &str {
        &self.original
    }

    pub fn apply(&mut self, command: EditCommand) {
        self.text.apply(command);
        self.follow_cursor = true;
    }

    pub fn insert(&mut self, text: &str) {
        self.text.insert(text);
        self.follow_cursor = true;
    }

    /// The selected text, empty if nothing is selected.
    pub fn selected_text(&self) -> String {
        self.text.buffer().selected_text().unwrap_or_default()
    }

    /// Sets the value of setting `name`.
    pub fn set_value(&mut self, name: &str, value: &str) {
        self.text.set_value(name, value);
    }

    /// The current value of setting `name`.
    pub fn value(&self, name: &str) -> String {
        self.text
            .lines()
            .iter()
            .find_map(|line| match line {
                Line::Setting(s) if s.name == name => Some(s.value.to_owned()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Replaces every setting with its default.
    pub fn reset(&mut self) {
        self.text = SettingsText::new(&default_settings());
        self.follow_cursor = true;
    }

    /// A click (`select` false), Shift+click or drag (`select` true) at
    /// text position `pos`. Only values are placed in or selected.
    pub fn move_to(&mut self, pos: Cursor, select: bool) -> bool {
        self.text.move_to(pos, select)
    }

    /// A double-click at `pos`: selects the word there, inside a value.
    pub fn select_word(&mut self, pos: Cursor) -> bool {
        self.text.select_word(pos)
    }

    /// What is under (`x`, `y`), as last drawn.
    pub fn hit(&self, x: f32, y: f32, m: &Metrics) -> SettingsHit {
        let drawn = &self.drawn;
        if let Some((hit, _)) = drawn.links.iter().find(|(_, r)| r.contains(x, y)) {
            return *hit;
        }
        match &drawn.layout {
            Some(layout) if drawn.clip.contains(x, y) => {
                SettingsHit::Text(self.area(layout).cursor_at(x, y, m))
            }
            _ => SettingsHit::Nothing,
        }
    }

    /// The text position nearest (`x`, `y`), for drags that leave the text.
    pub fn text_at(&self, x: f32, y: f32, m: &Metrics) -> Option<Cursor> {
        let layout = self.drawn.layout.as_ref()?;
        Some(self.area(layout).cursor_at(x, y, m))
    }

    /// Scrolls the text by `dy` pixels.
    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).max(0.0);
    }

    fn area<'l>(&self, layout: &'l TextLayout) -> TextArea<'l> {
        TextArea {
            layout,
            x: self.drawn.x,
            origin: self.drawn.origin,
            clip: self.drawn.clip,
        }
    }

    /// Lays out the file: color settings get room for a swatch after `=`.
    fn layout(&self, columns: usize, m: &Metrics) -> TextLayout {
        let lines = self.text.lines();
        TextLayout::new(self.text.buffer(), columns, m, |line| {
            let inset = match lines[line] {
                Line::Setting(s) if s.kind == Kind::Color => Inset {
                    at: s.value_start,
                    columns: SWATCH_COLUMNS + 1,
                },
                _ => Inset::default(),
            };
            LineSpec { inset, gap: 0.0 }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
        cursor_visible: bool,
        system_font: &str,
    ) {
        canvas.clear(theme.background.0);
        self.drawn.links.clear();
        self.draw_header(canvas, fonts, m, theme, width);

        let pad = m.px(PADDING);
        let top = pad + m.line_height() + m.px(12.0);
        let x = pad + m.px(8.0);
        let clip = Rect {
            x: 0.0,
            y: top,
            w: width,
            h: (height - top).max(0.0),
        };
        let columns = ((width - 2.0 * x) / m.advance()).floor().max(0.0) as usize;
        let layout = self.layout(columns.clamp(MIN_COLUMNS, WRAP_COLUMNS), m);
        let view = (clip.h - pad).max(m.line_height());
        if self.follow_cursor {
            self.scroll = layout.follow(self.scroll, self.text.buffer().cursor(), view, m);
            self.follow_cursor = false;
        }
        self.scroll = layout.clamp_scroll(self.scroll, view);
        self.drawn.x = x;
        self.drawn.origin = top - self.scroll;
        self.drawn.clip = clip;

        let lines = self.text.lines();
        let area = self.area(&layout);
        area.draw_text(
            canvas,
            fonts,
            m,
            self.text.buffer(),
            theme.selection.0,
            |line| match lines[line] {
                Line::Comment => LineStyle::plain(theme.dim.0),
                Line::Setting(s) => {
                    let mut spans = vec![(0..s.value_start, theme.dim.0)];
                    if s.kind.is_typed() {
                        spans.push((s.value_start..usize::MAX, theme.text.0));
                    }
                    LineStyle { bold: false, spans }
                }
            },
        );
        clip.clip(canvas);
        let mut font_links = Vec::new();
        for line in area.visible() {
            let Line::Setting(s) = lines[line.line] else {
                continue;
            };
            let row_top = area.row_top(line, 0, m);
            let value_x = area.column_x(s.value_start, m);
            match s.kind {
                Kind::Color => {
                    draw_swatch(canvas, m, theme, Color::parse(s.value), (value_x, row_top))
                }
                Kind::Font => font_links.push((s.name, s.value.to_owned(), value_x, row_top)),
                _ => {}
            }
        }
        for (name, value, x, row_top) in font_links {
            let label = match (value.is_empty(), name) {
                (false, _) => value,
                (true, FONT) => format!("System default ({system_font})"),
                (true, _) => "Same as text".to_owned(),
            };
            let hit = SettingsHit::FontLink(name);
            let hovered = self.hover == hit;
            let rect = draw_link(
                canvas,
                &mut fonts.link,
                m,
                &label,
                x,
                row_top,
                theme.accent.0,
                hovered,
            );
            self.drawn.links.push((hit, rect));
        }
        canvas.reset_clip();
        let editing = self.picker.is_none() && self.confirm.is_none();
        if cursor_visible && editing {
            area.draw_cursor(canvas, m, self.text.buffer(), theme.text.0);
        }
        self.drawn.layout = Some(layout);

        if let Some((_, picker)) = &self.picker {
            picker.draw(canvas, fonts, m, theme, width, height, cursor_visible);
        }
        if let Some(confirm) = &mut self.confirm {
            confirm.draw(canvas, fonts, m, theme, (width, height));
        }
    }

    /// "Settings · path" on the left; Reset to defaults, Close without
    /// saving and Close links on the right; a rule below.
    fn draw_header(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        width: f32,
    ) {
        let pad = m.px(PADDING);
        let gap = 2.0 * m.advance();
        let links = [
            (SettingsHit::Close, "Close", theme.accent.0),
            (SettingsHit::Discard, "Close without saving", theme.accent.0),
            (SettingsHit::Reset, "Reset to defaults", theme.important.0),
        ];
        let mut right = width - pad;
        for (hit, label, color) in links {
            let x = right - fonts.link.width(label);
            let hovered = self.hover == hit;
            let rect = draw_link(canvas, &mut fonts.link, m, label, x, pad, color, hovered);
            self.drawn.links.push((hit, rect));
            right = x - gap;
        }
        let title = format!("Settings · {}", self.path.display());
        let max = ((right - pad) / m.advance()).max(0.0) as usize;
        let title = truncate(&title, max);
        draw_chars(canvas, &mut fonts.regular, m, &title, pad, pad, theme.dim.0);
        let rule_y = (pad + m.line_height() + m.px(6.0)) as i32;
        canvas.fill_rect(0, rule_y, width as i32, 1, theme.line.0);
    }
}

/// A bordered box filled with `color`, or crossed out if the value is
/// not a valid color.
fn draw_swatch(
    canvas: &mut Canvas,
    m: &Metrics,
    theme: &Theme,
    color: Option<Color>,
    (x, top): (f32, f32),
) {
    let inset = m.px(2.0);
    let (x, y) = (x as i32, (top + inset) as i32);
    let w = (SWATCH_COLUMNS as f32 * m.advance()) as i32;
    let h = (m.line_height() - 2.0 * inset).max(1.0) as i32;
    match color {
        Some(color) => canvas.fill_rect(x, y, w, h, color.0),
        None => {
            canvas.fill_rect(x, y, w, h, theme.background.0);
            draw_line(canvas, x, y + h - 1, x + w - 1, y, theme.dim.0);
        }
    }
    canvas.stroke_rect(x, y, w, h, theme.line.0);
}

/// A one-pixel line between two points (Bresenham).
fn draw_line(canvas: &mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    loop {
        canvas.fill_rect(x, y, 1, 1, color);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// The setting a font picker for `name` sets, and its "default" entry.
pub fn font_default_label(name: &str, system_font: &str) -> String {
    if name == LINK_FONT {
        "Same as text".to_owned()
    } else {
        format!("System default ({system_font})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::FONT_SIZE;
    use notegraph_core::settings::LINK_STYLE;

    fn setup() -> (SettingsEditor, Fonts, Metrics) {
        let mut fonts = Fonts::load("", FONT_SIZE).expect("a monospace font");
        let m = Metrics::new(&mut fonts, 1.0);
        let editor = SettingsEditor::new(PathBuf::from("s"), &default_settings());
        (editor, fonts, m)
    }

    fn draw(editor: &mut SettingsEditor, fonts: &mut Fonts, m: &Metrics) -> Vec<u32> {
        let (w, h) = (900, 1400);
        let mut pixels = vec![0; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        let theme = Theme::default();
        editor.draw(
            &mut canvas,
            fonts,
            m,
            &theme,
            (w as f32, h as f32),
            true,
            "Mono",
        );
        pixels
    }

    fn link(editor: &SettingsEditor, hit: SettingsHit) -> Rect {
        editor
            .drawn
            .links
            .iter()
            .find(|(h, _)| *h == hit)
            .unwrap()
            .1
    }

    fn centre(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn header_and_font_values_are_links() {
        let (mut editor, mut fonts, m) = setup();
        let pixels = draw(&mut editor, &mut fonts, &m);
        assert!(
            pixels.contains(&Theme::default().important.0),
            "swatch, reset"
        );
        for hit in [
            SettingsHit::Reset,
            SettingsHit::Discard,
            SettingsHit::Close,
            SettingsHit::FontLink(FONT),
            SettingsHit::FontLink(LINK_FONT),
        ] {
            let (x, y) = centre(link(&editor, hit));
            assert_eq!(editor.hit(x, y, &m), hit);
        }
    }

    #[test]
    fn swatches_sit_between_the_equals_sign_and_the_value() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        let text = editor.text();
        let line = text.lines().position(|l| l.starts_with("$accent")).unwrap();
        let layout = editor.drawn.layout.clone().unwrap();
        let area = editor.area(&layout);
        let row = &layout.lines[line];
        let value_start = "$accent = ".len();
        let y = area.row_top(row, 0, &m) + 2.0;
        // Clicking just after "= " lands before the value, which is drawn
        // past the swatch.
        let swatch_x = area.column_x(value_start, &m) + 1.0;
        assert_eq!(
            editor.hit(swatch_x, y, &m),
            SettingsHit::Text(Cursor {
                line,
                col: value_start
            })
        );
        assert_eq!(row.locate(value_start).1, value_start + SWATCH_COLUMNS + 1);
    }

    #[test]
    fn clicks_and_drags_select_only_values() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        let text = editor.text();
        let line = text
            .lines()
            .position(|l| l.starts_with("$link_style"))
            .unwrap();
        let layout = editor.drawn.layout.clone().unwrap();
        let area = editor.area(&layout);
        let y = area.row_top(&layout.lines[line], 0, &m) + 2.0;
        let SettingsHit::Text(start) = editor.hit(area.x, y, &m) else {
            panic!("text expected");
        };
        assert!(editor.move_to(start, false));
        let below = editor.text_at(area.x, y + 300.0, &m).unwrap();
        editor.move_to(below, true);
        assert_eq!(editor.selected_text(), "italic");
        editor.insert("bold");
        assert_eq!(editor.value(LINK_STYLE), "bold");
        // Comments cannot be clicked into.
        let SettingsHit::Text(comment) =
            editor.hit(area.x, area.row_top(&layout.lines[0], 0, &m), &m)
        else {
            panic!("text expected");
        };
        assert!(!editor.move_to(comment, false));
    }

    #[test]
    fn reset_restores_defaults_and_the_original_is_kept() {
        let (mut editor, ..) = setup();
        editor.set_value(LINK_STYLE, "bold");
        editor.reset();
        assert_eq!(editor.text(), default_settings());
        assert_eq!(editor.original(), default_settings());
    }
}
