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
//!
//! Among the fixed settings, `note_border`, `group_border` and
//! `chrome_border` each pick a [`BorderTheme`] (rounded, square or
//! ornate) for one surface: the map's notes, groups, or the chrome
//! (panels, menus, dialogs, scrollbars).
//!
//! Besides the fixed settings, `keys.<action>` lines hold key chord
//! overrides ([`Chord`], [`KeyBindings`]): the chord that runs a command
//! instead of its default, which the app keeps in its own command key
//! table. `script.<name>` lines hold script shortcuts ([`Scripts`],
//! [`ScriptShortcut`]): a chord and a command line, run as
//! `sh -c <command> <canvas-path>` when the chord is pressed, after the
//! built-in command keys.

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
pub const VIM: &str = "vim";
pub const PANEL_HELP: &str = "panel_help";
pub const SETTINGS_BG: &str = "settings_bg";
/// What [`SETTINGS_BG`] was called before, still read from older files.
const LEGACY_SETTINGS_BG: &str = "wallpaper";
pub const FOCUS_BG: &str = "focus_bg";
pub const BORDER_WIDTH: &str = "border_width";
pub const NOTE_BORDER: &str = "note_border";
pub const GROUP_BORDER: &str = "group_border";
pub const CHROME_BORDER: &str = "chrome_border";
pub const GPU_RENDERING: &str = "gpu_rendering";
pub const NOTE_WIDTH: &str = "note_width";
pub const NOTE_HEIGHT: &str = "note_height";
pub const MAX_VISIBLE_SECTIONS: &str = "max_visible_sections";

/// The prefix of the keybinding settings: `keys.<action>` holds the
/// chord that runs `action`, overriding the default the app's command
/// key table gives it.
pub const KEYS_PREFIX: &str = "keys.";

/// The prefix of the script shortcut settings: `script.<name>` holds
/// `<chord> | <command>`, run when the chord is pressed.
pub const SCRIPTS_PREFIX: &str = "script.";

/// Spaces between the columns of settings on one line: room for a color
/// swatch before a setting's name.
pub const COLUMN_GAP: usize = 8;

/// Columns a font's value takes at least in the settings view, where it
/// is drawn as a link, possibly a default's longer label (cut to fit).
pub const FONT_LINK_COLUMNS: usize = 24;

/// Border widths outside this range are ignored.
pub const BORDER_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 1.0..=8.0;

/// Map note sizes, in percent of the window, outside this range are
/// ignored.
pub const NOTE_SIZE_RANGE: std::ops::RangeInclusive<f32> = 10.0..=100.0;

/// How many sections the right panel may show in full, outside this
/// range are ignored.
pub const VISIBLE_SECTIONS_RANGE: std::ops::RangeInclusive<usize> = 1..=10;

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
    /// The colors notes and links can be given, for a canvas file's
    /// presets `"1"` to `"6"`.
    pub canvas: [Color; 6],
}

impl Theme {
    /// The color a note or link given `color` (a canvas preset `"1"` to
    /// `"6"`, or `#rrggbb`) is drawn in; `None` for anything else.
    pub fn canvas_color(&self, color: &str) -> Option<Color> {
        match color.trim().parse::<usize>() {
            Ok(n @ 1..=6) => Some(self.canvas[n - 1]),
            _ => Color::parse(color).filter(|_| color.trim().starts_with('#')),
        }
    }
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
            canvas: [
                Color::rgb(0xe0, 0x3e, 0x3e),
                Color::rgb(0xd9, 0x73, 0x0d),
                Color::rgb(0xc2, 0x9b, 0x00),
                Color::rgb(0x2e, 0x9d, 0x4f),
                Color::rgb(0x0f, 0x9b, 0xa8),
                Color::rgb(0x82, 0x50, 0xdf),
            ],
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

/// The settings of the colors notes and links can be given: a canvas
/// file's preset colors `"1"` to `"6"` (red, orange, yellow, green, cyan
/// and purple), in order.
pub const CANVAS_COLORS: [&str; 6] = [
    "color_1", "color_2", "color_3", "color_4", "color_5", "color_6",
];

const FONTS_COMMENT: &str = "\
Fonts for text and for info text (links and hints); click a font or
the style to change it. Sizes are in pixels (before display scaling), 6
to 96. Empty: the system's monospace font, the text font, the text size.
";

const KEYS_COMMENT: &str = "\
The keys that run each command anywhere, as chords such as Ctrl+N or F1.\n\
Click a key, then press the new chord; Esc cancels, Backspace restores the default.\n";

const SCRIPTS_COMMENT: &str = "\
Script shortcuts, as `chord | command`: the chord runs the command with sh,\n\
with the notes file's path as its argument, after the command keys above.\n\
+ Script shortcut adds one (press the chord, then type the script's path).\n\
Scripts run with your own permissions.\n";

const COLORS_COMMENT: &str = "\
Colors, as #rrggbb. surface: panels, gutters and scrollbars. dim:
secondary text and comments. border: borders and rules. info: links
and link marks. Hovered and selected items use selection; destructive
actions use important. color_1 to color_6 are the colors notes and links
can be given (a canvas file's red, orange, yellow, green, cyan, purple).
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
    /// One of these names, the next chosen by clicking the line.
    Choice(&'static [&'static str]),
    Color,
    /// A key chord such as `Ctrl+Shift+P`, set by pressing the keys in
    /// the settings view rather than typed.
    Keybinding,
    /// A script shortcut's `<chord> | <command>` value, typed as text.
    Script,
}

impl Kind {
    /// Whether the value is typed. Fonts are picked from a list, styles
    /// in a dialog, booleans switched by a click and key chords pressed
    /// instead.
    pub fn is_typed(self) -> bool {
        !matches!(
            self,
            Kind::Font | Kind::Style | Kind::Bool | Kind::Choice(_) | Kind::Keybinding
        )
    }

    /// For a setting switched by a click, the value after `value`: the
    /// other boolean, or the next choice (round to the first).
    pub fn next(self, value: &str) -> Option<String> {
        match self {
            Kind::Bool => Some((value.trim() != "true").to_string()),
            Kind::Choice(names) => {
                let at = names.iter().position(|n| *n == value.trim());
                let next = at.map_or(0, |i| (i + 1) % names.len());
                names.get(next).map(|n| (*n).to_owned())
            }
            _ => None,
        }
    }
}

/// The action a `keys.<action>` setting name sets, if the name is one.
pub fn key_action(name: &str) -> Option<&str> {
    let slug = name.strip_prefix(KEYS_PREFIX)?;
    let valid = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    valid.then_some(slug)
}

/// The name a `script.<name>` setting holds, if the name is a valid slug.
pub fn script_name(name: &str) -> Option<&str> {
    let slug = name.strip_prefix(SCRIPTS_PREFIX)?;
    let valid = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    valid.then_some(slug)
}

/// The named keys a chord's key can be besides a single character, in
/// their canonical spelling.
const NAMED_KEYS: &[&str] = &[
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "Enter",
    "Escape",
    "Tab",
    "Space",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
];

/// A key chord, written as the app's command keys are: the modifiers
/// Ctrl, Alt, Shift and Meta (Super), in that order, then the key, as
/// `Ctrl+Shift+P`, `Ctrl+,` or `F1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: String,
}

impl Chord {
    /// Parses a chord's text: any letter case, the modifiers in any
    /// order. `None` for anything that is not a chord — an empty key, an
    /// unknown modifier or key name, or a plain character, which is
    /// text rather than a chord.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let (mods, key) = match text.rsplit_once('+') {
            // "Ctrl++" is Ctrl and the + key.
            Some((mods, "")) if mods.ends_with('+') => (mods.trim_end_matches('+'), "+"),
            Some((mods, key)) => (mods, key),
            None => ("", text),
        };
        let mut chord = Self {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key: String::new(),
        };
        for part in mods.split('+').filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                "super" | "meta" | "cmd" | "command" | "win" => chord.meta = true,
                _ => return None,
            }
        }
        let key = key.trim();
        let single = key.chars().count() == 1;
        chord.key = if single {
            let c = key.chars().next().unwrap_or('\0');
            if c.is_control() {
                return None;
            }
            if c == ' ' {
                "Space".to_owned()
            } else {
                c.to_uppercase().to_string()
            }
        } else {
            (*NAMED_KEYS.iter().find(|n| n.eq_ignore_ascii_case(key))?).to_owned()
        };
        // Without a modifier, only a named key (F1, Escape, ...) is a
        // chord: a plain character is text.
        if single && !(chord.ctrl || chord.alt || chord.shift || chord.meta) {
            return None;
        }
        Some(chord)
    }

    /// The chord's canonical text, as its `Display` writes it.
    pub fn canonical(text: &str) -> Option<String> {
        Self::parse(text).map(|chord| chord.to_string())
    }
}

impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.meta, "Meta"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key)
    }
}

/// Per-action key chord overrides, from `keys.<action>` settings: each
/// action's name to its chord, in canonical form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyBindings {
    map: Vec<(String, String)>,
}

impl KeyBindings {
    /// The chord `action` is overridden to, if it is.
    pub fn get(&self, action: &str) -> Option<&str> {
        self.map
            .iter()
            .find(|(a, _)| a == action)
            .map(|(_, chord)| chord.as_str())
    }

    /// Sets `action`'s chord, canonicalized. Returns false, changing
    /// nothing, for a text that is not a chord.
    pub fn set(&mut self, action: &str, chord: &str) -> bool {
        let Some(chord) = Chord::canonical(chord) else {
            return false;
        };
        match self.map.iter_mut().find(|(a, _)| a == action) {
            Some(entry) => entry.1 = chord,
            None => self.map.push((action.to_owned(), chord)),
        }
        true
    }

    /// Every override, as (action, chord).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.map
            .iter()
            .map(|(a, chord)| (a.as_str(), chord.as_str()))
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The `keys.*` settings of `values`, the valid ones only.
    pub fn from_values(values: &Values) -> Self {
        let mut keys = Self::default();
        for (name, value) in values {
            if let (Some(action), Some(text)) = (key_action(name), value_text(value)) {
                keys.set(action, &text);
            }
        }
        keys
    }
}

/// The chord `values` sets for `action` (its `keys.<action>` setting),
/// canonicalized; `None` if it is unset or not a chord.
pub fn key_chord(values: &Values, action: &str) -> Option<String> {
    let text = values.get(&format!("{KEYS_PREFIX}{action}"))?;
    Chord::canonical(&value_text(text)?)
}

/// One script shortcut, from a `script.<name>` setting: the chord that
/// runs `command`, in canonical form. The value's text is
/// `<chord> | <command>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptShortcut {
    pub name: String,
    pub chord: String,
    pub command: String,
}

impl ScriptShortcut {
    /// Parses a `script.<name>` value of `<chord> | <command>`:
    /// `None` when the chord is not a chord or the command is empty.
    pub fn parse(name: &str, value: &str) -> Option<Self> {
        let (chord, command) = value.split_once('|')?;
        let chord = Chord::canonical(chord)?;
        let command = command.trim();
        (!command.is_empty()).then(|| Self {
            name: name.to_owned(),
            chord,
            command: command.to_owned(),
        })
    }

    /// The setting value's text: `<chord> | <command>`.
    pub fn to_value(&self) -> String {
        format!("{} | {}", self.chord, self.command)
    }
}

/// Why a script shortcut could not be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptError {
    /// The text is not a chord.
    BadChord,
    /// The command is empty.
    EmptyCommand,
    /// Another shortcut already uses the name.
    NameTaken,
    /// Another shortcut already uses the chord.
    ChordTaken,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Self::BadChord => "not a chord",
            Self::EmptyCommand => "no command",
            Self::NameTaken => "the name is taken",
            Self::ChordTaken => "the chord is taken",
        };
        f.write_str(what)
    }
}

/// The script shortcuts of `script.<name>` settings, in the order the
/// settings object lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scripts {
    list: Vec<ScriptShortcut>,
}

impl Scripts {
    /// The shortcut named `name`, if there is one.
    pub fn find(&self, name: &str) -> Option<&ScriptShortcut> {
        self.list.iter().find(|s| s.name == name)
    }

    /// The shortcut the chord `chord` runs, if any (compared in
    /// canonical form).
    pub fn get_chord(&self, chord: &str) -> Option<&ScriptShortcut> {
        let chord = Chord::canonical(chord)?;
        self.list.iter().find(|s| s.chord == chord)
    }

    /// Sets the shortcut `name` to `chord` and `command`, replacing the
    /// one of that name if there is one. Err on a text that is not a
    /// chord, an empty command, or a chord another shortcut uses.
    pub fn set(&mut self, name: &str, chord: &str, command: &str) -> Result<(), ScriptError> {
        let chord = Chord::canonical(chord).ok_or(ScriptError::BadChord)?;
        let command = command.trim();
        if command.is_empty() {
            return Err(ScriptError::EmptyCommand);
        }
        if self.list.iter().any(|s| s.name != name && s.chord == chord) {
            return Err(ScriptError::ChordTaken);
        }
        let script = ScriptShortcut {
            name: name.to_owned(),
            chord,
            command: command.to_owned(),
        };
        match self.list.iter_mut().find(|s| s.name == name) {
            Some(entry) => *entry = script,
            None => self.list.push(script),
        }
        Ok(())
    }

    /// Removes the shortcut `name`. Whether there was one.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|s| s.name != name);
        self.list.len() != before
    }

    /// Renames the shortcut `name` to `new_name`. Err when the new name
    /// is taken (or not a slug).
    pub fn rename(&mut self, name: &str, new_name: &str) -> Result<(), ScriptError> {
        if new_name.is_empty()
            || !new_name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(ScriptError::NameTaken);
        }
        if self.list.iter().any(|s| s.name == new_name) {
            return Err(ScriptError::NameTaken);
        }
        let script = self
            .list
            .iter_mut()
            .find(|s| s.name == name)
            .ok_or(ScriptError::NameTaken)?;
        script.name = new_name.to_owned();
        Ok(())
    }

    /// Every shortcut, in order.
    pub fn iter(&self) -> impl Iterator<Item = &ScriptShortcut> {
        self.list.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// The `script.*` settings of `values`, the valid ones only.
    pub fn from_values(values: &Values) -> Self {
        let mut scripts = Self::default();
        for (name, value) in values {
            if let (Some(name), Some(text)) = (script_name(name), value_text(value)) {
                if let Some(script) = ScriptShortcut::parse(name, &text) {
                    if scripts.find(&script.name).is_none() {
                        scripts.list.push(script);
                    }
                }
            }
        }
        scripts
    }

    /// The shortcuts of `values` over `defaults`: each `script.*` of
    /// `values` wins over the same-named one of `defaults`.
    pub fn over(values: &Values, defaults: &Values) -> Self {
        let mut scripts = Self::from_values(defaults);
        for script in Self::from_values(values).list {
            match scripts.list.iter_mut().find(|s| s.name == script.name) {
                Some(entry) => *entry = script,
                None => scripts.list.push(script),
            }
        }
        scripts
    }
}

/// Every setting name and its kind.
fn known_keys() -> impl Iterator<Item = (&'static str, Kind)> {
    let fixed = [
        (FONT_SIZE, Kind::Number),
        (FONT, Kind::Font),
        (INFO_FONT, Kind::Font),
        (INFO_SIZE, Kind::OptionalNumber),
        (INFO_STYLE, Kind::Style),
        (DIM_OTHERS, Kind::Bool),
        (VIM, Kind::Bool),
        (PANEL_HELP, Kind::Bool),
        (SETTINGS_BG, Kind::Choice(Wallpaper::NAMES)),
        (FOCUS_BG, Kind::Choice(FocusBg::NAMES)),
        (BORDER_WIDTH, Kind::Number),
        (NOTE_BORDER, Kind::Choice(BorderTheme::NAMES)),
        (GROUP_BORDER, Kind::Choice(BorderTheme::NAMES)),
        (CHROME_BORDER, Kind::Choice(BorderTheme::NAMES)),
        (NOTE_WIDTH, Kind::Number),
        (NOTE_HEIGHT, Kind::Number),
        (MAX_VISIBLE_SECTIONS, Kind::Number),
        (GPU_RENDERING, Kind::Bool),
    ];
    let colors = COLORS.iter().map(|key| key.name);
    let colors = colors.chain(CANVAS_COLORS).map(|name| (name, Kind::Color));
    fixed.into_iter().chain(colors)
}

/// A group of the settings view: the comment above it, and its rows of
/// settings, side by side in columns.
type Group = (&'static str, Vec<Vec<Option<&'static str>>>);

/// How the settings view lays out the settings.
fn groups() -> Vec<Group> {
    let one = |name| vec![vec![Some(name)]];
    let colors = (0..COLORS.len())
        .map(|i| vec![Some(COLORS[i].name), CANVAS_COLORS.get(i).copied()])
        .collect();
    vec![
        (
            FONTS_COMMENT,
            vec![
                vec![Some(FONT), Some(INFO_FONT)],
                vec![Some(FONT_SIZE), Some(INFO_SIZE)],
                vec![None, Some(INFO_STYLE)],
            ],
        ),
        (
            "Dim the paragraphs of the panel being typed in except the cursor's, edit with\n\
             vim keys (right-click, Help lists them), show the hint and help in\n\
             the right panel while no notes are linked, and show at most this many\n\
             sections in full there (the rest as titlebars only), 1 to 10;\n\
             click a switch to flip it.\n",
            vec![vec![
                Some(DIM_OTHERS),
                Some(VIM),
                Some(PANEL_HELP),
                Some(MAX_VISIBLE_SECTIONS),
            ]],
        ),
        (
            "The map's background: stipple, weave, bubbles, arcs, starfield,\n\
             granite or static, or a plain color: the name of a color below\n\
             (background, surface, text, ...) or a #rrggbb code. Click the value\n\
             to pick one or type a color.\n",
            one(SETTINGS_BG),
        ),
        (
            "In focus mode, what is drawn outside the note's frame: the surface\n\
             color or the map's wallpaper. Click the value to pick one.\n",
            one(FOCUS_BG),
        ),
        (
            "Thickness of borders and of the lines beside linked paragraphs, in\n\
             pixels, 1 to 8.\n",
            one(BORDER_WIDTH),
        ),
        (
            "The border style of the map's notes, of groups, and of the chrome\n\
             (panels, menus, dialogs, scrollbars), each one of rounded (the\n\
             default), square or ornate: click a value to pick the next.\n",
            vec![vec![
                Some(NOTE_BORDER),
                Some(GROUP_BORDER),
                Some(CHROME_BORDER),
            ]],
        ),
        (
            "The map's notes at full size, in percent of the window, 10 to 100: their\n\
             width, and the height taller notes stop at and scroll.\n",
            vec![vec![Some(NOTE_WIDTH), Some(NOTE_HEIGHT)]],
        ),
        (
            "Draw with the GPU (OpenGL) instead of the CPU. Uses more memory.\n\
             Switching it restarts the app; click the value to switch it.\n",
            one(GPU_RENDERING),
        ),
        (COLORS_COMMENT, colors),
    ]
}

pub fn kind_of(name: &str) -> Option<Kind> {
    if key_action(name).is_some() {
        return Some(Kind::Keybinding);
    }
    if script_name(name).is_some() {
        return Some(Kind::Script);
    }
    known_keys().find(|(n, _)| *n == name).map(|(_, kind)| kind)
}

/// A `keys.<action>` setting's built-in default: the chord `keys` gives
/// the action, or empty.
fn key_default(name: &str, keys: &[(&str, &str)]) -> Option<String> {
    let action = key_action(name)?;
    keys.iter()
        .find(|(a, _)| *a == action)
        .map(|(_, chord)| (*chord).to_owned())
}

fn default_value(name: &str, keys: &[(&str, &str)]) -> String {
    if let Some(default) = key_default(name, keys) {
        return default;
    }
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
        VIM => defaults.vim.to_string(),
        PANEL_HELP => defaults.panel_help.to_string(),
        SETTINGS_BG => defaults.wallpaper.name(),
        FOCUS_BG => defaults.focus_bg.name().to_owned(),
        BORDER_WIDTH => format!("{}", defaults.border_width),
        NOTE_BORDER => defaults.borders.notes.name().to_owned(),
        GROUP_BORDER => defaults.borders.groups.name().to_owned(),
        CHROME_BORDER => defaults.borders.chrome.name().to_owned(),
        NOTE_WIDTH => format!("{}", defaults.note_width),
        NOTE_HEIGHT => format!("{}", defaults.note_height),
        MAX_VISIBLE_SECTIONS => defaults.max_visible_sections.to_string(),
        GPU_RENDERING => defaults.gpu_rendering.to_string(),
        _ => {
            let mut theme = defaults.theme;
            let canvas = CANVAS_COLORS.iter().position(|n| *n == name);
            COLORS
                .iter()
                .find(|key| key.name == name)
                .map(|key| (key.field)(&mut theme).hex())
                .or_else(|| canvas.map(|i| defaults.theme.canvas[i].hex()))
                .unwrap_or_default()
        }
    }
}

/// The settings text for `scope`: every setting with its value from
/// `values`, or where it has none from `defaults` (the user's defaults;
/// for the defaults themselves, empty), or else the built-in default.
pub fn view_text(scope: Scope, values: &Values, defaults: &Values) -> String {
    view_text_with_keys(scope, values, defaults, &[])
}

/// The settings text for `scope`, with a `keys.<action>` line for each
/// of `keys` (each action and its default chord) after the other groups.
pub fn view_text_with_keys(
    scope: Scope,
    values: &Values,
    defaults: &Values,
    keys: &[(&str, &str)],
) -> String {
    let mut lines: Vec<String> = match scope {
        Scope::File => HEADER,
        Scope::Defaults => DEFAULTS_HEADER,
    }
    .lines()
    .map(str::to_owned)
    .collect();
    let value = |name: &str| {
        let stored = |values: &Values| {
            let legacy = (name == SETTINGS_BG).then(|| values.get(LEGACY_SETTINGS_BG));
            values.get(name).or(legacy.flatten()).and_then(value_text)
        };
        let text = stored(values)
            .or_else(|| stored(defaults))
            .unwrap_or_else(|| default_value(name, keys));
        // A key chord is shown in its canonical form, a script
        // shortcut's chord likewise.
        match kind_of(name) {
            Some(Kind::Keybinding) => Chord::canonical(&text).unwrap_or(text),
            Some(Kind::Script) => ScriptShortcut::parse(name, &text)
                .map(|script| script.to_value())
                .unwrap_or(text),
            _ => text,
        }
    };
    for (comment, rows) in groups() {
        // A blank line before each commented group of settings.
        lines.push(String::new());
        lines.extend(comment.lines().map(str::to_owned));
        for row in rows {
            let cells: Vec<String> = row
                .iter()
                .map(|cell| cell.map_or_else(String::new, |n| format!("{n}: {}", value(n))))
                .collect();
            lines.push(cells.join(&" ".repeat(COLUMN_GAP)));
        }
    }
    if !keys.is_empty() {
        lines.push(String::new());
        lines.extend(KEYS_COMMENT.lines().map(str::to_owned));
        for pair in keys.chunks(2) {
            let cells: Vec<String> = pair
                .iter()
                .map(|(action, _)| {
                    format!(
                        "{KEYS_PREFIX}{action}: {}",
                        value(&format!("{KEYS_PREFIX}{action}"))
                    )
                })
                .collect();
            lines.push(cells.join(&" ".repeat(COLUMN_GAP)));
        }
    }
    // Script shortcuts, one line each, named by the settings themselves:
    // every `script.*` of the values or the defaults, in name order.
    let mut script_names: Vec<&str> = values
        .keys()
        .chain(defaults.keys())
        .filter_map(|name| script_name(name))
        .collect();
    script_names.sort_unstable();
    script_names.dedup();
    if !script_names.is_empty() {
        lines.push(String::new());
        lines.extend(SCRIPTS_COMMENT.lines().map(str::to_owned));
        for name in script_names {
            let text = value(&format!("{SCRIPTS_PREFIX}{name}"));
            lines.push(format!("{SCRIPTS_PREFIX}{name}: {text}"));
        }
    }
    let (mut lines, _) = align(&lines, None);
    lines.push(String::new());
    lines.join("\n")
}

/// What `name` is when it is not set: the user's default from
/// `defaults`, or the built-in one.
fn fallback(name: &str, defaults: &Values, keys: &[(&str, &str)]) -> String {
    defaults
        .get(name)
        .and_then(value_text)
        .unwrap_or_else(|| default_value(name, keys))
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
    default_settings_with_keys(scope, &[])
}

/// [`default_settings`], with a `keys.<action>` line for each of `keys`.
pub fn default_settings_with_keys(scope: Scope, keys: &[(&str, &str)]) -> String {
    view_text_with_keys(scope, &Values::new(), &Values::new(), keys)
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
    store_with_keys(text, values, defaults, &[])
}

/// [`store`], with `keys` giving each `keys.<action>` line's default
/// chord, so an override equal to it is left out.
pub fn store_with_keys(text: &str, values: &mut Values, defaults: &Values, keys: &[(&str, &str)]) {
    let lines = classify(text.lines());
    // A script shortcut left out of the text is removed: the text lists
    // every one of the values and defaults, so resetting clears them.
    let listed: Vec<&str> = lines
        .iter()
        .flat_map(Line::settings)
        .filter_map(|s| script_name(s.name))
        .collect();
    values.retain(|name, _| script_name(name).is_none_or(|slug| listed.contains(&slug)));
    for line in &lines {
        for s in line.settings() {
            store_one(s, values, defaults, keys);
        }
    }
}

fn store_one(s: &SettingLine, values: &mut Values, defaults: &Values, keys: &[(&str, &str)]) {
    if s.name == SETTINGS_BG {
        values.remove(LEGACY_SETTINGS_BG);
    }
    // A key chord is stored in its canonical form, a script shortcut's
    // chord likewise; an empty script shortcut is removed.
    let value = match s.kind {
        Kind::Keybinding => Chord::canonical(s.value).unwrap_or_else(|| s.value.to_owned()),
        Kind::Script => match ScriptShortcut::parse(s.name, s.value) {
            Some(script) => script.to_value(),
            None => String::new(),
        },
        _ => s.value.to_owned(),
    };
    if value.is_empty() && s.kind == Kind::Script {
        values.remove(s.name);
        return;
    }
    if value == fallback(s.name, defaults, keys) {
        values.remove(s.name);
    } else {
        values.insert(s.name.to_owned(), json_value(s.kind, &value));
    }
}

/// A setting on a line of the settings view, split into its parts.
/// Positions are `char` columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingLine<'a> {
    pub name: &'a str,
    pub kind: Kind,
    /// Where the name starts.
    pub start: usize,
    /// Where the value starts: everything from `start` up to it is the
    /// protected `name: ` part.
    pub value_start: usize,
    /// Where the editable value ends: the end of the line for the last
    /// setting on it, else the end of its text.
    pub end: usize,
    pub value: &'a str,
    /// The column of the line it is in, from 0.
    pub column: usize,
}

impl SettingLine<'_> {
    /// The name, when it is one of the fixed known settings (a
    /// `keys.<action>` name is borrowed from the line instead).
    pub fn known_name(&self) -> Option<&'static str> {
        known_keys().find(|(n, _)| *n == self.name).map(|(n, _)| n)
    }
}

/// How a line of the settings file reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line<'a> {
    /// Anything that is not a setting: text, blank lines, unknown names
    /// and repeats of a setting given above.
    Comment,
    /// One or more settings, side by side.
    Settings(Vec<SettingLine<'a>>),
}

impl<'a> Line<'a> {
    /// The settings on the line, if any.
    pub fn settings(&self) -> &[SettingLine<'a>] {
        match self {
            Line::Comment => &[],
            Line::Settings(settings) => settings,
        }
    }
}

/// The settings of `line`: each `name: value` for a known name or a
/// `keys.<action>` one, at the start of the line or after at least two
/// spaces (a column gap), its value running to the next one.
fn line_settings(line: &str) -> Vec<SettingLine<'_>> {
    let chars: Vec<char> = line.chars().collect();
    let byte: Vec<usize> = line
        .char_indices()
        .map(|(b, _)| b)
        .chain([line.len()])
        .collect();
    let starts: Vec<(usize, &str, Kind)> = (0..chars.len())
        .filter(|&p| p == 0 || (p >= 2 && chars[p - 1] == ' ' && chars[p - 2] == ' '))
        .filter_map(|p| {
            let rest = &line[byte[p]..];
            if let Some(colon) = rest.find(':') {
                let name = &rest[..colon];
                if key_action(name).is_some() {
                    return Some((p, &rest[..name.len()], Kind::Keybinding));
                }
                if script_name(name).is_some() {
                    return Some((p, &rest[..name.len()], Kind::Script));
                }
            }
            known_keys()
                .find(|(name, _)| rest.starts_with(name) && rest[name.len()..].starts_with(':'))
                .map(|(name, kind)| (p, name, kind))
        })
        .collect();
    let first_column = usize::from(starts.first().is_some_and(|(p, ..)| *p > 0));
    starts
        .iter()
        .enumerate()
        .map(|(i, &(start, name, kind))| {
            let colon = start + name.chars().count() + 1;
            let last = i + 1 == starts.len();
            let region_end = starts.get(i + 1).map_or(chars.len(), |s| s.0);
            let spaces = chars[colon..region_end]
                .iter()
                .take_while(|c| **c == ' ')
                .count();
            let value_start = if last || colon + spaces < region_end {
                colon + spaces
            } else {
                // An empty value before another setting: just past `: `.
                (colon + 1).min(region_end)
            };
            let text_end = value_start
                + chars[value_start..region_end]
                    .iter()
                    .rposition(|c| *c != ' ')
                    .map_or(0, |at| at + 1);
            SettingLine {
                name,
                kind,
                start,
                value_start,
                end: if last { chars.len() } else { text_end },
                value: &line[byte[value_start]..byte[text_end]],
                column: first_column + i,
            }
        })
        .collect()
}

/// Classifies every line of a settings file. Only the first appearance
/// of each setting counts; a line with none is a [`Line::Comment`].
pub fn classify<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<Line<'a>> {
    let mut seen: Vec<&str> = Vec::new();
    lines
        .into_iter()
        .map(|line| {
            let settings: Vec<_> = line_settings(line)
                .into_iter()
                .filter(|s| {
                    let first = !seen.contains(&s.name);
                    seen.push(s.name);
                    first
                })
                .collect();
            if settings.is_empty() {
                Line::Comment
            } else {
                Line::Settings(settings)
            }
        })
        .collect()
}

/// Which of a line's `settings` holds column `col` in its value: the
/// last starting before it, if `col` is past its `name: `.
fn holding(settings: &[SettingLine], col: usize) -> Option<usize> {
    let k = settings.iter().rposition(|s| s.start <= col)?;
    (col >= settings[k].value_start).then_some(k)
}

/// `lines` with each run of setting lines that has more than one column
/// aligned: every column as wide as its widest setting, [`COLUMN_GAP`]
/// apart, with no padding after a line's last setting. `cursor`, in a
/// setting's value, keeps its place in it (spaces typed at its end
/// included); its new position is returned.
pub fn align(lines: &[String], cursor: Option<Cursor>) -> (Vec<String>, Option<Cursor>) {
    let parsed: Vec<Vec<SettingLine>> = lines.iter().map(|l| line_settings(l)).collect();
    let mut out: Vec<String> = lines.to_vec();
    let mut new_cursor = cursor;
    let mut i = 0;
    while i < lines.len() {
        let run_end = (i..lines.len())
            .find(|&j| parsed[j].is_empty())
            .unwrap_or(lines.len());
        if run_end == i {
            i += 1;
            continue;
        }
        let run = i..run_end;
        i = run_end;
        let columns = parsed[run.clone()]
            .iter()
            .filter_map(|row| row.last().map(|s| s.column + 1))
            .max()
            .unwrap_or(0);
        if columns < 2 {
            continue;
        }
        // Each row's cells as text, the cursor's keeping what it typed,
        // and the room each takes.
        let mut lengths: Vec<Vec<Option<usize>>> = Vec::new();
        let cells: Vec<Vec<Option<String>>> = run
            .clone()
            .map(|r| {
                let chars: Vec<char> = lines[r].chars().collect();
                let mut row = vec![None; columns];
                let mut room = vec![None; columns];
                let held = cursor
                    .filter(|c| c.line == r)
                    .and_then(|c| holding(&parsed[r], c.col).map(|k| (k, c.col)));
                for (k, s) in parsed[r].iter().enumerate() {
                    let text_end = s.value_start + s.value.chars().count();
                    let end = match held {
                        Some((at, col)) if at == k => text_end.max(col),
                        _ => text_end,
                    };
                    let value: String = chars[s.value_start..end].iter().collect();
                    let text = format!("{}: {value}", s.name);
                    let least = match s.kind {
                        Kind::Font => s.name.chars().count() + 2 + FONT_LINK_COLUMNS,
                        _ => 0,
                    };
                    room[s.column] = Some(text.chars().count().max(least));
                    row[s.column] = Some(text);
                }
                lengths.push(room);
                row
            })
            .collect();
        let widths = crate::table::column_widths(&lengths, 0);
        for (k, r) in run.enumerate() {
            let row = &cells[k];
            let last = row.iter().rposition(Option::is_some).unwrap_or(0);
            let mut line = String::new();
            let mut starts = vec![0; columns];
            for (j, cell) in row.iter().enumerate().take(last + 1) {
                starts[j] = line.chars().count();
                let text = cell.as_deref().unwrap_or("");
                line.push_str(text);
                if j < last {
                    let pad = widths[j] - text.chars().count() + COLUMN_GAP;
                    line.extend(std::iter::repeat_n(' ', pad));
                }
            }
            if let Some(c) = cursor.filter(|c| c.line == r) {
                if let Some(s) = holding(&parsed[r], c.col).map(|k| &parsed[r][k]) {
                    let into = c.col - s.value_start;
                    let col = starts[s.column] + s.name.chars().count() + 2 + into;
                    new_cursor = Some(Cursor { line: r, col });
                }
            }
            out[r] = line;
        }
    }
    (out, new_cursor)
}

/// The texture the map's empty canvas is drawn with, in the theme's
/// colors: patterns in the spirit of old tiled desktop wallpapers, each
/// with enough randomness not to repeat visibly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wallpaper {
    /// One plain color.
    Solid(Fill),
    /// Scattered dots, lines and rings in five colors.
    Stipple,
    /// Woven strands, each square turned its own way.
    Weave,
    /// Scattered bubbles with a highlight.
    Bubbles,
    /// Quarter-circle tiles, each turned at random, joining into
    /// meandering lines.
    Arcs,
    /// Stars of the background color, of many sizes, on a sky of the
    /// text color.
    #[default]
    Starfield,
    /// Dense speckled grains with a few flecks of the selection color.
    Granite,
    /// Television snow with faint scanlines and a few streaks of the info
    /// color.
    Static,
    /// Contour lines of an endless relief map.
    Topo,
    /// Printed-circuit traces, vias and chips.
    Circuit,
    /// A night city seen from above: roofs, lit streets.
    Metropolis,
    /// Arcade-carpet squiggles, triangles and zigzags.
    Arcade,
    /// Interfering ripples from scattered drops.
    Ripples,
    /// Fivefold waves that never repeat.
    Quasicrystal,
    /// Reaction-diffusion labyrinths and spots.
    Turing,
    /// Streams of rising bubbles.
    Fizz,
    /// Double-lined quarter arcs joining into pipes.
    Truchet,
    /// Chips of stone set in a pale floor.
    Terrazzo,
    /// Chevron parquet planks.
    Parquet,
    /// Wind ripples in sand.
    Dunes,
    /// The crackle of old glaze.
    Craquelure,
    /// Veined marble.
    Marble,
    /// Slubby plain-woven linen.
    Linen,
    /// Diamond tread plate.
    Treadplate,
    /// Quadratic residues of the texel's coordinates.
    Residue,
    /// Banded agate: wavy closed rings round a few centres.
    Agate,
    /// Cobblestones: rounded stones in dark mortar.
    Cobbles,
    /// Tartan plaid: crossing bands of the border color.
    Tartan,
    /// Meshing gears with teeth, hubs and axle holes.
    Gears,
    /// Two fine gratings a breath apart, beating into moire rosettes.
    Moire,
    /// Primes as dots on the Ulam spiral.
    Ulam,
    /// A classic damask motif, mirrored each way.
    Damask,
    /// Scrolling vines with leaves and five-petal blossoms.
    Briar,
    /// An ornate radial medallion per tile.
    Mandala,
    /// Mosaic tiles in every one of the theme's base colors.
    Mosaic,
    /// Cut tree faces filling a Voronoi mosaic, rings round each pith.
    Stump,
    /// A perfect winding maze in every block, opened into its neighbours.
    Maze,
    /// Newton's method basins among scattered roots, fractal at their borders.
    Newton,
    /// Noise bent by noise bent by noise, drawn as contours.
    Warp,
    /// Lyapunov exponents of the logistic map, forced in turns.
    Lyapunov,
    /// A mosaic of vibrating-plate figures.
    Chladni,
    /// Bitwise arithmetic of the coordinates.
    Bitfield,
    /// A drafting grid, dotted fine and drawn coarse, with circles,
    /// centre marks and framed parts here and there.
    Blueprint,
    /// A three-to-one twill of indigo warp over pale weft, faded along
    /// worn stretches.
    Denim,
    /// A retro-futurist scene fixed in the world: a striped sun over the
    /// horizon and a perspective grid of neon lines below it.
    Synthwave,
    /// A sparse scatter of dashes in the info color over faint speckle.
    Sprinkles,
    /// Sonar rings in the info tint spreading from scattered sources,
    /// fading with distance.
    Signal,
    /// Glowing shop-sign segments in the info and important tints, with
    /// halos, on a dark ground.
    Neon,
    /// Carbon fiber cloth: a two-by-two twill of glossy dark tows.
    Carbon,
    /// A workshop pegboard: a pale board pierced by a grid of holes.
    Pegboard,
    /// Curtains of light in the sky, wide bands swaying with height,
    /// brightest along their cores.
    Aurora,
    /// A night ground with soft glowing specks drifting in loose swarms.
    Fireflies,
    /// Sparks drifting sideways as they rise, each a warm core in a halo.
    Embers,
    /// A slow warped gradient: an info-tinted sky above a band of
    /// important-colored glow.
    Sunset,
    /// Scattered ornate blossoms: a double ring of eight petals round a
    /// dark heart, with a leaf pair below.
    Posy,
    /// A sparse poppy head, a bright disc round a dark centre on a short
    /// stem, in a pale field.
    Poppies,
    /// Fractal lightning bolts running down through the night sky, a
    /// bright core in a soft glow.
    Storm,
    /// Fractal bolts as dark branching cracks in a pale surface, like
    /// lightning frozen in sand.
    Fulgurite,
}

impl Wallpaper {
    pub const ALL: [Wallpaper; 57] = [
        Wallpaper::Stipple,
        Wallpaper::Weave,
        Wallpaper::Bubbles,
        Wallpaper::Arcs,
        Wallpaper::Starfield,
        Wallpaper::Granite,
        Wallpaper::Static,
        Wallpaper::Topo,
        Wallpaper::Circuit,
        Wallpaper::Metropolis,
        Wallpaper::Arcade,
        Wallpaper::Ripples,
        Wallpaper::Quasicrystal,
        Wallpaper::Turing,
        Wallpaper::Fizz,
        Wallpaper::Truchet,
        Wallpaper::Terrazzo,
        Wallpaper::Parquet,
        Wallpaper::Dunes,
        Wallpaper::Craquelure,
        Wallpaper::Marble,
        Wallpaper::Linen,
        Wallpaper::Treadplate,
        Wallpaper::Residue,
        Wallpaper::Agate,
        Wallpaper::Cobbles,
        Wallpaper::Tartan,
        Wallpaper::Gears,
        Wallpaper::Moire,
        Wallpaper::Ulam,
        Wallpaper::Damask,
        Wallpaper::Briar,
        Wallpaper::Mandala,
        Wallpaper::Mosaic,
        Wallpaper::Stump,
        Wallpaper::Maze,
        Wallpaper::Newton,
        Wallpaper::Warp,
        Wallpaper::Lyapunov,
        Wallpaper::Chladni,
        Wallpaper::Bitfield,
        Wallpaper::Blueprint,
        Wallpaper::Denim,
        Wallpaper::Synthwave,
        Wallpaper::Sprinkles,
        Wallpaper::Signal,
        Wallpaper::Neon,
        Wallpaper::Carbon,
        Wallpaper::Pegboard,
        Wallpaper::Aurora,
        Wallpaper::Fireflies,
        Wallpaper::Embers,
        Wallpaper::Sunset,
        Wallpaper::Posy,
        Wallpaper::Poppies,
        Wallpaper::Storm,
        Wallpaper::Fulgurite,
    ];
    /// The textures' names, in [`Wallpaper::ALL`] order.
    const TEXTURES: [&'static str; 57] = [
        "stipple",
        "weave",
        "bubbles",
        "arcs",
        "starfield",
        "granite",
        "static",
        "topo",
        "circuit",
        "metropolis",
        "arcade",
        "ripples",
        "quasicrystal",
        "turing",
        "fizz",
        "truchet",
        "terrazzo",
        "parquet",
        "dunes",
        "craquelure",
        "marble",
        "linen",
        "treadplate",
        "residue",
        "agate",
        "cobbles",
        "tartan",
        "gears",
        "moire",
        "ulam",
        "damask",
        "briar",
        "mandala",
        "mosaic",
        "stump",
        "maze",
        "newton",
        "warp",
        "lyapunov",
        "chladni",
        "bitfield",
        "blueprint",
        "denim",
        "synthwave",
        "sprinkles",
        "signal",
        "neon",
        "carbon",
        "pegboard",
        "aurora",
        "fireflies",
        "embers",
        "sunset",
        "posy",
        "poppies",
        "storm",
        "fulgurite",
    ];
    /// The textures' categories, in [`Wallpaper::ALL`] order.
    const CATEGORIES: [&'static str; 57] = [
        "Abstract",
        "Artificial",
        "Abstract",
        "Abstract",
        "Natural",
        "Abstract",
        "Abstract",
        "Natural",
        "Artificial",
        "Artificial",
        "Artificial",
        "Abstract",
        "Abstract",
        "Abstract",
        "Natural",
        "Abstract",
        "Artificial",
        "Artificial",
        "Natural",
        "Natural",
        "Natural",
        "Artificial",
        "Artificial",
        "Abstract",
        "Natural",
        "Artificial",
        "Artificial",
        "Artificial",
        "Abstract",
        "Abstract",
        "Natural",
        "Natural",
        "Natural",
        "Abstract",
        "Natural",
        "Abstract",
        "Abstract",
        "Abstract",
        "Abstract",
        "Abstract",
        "Abstract",
        "Artificial",
        "Artificial",
        "Artificial",
        "Artificial",
        "Artificial",
        "Artificial",
        "Artificial",
        "Artificial",
        "Natural",
        "Natural",
        "Natural",
        "Natural",
        "Natural",
        "Natural",
        "Natural",
        "Natural",
    ];
    /// The background picker's columns, in order: the textures'
    /// categories, then [`Wallpaper::COLOR_CATEGORY`].
    pub const CATEGORY_ORDER: [&'static str; 4] = ["Artificial", "Natural", "Abstract", "color"];
    /// The category of the plain colors.
    pub const COLOR_CATEGORY: &'static str = "color";
    /// The values offered in the setting's list: the textures, then the
    /// plainest colors. Any other color's name, or a hex code, can be
    /// typed.
    pub const NAMES: &'static [&'static str] = &[
        "stipple",
        "weave",
        "bubbles",
        "arcs",
        "starfield",
        "granite",
        "static",
        "topo",
        "circuit",
        "metropolis",
        "arcade",
        "ripples",
        "quasicrystal",
        "turing",
        "fizz",
        "truchet",
        "terrazzo",
        "parquet",
        "dunes",
        "craquelure",
        "marble",
        "linen",
        "treadplate",
        "residue",
        "agate",
        "cobbles",
        "tartan",
        "gears",
        "moire",
        "ulam",
        "damask",
        "briar",
        "mandala",
        "mosaic",
        "stump",
        "maze",
        "newton",
        "warp",
        "lyapunov",
        "chladni",
        "bitfield",
        "blueprint",
        "denim",
        "synthwave",
        "sprinkles",
        "signal",
        "neon",
        "carbon",
        "pegboard",
        "aurora",
        "fireflies",
        "embers",
        "sunset",
        "posy",
        "poppies",
        "storm",
        "fulgurite",
        "background",
        "surface",
        "text",
    ];

    /// What kind of background this is, for the picker's columns: a
    /// texture's category, or [`Wallpaper::COLOR_CATEGORY`].
    pub fn category(self) -> &'static str {
        match Self::ALL.iter().position(|w| *w == self) {
            Some(i) => Self::CATEGORIES[i],
            None => Self::COLOR_CATEGORY,
        }
    }

    /// Every color a plain background can be named by: the color
    /// settings, then the canvas colors.
    pub fn color_names() -> impl Iterator<Item = &'static str> {
        COLORS.iter().map(|key| key.name).chain(CANVAS_COLORS)
    }

    pub fn name(self) -> String {
        match self {
            Wallpaper::Solid(Fill::Named(name)) => name.to_owned(),
            Wallpaper::Solid(Fill::Hex(color)) => color.hex(),
            texture => {
                let i = Self::ALL.iter().position(|w| *w == texture).unwrap_or(0);
                Self::TEXTURES[i].to_owned()
            }
        }
    }

    /// A texture's name, a color setting's name or a `#rrggbb` (or
    /// `#rgb`) code; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(i) = Self::TEXTURES.iter().position(|n| *n == text) {
            return Some(Self::ALL[i]);
        }
        let named = COLORS
            .iter()
            .map(|key| key.name)
            .chain(CANVAS_COLORS)
            .find(|name| *name == text);
        if let Some(name) = named {
            return Some(Wallpaper::Solid(Fill::Named(name)));
        }
        // Without its `#`, only a full six-digit code, so words such as
        // "bad" are not colors.
        let hex = text.starts_with('#') || text.len() == 6;
        Color::parse(text)
            .filter(|_| hex)
            .map(|color| Wallpaper::Solid(Fill::Hex(color)))
    }
}

/// A plain background's color: a color setting, by name, or a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Named(&'static str),
    Hex(Color),
}

impl Fill {
    /// The color drawn in `theme`.
    pub fn color(self, theme: &Theme) -> Color {
        match self {
            Fill::Hex(color) => color,
            Fill::Named(name) => {
                let mut theme = *theme;
                let canvas = CANVAS_COLORS.iter().position(|n| *n == name);
                match (COLORS.iter().find(|key| key.name == name), canvas) {
                    (Some(key), _) => *(key.field)(&mut theme),
                    (_, Some(i)) => theme.canvas[i],
                    _ => theme.background,
                }
            }
        }
    }
}

/// How a surface's border is drawn: the shape of its corners and any
/// ornament on them. Each of the app's three surfaces — the map's notes,
/// groups, and the chrome (panels, menus, dialogs, scrollbars) — has its
/// own, from the `note_border`, `group_border` and `chrome_border`
/// settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderTheme {
    /// Corners cut back to arcs (the default).
    #[default]
    Rounded,
    /// Plain square corners.
    Square,
    /// A doubled line with finials on the corners.
    Ornate,
}

impl BorderTheme {
    /// Every theme, in [`BorderTheme::NAMES`] order.
    pub const ALL: [BorderTheme; 3] = [Self::Rounded, Self::Square, Self::Ornate];

    /// The themes' names, as stored in a setting and offered in the
    /// settings view's list.
    pub const NAMES: &'static [&'static str] = &["rounded", "square", "ornate"];

    /// The theme's name, as stored in a setting.
    pub fn name(self) -> &'static str {
        Self::NAMES[Self::ALL.iter().position(|t| *t == self).unwrap_or(0)]
    }

    /// Parses a theme's name; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        Self::NAMES
            .iter()
            .position(|n| *n == text)
            .map(|i| Self::ALL[i])
    }
}

impl std::fmt::Display for BorderTheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The border themes of the app's three surfaces: the map's notes,
/// groups, and the chrome (panels, menus, dialogs, scrollbars).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderThemes {
    pub notes: BorderTheme,
    pub groups: BorderTheme,
    pub chrome: BorderTheme,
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

/// What is drawn outside the note's frame in focus mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusBg {
    /// The theme's surface color.
    #[default]
    Surface,
    /// The canvas wallpaper, as on the map.
    Wallpaper,
}

impl FocusBg {
    /// The values offered in the setting's list.
    pub const NAMES: &'static [&'static str] = &["surface", "wallpaper"];

    /// The value's name in the file.
    pub fn name(self) -> &'static str {
        match self {
            FocusBg::Surface => "surface",
            FocusBg::Wallpaper => "wallpaper",
        }
    }

    /// The value a saved name reads as; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "surface" => Some(FocusBg::Surface),
            "wallpaper" => Some(FocusBg::Wallpaper),
            _ => None,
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
    /// Dim the focused editor's paragraphs other than the cursor's.
    pub dim_others: bool,
    /// Edit with vim keys, starting in normal mode.
    pub vim: bool,
    /// Show the hint and help in the right panel while it has no
    /// sections.
    pub panel_help: bool,
    /// The texture the map is drawn on.
    pub wallpaper: Wallpaper,
    /// What focus mode draws outside the note's frame.
    pub focus_bg: FocusBg,
    /// Thickness of borders and info lines, in pixels before scaling.
    pub border_width: f32,
    /// The border style of the map's notes, groups and the chrome
    /// (panels, menus, dialogs, scrollbars).
    pub borders: BorderThemes,
    /// The map's notes' width at full size, in percent of the window's.
    pub note_width: f32,
    /// The most a map note is tall at full size, in percent of the
    /// window's height; taller notes scroll.
    pub note_height: f32,
    /// How many sections the right panel shows in full; more are shown
    /// as titlebars only.
    pub max_visible_sections: usize,
    /// Draw with the GPU instead of the CPU. The frontend reads this once
    /// at start; a change takes a restart.
    pub gpu_rendering: bool,
    /// Key chord overrides (`keys.<action>` settings): the chord that
    /// runs each command instead of its default.
    pub keys: KeyBindings,
    /// Script shortcuts (`script.<name>` settings): the chord that runs
    /// each command line, after the command keys.
    pub scripts: Scripts,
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
            vim: true,
            panel_help: false,
            wallpaper: Wallpaper::default(),
            focus_bg: FocusBg::default(),
            border_width: 2.0,
            borders: BorderThemes::default(),
            note_width: 30.0,
            note_height: 80.0,
            max_visible_sections: 3,
            gpu_rendering: false,
            keys: KeyBindings::default(),
            scripts: Scripts::default(),
            theme: Theme::default(),
        }
    }
}

impl Settings {
    /// The settings a notes file's `settings` object asks for, over the
    /// user's `defaults`.
    pub fn from_values(values: &Values, defaults: &Values) -> Settings {
        let mut settings = Settings::parse(
            &view_text(Scope::File, values, defaults),
            &Settings::default(),
        );
        // The keys and script lines are not part of that text; take them
        // from the values directly, the file's over the user's defaults'.
        let mut keys = KeyBindings::from_values(defaults);
        for (action, chord) in KeyBindings::from_values(values).iter() {
            keys.set(action, chord);
        }
        settings.keys = keys;
        settings.scripts = Scripts::over(values, defaults);
        settings
    }

    /// Reads settings from `text`, starting from `base`: settings that are
    /// missing or invalid keep `base`'s value, so a half typed value never
    /// resets anything.
    pub fn parse(text: &str, base: &Settings) -> Settings {
        let mut settings = base.clone();
        let lines = classify(text.lines());
        for s in lines.iter().flat_map(Line::settings) {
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
                VIM => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.vim = on;
                    }
                }
                PANEL_HELP => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.panel_help = on;
                    }
                }
                SETTINGS_BG => {
                    if let Some(wallpaper) = Wallpaper::parse(value) {
                        settings.wallpaper = wallpaper;
                    }
                }
                FOCUS_BG => {
                    if let Some(focus_bg) = FocusBg::parse(value) {
                        settings.focus_bg = focus_bg;
                    }
                }
                BORDER_WIDTH => {
                    let width = value.parse::<f32>().ok();
                    if let Some(width) = width.filter(|w| BORDER_WIDTH_RANGE.contains(w)) {
                        settings.border_width = width;
                    }
                }
                NOTE_BORDER => {
                    if let Some(theme) = BorderTheme::parse(value) {
                        settings.borders.notes = theme;
                    }
                }
                GROUP_BORDER => {
                    if let Some(theme) = BorderTheme::parse(value) {
                        settings.borders.groups = theme;
                    }
                }
                CHROME_BORDER => {
                    if let Some(theme) = BorderTheme::parse(value) {
                        settings.borders.chrome = theme;
                    }
                }
                NOTE_WIDTH | NOTE_HEIGHT => {
                    let size = value.parse::<f32>().ok();
                    if let Some(size) = size.filter(|s| NOTE_SIZE_RANGE.contains(s)) {
                        match s.name {
                            NOTE_WIDTH => settings.note_width = size,
                            _ => settings.note_height = size,
                        }
                    }
                }
                MAX_VISIBLE_SECTIONS => {
                    if let Some(n) = value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| VISIBLE_SECTIONS_RANGE.contains(n))
                    {
                        settings.max_visible_sections = n;
                    }
                }
                name if key_action(name).is_some() => {
                    // An invalid chord keeps the previous binding.
                    settings
                        .keys
                        .set(key_action(name).unwrap_or_default(), value);
                }
                name => {
                    let key = COLORS.iter().find(|key| key.name == name);
                    let canvas = CANVAS_COLORS.iter().position(|n| *n == name);
                    match (key, canvas, Color::parse(value)) {
                        (Some(key), _, Some(color)) => *(key.field)(&mut settings.theme) = color,
                        (_, Some(i), Some(color)) => settings.theme.canvas[i] = color,
                        _ => {}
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

    /// The editable value of every typed setting, as (line, columns), in
    /// reading order.
    pub fn fields(&self) -> Vec<(usize, Range<usize>)> {
        self.lines()
            .iter()
            .enumerate()
            .flat_map(|(i, line)| {
                line.settings()
                    .iter()
                    .filter(|s| s.kind.is_typed())
                    .map(move |s| (i, s.value_start..s.end))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The field holding `pos`, if any: its value, or past its end into
    /// spaces typed after it, short of the next setting's gap.
    pub fn field_at(&self, pos: Cursor) -> Option<Range<usize>> {
        self.held(pos).map(|(_, range)| range)
    }

    /// The field holding `pos` (see [`Self::field_at`]) and its index
    /// among [`Self::fields`].
    fn held(&self, pos: Cursor) -> Option<(usize, Range<usize>)> {
        let lines = self.lines();
        let settings = lines.get(pos.line)?.settings();
        let k = holding(settings, pos.col)?;
        let s = settings[k];
        let limit = settings
            .get(k + 1)
            .map_or(usize::MAX, |next| next.start.saturating_sub(2));
        if !s.kind.is_typed() || pos.col > limit {
            return None;
        }
        let index = self
            .fields()
            .iter()
            .position(|(l, r)| *l == pos.line && r.start == s.value_start)?;
        Some((index, s.value_start..s.end.max(pos.col)))
    }

    /// The field on `pos`'s line nearest to it, if the line has any.
    fn nearest_field(&self, pos: Cursor) -> Option<Range<usize>> {
        let distance = |r: &Range<usize>| {
            if pos.col < r.start {
                r.start - pos.col
            } else {
                pos.col.saturating_sub(r.end)
            }
        };
        self.fields()
            .into_iter()
            .filter(|(l, _)| *l == pos.line)
            .map(|(_, range)| range)
            .min_by_key(distance)
    }

    /// Where the cursor's field is among [`Self::fields`].
    fn field_index(&self) -> Option<usize> {
        self.held(self.buffer.cursor()).map(|(index, _)| index)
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

    /// Moves to the end of the nearest field on the nearest line above
    /// (`up`) or below with one: the same column where there is one.
    fn jump_vertical(&mut self, up: bool) {
        let fields = self.fields();
        let Some(index) = self.field_index() else {
            return;
        };
        let (line, ref here) = fields[index];
        let target = fields
            .iter()
            .filter(|(l, _)| if up { *l < line } else { *l > line })
            .min_by_key(|(l, r)| (l.abs_diff(line), r.start.abs_diff(here.start)));
        if let Some((line, range)) = target {
            self.buffer.set_cursor(Cursor {
                line: *line,
                col: range.end,
            });
        }
    }

    pub fn apply(&mut self, command: EditCommand) {
        let cursor = self.buffer.cursor();
        let Cursor { line, col } = cursor;
        let Some(field) = self.field_at(cursor) else {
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
            EditCommand::Backspace | EditCommand::Delete => {
                self.buffer.apply_and(command, realign);
            }
            EditCommand::Move(Motion::Up) => self.jump_vertical(true),
            EditCommand::Move(Motion::Down) => self.jump_vertical(false),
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
                // Undo and redo can land anywhere; moves stay put.
                let now = self.buffer.cursor();
                match self.field_at(now).or_else(|| self.nearest_field(now)) {
                    Some(field)
                        if now.line != line || !(field.start..=field.end).contains(&col) =>
                    {
                        self.clamp(&field, now.line)
                    }
                    _ => self.clamp(&field, line),
                }
            }
        }
    }

    /// Inserts the first line of `text` into the cursor's field.
    pub fn insert(&mut self, text: &str) {
        if self.field_at(self.buffer.cursor()).is_some() {
            let first = text.lines().next().unwrap_or("");
            self.buffer.insert_and(first, realign);
        }
    }

    /// Moves the cursor to `pos` (a click), or extends the selection to it
    /// (a drag), kept inside a field: for a click, the one nearest `pos`
    /// on its line. Returns false for a click on a line with no field.
    pub fn move_to(&mut self, pos: Cursor, select: bool) -> bool {
        let here = self.buffer.cursor();
        let (line, field) = if select {
            (here.line, self.field_at(here))
        } else {
            (pos.line, self.nearest_field(pos))
        };
        let Some(field) = field else {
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
        let Some(field) = self.nearest_field(pos) else {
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
        let found = self.lines().iter().enumerate().find_map(|(i, line)| {
            line.settings()
                .iter()
                .find(|s| s.name == name)
                .map(|s| (i, s.value_start..s.end))
        });
        let Some((line, range)) = found else {
            return false;
        };
        let cursor = self.buffer.cursor();
        let mut lines = self.buffer.lines().to_vec();
        let chars: Vec<char> = lines[line].chars().collect();
        let before: String = chars[..range.start].iter().collect();
        let after: String = chars[range.end..].iter().collect();
        lines[line] = before + value + &after;
        let (lines, _) = align(&lines, None);
        self.buffer = TextBuffer::from_lines(lines);
        self.buffer.set_cursor(cursor);
        if let Some(field) = self.nearest_field(cursor) {
            self.clamp(&field, cursor.line);
        }
        true
    }
}

/// Realigns the settings in `buffer`'s columns after an edit, keeping the
/// cursor in its value.
fn realign(buffer: &mut TextBuffer) {
    let (lines, cursor) = align(buffer.lines(), Some(buffer.cursor()));
    for (i, line) in lines.into_iter().enumerate() {
        if buffer.line(i) != line {
            buffer.set_line(i, line);
        }
    }
    if let Some(cursor) = cursor {
        buffer.set_cursor(cursor);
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
        for (name, _) in known_keys() {
            assert!(text.contains(&format!("{name}: ")), "{name} missing");
        }
        assert!(text.contains("info_style: italic\n"));
        let lines = classify(text.lines());
        let all: Vec<_> = lines.iter().flat_map(Line::settings).collect();
        assert_eq!(all.len(), known_keys().count(), "each once");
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
        let s = lines[1].settings()[0];
        assert_eq!((s.value, s.value_start), ("2", 11));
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
            .map(|l| l.settings().len())
            .sum::<usize>();
        assert_eq!(settings, known_keys().count());
        assert!(!text.contains('$'));
        // A comment line that read as a setting would hide the real one.
        for line in text.lines().filter(|l| line_settings(l).is_empty()) {
            let first = line.split(':').next().unwrap_or_default();
            assert!(kind_of(first).is_none(), "comment line {line:?}");
        }
    }

    #[test]
    fn every_texture_has_a_picker_category_and_solids_are_colors() {
        for (wallpaper, category) in Wallpaper::ALL.into_iter().zip(Wallpaper::CATEGORIES) {
            assert_eq!(wallpaper.category(), category);
            assert!(Wallpaper::CATEGORY_ORDER.contains(&category), "{category}");
        }
        assert_eq!(
            Wallpaper::Solid(Fill::Named("text")).category(),
            Wallpaper::COLOR_CATEGORY
        );
        assert_eq!(
            Wallpaper::CATEGORY_ORDER.last(),
            Some(&Wallpaper::COLOR_CATEGORY)
        );
        let colors: Vec<_> = Wallpaper::color_names().collect();
        assert!(colors.contains(&"info"));
        assert!(colors.contains(&"color_1"));
    }

    #[test]
    fn a_choice_setting_cycles_through_its_names_by_click() {
        let kind = kind_of(SETTINGS_BG).unwrap();
        assert_eq!(kind.next("stipple").as_deref(), Some("weave"));
        assert_eq!(kind.next("arcs").as_deref(), Some("starfield"));
        assert_eq!(kind.next("static").as_deref(), Some("topo"));
        assert_eq!(kind.next("bitfield").as_deref(), Some("blueprint"));
        assert_eq!(kind.next("fulgurite").as_deref(), Some("background"));
        assert_eq!(kind.next("text").as_deref(), Some("stipple"), "round again");
        assert_eq!(kind.next("junk").as_deref(), Some("stipple"));
        assert_eq!(Kind::Bool.next("true").as_deref(), Some("false"));
        assert_eq!(Kind::Number.next("3"), None);
        for wallpaper in Wallpaper::ALL {
            assert_eq!(Wallpaper::parse(&wallpaper.name()), Some(wallpaper));
        }
        for name in Wallpaper::NAMES {
            assert!(Wallpaper::parse(name).is_some(), "{name} does not parse");
        }
        let mut values = Values::new();
        values.insert(SETTINGS_BG.into(), "weave".into());
        let settings = Settings::from_values(&values, &Values::new());
        assert_eq!(settings.wallpaper, Wallpaper::Weave);
        values.insert(SETTINGS_BG.into(), "plaid".into());
        let settings = Settings::from_values(&values, &Values::new());
        assert_eq!(
            settings.wallpaper,
            Wallpaper::default(),
            "unknown names are ignored"
        );
        assert_eq!(Wallpaper::default(), Wallpaper::Starfield);
        for dropped in ["sandstone", "stone"] {
            values.insert(SETTINGS_BG.into(), dropped.into());
            let settings = Settings::from_values(&values, &Values::new());
            assert_eq!(settings.wallpaper, Wallpaper::Starfield, "a dropped one");
        }
    }

    #[test]
    fn every_texture_category_but_colors_has_the_same_number_of_wallpapers() {
        let mut counts: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        for wallpaper in Wallpaper::ALL {
            *counts.entry(wallpaper.category()).or_default() += 1;
        }
        assert!(!counts.contains_key(Wallpaper::COLOR_CATEGORY));
        let (first, count) = counts.iter().next().unwrap();
        for (category, n) in &counts {
            assert_eq!(n, count, "{category} has {n}, {first} has {count}");
        }
    }

    #[test]
    fn the_map_background_can_be_a_color_by_name_or_code() {
        let theme = Theme::default();
        let solid = |text: &str| match Wallpaper::parse(text) {
            Some(Wallpaper::Solid(fill)) => Some(fill.color(&theme)),
            _ => None,
        };
        assert_eq!(solid("surface"), Some(theme.surface));
        assert_eq!(solid(" text "), Some(theme.text));
        assert_eq!(solid("important"), Some(theme.important), "any color");
        assert_eq!(solid("color_2"), Some(theme.canvas[1]));
        assert_eq!(solid("#102030"), Some(Color(0x102030)));
        assert_eq!(solid("102030"), Some(Color(0x102030)));
        assert_eq!(solid("#abc"), Some(Color(0xaabbcc)));
        assert_eq!(Wallpaper::parse("bad"), None, "a word, not a code");
        for text in ["surface", "#102030"] {
            assert_eq!(
                Wallpaper::parse(text).map(Wallpaper::name).as_deref(),
                Some(text)
            );
        }
        // The list offers only the plainest colors.
        let colors: Vec<_> = Wallpaper::NAMES
            .iter()
            .filter(|n| matches!(Wallpaper::parse(n), Some(Wallpaper::Solid(_))))
            .collect();
        assert_eq!(colors, [&"background", &"surface", &"text"]);
    }

    #[test]
    fn the_map_background_was_once_called_wallpaper() {
        let mut values = Values::new();
        values.insert(LEGACY_SETTINGS_BG.into(), "weave".into());
        let settings = Settings::from_values(&values, &Values::new());
        assert_eq!(settings.wallpaper, Wallpaper::Weave);
        let text = view_text(Scope::File, &values, &Values::new());
        assert!(text.contains("settings_bg: weave"));
        store(&text.replace("weave", "arcs"), &mut values, &Values::new());
        assert_eq!(values.get(SETTINGS_BG), Some(&Value::from("arcs")));
        assert!(!values.contains_key(LEGACY_SETTINGS_BG), "renamed");
    }

    #[test]
    fn focus_bg_is_a_surface_or_wallpaper_choice_defaulting_to_surface() {
        let kind = kind_of(FOCUS_BG).unwrap();
        assert_eq!(kind, Kind::Choice(FocusBg::NAMES));
        assert!(!kind.is_typed(), "a click picks it");
        assert_eq!(kind.next("surface").as_deref(), Some("wallpaper"));
        assert_eq!(
            kind.next("wallpaper").as_deref(),
            Some("surface"),
            "round again"
        );
        assert_eq!(kind.next("junk").as_deref(), Some("surface"));
        assert_eq!(Settings::default().focus_bg, FocusBg::Surface);
        assert_eq!(FocusBg::parse("surface"), Some(FocusBg::Surface));
        assert_eq!(FocusBg::parse(" wallpaper "), Some(FocusBg::Wallpaper));
        assert_eq!(FocusBg::parse("junk"), None);
        let mut values = Values::new();
        values.insert(FOCUS_BG.into(), "wallpaper".into());
        assert_eq!(
            Settings::from_values(&values, &Values::new()).focus_bg,
            FocusBg::Wallpaper
        );
        values.insert(FOCUS_BG.into(), "junk".into());
        assert_eq!(
            Settings::from_values(&values, &Values::new()).focus_bg,
            FocusBg::Surface,
            "unknown names are ignored"
        );
        let text = view_text(Scope::File, &Values::new(), &Values::new());
        assert!(text.contains("focus_bg: surface"), "{text}");
        let mut stored = Values::new();
        store(
            &text.replace("focus_bg: surface", "focus_bg: wallpaper"),
            &mut stored,
            &Values::new(),
        );
        assert_eq!(stored.get(FOCUS_BG), Some(&Value::from("wallpaper")));
        store(&text, &mut stored, &Values::new());
        assert!(!stored.contains_key(FOCUS_BG), "the default is left out");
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
        assert!(text.contains("\nfont_size: 20 "));
        assert!(text.contains("\ndim_others: false "), "{text}");
        assert!(text.contains("info_size: 12.5\n"));
        assert!(text.contains("\nfont:  "), "a default");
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
        let mut text = SettingsText::new(&default_settings(Scope::File));
        text.set_value(FONT_SIZE, "13.5");
        text.set_value(DIM_OTHERS, "false");
        text.set_value(FONT, "Hack");
        text.set_value(INFO_SIZE, "1x");
        let text = text.text();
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
    fn max_visible_sections_is_one_to_ten_with_default_three() {
        let base = Settings::default();
        assert_eq!(base.max_visible_sections, 3, "built-in default");
        let n = |v: &str| {
            Settings::parse(&format!("max_visible_sections: {v}"), &base).max_visible_sections
        };
        assert_eq!(n("5"), 5);
        assert_eq!(n("1"), 1);
        assert_eq!(n("0"), 3, "too few: kept");
        assert_eq!(n("11"), 3, "too many: kept");
        assert!(view_text(Scope::File, &Values::new(), &Values::new())
            .contains("max_visible_sections: 3"));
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
    fn border_themes_parse_and_display_round_trip() {
        assert_eq!(BorderTheme::default(), BorderTheme::Rounded);
        for theme in BorderTheme::ALL {
            assert_eq!(BorderTheme::parse(theme.name()), Some(theme));
            assert_eq!(BorderTheme::parse(&theme.to_string()), Some(theme));
        }
        assert_eq!(BorderTheme::parse(" spiffy "), None);
        assert_eq!(BorderTheme::parse(""), None);
        assert_eq!(BorderTheme::NAMES.len(), BorderTheme::ALL.len());
    }

    #[test]
    fn the_border_theme_settings_default_to_rounded_and_round_trip() {
        let base = Settings::default();
        assert_eq!(
            base.borders,
            BorderThemes {
                notes: BorderTheme::Rounded,
                groups: BorderTheme::Rounded,
                chrome: BorderTheme::Rounded,
            }
        );
        // The settings view shows the built-in defaults.
        let text = default_settings(Scope::File);
        assert!(text.contains("\nnote_border: rounded"));
        assert!(text.contains("group_border: rounded"));
        assert!(text.contains("chrome_border: rounded"));
        assert_eq!(kind_of(NOTE_BORDER), Some(Kind::Choice(BorderTheme::NAMES)));
        assert!(
            !kind_of(GROUP_BORDER).unwrap().is_typed(),
            "clicked, not typed"
        );

        // Parsing each surface's setting, and keeping the old on junk.
        let set = Settings::parse("note_border: square\ngroup_border: ornate", &base);
        assert_eq!(set.borders.notes, BorderTheme::Square);
        assert_eq!(set.borders.groups, BorderTheme::Ornate);
        assert_eq!(set.borders.chrome, BorderTheme::Rounded, "untouched");
        let junk = Settings::parse("chrome_border: curly", &base);
        assert_eq!(junk.borders.chrome, BorderTheme::Rounded, "kept");

        // A value that differs from the default is stored; at the
        // default it is left out, as with every setting.
        let mut values = Values::new();
        let edited = text
            .replace("note_border: rounded", "note_border: ornate")
            .replace("chrome_border: rounded", "chrome_border: square");
        store(&edited, &mut values, &Values::new());
        assert_eq!(values.get(NOTE_BORDER), Some(&Value::from("ornate")));
        assert_eq!(values.get(CHROME_BORDER), Some(&Value::from("square")));
        assert!(
            !values.contains_key(GROUP_BORDER),
            "still the default: left out"
        );
        let parsed = Settings::from_values(&values, &Values::new());
        assert_eq!(parsed.borders.notes, BorderTheme::Ornate);
        assert_eq!(parsed.borders.chrome, BorderTheme::Square);
        store(&text, &mut values, &Values::new());
        assert!(values.is_empty(), "back to the defaults: {values:?}");
    }

    #[test]
    fn map_note_sizes_are_ten_to_a_hundred_percent() {
        let base = Settings::default();
        assert_eq!((base.note_width, base.note_height), (30.0, 80.0));
        let parse = |text: &str| Settings::parse(text, &base);
        let set = parse("note_width: 45\nnote_height: 60");
        assert_eq!((set.note_width, set.note_height), (45.0, 60.0));
        let wild = parse("note_width: 5\nnote_height: 120");
        assert_eq!((wild.note_width, wild.note_height), (30.0, 80.0), "kept");
        let text = default_settings(Scope::File);
        assert!(text.contains("note_width: 30") && text.contains("note_height: 80"));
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
        assert!(!Kind::Choice(Wallpaper::NAMES).is_typed());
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

    #[test]
    fn settings_side_by_side_are_aligned_in_columns() {
        let text = default_settings(Scope::File);
        let row = |name: &str| text.lines().find(|l| l.contains(name)).unwrap().to_owned();
        let at = |line: &str, name: &str| line.find(name).unwrap();
        let (fonts, sizes) = (row("info_font:"), row("info_size:"));
        assert!(fonts.starts_with("font: "));
        assert_eq!(at(&fonts, "info_font:"), at(&sizes, "info_size:"));
        assert_eq!(
            at(&row("info_style:"), "info_style:"),
            at(&sizes, "info_size:")
        );
        assert_eq!(
            at(&fonts, "info_font:"),
            "font: ".len() + FONT_LINK_COLUMNS + COLUMN_GAP,
            "room for a font link"
        );
        let colors = row("color_1:");
        assert!(colors.starts_with("background: #ffffff"));
        let settings = parse(&text);
        assert_eq!(settings, Settings::default());
        let line = classify([colors.as_str()]);
        let cells = line[0].settings();
        assert_eq!((cells[0].column, cells[1].column), (0, 1));
        assert_eq!(cells[0].value, "#ffffff");
        assert_eq!(cells[0].end, "background: #ffffff".len());
        assert_eq!(cells[1].end, colors.len());
        assert_eq!(parse("color_3: #010203").theme.canvas[2], Color(0x010203));
        let theme = Theme::default();
        assert_eq!(theme.canvas_color("1"), Some(theme.canvas[0]));
        assert_eq!(theme.canvas_color("6"), Some(theme.canvas[5]));
        assert_eq!(theme.canvas_color("#102030"), Some(Color(0x102030)));
        assert_eq!(theme.canvas_color("7"), None);
        assert_eq!(theme.canvas_color("123"), None, "not a preset nor #hex");
    }

    #[test]
    fn typing_in_a_column_realigns_the_columns_after_it() {
        let mut text = SettingsText::new(&default_settings(Scope::File));
        let line = text
            .buffer()
            .lines()
            .iter()
            .position(|l| l.starts_with("background:"))
            .unwrap();
        assert!(text.move_to(Cursor { line, col: 19 }, false));
        text.insert("abc");
        let row = text.buffer().line(line).to_owned();
        assert!(
            row.starts_with("background: #ffffffabc        color_1:"),
            "{row:?}"
        );
        let below = text.buffer().line(line + 1).to_owned();
        assert_eq!(below.find("color_2:"), row.find("color_1:"), "{below:?}");
        assert_eq!(cursor(&text), Cursor { line, col: 22 });
        // Up and down keep to the column; Enter goes on in reading order.
        text.apply(EditCommand::Move(Motion::Down));
        assert_eq!(
            cursor(&text),
            Cursor {
                line: line + 1,
                col: "surface: #f3f3f1".len()
            }
        );
        text.apply(EditCommand::Newline);
        let col = text.buffer().line(line + 1).len();
        assert_eq!(
            cursor(&text),
            Cursor {
                line: line + 1,
                col
            },
            "color_2"
        );
        text.apply(EditCommand::Move(Motion::Up));
        assert_eq!(cursor(&text).line, line);
        assert_eq!(cursor(&text).col, text.buffer().line(line).len(), "color_1");
        // A trailing space typed in the first column is kept while typing.
        assert!(text.move_to(Cursor { line, col: 22 }, false));
        text.insert(" ");
        assert_eq!(cursor(&text), Cursor { line, col: 23 });
        let row = text.buffer().line(line).to_owned();
        assert!(
            row.starts_with("background: #ffffffabc         color_1:"),
            "{row:?}"
        );
        // Undo takes the space back, alignment and all.
        text.apply(EditCommand::Undo);
        let (row, below) = (text.buffer().line(line), text.buffer().line(line + 1));
        assert!(
            row.starts_with("background: #ffffffabc        color_1:"),
            "{row:?}"
        );
        assert_eq!(row.find("color_1:"), below.find("color_2:"));
    }

    #[test]
    fn chords_parse_in_any_case_and_order_and_write_canonically() {
        let chord = Chord::parse("ctrl+alt+s").unwrap();
        assert_eq!(chord.to_string(), "Ctrl+Alt+S");
        assert_eq!(
            Chord::parse("  CTRL+SHIFT+P ")
                .map(|c| c.to_string())
                .as_deref(),
            Some("Ctrl+Shift+P")
        );
        assert_eq!(
            Chord::parse("F1").map(|c| c.to_string()).as_deref(),
            Some("F1")
        );
        assert_eq!(
            Chord::parse("shift+f12").map(|c| c.to_string()).as_deref(),
            Some("Shift+F12")
        );
        assert_eq!(
            Chord::parse("Ctrl+,").map(|c| c.to_string()).as_deref(),
            Some("Ctrl+,")
        );
        assert_eq!(
            Chord::parse("Ctrl++").map(|c| c.to_string()).as_deref(),
            Some("Ctrl++")
        );
        assert_eq!(
            Chord::parse("ctrl+space").map(|c| c.to_string()).as_deref(),
            Some("Ctrl+Space")
        );
        assert_eq!(
            Chord::parse("super+z").map(|c| c.to_string()).as_deref(),
            Some("Meta+Z")
        );
        assert_eq!(
            Chord::canonical("control+option+x").as_deref(),
            Some("Ctrl+Alt+X")
        );
    }

    #[test]
    fn invalid_chords_are_rejected() {
        for text in [
            "",
            "   ",
            "a",
            "+",
            "ctrl",
            "ctrl+",
            "ctrl+banana",
            "ctrl+alt",
            "hyper+k",
            "ctrl+\u{1b}",
        ] {
            assert_eq!(Chord::parse(text), None, "{text:?}");
        }
        assert_eq!(
            Chord::parse("escape").map(|c| c.to_string()).as_deref(),
            Some("Escape")
        );
    }

    #[test]
    fn keys_settings_are_keybindings_and_recognized_on_lines() {
        assert_eq!(key_action("keys.help"), Some("help"));
        assert_eq!(key_action("keys.new_note"), Some("new_note"));
        assert_eq!(key_action("keys."), None);
        assert_eq!(key_action("keys.Help"), None, "the slug is lowercase");
        assert_eq!(key_action("keys.a b"), None);
        assert_eq!(key_action("keys"), None);
        assert_eq!(key_action("font_size"), None);
        assert_eq!(kind_of("keys.help"), Some(Kind::Keybinding));
        assert!(!Kind::Keybinding.is_typed(), "set by pressing keys");
        assert_eq!(Kind::Keybinding.next("Ctrl+N"), None);
        let lines = classify(["keys.help: F1", "keys.map: ctrl+m", "unknown: 1"]);
        let first = &lines[0].settings()[0];
        assert_eq!(
            (first.name, first.kind, first.value),
            ("keys.help", Kind::Keybinding, "F1")
        );
        assert_eq!(first.known_name(), None);
        assert_eq!(lines[1].settings()[0].value, "ctrl+m");
        assert_eq!(lines[2], Line::Comment);
        assert_eq!(kind_of("font_size"), Some(Kind::Number));
    }

    #[test]
    fn the_view_lists_keys_lines_with_their_defaults_and_overrides() {
        let keys = [("help", "F1"), ("map", "Ctrl+M"), ("settings", "Ctrl+,")];
        let values: Values =
            serde_json::from_value(serde_json::json!({"keys.map": "ctrl+b"})).unwrap();
        let text = view_text_with_keys(Scope::File, &values, &Values::new(), &keys);
        assert!(text.contains("keys.help: F1"), "{text}");
        assert!(
            text.contains("keys.map: Ctrl+B"),
            "the override, canonicalized: {text}"
        );
        assert!(text.contains("keys.settings: Ctrl+,"), "{text}");
        assert!(default_settings_with_keys(Scope::File, &keys).contains("keys.help: F1"));
        assert!(
            !default_settings(Scope::File).contains("keys."),
            "no keys without actions"
        );
    }

    #[test]
    fn keys_round_trip_through_the_settings_text_view() {
        let keys = [("help", "F1"), ("map", "Ctrl+M")];
        let mut values = Values::new();
        let text = view_text_with_keys(Scope::File, &Values::new(), &Values::new(), &keys);
        // Storing the untouched view keeps no keys: they are all default.
        store_with_keys(&text, &mut values, &Values::new(), &keys);
        assert!(!values.contains_key("keys.help"), "{values:?}");
        // An override is kept, canonicalized.
        let changed = text.replace("keys.help: F1", "keys.help: ctrl+f1");
        store_with_keys(&changed, &mut values, &Values::new(), &keys);
        assert_eq!(values.get("keys.help"), Some(&Value::from("Ctrl+F1")));
        // Setting it back to the default removes it.
        let back = changed.replace("keys.help: ctrl+f1", "keys.help: F1");
        store_with_keys(&back, &mut values, &Values::new(), &keys);
        assert!(!values.contains_key("keys.help"), "{values:?}");
        // A non-chord value is stored as typed, and ignored when read.
        let junk = text.replace("keys.map: Ctrl+M", "keys.map: banana");
        store_with_keys(&junk, &mut values, &Values::new(), &keys);
        assert_eq!(values.get("keys.map"), Some(&Value::from("banana")));
        let settings = Settings::parse(&junk, &Settings::default());
        assert_eq!(settings.keys.get("map"), None, "invalid: not a binding");
    }

    #[test]
    fn settings_read_key_overrides_and_invalid_ones_keep_the_previous() {
        let base = Settings::default();
        let settings = Settings::parse("keys.help: ctrl+h\nkeys.map: nope", &base);
        assert_eq!(settings.keys.get("help"), Some("Ctrl+H"));
        assert_eq!(settings.keys.get("map"), None, "invalid: kept unset");
        let with_base = Settings {
            keys: {
                let mut k = KeyBindings::default();
                k.set("map", "Ctrl+B");
                k
            },
            ..Settings::default()
        };
        let settings = Settings::parse("keys.map: nope", &with_base);
        assert_eq!(
            settings.keys.get("map"),
            Some("Ctrl+B"),
            "invalid keeps base"
        );
    }

    #[test]
    fn from_values_takes_key_overrides_from_the_file_over_the_defaults() {
        let defaults: Values =
            serde_json::from_value(serde_json::json!({"keys.help": "f2"})).unwrap();
        let file: Values =
            serde_json::from_value(serde_json::json!({"keys.map": "ctrl+b"})).unwrap();
        let settings = Settings::from_values(&file, &defaults);
        assert_eq!(settings.keys.get("help"), Some("F2"), "the user's default");
        assert_eq!(settings.keys.get("map"), Some("Ctrl+B"), "the file's own");
        let both: Values = serde_json::from_value(serde_json::json!({"keys.help": "f3"})).unwrap();
        let settings = Settings::from_values(&both, &defaults);
        assert_eq!(settings.keys.get("help"), Some("F3"), "the file's own wins");
        assert_eq!(key_chord(&both, "help").as_deref(), Some("F3"));
        assert_eq!(key_chord(&both, "map"), None);
    }

    #[test]
    fn script_shortcut_values_parse_and_write_canonically() {
        let script = ScriptShortcut::parse("backup", "ctrl+alt+b | ./backup.sh").unwrap();
        assert_eq!(
            (
                script.name.as_str(),
                script.chord.as_str(),
                script.command.as_str()
            ),
            ("backup", "Ctrl+Alt+B", "./backup.sh")
        );
        assert_eq!(script.to_value(), "Ctrl+Alt+B | ./backup.sh");
        assert_eq!(
            ScriptShortcut::parse("x", "ctrl+k |").map(|s| s.command),
            None,
            "no command"
        );
        assert_eq!(
            ScriptShortcut::parse("x", "banana | ls"),
            None,
            "not a chord"
        );
        assert_eq!(ScriptShortcut::parse("x", "ls"), None, "no |");
        assert_eq!(
            ScriptShortcut::parse("x", "ctrl+k | "),
            None,
            "blank command"
        );
        // The command may hold a | itself.
        let script = ScriptShortcut::parse("x", "F5 | echo a | b").unwrap();
        assert_eq!(script.command, "echo a | b");
        assert_eq!(ScriptShortcut::parse("x", "f5 | ls").unwrap().chord, "F5");
    }

    #[test]
    fn scripts_set_remove_rename_and_flag_duplicates() {
        let mut scripts = Scripts::default();
        scripts.set("backup", "ctrl+b", "./b.sh").unwrap();
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts.get_chord("Ctrl+B").unwrap().command, "./b.sh");
        assert_eq!(scripts.get_chord("ctrl+shift+b"), None);
        assert_eq!(scripts.set("x", "banana", "ls"), Err(ScriptError::BadChord));
        assert_eq!(scripts.set("x", "F5", "  "), Err(ScriptError::EmptyCommand));
        assert_eq!(
            scripts.set("other", "ctrl+b", "ls"),
            Err(ScriptError::ChordTaken)
        );
        assert_eq!(scripts.len(), 1, "nothing added on error");
        // Setting the same name again replaces it, even on the same chord.
        scripts.set("backup", "Ctrl+B", "./b2.sh").unwrap();
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts.find("backup").unwrap().command, "./b2.sh");
        scripts.set("other", "F5", "ls").unwrap();
        assert_eq!(scripts.rename("other", "run"), Ok(()));
        assert_eq!(scripts.find("run").unwrap().chord, "F5");
        assert_eq!(scripts.rename("run", "backup"), Err(ScriptError::NameTaken));
        assert_eq!(
            scripts.rename("run", "Bad Name"),
            Err(ScriptError::NameTaken)
        );
        assert_eq!(scripts.rename("missing", "x"), Err(ScriptError::NameTaken));
        assert!(scripts.remove("run"));
        assert!(!scripts.remove("run"));
        assert_eq!(scripts.len(), 1);
    }

    #[test]
    fn script_settings_are_recognized_on_lines() {
        assert_eq!(script_name("script.backup"), Some("backup"));
        assert_eq!(script_name("script."), None);
        assert_eq!(script_name("script.A"), None, "the slug is lowercase");
        assert_eq!(script_name("keys.help"), None);
        assert_eq!(kind_of("script.backup"), Some(Kind::Script));
        assert!(Kind::Script.is_typed(), "the value is typed text");
        let lines = classify(["script.backup: Ctrl+B | ./b.sh", "unknown: 1"]);
        let s = &lines[0].settings()[0];
        assert_eq!(
            (s.name, s.kind, s.value),
            ("script.backup", Kind::Script, "Ctrl+B | ./b.sh")
        );
        assert_eq!(s.known_name(), None);
        assert_eq!(lines[1], Line::Comment);
    }

    #[test]
    fn script_lines_round_trip_through_the_settings_text_view() {
        let mut values: Values = serde_json::from_value(serde_json::json!({
            "script.backup": "ctrl+b | ./b.sh",
            "script.run": "F5 | ls"
        }))
        .unwrap();
        let keys = [("help", "F1")];
        let text = view_text_with_keys(Scope::File, &values, &Values::new(), &keys);
        assert!(text.contains("script.backup: Ctrl+B | ./b.sh"), "{text}");
        assert!(text.contains("script.run: F5 | ls"), "{text}");
        // Storing the untouched view keeps the entries, canonicalized.
        let mut stored = Values::new();
        store_with_keys(&text, &mut stored, &Values::new(), &keys);
        assert_eq!(
            stored.get("script.backup"),
            Some(&Value::from("Ctrl+B | ./b.sh"))
        );
        assert_eq!(stored.get("script.run"), Some(&Value::from("F5 | ls")));
        // Editing a line stores the edit.
        let changed = text.replace("script.run: F5 | ls", "script.run: F6 | ls -l");
        store_with_keys(&changed, &mut stored, &Values::new(), &keys);
        assert_eq!(stored.get("script.run"), Some(&Value::from("F6 | ls -l")));
        // An invalid value is not stored; an empty one removes the entry.
        let junk = changed.replace("script.run: F6 | ls -l", "script.run: banana | ls");
        store_with_keys(&junk, &mut stored, &Values::new(), &keys);
        assert!(!stored.contains_key("script.run"), "{stored:?}");
        let empty = changed.replace("script.run: F6 | ls -l", "script.run: ");
        store_with_keys(&empty, &mut stored, &Values::new(), &keys);
        assert!(!stored.contains_key("script.run"), "{stored:?}");
        // A line left out of the text is removed (so reset clears them).
        let dropped = text.replace("script.run: F5 | ls\n", "");
        store_with_keys(&dropped, &mut stored, &Values::new(), &keys);
        assert!(!stored.contains_key("script.run"), "{stored:?}");
        assert_eq!(
            stored.get("script.backup"),
            Some(&Value::from("Ctrl+B | ./b.sh")),
            "the other stays"
        );
        // A file's script equal to the user's default is not stored.
        let defaults: Values =
            serde_json::from_value(serde_json::json!({"script.run": "F5 | ls"})).unwrap();
        store_with_keys(&text, &mut values, &defaults, &keys);
        assert!(!values.contains_key("script.run"), "{values:?}");
        assert_eq!(
            values.get("script.backup"),
            Some(&Value::from("Ctrl+B | ./b.sh"))
        );
    }

    #[test]
    fn from_values_takes_scripts_from_the_file_over_the_defaults() {
        let defaults: Values =
            serde_json::from_value(serde_json::json!({"script.run": "F5 | ls"})).unwrap();
        let file: Values =
            serde_json::from_value(serde_json::json!({"script.backup": "ctrl+b | ./b.sh"}))
                .unwrap();
        let settings = Settings::from_values(&file, &defaults);
        assert_eq!(settings.scripts.len(), 2);
        assert_eq!(settings.scripts.get_chord("F5").unwrap().name, "run");
        assert_eq!(settings.scripts.get_chord("Ctrl+B").unwrap().name, "backup");
        let both: Values =
            serde_json::from_value(serde_json::json!({"script.run": "F6 | ls -l"})).unwrap();
        let settings = Settings::from_values(&both, &defaults);
        assert_eq!(
            settings.scripts.get_chord("F6").unwrap().command,
            "ls -l",
            "the file's own wins"
        );
        assert_eq!(settings.scripts.get_chord("F5"), None);
        // Invalid entries are ignored when read.
        let junk: Values =
            serde_json::from_value(serde_json::json!({"script.bad": "banana | ls"})).unwrap();
        assert!(Scripts::from_values(&junk).is_empty());
        assert!(Settings::from_values(&junk, &Values::new())
            .scripts
            .is_empty());
    }
}
