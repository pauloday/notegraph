//! Translation of winit key events into core editing commands, and the
//! command keys: `COMMAND_KEYS` is the table of their default chords,
//! while `keys.<action>` settings override them per action (see
//! [`resolve`]). The help page and the menus' key hints are made from
//! the resolved keys, so they always say what the keys do.

use notegraph_core::settings::{KeyBindings, ScriptShortcut, Scripts};
use notegraph_core::{EditCommand, Motion};
use winit::keyboard::{Key, NamedKey};

use crate::overlay::MenuAction;

/// The modifier keys that matter for editing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Super (the "Meta" or "Windows" key).
    pub meta: bool,
}

impl Mods {
    /// Alt or Super: chords with them are never text.
    pub fn other(self) -> bool {
        self.alt || self.meta
    }
}

/// The editing command for a key press, if any.
///
/// `text` is the text the key produced (already composed for dead keys).
/// Shift turns movement into selection; Ctrl moves by words, or to the
/// start or end of the page with Home and End. Ctrl+Z undoes; Ctrl+Y and
/// Ctrl+Shift+Z redo. Tab and Shift+Tab move between table cells.
pub fn command_for(key: &Key, text: Option<&str>, mods: Mods) -> Option<EditCommand> {
    let motion = match key {
        Key::Named(NamedKey::ArrowLeft) if mods.ctrl => Some(Motion::WordLeft),
        Key::Named(NamedKey::ArrowRight) if mods.ctrl => Some(Motion::WordRight),
        Key::Named(NamedKey::ArrowLeft) => Some(Motion::Left),
        Key::Named(NamedKey::ArrowRight) => Some(Motion::Right),
        Key::Named(NamedKey::ArrowUp) => Some(Motion::Up),
        Key::Named(NamedKey::ArrowDown) => Some(Motion::Down),
        Key::Named(NamedKey::Home) if mods.ctrl => Some(Motion::Start),
        Key::Named(NamedKey::End) if mods.ctrl => Some(Motion::End),
        Key::Named(NamedKey::Home) => Some(Motion::LineStart),
        Key::Named(NamedKey::End) => Some(Motion::LineEnd),
        _ => None,
    };
    if let Some(motion) = motion {
        return Some(if mods.shift {
            EditCommand::Select(motion)
        } else {
            EditCommand::Move(motion)
        });
    }
    let command = match key {
        Key::Named(NamedKey::Backspace) => EditCommand::Backspace,
        Key::Named(NamedKey::Delete) => EditCommand::Delete,
        Key::Named(NamedKey::Enter) if mods.ctrl => EditCommand::ToggleCheck,
        Key::Named(NamedKey::Enter) => EditCommand::Newline,
        Key::Named(NamedKey::Tab) if mods.ctrl || mods.other() => return None,
        Key::Named(NamedKey::Tab) if mods.shift => EditCommand::PreviousCell,
        Key::Named(NamedKey::Tab) => EditCommand::NextCell,
        Key::Character(c) if mods.ctrl && !mods.other() => {
            return match c.to_ascii_lowercase().as_str() {
                "z" if mods.shift => Some(EditCommand::Redo),
                "z" => Some(EditCommand::Undo),
                "y" => Some(EditCommand::Redo),
                _ => None,
            };
        }
        _ if mods.ctrl || mods.other() => return None,
        _ => EditCommand::Insert(text.filter(|t| is_printable(t))?.to_owned()),
    };
    Some(command)
}

/// Application shortcuts, as opposed to editing commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Cut,
    Paste,
    SelectAll,
    Save,
}

/// The shortcut for `key` given whether Ctrl is held.
pub fn shortcut_for(key: &Key, ctrl: bool) -> Option<Shortcut> {
    let Key::Character(c) = key else {
        return None;
    };
    if !ctrl {
        return None;
    }
    match c.to_ascii_lowercase().as_str() {
        "c" => Some(Shortcut::Copy),
        "x" => Some(Shortcut::Cut),
        "v" => Some(Shortcut::Paste),
        "a" => Some(Shortcut::SelectAll),
        "s" => Some(Shortcut::Save),
        _ => None,
    }
}

/// A command with a key of its own, which works wherever the editor or
/// the map has the keyboard: one a menu can also run, or an editor-local
/// one that no menu shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A menu action, which the menus and the palette list.
    Menu(MenuAction),
    /// Cycle the editor's focus mode: off, text only, text with the
    /// note's background.
    FocusMode,
}

/// A command with a key of its own, which works wherever the editor or
/// the map has the keyboard, and which menus show beside it.
pub struct CommandKey {
    /// The key as [`chord_name`] names it.
    pub key: &'static str,
    pub action: Command,
    /// What it does, for the help page.
    pub does: &'static str,
}

/// Every command key. The help page and the menus' key hints are made
/// from this, so they say what the keys do.
pub const COMMAND_KEYS: &[CommandKey] = &[
    CommandKey {
        key: "F1",
        action: Command::Menu(MenuAction::Help),
        does: "this help",
    },
    CommandKey {
        key: "Ctrl+Shift+P",
        action: Command::Menu(MenuAction::Palette),
        does: "every command, found by typing",
    },
    CommandKey {
        key: "Ctrl+N",
        action: Command::Menu(MenuAction::NewNote),
        does: "a new note",
    },
    CommandKey {
        key: "Ctrl+P",
        action: Command::Menu(MenuAction::Index),
        does: "find a note by its title (the index)",
    },
    CommandKey {
        key: "Ctrl+T",
        action: Command::Menu(MenuAction::Switcher),
        does: "the last note; held and pressed again, the index list to cycle (release to open)",
    },
    CommandKey {
        key: "Ctrl+G",
        action: Command::Menu(MenuAction::Checklist),
        does: "the checklist: every checkbox in every note",
    },
    CommandKey {
        key: "Ctrl+E",
        action: Command::Menu(MenuAction::LastEdited),
        does: "the note edited last, besides this one (again: back)",
    },
    CommandKey {
        key: "Ctrl+M",
        action: Command::Menu(MenuAction::Map),
        does: "the map, and back",
    },
    CommandKey {
        key: "Ctrl+=",
        action: Command::Menu(MenuAction::ZoomIn),
        does: "the map closer",
    },
    CommandKey {
        key: "Ctrl+-",
        action: Command::Menu(MenuAction::ZoomOut),
        does: "the map further away",
    },
    CommandKey {
        key: "Ctrl+Alt+G",
        action: Command::Menu(MenuAction::SelectGroup),
        does: "select every note in the group under the pointer (on the map)",
    },
    CommandKey {
        key: "Ctrl+O",
        action: Command::Menu(MenuAction::Open),
        does: "open another file",
    },
    CommandKey {
        key: "Ctrl+,",
        action: Command::Menu(MenuAction::Settings),
        does: "settings",
    },
    CommandKey {
        key: "Ctrl+D",
        action: Command::Menu(MenuAction::ExtractParagraph),
        does: "the current paragraph as its own note",
    },
    CommandKey {
        key: "Ctrl+Alt+W",
        action: Command::Menu(MenuAction::SplitCellHorizontal),
        does: "split the selected note's map cell into two, side by side",
    },
    CommandKey {
        key: "Ctrl+Alt+T",
        action: Command::Menu(MenuAction::SplitCellVertical),
        does: "split the selected note's map cell into two, one above the other",
    },
    CommandKey {
        key: "Ctrl+Shift+G",
        action: Command::Menu(MenuAction::GroupChecklist),
        does: "a checklist note for the group under the cursor: one - [ ] line per note in it, each linked to its note",
    },
    CommandKey {
        key: "F11",
        action: Command::FocusMode,
        does: "focus mode: text only, then with the note's background, and back",
    },
];

/// Keys of commands the editors handle themselves, shown in menus beside
/// them.
pub const EDIT_KEYS: &[(MenuAction, &str)] = &[
    (MenuAction::Cut, "Ctrl+X"),
    (MenuAction::Copy, "Ctrl+C"),
    (MenuAction::Paste, "Ctrl+V"),
    (MenuAction::AddRow, "Enter"),
    (MenuAction::AddColumn, "|"),
];

/// The keys that open the menu for the cursor's place or the selected
/// note, as the help page lists them.
pub const MENU_KEYS: &str = "Shift+F10, Menu";

/// The key for `action`, if it has one; empty if not.
pub fn key_for(action: &MenuAction) -> &'static str {
    COMMAND_KEYS
        .iter()
        .find(|c| c.action == Command::Menu(action.clone()))
        .map(|c| c.key)
        .or_else(|| EDIT_KEYS.iter().find(|(a, _)| a == action).map(|(_, k)| *k))
        .unwrap_or("")
}

/// The key for `action` with the overrides in `keys` applied: its
/// `keys.<action>` chord if it has one, else [`key_for`].
pub fn key_for_keys(action: &MenuAction, keys: &KeyBindings) -> String {
    action_name(&Command::Menu(action.clone()))
        .and_then(|name| keys.get(name))
        .map(str::to_owned)
        .unwrap_or_else(|| key_for(action).to_owned())
}

/// The key for `command` with the overrides in `keys` applied: its
/// `keys.<action>` chord if it has one, else its default in
/// [`COMMAND_KEYS`].
pub fn key_for_command(command: &Command, keys: &KeyBindings) -> String {
    match command {
        Command::Menu(action) => key_for_keys(action, keys),
        Command::FocusMode => action_name(command)
            .and_then(|name| keys.get(name))
            .map(str::to_owned)
            .unwrap_or_else(|| key_for_command_default(command).to_owned()),
    }
}

/// The default key for `command`, from [`COMMAND_KEYS`].
fn key_for_command_default(command: &Command) -> &'static str {
    COMMAND_KEYS
        .iter()
        .find(|c| c.action == *command)
        .map(|c| c.key)
        .unwrap_or("")
}

/// The name of a command's `keys.<action>` setting, if it has one.
pub fn action_name(action: &Command) -> Option<&'static str> {
    match action {
        Command::Menu(action) => match action {
            MenuAction::Help => Some("help"),
            MenuAction::Palette => Some("palette"),
            MenuAction::NewNote => Some("new_note"),
            MenuAction::Index => Some("index"),
            MenuAction::Switcher => Some("switcher"),
            MenuAction::Checklist => Some("checklist"),
            MenuAction::LastEdited => Some("last_edited"),
            MenuAction::Map => Some("map"),
            MenuAction::ZoomIn => Some("zoom_in"),
            MenuAction::ZoomOut => Some("zoom_out"),
            MenuAction::SelectGroup => Some("select_group"),
            MenuAction::Open => Some("open"),
            MenuAction::Settings => Some("settings"),
            MenuAction::ExtractParagraph => Some("extract_paragraph"),
            MenuAction::SplitCellHorizontal => Some("split_cell_horizontal"),
            MenuAction::SplitCellVertical => Some("split_cell_vertical"),
            MenuAction::GroupChecklist => Some("group_checklist"),
            _ => None,
        },
        Command::FocusMode => Some("focus_mode"),
    }
}

/// The `keys.<action>` setting's name for `action`.
pub fn key_setting_name(action: &str) -> String {
    format!("{}{action}", notegraph_core::settings::KEYS_PREFIX)
}

/// The action a `keys.<action>` setting name sets, if it names a command.
pub fn action_of_key_setting(name: &str) -> Option<&'static str> {
    let action = notegraph_core::settings::key_action(name)?;
    COMMAND_KEYS
        .iter()
        .find(|c| action_name(&c.action) == Some(action))
        .and_then(|c| action_name(&c.action))
}

/// Every command's `keys.<action>` setting for the settings view: the
/// action's name and its default chord from [`COMMAND_KEYS`].
pub fn key_settings() -> Vec<(&'static str, &'static str)> {
    COMMAND_KEYS
        .iter()
        .filter_map(|c| action_name(&c.action).map(|a| (a, c.key)))
        .collect()
}

/// The default chord for `action`, from [`COMMAND_KEYS`].
pub fn default_key(action: &str) -> Option<&'static str> {
    COMMAND_KEYS
        .iter()
        .find(|c| action_name(&c.action) == Some(action))
        .map(|c| c.key)
}

/// The name of the chord `key` makes with `mods`, as [`COMMAND_KEYS`]
/// writes it ("Ctrl+N", "Ctrl+Alt+S", "F1"), if it could be one. A
/// plain character is text, never a chord; only function keys stand
/// alone.
pub fn chord_name(key: &Key, mods: Mods) -> Option<String> {
    let mut name = String::new();
    if mods.ctrl {
        name.push_str("Ctrl+");
    }
    if mods.alt {
        name.push_str("Alt+");
    }
    if mods.shift {
        name.push_str("Shift+");
    }
    if mods.meta {
        name.push_str("Meta+");
    }
    let key_name = match key {
        Key::Named(NamedKey::Space) if mods.ctrl || mods.alt || mods.meta => "Space".to_owned(),
        Key::Character(c) => {
            let c = c.chars().next()?;
            // A character needs Ctrl, Alt or Meta: alone or with Shift
            // only, it is text.
            if c.is_control() || !(mods.ctrl || mods.alt || mods.meta) {
                return None;
            }
            if c == ' ' {
                "Space".to_owned()
            } else {
                c.to_uppercase().to_string()
            }
        }
        Key::Named(named) if name.is_empty() || !mods.ctrl && !mods.alt && !mods.meta => {
            let n = match named {
                NamedKey::F1 => "F1",
                NamedKey::F2 => "F2",
                NamedKey::F3 => "F3",
                NamedKey::F4 => "F4",
                NamedKey::F5 => "F5",
                NamedKey::F6 => "F6",
                NamedKey::F7 => "F7",
                NamedKey::F8 => "F8",
                NamedKey::F9 => "F9",
                NamedKey::F10 => "F10",
                NamedKey::F11 => "F11",
                NamedKey::F12 => "F12",
                _ => return None,
            };
            n.to_owned()
        }
        _ => return None,
    };
    name.push_str(&key_name);
    Some(name)
}

/// The command `key` with `mods` runs, if any: the first command in
/// [`COMMAND_KEYS`] order whose override in `keys` (else its default)
/// is the chord the key makes, so a user override always wins and a
/// conflict between two has a deterministic winner.
pub fn resolve(key: &Key, mods: Mods, keys: &KeyBindings) -> Option<Command> {
    let chord = chord_name(key, mods)?;
    for command in COMMAND_KEYS {
        if let Some(action) = action_name(&command.action) {
            if keys.get(action) == Some(chord.as_str()) {
                return Some(command.action.clone());
            }
        }
    }
    // A command with an override no longer has its default chord.
    COMMAND_KEYS
        .iter()
        .find(|c| c.key == chord && action_name(&c.action).is_none_or(|a| keys.get(a).is_none()))
        .map(|c| c.action.clone())
}

/// The script shortcut `key` with `mods` runs, if any: the one whose
/// chord the key makes. Script shortcuts resolve after the built-in
/// command keys ([`resolve`]), so a command key always wins over a
/// script chord, and before plain typing.
pub fn script_for<'a>(key: &Key, mods: Mods, scripts: &'a Scripts) -> Option<&'a ScriptShortcut> {
    let chord = chord_name(key, mods)?;
    scripts.get_chord(&chord)
}

/// The command `key` with `mods` runs with no overrides, if any.
#[cfg(test)]
pub fn command_key(key: &Key, mods: Mods) -> Option<Command> {
    resolve(key, mods, &KeyBindings::default())
}

/// The modifiers a chord name holds, as [`COMMAND_KEYS`] writes it
/// ("Ctrl+Alt+S" holds ctrl and alt): everything before the key itself.
/// A function key alone holds none.
pub fn chord_mods(chord: &str) -> Mods {
    let mut mods = Mods::default();
    for part in chord.split('+') {
        match part {
            "Ctrl" => mods.ctrl = true,
            "Alt" => mods.alt = true,
            "Shift" => mods.shift = true,
            "Meta" => mods.meta = true,
            _ => {}
        }
    }
    mods
}

/// Chord conflicts among the active bindings: each (winner, loser,
/// chord) where two actions resolve to the same chord. The winner is
/// the first of them in [`COMMAND_KEYS`] order, so it is deterministic.
pub fn conflicts(keys: &KeyBindings) -> Vec<(&'static str, &'static str, String)> {
    let resolved: Vec<(&'static str, String)> = COMMAND_KEYS
        .iter()
        .filter_map(|c| {
            action_name(&c.action).map(|a| {
                (
                    a,
                    keys.get(a)
                        .map(str::to_owned)
                        .unwrap_or_else(|| c.key.to_owned()),
                )
            })
        })
        .collect();
    let mut out = Vec::new();
    for (i, (loser, chord)) in resolved.iter().enumerate() {
        for (winner, other) in &resolved[..i] {
            if other == chord {
                out.push((*winner, *loser, chord.clone()));
            }
        }
    }
    out
}

/// Whether `key` with `mods` opens the menu from the keyboard.
pub fn is_menu_key(key: &Key, mods: Mods) -> bool {
    match key {
        Key::Named(NamedKey::ContextMenu) => !mods.ctrl && !mods.other(),
        Key::Named(NamedKey::F10) => mods.shift && !mods.ctrl && !mods.other(),
        _ => false,
    }
}

fn is_printable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(c: &str) -> Key {
        Key::Character(c.into())
    }

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
        meta: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const CTRL_SHIFT: Mods = Mods {
        ctrl: true,
        shift: true,
        ..NONE
    };
    const CTRL_ALT: Mods = Mods {
        ctrl: true,
        alt: true,
        ..NONE
    };

    #[test]
    fn printable_text_is_inserted() {
        assert_eq!(
            command_for(&character("a"), Some("a"), NONE),
            Some(EditCommand::Insert("a".into()))
        );
        assert_eq!(
            command_for(&character("A"), Some("A"), SHIFT),
            Some(EditCommand::Insert("A".into()))
        );
        assert_eq!(
            command_for(&Key::Named(NamedKey::Space), Some(" "), NONE),
            Some(EditCommand::Insert(" ".into()))
        );
        assert_eq!(
            command_for(&Key::Dead(Some('´')), Some("é"), NONE),
            Some(EditCommand::Insert("é".into()))
        );
    }

    #[test]
    fn modified_chords_are_not_text() {
        assert_eq!(command_for(&character("s"), Some("s"), CTRL), None);
        let alt = ALT;
        assert_eq!(command_for(&character("s"), Some("s"), alt), None);
    }

    #[test]
    fn control_characters_and_missing_text_are_ignored() {
        let escape = Key::Named(NamedKey::Escape);
        assert_eq!(command_for(&escape, Some("\u{1b}"), NONE), None);
        let shift = Key::Named(NamedKey::Shift);
        assert_eq!(command_for(&shift, None, NONE), None);
    }

    #[test]
    fn editing_and_navigation_keys_map_to_commands() {
        let cases = [
            (NamedKey::Backspace, EditCommand::Backspace),
            (NamedKey::Delete, EditCommand::Delete),
            (NamedKey::Enter, EditCommand::Newline),
            (NamedKey::ArrowLeft, EditCommand::Move(Motion::Left)),
            (NamedKey::ArrowRight, EditCommand::Move(Motion::Right)),
            (NamedKey::ArrowUp, EditCommand::Move(Motion::Up)),
            (NamedKey::ArrowDown, EditCommand::Move(Motion::Down)),
            (NamedKey::Home, EditCommand::Move(Motion::LineStart)),
            (NamedKey::End, EditCommand::Move(Motion::LineEnd)),
        ];
        for (key, expected) in cases {
            assert_eq!(command_for(&Key::Named(key), None, NONE), Some(expected));
        }
    }

    #[test]
    fn shift_selects_and_ctrl_moves_further() {
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(
            command_for(&left, None, SHIFT),
            Some(EditCommand::Select(Motion::Left))
        );
        assert_eq!(
            command_for(&left, None, CTRL),
            Some(EditCommand::Move(Motion::WordLeft))
        );
        let both = CTRL_SHIFT;
        assert_eq!(
            command_for(&Key::Named(NamedKey::End), None, both),
            Some(EditCommand::Select(Motion::End))
        );
    }

    #[test]
    fn shortcuts_need_ctrl() {
        assert_eq!(shortcut_for(&character("v"), true), Some(Shortcut::Paste));
        assert_eq!(shortcut_for(&character("V"), true), Some(Shortcut::Paste));
        assert_eq!(shortcut_for(&character("c"), true), Some(Shortcut::Copy));
        assert_eq!(shortcut_for(&character("x"), true), Some(Shortcut::Cut));
        assert_eq!(
            shortcut_for(&character("a"), true),
            Some(Shortcut::SelectAll)
        );
        assert_eq!(shortcut_for(&character("s"), true), Some(Shortcut::Save));
        assert_eq!(shortcut_for(&character("v"), false), None);
        assert_eq!(shortcut_for(&character("q"), true), None);
        assert_eq!(shortcut_for(&Key::Named(NamedKey::Enter), true), None);
    }

    #[test]
    fn ctrl_z_undoes_and_ctrl_y_or_ctrl_shift_z_redo() {
        let ctrl_shift = CTRL_SHIFT;
        let undo = Some(EditCommand::Undo);
        let redo = Some(EditCommand::Redo);
        assert_eq!(command_for(&character("z"), None, CTRL), undo);
        assert_eq!(command_for(&character("Z"), None, ctrl_shift), redo);
        assert_eq!(command_for(&character("y"), None, CTRL), redo);
        assert_eq!(
            command_for(&character("z"), Some("z"), NONE),
            Some(EditCommand::Insert("z".into()))
        );
        let alt = CTRL_ALT;
        assert_eq!(command_for(&character("z"), None, alt), None);
    }

    #[test]
    fn tab_moves_between_table_cells() {
        let tab = Key::Named(NamedKey::Tab);
        assert_eq!(
            command_for(&tab, Some("\t"), NONE),
            Some(EditCommand::NextCell)
        );
        assert_eq!(
            command_for(&tab, None, SHIFT),
            Some(EditCommand::PreviousCell)
        );
        assert_eq!(command_for(&tab, None, CTRL), None);
    }

    #[test]
    fn command_keys_are_named_as_typed_and_found() {
        let ctrl_shift = CTRL_SHIFT;
        assert_eq!(chord_name(&character("n"), CTRL).as_deref(), Some("Ctrl+N"));
        assert_eq!(
            chord_name(&character("P"), ctrl_shift).as_deref(),
            Some("Ctrl+Shift+P")
        );
        assert_eq!(chord_name(&character("n"), NONE), None);
        assert_eq!(
            command_key(&character("n"), CTRL),
            Some(Command::Menu(MenuAction::NewNote))
        );
        assert_eq!(
            command_key(&character("p"), CTRL),
            Some(Command::Menu(MenuAction::Index))
        );
        assert_eq!(
            command_key(&character("t"), CTRL),
            Some(Command::Menu(MenuAction::Switcher))
        );
        assert_eq!(
            command_key(&character("e"), CTRL),
            Some(Command::Menu(MenuAction::LastEdited))
        );
        assert_eq!(
            command_key(&character("p"), ctrl_shift),
            Some(Command::Menu(MenuAction::Palette))
        );
        assert_eq!(
            command_key(&character(","), CTRL),
            Some(Command::Menu(MenuAction::Settings))
        );
        assert_eq!(
            command_key(&character("="), CTRL),
            Some(Command::Menu(MenuAction::ZoomIn))
        );
        assert_eq!(
            command_key(&character("-"), CTRL),
            Some(Command::Menu(MenuAction::ZoomOut))
        );
        assert_eq!(
            command_key(&character("d"), CTRL),
            Some(Command::Menu(MenuAction::ExtractParagraph))
        );
        assert_eq!(
            command_key(&Key::Named(NamedKey::F1), NONE),
            Some(Command::Menu(MenuAction::Help))
        );
        assert_eq!(
            command_key(&Key::Named(NamedKey::F11), NONE),
            Some(Command::FocusMode)
        );
        // Editing keys are not commands.
        assert_eq!(command_key(&character("c"), CTRL), None);
        assert_eq!(command_key(&character("z"), CTRL), None);
        assert!(is_menu_key(&Key::Named(NamedKey::F10), SHIFT));
        assert!(!is_menu_key(&Key::Named(NamedKey::F10), NONE));
        assert!(is_menu_key(&Key::Named(NamedKey::ContextMenu), NONE));
    }

    #[test]
    fn every_command_key_is_found_from_its_name_and_none_is_an_editing_key() {
        let editing = ["C", "X", "V", "A", "S", "Z", "Y", "H", "J", "K", "L"];
        for command in COMMAND_KEYS {
            assert_eq!(key_for_command_default(&command.action), command.key);
            let letter = command.key.rsplit('+').next().unwrap();
            assert!(
                !(command.key.starts_with("Ctrl+") && editing.contains(&letter)),
                "{} is taken by editing",
                command.key
            );
        }
        assert_eq!(key_for(&MenuAction::Copy), "Ctrl+C");
        assert_eq!(key_for(&MenuAction::Pin), "");
    }

    #[test]
    fn chord_names_cover_alt_meta_and_function_keys_but_never_plain_text() {
        assert_eq!(
            chord_name(&character("s"), CTRL_ALT).as_deref(),
            Some("Ctrl+Alt+S")
        );
        assert_eq!(
            chord_name(&character("z"), Mods { meta: true, ..NONE }).as_deref(),
            Some("Meta+Z")
        );
        assert_eq!(
            chord_name(&Key::Named(NamedKey::F5), SHIFT).as_deref(),
            Some("Shift+F5")
        );
        assert_eq!(
            chord_name(&Key::Named(NamedKey::F1), NONE).as_deref(),
            Some("F1")
        );
        assert_eq!(chord_name(&character("a"), NONE), None, "text");
        assert_eq!(chord_name(&character("a"), SHIFT), None, "text");
        assert_eq!(chord_name(&Key::Named(NamedKey::Enter), NONE), None);
        assert_eq!(
            chord_name(&Key::Named(NamedKey::Space), CTRL).as_deref(),
            Some("Ctrl+Space")
        );
        // The names match the chords the core parses canonically.
        for (key, mods, name) in [
            (&character("n"), CTRL, "Ctrl+N"),
            (&character("P"), CTRL_SHIFT, "Ctrl+Shift+P"),
            (&Key::Named(NamedKey::F1), NONE, "F1"),
            (&character("s"), CTRL_ALT, "Ctrl+Alt+S"),
            (&character("="), CTRL, "Ctrl+="),
            (&character("-"), CTRL, "Ctrl+-"),
        ] {
            assert_eq!(
                notegraph_core::settings::Chord::canonical(name).as_deref(),
                Some(name),
                "{name} is canonical"
            );
            assert_eq!(chord_name(key, mods).as_deref(), Some(name));
        }
    }

    #[test]
    fn every_command_has_an_action_name_and_a_keys_setting() {
        let settings = key_settings();
        assert_eq!(settings.len(), COMMAND_KEYS.len());
        for command in COMMAND_KEYS {
            let name = action_name(&command.action).expect("named");
            assert_eq!(default_key(name), Some(command.key));
            assert_eq!(key_setting_name(name), format!("keys.{name}"));
            assert_eq!(action_of_key_setting(&key_setting_name(name)), Some(name));
        }
        assert_eq!(action_name(&Command::Menu(MenuAction::Pin)), None);
        assert_eq!(action_of_key_setting("keys.pin"), None, "not a command");
        assert_eq!(action_of_key_setting("font_size"), None);
    }

    #[test]
    fn resolve_prefers_an_override_over_the_default_and_defaults_work() {
        let mut keys = KeyBindings::default();
        // No overrides: the defaults resolve.
        assert_eq!(
            resolve(&character("n"), CTRL, &keys),
            Some(Command::Menu(MenuAction::NewNote))
        );
        assert_eq!(
            resolve(&Key::Named(NamedKey::F1), NONE, &keys),
            Some(Command::Menu(MenuAction::Help))
        );
        // An override moves the command to its new chord, old and new.
        assert!(keys.set("new_note", "ctrl+alt+n"));
        assert_eq!(
            resolve(&character("n"), CTRL_ALT, &keys),
            Some(Command::Menu(MenuAction::NewNote))
        );
        assert_eq!(resolve(&character("n"), CTRL, &keys), None, "moved away");
        // A chord no action has resolves to nothing.
        assert_eq!(resolve(&character("q"), CTRL, &keys), None);
        // An override beats another action's default.
        assert!(keys.set("help", "ctrl+n"));
        assert_eq!(
            resolve(&character("n"), CTRL, &keys),
            Some(Command::Menu(MenuAction::Help))
        );
        // Hints follow the overrides.
        assert_eq!(key_for_keys(&MenuAction::NewNote, &keys), "Ctrl+Alt+N");
        assert_eq!(key_for_keys(&MenuAction::Help, &keys), "Ctrl+N");
        assert_eq!(key_for_keys(&MenuAction::Map, &keys), "Ctrl+M", "default");
        assert_eq!(
            key_for_keys(&MenuAction::Copy, &keys),
            "Ctrl+C",
            "editing key"
        );
    }

    #[test]
    fn the_split_cell_commands_resolve_from_their_chords() {
        let keys = KeyBindings::default();
        let ctrl_alt = CTRL_ALT;
        assert_eq!(
            resolve(&character("w"), ctrl_alt, &keys),
            Some(Command::Menu(MenuAction::SplitCellHorizontal))
        );
        assert_eq!(
            resolve(&character("t"), ctrl_alt, &keys),
            Some(Command::Menu(MenuAction::SplitCellVertical))
        );
        assert_eq!(
            key_for_keys(&MenuAction::SplitCellHorizontal, &keys),
            "Ctrl+Alt+W"
        );
        assert_eq!(
            action_name(&Command::Menu(MenuAction::SplitCellVertical)),
            Some("split_cell_vertical")
        );
        // An override moves the command like any other.
        let mut keys = KeyBindings::default();
        assert!(keys.set("split_cell_horizontal", "ctrl+alt+b"));
        assert_eq!(
            resolve(&character("b"), CTRL_ALT, &keys),
            Some(Command::Menu(MenuAction::SplitCellHorizontal))
        );
        assert_eq!(
            resolve(&character("w"), CTRL_ALT, &keys),
            None,
            "moved away"
        );
    }

    #[test]
    fn chord_mods_reads_the_modifiers_of_a_chord_name() {
        let none = chord_mods("F5");
        assert_eq!(none, NONE);
        assert_eq!(chord_mods("Ctrl+T"), CTRL);
        let ctrl_alt = chord_mods("Ctrl+Alt+S");
        assert!(ctrl_alt.ctrl && ctrl_alt.alt && !ctrl_alt.shift && !ctrl_alt.meta);
        assert!(chord_mods("Ctrl+Shift+P").shift);
        assert_eq!(chord_mods("Meta+Z"), Mods { meta: true, ..NONE });
    }

    #[test]
    fn the_focus_mode_key_resolves_and_can_be_remapped() {
        let f11 = Key::Named(NamedKey::F11);
        let keys = KeyBindings::default();
        assert_eq!(resolve(&f11, NONE, &keys), Some(Command::FocusMode));
        assert_eq!(key_for_command(&Command::FocusMode, &keys), "F11");
        assert_eq!(action_name(&Command::FocusMode), Some("focus_mode"));
        // A keys.focus_mode override moves the command off F11.
        let mut keys = KeyBindings::default();
        assert!(keys.set("focus_mode", "ctrl+alt+f"));
        let ctrl_alt_f = Mods {
            ctrl: true,
            alt: true,
            ..NONE
        };
        assert_eq!(
            resolve(&character("f"), ctrl_alt_f, &keys),
            Some(Command::FocusMode)
        );
        assert_eq!(resolve(&f11, NONE, &keys), None);
        assert_eq!(key_for_command(&Command::FocusMode, &keys), "Ctrl+Alt+F");
        assert!(key_settings().contains(&("focus_mode", "F11")));
    }

    #[test]
    fn conflicts_name_a_deterministic_winner_first_in_command_keys() {
        let mut keys = KeyBindings::default();
        assert!(conflicts(&keys).is_empty(), "the defaults do not clash");
        // Two overrides on one chord: the earlier command wins.
        assert!(keys.set("map", "ctrl+p"));
        let clashes = conflicts(&keys);
        assert_eq!(clashes.len(), 1);
        assert_eq!(clashes[0], ("index", "map", "Ctrl+P".to_owned()));
        // An override onto another action's default chord: the override
        // wins, and help is first in COMMAND_KEYS order.
        assert!(keys.set("help", "ctrl+n"));
        let clashes = conflicts(&keys);
        assert!(clashes.contains(&("help", "new_note", "Ctrl+N".to_owned())));
        // A non-chord override is not a binding at all.
        assert!(!keys.set("open", "banana"));
        assert_eq!(keys.get("open"), None);
    }

    #[test]
    fn script_shortcuts_resolve_by_chord_after_the_builtin_commands() {
        let mut scripts = Scripts::default();
        scripts.set("backup", "Ctrl+Alt+B", "./b.sh").unwrap();
        scripts.set("run", "F5", "./r.sh").unwrap();
        assert_eq!(
            script_for(&character("b"), CTRL_ALT, &scripts)
                .unwrap()
                .name,
            "backup"
        );
        assert_eq!(
            script_for(&Key::Named(NamedKey::F5), NONE, &scripts)
                .unwrap()
                .command,
            "./r.sh"
        );
        // A plain character is text, never a script chord.
        assert_eq!(script_for(&character("b"), NONE, &scripts), None);
        assert_eq!(script_for(&character("q"), CTRL, &scripts), None);
        // A script on a command key's chord does not shadow it: the app
        // resolves the built-in command keys first.
        let mut scripts = Scripts::default();
        scripts.set("steal", "Ctrl+N", "./s.sh").unwrap();
        assert_eq!(
            resolve(&character("n"), CTRL, &KeyBindings::default()),
            Some(Command::Menu(MenuAction::NewNote)),
            "the built-in command still wins"
        );
        assert_eq!(
            script_for(&character("n"), CTRL, &scripts).unwrap().name,
            "steal",
            "the chord matches the script, but command_key tries resolve first"
        );
    }
}
