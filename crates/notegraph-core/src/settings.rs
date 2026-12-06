//! User settings, stored as a small `name = value` text file that the user
//! edits directly in the app.
//!
//! Each line is a comment (`# ...`), a setting (`name = value`, the value
//! running to the end of the line) or anything else, which is ignored.
//! Only the first line for each name counts. While editing, [`SettingsText`]
//! keeps the `name = ` part of those lines from being deleted.

use crate::buffer::{Cursor, EditCommand, Motion, TextBuffer};

/// Font sizes outside this range are ignored, keeping the last valid size.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=96.0;

pub const FONT_SIZE: &str = "font_size";
pub const FONT: &str = "font";

const HEADER: &str = "\
# notegraph settings. Changes apply as you type and save automatically.
# Setting names can't be edited; change the values after the \"=\".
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
    /// Panels, gutters, buttons and the backlink headers.
    pub surface: Color,
    /// Text and the cursor.
    pub text: Color,
    /// Secondary text: context paragraphs, setting names, menu hints.
    pub dim: Color,
    /// Least important text: comments, placeholders, the `# ` prefix.
    pub faint: Color,
    /// Borders and separators.
    pub line: Color,
    /// Links, link buttons and the focused section.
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
            dim: Color::rgb(0x66, 0x66, 0x66),
            faint: Color::rgb(0x8c, 0x8c, 0x8c),
            line: Color::rgb(0xd6, 0xd6, 0xd2),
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
pub const COLORS: &[ColorKey] = color_keys![
    background, surface, text, dim, faint, line, accent, highlight, selection, important,
];

const COLORS_COMMENT: &str = "\
# Colors, as #rrggbb. surface: panels, gutters and buttons. dim: secondary
# text. faint: comments and hints. line: borders. accent: links and focus.
# highlight: hovered items. important: destructive actions.
";

/// What a known setting holds, which decides how the editor shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    /// A font family, picked from a list.
    Font,
    Color,
}

/// Every setting name, its kind, and the comment above it in a new file.
fn known_keys() -> impl Iterator<Item = (&'static str, Kind, &'static str)> {
    let fixed = [
        (
            FONT_SIZE,
            Kind::Number,
            "# Text size in pixels (before display scaling), 6 to 96.\n",
        ),
        (
            FONT,
            Kind::Font,
            "# Font family; empty uses the system's monospace font.\n\
             # Use the button at the end of the line to pick one.\n",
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
        // A blank line between groups of settings.
        if !comment.is_empty() || previous != Some(kind) {
            text.push('\n');
        }
        text.push_str(comment);
        text.push_str(&format!("{name} = {}\n", default_value(name)));
        previous = Some(kind);
    }
    text
}

/// `text` with any settings it lacks appended at their defaults, so the
/// editor always shows every setting.
pub fn complete(text: &str) -> String {
    let present: Vec<&str> = text
        .lines()
        .filter_map(|l| setting(l).map(|s| s.name))
        .collect();
    let mut out = drop_retired(text);
    let mut previous = None;
    let mut colors_explained = out.contains(COLORS_COMMENT);
    for (name, kind, comment) in known_keys().filter(|(n, ..)| !present.contains(n)) {
        // The colors comment goes above the first color added, if the file
        // does not have it yet.
        let comment = match kind {
            Kind::Color if !colors_explained => {
                colors_explained = true;
                COLORS_COMMENT
            }
            Kind::Color => "",
            _ => comment,
        };
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !comment.is_empty() || previous != Some(kind) {
            out.push('\n');
        }
        out.push_str(comment);
        out.push_str(&format!("{name} = {}\n", default_value(name)));
        previous = Some(kind);
    }
    out
}

/// Color names from earlier versions, replaced by the current [`COLORS`].
const RETIRED: &[&str] = &[
    "cursor",
    "muted_text",
    "finished_paragraph",
    "hover",
    "border",
    "link_marker",
    "separator",
    "index_background",
    "status_background",
    "status_text",
    "setting_name",
    "comment",
];

/// `text` without the lines of retired settings (and the old colors
/// comment), so an old file does not keep names that do nothing.
fn drop_retired(text: &str) -> String {
    let retired = |line: &str| {
        line.trim() == "# Colors, as #rrggbb."
            || line
                .split_once('=')
                .is_some_and(|(name, _)| RETIRED.contains(&name.trim()))
    };
    let kept: Vec<&str> = text.split('\n').filter(|l| !retired(l)).collect();
    kept.join("\n")
}

/// A setting line, split into its parts. Positions are `char` columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingLine<'a> {
    pub name: &'static str,
    pub kind: Kind,
    /// Where the name starts (after any indentation).
    pub name_start: usize,
    /// Where the value starts: everything before it is the protected
    /// `name = ` part.
    pub value_start: usize,
    pub value: &'a str,
}

/// How a line of the settings file reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line<'a> {
    Comment,
    Setting(SettingLine<'a>),
    /// Blank, unknown or a repeat of a setting already given above.
    Other,
}

/// Parses `line` as `name = value` for a known name.
fn setting(line: &str) -> Option<SettingLine<'_>> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let (name, after) = rest.split_once('=')?;
    let (name, kind) = known_keys()
        .find(|(n, ..)| *n == name.trim_end())
        .map(|(n, kind, _)| (n, kind))?;
    let value = after.trim_start();
    let value_byte = line.len() - value.len();
    let chars = |bytes: usize| line[..bytes].chars().count();
    Some(SettingLine {
        name,
        kind,
        name_start: chars(indent),
        value_start: chars(value_byte),
        value: value.trim_end(),
    })
}

/// Classifies every line of a settings file. Only the first line for each
/// setting is a [`Line::Setting`].
pub fn classify<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<Line<'a>> {
    let mut seen: Vec<&str> = Vec::new();
    lines
        .into_iter()
        .map(|line| {
            if line.trim_start().starts_with('#') {
                return Line::Comment;
            }
            match setting(line) {
                Some(s) if !seen.contains(&s.name) => {
                    seen.push(s.name);
                    Line::Setting(s)
                }
                _ => Line::Other,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub font_size: f32,
    /// Font family; empty for the system's monospace font.
    pub font: String,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            font: String::new(),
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
                    if let Some(size) = value
                        .parse::<f32>()
                        .ok()
                        .filter(|size| FONT_SIZE_RANGE.contains(size))
                    {
                        settings.font_size = size;
                    }
                }
                FONT => settings.font = value.to_owned(),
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

/// The settings file being edited: a text buffer whose `name = ` parts
/// cannot be deleted. The cursor never enters them.
#[derive(Debug, Clone)]
pub struct SettingsText {
    buffer: TextBuffer,
}

impl SettingsText {
    pub fn new(text: &str) -> Self {
        let mut this = Self {
            buffer: TextBuffer::from_text(text),
        };
        this.clamp_cursor();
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

    /// Length of the protected `name = ` part of `line`, 0 if none.
    pub fn protected(&self, line: usize) -> usize {
        match self.lines().get(line) {
            Some(Line::Setting(s)) => s.value_start,
            _ => 0,
        }
    }

    /// The protected `name = ` parts, as (name, text) pairs.
    fn names(&self) -> Vec<(&'static str, String)> {
        let lines = self.buffer.lines();
        self.lines()
            .iter()
            .enumerate()
            .filter_map(|(i, line)| match line {
                Line::Setting(s) => Some((s.name, lines[i].chars().take(s.value_start).collect())),
                _ => None,
            })
            .collect()
    }

    /// Runs `edit`, undoing it if it removed or changed any protected
    /// `name = ` part. New settings typed by the user are allowed.
    fn guarded(&mut self, edit: impl FnOnce(&mut TextBuffer)) {
        let before = self.names();
        let saved = self.buffer.clone();
        edit(&mut self.buffer);
        let after = self.names();
        if !before.iter().all(|name| after.contains(name)) {
            self.buffer = saved;
        }
        self.clamp_cursor();
    }

    pub fn apply(&mut self, command: EditCommand) {
        let Cursor { line, col } = self.buffer.cursor();
        let protected = self.protected(line);
        match command {
            // Moving left out of a value skips the name, to the line above.
            EditCommand::Move(Motion::Left) | EditCommand::Select(Motion::Left)
                if protected > 0 && col <= protected && self.buffer.selection().is_none() =>
            {
                let select = matches!(command, EditCommand::Select(_));
                if line > 0 {
                    let end = Cursor {
                        line: line - 1,
                        col: usize::MAX,
                    };
                    self.buffer.move_to(end, select);
                }
                self.clamp_cursor();
            }
            EditCommand::Move(Motion::LineStart) | EditCommand::Select(Motion::LineStart) => {
                let select = matches!(command, EditCommand::Select(_));
                let start = Cursor {
                    line,
                    col: protected,
                };
                self.buffer.move_to(start, select);
            }
            command => self.guarded(|buffer| buffer.apply(command)),
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.guarded(|buffer| buffer.insert(text));
    }

    /// Moves the cursor to `pos`, kept out of protected text.
    pub fn set_cursor(&mut self, pos: Cursor) {
        self.buffer.set_cursor(pos);
        self.clamp_cursor();
    }

    /// Replaces the value of setting `name` and puts the cursor after it.
    /// Returns whether the setting was found.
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
        let mut lines = self.buffer.lines().to_vec();
        let kept: String = lines[line].chars().take(value_start).collect();
        lines[line] = kept + value;
        self.buffer = TextBuffer::from_lines(lines);
        self.set_cursor(Cursor {
            line,
            col: usize::MAX,
        });
        true
    }

    fn clamp_cursor(&mut self) {
        let cursor = self.buffer.cursor();
        let protected = self.protected(cursor.line);
        if cursor.col < protected {
            let selecting = self.buffer.selection().is_some();
            let clamped = Cursor {
                col: protected,
                ..cursor
            };
            self.buffer.move_to(clamped, selecting);
        }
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
            theme: Theme {
                text: Color(0x123456),
                ..Theme::default()
            },
        };
        let text = default_settings();
        assert_eq!(Settings::parse(&text, &base), Settings::default());
        for (name, ..) in known_keys() {
            assert!(text.contains(&format!("\n{name} = ")), "{name} missing");
        }
    }

    #[test]
    fn reads_font_size_and_font() {
        assert_eq!(parse("font_size = 20").font_size, 20.0);
        assert_eq!(parse("font_size=13.5").font_size, 13.5);
        assert_eq!(parse("  font_size = \"22\"").font_size, 22.0);
        assert_eq!(parse("font = JetBrains Mono  ").font, "JetBrains Mono");
        assert_eq!(parse("font = ").font, "");
    }

    #[test]
    fn invalid_or_partial_values_keep_the_previous_value() {
        let base = Settings {
            font_size: 18.0,
            ..Settings::default()
        };
        for text in [
            "font_size = ",
            "font_size = 2",
            "font_size = 1e9",
            "font_size = big",
            "# font_size = 30",
            "font_size",
            "",
        ] {
            assert_eq!(Settings::parse(text, &base).font_size, 18.0, "{text:?}");
        }
    }

    #[test]
    fn only_the_first_line_for_a_setting_counts() {
        assert_eq!(parse("font_size = 20\nfont_size = 30").font_size, 20.0);
    }

    #[test]
    fn reads_colors() {
        let theme = parse("background = #000000\ntext = #abc\naccent = 00ff00").theme;
        assert_eq!(theme.background, Color(0));
        assert_eq!(theme.text, Color(0xaabbcc));
        assert_eq!(theme.accent, Color(0x00ff00));
        assert_eq!(parse("text = #12345").theme.text, Theme::default().text);
        assert_eq!(parse("text = #zzzzzz").theme.text, Theme::default().text);
    }

    #[test]
    fn color_round_trips_through_hex() {
        assert_eq!(Color::parse(&Color(0x0a0b0c).hex()), Some(Color(0x0a0b0c)));
    }

    #[test]
    fn unknown_names_and_comments_are_not_settings() {
        let lines = classify(["# font_size = 1", "theme = dark", "font_size = 2", "", "x"]);
        assert_eq!(lines[0], Line::Comment);
        assert_eq!(lines[1], Line::Other);
        assert!(matches!(lines[2], Line::Setting(s) if s.value == "2" && s.value_start == 12));
        assert_eq!(lines[3], Line::Other);
    }

    #[test]
    fn complete_appends_missing_settings_only() {
        let text = complete("# mine\nfont_size = 20");
        assert!(text.starts_with("# mine\nfont_size = 20\n"));
        assert_eq!(text.matches("font_size").count(), 1);
        assert!(text.contains("\nfont = \n"));
        assert!(text.contains("\nbackground = #ffffff\n"));
        assert_eq!(complete(&text), text, "nothing more to add");
        assert_eq!(parse(&text).font_size, 20.0);
    }

    fn at(text: &mut SettingsText, line: usize, col: usize) {
        text.set_cursor(Cursor { line, col });
    }

    #[test]
    fn cursor_never_enters_a_setting_name() {
        let mut text = SettingsText::new("# c\nfont_size = 16");
        at(&mut text, 1, 3);
        assert_eq!(text.buffer().cursor(), Cursor { line: 1, col: 12 });
        text.apply(EditCommand::Move(Motion::LineStart));
        assert_eq!(text.buffer().cursor().col, 12);
        text.apply(EditCommand::Move(Motion::Left));
        assert_eq!(text.buffer().cursor(), Cursor { line: 0, col: 3 });
        text.apply(EditCommand::Move(Motion::Down));
        assert_eq!(text.buffer().cursor(), Cursor { line: 1, col: 12 });
    }

    #[test]
    fn names_cannot_be_deleted() {
        let mut text = SettingsText::new("# c\nfont_size = 16\nfont = ");
        at(&mut text, 1, usize::MAX);
        for _ in 0..10 {
            text.apply(EditCommand::Backspace);
        }
        assert_eq!(text.text(), "# c\nfont_size = \nfont = ");
        // Delete at the end of a line would pull the next name up.
        text.apply(EditCommand::Delete);
        assert_eq!(text.text(), "# c\nfont_size = \nfont = ");
        at(&mut text, 0, usize::MAX);
        text.apply(EditCommand::Delete);
        assert_eq!(text.text(), "# c\nfont_size = \nfont = ");
        text.insert("ommentary");
        assert_eq!(text.text(), "# commentary\nfont_size = \nfont = ");
    }

    #[test]
    fn comments_and_repeated_settings_stay_editable() {
        let mut text = SettingsText::new("font = a\nfont = b");
        at(&mut text, 1, 0);
        assert_eq!(text.buffer().cursor().col, 0);
        text.apply(EditCommand::Delete);
        assert_eq!(text.text(), "font = a\nont = b");
    }

    #[test]
    fn set_value_replaces_only_the_value() {
        let mut text = SettingsText::new("# c\nfont =   old\nfont_size = 3");
        assert!(text.set_value(FONT, "Hack"));
        assert_eq!(text.text(), "# c\nfont =   Hack\nfont_size = 3");
        assert_eq!(text.buffer().cursor(), Cursor { line: 1, col: 13 });
        assert!(!text.set_value("missing", "x"));
    }

    #[test]
    fn selections_cannot_delete_names() {
        let mut text = SettingsText::new("# c\nfont_size = 16\nfont = x");
        text.apply(EditCommand::SelectAll);
        text.apply(EditCommand::Backspace);
        assert_eq!(text.text(), "# c\nfont_size = 16\nfont = x");
        text.insert("replaced");
        assert_eq!(text.text(), "# c\nfont_size = 16\nfont = x");
        // A selection inside a value is fine.
        at(&mut text, 1, usize::MAX);
        text.apply(EditCommand::Select(Motion::Left));
        text.apply(EditCommand::Select(Motion::Left));
        text.insert("24");
        assert_eq!(text.text(), "# c\nfont_size = 24\nfont = x");
        // Shift+Home selects the value only.
        text.apply(EditCommand::Select(Motion::LineStart));
        assert_eq!(text.buffer().selected_text().as_deref(), Some("24"));
    }

    #[test]
    fn new_settings_can_be_typed_and_removed_again() {
        let mut text = SettingsText::new("font_size = 16\n");
        at(&mut text, 1, 0);
        text.insert("font = a");
        assert_eq!(text.protected(1), 7);
        text.apply(EditCommand::Select(Motion::LineStart));
        text.apply(EditCommand::Backspace);
        assert_eq!(text.text(), "font_size = 16\nfont = ");
    }

    #[test]
    fn complete_drops_retired_colors() {
        let old = "font_size = 20\n\n# Colors, as #rrggbb.\nbackground = #000000\nlink_marker = #123456\n";
        let text = complete(old);
        assert!(!text.contains("link_marker"));
        assert!(!text.contains("# Colors, as #rrggbb.\n"));
        assert!(text.contains("background = #000000"));
        assert!(text.contains("\naccent = "));
        assert!(text.contains(&format!("{COLORS_COMMENT}surface = ")));
        assert_eq!(complete(&text), text, "completing twice changes nothing");
    }
}
