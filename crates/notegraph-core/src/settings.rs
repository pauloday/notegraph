//! User settings, stored as a small text file that the user edits directly
//! in the app.
//!
//! A line that starts with `$` and a known name is a setting:
//! `$name = value`, the value running to the end of the line. Every other
//! line is a comment. Only the first line for each name counts. While
//! editing, [`SettingsText`] lets only the values change.

use std::ops::Range;

use crate::buffer::{Cursor, EditCommand, Motion, TextBuffer};

/// Font sizes outside this range are ignored, keeping the last valid size.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=96.0;

pub const FONT_SIZE: &str = "font_size";
pub const FONT: &str = "font";
pub const LINK_FONT: &str = "link_font";
pub const LINK_SIZE: &str = "link_size";
pub const LINK_STYLE: &str = "link_style";
pub const DIM_OTHERS: &str = "dim_others";

const HEADER: &str = "\
notegraph settings. Changes apply as you type and save automatically.
Lines starting with $ are settings; only their values can be edited.
";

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
    /// Panels, gutters and the backlink headers.
    pub surface: Color,
    /// Text and the cursor.
    pub text: Color,
    /// Secondary text: context paragraphs, comments, setting names,
    /// placeholders, separators.
    pub dim: Color,
    /// Borders, scrollbars and the frame of link labels.
    pub control: Color,
    /// Links and the expanded backlink section.
    pub accent: Color,
    /// Hovered items.
    pub highlight: Color,
    /// Selected text.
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
            control: Color::rgb(0xc6, 0xc1, 0xd6),
            accent: Color::rgb(0x3d, 0x6f, 0xc4),
            highlight: Color::rgb(0xe6, 0xee, 0xf9),
            selection: Color::rgb(0xc4, 0xd7, 0xf5),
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
    color_keys![background, surface, text, dim, control, accent, highlight, selection, important,];

const COLORS_COMMENT: &str = "\
Colors, as #rrggbb. surface: panels and gutters. dim: secondary text and
comments. control: borders and scrollbars. accent: links. highlight:
hovered items. important: destructive actions.
";

/// The colors comment from before `line` became `control`.
const OLD_COLORS_COMMENT: &str = "\
Colors, as #rrggbb. surface: panels and gutters. dim: secondary text and
comments. line: borders. accent: links. highlight: hovered items.
important: destructive actions.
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
            LINK_FONT,
            Kind::Font,
            "Links: their font (empty: the text font), size in pixels (empty:\n\
             the text size) and style; click the font or style to change it.\n",
        ),
        (LINK_SIZE, Kind::OptionalNumber, ""),
        (LINK_STYLE, Kind::Style, ""),
        (
            DIM_OTHERS,
            Kind::Bool,
            "Dim the main note's paragraphs except the one being edited; click\n\
             the line to switch it.\n",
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
        LINK_FONT => defaults.link_font,
        LINK_SIZE => defaults
            .link_size
            .map(|s| s.to_string())
            .unwrap_or_default(),
        LINK_STYLE => defaults.link_style.to_string(),
        DIM_OTHERS => defaults.dim_others.to_string(),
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

/// The text of a new settings file: every setting at its default.
pub fn default_settings() -> String {
    let mut text = HEADER.to_owned();
    let mut previous = None;
    for (name, kind, comment) in known_keys() {
        // A blank line before each commented group of settings.
        if !comment.is_empty() || previous.is_none() {
            text.push('\n');
        }
        text.push_str(comment);
        text.push_str(&setting_line(name, &default_value(name)));
        previous = Some(kind);
    }
    text
}

fn setting_line(name: &str, value: &str) -> String {
    format!("${name} = {value}\n")
}

/// `text` with any settings it lacks appended at their defaults, so the
/// editor always shows every setting. A file from an earlier version
/// (without `$` settings) is rewritten as a new file keeping its values;
/// settings that no longer exist are dropped.
pub fn complete(text: &str) -> String {
    if is_old_format(text) {
        return upgrade(text);
    }
    let out = drop_retired(&rename_line(text));
    let present: Vec<&str> = classify(out.lines())
        .iter()
        .filter_map(|l| match l {
            Line::Setting(s) => Some(s.name),
            Line::Comment => None,
        })
        .collect();
    let mut out = out.clone();
    let mut previous: Option<Kind> = None;
    for (name, kind, comment) in known_keys().filter(|(n, ..)| !present.contains(n)) {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let comment = if kind == Kind::Color && previous == Some(Kind::Color) {
            ""
        } else if kind == Kind::Color {
            COLORS_COMMENT
        } else {
            comment
        };
        if !comment.is_empty() || previous.is_none() {
            out.push('\n');
        }
        out.push_str(comment);
        out.push_str(&setting_line(name, &default_value(name)));
        previous = Some(kind);
    }
    out
}

/// A new settings file carrying over the values of an old-style file,
/// whose settings were `name = value` lines without the `$`.
/// Whether `text` predates `$` settings (`name = value` lines).
fn is_old_format(text: &str) -> bool {
    !text.lines().any(|l| l.starts_with('$'))
}

fn upgrade(old: &str) -> String {
    let mut text = TextBuffer::from_text(&default_settings());
    let mut editor = SettingsText {
        buffer: std::mem::take(&mut text),
    };
    for line in old.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if known_keys().any(|(n, ..)| n == name) {
            editor.set_value(name, value.trim());
        }
    }
    editor.text()
}

/// Settings from earlier versions that no longer exist.
const RETIRED: &[&str] = &["faint"];

/// The default of `line`, which became `control`.
const OLD_LINE_DEFAULT: &str = "#d6d6d2";

/// `text` with `$line` renamed to `$control` and its comment updated. A
/// value left at the old default takes the new default.
fn rename_line(text: &str) -> String {
    let text = text.replace(OLD_COLORS_COMMENT, COLORS_COMMENT);
    let renamed: Vec<String> = text
        .split('\n')
        .map(|line| match setting_named(line, "line") {
            Some(value) if value.eq_ignore_ascii_case(OLD_LINE_DEFAULT) => {
                setting_line("control", &default_value("control"))
                    .trim_end()
                    .to_owned()
            }
            Some(value) => setting_line("control", value).trim_end().to_owned(),
            None => line.to_owned(),
        })
        .collect();
    renamed.join("\n")
}

/// The value of `line` if it sets `name`.
fn setting_named<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix('$')?.strip_prefix(name)?;
    let rest = rest.trim_start().strip_prefix('=')?;
    Some(rest.trim())
}

/// `text` without the lines of retired settings.
fn drop_retired(text: &str) -> String {
    let retired = |line: &str| {
        line.strip_prefix('$')
            .map(|rest| rest.split(|c: char| c.is_whitespace() || c == '=').next())
            .is_some_and(|name| name.is_some_and(|n| RETIRED.contains(&n)))
    };
    let kept: Vec<&str> = text.split('\n').filter(|l| !retired(l)).collect();
    kept.join("\n")
}

/// A setting line, split into its parts. Positions are `char` columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingLine<'a> {
    pub name: &'static str,
    pub kind: Kind,
    /// Where the value starts: everything before it is the protected
    /// `$name = ` part.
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

/// Parses `line` as `$name = value` (the `=` is optional) for a known
/// name.
fn setting(line: &str) -> Option<SettingLine<'_>> {
    let rest = line.strip_prefix('$')?;
    let name_len = rest
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(rest.len());
    let (name, kind) = known_keys()
        .find(|(n, ..)| *n == &rest[..name_len])
        .map(|(n, kind, _)| (n, kind))?;
    let after = rest[name_len..].trim_start();
    let after = after.strip_prefix('=').unwrap_or(after).trim_start();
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
    pub link_font: String,
    /// Link text size; `None` for the text size.
    pub link_size: Option<f32>,
    pub link_style: TextStyle,
    /// Dim the main note's paragraphs other than the cursor's.
    pub dim_others: bool,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            font: String::new(),
            link_font: String::new(),
            link_size: None,
            link_style: TextStyle {
                italic: true,
                ..TextStyle::default()
            },
            dim_others: true,
            theme: Theme::default(),
        }
    }
}

impl Settings {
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
                LINK_FONT => settings.link_font = value.to_owned(),
                LINK_SIZE if value.is_empty() => settings.link_size = None,
                LINK_SIZE => {
                    if let Some(size) = font_size(value) {
                        settings.link_size = Some(size);
                    }
                }
                LINK_STYLE => {
                    if let Some(style) = TextStyle::parse(value) {
                        settings.link_style = style;
                    }
                }
                DIM_OTHERS => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.dim_others = on;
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
            link_size: Some(9.0),
            theme: Theme {
                text: Color(0x123456),
                ..Theme::default()
            },
            ..Settings::default()
        };
        let text = default_settings();
        assert_eq!(Settings::parse(&text, &base), Settings::default());
        for (name, ..) in known_keys() {
            assert!(text.contains(&format!("\n${name} = ")), "{name} missing");
        }
        assert!(text.contains("$link_style = italic\n"));
    }

    #[test]
    fn reads_font_size_and_fonts() {
        assert_eq!(parse("$font_size = 20").font_size, 20.0);
        assert_eq!(parse("$font_size=13.5").font_size, 13.5);
        assert_eq!(parse("$font_size 22").font_size, 22.0);
        assert_eq!(parse("$font = JetBrains Mono  ").font, "JetBrains Mono");
        assert_eq!(parse("$font = ").font, "");
        assert_eq!(parse("$link_font = Hack").link_font, "Hack");
    }

    #[test]
    fn lines_without_a_dollar_are_comments() {
        assert_eq!(parse("font_size = 20").font_size, 16.0);
        assert_eq!(parse(" $font_size = 20").font_size, 16.0);
        let lines = classify([
            "text",
            "$font_size = 2",
            "$unknown = 1",
            "",
            "$font_size = 3",
        ]);
        assert_eq!(lines[0], Line::Comment);
        assert!(matches!(lines[1], Line::Setting(s) if s.value == "2" && s.value_start == 13));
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
            "$font_size = ",
            "$font_size = 2",
            "$font_size = 1e9",
            "$font_size = big",
            "$font_size",
            "",
        ] {
            assert_eq!(Settings::parse(text, &base).font_size, 18.0, "{text:?}");
        }
    }

    #[test]
    fn only_the_first_line_for_a_setting_counts() {
        assert_eq!(parse("$font_size = 20\n$font_size = 30").font_size, 20.0);
    }

    #[test]
    fn reads_colors() {
        let theme = parse("$background = #000000\n$text = #abc\n$accent = 00ff00").theme;
        assert_eq!(theme.background, Color(0));
        assert_eq!(theme.text, Color(0xaabbcc));
        assert_eq!(theme.accent, Color(0x00ff00));
        assert_eq!(parse("$text = #12345").theme.text, Theme::default().text);
        assert_eq!(parse("$text = #zzzzzz").theme.text, Theme::default().text);
    }

    #[test]
    fn color_round_trips_through_hex() {
        assert_eq!(Color::parse(&Color(0x0a0b0c).hex()), Some(Color(0x0a0b0c)));
    }

    #[test]
    fn reads_link_size_and_style() {
        assert_eq!(parse("$link_size = 12").link_size, Some(12.0));
        assert_eq!(parse("$link_size = ").link_size, None);
        let base = Settings {
            link_size: Some(20.0),
            ..Settings::default()
        };
        assert_eq!(
            Settings::parse("$link_size = 1", &base).link_size,
            Some(20.0)
        );
        let style = parse("$link_style = Bold, underline").link_style;
        assert_eq!(
            style,
            TextStyle {
                bold: true,
                italic: false,
                underline: true
            }
        );
        assert_eq!(
            parse("$link_style = plain").link_style,
            TextStyle::default()
        );
        let default = Settings::default().link_style;
        assert_eq!(parse("$link_style = bol").link_style, default);
        assert_eq!(parse("$link_style = ").link_style, default);
        assert_eq!(TextStyle::parse(&style.to_string()), Some(style));
    }

    #[test]
    fn booleans_are_true_or_false() {
        assert!(parse(&default_settings()).dim_others, "on by default");
        let off = default_settings().replace("$dim_others = true", "$dim_others = false");
        assert!(!parse(&off).dim_others);
        let junk = default_settings().replace("$dim_others = true", "$dim_others = yes");
        assert!(parse(&junk).dim_others, "anything else is ignored");
        assert!(!Kind::Bool.is_typed());
    }

    #[test]
    fn complete_appends_missing_settings_only() {
        let text = complete("mine\n$font_size = 20");
        assert!(text.starts_with("mine\n$font_size = 20\n"));
        assert_eq!(text.matches("$font_size").count(), 1);
        assert!(text.contains("\n$font = \n"));
        assert!(text.contains("\n$background = #ffffff\n"));
        assert!(text.contains(&format!("{COLORS_COMMENT}$background")));
        assert_eq!(complete(&text), text, "nothing more to add");
        assert_eq!(parse(&text).font_size, 20.0);
    }

    #[test]
    fn complete_renames_line_to_control() {
        let old = default_settings()
            .replace(COLORS_COMMENT, OLD_COLORS_COMMENT)
            .replace("$control = #c6c1d6", "$line = #d6d6d2");
        assert_eq!(complete(&old), default_settings());
        let custom = old.replace("$line = #d6d6d2", "$line = #123456");
        let text = complete(&custom);
        assert!(text.contains("\n$control = #123456\n"));
        assert!(!text.contains("$line"));
        assert_eq!(text.matches("Colors, as").count(), 1);
    }

    #[test]
    fn complete_drops_retired_settings() {
        let text = complete(&default_settings().replace("$dim", "$faint = #123456\n$dim"));
        assert!(!text.contains("faint"));
        assert_eq!(text, default_settings());
    }

    #[test]
    fn old_files_are_upgraded_keeping_their_values() {
        let old =
            "# my settings\nfont_size = 20\nfont = Hack\ntext = #a03030\nlink_marker = #123456\n";
        let text = complete(old);
        let settings = parse(&text);
        assert_eq!(settings.font_size, 20.0);
        assert_eq!(settings.font, "Hack");
        assert_eq!(settings.theme.text, Color(0xa03030));
        assert!(!text.contains("link_marker"));
        assert!(text.starts_with(HEADER));
        assert_eq!(complete(&text), text);
    }

    fn at(text: &mut SettingsText, line: usize, col: usize) -> bool {
        text.move_to(Cursor { line, col }, false)
    }

    fn cursor(text: &SettingsText) -> Cursor {
        text.buffer().cursor()
    }

    const SAMPLE: &str = "comment\n$font_size = 16\n$font = Hack\n$text = #abc";

    #[test]
    fn only_typed_values_are_fields() {
        let text = SettingsText::new(SAMPLE);
        assert_eq!(text.fields(), [(1, 13..15), (3, 8..12)]);
        assert_eq!(
            cursor(&text),
            Cursor { line: 1, col: 15 },
            "starts in a field"
        );
    }

    #[test]
    fn clicks_land_in_fields_only() {
        let mut text = SettingsText::new(SAMPLE);
        assert!(at(&mut text, 3, 0));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 8 });
        assert!(!at(&mut text, 0, 2), "comment");
        assert!(!at(&mut text, 2, 9), "fonts are picked, not typed");
        assert_eq!(cursor(&text), Cursor { line: 3, col: 8 });
    }

    #[test]
    fn keys_move_between_fields() {
        let mut text = SettingsText::new(SAMPLE);
        text.apply(EditCommand::Move(Motion::LineStart));
        assert_eq!(cursor(&text).col, 13);
        text.apply(EditCommand::Move(Motion::Left));
        assert_eq!(
            cursor(&text),
            Cursor { line: 1, col: 13 },
            "no field before"
        );
        text.apply(EditCommand::Move(Motion::Down));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 12 });
        text.apply(EditCommand::Move(Motion::LineStart));
        text.apply(EditCommand::Move(Motion::Left));
        assert_eq!(cursor(&text), Cursor { line: 1, col: 15 });
        text.apply(EditCommand::Newline);
        assert_eq!(cursor(&text).line, 3, "Enter goes to the next field");
    }

    #[test]
    fn edits_stay_inside_the_field() {
        let mut text = SettingsText::new(SAMPLE);
        for _ in 0..5 {
            text.apply(EditCommand::Backspace);
        }
        assert_eq!(text.text(), SAMPLE.replace("= 16", "= "));
        text.apply(EditCommand::Delete);
        text.insert("2\n4");
        assert_eq!(text.text(), SAMPLE.replace("= 16", "= 2"));
        text.apply(EditCommand::SelectAll);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("2"));
        text.insert("30");
        assert_eq!(parse(&text.text()).font_size, 30.0);
    }

    #[test]
    fn selections_stay_inside_one_field() {
        let mut text = SettingsText::new(SAMPLE);
        at(&mut text, 3, 9);
        text.move_to(Cursor { line: 0, col: 0 }, true);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("#"));
        text.move_to(Cursor { line: 9, col: 0 }, true);
        assert_eq!(text.buffer().selected_text().as_deref(), Some("abc"));
        text.apply(EditCommand::Select(Motion::WordLeft));
        text.apply(EditCommand::Select(Motion::WordLeft));
        text.apply(EditCommand::Select(Motion::WordLeft));
        assert_eq!(cursor(&text), Cursor { line: 3, col: 8 });
        text.apply(EditCommand::Backspace);
        assert_eq!(
            text.text(),
            SAMPLE.replace("= #abc", "= abc"),
            "the anchor stays"
        );
        assert!(text.select_word(Cursor { line: 1, col: 2 }));
        assert_eq!(text.buffer().selection(), None, "names are not selected");
        assert!(text.select_word(Cursor { line: 1, col: 14 }));
        assert_eq!(text.buffer().selected_text().as_deref(), Some("16"));
    }

    #[test]
    fn set_value_replaces_only_the_value() {
        let mut text = SettingsText::new("c\n$font =   old\n$font_size = 3");
        assert!(text.set_value(FONT, "Hack"));
        assert_eq!(text.text(), "c\n$font =   Hack\n$font_size = 3");
        assert!(!text.set_value("missing", "x"));
    }
}
