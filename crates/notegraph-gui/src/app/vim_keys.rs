//! Vim keys in the editors, and Ctrl+H/J/K/L between the panels and
//! sections.

use std::time::Instant;

use notegraph_core::vim::{self, Action, Pattern};
use notegraph_core::{Cursor, EditCommand, Motion};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::view::{Focus, Pane};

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
    /// Ctrl+H to the main panel, Ctrl+L to the right one (expanding its
    /// first section), Ctrl+J and Ctrl+K to the next and previous section,
    /// or in the main panel to the next and previous linked paragraph.
    /// Returns whether `event` was one of them.
    pub(super) fn panel_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        let mods = self.mods();
        if !mods.ctrl || mods.other() {
            return false;
        }
        let Key::Character(c) = &event.logical_key else {
            return false;
        };
        match c.to_ascii_lowercase().as_str() {
            "h" => self.focus_main(now),
            "l" => self.focus_right(now),
            "j" => self.step_section(true, now),
            "k" => self.step_section(false, now),
            _ => return false,
        }
        true
    }

    fn focus_main(&mut self, now: Instant) {
        self.leave_label();
        if self.expanded.is_some() && !self.pinned() {
            self.collapse();
        }
        self.focus = Focus::Pane(Pane::Primary);
        self.after_input(now);
    }

    fn focus_right(&mut self, now: Instant) {
        self.leave_label();
        if self.expanded.is_some() {
            self.focus = Focus::Pane(Pane::Section);
            self.after_input(now);
        } else if !self.scene().shown().is_empty() {
            self.expand(0, now);
        }
    }

    fn step_section(&mut self, next: bool, now: Instant) {
        self.leave_label();
        let scene = self.scene();
        let expanded = scene.expanded_section();
        let count = scene.shown().len();
        let primary = scene.primary().map(|p| p.id().clone());
        let line = scene.current_line();
        match (&self.focus, expanded) {
            (Focus::Pane(Pane::Section), Some(index)) => {
                let index = if next {
                    (index + 1).min(count.saturating_sub(1))
                } else {
                    index.saturating_sub(1)
                };
                self.expand(index, now);
            }
            _ => {
                let Some(primary) = primary else { return };
                let lines = self.file.document.linked_lines(&primary);
                let target = if next {
                    lines.into_iter().find(|&l| l > line)
                } else {
                    lines.into_iter().rev().find(|&l| l < line)
                };
                if let (Some(target), Some(page)) = (target, self.file.document.page_mut(&primary))
                {
                    page.set_cursor(Cursor {
                        line: target,
                        col: 0,
                    });
                }
                self.focus = Focus::Pane(Pane::Primary);
                self.after_input(now);
            }
        }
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
