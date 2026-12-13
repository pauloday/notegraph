//! Log note shortcuts: chords that run an executable log note, as its
//! Run link does. They are kept in the notes file's settings
//! (`run.<chord>`, see `notegraph_core::settings::NoteShortcuts`), not in
//! the note, but are added, recorded again and deleted from the note's
//! header, which shows them; the settings view lists them too.

use std::time::Instant;

use notegraph_core::settings::{
    remove_note_shortcut, remove_note_shortcuts_of, set_note_shortcut, Chord, ShortcutError,
};
use notegraph_core::{NodeId, Settings};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::{App, Mode};
use crate::keymap;
use crate::overlay::Confirm;

/// What a key press means while a shortcut is being recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Recorded {
    /// Esc: stop, changing nothing.
    Cancel,
    /// A chord: try to use it.
    Chord(String),
    /// A plain key or a lone modifier: keep waiting.
    Ignore,
}

/// The recording a key press makes: Esc cancels, a chord the key makes is
/// taken, anything else is waited past.
fn recorded(key: &Key, mods: keymap::Mods) -> Recorded {
    if *key == Key::Named(NamedKey::Escape) {
        return Recorded::Cancel;
    }
    keymap::chord_name(key, mods)
        .filter(|chord| Chord::parse(chord).is_some())
        .map_or(Recorded::Ignore, Recorded::Chord)
}

/// The recorder dialog's lines: what it is for, then `problem` if the
/// last chord could not be used.
fn recorder_lines(title: &str, replacing: Option<&str>, problem: Option<String>) -> Vec<String> {
    let mut lines = vec![match replacing {
        Some(old) => format!("Press a new shortcut for \u{201c}{title}\u{201d} (now {old})"),
        None => format!("Press a shortcut that runs \u{201c}{title}\u{201d}"),
    }];
    lines.push("a chord such as Ctrl+Alt+R or F5; Esc cancels".to_owned());
    lines.extend(problem);
    lines
}

impl App {
    /// The title note `id` goes by, in any canvas loaded.
    fn loaded_note_title(&self, id: &NodeId) -> Option<String> {
        std::iter::once(&self.file.document)
            .chain(self.others.iter().map(|o| &o.canvas.document))
            .find_map(|d| d.page(id))
            .map(|p| p.shown_title().trim().to_owned())
    }

    /// Every note a shortcut runs and its title, as (id, title), for the
    /// settings view.
    pub(super) fn shortcut_note_titles(&self) -> Vec<(String, String)> {
        self.settings
            .note_shortcuts
            .iter()
            .filter_map(|(_, note)| {
                let title = self.loaded_note_title(&NodeId::from(note))?;
                Some((note.to_owned(), title))
            })
            .collect()
    }

    /// Puts the notes file's shortcuts on its log notes' headers (and
    /// the help's list): after the settings or the notes loaded changed.
    pub(super) fn refresh_note_shortcuts(&mut self) {
        let shortcuts = self.settings.note_shortcuts.clone();
        let ids: Vec<NodeId> = std::iter::once(&self.file.document)
            .chain(self.others.iter().map(|o| &o.canvas.document))
            .flat_map(|d| d.pages())
            .filter(|p| p.log().is_some())
            .map(|p| p.id().clone())
            .collect();
        let mut changed = false;
        for id in ids {
            let chords = shortcuts
                .chords_of(id.as_str())
                .map(str::to_owned)
                .collect();
            if let Some((_, page)) = self.page_anywhere_mut(&id) {
                changed |= page.set_log_shortcuts(chords);
            }
        }
        self.run_keys = shortcuts
            .iter()
            .filter_map(|(chord, note)| {
                let title = self.loaded_note_title(&NodeId::from(note))?;
                Some((chord.to_owned(), title))
            })
            .collect();
        if changed {
            self.request_redraw();
        }
    }

    /// Applies the notes file's settings again after its shortcuts
    /// changed, to be saved with it.
    fn shortcuts_changed(&mut self) {
        self.unsaved_since.get_or_insert(Instant::now());
        let settings = Settings::from_values(&self.file.settings, &self.defaults);
        self.apply_settings(settings);
        self.refresh_note_shortcuts();
    }

    /// Removes every shortcut of note `id`, as it is deleted.
    pub(super) fn remove_note_shortcuts(&mut self, id: &NodeId) {
        if remove_note_shortcuts_of(&mut self.file.settings, id.as_str()) > 0 {
            self.shortcuts_changed();
        }
    }

    /// Deletes log note `id`'s shortcut at `index` (on its header).
    pub(super) fn delete_note_shortcut(&mut self, id: &NodeId, index: usize) {
        let chord = self
            .page_anywhere_mut(id)
            .and_then(|(_, p)| p.log_shortcuts().get(index).cloned());
        if let Some(chord) = chord {
            if remove_note_shortcut(&mut self.file.settings, &chord) {
                self.shortcuts_changed();
                self.set_status(format!("Deleted the shortcut {chord}"));
            }
        }
    }

    /// Opens the recorder for a shortcut that runs log note `id`: a new
    /// one, or in place of its shortcut at `index`.
    pub(super) fn record_note_shortcut(&mut self, id: &NodeId, index: Option<usize>) {
        let Some(title) = self.loaded_note_title(id) else {
            return;
        };
        let replacing = index.and_then(|i| {
            self.page_anywhere_mut(id)
                .and_then(|(_, p)| p.log_shortcuts().get(i).cloned())
        });
        let dialog = Confirm::notice(recorder_lines(&title, replacing.as_deref(), None));
        self.enter_mode(Mode::RecordShortcut {
            dialog,
            note: id.clone(),
            replacing,
        });
    }

    /// A key press while recording a shortcut for `note`: Esc cancels; a
    /// chord no command key or other note uses becomes the shortcut;
    /// a taken one is refused in the dialog, which waits for another.
    pub(super) fn record_shortcut_key(
        &mut self,
        mut dialog: Confirm,
        note: NodeId,
        replacing: Option<String>,
        event: &KeyEvent,
    ) {
        let key = &event.logical_key;
        let mods = self.mods();
        let chord = match recorded(key, mods) {
            Recorded::Cancel => {
                self.set_status("Shortcut not changed");
                return;
            }
            Recorded::Ignore => None,
            Recorded::Chord(chord) => Some(chord),
        };
        let title = self.loaded_note_title(&note).unwrap_or_default();
        let problem = chord.and_then(|chord| {
            let command = keymap::resolve(key, mods, &self.settings.keys);
            if command.is_some() || keymap::is_menu_key(key, mods) {
                let name = command
                    .as_ref()
                    .and_then(keymap::action_name)
                    .unwrap_or("menu");
                return Some(format!(
                    "{chord} is the {name} command's key: press another"
                ));
            }
            match set_note_shortcut(
                &mut self.file.settings,
                &chord,
                note.as_str(),
                replacing.as_deref(),
            ) {
                Ok(chord) => {
                    self.shortcuts_changed();
                    self.set_status(format!("{chord} runs \u{201c}{title}\u{201d}"));
                    None
                }
                Err(ShortcutError::BadChord) => {
                    Some(format!("{chord} cannot be a shortcut: press another"))
                }
                Err(ShortcutError::ChordTaken(other)) => {
                    let other = self.loaded_note_title(&NodeId::from(other.as_str()));
                    let other = other.unwrap_or_else(|| "another note".to_owned());
                    Some(format!(
                        "{chord} already runs \u{201c}{other}\u{201d}: press another"
                    ))
                }
            }
        });
        // Done once a chord was taken; else waiting, maybe saying why.
        let done = problem.is_none() && recorded(key, mods) != Recorded::Ignore;
        if !done {
            if problem.is_some() {
                dialog.set_lines(recorder_lines(&title, replacing.as_deref(), problem));
            }
            self.enter_mode(Mode::RecordShortcut {
                dialog,
                note,
                replacing,
            });
        }
    }

    /// A shortcut's chord was pressed: runs its log note, as Run does,
    /// if it is loaded and executable.
    pub(super) fn run_note_shortcut(&mut self, id: &NodeId, now: Instant) {
        let executable = self.page_anywhere_mut(id).map(|(_, p)| p.log_executable());
        match executable {
            Some(true) => self.run_log_file(id, now),
            Some(false) => {
                let title = self.loaded_note_title(id).unwrap_or_default();
                self.set_status(format!("\u{201c}{title}\u{201d} is not executable"));
            }
            None => self.set_status("That shortcut's note is not loaded"),
        }
    }

    /// Opens the note a shortcut runs in the editor, from the settings
    /// view's link.
    pub(super) fn open_shortcut_note(&mut self, id: &str, now: Instant) {
        let id = NodeId::from(id);
        if self.file.document.page(&id).is_some() {
            self.open_page(&id, now);
        } else {
            self.set_status("That note is in another canvas: open it from there");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_takes_a_chord_and_cancels_with_esc() {
        let none = keymap::Mods::default();
        let ctrl_alt = keymap::Mods {
            ctrl: true,
            alt: true,
            ..none
        };
        assert_eq!(
            recorded(&Key::Named(NamedKey::Escape), none),
            Recorded::Cancel
        );
        assert_eq!(
            recorded(&Key::Character("r".into()), ctrl_alt),
            Recorded::Chord("Ctrl+Alt+R".into())
        );
        assert_eq!(
            recorded(&Key::Named(NamedKey::F5), none),
            Recorded::Chord("F5".into())
        );
        assert_eq!(
            recorded(&Key::Character("r".into()), none),
            Recorded::Ignore
        );
        assert_eq!(
            recorded(&Key::Named(NamedKey::Shift), none),
            Recorded::Ignore
        );
    }

    #[test]
    fn the_recorder_says_what_it_is_for_and_why_a_chord_was_refused() {
        let lines = recorder_lines("Backup", None, None);
        assert!(lines[0].contains("Backup"), "{lines:?}");
        assert_eq!(lines.len(), 2);
        let lines = recorder_lines("Backup", Some("F5"), Some("F6 is taken".into()));
        assert!(lines[0].contains("now F5"), "{lines:?}");
        assert_eq!(lines.last().unwrap(), "F6 is taken");
    }
}
