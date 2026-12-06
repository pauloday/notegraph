//! Translation of winit key events into core editing commands.

use notegraph_core::EditCommand;
use winit::keyboard::{Key, NamedKey};

/// The editing command for a key press, if any.
///
/// `text` is the text the key produced (already composed for dead keys).
/// `modified` is true when Ctrl, Alt or Super is held: such chords are
/// shortcuts, never text.
pub fn command_for(key: &Key, text: Option<&str>, modified: bool) -> Option<EditCommand> {
    let command = match key {
        Key::Named(NamedKey::Backspace) => EditCommand::Backspace,
        Key::Named(NamedKey::Delete) => EditCommand::Delete,
        Key::Named(NamedKey::Enter) => EditCommand::Newline,
        Key::Named(NamedKey::ArrowLeft) => EditCommand::Left,
        Key::Named(NamedKey::ArrowRight) => EditCommand::Right,
        Key::Named(NamedKey::ArrowUp) => EditCommand::Up,
        Key::Named(NamedKey::ArrowDown) => EditCommand::Down,
        Key::Named(NamedKey::Home) => EditCommand::LineStart,
        Key::Named(NamedKey::End) => EditCommand::LineEnd,
        _ if modified => return None,
        _ => EditCommand::Insert(text.filter(|t| is_printable(t))?.to_owned()),
    };
    Some(command)
}

/// Application shortcuts, as opposed to editing commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Paste,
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
        "v" => Some(Shortcut::Paste),
        "s" => Some(Shortcut::Save),
        _ => None,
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

    #[test]
    fn printable_text_is_inserted() {
        assert_eq!(
            command_for(&character("a"), Some("a"), false),
            Some(EditCommand::Insert("a".into()))
        );
        assert_eq!(
            command_for(&Key::Named(NamedKey::Space), Some(" "), false),
            Some(EditCommand::Insert(" ".into()))
        );
        assert_eq!(
            command_for(&Key::Dead(Some('´')), Some("é"), false),
            Some(EditCommand::Insert("é".into()))
        );
    }

    #[test]
    fn modified_chords_are_not_text() {
        assert_eq!(command_for(&character("s"), Some("s"), true), None);
    }

    #[test]
    fn control_characters_and_missing_text_are_ignored() {
        let escape = Key::Named(NamedKey::Escape);
        assert_eq!(command_for(&escape, Some("\u{1b}"), false), None);
        let tab = Key::Named(NamedKey::Tab);
        assert_eq!(command_for(&tab, Some("\t"), false), None);
        let shift = Key::Named(NamedKey::Shift);
        assert_eq!(command_for(&shift, None, false), None);
    }

    #[test]
    fn editing_and_navigation_keys_map_to_commands() {
        let cases = [
            (NamedKey::Backspace, EditCommand::Backspace),
            (NamedKey::Delete, EditCommand::Delete),
            (NamedKey::Enter, EditCommand::Newline),
            (NamedKey::ArrowLeft, EditCommand::Left),
            (NamedKey::ArrowRight, EditCommand::Right),
            (NamedKey::ArrowUp, EditCommand::Up),
            (NamedKey::ArrowDown, EditCommand::Down),
            (NamedKey::Home, EditCommand::LineStart),
            (NamedKey::End, EditCommand::LineEnd),
        ];
        for (key, expected) in cases {
            assert_eq!(command_for(&Key::Named(key), None, false), Some(expected));
        }
    }

    #[test]
    fn shortcuts_need_ctrl() {
        assert_eq!(shortcut_for(&character("v"), true), Some(Shortcut::Paste));
        assert_eq!(shortcut_for(&character("V"), true), Some(Shortcut::Paste));
        assert_eq!(shortcut_for(&character("s"), true), Some(Shortcut::Save));
        assert_eq!(shortcut_for(&character("v"), false), None);
        assert_eq!(shortcut_for(&character("q"), true), None);
        assert_eq!(shortcut_for(&Key::Named(NamedKey::Enter), true), None);
    }
}
