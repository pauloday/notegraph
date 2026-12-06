//! User settings, stored as a small `name = value` text file that the user
//! edits directly in the app.
//!
//! Each line is a comment (`# ...`), a setting (`name = value`, the value
//! running to the end of the line) or anything else, which is ignored.
//! Only the first line for each name counts. While editing, [`SettingsText`]
//! keeps the `name = ` part of those lines from being deleted.

use crate::buffer::{Cursor, EditCommand, TextBuffer};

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

/// Every color the app draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: Color,
    pub text: Color,
    pub cursor: Color,
    /// Secondary text: the `# ` before titles, "Untitled", menu hints.
    pub muted_text: Color,
    /// Background of paragraphs that are done and can be clicked.
    pub finished_paragraph: Color,
    pub hover: Color,
    /// Border around paragraphs that wrap, and around menus.
    pub border: Color,
    /// Bar on the left of paragraphs that link to a page.
    pub link_marker: Color,
    pub separator: Color,
    pub index_background: Color,
    pub status_background: Color,
    pub status_text: Color,
    /// Setting names in the settings editor.
    pub setting_name: Color,
    /// Comments in the settings editor.
    pub comment: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Color::rgb(0xff, 0xff, 0xff),
            text: Color::rgb(0x20, 0x20, 0x20),
            cursor: Color::rgb(0x20, 0x20, 0x20),
            muted_text: Color::rgb(0x9a, 0x9a, 0x9a),
            finished_paragraph: Color::rgb(0xf3, 0xf3, 0xf1),
            hover: Color::rgb(0xe6, 0xee, 0xf9),
            border: Color::rgb(0xd0, 0xd0, 0xcc),
            link_marker: Color::rgb(0x4a, 0x7b, 0xd0),
            separator: Color::rgb(0xe0, 0xe0, 0xdc),
            index_background: Color::rgb(0xfa, 0xfa, 0xf8),
            status_background: Color::rgb(0x30, 0x30, 0x30),
            status_text: Color::rgb(0xf4, 0xf4, 0xf4),
            setting_name: Color::rgb(0x66, 0x66, 0x66),
            comment: Color::rgb(0x80, 0x80, 0x80),
        }
    }
}

/// A color setting: its name in the file and the theme field it sets.
pub struct ColorKey {
    pub name: &'static str,
    pub field: fn(&mut Theme) -> &mut Color,
}

/// The color settings, in file order.
pub const COLORS: &[ColorKey] = &[
    ColorKey {
        name: "background",
        field: |t| &mut t.background,
    },
    ColorKey {
        name: "text",
        field: |t| &mut t.text,
    },
    ColorKey {
        name: "cursor",
        field: |t| &mut t.cursor,
    },
    ColorKey {
        name: "muted_text",
        field: |t| &mut t.muted_text,
    },
    ColorKey {
        name: "finished_paragraph",
        field: |t| &mut t.finished_paragraph,
    },
    ColorKey {
        name: "hover",
        field: |t| &mut t.hover,
    },
    ColorKey {
        name: "border",
        field: |t| &mut t.border,
    },
    ColorKey {
        name: "link_marker",
        field: |t| &mut t.link_marker,
    },
    ColorKey {
        name: "separator",
        field: |t| &mut t.separator,
    },
    ColorKey {
        name: "index_background",
        field: |t| &mut t.index_background,
    },
    ColorKey {
        name: "status_background",
        field: |t| &mut t.status_background,
    },
    ColorKey {
        name: "status_text",
        field: |t| &mut t.status_text,
    },
    ColorKey {
        name: "setting_name",
        field: |t| &mut t.setting_name,
    },
    ColorKey {
        name: "comment",
        field: |t| &mut t.comment,
    },
];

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
        let comment = if i == 0 {
            "# Colors, as #rrggbb.\n"
        } else {
            ""
        };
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
    let mut out = text.to_owned();
    let mut previous = None;
    for (name, kind, comment) in known_keys().filter(|(n, ..)| !present.contains(n)) {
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

    pub fn apply(&mut self, command: EditCommand) {
        let Cursor { line, col } = self.buffer.cursor();
        let protected = self.protected(line);
        match command {
            EditCommand::Backspace if protected > 0 && col <= protected => {}
            EditCommand::Delete
                if col == self.buffer.line_len(line) && self.protected(line + 1) > 0 => {}
            EditCommand::Left if col <= protected && protected > 0 => {
                if line > 0 {
                    self.buffer.set_cursor(Cursor {
                        line: line - 1,
                        col: usize::MAX,
                    });
                }
            }
            EditCommand::LineStart => self.buffer.set_cursor(Cursor {
                line,
                col: protected,
            }),
            command => self.buffer.apply(command),
        }
        self.clamp_cursor();
    }

    pub fn insert(&mut self, text: &str) {
        self.buffer.insert(text);
        self.clamp_cursor();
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
            self.buffer.set_cursor(Cursor {
                col: protected,
                ..cursor
            });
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
        let theme = parse("background = #000000\ntext = #abc\nlink_marker = 00ff00").theme;
        assert_eq!(theme.background, Color(0));
        assert_eq!(theme.text, Color(0xaabbcc));
        assert_eq!(theme.link_marker, Color(0x00ff00));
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
        text.apply(EditCommand::LineStart);
        assert_eq!(text.buffer().cursor().col, 12);
        text.apply(EditCommand::Left);
        assert_eq!(text.buffer().cursor(), Cursor { line: 0, col: 3 });
        text.apply(EditCommand::Down);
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
}
