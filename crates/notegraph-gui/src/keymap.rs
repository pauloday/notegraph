//! Translation of FLTK key events into core editing commands.

use fltk::enums::Key;
use notegraph_core::EditCommand;

/// The editing command for a key press, if any.
///
/// `text` is the text FLTK produced for the key (already composed for dead
/// keys / input methods). `modified` is true when Ctrl, Alt or the platform
/// command key is held: such chords are shortcuts, never text.
pub fn command_for(key: Key, text: &str, modified: bool) -> Option<EditCommand> {
    let command = match key {
        Key::BackSpace => EditCommand::Backspace,
        Key::Delete => EditCommand::Delete,
        Key::Enter | Key::KPEnter => EditCommand::Newline,
        Key::Left => EditCommand::Left,
        Key::Right => EditCommand::Right,
        Key::Up => EditCommand::Up,
        Key::Down => EditCommand::Down,
        Key::Home => EditCommand::LineStart,
        Key::End => EditCommand::LineEnd,
        _ if modified || !is_printable(text) => return None,
        _ => EditCommand::Insert(text.to_owned()),
    };
    Some(command)
}

fn is_printable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_text_is_inserted() {
        assert_eq!(
            command_for(Key::from_char('a'), "a", false),
            Some(EditCommand::Insert("a".into()))
        );
        assert_eq!(
            command_for(Key::from_char('e'), "é", false),
            Some(EditCommand::Insert("é".into()))
        );
    }

    #[test]
    fn modified_chords_are_not_text() {
        assert_eq!(command_for(Key::from_char('s'), "s", true), None);
    }

    #[test]
    fn control_characters_and_empty_text_are_ignored() {
        assert_eq!(command_for(Key::Escape, "\u{1b}", false), None);
        assert_eq!(command_for(Key::Tab, "\t", false), None);
        assert_eq!(command_for(Key::ShiftL, "", false), None);
    }

    #[test]
    fn editing_and_navigation_keys_map_to_commands() {
        let cases = [
            (Key::BackSpace, EditCommand::Backspace),
            (Key::Delete, EditCommand::Delete),
            (Key::Enter, EditCommand::Newline),
            (Key::KPEnter, EditCommand::Newline),
            (Key::Left, EditCommand::Left),
            (Key::Right, EditCommand::Right),
            (Key::Up, EditCommand::Up),
            (Key::Down, EditCommand::Down),
            (Key::Home, EditCommand::LineStart),
            (Key::End, EditCommand::LineEnd),
        ];
        for (key, expected) in cases {
            assert_eq!(command_for(key, "", false), Some(expected));
        }
    }
}
