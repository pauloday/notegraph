//! Vim keys in the editors, and Ctrl+H/J/K between the panels and
//! sections.

use std::time::Instant;

use notegraph_core::vim::{self, Action, Pattern};
use notegraph_core::{EditCommand, Motion};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::view::Pane;

/// `event` as vim sees it, with Ctrl held (`ctrl`) or Alt or Super
/// (`other`).
pub(super) fn vim_key(event: &KeyEvent, ctrl: bool, other: bool) -> vim::Key {
    match &event.logical_key {
        _ if other => vim::Key::Other,
        Key::Named(NamedKey::Escape) => vim::Key::Escape,
        Key::Named(NamedKey::Enter) if !ctrl => vim::Key::Enter,
        Key::Named(NamedKey::Backspace) => vim::Key::Backspace,
        Key::Character(c) if ctrl => match c.chars().next() {
            Some(c) => vim::Key::Ctrl(c.to_ascii_lowercase()),
            None => vim::Key::Other,
        },
        _ if ctrl => vim::Key::Other,
        Key::Named(NamedKey::Space) => vim::Key::Char(' '),
        Key::Character(_) => match event.text.as_deref().and_then(|t| t.chars().next()) {
            Some(c) if !c.is_control() => vim::Key::Char(c),
            _ => vim::Key::Other,
        },
        _ => vim::Key::Other,
    }
}

impl App {
    /// Ctrl+H to the main panel, Ctrl+J and Ctrl+K to the next and
    /// previous section, or in the main panel to the next and previous
    /// linked paragraph. (Ctrl+L is a command key: it links the current
    /// paragraph, see `keymap::COMMAND_KEYS`.) Ctrl+H/J/K/L move the
    /// cursor geometrically, like the arrows. Returns whether `event`
    /// was one of them.
    pub(super) fn panel_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        let mods = self.mods();
        if !mods.ctrl || mods.other() {
            return false;
        }
        let Key::Character(c) = &event.logical_key else {
            return false;
        };
        let motion = match c.to_ascii_lowercase().as_str() {
            "h" => Motion::Left,
            "j" => Motion::Down,
            "k" => Motion::Up,
            "l" => Motion::Right,
            _ => return false,
        };
        self.edit(EditCommand::Move(motion), now);
        true
    }

    /// Handles `event` with vim keys in a focused editor. Returns whether
    /// it did: keys vim passes on are handled as without it.
    pub(super) fn vim_edit_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        if !self.settings.vim || self.focused_pane().is_none() {
            return false;
        }
        let mods = self.mods();
        let actions = self.vim.key(vim_key(event, mods.ctrl, mods.other()));
        if actions == [Action::Pass] {
            return false;
        }
        for action in actions {
            self.vim_action(action, now);
        }
        self.after_input(now);
        true
    }

    fn vim_action(&mut self, action: Action, now: Instant) {
        match action {
            Action::Edit(EditCommand::Move(Motion::End)) => {
                // G: the last line, halfway down the main panel.
                self.edit(EditCommand::Move(Motion::End), now);
                if self.focused_pane() == Some(Pane::Primary) {
                    self.screen.centre_cursor = true;
                }
            }
            Action::Edit(command) => self.edit(command, now),
            Action::Copy => self.copy_selection(false, now),
            Action::Cut => self.copy_selection(true, now),
            Action::Paste => self.paste(now),
            Action::Collapse => {
                if let Some(page) = self
                    .focused_page()
                    .and_then(|id| self.file.document.page_mut(&id))
                {
                    page.set_cursor(page.cursor());
                }
            }
            Action::Search { pattern, forward } => self.search(&pattern, forward, now),
            Action::Escape => self.escape(now),
            Action::Pass => {}
        }
    }

    /// Moves the focused editor's cursor to the next match of `text`.
    fn search(&mut self, text: &str, forward: bool, now: Instant) {
        let Some(page) = self
            .focused_page()
            .and_then(|id| self.file.document.page_mut(&id))
        else {
            return;
        };
        let pattern = Pattern::new(text);
        match vim::find(page.buffer().lines(), page.cursor(), &pattern, forward) {
            Some(at) => page.set_cursor(at),
            None => self.status = Some((format!("Not found: {text}"), now)),
        }
    }
}
