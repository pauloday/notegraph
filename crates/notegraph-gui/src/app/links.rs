//! Links in the app: adding a link from the gutter (pick a note, or make
//! a new one), moving and removing an expanded section's link from the
//! gutter, editing labels, and the right-click menu and the note pickers.

use web_time::Instant;

use notegraph_core::session::{toggle_side_pin, SideTab, MAX_SIDE_PINS};
use notegraph_core::settings::{BorderTheme, Wallpaper, NOTE_HEIGHT, NOTE_WIDTH};
use notegraph_core::{Cursor, EditCommand, NodeId, Page, TextBuffer};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

use super::{scratch, App, Mode, Purpose, Target};
use crate::graph::GraphView;
use crate::keymap::Shortcut;
use crate::overlay::{
    Choice, ColorChoices, Confirm, ListItem, ListPicker, MapNote, Menu, MenuAction, MenuSpec,
    PickItem, Picker,
};

use crate::view::{Expanded, Focus, Hit, LinkRef, Pane, Panel, Side};

/// The reminder in the empty field of the picker the gutter opens.
const ADD_LINK_HINT: &str = "Enter: new note, titled as typed · Tab completes";

impl App {
    /// The paragraph under the pointer (`hit`), as (page, line): what the
    /// menu acts on. The primary cursor's paragraph if there is none.
    pub(super) fn paragraph_at(&self, hit: &Hit) -> Option<(NodeId, usize)> {
        let scene = self.scene();
        let primary = scene.primary()?.id().clone();
        match hit {
            Hit::Text { pane, cursor } => {
                let page = scene.page_in(*pane)?.id().clone();
                Some((page, cursor.line))
            }
            Hit::Band {
                side: Side::Main,
                line,
            } => Some((primary, *line)),
            Hit::Band {
                side: Side::Section,
                line,
            } => Some((scene.page_in(Pane::Section)?.id().clone(), *line)),
            Hit::Section(index) => {
                let c = self.screen.section(&scene, *index)?;
                Some((c.page, c.line))
            }
            _ => Some((primary, scene.current_line())),
        }
    }

    /// The link under the pointer (`hit`): a section's, a label's, or the
    /// expanded one's while it is open.
    fn link_at(&self, hit: &Hit) -> Option<LinkRef> {
        let scene = self.scene();
        match hit {
            Hit::Section(index) | Hit::Pin(index) => self.screen.section(&scene, *index)?.link,
            Hit::Label { link, .. } => Some(link.clone()),
            _ => scene.expanded_link().map(LinkRef::Doc),
        }
    }

    /// The menu rows recoloring `page` and `link`, with their colors now.
    fn color_choices(
        &self,
        page: Option<&NodeId>,
        link: Option<LinkRef>,
        group: Option<&NodeId>,
    ) -> ColorChoices {
        let document = &self.file.document;
        ColorChoices {
            group: group
                .and_then(|id| document.group(id))
                .map(|g| g.color.clone()),
            group_kind: group.and_then(|id| document.group(id)).map(|g| g.kind),
            group_border: group.and_then(|id| document.group(id)).map(|g| g.border),
            note: page
                .and_then(|id| self.page_in_any_file(id))
                .map(|p| p.color().map(str::to_owned)),
            link: link
                .and_then(|l| l.doc())
                .and_then(|id| document.link(id))
                .map(|l| l.color.clone()),
            unlink: false,
            scratch_shown: self.scratch_shown,
            on_scratch: false,
            scratch_group: self.scratch_in_group(),
            links_hidden: self.links_hidden,
        }
    }

    /// Hides every link on the map but the selected note's, or shows
    /// them all again.
    fn toggle_links(&mut self) {
        self.links_hidden = !self.links_hidden;
        let view = match &mut self.mode {
            Mode::Graph(view) => Some(view),
            _ => self.map.as_mut(),
        };
        if let Some(view) = view {
            view.links_hidden = self.links_hidden;
        }
        self.set_status(match self.links_hidden {
            true => "Links hidden: only the selected note's show",
            false => "Every link shown",
        });
        self.request_redraw();
    }

    /// Gives `page` (or `link`) canvas preset color `preset`, or none.
    /// Inter-canvas edges have no color, so they are left alone. A page
    /// in a linked canvas is recolored in that canvas's file.
    fn recolor(
        &mut self,
        page: Option<NodeId>,
        link: Option<LinkRef>,
        preset: Option<u8>,
        now: Instant,
    ) {
        let color = preset.map(|n| n.to_string());
        if let Some(page) = page {
            if let Some(note) = self.file.document.page_mut(&page) {
                note.set_color(color);
            } else if let Some(other) = self
                .others
                .iter_mut()
                .find(|o| o.canvas.document.page(&page).is_some())
            {
                if let Some(note) = other.canvas.document.page_mut(&page) {
                    note.set_color(color);
                }
                if !self.linked_dirty.contains(&other.id) {
                    self.linked_dirty.push(other.id.clone());
                }
            } else {
                return;
            }
        } else if let Some(LinkRef::Doc(link)) = link {
            self.file.document.set_link_color(link, color);
        } else {
            return;
        }
        self.changed(now);
    }

    /// Gives `page` its own border theme. A page in a linked canvas is
    /// changed in that canvas's file.
    fn set_note_border(&mut self, page: Option<NodeId>, theme: BorderTheme, now: Instant) {
        let Some(page) = page else {
            return;
        };
        if let Some(note) = self.file.document.page_mut(&page) {
            note.set_border(Some(theme));
        } else if let Some(other) = self
            .others
            .iter_mut()
            .find(|o| o.canvas.document.page(&page).is_some())
        {
            if let Some(note) = other.canvas.document.page_mut(&page) {
                note.set_border(Some(theme));
            }
            if !self.linked_dirty.contains(&other.id) {
                self.linked_dirty.push(other.id.clone());
            }
        } else {
            return;
        }
        self.changed(now);
    }

    /// The canvas view's menu, from a right click: over a linked canvas,
    /// at any zoom, that canvas becomes the active file first, so the
    /// menu is the one the file opened has there and every command in it
    /// works on that canvas (its "Map ›" adds "Open in new window" and
    /// "Unlink canvas").
    pub(super) fn open_map_menu_at_pointer(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        let at = match &self.mode {
            Mode::Graph(view) => view.canvas_at(&self.scene(), x, y),
            _ => return,
        };
        if !at.as_str().is_empty() {
            self.switch_to(&at, now);
        }
        self.open_map_menu(false);
    }

    /// The canvas view's menu: at the pointer, for the note, label or
    /// group under it; or, from the `keyboard`, for the selected note
    /// (the background, with none).
    pub(super) fn open_map_menu(&mut self, keyboard: bool) {
        let Mode::Graph(view) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        let nodes = view.nodes(&self.scene());
        let ((x, y), page, link) = if keyboard {
            let (width, height) = self.window_size();
            let selected = self
                .map_note
                .as_ref()
                .and_then(|id| nodes.iter().find(|n| n.page == *id));
            let inset = self.metrics.px(8.0);
            let at = selected.map_or((width / 3.0, height / 3.0), |n| {
                (n.rect.x.max(0.0) + inset, n.rect.y.max(0.0) + inset)
            });
            (at, selected.map(|n| n.page.clone()), None)
        } else {
            let (x, y) = self.pointer_xy();
            // The topmost note there: pinned ones are drawn last.
            let page = nodes
                .iter()
                .rev()
                .find(|n| n.rect.contains(x, y))
                .map(|n| n.page.clone());
            let link = match view.hit(&self.scene(), x, y, None, self.map_note.as_ref()) {
                crate::graph::MapHit::Label(link, _) => Some(link),
                _ => None,
            };
            ((x, y), page, link)
        };
        // The group there, the note's or label's or the background's.
        self.grouping = None;
        self.group_resizing = None;
        self.menu_group = view.group_at(&self.scene(), x, y);
        let mut colors = self.color_choices(page.as_ref(), link.clone(), self.menu_group.as_ref());
        // On a linked canvas, now the active one, the menu can open it in
        // a window of its own or unlink it.
        self.menu_canvas = (!self.active.as_str().is_empty()).then(|| self.active.clone());
        colors.unlink = self.menu_canvas.is_some();
        colors.on_scratch = self.active.as_str() == scratch::SCRATCH;
        let (width, height) = self.window_size();
        // The note may live in a linked canvas's file, not the root's.
        let title = page
            .as_ref()
            .and_then(|id| self.page_in_any_file(id))
            .map(|p| p.title().to_owned());
        let pinned = page
            .as_ref()
            .is_some_and(|id| self.pins.iter().any(|p| p.note == *id));
        let border = page
            .as_ref()
            .and_then(|id| self.page_in_any_file(id))
            .and_then(|p| p.border());
        // Only notes in the open file are resized, so only they reset.
        let resized = page
            .as_ref()
            .and_then(|id| self.file.document.page(id))
            .is_some_and(|p| p.dimensions().is_some());
        let note = title.as_deref().map(|title| MapNote {
            title,
            pinned,
            border,
            resized,
        });
        // The notes' sizes; the overview has no use for their height.
        let note_height = (!view.reflowed()).then_some(self.settings.note_height);
        let sizes = Some((self.settings.note_width, note_height));
        let mut menu = Menu::map(
            &colors,
            note,
            sizes,
            view.reflowed(),
            x,
            y,
            width,
            height,
            &self.metrics,
        )
        .with_pointer(self.pointer_xy());
        menu.set_key_hints(&self.settings.keys);
        self.map = Some(view);
        self.enter_mode(Mode::Menu { menu, page, link });
        self.set_cursor_icon(CursorIcon::Default);
        self.request_redraw();
    }

    /// The editor's menu: at the pointer, for what is under it; or, from
    /// the `keyboard`, at the focused editor's cursor.
    pub(super) fn open_menu(&mut self, keyboard: bool) {
        let typed = keyboard
            .then(|| {
                let pane = self.focused_pane().unwrap_or(Pane::Primary);
                let scene = self.scene();
                let cursor = scene.page_in(pane)?.cursor();
                let cell = self.screen.cursor_cell(&scene, pane)?;
                Some(((cell.x, cell.bottom()), Hit::Text { pane, cursor }))
            })
            .flatten();
        let ((x, y), hit) = match typed {
            Some(typed) => typed,
            None => {
                let (x, y) = self.pointer_xy();
                ((x, y), self.screen.hit(&self.scene(), x, y))
            }
        };
        self.leave_label();
        if let Hit::Text { pane, cursor } = hit {
            self.focus = Focus::Pane(pane);
            self.place_in_table(cursor);
        }
        let page = self.paragraph_at(&hit).map(|(page, _)| page);
        let link = self.link_at(&hit);
        let colors = self.color_choices(page.as_ref(), link.clone(), None);
        let document = &self.file.document;
        let spec = MenuSpec {
            can_copy: self.selected_text().is_some(),
            can_paste: self.focused_page().is_some(),
            delete: page
                .as_ref()
                .and_then(|id| document.page(id))
                .map(|p| p.title().to_owned()),
            table: self
                .focused_page()
                .and_then(|id| document.page(&id))
                .and_then(|p| p.table_cell()),
            colors,
        };
        self.hover = Hit::Nothing;
        let (width, height) = self.window_size();
        let mut menu =
            Menu::new(&spec, x, y, width, height, &self.metrics).with_pointer(self.pointer_xy());
        menu.set_key_hints(&self.settings.keys);
        self.enter_mode(Mode::Menu { menu, page, link });
        self.set_cursor_icon(CursorIcon::Default);
        self.request_redraw();
    }

    /// Pins `page` on the map's screen where it is drawn now; the file
    /// keeps its place on the grid.
    pub(super) fn pin_note(&mut self, page: NodeId) {
        let view = match &self.mode {
            Mode::Graph(view) => Some(view),
            _ => self.map.as_ref(),
        };
        let scene = self.scene();
        let Some(node) = view.and_then(|v| v.nodes(&scene).into_iter().find(|n| n.page == page))
        else {
            return;
        };
        let at = pin_fraction((node.rect.x, node.rect.y), (scene.width, scene.height));
        self.pins.retain(|p| p.note != page);
        self.pins
            .push(notegraph_core::session::Pin { note: page, at });
        self.request_redraw();
    }

    pub(super) fn run_menu_action(
        &mut self,
        action: MenuAction,
        page: Option<NodeId>,
        link: Option<LinkRef>,
        now: Instant,
    ) {
        match action {
            MenuAction::Help => self.enter_mode(Mode::Help(
                crate::help::Help::default()
                    .with_keys(self.settings.keys.clone())
                    .with_runs(self.run_keys.clone()),
            )),
            // Expanded by the menu itself.
            MenuAction::Submenu(_) => {}
            MenuAction::Palette => {
                // From the map, the palette is for it.
                if let Some(view) = self.map.take() {
                    self.enter_mode(Mode::Graph(view));
                }
                self.open_keyboard_menu(true);
            }
            MenuAction::NoteColor(preset) => self.recolor(page, None, preset, now),
            MenuAction::LinkColor(preset) => self.recolor(None, link, preset, now),
            MenuAction::AddGroup => self.grouping = Some(None),
            MenuAction::GroupColor(preset) => {
                if let Some(group) = self.menu_group.take() {
                    let color = preset.map(|n| n.to_string());
                    self.file.document.set_group_color(&group, color);
                    self.changed(now);
                }
            }
            MenuAction::GroupBackground => {
                let Some(group) = self.menu_group.take() else {
                    return;
                };
                let current = self.file.document.group(&group);
                let current = current
                    .and_then(|g| g.background)
                    .map_or_else(String::new, |w| w.name());
                let picker = super::settings_mode::group_background_picker(&current);
                self.open_picker(picker, Purpose::GroupWallpaper(group), now);
            }
            MenuAction::GroupKind(kind) => {
                if let Some(group) = self.menu_group.take() {
                    self.file.document.set_group_kind(&group, kind);
                    self.changed(now);
                }
            }
            MenuAction::NoteBorder(theme) => self.set_note_border(page, theme, now),
            MenuAction::GroupBorder(theme) => {
                if let Some(group) = self.menu_group.take() {
                    self.file.document.set_group_border(&group, Some(theme));
                    self.changed(now);
                }
            }
            MenuAction::GroupLabel => {
                let Some(group) = self.menu_group.take() else {
                    return;
                };
                // Typed over in place, on the group's border.
                self.start_group_label(group, usize::MAX, now);
                if let Some((_, buffer)) = &mut self.group_label {
                    buffer.select_all();
                }
            }
            MenuAction::Pin => {
                if let Some(page) = page {
                    self.pin_note(page);
                }
            }
            MenuAction::Unpin => {
                self.pins.retain(|p| Some(&p.note) != page.as_ref());
                self.request_redraw();
            }
            MenuAction::ResizeNote => self.start_resize(page),
            MenuAction::ResetSize => self.reset_size(page, Instant::now()),
            MenuAction::ResizeGroup => {
                let group = self.menu_group.take();
                self.start_group_resize(group);
            }
            MenuAction::DeleteGroup => {
                if let Some(group) = self.menu_group.take() {
                    self.file.document.remove_group(&group);
                    self.changed(now);
                }
            }
            MenuAction::NoteWidth(percent) => self.set_note_size(NOTE_WIDTH, percent),
            MenuAction::NoteHeight(percent) => self.set_note_size(NOTE_HEIGHT, percent),
            MenuAction::Cut => self.copy_selection(true, now),
            MenuAction::Copy => self.copy_selection(false, now),
            MenuAction::Paste => self.paste(now),
            MenuAction::Background => {
                // The active canvas's: a linked one's when the menu was
                // opened on it.
                let current = self.settings.wallpaper.name();
                let picker = super::settings_mode::background_picker(&current);
                self.open_picker(picker, Purpose::Wallpaper, now);
            }
            MenuAction::Checklist => self.open_checklist(now),
            MenuAction::Index if self.map.is_some() => {
                let picker = self.map_index_picker();
                self.open_picker(picker, Purpose::Centre, now);
            }
            MenuAction::Map => {
                self.enter_mode(Mode::Graph(GraphView::new(&self.scene())));
                self.set_cursor_icon(CursorIcon::Grab);
            }
            MenuAction::ZoomIn | MenuAction::ZoomOut => {
                // From the palette over the map: zoom it, and back to it.
                if let Some(view) = self.map.take() {
                    self.enter_mode(Mode::Graph(view));
                    self.zoom_key(action == MenuAction::ZoomIn);
                }
            }
            MenuAction::SelectGroup => self.select_group_at_pointer(now),
            MenuAction::NewNote if self.map.is_some() && matches!(self.mode, Mode::Menu { .. }) => {
                // The menu was opened on the map: the new note lands in
                // the cell under the pointer. new_note_at_cursor re-enters
                // this match in Mode::Normal, past this guard.
                self.new_note_at_cursor(None, now);
            }
            MenuAction::NewNote | MenuAction::NewLogNote | MenuAction::NewFileNote => {
                // Taken first: opening the page goes back to the map.
                let map = self.map.take();
                let page = match action {
                    MenuAction::NewLogNote => self.file.document.create_log_page(),
                    MenuAction::NewFileNote => self.file.document.create_file_page(),
                    _ => self.file.document.create_page(),
                };
                self.open_page(&page, now);
                // A new note is for typing into.
                self.vim.insert();
                if let Some(mut view) = map {
                    // In the canvas view: centred and selected.
                    view.centre_on(&self.scene(), &page);
                    self.enter_mode(Mode::Graph(view));
                    self.map_note = Some(page);
                    self.map_typing = true;
                    self.blink.restart(now);
                }
            }
            MenuAction::NoteFromSelection { linked } => self.note_from_selection(linked, now),
            MenuAction::ExtractParagraphLinked => self.extract_focused_paragraph(true, now),
            MenuAction::ExtractParagraphUnlinked => self.extract_focused_paragraph(false, now),
            MenuAction::NewLinkedNote => self.new_blank_linked(now),
            MenuAction::LastEdited => {
                let primary = self.workspace.primary().cloned();
                let last = self
                    .workspace
                    .edited()
                    .iter()
                    .find(|id| Some(*id) != primary.as_ref())
                    .cloned();
                match last {
                    Some(id) => {
                        // In the main panel, leaving the map if open.
                        self.map = None;
                        self.map_note = None;
                        self.enter_mode(Mode::Normal);
                        self.open_page(&id, now);
                        self.focus = Focus::Pane(Pane::Primary);
                    }
                    None => self.set_status("No other note edited yet"),
                }
            }
            MenuAction::Index => {
                let primary = self.workspace.primary().cloned();
                let picker =
                    self.note_picker("type a title to open a note", primary.as_ref(), false);
                self.open_picker(picker, Purpose::Open, now);
            }
            MenuAction::Switcher => {
                let picker = self.index_switcher();
                self.enter_mode(Mode::Switcher {
                    picker: Box::new(picker),
                    held: false,
                });
            }
            MenuAction::DeleteNote => {
                if let Some(page) = page {
                    self.ask_delete(vec![page]);
                }
            }
            MenuAction::Open => self.choose_file(),
            MenuAction::NewCanvas => self.choose_add_canvas(),
            MenuAction::LinkCanvas => self.choose_link_canvas(),
            MenuAction::UnlinkCanvas => self.unlink_canvas(now),
            MenuAction::OpenCanvasWindow => self.open_canvas_in_window(),
            MenuAction::Scratch => self.start_scratch(now),
            MenuAction::ToggleScratchPad => self.toggle_scratch_pad(now),
            MenuAction::ToggleLinks => self.toggle_links(),
            MenuAction::Settings => self.open_settings(now),
            MenuAction::AddRow => self.edit_table(Page::add_table_row, now),
            MenuAction::DeleteRow => self.edit_table(Page::delete_table_row, now),
            MenuAction::AddColumn => self.edit_table(Page::add_table_column, now),
            MenuAction::DeleteColumn => self.edit_table(Page::delete_table_column, now),
        }
        self.request_redraw();
    }

    /// A right-click in a table moves the cursor to the cell clicked, so
    /// the menu's table items act on it, unless it would drop a selection.
    fn place_in_table(&mut self, cursor: Cursor) {
        let Some(id) = self.focused_page() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            if page.buffer().selection().is_none() && page.is_table_row(cursor.line) {
                page.set_cursor(cursor);
            }
        }
    }

    /// Applies a table edit to the focused page.
    fn edit_table(&mut self, change: fn(&mut Page), now: Instant) {
        let Some(id) = self.focused_page() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            change(page);
            self.workspace.touch(&id);
            self.settle();
            self.changed(now);
        }
    }

    /// A picker of every note but `except`, most recently edited first;
    /// with `free_text`, Enter may also take a new title.
    pub(super) fn note_picker(
        &self,
        hint: &'static str,
        except: Option<&NodeId>,
        free_text: bool,
    ) -> Picker {
        let items = self.note_items(except);
        Picker::new(hint, items, free_text, "No matching notes")
    }

    /// This file's notes but `except`, in [`Self::note_picker`]'s order,
    /// as pick-list items whose values are their ids.
    pub(super) fn note_items(&self, except: Option<&NodeId>) -> Vec<PickItem> {
        self.workspace
            .recent()
            .into_iter()
            .filter(|id| Some(id) != except)
            .filter_map(|id| {
                let page = self.file.document.page(&id)?;
                Some(PickItem {
                    label: self.file.document.list_label(page),
                    value: id.as_str().to_owned(),
                    group: "",
                })
            })
            .collect()
    }

    /// A click on the gutter beside main paragraph `line`: asks which note
    /// to link it to, or the title of a new one.
    pub(super) fn start_add_link(&mut self, line: usize, now: Instant) {
        let Some(primary) = self.workspace.primary().cloned() else {
            return;
        };
        // Notes of the linked canvases are offered too.
        let mut items = self.note_items(Some(&primary));
        items.extend(self.linked_note_items());
        let picker = Picker::new(ADD_LINK_HINT, items, true, "No matching notes")
            .with_new_text("Enter makes a new note");
        self.open_picker(picker, Purpose::Link((primary, line)), now);
        self.request_redraw();
    }

    /// The index switcher: every note but the current one, in the index's
    /// order (most recently edited first, then by how recently opened —
    /// so the top entry is the last note, `Workspace::last`), as list
    /// items whose payloads are their ids.
    pub(super) fn index_switcher(&self) -> ListPicker<NodeId> {
        let primary = self.workspace.primary();
        let items = self
            .workspace
            .index(&self.file.document)
            .into_iter()
            .filter(|(id, _)| Some(id) != primary)
            .map(|(id, title)| {
                let label = match self.file.document.page(&id) {
                    Some(page) => self.file.document.list_label(page),
                    None => title,
                };
                ListItem::new(label, id)
            })
            .collect();
        ListPicker::new("type a title to switch notes", items)
    }

    /// Opens `id` in the main panel, the same path the index's picker
    /// takes (so the workspace's recency lists stay consistent), leaving
    /// the map if the switcher was opened on it.
    pub(super) fn switch_to_note(&mut self, id: &NodeId, now: Instant) {
        if self.file.document.page(id).is_none() {
            self.enter_mode(Mode::Normal);
            return;
        }
        self.map = None;
        self.map_note = None;
        self.enter_mode(Mode::Normal);
        self.open_page(id, now);
        self.focus = Focus::Pane(Pane::Primary);
    }

    /// Shows `picker` over the window, for `purpose`, its cursor visible.
    pub(super) fn open_picker(&mut self, picker: Picker, purpose: Purpose, now: Instant) {
        self.enter_mode(Mode::PickNote {
            picker: Box::new(picker),
            purpose,
        });
        self.blink.restart(now);
    }

    /// A note was chosen in a note picker: a listed one, or a new title.
    pub(super) fn note_chosen(&mut self, purpose: Purpose, choice: Choice, now: Instant) {
        match (purpose, choice) {
            (Purpose::Wallpaper, Choice::Item(name) | Choice::New(name)) => {
                self.set_wallpaper(&name)
            }
            (Purpose::GroupWallpaper(group), Choice::Item(name) | Choice::New(name)) => {
                let wallpaper = Wallpaper::parse(&name);
                if wallpaper.is_some() || name.is_empty() {
                    self.file.document.set_group_background(&group, wallpaper);
                    self.changed(now);
                }
            }
            (Purpose::LogSession(page), Choice::Item(key)) => {
                self.log_session_chosen(&page, &key, now)
            }
            (Purpose::Centre, Choice::Item(id)) if id.contains(super::canvases::LINKED) => {
                self.centre_linked_note(&id);
            }
            (Purpose::Link(from), Choice::Item(id)) if id.contains(super::canvases::LINKED) => {
                self.link_across(from, &id, now);
            }
            (purpose, Choice::Item(id)) => {
                let page = NodeId::from(id.as_str());
                if self.file.document.page(&page).is_none() {
                    return;
                }
                match purpose {
                    Purpose::Open => self.open_page(&page, now),
                    Purpose::Link(from) => self.link_whole(from, &page, now),
                    Purpose::Centre => {
                        let scene = self.scene();
                        if let Some(mut view) = self.map.clone() {
                            view.centre_on(&scene, &page);
                            self.map = Some(view);
                        }
                    }
                    Purpose::Wallpaper | Purpose::GroupWallpaper(_) | Purpose::LogSession(_) => {}
                }
            }
            (Purpose::Link(from), Choice::New(title)) => self.new_linked_note(from, &title, now),
            (Purpose::Open | Purpose::Centre | Purpose::LogSession(_), Choice::New(_)) => {}
        }
    }

    /// Links main paragraph `from` to the whole of `page` and expands that
    /// section: a click in the gutter beside one of its paragraphs then
    /// moves the link there. A paragraph already linked into `page` keeps
    /// that link, which is expanded instead.
    fn link_whole(&mut self, from: (NodeId, usize), page: &NodeId, now: Instant) {
        let document = &mut self.file.document;
        let existing = document
            .connections(&from.0, from.1)
            .into_iter()
            .find(|c| c.page == *page);
        let (link, line) = match existing {
            Some(c) => (c.link, c.line),
            None => match document.add_link((&from.0, from.1), (page, 0), "") {
                Some(link) => (link, 0),
                None => return,
            },
        };
        self.leave_label();
        self.expanded = Some(Expanded {
            page: page.clone(),
            link: Some(link),
            main_line: from.1,
            line,
        });
        self.sync_expanded();
        if let Some(p) = self.file.document.page_mut(page) {
            let col = p.buffer().line_len(line);
            p.set_cursor(Cursor { line, col });
        }
        self.focus = Focus::Pane(Pane::Section);
        self.screen.reveal = Some(link);
        self.changed(now);
    }

    /// Reads the expanded link's ends back from the document: linking can
    /// widen an end to its whole note.
    pub(super) fn sync_expanded(&mut self) {
        let Some(primary) = self.workspace.primary().cloned() else {
            return;
        };
        let document = &self.file.document;
        let Some(expanded) = &mut self.expanded else {
            return;
        };
        let Some(link) = expanded.link.and_then(|l| document.link(l)) else {
            return;
        };
        for end in &link.ends {
            let Some(line) = document.line_of(end) else {
                continue;
            };
            if end.page == primary {
                expanded.main_line = line;
            } else if end.page == expanded.page {
                expanded.line = line;
            }
        }
    }

    /// A new note titled with the focused editor's selected text (its
    /// lines joined by spaces), opened in the main panel; if `linked`,
    /// linked as a whole to the paragraph the selection starts in.
    pub(super) fn note_from_selection(&mut self, linked: bool, now: Instant) {
        let (Some(id), Some(text)) = (self.focused_page(), self.selected_text()) else {
            return;
        };
        let title = title_from(&text);
        let Some(page) = self.file.document.page_mut(&id) else {
            return;
        };
        let line = page.buffer().selection().map_or(0, |(start, _)| start.line);
        // The selection is spent: the text stays as it was, unselected.
        page.set_cursor(page.cursor());
        if linked {
            self.new_linked_note((id, line), &title, now);
        } else {
            let document = &mut self.file.document;
            let target = document.create_page();
            if let Some(page) = document.page_mut(&target) {
                page.insert(&title);
            }
            self.workspace.touch(&target);
            self.open_page(&target, now);
            self.vim.insert();
        }
    }

    /// A new blank note linked to the focused editor's current
    /// paragraph, expanded in the side panel, ready to type into.
    pub(super) fn new_blank_linked(&mut self, now: Instant) {
        let Some(id) = self.focused_page() else {
            return;
        };
        let line = {
            let Some(page) = self.file.document.page(&id) else {
                return;
            };
            let Some(key) = page.link_anchor() else {
                self.set_status("Nothing to link: the title or an empty paragraph");
                return;
            };
            page.line_of(key).unwrap_or_else(|| page.cursor().line)
        };
        let Some(target) = self.file.document.create_linked_page(&id, line) else {
            return;
        };
        let link = self
            .file
            .document
            .connections(&id, line)
            .into_iter()
            .find(|c| c.page == target)
            .map(|c| c.link);
        self.leave_label();
        self.expanded = Some(Expanded {
            page: target.clone(),
            link,
            main_line: line,
            line: 0,
        });
        self.sync_expanded();
        if let Some(page) = self.file.document.page_mut(&target) {
            page.set_cursor(Cursor { line: 0, col: 0 });
        }
        self.focus = Focus::Pane(Pane::Section);
        self.screen.reveal = link;
        self.workspace.touch(&target);
        self.vim.insert();
        self.changed(now);
    }

    /// A new note titled `title` (possibly empty), linked as a whole to
    /// paragraph `from`, opens in the main panel.
    fn new_linked_note(&mut self, from: (NodeId, usize), title: &str, now: Instant) {
        let document = &mut self.file.document;
        let Some(target) = document.create_linked_page(&from.0, from.1) else {
            return;
        };
        if let Some(page) = document.page_mut(&target) {
            page.insert(title);
        }
        self.workspace.touch(&target);
        self.open_page(&target, now);
        // Ready to type under its title.
        self.vim.insert();
    }

    /// Moves the focused editor's cursor paragraph into its own note,
    /// linked back to the source note if `linked`, and opens the new
    /// note.
    fn extract_focused_paragraph(&mut self, linked: bool, now: Instant) {
        let Some(id) = self.focused_page() else {
            return;
        };
        let line = self.file.document.page(&id).map_or(0, |p| p.cursor().line);
        self.extract_paragraph((id, line), linked, now);
    }

    /// Moves paragraph `from` (page, line) into its own note, linked back
    /// to the source note if `linked`, and opens the new note.
    pub(super) fn extract_paragraph(&mut self, from: (NodeId, usize), linked: bool, now: Instant) {
        let key = self.file.document.page(&from.0).map(|p| p.key(from.1));
        let Some(key) = key else {
            return;
        };
        let Some(target) = self.file.document.extract_paragraph(&from.0, key, linked) else {
            return;
        };
        self.workspace.touch(&target);
        self.open_page(&target, now);
        // A new note is for typing into.
        self.vim.insert();
        self.changed(now);
    }

    /// A click in the gutter beside paragraph `line` of `side` while a
    /// section is expanded: moves the expanded link's end on that side
    /// there (its title: the whole note), keeping its label. If the link
    /// already ends there, removes it instead (asking first if it has a
    /// label); the section stays open, and a later click links it again.
    pub(super) fn move_link_end(&mut self, side: Side, line: usize, now: Instant) {
        let (Some(primary), Some(expanded)) =
            (self.workspace.primary().cloned(), self.expanded.clone())
        else {
            return;
        };
        let document = &mut self.file.document;
        let link = expanded.link.filter(|&l| document.link(l).is_some());
        let (mut main_line, mut other_line) = (expanded.main_line, expanded.line);
        let end = match side {
            Side::Main => &mut main_line,
            Side::Section => &mut other_line,
        };
        if let Some(link) = link.filter(|_| *end == line) {
            self.remove_link(LinkRef::Doc(link), now);
            return;
        }
        *end = line;
        let label = link
            .and_then(|l| document.remove_link(l))
            .map(|l| l.label)
            .unwrap_or_default();
        let moved = document.add_link((&primary, main_line), (&expanded.page, other_line), &label);
        self.expanded = Some(Expanded {
            link: moved,
            main_line,
            line: other_line,
            ..expanded
        });
        self.sync_expanded();
        self.screen.reveal = moved;
        self.settle();
        self.changed(now);
    }

    /// Removes `link`, asking first if it has a label.
    fn remove_link(&mut self, link: LinkRef, now: Instant) {
        let label = self.label_text(&link);
        let label = label.trim().to_owned();
        if label.is_empty() {
            self.unlink(link, now);
        } else {
            let lines = vec![
                "Remove this link?".to_owned(),
                format!("Its label \u{201c}{label}\u{201d} goes too."),
            ];
            let dialog = Confirm::new(lines, "Remove");
            self.enter_mode(Mode::ConfirmUnlink { dialog, link });
            self.request_redraw();
        }
    }

    /// Removes `link`, after confirmation.
    pub(super) fn unlink(&mut self, link: LinkRef, now: Instant) {
        match &link {
            LinkRef::Doc(id) => {
                self.file.document.remove_link(*id);
                // The expanded note stays open, ready to be linked again.
                if let Some(expanded) = self.expanded.as_mut().filter(|e| e.link == Some(*id)) {
                    expanded.link = None;
                }
            }
            LinkRef::Edge(id) => {
                let id = id.clone();
                self.remove_edge(&id, now);
            }
        }
        self.settle();
        self.changed(now);
    }

    /// Expands section `index` into an editor, with the cursor at the end
    /// of its linked paragraph. The main panel is left as it is.
    pub(super) fn expand(&mut self, index: usize, now: Instant) {
        self.leave_label();
        let scene = self.scene();
        let main_line = scene.current_line();
        let Some(shown) = self.screen.section(&scene, index) else {
            return;
        };
        if self.file.document.page(&shown.page).is_none() {
            // A note of a linked canvas: its file becomes the active one
            // and the note opens in the editor, as a double-click does.
            self.open_remote(&shown, now);
            return;
        }
        if let Some(p) = self.file.document.page_mut(&shown.page) {
            let col = p.buffer().line_len(shown.line);
            p.set_cursor(Cursor {
                line: shown.line,
                col,
            });
        }
        self.expanded = Some(Expanded {
            page: shown.page,
            link: shown.link.and_then(|l| l.doc()),
            main_line,
            line: shown.line,
        });
        self.focus = Focus::Pane(Pane::Section);
        self.after_input(now);
    }

    /// Section `index`'s pin link: pins its note to the side panel, or
    /// unpins it.
    pub(super) fn pin(&mut self, index: usize, now: Instant) {
        let scene = self.scene();
        if let Some(shown) = self.screen.section(&scene, index) {
            self.toggle_side_pin(&shown.page);
        }
        self.after_input(now);
    }

    /// The top bar's pin link: pins the expanded note to the side panel,
    /// or unpins it.
    pub(super) fn toggle_pin(&mut self, now: Instant) {
        if let Some(page) = self.expanded.as_ref().map(|e| e.page.clone()) {
            self.toggle_side_pin(&page);
        }
        self.after_input(now);
    }

    /// Pins `page` to the side panel, or unpins it; with
    /// [`MAX_SIDE_PINS`] pinned already, says so on the status line
    /// instead.
    fn toggle_side_pin(&mut self, page: &NodeId) {
        if !toggle_side_pin(&mut self.side_pins, page) {
            self.set_status(format!(
                "Up to {MAX_SIDE_PINS} notes can be pinned: unpin one first"
            ));
        }
    }

    /// Shows `tab`'s notes in the side panel, back in context mode.
    pub(super) fn choose_side_tab(&mut self, tab: SideTab, now: Instant) {
        self.side_tab = tab;
        self.side_focus = None;
        self.with_screen(|screen, scene| screen.set_scroll(scene, Panel::Right, 0.0));
        self.after_input(now);
    }

    /// The focus (or context) link in section `index`'s header: focuses
    /// the side panel on it, or goes back to context mode if it is the
    /// focused one.
    pub(super) fn toggle_side_focus(&mut self, index: usize, now: Instant) {
        let scene = self.scene();
        let key = self.screen.section(&scene, index).map(|s| s.key());
        self.side_focus = if self.side_focus == key { None } else { key };
        self.after_input(now);
    }

    pub(super) fn collapse(&mut self) {
        self.leave_label();
        self.expanded = None;
        self.focus = Focus::Pane(Pane::Primary);
    }

    /// Starts editing `link`'s label with the cursor at `cursor`.
    pub(super) fn start_label(&mut self, link: LinkRef, cursor: Cursor, now: Instant) {
        let double = self.is_double_click(Target::Label(link.clone()), cursor, now);
        let editing = matches!(&self.label, Some((l, _)) if *l == link);
        if !editing {
            self.leave_label();
            let text = self.label_text(&link);
            self.label = Some((link.clone(), TextBuffer::from_text(&text)));
        }
        if let Some((_, buffer)) = &mut self.label {
            if double {
                buffer.select_word(cursor);
            } else {
                buffer.move_to(cursor, self.modifiers.shift_key() && editing);
            }
        }
        self.focus = Focus::Label(link.clone());
        self.press(Target::Label(link), cursor, double, now);
        self.after_input(now);
    }

    /// Starts typing into `group`'s label on the map, the cursor at
    /// column `col` (at most its end).
    pub(super) fn start_group_label(&mut self, group: NodeId, col: usize, now: Instant) {
        self.leave_label();
        self.map_typing = false;
        let editing = matches!(&self.group_label, Some((g, _)) if *g == group);
        if !editing {
            let label = self
                .file
                .document
                .group(&group)
                .and_then(|g| g.label.clone());
            let text = label.unwrap_or_default().replace(['\r', '\n', '\t'], " ");
            self.group_label = Some((group, TextBuffer::from_text(text.trim())));
        }
        if let Some((_, buffer)) = &mut self.group_label {
            let end = buffer.lines()[0].chars().count();
            buffer.move_to(
                Cursor {
                    line: 0,
                    col: col.min(end),
                },
                false,
            );
        }
        self.after_input(now);
    }

    /// A key while typing into a group's label: Enter or Esc finishes;
    /// emptied, the group has no name.
    pub(super) fn group_label_key(&mut self, event: &KeyEvent, now: Instant) {
        let shortcut = self.shortcut(event);
        let command = self.command(event);
        let escape = event.logical_key == Key::Named(NamedKey::Escape);
        let paste = match shortcut {
            Some(Shortcut::Paste) => self.clipboard_text(),
            _ => None,
        };
        let Some((group, buffer)) = &mut self.group_label else {
            return;
        };
        let group = group.clone();
        let before = buffer.text();
        let mut copied = None;
        match (shortcut, command) {
            _ if escape => {
                self.group_label = None;
                return self.after_input(now);
            }
            (None, Some(EditCommand::Newline)) => {
                self.group_label = None;
                return self.after_input(now);
            }
            (Some(Shortcut::Paste), _) => {
                if let Some(text) = paste {
                    buffer.insert(&text.replace(['\r', '\n', '\t'], " "));
                }
            }
            (Some(Shortcut::Copy | Shortcut::Cut), _) => {
                copied = buffer.selected_text();
                if shortcut == Some(Shortcut::Cut) {
                    buffer.delete_selection();
                }
            }
            (Some(Shortcut::SelectAll), _) => buffer.select_all(),
            (Some(Shortcut::Save), _) => {}
            (None, Some(command)) => buffer.apply(command),
            (None, None) => {}
        }
        let after = buffer.text();
        if let Some(text) = copied.filter(|t| !t.is_empty()) {
            self.copy(&text);
        }
        if after != before {
            let label = (!after.trim().is_empty()).then(|| after.clone());
            self.file.document.set_group_label(&group, label);
            self.changed(now);
        } else {
            self.after_input(now);
        }
    }

    /// Stops editing a label; the focus goes back to the editor.
    pub(super) fn leave_label(&mut self) {
        if self.label.take().is_some() {
            self.focus = Focus::Pane(if self.expanded.is_some() {
                Pane::Section
            } else {
                Pane::Primary
            });
        }
    }

    /// A key press while editing a label. Enter finishes; the label is
    /// one line.
    pub(super) fn label_key(&mut self, event: &KeyEvent, now: Instant) {
        let shortcut = self.shortcut(event);
        let command = self.command(event);
        let paste = match shortcut {
            Some(Shortcut::Paste) => self.clipboard_text(),
            _ => None,
        };
        let Some((link, buffer)) = &mut self.label else {
            return;
        };
        let link = link.clone();
        let before = buffer.text();
        let mut copied = None;
        match (shortcut, command) {
            (Some(Shortcut::Paste), _) => {
                if let Some(text) = paste {
                    buffer.insert(&text.replace(['\r', '\n'], " "));
                }
            }
            (Some(Shortcut::Copy | Shortcut::Cut), _) => {
                copied = buffer.selected_text();
                if shortcut == Some(Shortcut::Cut) {
                    buffer.delete_selection();
                }
            }
            (Some(Shortcut::SelectAll), _) => buffer.select_all(),
            (Some(Shortcut::Save), _) => {}
            (None, Some(EditCommand::Newline)) => {
                self.leave_label();
                self.after_input(now);
                return;
            }
            (None, Some(command)) => buffer.apply(command),
            (None, None) => {}
        }
        let after = buffer.text();
        if let Some(text) = copied.filter(|t| !t.is_empty()) {
            self.copy(&text);
        }
        if after != before {
            match &link {
                LinkRef::Doc(id) => self.file.document.set_label(*id, &after),
                LinkRef::Edge(id) => {
                    let id = id.clone();
                    self.set_edge_label(&id, &after, now);
                }
            }
            self.changed(now);
        } else {
            self.after_input(now);
        }
    }

    /// Extends the label selection to the pointer while dragging.
    pub(super) fn drag_label(&mut self, link: LinkRef) {
        let (x, y) = self.pointer_xy();
        let Some(cursor) = self.screen.label_text_at(&self.scene(), link, x, y) else {
            return;
        };
        if let Some((_, buffer)) = &mut self.label {
            if buffer.cursor() != cursor {
                buffer.move_to(cursor, true);
                self.blink.restart(Instant::now());
                self.request_redraw();
            }
        }
    }
}

/// A note title from selected `text`: its words, on one line.
fn title_from(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A point on screen as a fraction of the window's `size`.
pub(super) fn pin_fraction((x, y): (f32, f32), (w, h): (f32, f32)) -> (f64, f64) {
    let part = |at: f32, of: f32| {
        if of > 0.0 {
            f64::from(at) / f64::from(of)
        } else {
            0.0
        }
    };
    (part(x, w), part(y, h))
}

#[cfg(test)]
mod tests {
    use super::{pin_fraction, title_from};

    #[test]
    fn a_selection_becomes_a_one_line_title() {
        assert_eq!(title_from("  two\nlines  of\ttext "), "two lines of text");
        assert_eq!(title_from("word"), "word");
    }

    #[test]
    fn a_pin_is_kept_as_a_fraction_of_the_window() {
        assert_eq!(pin_fraction((250.0, 150.0), (1000.0, 600.0)), (0.25, 0.25));
        assert_eq!(pin_fraction((-100.0, 0.0), (1000.0, 600.0)), (-0.1, 0.0));
        assert_eq!(pin_fraction((5.0, 5.0), (0.0, 0.0)), (0.0, 0.0));
    }
}
