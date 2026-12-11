//! The global checklist: every checkbox in every note, listed in one
//! overlay over the window (the `overlay::ListPicker` shared with the
//! index switcher). Space ticks or clears the highlighted checkbox,
//! writing through to its note; Enter opens that note in the editor,
//! the cursor on the checkbox's paragraph; Esc closes. The header above
//! the list counts the open ones of the total. The list is built when
//! the checklist opens and dropped when it closes.

use std::time::Instant;

use notegraph_core::buffer::ParagraphKey;
use notegraph_core::{Cursor, Document, NodeId, Theme};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::{App, Mode};
use crate::canvas::Canvas;
use crate::keymap::Shortcut;
use crate::overlay::{ListItem, ListKey, ListOutcome, ListPicker, PICKER_TOP};
use crate::view::{draw_chars, Focus, Fonts, Metrics, Pane};

/// What a checklist row carries: the note and the checkbox's paragraph
/// key, so the row finds it again after edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CheckItem {
    page: NodeId,
    key: ParagraphKey,
}

/// The checklist's list: every checkbox in `document`, in document
/// order, each labelled with its tick and its note's title.
fn picker_for(document: &Document) -> ListPicker<CheckItem> {
    let items = document
        .checkboxes()
        .into_iter()
        .map(|c| {
            let title = document
                .page(&c.page)
                .map(|p| document.shown_title(p).trim().to_owned())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Untitled".to_owned());
            let box_mark = if c.checked { "[x]" } else { "[ ]" };
            ListItem::new(
                format!("{box_mark} {} — {title}", c.text),
                CheckItem {
                    page: c.page,
                    key: c.key,
                },
            )
        })
        .collect();
    ListPicker::new("type to filter the checklist", items).with_action("Space: tick or clear")
}

/// Ticks or clears the checkbox `item` names, through the page it is
/// in. Returns whether it changed.
fn toggle(document: &mut Document, item: &CheckItem) -> bool {
    let Some(page) = document.page_mut(&item.page) else {
        return false;
    };
    let Some(line) = page.line_of(item.key) else {
        return false;
    };
    page.toggle_check(line)
}

/// The note and line `item` names, to open it at that paragraph.
fn open_target(document: &Document, item: &CheckItem) -> Option<(NodeId, usize)> {
    let line = document.page(&item.page)?.line_of(item.key)?;
    Some((item.page.clone(), line))
}

/// Draws the checklist's header above the picker: how many of the
/// document's checkboxes are open.
pub(super) fn draw_header(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    m: &Metrics,
    theme: &Theme,
    width: f32,
    document: &Document,
) {
    let boxes = document.checkboxes();
    let open = boxes.iter().filter(|c| !c.checked).count();
    let text = format!("Checklist: {open} of {} open", boxes.len());
    let w = text.chars().count() as f32 * m.advance();
    let y = m.px(PICKER_TOP) - m.line_height() - m.px(8.0);
    draw_chars(
        canvas,
        &mut fonts.regular,
        m,
        &text,
        ((width - w) / 2.0).max(0.0),
        y.max(0.0),
        theme.dim.0,
    );
}

impl App {
    /// Opens the global checklist over the window.
    pub(super) fn open_checklist(&mut self, now: Instant) {
        let picker = picker_for(&self.file.document);
        self.enter_mode(Mode::Checklist(Box::new(picker)));
        self.blink.restart(now);
    }

    /// A key while the checklist shows.
    pub(super) fn checklist_key(
        &mut self,
        mut picker: Box<ListPicker<CheckItem>>,
        event: &KeyEvent,
        now: Instant,
    ) {
        if self.shortcut(event) == Some(Shortcut::Paste) {
            if let Some(text) = self.clipboard_text() {
                picker.insert(&text);
            }
            self.enter_mode(Mode::Checklist(picker));
            return;
        }
        let key = match &event.logical_key {
            Key::Named(NamedKey::Escape) => ListKey::Escape,
            Key::Named(NamedKey::Enter) => ListKey::Enter,
            Key::Named(NamedKey::Space) => ListKey::Action,
            _ => match self.dialog_motion(event).or_else(|| self.command(event)) {
                Some(command) => ListKey::Edit(command),
                None => {
                    self.enter_mode(Mode::Checklist(picker));
                    return;
                }
            },
        };
        let outcome = picker.key(key);
        self.checklist_outcome(picker, outcome, now);
    }

    /// What a key or click did in the checklist: choose, toggle, stay or
    /// close.
    pub(super) fn checklist_outcome(
        &mut self,
        picker: Box<ListPicker<CheckItem>>,
        outcome: ListOutcome<CheckItem>,
        now: Instant,
    ) {
        match outcome {
            ListOutcome::Stay => self.enter_mode(Mode::Checklist(picker)),
            ListOutcome::Closed => {}
            ListOutcome::Chosen(item) => self.checklist_open(item, now),
            ListOutcome::Action(item) => {
                // The list is rebuilt, keeping what was typed: ticking
                // changes the counts and the labels.
                let typed = picker.text().to_owned();
                if toggle(&mut self.file.document, &item) {
                    self.changed(now);
                }
                let mut fresh = picker_for(&self.file.document);
                fresh.insert(&typed);
                self.enter_mode(Mode::Checklist(Box::new(fresh)));
            }
        }
    }

    /// Enter on a checklist row: opens its note in the editor, the
    /// cursor on the checkbox's paragraph.
    fn checklist_open(&mut self, item: CheckItem, now: Instant) {
        let Some((page, line)) = open_target(&self.file.document, &item) else {
            return;
        };
        self.map = None;
        self.map_note = None;
        self.enter_mode(Mode::Normal);
        self.open_page(&page, now);
        if let Some(p) = self.file.document.page_mut(&page) {
            p.set_cursor(Cursor { line, col: 0 });
        }
        self.focus = Focus::Pane(Pane::Primary);
        self.after_input(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notegraph_core::Document;

    fn document() -> (Document, Vec<(NodeId, bool, String)>) {
        let mut doc = Document::new();
        let root = doc.pages()[0].id().clone();
        doc.page_mut(&root)
            .unwrap()
            .insert("Root\n- [ ] milk\n- [x] eggs");
        let other = doc.create_page();
        doc.page_mut(&other).unwrap().insert("Shop\n- [ ] bread");
        let expected = doc
            .checkboxes()
            .iter()
            .map(|c| (c.page.clone(), c.checked, c.text.clone()))
            .collect();
        (doc, expected)
    }

    #[test]
    fn the_picker_lists_every_checkbox_with_its_note() {
        let (doc, _) = document();
        let picker = picker_for(&doc);
        assert_eq!(
            picker.labels(),
            ["[ ] milk — Root", "[x] eggs — Root", "[ ] bread — Shop"]
        );
    }

    #[test]
    fn toggling_from_the_list_writes_through_to_the_source_note() {
        let (mut doc, expected) = document();
        assert_eq!(
            expected,
            [
                (doc.pages()[0].id().clone(), false, "milk".to_owned()),
                (doc.pages()[0].id().clone(), true, "eggs".to_owned()),
                (doc.pages()[1].id().clone(), false, "bread".to_owned()),
            ]
        );
        let picker = picker_for(&doc);
        let (_, item) = picker.selected().unwrap();
        assert!(toggle(&mut doc, item));
        let boxes = doc.checkboxes();
        assert!(boxes[0].checked, "milk ticked");
        assert_eq!(boxes[0].text, "milk");
        // The key still names the paragraph after the edit.
        let line = doc.page(&item.page).unwrap().line_of(item.key).unwrap();
        assert!(doc
            .page(&item.page)
            .unwrap()
            .buffer()
            .line(line)
            .contains("milk"));
    }

    #[test]
    fn enter_opens_the_note_at_the_checkboxs_paragraph() {
        let (doc, _) = document();
        let picker = picker_for(&doc);
        let (_, item) = picker.selected().unwrap();
        let (page, line) = open_target(&doc, item).unwrap();
        assert_eq!(page, doc.pages()[0].id().clone());
        assert_eq!(line, 1, "milk is the root's first paragraph");
    }

    #[test]
    fn the_action_key_toggles_without_closing_and_keeps_the_filter() {
        let (mut doc, _) = document();
        let mut picker = picker_for(&doc);
        picker.insert("bre");
        assert_eq!(picker.labels(), ["[ ] bread — Shop"]);
        let outcome = picker.key(ListKey::Action);
        let ListOutcome::Action(item) = outcome else {
            panic!("the action key acts on the highlighted item");
        };
        assert!(toggle(&mut doc, &item));
        // Rebuilt as the app does, keeping what was typed.
        let mut fresh = picker_for(&doc);
        fresh.insert("bre");
        assert_eq!(
            fresh.labels(),
            ["[x] bread — Shop"],
            "ticked, still filtered"
        );
    }
}
