//! Translation of winit key events into core editing commands.

use notegraph_core::{EditCommand, Motion};
use winit::keyboard::{Key, NamedKey};

use crate::overlay::MenuAction;

/// The modifier keys that matter for editing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    /// Alt or Super: chords with them are never text.
    pub other: bool,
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
        Key::Named(NamedKey::Tab) if mods.ctrl || mods.other => return None,
        Key::Named(NamedKey::Tab) if mods.shift => EditCommand::PreviousCell,
        Key::Named(NamedKey::Tab) => EditCommand::NextCell,
        Key::Character(c) if mods.ctrl && !mods.other => {
            return match c.to_ascii_lowercase().as_str() {
                "z" if mods.shift => Some(EditCommand::Redo),
                "z" => Some(EditCommand::Undo),
                "y" => Some(EditCommand::Redo),
                _ => None,
            };
        }
        _ if mods.ctrl || mods.other => return None,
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
/// the map has the keyboard, and which menus show beside it.
pub struct CommandKey {
    /// The key as [`chord_name`] names it.
    pub key: &'static str,
    pub action: MenuAction,
    /// What it does, for the help page.
    pub does: &'static str,
}

/// Every command key. The help page and the menus' key hints are made
/// from this, so they say what the keys do.
pub const COMMAND_KEYS: &[CommandKey] = &[
    CommandKey {
        key: "F1",
        action: MenuAction::Help,
        does: "this help",
    },
    CommandKey {
        key: "Ctrl+Shift+P",
        action: MenuAction::Palette,
        does: "every command, found by typing",
    },
    CommandKey {
        key: "Ctrl+N",
        action: MenuAction::NewNote,
        does: "a new note",
    },
    CommandKey {
        key: "Ctrl+P",
        action: MenuAction::Index,
        does: "find a note by its title (the index)",
    },
    CommandKey {
        key: "Ctrl+E",
        action: MenuAction::LastEdited,
        does: "the note edited last, besides this one (again: back)",
    },
    CommandKey {
        key: "Ctrl+M",
        action: MenuAction::Map,
        does: "the map, and back",
    },
    CommandKey {
        key: "Ctrl+O",
        action: MenuAction::Open,
        does: "open another file",
    },
    CommandKey {
        key: "Ctrl+,",
        action: MenuAction::Settings,
        does: "settings",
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
        .find(|c| c.action == *action)
        .map(|c| c.key)
        .or_else(|| EDIT_KEYS.iter().find(|(a, _)| a == action).map(|(_, k)| *k))
        .unwrap_or("")
}

/// The name of the chord `key` makes with `mods`, as [`COMMAND_KEYS`]
/// writes it ("Ctrl+N", "Ctrl+Shift+P", "F1"), if it could be one.
pub fn chord_name(key: &Key, mods: Mods) -> Option<String> {
    if mods.other {
        return None;
    }
    match key {
        Key::Named(NamedKey::F1) if !mods.ctrl && !mods.shift => Some("F1".to_owned()),
        Key::Character(c) if mods.ctrl => {
            let shift = if mods.shift { "Shift+" } else { "" };
            Some(format!("Ctrl+{shift}{}", c.to_uppercase()))
        }
        _ => None,
    }
}

/// The command `key` with `mods` runs, if any.
pub fn command_key(key: &Key, mods: Mods) -> Option<MenuAction> {
    let name = chord_name(key, mods)?;
    COMMAND_KEYS
        .iter()
        .find(|c| c.key == name)
        .map(|c| c.action.clone())
}

/// Whether `key` with `mods` opens the menu from the keyboard.
pub fn is_menu_key(key: &Key, mods: Mods) -> bool {
    match key {
        Key::Named(NamedKey::ContextMenu) => !mods.ctrl && !mods.other,
        Key::Named(NamedKey::F10) => mods.shift && !mods.ctrl && !mods.other,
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
        other: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const SHIFT: Mods = Mods {
        shift: true,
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
        let alt = Mods {
            other: true,
            ..NONE
        };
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
        let both = Mods {
            ctrl: true,
            shift: true,
            other: false,
        };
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
        let ctrl_shift = Mods {
            ctrl: true,
            shift: true,
            other: false,
        };
        let undo = Some(EditCommand::Undo);
        let redo = Some(EditCommand::Redo);
        assert_eq!(command_for(&character("z"), None, CTRL), undo);
        assert_eq!(command_for(&character("Z"), None, ctrl_shift), redo);
        assert_eq!(command_for(&character("y"), None, CTRL), redo);
        assert_eq!(
            command_for(&character("z"), Some("z"), NONE),
            Some(EditCommand::Insert("z".into()))
        );
        let alt = Mods {
            other: true,
            ..CTRL
        };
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
        let ctrl_shift = Mods {
            ctrl: true,
            shift: true,
            other: false,
        };
        assert_eq!(chord_name(&character("n"), CTRL).as_deref(), Some("Ctrl+N"));
        assert_eq!(
            chord_name(&character("P"), ctrl_shift).as_deref(),
            Some("Ctrl+Shift+P")
        );
        assert_eq!(chord_name(&character("n"), NONE), None);
        assert_eq!(
            command_key(&character("n"), CTRL),
            Some(MenuAction::NewNote)
        );
        assert_eq!(command_key(&character("p"), CTRL), Some(MenuAction::Index));
        assert_eq!(
            command_key(&character("e"), CTRL),
            Some(MenuAction::LastEdited)
        );
        assert_eq!(
            command_key(&character("p"), ctrl_shift),
            Some(MenuAction::Palette)
        );
        assert_eq!(
            command_key(&character(","), CTRL),
            Some(MenuAction::Settings)
        );
        assert_eq!(
            command_key(&Key::Named(NamedKey::F1), NONE),
            Some(MenuAction::Help)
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
            assert_eq!(key_for(&command.action), command.key);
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
}
