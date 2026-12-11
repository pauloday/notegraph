//! Keys on the map: vim keys (or, without vim, the arrows) to select,
//! move about and act on notes, and vim keys in the note typed into.
//!
//! Esc steps out a level at a time: from typing to the note's normal
//! mode, then to the note merely selected, then to nothing selected,
//! then out of the map.

use std::time::Instant;

use notegraph_core::grid::{self, Cell};
use notegraph_core::map_keys::{find_title, Dir, MapAction};
use notegraph_core::vim::{self, Action, Pattern};
use notegraph_core::{EditCommand, Motion, NodeId};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::map_undo;
use super::vim_keys::vim_key;
use super::{App, MenuAction, Mode};
use crate::graph::{self, GraphView, OVERVIEW_ZOOM};
use crate::view::{Rect, Scene};

/// How much one `+` or `-` zooms.
const ZOOM_STEP: f32 = 1.25;

/// The zoom `zo` goes to for the overview, against where it starts.
const OVERVIEW_TARGET: f32 = 0.75;

/// The share of the window `H J K L` pan by.
const PAN_SHARE: f32 = 0.25;

/// An arrow key as the `h j k l` it stands for, Shift giving `H J K L`.
fn arrow_letter(key: &Key, shift: bool) -> Option<char> {
    let c = match key {
        Key::Named(NamedKey::ArrowLeft) => 'h',
        Key::Named(NamedKey::ArrowDown) => 'j',
        Key::Named(NamedKey::ArrowUp) => 'k',
        Key::Named(NamedKey::ArrowRight) => 'l',
        _ => return None,
    };
    Some(if shift { c.to_ascii_uppercase() } else { c })
}

impl App {
    /// Whether keys go to the text of the note selected on the map.
    pub(super) fn typing_on_map(&self, view: &GraphView) -> bool {
        self.map_typing && self.map_note.is_some() && !view.reflowed()
    }

    /// A key while typing into note `id` on the map, whose text wraps at
    /// `columns`: with vim, its keys; Esc in normal mode (or, without
    /// vim, Esc) leaves the note selected.
    pub(super) fn map_text_key(
        &mut self,
        id: &NodeId,
        columns: usize,
        event: &KeyEvent,
        now: Instant,
    ) {
        let escape = event.logical_key == Key::Named(NamedKey::Escape);
        if !self.settings.vim {
            if escape {
                self.map_typing = false;
                self.after_input(now);
            } else {
                self.map_key(id, columns, event, now);
            }
            return;
        }
        let mods = self.mods();
        let actions = self.vim.key(vim_key(event, mods.ctrl, mods.other()));
        if actions == [Action::Pass] {
            return self.map_key(id, columns, event, now);
        }
        let Some(before) = self
            .map_document()
            .page(id)
            .map(|p| p.buffer().lines().to_vec())
        else {
            return;
        };
        for action in actions {
            self.map_vim_action(id, columns, action);
        }
        let edited = self
            .map_document()
            .page(id)
            .is_some_and(|p| p.buffer().lines() != before.as_slice());
        if edited {
            self.map_note_edited(id, now);
        } else {
            self.after_input(now);
        }
    }

    fn map_vim_action(&mut self, id: &NodeId, columns: usize, action: Action) {
        let paste = match action {
            Action::Paste => self.clipboard_text(),
            _ => None,
        };
        let Some(page) = self.map_document_mut().page_mut(id) else {
            return;
        };
        match action {
            Action::Edit(command) => page.apply(command, columns),
            Action::Copy | Action::Cut => {
                let text = page.buffer().selected_text();
                if action == Action::Cut && text.is_some() {
                    page.apply(EditCommand::Backspace, columns);
                }
                if let Some(text) = text.filter(|t| !t.is_empty()) {
                    self.copy(&text);
                }
            }
            Action::Paste => {
                if let Some(text) = paste {
                    page.insert(&text);
                }
            }
            Action::Collapse => page.set_cursor(page.cursor()),
            Action::Search { pattern, forward } => {
                let found = vim::find(
                    page.buffer().lines(),
                    page.cursor(),
                    &Pattern::new(&pattern),
                    forward,
                );
                match found {
                    Some(at) => page.set_cursor(at),
                    None => self.set_status(format!("Not found: {pattern}")),
                }
            }
            Action::Escape => {
                self.vim.reset();
                self.map_typing = false;
            }
            Action::Pass => {}
        }
    }

    /// A key on the map with nothing typed into: vim's map keys, or
    /// without vim the arrows, Enter and Esc.
    pub(super) fn map_nav_key(&mut self, event: &KeyEvent, now: Instant) {
        // Ctrl+Z undoes the last move at this zoom.
        if self.command(event) == Some(EditCommand::Undo) {
            self.undo_map_move(now);
            return self.request_redraw();
        }
        let mods = self.mods();
        let key = match arrow_letter(&event.logical_key, mods.shift) {
            Some(c) if !mods.ctrl && !mods.other() => vim::Key::Char(c),
            _ if self.settings.vim => vim_key(event, mods.ctrl, mods.other()),
            _ => match &event.logical_key {
                Key::Named(NamedKey::Enter) => vim::Key::Enter,
                Key::Named(NamedKey::Escape) => vim::Key::Escape,
                _ => return,
            },
        };
        for action in self.map_keys.key(key) {
            self.map_action(action, now);
        }
        self.request_redraw();
    }

    /// Runs `f` on the map's view, if the map is showing.
    pub(super) fn with_view(&mut self, f: impl FnOnce(&mut GraphView, &Scene)) {
        let Mode::Graph(view) = &self.mode else {
            return;
        };
        let mut view = view.clone();
        f(&mut view, &self.scene());
        if let Mode::Graph(shown) = &mut self.mode {
            *shown = view;
        }
    }

    /// The map's view, if it is showing.
    fn shown_view(&self) -> Option<GraphView> {
        match &self.mode {
            Mode::Graph(view) => Some(view.clone()),
            _ => None,
        }
    }

    /// Every note in grid order: row by row, left to right.
    fn grid_order(&self) -> Vec<NodeId> {
        let mut cells: Vec<(NodeId, Cell)> = grid::cells(&self.file.document).into_iter().collect();
        cells.sort_by_key(|(_, c)| (c.row, c.col));
        cells.into_iter().map(|(id, _)| id).collect()
    }

    /// The notes linked to `page`, either way, in grid order.
    fn linked_notes(&self, page: &NodeId) -> Vec<NodeId> {
        let linked: Vec<&NodeId> = self
            .file
            .document
            .links()
            .iter()
            .filter_map(|l| match &l.ends {
                [a, b] if a.page == *page && b.page != *page => Some(&b.page),
                [a, b] if b.page == *page && a.page != *page => Some(&a.page),
                _ => None,
            })
            .collect();
        self.grid_order()
            .into_iter()
            .filter(|id| linked.contains(&id))
            .collect()
    }

    /// The selected note's frame on screen, or a point in the middle of
    /// the window.
    fn selected_rect(&self, view: &GraphView) -> Rect {
        let scene = self.scene();
        let node = self
            .map_note
            .as_ref()
            .and_then(|id| view.nodes(&scene).into_iter().find(|n| n.page == *id));
        match node {
            Some(node) => node.rect,
            None => Rect {
                x: scene.width / 2.0,
                y: scene.height / 2.0,
                w: 0.0,
                h: 0.0,
            },
        }
    }

    /// Selects `id` on the map, opening it as the main note, and pans to
    /// show it.
    fn select_on_map(&mut self, id: NodeId, now: Instant) {
        self.leave_label();
        self.map_typing = false;
        if self.workspace.primary() != Some(&id) {
            self.open_page(&id, now);
        }
        self.map_note = Some(id.clone());
        self.with_view(|view, scene| view.reveal(scene, &id));
    }

    /// Zooms to `target`, about the selected note, keeping it in view.
    fn zoom_to(&mut self, target: f32) {
        let Some(view) = self.shown_view() else {
            return;
        };
        let r = self.selected_rect(&view);
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let note = self.map_note.clone();
        self.with_view(|view, scene| {
            view.zoom_at(scene, target / view.zoom, at);
            if let Some(note) = &note {
                view.reveal(scene, note);
            }
        });
    }

    /// A zoom command key: one wheel notch's worth of zoom in
    /// (`closer`) or out, about the window's centre, by the same
    /// [`GraphView::zoom_at`] call the wheel makes, so the overview
    /// thresholds behave identically.
    pub(super) fn zoom_key(&mut self, closer: bool) {
        let Mode::Graph(view) = &self.mode else {
            return;
        };
        let mut view = view.clone();
        let scene = self.scene();
        let at = (scene.width / 2.0, scene.height / 2.0);
        let factor = if closer {
            super::ZOOM_STEP
        } else {
            1.0 / super::ZOOM_STEP
        };
        view.zoom_at(&scene, factor, at);
        if view.reflowed() {
            // Labels are hidden in the overviews.
            self.leave_label();
        }
        self.enter_mode(Mode::Graph(view));
        self.request_redraw();
    }

    /// Switches between the overview and full size.
    fn toggle_overview(&mut self) {
        let Some(view) = self.shown_view() else {
            return;
        };
        let target = if view.reflowed() {
            1.0
        } else {
            OVERVIEW_ZOOM * OVERVIEW_TARGET
        };
        self.zoom_to(target);
    }

    /// Starts typing into the selected note: at full size, in vim's
    /// normal mode or with `insert` in insert mode.
    fn edit_on_map(&mut self, insert: bool, now: Instant) {
        if self.map_note.is_none() {
            return;
        }
        if self.shown_view().is_some_and(|v| v.reflowed()) {
            self.zoom_to(1.0);
        }
        self.map_typing = true;
        if insert {
            self.vim.insert();
        } else {
            self.vim.reset();
        }
        self.after_input(now);
    }

    fn map_action(&mut self, action: MapAction, now: Instant) {
        let Some(view) = self.shown_view() else {
            return;
        };
        let selected = self.map_note.clone();
        match action {
            MapAction::Select(dir) => {
                let nodes = view.nodes(&self.scene());
                let from = self.selected_rect(&view);
                let next = match &selected {
                    Some(_) => graph::nearest(&nodes, &from, dir),
                    None => view.nearest_to(&self.scene(), (from.x, from.y)),
                };
                if let Some(id) = next {
                    self.select_on_map(id, now);
                }
            }
            MapAction::Pan(dir) => {
                let (sx, sy) = dir.step();
                self.with_view(|view, scene| {
                    let dx = -(sx as f32) * scene.width * PAN_SHARE;
                    let dy = -(sy as f32) * scene.height * PAN_SHARE;
                    view.pan(scene, dx, dy);
                });
            }
            MapAction::Step { forward } => {
                let order = self.grid_order();
                let at = selected.and_then(|id| order.iter().position(|o| *o == id));
                let next = match at {
                    Some(i) if forward => (i + 1).min(order.len().saturating_sub(1)),
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                if let Some(id) = order.get(next) {
                    self.select_on_map(id.clone(), now);
                }
            }
            MapAction::Linked { forward } => self.step_linked(forward, now),
            MapAction::First | MapAction::Last => {
                let order = self.grid_order();
                let id = match action {
                    MapAction::First => order.first(),
                    _ => order.last(),
                };
                if let Some(id) = id {
                    self.select_on_map(id.clone(), now);
                }
            }
            MapAction::Centre => {
                if let Some(id) = selected {
                    self.with_view(|view, scene| view.centre_on(scene, &id));
                }
            }
            MapAction::Zoom { closer } => {
                let factor = if closer { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
                self.zoom_to(view.zoom * factor);
            }
            MapAction::Overview => self.toggle_overview(),
            MapAction::Find {
                pattern,
                forward,
                again,
            } => {
                let order = self.grid_order();
                let titles: Vec<&str> = order
                    .iter()
                    .map(|id| self.file.document.page(id).map_or("", |p| p.title()))
                    .collect();
                let current = selected.and_then(|id| order.iter().position(|o| *o == id));
                match find_title(&titles, current, &pattern, forward, again) {
                    Some(i) => self.select_on_map(order[i].clone(), now),
                    None => self.set_status(format!("No note titled: {pattern}")),
                }
            }
            MapAction::Open => {
                if let Some(id) = selected {
                    self.open_from_map(&id, now);
                }
            }
            MapAction::Edit => self.edit_on_map(false, now),
            MapAction::Insert { after } => {
                self.edit_on_map(true, now);
                if let (true, Some(id)) = (after && self.map_typing, &self.map_note) {
                    if let Some(page) = self.file.document.page_mut(id) {
                        page.apply(EditCommand::Move(Motion::Right), usize::MAX);
                    }
                }
            }
            MapAction::NewNote => self.new_note_at_cursor(selected, now),
            MapAction::StartMove => {
                let pinned = selected
                    .as_ref()
                    .is_some_and(|id| self.pins.iter().any(|p| p.note == *id));
                if selected.is_none() || pinned {
                    self.map_keys.reset();
                    if pinned {
                        self.set_status("A pinned note keeps its place: unpin it with gp");
                    }
                } else if !view.reflowed() {
                    self.toggle_overview();
                }
            }
            MapAction::Move(dir) => {
                if let Some(id) = selected {
                    self.move_on_grid(&id, dir, now);
                }
            }
            MapAction::Pin => {
                if let Some(id) = selected {
                    if self.pins.iter().any(|p| p.note == id) {
                        self.pins.retain(|p| p.note != id);
                    } else {
                        self.pin_note(id);
                    }
                }
            }
            MapAction::Delete => {
                let notes: Vec<NodeId> = view.selected.iter().cloned().collect();
                if !notes.is_empty() {
                    // The whole selection is deleted, after asking.
                    self.map = Some(view);
                    self.ask_delete(notes);
                } else if let Some(id) = selected {
                    self.map = Some(view);
                    self.ask_delete(vec![id]);
                }
            }
            MapAction::Palette => self.open_keyboard_menu(true),
            MapAction::Undo => self.undo_map_move(now),
            MapAction::Escape => {
                // Esc clears the selection first, then steps out as before.
                if !view.selected.is_empty() {
                    self.with_view(|view, _| view.selected.clear());
                } else if selected.is_some() {
                    self.map_note = None;
                    self.map_hub = None;
                } else {
                    self.map_keys.reset();
                    self.enter_mode(Mode::Normal);
                }
            }
            MapAction::Pass => {}
        }
    }

    /// `]` and `[`: the next or previous of the notes linked to the one
    /// they started from, going round.
    fn step_linked(&mut self, forward: bool, now: Instant) {
        let Some(current) = self.map_note.clone() else {
            return;
        };
        // Keep going round the same note's links while on one of them.
        let hub = self
            .map_hub
            .clone()
            .filter(|hub| *hub == current || self.linked_notes(hub).contains(&current))
            .unwrap_or_else(|| current.clone());
        let linked = self.linked_notes(&hub);
        if linked.is_empty() {
            self.set_status("No linked notes");
            return;
        }
        let at = linked.iter().position(|id| *id == current);
        let count = linked.len();
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
        };
        self.select_on_map(linked[next].clone(), now);
        self.map_hub = Some(hub);
    }

    /// Moves `id` one cell `dir` on the grid, swapping with the note
    /// there; the screen follows the grid's shift. When `id` is in a
    /// selection of several, every selected note moves with it.
    fn move_on_grid(&mut self, id: &NodeId, dir: Dir, now: Instant) {
        let mut moving = vec![id.clone()];
        if let Some(view) = self.shown_view() {
            if view.selected.len() > 1 && view.selected.contains(id) {
                moving = view.selected.iter().cloned().collect();
            }
        }
        let (dx, dy) = dir.step();
        let mut shift = None;
        for note in &moving {
            let Some(from) = grid::cells(&self.file.document).get(note).copied() else {
                continue;
            };
            let to = Cell {
                col: from.col + dx,
                row: from.row + dy,
            };
            if let Some(found) = grid::move_note(&mut self.file.document, note, to) {
                shift.get_or_insert(found);
            }
        }
        let Some(shift) = shift else {
            return;
        };
        let id = id.clone();
        self.with_view(|view, scene| {
            view.follow_shift(scene, shift);
            view.reveal(scene, &id);
        });
        self.changed(now);
    }

    /// The group-checklist command: builds (or updates) one checklist
    /// note for `group` — the selected note's group when `group` is
    /// none, else the group under the pointer — after a confirm dialog,
    /// then selects the note on the map.
    pub(super) fn group_checklist(&mut self, group: Option<NodeId>, now: Instant) {
        let group = group.or_else(|| {
            self.map_note
                .as_ref()
                .and_then(|id| grid::group_of(&self.file.document, id))
        });
        let group = group.or_else(|| {
            let view = self.map.clone().or_else(|| match &self.mode {
                Mode::Graph(view) => Some(view.clone()),
                _ => None,
            })?;
            let (x, y) = self.pointer_xy();
            view.group_at(&self.scene(), x, y)
        });
        let Some(group) = group else {
            self.set_status("No group under the cursor");
            return;
        };
        let Some(g) = self.file.document.group(&group).cloned() else {
            return;
        };
        let count = grid::notes_in_group(&self.file.document, &g).len();
        let name = g.label.clone().unwrap_or_else(|| "the group".to_owned());
        let question = format!(
            "Make a checklist note for \u{201c}{name}\u{201d}? ({count} notes, one - [ ] line each, linked)"
        );
        // Back on the map whatever the answer, as the command left it.
        let back_to_map = |app: &mut App| {
            if let Some(view) = app.map.take() {
                app.enter_mode(Mode::Graph(view));
            }
        };
        match crate::dialog::confirm(&question) {
            Ok(true) => {}
            Ok(false) => {
                back_to_map(self);
                self.set_status("Cancelled");
                return;
            }
            Err(err) => {
                back_to_map(self);
                self.dialog_failed(&err);
                return;
            }
        }
        let Some(checklist) = self.file.document.group_checklist(&group) else {
            return;
        };
        self.workspace.touch(&checklist);
        self.changed(now);
        back_to_map(self);
        self.map_note = Some(checklist.clone());
        self.map_typing = false;
        self.with_view(|view, scene| view.reveal(scene, &checklist));
        self.set_status(format!("Checklist note for \u{201c}{name}\u{201d}"));
    }

    /// `o`: a new note, in the grid cell under the pointer, typed into.
    /// The pointer unset (the window never saw it), in the first free
    /// cell right of `beside` in its row instead.
    fn new_note_at_cursor(&mut self, beside: Option<NodeId>, now: Instant) {
        let Some(view) = self.shown_view() else {
            return;
        };
        self.map = Some(view);
        self.enter_mode(Mode::Normal);
        self.run_menu_action(MenuAction::NewNote, None, None, now);
        let Some(page) = self.map_note.clone() else {
            return;
        };
        let (x, y) = self.pointer_xy();
        let cell = if x >= 0.0 && y >= 0.0 {
            self.shown_view()
                .map(|view| view.cell_under(&self.scene(), x, y))
        } else {
            None
        };
        let cell = cell.or_else(|| {
            let cells = grid::cells(&self.file.document);
            let mut cell = beside.and_then(|b| cells.get(&b).copied())?;
            cell.col += 1;
            while cells.iter().any(|(id, c)| *c == cell && *id != page) {
                cell.col += 1;
            }
            Some(cell)
        });
        if let Some(cell) = cell {
            if let Some(shift) = grid::move_note(&mut self.file.document, &page, cell) {
                self.with_view(|view, scene| view.follow_shift(scene, shift));
            }
        }
        // Typed into at full size, in insert mode.
        self.edit_on_map(true, now);
        self.with_view(|view, scene| view.reveal(scene, &page));
    }


    /// The map's view whether it is showing or kept aside under an
    /// overlay, if either.
    pub(super) fn map_view_any(&self) -> Option<GraphView> {
        match &self.mode {
            Mode::Graph(view) => Some(view.clone()),
            _ => self.map.clone(),
        }
    }

    /// Runs `f` on the map's view whether it is showing or kept aside
    /// under an overlay, if either.
    fn with_map_view(&mut self, f: impl FnOnce(&mut GraphView, &Scene)) {
        if matches!(self.mode, Mode::Graph(_)) {
            return self.with_view(f);
        }
        let Some(mut view) = self.map.clone() else {
            return;
        };
        let scene = self.scene();
        f(&mut view, &scene);
        self.map = Some(view);
    }

    /// Selects every note in the group under the pointer (else the
    /// selected note's group) on the map: the "select all in group"
    /// command.
    pub(super) fn select_group_at_pointer(&mut self, now: Instant) {
        let Some(view) = self.map_view_any() else {
            return;
        };
        let scene = self.scene();
        let (x, y) = self.pointer_xy();
        let group = view.group_at(&scene, x, y).or_else(|| {
            self.map_note
                .as_ref()
                .and_then(|id| grid::group_of(&self.file.document, id))
        });
        let Some(group) = group else {
            self.set_status("No group under the pointer");
            return;
        };
        self.with_map_view(|view, scene| view.select_group(scene, &group));
        self.after_input(now);
    }

    /// Runs a cell command key on the map (see `keymap::COMMAND_KEYS`):
    /// the selected note's cell splits along `axis`. Whether `action`
    /// was one of them.
    pub(super) fn map_cell_command(&mut self, action: &MenuAction, now: Instant) -> bool {
        let axis = match action {
            MenuAction::SplitCellHorizontal => grid::Axis::Horizontal,
            MenuAction::SplitCellVertical => grid::Axis::Vertical,
            _ => return false,
        };
        self.split_selected_cell(axis, now);
        true
    }

    /// Splits the selected note's cell along `axis`, keeping the note in
    /// view; the map's undo chain keeps where everything sat before.
    fn split_selected_cell(&mut self, axis: grid::Axis, now: Instant) {
        let Some(id) = self.map_note.clone() else {
            self.set_status("Select a note first");
            return;
        };
        let Some(cell) = grid::cells(&self.file.document).get(&id).copied() else {
            return;
        };
        let before = grid::places(&self.file.document);
        if grid::split_cell(&mut self.file.document, cell, axis).is_none() {
            return;
        }
        let path = self.full_path.clone();
        self.record_undo(map_undo::MapUndo::Places(vec![(path, before)]));
        self.with_view(|view, scene| view.reveal(scene, &id));
        self.changed(now);
    }

    /// Leaves the map for the editor, on note `id`.
    pub(super) fn open_from_map(&mut self, id: &NodeId, now: Instant) {
        self.leave_label();
        self.map = None;
        self.map_note = None;
        self.map_keys.reset();
        self.enter_mode(Mode::Normal);
        self.open_page(id, now);
        self.focus = crate::view::Focus::Pane(crate::view::Pane::Primary);
        self.after_input(now);
    }
}
