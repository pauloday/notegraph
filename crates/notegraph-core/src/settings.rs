//! User settings, saved in the notes file as the top-level `settings`
//! object, and shown in the app as a fixed text: comments and
//! `name: value` lines.
//!
//! A file need not hold any settings: each one it lacks takes its
//! default, from the user's own defaults (kept outside any notes file, in
//! the same form) or else the built-in one. The text shown is always
//! [`view_text`], with the values (or the defaults) filled in. While
//! editing, [`SettingsText`] lets only the values change, and [`store`]
//! writes them back.

use std::ops::Range;

use serde_json::{Map, Value};

use crate::buffer::{Cursor, EditCommand, Motion, TextBuffer};

/// Font sizes outside this range are ignored, keeping the last valid size.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=96.0;

pub const FONT_SIZE: &str = "font_size";
pub const FONT: &str = "font";
pub const INFO_FONT: &str = "info_font";
pub const INFO_SIZE: &str = "info_size";
pub const INFO_STYLE: &str = "info_style";
pub const DIM_OTHERS: &str = "dim_others";
pub const BORDER_WIDTH: &str = "border_width";
pub const GPU_RENDERING: &str = "gpu_rendering";

/// Border widths outside this range are ignored.
pub const BORDER_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 1.0..=8.0;

const HEADER: &str = "\
notegraph settings, saved in the notes file. Changes apply as you type;
settings the file leaves out use your defaults.
";

const DEFAULTS_HEADER: &str = "\
notegraph default settings, for every notes file that does not set its
own. Changes apply as you type.
";

/// Which settings the view shows: a notes file's, or the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    File,
    Defaults,
}

/// The `settings` object of a notes file: setting names to values.
pub type Values = Map<String, Value>;

/// A color packed as `0x00RRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// Parses `#rrggbb` or `#rgb` (the `#` is optional).
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim();
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        match hex.len() {
            6 => u32::from_str_radix(hex, 16).ok().map(Self),
            3 => {
                let doubled: String = hex.chars().flat_map(|c| [c, c]).collect();
                u32::from_str_radix(&doubled, 16).ok().map(Self)
            }
            _ => None,
        }
    }

    pub fn hex(self) -> String {
        format!("#{:06x}", self.0)
    }
}

/// Every color the app draws with. Each has a role rather than a single
/// use, so a theme only needs a handful of values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: Color,
    /// Panels, gutters, section headers and scrollbar thumbs.
    pub surface: Color,
    /// Text and the cursor.
    pub text: Color,
    /// Secondary text: context paragraphs, comments, setting names,
    /// placeholders.
    pub dim: Color,
    /// Borders, rules and dotted lines: wherever the surface meets the
    /// background, and the frames of boxes.
    pub border: Color,
    /// Information drawn for the user: links, the `+link` buttons and the
    /// line beside a linked paragraph.
    pub info: Color,
    /// Selected text and hovered items, such as a scrollbar thumb.
    pub selection: Color,
    /// Destructive actions, such as deleting a note.
    pub important: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Color::rgb(0xff, 0xff, 0xff),
            surface: Color::rgb(0xf3, 0xf3, 0xf1),
            text: Color::rgb(0x20, 0x20, 0x20),
            dim: Color::rgb(0x70, 0x70, 0x70),
            border: Color::rgb(0xd9, 0xd6, 0xcc),
            info: Color::rgb(0x3d, 0x6f, 0xc4),
            selection: Color::rgb(0xd5, 0xe2, 0xf7),
            important: Color::rgb(0xc0, 0x39, 0x2b),
        }
    }
}

/// A color setting: its name in the file and the theme field it sets.
pub struct ColorKey {
    pub name: &'static str,
    pub field: fn(&mut Theme) -> &mut Color,
}

macro_rules! color_keys {
    ($($name:ident),* $(,)?) => {
        &[$(ColorKey { name: stringify!($name), field: |t| &mut t.$name }),*]
    };
}

/// The color settings, in file order.
pub const COLORS: &[ColorKey] =
    color_keys![background, surface, text, dim, border, info, selection, important,];

const COLORS_COMMENT: &str = "\
Colors, as #rrggbb. surface: panels, gutters and scrollbars. dim:
secondary text and comments. border: borders and rules. info: links
and link marks. Hovered and selected items use selection; destructive
actions use important.
";

/// What a known setting holds, which decides how the editor shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    /// A number, or empty for a default.
    OptionalNumber,
    /// A font family, picked from a list rather than typed.
    Font,
    /// Text styles: any of bold, italic and underline, chosen in a dialog.
    Style,
    /// `true` or `false`, switched by clicking the line.
    Bool,
    Color,
}

impl Kind {
    /// Whether the value is typed. Fonts are picked from a list, styles
    /// in a dialog and booleans switched by a click instead.
    pub fn is_typed(self) -> bool {
        !matches!(self, Kind::Font | Kind::Style | Kind::Bool)
    }
}

/// Every setting name, its kind, and the comment above it in a new file.
fn known_keys() -> impl Iterator<Item = (&'static str, Kind, &'static str)> {
    let fixed = [
        (
            FONT_SIZE,
            Kind::Number,
            "Text size in pixels (before display scaling), 6 to 96.\n",
        ),
        (
            FONT,
            Kind::Font,
            "Font family; click the name to pick another. Empty uses the\n\
             system's monospace font.\n",
        ),
        (
            INFO_FONT,
            Kind::Font,
            "Info text (links and hints): its font (empty: the text font), size\n\
             in pixels (empty: the text size) and style; click the font or\n\
             style to change it.\n",
        ),
        (INFO_SIZE, Kind::OptionalNumber, ""),
        (INFO_STYLE, Kind::Style, ""),
        (
            DIM_OTHERS,
            Kind::Bool,
            "Dim the main note's paragraphs except the one being edited; click\n\
             the line to switch it.\n",
        ),
        (
            BORDER_WIDTH,
            Kind::Number,
            "Thickness of borders and of the lines beside linked paragraphs, in\n\
             pixels, 1 to 8.\n",
        ),
        (
            GPU_RENDERING,
            Kind::Bool,
            "Draw with the GPU (OpenGL) instead of the CPU. Uses more memory.\n\
             Switching it restarts the app; click the line to switch it.\n",
        ),
    ];
    let colors = COLORS.iter().enumerate().map(|(i, key)| {
        let comment = if i == 0 { COLORS_COMMENT } else { "" };
        (key.name, Kind::Color, comment)
    });
    fixed.into_iter().chain(colors)
}

pub fn kind_of(name: &str) -> Option<Kind> {
    known_keys()
        .find(|(n, ..)| *n == name)
        .map(|(_, kind, _)| kind)
}

fn default_value(name: &str) -> String {
    let defaults = Settings::default();
    match name {
        FONT_SIZE => format!("{}", defaults.font_size),
        FONT => defaults.font,
        INFO_FONT => defaults.info_font,
        INFO_SIZE => defaults
            .info_size
            .map(|s| s.to_string())
            .unwrap_or_default(),
        INFO_STYLE => defaults.info_style.to_string(),
        DIM_OTHERS => defaults.dim_others.to_string(),
        BORDER_WIDTH => format!("{}", defaults.border_width),
        GPU_RENDERING => defaults.gpu_rendering.to_string(),
        _ => {
            let mut theme = defaults.theme;
            COLORS
                .iter()
                .find(|key| key.name == name)
                .map(|key| (key.field)(&mut theme).hex())
                .unwrap_or_default()
        }
    }
}

/// The settings text for `scope`: every setting with its value from
/// `values`, or where it has none from `defaults` (the user's defaults;
/// for the defaults themselves, empty), or else the built-in default.
pub fn view_text(scope: Scope, values: &Values, defaults: &Values) -> String {
    let mut text = match scope {
        Scope::File => HEADER,
        Scope::Defaults => DEFAULTS_HEADER,
    }
    .to_owned();
    let mut first = true;
    for (name, _, comment) in known_keys() {
        // A blank line before each commented group of settings.
        if !comment.is_empty() || first {
            text.push('\n');
        }
        first = false;
        text.push_str(comment);
        let value = values
            .get(name)
            .and_then(value_text)
            .unwrap_or_else(|| fallback(name, defaults));
        text.push_str(&setting_line(name, &value));
    }
    text
}

/// What `name` is when it is not set: the user's default from
/// `defaults`, or the built-in one.
fn fallback(name: &str, defaults: &Values) -> String {
    defaults
        .get(name)
        .and_then(value_text)
        .unwrap_or_else(|| default_value(name))
}

/// Settings values read from JSON (the user's defaults file); none when
/// the text is not a JSON object.
pub fn values_from_json(json: &str) -> Values {
    serde_json::from_str(json).unwrap_or_default()
}

/// Settings values as pretty JSON, ending in a newline.
pub fn values_to_json(values: &Values) -> String {
    let mut json = serde_json::to_string_pretty(values).unwrap_or_else(|_| "{}".into());
    json.push('\n');
    json
}

/// The settings text for `scope` with every setting at its built-in
/// default.
pub fn default_settings(scope: Scope) -> String {
    view_text(scope, &Values::new(), &Values::new())
}

fn setting_line(name: &str, value: &str) -> String {
    format!("{name}: {value}\n")
}

/// A stored value as text; `None` for values no setting can hold.
fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(on) => Some(on.to_string()),
        _ => None,
    }
}

/// How the text of a `kind` setting is stored: numbers and booleans as
/// JSON numbers and booleans when they parse, everything else as text.
fn json_value(kind: Kind, text: &str) -> Value {
    let number = || {
        text.parse::<i64>().map(Value::from).ok().or_else(|| {
            text.parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
        })
    };
    let typed = match kind {
        Kind::Number | Kind::OptionalNumber => number(),
        Kind::Bool => text.parse::<bool>().ok().map(Value::Bool),
        _ => None,
    };
    typed.unwrap_or_else(|| Value::String(text.to_owned()))
}

/// Writes the settings of `text` (the settings view) into `values`: a
/// setting at its default (from `defaults`, else built in) is left out,
/// so only what differs is kept. Entries that are not settings are kept.
pub fn store(text: &str, values: &mut Values, defaults: &Values) {
    for line in classify(text.lines()) {
        let Line::Setting(s) = line else { continue };
        if s.value == fallback(s.name, defaults) {
            values.remove(s.name);
        } else {
            values.insert(s.name.to_owned(), json_value(s.kind, s.value));
        }
    }
}

/// A setting line, split into its parts. Positions are `char` columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingLine<'a> {
    pub name: &'static str,
    pub kind: Kind,
    /// Where the value starts: everything before it is the protected
    /// `name: ` part.
    pub value_start: usize,
    pub value: &'a str,
}

/// How a line of the settings file reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line<'a> {
    /// Anything that is not a setting: text, blank lines, unknown names
    /// and repeats of a setting given above.
    Comment,
    Setting(SettingLine<'a>),
}

/// Parses `line` as `name: value` for a known name.
fn setting(line: &str) -> Option<SettingLine<'_>> {
    let (name, rest) = line.split_once(':')?;
    let (name, kind) = known_keys()
        .find(|(n, ..)| *n == name)
        .map(|(n, kind, _)| (n, kind))?;
    let after = rest.trim_start();
    let value_byte = line.len() - after.len();
    Some(SettingLine {
        name,
        kind,
        value_start: line[..value_byte].chars().count(),
        value: after.trim_end(),
    })
}

/// Classifies every line of a settings file. Only the first line for each
/// setting is a [`Line::Setting`].
pub fn classify<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<Line<'a>> {
    let mut seen: Vec<&str> = Vec::new();
    lines
        .into_iter()
        .map(|line| match setting(line) {
            Some(s) if !seen.contains(&s.name) => {
                seen.push(s.name);
                Line::Setting(s)
            }
            _ => Line::Comment,
        })
        .collect()
}

/// How link text is drawn, on top of the link font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl TextStyle {
    /// Parses words such as `bold italic` (also separated by `,` or `+`);
    /// `plain` alone is no style. `None` for anything else, including
    /// half-typed words.
    pub fn parse(text: &str) -> Option<Self> {
        let mut style = Self::default();
        let words = text
            .split(|c: char| c.is_whitespace() || c == ',' || c == '+')
            .filter(|w| !w.is_empty());
        let mut any = false;
        for word in words {
            any = true;
            match word.to_ascii_lowercase().as_str() {
                "bold" => style.bold = true,
                "italic" => style.italic = true,
                "underline" => style.underline = true,
                "plain" => {}
                _ => return None,
            }
        }
        any.then_some(style)
    }
}

impl std::fmt::Display for TextStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let words: Vec<&str> = [
            (self.bold, "bold"),
            (self.italic, "italic"),
            (self.underline, "underline"),
        ]
        .into_iter()
        .filter_map(|(on, word)| on.then_some(word))
        .collect();
        if words.is_empty() {
            f.write_str("plain")
        } else {
            f.write_str(&words.join(" "))
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub font_size: f32,
    /// Font family; empty for the system's monospace font.
    pub font: String,
    /// Font family for links; empty for the text font.
    pub info_font: String,
    /// Link text size; `None` for the text size.
    pub info_size: Option<f32>,
    pub info_style: TextStyle,
    /// Dim the main note's paragraphs other than the cursor's.
    pub dim_others: bool,
    /// Thickness of borders and info lines, in pixels before scaling.
    pub border_width: f32,
    /// Draw with the GPU instead of the CPU. The frontend reads this once
    /// at start; a change takes a restart.
    pub gpu_rendering: bool,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            font: String::new(),
            info_font: String::new(),
            info_size: None,
            info_style: TextStyle {
                italic: true,
                ..TextStyle::default()
            },
            dim_others: true,
            border_width: 2.0,
            gpu_rendering: false,
            theme: Theme::default(),
        }
    }
}

impl Settings {
    /// The settings a notes file's `settings` object asks for, over the
    /// user's `defaults`.
    pub fn from_values(values: &Values, defaults: &Values) -> Settings {
        Settings::parse(
            &view_text(Scope::File, values, defaults),
            &Settings::default(),
        )
    }

    /// Reads settings from `text`, starting from `base`: settings that are
    /// missing or invalid keep `base`'s value, so a half typed value never
    /// resets anything.
    pub fn parse(text: &str, base: &Settings) -> Settings {
        let mut settings = base.clone();
        for line in classify(text.lines()) {
            let Line::Setting(s) = line else { continue };
            let value = s.value.trim_matches('"');
            match s.name {
                FONT_SIZE => {
                    if let Some(size) = font_size(value) {
                        settings.font_size = size;
                    }
                }
                FONT => settings.font = value.to_owned(),
                INFO_FONT => settings.info_font = value.to_owned(),
                INFO_SIZE if value.is_empty() => settings.info_size = None,
                INFO_SIZE => {
                    if let Some(size) = font_size(value) {
                        settings.info_size = Some(size);
                    }
                }
                INFO_STYLE => {
                    if let Some(style) = TextStyle::parse(value) {
                        settings.info_style = style;
                    }
                }
                DIM_OTHERS => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.dim_others = on;
                    }
                }
                GPU_RENDERING => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.gpu_rendering = on;
                    }
                }
                BORDER_WIDTH => {
                    let width = value.parse::<f32>().ok();
                    if let Some(width) = width.filter(|w| BORDER_WIDTH_RANGE.contains(w)) {
                        settings.border_width = width;
                    }
                }
                name => {
                    let key = COLORS.iter().find(|key| key.name == name);
                    if let (Some(key), Some(color)) = (key, Color::parse(value)) {
                        *(key.field)(&mut settings.theme) = color;
                    }
                }
            }
        }
        settings
    }
}

fn font_size(value: &str) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|size| FONT_SIZE_RANGE.contains(size))
}

/// The settings file being edited: a text buffer in which only the values
/// of typed settings (its *fields*) can change. The cursor and selection
/// always stay inside one field.
#[derive(Debug, Clone, Default)]
pub struct SettingsText {
    buffer: TextBuffer,
}

impl SettingsText {
    pub fn new(text: &str) -> Self {
        let mut this = Self {
            buffer: TextBuffer::from_text(text),
        };
        if let Some((line, field)) = this.fields().first().cloned() {
            this.buffer.set_cursor(Cursor {
                line,
                col: field.end,
            });
        }
        this
    }

    pub fn text(&self) -> String {
        self.buffer.text()
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    pub fn lines(&self) -> Vec<Line<'_>> {
        classify(self.buffer.lines().iter().map(String::as_str))
    }

    /// The editable value of every typed setting, as (line, columns).
    pub fn fields(&self) -> Vec<(usize, Range<usize>)> {
        self.lines()
            .iter()
            .enumerate()
            .filter_map(|(i, line)| match line {
                Line::Setting(s) if s.kind.is_typed() => {
                    Some((i, s.value_start..self.buffer.line_len(i)))
                }
                _ => None,
            })
            .collect()
    }

    /// The editable columns of `line`, if it has any.
    pub fn field(&self, line: usize) -> Option<Range<usize>> {
        self.fields()
            .into_iter()
            .find_map(|(l, range)| (l == line).then_some(range))
    }

    /// Where the cursor's field is among [`Self::fields`].
    fn field_index(&self) -> Option<usize> {
        let line = self.buffer.cursor().line;
        self.fields().iter().position(|(l, _)| *l == line)
    }

    /// Moves to the end of the field `delta` fields away, if there is one.
    fn jump(&mut self, delta: isize) {
        let fields = self.fields();
        let Some(index) = self.field_index() else {
            return;
        };
        let target = index.checked_add_signed(delta).and_then(|i| fields.get(i));
        if let Some((line, range)) = target {
            self.buffer.set_cursor(Cursor {
                line: *line,
                col: range.end,
            });
        }
    }

    pub fn apply(&mut self, command: EditCommand) {
        let Cursor { line, col } = self.buffer.cursor();
        let Some(field) = self.field(line) else {
            return;
        };
        let selected = self.buffer.selection().is_some();
        let edge = |at_end: bool| Cursor {
            line,
            col: if at_end { field.end } else { field.start },
        };
        match command {
            EditCommand::Insert(text) => self.insert(&text),
            EditCommand::Newline => self.jump(1),
            EditCommand::Backspace if !selected && col <= field.start => {}
            EditCommand::Delete if !selected && col >= field.end => {}
            EditCommand::Backspace | EditCommand::Delete => self.buffer.apply(command),
            EditCommand::Move(Motion::Up) => self.jump(-1),
            EditCommand::Move(Motion::Down) => self.jump(1),
            EditCommand::Move(Motion::Start) => self.jump(isize::MIN / 2),
            EditCommand::Move(Motion::End) => self.jump(isize::MAX / 2),
            EditCommand::Move(Motion::Left) if !selected && col <= field.start => self.jump(-1),
            EditCommand::Move(Motion::Right) if !selected && col >= field.end => self.jump(1),
            EditCommand::Move(Motion::LineStart) => self.buffer.set_cursor(edge(false)),
            EditCommand::Move(Motion::LineEnd) => self.buffer.set_cursor(edge(true)),
            EditCommand::Select(Motion::Up | Motion::Start | Motion::LineStart) => {
                self.buffer.move_to(edge(false), true)
            }
            EditCommand::Select(Motion::Down | Motion::End | Motion::LineEnd) => {
                self.buffer.move_to(edge(true), true)
            }
            EditCommand::SelectAll => {
                self.buffer.set_cursor(edge(false));
                self.buffer.move_to(edge(true), true);
            }
            command => {
                self.buffer.apply(command);
                self.clamp(&field, line);
            }
        }
    }

    /// Inserts the first line of `text` into the cursor's field.
    pub fn insert(&mut self, text: &str) {
        if self.field(self.buffer.cursor().line).is_some() {
            self.buffer.insert(text.lines().next().unwrap_or(""));
        }
    }

    /// Moves the cursor to `pos` (a click), or extends the selection to it
    /// (a drag), kept inside a field. Returns false for a position outside
    /// every field when not extending a selection.
    pub fn move_to(&mut self, pos: Cursor, select: bool) -> bool {
        let anchor_line = self.buffer.cursor().line;
        let line = if select { anchor_line } else { pos.line };
        let Some(field) = self.field(line) else {
            return false;
        };
        let col = if select && pos.line != line {
            // Dragging above or below the field reaches its start or end.
            if pos.line < line {
                field.start
            } else {
                field.end
            }
        } else {
            pos.col.clamp(field.start, field.end)
        };
        self.buffer.move_to(Cursor { line, col }, select);
        true
    }

    /// Selects the word at `pos` (a double-click), within its field.
    pub fn select_word(&mut self, pos: Cursor) -> bool {
        let Some(field) = self.field(pos.line) else {
            return false;
        };
        self.buffer.select_word(pos);
        self.clamp(&field, pos.line);
        true
    }

    /// Keeps the cursor and selection inside `field` of `line`.
    fn clamp(&mut self, field: &Range<usize>, line: usize) {
        let inside = |c: Cursor| {
            let col = match c.line.cmp(&line) {
                std::cmp::Ordering::Less => field.start,
                std::cmp::Ordering::Greater => field.end,
                std::cmp::Ordering::Equal => c.col.clamp(field.start, field.end),
            };
            Cursor { line, col }
        };
        let cursor = inside(self.buffer.cursor());
        match self.buffer.selection() {
            Some((start, end)) => {
                let anchor = if self.buffer.cursor() == start {
                    end
                } else {
                    start
                };
                self.buffer.set_cursor(inside(anchor));
                self.buffer.move_to(cursor, true);
            }
            None => self.buffer.set_cursor(cursor),
        }
    }

    /// Replaces the value of setting `name`. Returns whether the setting
    /// was found.
    pub fn set_value(&mut self, name: &str, value: &str) -> bool {
        let found = self
            .lines()
            .iter()
            .enumerate()
            .find_map(|(i, line)| match line {
                Line::Setting(s) if s.name == name => Some((i, s.value_start)),
                _ => None,
            });
        let Some((line, value_start)) = found else {
            return false;
        };
        let cursor = self.buffer.cursor();
        let mut lines = self.buffer.lines().to_vec();
        let kept: String = lines[line].chars().take(value_start).collect();
        lines[line] = kept + value;
        self.buffer = TextBuffer::from_lines(lines);
        self.buffer.set_cursor(cursor);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Settings {
        Settings::parse(text, &Settings::default())
    }

    #[test]
    fn default_file_parses_to_defaults_and_lists_every_setting() {
        let base = Settings {
            font_size: 30.0,
            font: "Hack".into(),
            info_size: Some(9.0),
            theme: Theme {
                text: Color(0x123456),
                ..Theme::default()
            },
            ..Settings::default()
        };
        let text = default_settings(Scope::File);
        assert_eq!(Settings::parse(&text, &base), Settings::default());
        for (name, ..) in known_keys() {
            assert!(text.contains(&format!("\n{name}: ")), "{name} missing");
        }
        assert!(text.contains("info_style: italic\n"));
    }

    #[test]
    fn reads_font_size_and_fonts() {
        assert_eq!(parse("font_size: 20").font_size, 20.0);
        assert_eq!(parse("font_size: 13.5").font_size, 13.5);
        assert_eq!(parse("font: JetBrains Mono  ").font, "JetBrains Mono");
        assert_eq!(parse("font: ").font, "");
        assert_eq!(parse("info_font: Hack").info_font, "Hack");
    }

    #[test]
    fn only_name_colon_lines_for_known_names_are_settings() {
        assert_eq!(parse("font_size = 20").font_size, 16.0);
        assert_eq!(parse(" font_size: 20").font_size, 16.0);
        let lines = classify(["text", "font_size: 2", "unknown: 1", "", "font_size: 3"]);
        assert_eq!(lines[0], Line::Comment);
        assert!(matches!(lines[1], Line::Setting(s) if s.value == "2" && s.value_start == 11));
        assert_eq!(lines[2], Line::Comment);
        assert_eq!(lines[3], Line::Comment);
        assert_eq!(lines[4], Line::Comment, "repeats are comments");
    }

    #[test]
    fn invalid_or_partial_values_keep_the_previous_value() {
        let base = Settings {
            font_size: 18.0,
            ..Settings::default()
        };
        for text in [
            "font_size: ",
            "font_size: 2",
            "font_size: 1e9",
            "font_size: big",
            "font_size",
            "",
        ] {
            assert_eq!(Settings::parse(text, &base).font_size, 18.0, "{text:?}");
        }
    }

    #[test]
    fn only_the_first_line_for_a_setting_counts() {
        assert_eq!(parse("font_size: 20\nfont_size: 30").font_size, 20.0);
    }

    #[test]
    fn reads_colors() {
        let theme = parse("background: #000000\ntext: #abc\ninfo: 00ff00").theme;
        assert_eq!(theme.background, Color(0));
        assert_eq!(theme.text, Color(0xaabbcc));
        assert_eq!(theme.info, Color(0x00ff00));
        assert_eq!(parse("text: #12345").theme.text, Theme::default().text);
        assert_eq!(parse("text: #zzzzzz").theme.text, Theme::default().text);
    }

    #[test]
    fn color_round_trips_through_hex() {
        assert_eq!(Color::parse(&Color(0x0a0b0c).hex()), Some(Color(0x0a0b0c)));
    }

    #[test]
    fn reads_link_size_and_style() {
        assert_eq!(parse("info_size: 12").info_size, Some(12.0));
        assert_eq!(parse("info_size: ").info_size, None);
        let base = Settings {
            info_size: Some(20.0),
            ..Settings::default()
        };
        assert_eq!(Settings::parse("info_size: 1", &base).info_size, Some(20.0));
        let style = parse("info_style: Bold, underline").info_style;
        assert_eq!(
            style,
            TextStyle {
                bold: true,
                italic: false,
                underline: true
            }
        );
        assert_eq!(parse("info_style: plain").info_style, TextStyle::default());
        let default = Settings::default().info_style;
        assert_eq!(parse("info_style: bol").info_style, default);
        assert_eq!(parse("info_style: ").info_style, default);
        assert_eq!(TextStyle::parse(&style.to_string()), Some(style));
    }

    #[test]
    fn comments_in_the_view_are_never_settings() {
        let text = default_settings(Scope::File);
        let settings = classify(text.lines())
            .iter()
            .filter(|l| matches!(l, Line::Setting(_)))
            .count();
        assert_eq!(settings, known_keys().count());
        assert!(!text.contains('$'));
        // A comment line that read as a setting would hide the real one.
        for line in text.lines().filter(|l| setting(l).is_none()) {
            let first = line.split(':').next().unwrap_or_default();
            assert!(kind_of(first).is_none(), "comment line {line:?}");
        }
    }

    #[test]
    fn the_view_shows_stored_values_and_defaults_for_the_rest() {
        let values: Values = serde_json::from_value(serde_json::json!({
            "font_size": 20,
            "dim_others": false,
            "info": "#123456",
            "info_size": 12.5,
            "unknown": [1],
        }))
        .unwrap();
        let text = view_text(Scope::File, &values, &Values::new());
        assert!(text.contains("\nfont_size: 20\n"));
        assert!(text.contains("\ndim_others: false\n"));
        assert!(text.contains("\ninfo_size: 12.5\n"));
        assert!(text.contains("\nfont: \n"), "a default");
        let settings = Settings::from_values(&values, &Values::new());
        assert_eq!(settings.font_size, 20.0);
        assert!(!settings.dim_others);
        assert_eq!(settings.theme.info, Color(0x123456));
        assert_eq!(
            Settings::from_values(&Values::new(), &Values::new()),
            Settings::default()
        );
    }

    #[test]
    fn store_keeps_only_what_differs_from_the_defaults() {
        let mut values: Values = serde_json::from_value(serde_json::json!({
            "font_size": 20,
            "other": "kept",
        }))
        .unwrap();
        let text = default_settings(Scope::File)
            .replace("font_size: 16", "font_size: 13.5")
            .replace("dim_others: true", "dim_others: false")
            .replace("\nfont: \n", "\nfont: Hack\n")
            .replace("info_size: \n", "info_size: 1x\n");
        store(&text, &mut values, &Values::new());
        let expected = serde_json::json!({
            "font_size": 13.5,
            "dim_others": false,
            "font": "Hack",
            "info_size": "1x",
            "other": "kept",
        });
        assert_eq!(serde_json::Value::Object(values.clone()), expected);
        store(&default_settings(Scope::File), &mut values, &Values::new());
        assert_eq!(
            serde_json::Value::Object(values),
            serde_json::json!({"other": "kept"})
        );
    }

    #[test]
    fn files_fall_back_to_the_users_defaults_then_the_built_in_ones() {
        let defaults: Values =
            serde_json::from_value(serde_json::json!({"font_size": 20, "border_width": 3}))
                .unwrap();
        let file: Values = serde_json::from_value(serde_json::json!({"font_size": 12})).unwrap();
        let settings = Settings::from_values(&file, &defaults);
        assert_eq!(settings.font_size, 12.0, "the file's own");
        assert_eq!(settings.border_width, 3.0, "the user's default");
        assert!(settings.dim_others, "built in");

        // A file value equal to the user's default is not kept.
        let text =
            view_text(Scope::File, &file, &defaults).replace("font_size: 12", "font_size: 20");
        let mut stored = file.clone();
        store(&text, &mut stored, &defaults);
        assert!(stored.is_empty(), "{stored:?}");

        // The defaults view shows the defaults over the built-in values.
        let text = view_text(Scope::Defaults, &defaults, &Values::new());
        assert!(text.starts_with("notegraph default settings"));
        assert!(text.contains("\nborder_width: 3\n"));
    }

    #[test]
    fn border_width_is_one_to_eight_pixels() {
        let base = Settings::default();
        let width = |v: &str| Settings::parse(&format!("border_width: {v}"), &base).border_width;
        assert_eq!(width("4"), 4.0);
        assert_eq!(width("0"), 2.0, "too thin: kept");
        assert_eq!(width("9"), 2.0, "too thick: kept");
    }

    #[test]
    fn booleans_are_true_or_false() {
        assert!(
            parse(&default_settings(Scope::File)).dim_others,
            "on by default"
        );
        let off = default_settings(Scope::File).replace("dim_others: true", "dim_others: false");
        assert!(!parse(&off).dim_others);
        let junk = default_settings(Scope::File).replace("dim_others: true", "dim_others: yes");
        assert!(parse(&junk).dim_others, "anything else is ignored");
        assert!(!Kind::Bool.is_typed());
    }

    #[test]
    fn gpu_rendering_is_off_by_default_and_saved_with_the_file() {
        let text = default_settings(Scope::File);
        assert!(text.contains("\ngpu_rendering: false\n"));
        assert!(!parse(&text).gpu_rendering);
        let on = text.replace("gpu_rendering: false", "gpu_rendering: true");
        assert!(parse(&on).gpu_rendering);
        let mut values = Values::new();
        store(&on, &mut values, &Values::new());
        assert_eq!(values.get(GPU_RENDERING), Some(&Value::Bool(true)));
        assert!(Settings::from_values(&values, &Values::new()).gpu_rendering);
        assert_eq!(kind_of(GPU_RENDERING), Some(Kind::Bool));
    }

    fn at(text: &mut SettingsText, line: usize, col: usize) -> bool {
        text.move_to(Cursor { line, col }, false)
    }

    fn cursor(text: &SettingsText) -> Cursor {
        text.buffer().cursor()
    }

    const SAMPLE: &str = "comment\nfont_size: 16\nfont: Hack\ntext: #abc";

    #[test]
    fn only_typed_values_are_fields() {
        let text = SettingsText::new(SAMPLE);
        assert_eq!(text.fields(), [(1, 11..13), (3, 6..10)]);
        assert_eq!(
            cursor(&text),
            Cursor { line: 1, col: 13 },
            "starts in a field"
        );
    }

    #[test]
    fn clicks_land_in_fields_only() {
        let mut text = SettingsText::new(SAMPLE);
        assert!(at(&mut text, 3, 0));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
        assert!(!at(&mut text, 0, 2), "comment");
        assert!(!at(&mut text, 2, 9), "fonts are picked, not typed");
        assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
    }

    #[test]
    fn keys_move_between_fields() {
        let mut text = SettingsText::new(SAMPLE);
        text.apply(EditCommand::Move(Motion::LineStart));
        assert_eq!(cursor(&text).col, 11);
        text.apply(EditCommand::Move(Motion::Left));
        assert_eq!(
            cursor(&text),
            Cursor { line: 1, col: 11 },
            "no field before"
        );
        text.apply(EditCommand::Move(Motion::Down));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 10 });
        text.apply(EditCommand::Move(Motion::LineStart));
        text.apply(EditCommand::Move(Motion::Left));
        assert_eq!(cursor(&text), Cursor { line: 1, col: 13 });
        text.apply(EditCommand::Newline);
        assert_eq!(cursor(&text).line, 3, "Enter goes to the next field");
    }

    #[test]
    fn edits_stay_inside_the_field() {
        let mut text = SettingsText::new(SAMPLE);
        for _ in 0..5 {
            text.apply(EditCommand::Backspace);
        }
        assert_eq!(text.text(), SAMPLE.replace(": 16", ": "));
        text.apply(EditCommand::Delete);
        text.insert("2\n4");
        assert_eq!(text.text(), SAMPLE.replace(": 16", ": 2"));
        text.apply(EditCommand::SelectAll);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("2"));
        text.insert("30");
        assert_eq!(parse(&text.text()).font_size, 30.0);
    }

    #[test]
    fn selections_stay_inside_one_field() {
        let mut text = SettingsText::new(SAMPLE);
        at(&mut text, 3, 7);
        text.move_to(Cursor { line: 0, col: 0 }, true);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("#"));
        text.move_to(Cursor { line: 9, col: 0 }, true);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("abc"));
        text.apply(EditCommand::Select(Motion::WordLeft));
        text.apply(EditCommand::Select(Motion::WordLeft));
        text.apply(EditCommand::Select(Motion::WordLeft));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 6 });
        text.apply(EditCommand::Backspace);
        assert_eq!(
            text.text(),
            SAMPLE.replace(": #abc", ": abc"),
            "the anchor stays"
        );
        assert!(text.select_word(Cursor { line: 1, col: 2 }));
        assert_eq!(text.buffer().selection(), None, "names are not selected");
        assert!(text.select_word(Cursor { line: 1, col: 12 }));
        assert_eq!(text.buffer().selected_text().as_deref(), Some("16"));
    }

    #[test]
    fn set_value_replaces_only_the_value() {
        let mut text = SettingsText::new("c\nfont:   old\nfont_size: 3");
        assert!(text.set_value(FONT, "Hack"));
        assert_eq!(text.text(), "c\nfont:   Hack\nfont_size: 3");
        assert!(!text.set_value("missing", "x"));
    }
}
