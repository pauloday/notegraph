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
//! A [`BorderTheme`] (rounded, square or chamfer) is not a setting: the
//! map's notes and groups take theirs from their node's `notegraphBorder`
//! field, rounded by default, and the editor (its panels and scrollbars)
//! takes the primary note's. Menus, pickers and dialogs are always square.
//!
//! Besides the fixed settings, `keys.<action>` lines hold key chord
//! overrides ([`Chord`], [`KeyBindings`]): the chord that runs a command
//! instead of its default, which the app keeps in its own command key
//! table. `script.<name>` lines hold script shortcuts ([`Scripts`],
//! [`ScriptShortcut`]): a chord and a command line, run through
//! `sh -c` with the canvas's path appended as its last argument when
//! the chord is pressed, after the built-in command keys.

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
pub const BORDER_WIDTH: &str = "border_width";

pub const GPU_RENDERING: &str = "gpu_rendering";
pub const NOTE_WIDTH: &str = "note_width";
pub const NOTE_HEIGHT: &str = "note_height";
pub const MAX_VISIBLE_SECTIONS: &str = "max_visible_sections";
pub const SCRATCH_FILE: &str = "scratch_file";
pub const SCRATCH_GROUP: &str = "scratch_group";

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
/// file's preset colors, named red, orange, yellow, green, cyan and
/// purple, in order.
pub const CANVAS_COLORS: [&str; 6] = ["red", "orange", "yellow", "green", "cyan", "purple"];

/// The canvas preset a color name refers to: its name (`"red"` to
/// `"purple"`) or the JSON Canvas spec's `"1"` to `"6"`.
fn canvas_index(name: &str) -> Option<usize> {
    if let Some(i) = CANVAS_COLORS.iter().position(|n| *n == name) {
        return Some(i);
    }
    name.parse::<usize>()
        .ok()
        .filter(|n| (1..=6).contains(n))
        .map(|n| n - 1)
}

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
actions use important. red to purple are the colors notes and
links can be given (a canvas file's presets, also known as 1 to 6).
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
    /// Free text, such as a file path, typed as it is.
    Text,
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
        (BORDER_WIDTH, Kind::Number),
        (NOTE_WIDTH, Kind::Number),
        (NOTE_HEIGHT, Kind::Number),
        (MAX_VISIBLE_SECTIONS, Kind::Number),
        (GPU_RENDERING, Kind::Bool),
        (SCRATCH_FILE, Kind::Text),
        (SCRATCH_GROUP, Kind::Bool),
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
            "Thickness of borders and of the lines beside linked paragraphs, in\n\
             pixels, 1 to 8.\n",
            one(BORDER_WIDTH),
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
        (
            "The scratch pad's canvas file, for quick notes from any notes file\n\
             (the scratch key): a path, ~/ for your home; empty for the\n\
             default, the scratch.canvas notegraph opens when given no file.\n\
             Or switch scratch_group on to put scratch notes in a group of the\n\
             file opened instead, made when missing and grown as notes are\n\
             added; the scratch file and \"Show scratch pad\" are then unused.\n",
            vec![vec![Some(SCRATCH_FILE)], vec![Some(SCRATCH_GROUP)]],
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
        BORDER_WIDTH => format!("{}", defaults.border_width),
        NOTE_WIDTH => format!("{}", defaults.note_width),
        NOTE_HEIGHT => format!("{}", defaults.note_height),
        MAX_VISIBLE_SECTIONS => defaults.max_visible_sections.to_string(),
        GPU_RENDERING => defaults.gpu_rendering.to_string(),
        SCRATCH_FILE => defaults.scratch_file,
        SCRATCH_GROUP => defaults.scratch_group.to_string(),
        _ => {
            let mut theme = defaults.theme;
            let canvas = canvas_index(name);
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
        let stored = |values: &Values| values.get(name).and_then(value_text);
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
                if canvas_index(name).is_some() {
                    return Some((p, &rest[..name.len()], Kind::Color));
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
    /// meandering ribbons, every other one shaded.
    Arcs,
    /// Stars of the background color, of many sizes, on a sky of the
    /// text color.
    #[default]
    Starfield,
    /// Dense speckled grains with a few flecks of the selection color.
    Granite,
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
    /// Reaction-diffusion labyrinths and spots.
    Turing,
    /// Streams of rising bubbles.
    Fizz,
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
    /// Tartan plaid: twill-woven bands of the border color with info and
    /// important pinstripes.
    Tartan,
    /// Two fine gratings a few degrees apart, beating into moire fringes.
    Moire,
    /// A classic damask motif, mirrored each way.
    Damask,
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
    /// Carbon fiber cloth: a two-by-two twill of glossy dark tows.
    Carbon,
    /// A fine square mesh of pale threads, mottled in patches.
    Mesh,
    /// A workshop pegboard: a pale board pierced by a grid of holes.
    Pegboard,
    /// A flame-y explosion: tongues of fire around a hot core.
    Fireball,
    /// A spiral shell in every Voronoi area.
    Shell,
    /// Meandering blue stream lines from a flow-bent noise field.
    Rivers,
    /// A running-bond brick wall, each brick its own pale shade.
    Brick,
    /// A texture (by its place in [`Wallpaper::ALL`]) drawn in its light or
    /// dark version, named `<texture>_light` or `<texture>_dark`.
    Toned(u8, Lightness),
}

/// Which version of a texture to draw: on the lighter or the darker of
/// the theme's surface and text colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lightness {
    Light,
    Dark,
}

impl Lightness {
    /// The suffix a texture's name takes for this version.
    pub fn suffix(self) -> &'static str {
        match self {
            Lightness::Light => "_light",
            Lightness::Dark => "_dark",
        }
    }
}

impl Wallpaper {
    pub const ALL: [Wallpaper; 42] = [
        Wallpaper::Stipple,
        Wallpaper::Weave,
        Wallpaper::Bubbles,
        Wallpaper::Arcs,
        Wallpaper::Starfield,
        Wallpaper::Granite,
        Wallpaper::Topo,
        Wallpaper::Circuit,
        Wallpaper::Metropolis,
        Wallpaper::Arcade,
        Wallpaper::Ripples,
        Wallpaper::Turing,
        Wallpaper::Fizz,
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
        Wallpaper::Moire,
        Wallpaper::Damask,
        Wallpaper::Mandala,
        Wallpaper::Mosaic,
        Wallpaper::Stump,
        Wallpaper::Maze,
        Wallpaper::Newton,
        Wallpaper::Warp,
        Wallpaper::Lyapunov,
        Wallpaper::Chladni,
        Wallpaper::Bitfield,
        Wallpaper::Carbon,
        Wallpaper::Mesh,
        Wallpaper::Pegboard,
        Wallpaper::Fireball,
        Wallpaper::Shell,
        Wallpaper::Rivers,
        Wallpaper::Brick,
    ];
    /// The textures' names, in [`Wallpaper::ALL`] order.
    const TEXTURES: [&'static str; 42] = [
        "stipple",
        "weave",
        "bubbles",
        "arcs",
        "starfield",
        "granite",
        "topo",
        "circuit",
        "metropolis",
        "arcade",
        "ripples",
        "turing",
        "fizz",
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
        "moire",
        "damask",
        "mandala",
        "mosaic",
        "stump",
        "maze",
        "newton",
        "warp",
        "lyapunov",
        "chladni",
        "bitfield",
        "carbon",
        "mesh",
        "pegboard",
        "fireball",
        "shell",
        "rivers",
        "brick",
    ];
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
        "topo",
        "circuit",
        "metropolis",
        "arcade",
        "ripples",
        "turing",
        "fizz",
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
        "moire",
        "damask",
        "mandala",
        "mosaic",
        "stump",
        "maze",
        "newton",
        "warp",
        "lyapunov",
        "chladni",
        "bitfield",
        "carbon",
        "mesh",
        "pegboard",
        "fireball",
        "shell",
        "rivers",
        "brick",
        "background",
        "surface",
        "text",
    ];

    /// Every color a plain background can be named by: the color
    /// settings, then the canvas colors.
    pub fn color_names() -> impl Iterator<Item = &'static str> {
        COLORS.iter().map(|key| key.name).chain(CANVAS_COLORS)
    }

    pub fn name(self) -> String {
        match self {
            Wallpaper::Solid(Fill::Named(name)) => name.to_owned(),
            Wallpaper::Solid(Fill::Hex(color)) => color.hex(),
            Wallpaper::Toned(i, lightness) => {
                format!("{}{}", Self::TEXTURES[i as usize], lightness.suffix())
            }
            texture => {
                let i = Self::ALL.iter().position(|w| *w == texture).unwrap_or(0);
                Self::TEXTURES[i].to_owned()
            }
        }
    }

    /// The texture drawn, without its light or dark version; a plain
    /// color is itself.
    pub fn base(self) -> Self {
        match self {
            Wallpaper::Toned(i, _) => Self::ALL[i as usize],
            other => other,
        }
    }

    /// Which version of its texture this is, if it names one.
    pub fn lightness(self) -> Option<Lightness> {
        match self {
            Wallpaper::Toned(_, lightness) => Some(lightness),
            _ => None,
        }
    }

    /// This texture's `lightness` version; a plain color is itself.
    pub fn toned(self, lightness: Lightness) -> Self {
        let base = self.base();
        match Self::ALL.iter().position(|w| *w == base) {
            Some(i) => Wallpaper::Toned(i as u8, lightness),
            None => self,
        }
    }

    /// A texture's name (with `_light` or `_dark` for one of its
    /// versions), a color setting's name or a `#rrggbb` (or `#rgb`) code;
    /// `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(i) = Self::TEXTURES.iter().position(|n| *n == text) {
            return Some(Self::ALL[i]);
        }
        for lightness in [Lightness::Light, Lightness::Dark] {
            let texture = text.strip_suffix(lightness.suffix());
            if let Some(i) = texture.and_then(|t| Self::TEXTURES.iter().position(|n| *n == t)) {
                return Some(Wallpaper::Toned(i as u8, lightness));
            }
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
                let canvas = canvas_index(name);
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
/// ornament on them. The map's notes and groups take theirs from their
/// node's `notegraphBorder` field, rounded by default; the editor (its
/// panels and scrollbars) takes the primary note's. Menus, pickers and
/// dialogs are always square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderTheme {
    /// Corners cut back to arcs (the default).
    #[default]
    Rounded,
    /// Plain square corners.
    Square,
    /// Corners cut across at 45 degrees (a chamfer). Files written before
    /// it was named `chamfer` call it `fancy`, which still reads as it.
    Chamfer,
}

impl BorderTheme {
    /// Every theme, in [`BorderTheme::NAMES`] order.
    pub const ALL: [BorderTheme; 3] = [Self::Rounded, Self::Square, Self::Chamfer];

    /// The themes' names, as stored in a setting and offered in the
    /// settings view's list.
    pub const NAMES: &'static [&'static str] = &["rounded", "square", "chamfer"];

    /// The theme's name, as stored in a setting.
    pub fn name(self) -> &'static str {
        Self::NAMES[Self::ALL.iter().position(|t| *t == self).unwrap_or(0)]
    }

    /// Parses a theme's name (or `fancy`, the chamfer's old name); `None`
    /// for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text == "fancy" {
            return Some(Self::Chamfer);
        }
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

/// The editor's border theme (its panels and scrollbars): the primary
/// note's own, rounded by default. Menus, pickers and dialogs do not take
/// it: they are always square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BorderThemes {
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
    /// Thickness of borders and info lines, in pixels before scaling.
    pub border_width: f32,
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
    /// The scratch pad's canvas file; empty for the frontend's default
    /// (`scratch.canvas`, the file it opens when given none).
    pub scratch_file: String,
    /// Put scratch notes in a group of the file opened (its scratch
    /// group) instead of the scratch file.
    pub scratch_group: bool,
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
            border_width: 2.0,
            note_width: 30.0,
            note_height: 80.0,
            max_visible_sections: 2,
            gpu_rendering: false,
            scratch_file: String::new(),
            scratch_group: false,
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
                SCRATCH_FILE => settings.scratch_file = value.to_owned(),
                SCRATCH_GROUP => {
                    if let Ok(on) = value.parse::<bool>() {
                        settings.scratch_group = on;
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
                BORDER_WIDTH => {
                    let width = value.parse::<f32>().ok();
                    if let Some(width) = width.filter(|w| BORDER_WIDTH_RANGE.contains(w)) {
                        settings.border_width = width;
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
                    let canvas = canvas_index(name);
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
mod tests;
