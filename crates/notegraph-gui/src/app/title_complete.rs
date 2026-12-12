//! Title completion in the focused editor (the main note, or the
//! expanded section a new linked note opens in): while its title is typed, other
//! notes' titles that hold what is typed are offered below it (see
//! [`TitleCompletion`]), and Enter on a title another note already has
//! opens that note, as titles are unique within a file.

use std::time::Instant;

use notegraph_core::completion::TitleCompletion;
use notegraph_core::vim::Mode as VimMode;
use notegraph_core::NodeId;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::{App, Mode};
use crate::view::{Expanded, Focus, Pane};

impl App {
    /// The note being titled: it is in the focused editor, its cursor
    /// is in the title and typing would go there (not vim's normal
    /// mode).
    fn titling(&self) -> Option<NodeId> {
        let typing = !self.settings.vim || self.vim.mode() == VimMode::Insert;
        let editing = matches!(self.mode, Mode::Normal) && self.label.is_none();
        if !(typing && editing) {
            return None;
        }
        let id = self.focused_page()?;
        let page = self.file.document.page(&id)?;
        (page.log().is_none() && page.cursor().line == 0).then_some(id)
    }

    /// Brings the title completion up to date with the focused note: kept
    /// while its title is unchanged, found afresh when it changes, gone
    /// when the title is not being typed.
    pub(super) fn refresh_completion(&mut self) {
        let previous = self.completion.take();
        self.completion = self
            .titling()
            .and_then(|id| TitleCompletion::refresh(previous, &self.file.document, &id));
    }

    /// Handles `event` for the title completion. Returns whether it did:
    /// Tab fills in the chosen title (or the first), Up and Down choose
    /// one, Enter fills in one chosen by hand or else, on a title
    /// another note has, opens that note (see [`Self::open_titled`]), and Esc (without vim keys) hides the list.
    /// Anything else, Enter included, goes on as usual.
    pub(super) fn completion_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        let mods = self.mods();
        if mods.ctrl || mods.shift || mods.other() {
            return false;
        }
        self.refresh_completion();
        let Some(completion) = &mut self.completion else {
            return false;
        };
        let shown = completion.is_shown();
        match &event.logical_key {
            Key::Named(NamedKey::Tab) if shown => self.complete_title(None, now),
            Key::Named(NamedKey::ArrowDown) if shown => {
                completion.down();
                self.after_input(now);
            }
            Key::Named(NamedKey::ArrowUp) if shown => {
                if !completion.up() {
                    return false;
                }
                self.after_input(now);
            }
            Key::Named(NamedKey::Escape) if shown && !self.settings.vim => {
                completion.dismiss();
                self.after_input(now);
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(title) = completion.chosen().map(str::to_owned) {
                    self.fill_title(&title, now);
                } else {
                    return self.open_titled(now);
                }
            }
            _ => return false,
        }
        true
    }

    /// Fills option `index` (else the chosen one, else the first) into
    /// the focused note's title.
    pub(super) fn complete_title(&mut self, index: Option<usize>, now: Instant) {
        let Some(completion) = &mut self.completion else {
            return;
        };
        if let Some(index) = index {
            completion.select(index);
        }
        if let Some(title) = completion.completion().map(str::to_owned) {
            self.fill_title(&title, now);
        }
    }

    fn fill_title(&mut self, title: &str, now: Instant) {
        let Some(id) = self.focused_page() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            page.set_title(title);
            self.workspace.touch(&id);
            self.settle();
            self.changed(now);
        }
    }

    /// Enter on a title another note already has. A note that is only a
    /// title (a tag) folds into that note, its links moving there, and
    /// the note opens in its place: in the main panel, or as the expanded
    /// section on the link that moved. For one with text the title is refused: Enter
    /// does nothing but say so until the title changes. Returns whether
    /// Enter was used.
    fn open_titled(&mut self, now: Instant) -> bool {
        let Some(id) = self.focused_page() else {
            return false;
        };
        let document = &self.file.document;
        let Some(page) = document.page(&id) else {
            return false;
        };
        let Some(existing) = document.page_titled(page.title(), &id).cloned() else {
            return false;
        };
        if !page.is_title_only() {
            let title = page.title().trim().to_owned();
            self.set_status(format!(
                "\u{201c}{title}\u{201d} is taken: another note has that title"
            ));
            self.after_input(now);
            return true;
        }
        self.file.document.merge_into(&id, &existing);
        self.workspace.sync(&self.file.document);
        self.completion = None;
        match (self.focused_pane(), self.expanded.clone()) {
            (Some(Pane::Section), Some(expanded)) => self.expand_merged(expanded, existing, now),
            _ => self.open_page(&existing, now),
        }
        // The opened note's own title is not being typed: no list for it
        // until it is edited.
        self.refresh_completion();
        if let Some(completion) = &mut self.completion {
            completion.dismiss();
        }
        true
    }

    /// Shows `existing` in the expanded section in place of the tag that
    /// folded into it, on the link that moved there from the main note's
    /// paragraph.
    fn expand_merged(&mut self, expanded: Expanded, existing: NodeId, now: Instant) {
        let Some(primary) = self.workspace.primary().cloned() else {
            return;
        };
        let link = self
            .file
            .document
            .connections(&primary, expanded.main_line)
            .into_iter()
            .find(|c| c.page == existing)
            .map(|c| c.link);
        self.expanded = Some(Expanded {
            page: existing.clone(),
            link,
            line: 0,
            ..expanded
        });
        self.sync_expanded();
        let key = (existing.clone(), 0);
        self.section_stack
            .retain(|k| k.0 != expanded.page && *k != key);
        self.section_stack.insert(0, key);
        self.focus = Focus::Pane(Pane::Section);
        self.screen.reveal = link;
        self.workspace.touch(&existing);
        self.changed(now);
    }
}
