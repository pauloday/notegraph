//! The settings editor: the settings view text in a full-window editor built on
//! the same [`TextArea`] as the note editors. Comments and setting names
//! are dim and cannot be edited; values are in the text color. Colors show
//! a swatch at the start of their line. A font value is a link that opens a
//! font picker, the link style a link that opens a dialog of options, and a
//! `keys.<action>` value a link that starts capturing a chord: the next key
//! press sets it, Esc cancels, Backspace restores the default. A log
//! note shortcut's line shows its note's title as a link that opens the
//! note, and a link that deletes the shortcut. The header has links to
//! reset everything to the defaults, to close without saving and to
//! close.

use notegraph_core::settings::{Kind, Line, Scope, FONT_LINK_COLUMNS, INFO_FONT, INFO_STYLE};
use notegraph_core::{Color, Cursor, EditCommand, SettingsText, TextStyle, Theme, WRAP_COLUMNS};

use crate::canvas::{Canvas, Rgb};
use crate::editor::{Face, Inset, LineSpec, LineStyle, Span, TextArea, TextLayout};
use crate::link::draw_link;
use crate::overlay::{Confirm, Picker};
use crate::view::{
    border_width, draw_chars, draw_scrollbar, truncate, BarPart, Fonts, Metrics, Rect, Scrollbar,
    DASH, PADDING, SCROLLBAR,
};

/// Space around the style dialog's contents, in logical pixels.
const DIALOG_PAD: f32 = 16.0;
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
    /// The link style value, which opens the style dialog.
    StyleLink,
    /// The line of a true/false setting, which a click switches.
    Toggle(&'static str),
    /// A `keys.<action>` value, which a click starts capturing a new
    /// chord for.
    KeyLink(&'static str),
    /// A log note shortcut's note, on this line of the text: opens it.
    OpenNote(usize),
    /// Deletes the log note shortcut on this line of the text.
    DeleteShortcut(usize),
    Reset,
    /// Switches between the notes file's settings and the user's
    /// defaults.
    SwitchScope,
    /// The scrollbar, when the text does not fit.
    Scrollbar(BarPart),
    /// Close without saving: put back the settings as they were when
    /// opened.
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
    bar: Option<Scrollbar>,
}

#[derive(Debug, Clone)]
pub struct SettingsEditor {
    /// Whose settings are edited: the notes file's or the user's
    /// defaults.
    pub scope: Scope,
    text: SettingsText,
    /// The text as it was when opened, for "Close without saving".
    original: String,
    scroll: f32,
    /// Set after editing or moving the cursor: the next draw scrolls the
    /// cursor into view.
    pub follow_cursor: bool,
    /// The font picker while open, with the setting it sets.
    pub picker: Option<(&'static str, Picker)>,
    /// "Reset to defaults?", while asking.
    pub confirm: Option<Confirm>,
    /// The link style dialog, while open.
    pub style_dialog: Option<StyleDialog>,
    /// The `keys.<action>` whose chord is being captured: the next key
    /// press sets it, Esc cancels, Backspace restores the default.
    pub capturing: Option<&'static str>,
    /// The titles of the notes log note shortcuts run, by note id.
    note_titles: Vec<(String, String)>,
    pub hover: SettingsHit,
    drawn: Drawn,
}

impl SettingsEditor {
    pub fn new(text: &str, scope: Scope) -> Self {
        Self {
            scope,
            text: SettingsText::new(text),
            original: text.to_owned(),
            scroll: 0.0,
            follow_cursor: true,
            picker: None,
            confirm: None,
            style_dialog: None,
            capturing: None,
            note_titles: Vec::new(),
            hover: SettingsHit::Nothing,
            drawn: Drawn::default(),
        }
    }

    pub fn text(&self) -> String {
        self.text.text()
    }

    /// The text as it was when the editor opened.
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
            .flat_map(Line::settings)
            .find(|s| s.name == name)
            .map(|s| s.value.to_owned())
            .unwrap_or_default()
    }

    /// Replaces the text with `text`: every setting at its default.
    pub fn reset(&mut self, text: &str) {
        self.text = SettingsText::new(text);
        self.follow_cursor = true;
    }

    /// The editor with the titles of the notes its log note shortcuts
    /// run, as (note id, title).
    pub fn with_note_titles(mut self, titles: Vec<(String, String)>) -> Self {
        self.note_titles = titles;
        self
    }

    /// The id of the note the log note shortcut on `line` runs.
    pub fn shortcut_note(&self, line: usize) -> Option<String> {
        let lines = self.text.lines();
        let s = lines.get(line)?.settings().first()?;
        (s.kind == Kind::NoteShortcut).then(|| s.value.trim().to_owned())
    }

    /// Takes the log note shortcut on `line` out of the text, keeping
    /// the cursor where it was. Whether there was one.
    pub fn remove_shortcut_line(&mut self, line: usize) -> bool {
        if self.shortcut_note(line).is_none() {
            return false;
        }
        let mut cursor = self.cursor();
        let mut lines: Vec<String> = self.text.buffer().lines().to_vec();
        lines.remove(line);
        if cursor.line > line {
            cursor.line -= 1;
        }
        self.text = SettingsText::new(&lines.join("\n"));
        self.text.move_to(cursor, false);
        true
    }

    /// The title of note `id`, if it is in a canvas loaded.
    fn note_title(&self, id: &str) -> Option<&str> {
        self.note_titles
            .iter()
            .find(|(n, _)| n == id)
            .map(|(_, title)| title.as_str())
    }

    pub fn cursor(&self) -> Cursor {
        self.text.buffer().cursor()
    }

    /// Puts the cursor in the value nearest `pos`, as a click there does.
    pub fn place_cursor(&mut self, pos: Cursor) {
        self.text.move_to(pos, false);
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
        if let Some(bar) = drawn.bar.filter(|b| b.track.contains(x, y)) {
            return SettingsHit::Scrollbar(bar.part_at(y));
        }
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

    /// The scrollbar, as last drawn, if the text did not fit.
    pub fn scrollbar(&self) -> Option<Scrollbar> {
        self.drawn.bar
    }

    /// The scroll position, in pixels.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Scrolls to `scroll`; the next draw keeps it in range.
    pub fn set_scroll(&mut self, scroll: f32) {
        self.scroll = scroll.max(0.0);
    }

    fn area<'l>(&self, layout: &'l TextLayout) -> TextArea<'l> {
        TextArea {
            layout,
            x: self.drawn.x,
            origin: self.drawn.origin,
            clip: self.drawn.clip,
        }
    }

    /// Lays out the file: a line starting with a color setting gets room
    /// for its swatch before it (the column gap holds the others').
    fn layout(&self, columns: usize, m: &Metrics) -> TextLayout {
        let lines = self.text.lines();
        TextLayout::new(self.text.buffer(), columns, m, |line| {
            let first = lines[line].settings().first().copied();
            let inset = match first {
                Some(s) if s.kind == Kind::Color && s.start == 0 => Inset {
                    at: 0,
                    columns: SWATCH_COLUMNS + 1,
                },
                _ => Inset::default(),
            };
            LineSpec {
                inset,
                ..LineSpec::default()
            }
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
        let bar_w = m.px(SCROLLBAR);
        let clip = Rect {
            x: 0.0,
            y: top,
            w: (width - bar_w).max(0.0),
            h: (height - top).max(0.0),
        };
        let columns = ((clip.w - 2.0 * x) / m.advance()).floor().max(0.0) as usize;
        let layout = self.layout(columns.clamp(MIN_COLUMNS, WRAP_COLUMNS), m);
        let view = (clip.h - pad).max(m.line_height());
        if self.follow_cursor {
            self.scroll = layout.follow(self.scroll, self.text.buffer().cursor(), view, m);
            self.follow_cursor = false;
        }
        self.scroll = layout.clamp_scroll(self.scroll, view);
        let range = (layout.height - view).max(0.0);
        let track = Rect {
            x: clip.right(),
            w: bar_w,
            ..clip
        };
        self.drawn.bar = (range > 0.0).then(|| Scrollbar::new(track, self.scroll, range, view, m));
        if let Some(bar) = &self.drawn.bar {
            draw_scrollbar(
                canvas,
                theme,
                bar,
                Some(border_width(m)),
                notegraph_core::settings::BorderTheme::Square,
            );
        }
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
            |line| match &lines[line] {
                Line::Comment => LineStyle::plain(theme.dim.0),
                Line::Settings(settings) => {
                    // Each name in bold, typed values in the text color.
                    let mut spans = Vec::new();
                    for (k, s) in settings.iter().enumerate() {
                        spans.push(Span::new(s.start..s.value_start, theme.dim.0, Face::Bold));
                        if s.kind.is_typed() {
                            let end = settings.get(k + 1).map_or(usize::MAX, |next| next.start);
                            let value = s.value_start..end;
                            spans.push(Span::new(value, theme.text.0, Face::Regular));
                        }
                    }
                    LineStyle { spans }
                }
            },
        );
        clip.clip(canvas);
        let mut value_links = Vec::new();
        let mut note_links = Vec::new();
        let mut whole_lines = Vec::new();
        for line in area.visible() {
            let settings = lines[line.line].settings();
            let single = settings.len() == 1;
            for s in settings {
                let row_top = area.row_top(line, 0, m);
                let value_x = area.column_x(line.locate(s.value_start).1, m);
                match s.kind {
                    Kind::Color => {
                        // In the room before the name: the inset or the gap.
                        let x = if s.start == 0 {
                            area.x
                        } else {
                            area.column_x(line.locate(s.start).1 - SWATCH_COLUMNS - 1, m)
                        };
                        draw_swatch(canvas, m, theme, Color::parse(s.value), (x, row_top))
                    }
                    Kind::Font => value_links.push((
                        SettingsHit::FontLink(s.known_name().unwrap_or_default()),
                        s.value.to_owned(),
                        value_x,
                        row_top,
                    )),
                    Kind::Style => value_links.push((
                        SettingsHit::StyleLink,
                        s.value.to_owned(),
                        value_x,
                        row_top,
                    )),
                    Kind::Bool | Kind::Choice(_) => value_links.push((
                        SettingsHit::Toggle(s.known_name().unwrap_or_default()),
                        s.value.to_owned(),
                        value_x,
                        row_top,
                    )),
                    Kind::NoteShortcut => {
                        note_links.push((line.line, s.value.trim(), value_x, row_top))
                    }
                    Kind::Keybinding => {
                        if let Some(action) = crate::keymap::action_of_key_setting(s.name) {
                            value_links.push((
                                SettingsHit::KeyLink(action),
                                s.value.to_owned(),
                                value_x,
                                row_top,
                            ))
                        }
                    }
                    _ => {}
                }
            }
            // A true/false setting alone on its line is clickable along
            // all of it.
            if single {
                whole_lines.push(settings[0].name);
            }
        }
        for (hit, value, x, row_top) in value_links {
            // While capturing a chord, the line asks for it.
            let capturing = matches!(hit, SettingsHit::KeyLink(a) if self.capturing == Some(a));
            let (label, color) = if capturing {
                ("press a chord (Esc cancels)".to_owned(), theme.important.0)
            } else {
                let label = match (value.trim().is_empty(), hit) {
                    (false, _) => value,
                    (true, SettingsHit::FontLink(name)) => font_default_label(name, system_font),
                    (true, _) => "plain".to_owned(),
                };
                (label, theme.info.0)
            };
            // A font's link fits the room its column keeps for it.
            let label = match hit {
                SettingsHit::FontLink(_) => truncate(&label, FONT_LINK_COLUMNS),
                _ => label,
            };
            let hovered = self.hover == hit;
            let rect = draw_link(
                canvas,
                &mut fonts.info,
                m,
                &label,
                x,
                row_top,
                color,
                hovered,
            );
            // A true/false line is clickable along its whole width.
            let rect = match hit {
                SettingsHit::Toggle(name) if whole_lines.contains(&name) => Rect {
                    x: clip.x,
                    w: clip.w,
                    ..rect
                },
                _ => rect,
            };
            self.drawn.links.push((hit, rect));
        }
        // A log note shortcut: its note's title, which opens it, then a
        // link that deletes the shortcut.
        for (line, note, x, row_top) in note_links {
            let (title, color) = match self.note_title(note) {
                Some(title) => (title.to_owned(), theme.info.0),
                None => ("a note that is not loaded".to_owned(), theme.dim.0),
            };
            let hit = SettingsHit::OpenNote(line);
            let hovered = self.hover == hit;
            let title = truncate(&title, FONT_LINK_COLUMNS * 2);
            let rect = draw_link(
                canvas,
                &mut fonts.info,
                m,
                &title,
                x,
                row_top,
                color,
                hovered,
            );
            self.drawn.links.push((hit, rect));
            let hit = SettingsHit::DeleteShortcut(line);
            let x = rect.right() + 2.0 * m.advance();
            let hovered = self.hover == hit;
            let color = theme.important.0;
            let rect = draw_link(
                canvas,
                &mut fonts.info,
                m,
                "delete",
                x,
                row_top,
                color,
                hovered,
            );
            self.drawn.links.push((hit, rect));
        }
        canvas.reset_clip();
        let editing = self.picker.is_none()
            && self.confirm.is_none()
            && self.style_dialog.is_none()
            && self.capturing.is_none();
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
        if let Some(dialog) = &mut self.style_dialog {
            dialog.draw(canvas, fonts, m, theme, (width, height));
        }
    }

    /// Opens the link style dialog on the current style.
    pub fn open_style_dialog(&mut self) {
        let style = TextStyle::parse(&self.value(INFO_STYLE)).unwrap_or_default();
        self.style_dialog = Some(StyleDialog::new(style));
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
            (SettingsHit::Close, "Close (esc)", theme.info.0),
            (SettingsHit::Discard, "Close without saving", theme.info.0),
            (SettingsHit::Reset, "Reset to defaults", theme.important.0),
            (
                SettingsHit::SwitchScope,
                scope_link(self.scope),
                theme.info.0,
            ),
        ];
        let mut right = width - pad;
        for (hit, label, color) in links {
            let x = right - fonts.info.width(label);
            let hovered = self.hover == hit;
            let rect = draw_link(canvas, &mut fonts.info, m, label, x, pad, color, hovered);
            self.drawn.links.push((hit, rect));
            right = x - gap;
        }
        let title = match self.scope {
            Scope::File => "Settings",
            Scope::Defaults => "Default settings",
        };
        let max = ((right - pad) / m.advance()).max(0.0) as usize;
        let title = truncate(title, max);
        draw_chars(canvas, &mut fonts.regular, m, &title, pad, pad, theme.dim.0);
        let rule_y = (pad + m.line_height() + m.px(6.0)) as i32;
        let (bw, dash) = (border_width(m) as i32, m.px(DASH).max(1.0) as i32);
        canvas.dashed_hline(0, width as i32, rule_y, bw, dash, theme.border.0);
    }
}

/// The header link that switches away from `scope`.
fn scope_link(scope: Scope) -> &'static str {
    match scope {
        Scope::File => "Edit defaults",
        Scope::Defaults => "Edit file settings",
    }
}

/// An option of the link style dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleChoice {
    Bold,
    Italic,
    Underline,
    Done,
}

/// A dialog of the link style options, each a link that turns it on or
/// off, with a sample link drawn in the style as it is applied.
#[derive(Debug, Clone)]
pub struct StyleDialog {
    pub style: TextStyle,
    pub hover: Option<StyleChoice>,
    /// Where the links were last drawn.
    links: Vec<(StyleChoice, Rect)>,
}

impl StyleDialog {
    pub fn new(style: TextStyle) -> Self {
        Self {
            style,
            hover: None,
            links: Vec::new(),
        }
    }

    /// Turns option `choice` on or off.
    pub fn toggle(&mut self, choice: StyleChoice) {
        let option = match choice {
            StyleChoice::Bold => &mut self.style.bold,
            StyleChoice::Italic => &mut self.style.italic,
            StyleChoice::Underline => &mut self.style.underline,
            StyleChoice::Done => return,
        };
        *option = !*option;
    }

    /// The link at (`x`, `y`), as last drawn.
    pub fn choice_at(&self, x: f32, y: f32) -> Option<StyleChoice> {
        self.links
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(choice, _)| *choice)
    }

    fn options(&self) -> [(StyleChoice, &'static str, bool); 3] {
        [
            (StyleChoice::Bold, "bold", self.style.bold),
            (StyleChoice::Italic, "italic", self.style.italic),
            (StyleChoice::Underline, "underline", self.style.underline),
        ]
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
    ) {
        const TITLE: &str = "Link style";
        const SAMPLE: &str = "A sample link";
        let pad = m.px(DIALOG_PAD);
        let row = m.line_height().max(m.info_line_height());
        let w = (TITLE.len().max(SAMPLE.len() + 4) as f32 * m.advance() + 2.0 * pad).min(width);
        // Title, a blank row, three options, the sample, Done.
        let h = 7.0 * row + 2.0 * pad;
        let r = Rect {
            x: ((width - w) / 2.0).round(),
            y: ((height - h) / 2.0).round(),
            w,
            h,
        };
        r.fill(canvas, theme.background.0);
        canvas.stroke_border(
            r.outline(),
            border_width(m) as i32,
            notegraph_core::settings::BorderTheme::Square,
            theme.border.0,
        );
        let (x, mut top) = (r.x + pad, r.y + pad);
        draw_chars(canvas, &mut fonts.regular, m, TITLE, x, top, theme.text.0);
        top += 2.0 * row;
        self.links.clear();
        for (choice, label, on) in self.options() {
            let mark = if on { "[x]" } else { "[ ]" };
            draw_chars(canvas, &mut fonts.regular, m, mark, x, top, theme.dim.0);
            let label_x = x + 4.0 * m.advance();
            let hovered = self.hover == Some(choice);
            let rect = draw_link(
                canvas,
                &mut fonts.info,
                m,
                label,
                label_x,
                top,
                theme.info.0,
                hovered,
            );
            self.links.push((choice, rect));
            top += row;
        }
        // The link font already has the style: changes apply as made.
        draw_link(
            canvas,
            &mut fonts.info,
            m,
            SAMPLE,
            x,
            top,
            theme.dim.0,
            false,
        );
        top += row;
        let done_x = r.right() - pad - fonts.info.width("Done");
        let hovered = self.hover == Some(StyleChoice::Done);
        let rect = draw_link(
            canvas,
            &mut fonts.info,
            m,
            "Done",
            done_x,
            top,
            theme.info.0,
            hovered,
        );
        self.links.push((StyleChoice::Done, rect));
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
    canvas.stroke_rect(x, y, w, h, 1, theme.border.0);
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
    if name == INFO_FONT {
        "Same as text".to_owned()
    } else {
        format!("System default ({system_font})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::FONT_SIZE;
    use notegraph_core::settings::{
        default_settings, default_settings_with_keys, DIM_OTHERS, FONT, INFO_SIZE,
    };

    fn setup() -> (SettingsEditor, Fonts, Metrics) {
        let mut fonts = Fonts::load("", FONT_SIZE).expect("a monospace font");
        let m = Metrics::new(&mut fonts, 1.0);
        let editor = SettingsEditor::new(&default_settings(Scope::File), Scope::File);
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
    fn a_placed_cursor_lands_in_the_nearest_value() {
        let text = default_settings(Scope::File);
        let mut editor = SettingsEditor::new(&text, Scope::File);
        let line = text
            .lines()
            .position(|l| l.starts_with("font_size"))
            .unwrap();
        editor.place_cursor(Cursor { line, col: 0 });
        let at = editor.cursor();
        assert_eq!(at.line, line);
        assert!(at.col >= "font_size: ".len(), "in the value, {at:?}");
    }

    #[test]
    fn a_scrollbar_shows_when_the_settings_do_not_fit() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        assert!(editor.scrollbar().is_none(), "a tall window fits them");
        let (w, h) = (600, 200);
        let mut pixels = vec![0; w * h];
        let theme = Theme::default();
        let mut canvas = Canvas::new(&mut pixels, w, h);
        let size = (w as f32, h as f32);
        editor.draw(&mut canvas, &mut fonts, &m, &theme, size, true, "Mono");
        let bar = editor.scrollbar().expect("a bar");
        assert_eq!(bar.track.right(), w as f32);
        let (x, y) = (
            bar.thumb.x + bar.thumb.w / 2.0,
            bar.thumb.y + bar.thumb.h / 2.0,
        );
        assert_eq!(editor.hit(x, y, &m), SettingsHit::Scrollbar(BarPart::Thumb));
        assert_eq!(pixels[y as usize * w + x as usize], theme.surface.0);
        editor.set_scroll(bar.scroll_for(bar.track.bottom()));
        assert_eq!(editor.scroll(), bar.range);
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
            SettingsHit::SwitchScope,
            SettingsHit::Discard,
            SettingsHit::Close,
            SettingsHit::FontLink(FONT),
            SettingsHit::FontLink(INFO_FONT),
            SettingsHit::StyleLink,
        ] {
            let (x, y) = centre(link(&editor, hit));
            assert_eq!(editor.hit(x, y, &m), hit);
        }
    }

    #[test]
    fn a_true_false_line_is_clickable_across_its_width() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        let hit = SettingsHit::Toggle(DIM_OTHERS);
        let rect = link(&editor, hit);
        assert_eq!(editor.hit(rect.x + 1.0, rect.y + rect.h / 2.0, &m), hit);
        assert_eq!(
            editor.hit(rect.right() - 1.0, rect.y + rect.h / 2.0, &m),
            hit
        );
    }

    #[test]
    fn swatches_sit_at_the_start_of_the_line() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        let text = editor.text();
        let line = text.lines().position(|l| l.starts_with("info:")).unwrap();
        let layout = editor.drawn.layout.clone().unwrap();
        let area = editor.area(&layout);
        let row = &layout.lines[line];
        let value_start = "info: ".len();
        let y = area.row_top(row, 0, &m) + 2.0;
        assert_eq!(row.locate(0).1, SWATCH_COLUMNS + 1, "the name after it");
        // Clicking the value lands in it, past the swatch.
        let value_x = area.column_x(value_start + SWATCH_COLUMNS + 1, &m) + 1.0;
        assert_eq!(
            editor.hit(value_x, y, &m),
            SettingsHit::Text(Cursor {
                line,
                col: value_start
            })
        );
    }

    #[test]
    fn the_style_dialog_toggles_options() {
        let (mut editor, mut fonts, m) = setup();
        editor.open_style_dialog();
        draw(&mut editor, &mut fonts, &m);
        let dialog = editor.style_dialog.as_mut().unwrap();
        assert!(dialog.style.italic);
        let bold = dialog
            .links
            .iter()
            .find(|(c, _)| *c == StyleChoice::Bold)
            .unwrap()
            .1;
        let (x, y) = centre(bold);
        assert_eq!(dialog.choice_at(x, y), Some(StyleChoice::Bold));
        dialog.toggle(StyleChoice::Bold);
        dialog.toggle(StyleChoice::Italic);
        assert_eq!(dialog.style.to_string(), "bold");
    }

    #[test]
    fn clicks_and_drags_select_only_values() {
        let (mut editor, mut fonts, m) = setup();
        draw(&mut editor, &mut fonts, &m);
        let text = editor.text();
        let line = text.lines().position(|l| l.contains("info_size:")).unwrap();
        // In the second column, on the setting's name.
        let col = text.lines().nth(line).unwrap().find("info_size:").unwrap();
        let layout = editor.drawn.layout.clone().unwrap();
        let area = editor.area(&layout);
        let y = area.row_top(&layout.lines[line], 0, &m) + 2.0;
        let x = area.column_x(col, &m) + 2.0;
        let SettingsHit::Text(start) = editor.hit(x, y, &m) else {
            panic!("text expected");
        };
        assert!(editor.move_to(start, false));
        editor.insert("12");
        assert_eq!(editor.value(INFO_SIZE), "12");
        editor.move_to(start, false);
        let below = editor.text_at(area.x, y + 300.0, &m).unwrap();
        editor.move_to(below, true);
        assert_eq!(editor.selected_text(), "12", "the drag stays in the value");
        // Comments cannot be clicked into.
        let SettingsHit::Text(comment) =
            editor.hit(area.x, area.row_top(&layout.lines[0], 0, &m), &m)
        else {
            panic!("text expected");
        };
        assert!(!editor.move_to(comment, false));
    }

    #[test]
    fn keybinding_lines_are_listed_and_captured() {
        let keys = crate::keymap::key_settings();
        let text = default_settings_with_keys(Scope::File, &keys);
        assert!(text.contains("keys.help: F1"), "{text}");
        assert!(text.contains("keys.settings: Ctrl+,"), "{text}");
        let mut editor = SettingsEditor::new(&text, Scope::File);
        assert_eq!(editor.value("keys.help"), "F1");
        // A click on the line arms the capture (app::settings_mode);
        // the pressed chord is then stored as the value.
        editor.capturing = Some("help");
        assert_eq!(editor.capturing, Some("help"));
        editor.set_value("keys.help", "Ctrl+H");
        assert_eq!(editor.value("keys.help"), "Ctrl+H");
        editor.capturing = None;
        assert_eq!(editor.capturing, None);
    }

    #[test]
    fn a_note_shortcut_line_names_its_note_and_can_be_removed() {
        let mut values = notegraph_core::settings::Values::new();
        notegraph_core::settings::set_note_shortcut(&mut values, "F5", "abc", None).unwrap();
        let text = notegraph_core::settings::view_text(Scope::File, &values, &Default::default());
        let mut editor = SettingsEditor::new(&text, Scope::File)
            .with_note_titles(vec![("abc".into(), "Backup".into())]);
        let line = text.lines().position(|l| l.starts_with("run.F5")).unwrap();
        assert_eq!(editor.shortcut_note(line).as_deref(), Some("abc"));
        assert_eq!(editor.shortcut_note(0), None);
        assert_eq!(editor.note_title("abc"), Some("Backup"));
        let cursor = editor.cursor();
        assert!(editor.remove_shortcut_line(line));
        assert!(!editor.text().contains("run.F5"), "{}", editor.text());
        assert_eq!(editor.text().lines().count(), text.lines().count() - 1);
        assert_eq!(editor.cursor(), cursor, "the cursor stays (it is above)");
        assert!(!editor.remove_shortcut_line(0), "not a shortcut");
    }

    #[test]
    fn reset_restores_defaults_and_the_original_is_kept() {
        let (mut editor, ..) = setup();
        editor.set_value(INFO_STYLE, "bold");
        let defaults = default_settings(Scope::File);
        editor.reset(&defaults);
        assert_eq!(editor.text(), defaults);
        assert_eq!(editor.original(), defaults);
    }
}
