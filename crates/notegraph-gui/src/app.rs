//! The winit application: window, input routing, menus, autosave.

use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use notegraph_core::settings::{complete, default_settings, LINK_FONT};
use notegraph_core::{
    Canvas as CanvasFile, Cursor, Document, EditCommand, NodeId, Settings, Workspace,
};
use smithay_clipboard::Clipboard;
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{CursorIcon, Window, WindowId};

use crate::blink::Blink;
use crate::canvas::Canvas;
use crate::dialog;
use crate::fonts;
use crate::keymap::{command_for, shortcut_for, Mods, Shortcut};
use crate::link::LinkFont;
use crate::overlay::{
    draw_status, Confirm, ConfirmButton, Menu, MenuAction, MenuSpec, PickItem, Picker,
};
use crate::settings_view::{font_default_label, SettingsEditor, SettingsHit};
use crate::storage;
use crate::text::FontError;
use crate::view::{Fonts, Hit, Metrics, Pane, Scene, Screen};

const INITIAL_SIZE: LogicalSize<f64> = LogicalSize::new(1000.0, 700.0);
/// How long after the last change the file is saved.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(1);
/// How long a status message stays on screen.
const STATUS_DURATION: Duration = Duration::from_secs(4);
/// Lines scrolled per mouse-wheel notch.
const WHEEL_LINES: f32 = 3.0;
/// Longest gap between the clicks of a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub enum UserEvent {
    /// The file dialog closed: a chosen path, `None` if cancelled, or why
    /// no dialog could be shown.
    FileChosen(Result<Option<PathBuf>, String>),
}

/// Window resources, which exist only while the application is resumed.
struct Gui {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    clipboard: Option<Clipboard>,
}

/// What the window is showing on top of (or instead of) the editors.
enum Mode {
    Normal,
    /// The right-click menu, with the page it was opened on.
    Menu {
        menu: Menu,
        page: Option<NodeId>,
    },
    /// Asking whether to delete `page`.
    ConfirmDelete {
        dialog: Confirm,
        page: NodeId,
    },
    /// Picking a subject to add to `page`.
    Subject {
        picker: Picker,
        page: NodeId,
    },
    Settings(Box<SettingsEditor>),
}

/// Where a left-button drag selects text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Pane(Pane),
    Settings,
}

/// What a key press does in a [`Picker`].
enum PickerKey {
    /// Keep the picker open.
    Stay,
    Close,
    /// Enter chose this value.
    Chosen(String),
}

pub struct App {
    gui: Option<Gui>,
    proxy: EventLoopProxy<UserEvent>,
    path: PathBuf,
    file: CanvasFile,
    workspace: Workspace,
    settings: Settings,
    settings_path: PathBuf,
    fonts: Fonts,
    /// The family used when the font setting is empty.
    system_font: String,
    scale: f64,
    metrics: Metrics,
    screen: Screen,
    mode: Mode,
    /// The page of the expanded backlink section, if any.
    expanded: Option<NodeId>,
    /// The pane with keyboard focus.
    focus: Pane,
    /// Where text is being drag-selected while the left button is held.
    drag: Option<Target>,
    /// When and where the last left click placed the cursor, to detect
    /// double-clicks.
    last_click: Option<(Instant, Target, Cursor)>,
    blink: Blink,
    modifiers: ModifiersState,
    pointer: PhysicalPosition<f64>,
    hover: Hit,
    status: Option<(String, Instant)>,
    dialog_open: bool,
    /// When the document first changed since the last save.
    unsaved_since: Option<Instant>,
}

impl App {
    pub fn new(
        proxy: EventLoopProxy<UserEvent>,
        path: PathBuf,
        file: CanvasFile,
    ) -> Result<Self, FontError> {
        let settings_path = storage::settings_path();
        let mut status = None;
        let mut settings = match storage::read_settings(&settings_path) {
            // `complete` also upgrades a file from before `$` settings.
            Ok(text) => {
                let text = complete(text.as_deref().unwrap_or(""));
                Settings::parse(&text, &Settings::default())
            }
            Err(err) => {
                let message = format!("Could not read {}: {err}", settings_path.display());
                status = Some((message, Instant::now()));
                Settings::default()
            }
        };
        let mut fonts = match Fonts::load(&settings.font, settings.font_size) {
            Ok(fonts) => fonts,
            Err(err) => {
                status = Some((format!("{err}; using the system font"), Instant::now()));
                settings.font.clear();
                Fonts::load("", settings.font_size)?
            }
        };
        match load_link_font(&settings, &fonts.family, settings.font_size) {
            Ok(link) => fonts.link = link,
            Err(err) => {
                status = Some((
                    format!("{err}; using the text font for links"),
                    Instant::now(),
                ));
                settings.link_font.clear();
            }
        }
        let system_font = fonts::locate("").map_or_else(|| fonts.family.clone(), |f| f.family);
        let workspace = Workspace::new(&file.document, &file.open);
        let mut app = Self {
            gui: None,
            proxy,
            path,
            file,
            workspace,
            settings,
            settings_path,
            fonts,
            system_font,
            scale: 1.0,
            metrics: Metrics::default(),
            screen: Screen::default(),
            mode: Mode::Normal,
            expanded: None,
            focus: Pane::Primary,
            drag: None,
            last_click: None,
            blink: Blink::new(Instant::now()),
            modifiers: ModifiersState::empty(),
            pointer: PhysicalPosition::new(0.0, 0.0),
            hover: Hit::Nothing,
            status,
            dialog_open: false,
            unsaved_since: None,
        };
        app.set_scale(1.0);
        Ok(app)
    }

    /// Re-derives font sizes from the display scale and the settings.
    fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
        let size = self.settings.font_size;
        let link_size = self.settings.link_size.unwrap_or(size);
        let scale = scale as f32;
        self.fonts.set_size(size * scale, link_size * scale);
        self.metrics = Metrics::new(&mut self.fonts, scale);
    }

    /// Switches to new settings. A font that is not installed (yet: it
    /// may be half typed) keeps the current font.
    fn apply_settings(&mut self, mut settings: Settings) {
        if settings == self.settings {
            return;
        }
        let px = settings.font_size * self.scale as f32;
        let font_changed = settings.font != self.settings.font;
        if font_changed {
            match Fonts::load(&settings.font, px) {
                Ok(fonts) => self.fonts = fonts,
                Err(_) => settings.font = self.settings.font.clone(),
            }
        }
        let link_changed = settings.link_font != self.settings.link_font
            || settings.link_style != self.settings.link_style;
        if font_changed || link_changed {
            match load_link_font(&settings, &self.fonts.family, px) {
                Ok(link) => self.fonts.link = link,
                Err(_) => {
                    settings.link_font = self.settings.link_font.clone();
                    settings.link_style = self.settings.link_style;
                }
            }
        }
        self.settings = settings;
        self.set_scale(self.scale);
        self.screen.follow_cursor = true;
        self.request_redraw();
    }

    fn window_size(&self) -> (f32, f32) {
        let size = self
            .gui
            .as_ref()
            .map(|gui| gui.window.inner_size())
            .unwrap_or_default();
        (size.width as f32, size.height as f32)
    }

    fn pointer_xy(&self) -> (f32, f32) {
        (self.pointer.x as f32, self.pointer.y as f32)
    }

    fn scene(&self) -> Scene<'_> {
        let (width, height) = self.window_size();
        Scene {
            document: &self.file.document,
            theme: &self.settings.theme,
            workspace: &self.workspace,
            metrics: &self.metrics,
            width,
            height,
            expanded: self.expanded.as_ref(),
            focus: self.focus,
        }
    }

    fn request_redraw(&self) {
        if let Some(gui) = &self.gui {
            gui.window.request_redraw();
        }
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.status = Some((message.into(), Instant::now()));
        self.request_redraw();
    }

    fn redraw(&mut self) {
        let Some(gui) = &mut self.gui else { return };
        let size = gui.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        let (w, h) = (size.width as f32, size.height as f32);
        let scene = Scene {
            document: &self.file.document,
            theme: &self.settings.theme,
            workspace: &self.workspace,
            metrics: &self.metrics,
            width: w,
            height: h,
            expanded: self.expanded.as_ref(),
            focus: self.focus,
        };
        let (m, theme) = (&self.metrics, &self.settings.theme);
        let fonts = &mut self.fonts;
        let cursor = self.blink.visible();
        let system_font = &self.system_font;
        let result = (|| {
            gui.surface.resize(width, height)?;
            let mut buffer = gui.surface.buffer_mut()?;
            let mut canvas = Canvas::new(&mut buffer, size.width as usize, size.height as usize);
            match &mut self.mode {
                Mode::Settings(editor) => {
                    editor.draw(&mut canvas, fonts, m, theme, (w, h), cursor, system_font);
                }
                mode => {
                    // The picker owns the cursor while it is open.
                    let editor_cursor = cursor && matches!(mode, Mode::Normal | Mode::Menu { .. });
                    self.screen
                        .draw(&mut canvas, &scene, fonts, editor_cursor, &self.hover);
                    match mode {
                        Mode::Subject { picker, .. } => {
                            picker.draw(&mut canvas, fonts, m, theme, w, h, cursor)
                        }
                        Mode::Menu { menu, .. } => menu.draw(&mut canvas, fonts, m, theme),
                        Mode::ConfirmDelete { dialog, .. } => {
                            dialog.draw(&mut canvas, fonts, m, theme, (w, h))
                        }
                        _ => {}
                    }
                }
            }
            if let Some((message, _)) = &self.status {
                draw_status(&mut canvas, fonts, m, theme, message, (w, h));
            }
            buffer.present()
        })();
        if let Err(err) = result {
            eprintln!("notegraph: failed to draw: {err}");
        }
    }

    /// Records a change to the document and shows the cursor.
    fn changed(&mut self, now: Instant) {
        self.unsaved_since.get_or_insert(now);
        self.after_input(now);
    }

    /// Restarts the blink and keeps the cursor in view after input.
    fn after_input(&mut self, now: Instant) {
        self.blink.restart(now);
        self.screen.follow_cursor = true;
        self.update_hover();
        self.request_redraw();
    }

    fn save(&mut self) {
        self.file.open = self.workspace.order().to_vec();
        match storage::save(&self.path, &self.file) {
            Ok(()) => self.unsaved_since = None,
            Err(err) => self.set_status(format!("Could not save {}: {err}", self.path.display())),
        }
    }

    fn clipboard_text(&mut self) -> Option<String> {
        let clipboard = self.gui.as_ref()?.clipboard.as_ref()?;
        match clipboard.load() {
            Ok(text) => Some(text),
            Err(err) => {
                self.set_status(format!("Paste failed: {err}"));
                None
            }
        }
    }

    fn copy(&mut self, text: &str) {
        if let Some(clipboard) = self.gui.as_ref().and_then(|g| g.clipboard.as_ref()) {
            clipboard.store(text);
        }
    }

    /// The page in the focused editor.
    fn focused_page(&self) -> Option<NodeId> {
        self.scene().page_in(self.focus).map(|p| p.id().clone())
    }

    /// The selected text in the focused editor.
    fn selected_text(&self) -> Option<String> {
        let id = self.focused_page()?;
        let text = self.file.document.page(&id)?.buffer().selected_text()?;
        (!text.is_empty()).then_some(text)
    }

    /// Copies the focused editor's selection; with `cut`, also deletes it.
    fn copy_selection(&mut self, cut: bool, now: Instant) {
        let Some(text) = self.selected_text() else {
            return;
        };
        self.copy(&text);
        if cut {
            self.edit(EditCommand::Delete, now);
        }
    }

    /// Applies an editing command to the page in the focused editor.
    fn edit(&mut self, command: EditCommand, now: Instant) {
        let columns = self.screen.columns(&self.scene(), self.focus);
        let Some(id) = self.focused_page() else {
            return;
        };
        let Some(page) = self.file.document.page_mut(&id) else {
            return;
        };
        let before = page.buffer().lines().to_vec();
        page.apply(command, columns);
        if page.buffer().lines() == before.as_slice() {
            self.after_input(now);
        } else {
            self.settle();
            self.changed(now);
        }
    }

    fn paste(&mut self, now: Instant) {
        let Some(text) = self.clipboard_text() else {
            return;
        };
        let Some(id) = self.focused_page() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            page.insert(&text);
            self.settle();
            self.changed(now);
        }
    }

    /// Collapses the expanded section if it no longer links to the primary
    /// page (its paragraph was deleted or emptied), moving focus back.
    fn settle(&mut self) {
        if self.scene().page_in(Pane::Section).is_none() {
            self.expanded = None;
            self.focus = Pane::Primary;
        }
    }

    fn collapse(&mut self) {
        self.expanded = None;
        self.focus = Pane::Primary;
    }

    /// Opens `page` in the primary editor. The page it replaces is deleted
    /// if it is empty: empty notes are not kept.
    fn open_page(&mut self, page: &NodeId, now: Instant) {
        self.collapse();
        let previous = self.workspace.primary().cloned();
        self.workspace.sync(&self.file.document);
        self.workspace.open(page);
        if let Some(previous) = previous.filter(|p| p != page) {
            if self
                .file
                .document
                .page(&previous)
                .is_some_and(|p| p.is_empty())
            {
                self.file.document.delete_page(&previous);
                self.workspace.sync(&self.file.document);
            }
        }
        self.changed(now);
    }

    /// Deletes `page`; the next most recently opened page takes its place.
    fn delete_page(&mut self, page: &NodeId, now: Instant) {
        let title = self
            .file
            .document
            .page(page)
            .map(|p| p.title().trim().to_owned())
            .unwrap_or_default();
        if !self.file.document.delete_page(page) {
            return;
        }
        if self.file.document.pages().is_empty() {
            self.file.document = Document::new();
        }
        self.workspace.sync(&self.file.document);
        self.settle();
        let message = if title.is_empty() {
            "Deleted the note".to_owned()
        } else {
            format!("Deleted \u{201c}{title}\u{201d}")
        };
        self.set_status(message);
        self.changed(now);
    }

    /// Places the cursor for a click on text: Shift extends the selection,
    /// a double-click selects a word.
    fn click_text(&mut self, pane: Pane, cursor: Cursor, now: Instant) {
        if pane == Pane::Primary && self.expanded.is_some() {
            self.collapse();
        }
        self.focus = pane;
        let double = self.is_double_click(Target::Pane(pane), cursor, now);
        let shift = self.modifiers.shift_key();
        if let Some(id) = self.focused_page() {
            if let Some(page) = self.file.document.page_mut(&id) {
                if double {
                    page.select_word(cursor);
                } else {
                    page.move_to(cursor, shift);
                }
            }
        }
        self.press(Target::Pane(pane), cursor, double, now);
        self.after_input(now);
    }

    /// Whether a click at `cursor` in `target` completes a double-click.
    fn is_double_click(&self, target: Target, cursor: Cursor, now: Instant) -> bool {
        self.last_click
            .is_some_and(|(at, t, c)| now - at < DOUBLE_CLICK && t == target && c == cursor)
    }

    /// Records a text click: a single click may start a drag or a
    /// double-click; a double-click ends both.
    fn press(&mut self, target: Target, cursor: Cursor, double: bool, now: Instant) {
        self.last_click = (!double).then_some((now, target, cursor));
        self.drag = (!double).then_some(target);
    }

    /// Extends the selection to the pointer while dragging.
    fn drag_to_pointer(&mut self) {
        match self.drag {
            Some(Target::Pane(pane)) => self.drag_to(pane),
            Some(Target::Settings) => self.drag_settings(),
            None => {}
        }
    }

    /// Extends the settings selection to the pointer, within one value.
    fn drag_settings(&mut self) {
        let (x, y) = self.pointer_xy();
        let Mode::Settings(editor) = &mut self.mode else {
            return;
        };
        let Some(cursor) = editor.text_at(x, y, &self.metrics) else {
            return;
        };
        if editor.move_to(cursor, true) {
            editor.follow_cursor = true;
            self.blink.restart(Instant::now());
            self.request_redraw();
        }
    }

    /// Extends the selection to the pointer while dragging.
    fn drag_to(&mut self, pane: Pane) {
        let (x, y) = self.pointer_xy();
        let Some(cursor) = self.screen.text_at(&self.scene(), pane, x, y) else {
            return;
        };
        let Some(id) = self.scene().page_in(pane).map(|p| p.id().clone()) else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            if page.cursor() != cursor {
                page.move_to(cursor, true);
                self.screen.follow_cursor = true;
                self.blink.restart(Instant::now());
                self.request_redraw();
            }
        }
    }

    /// Expands backlink section `index` into an editor, with the cursor at
    /// the end of its linking paragraph.
    fn expand(&mut self, index: usize, now: Instant) {
        let Some((page, line)) = self.screen.section(&self.scene(), index) else {
            return;
        };
        if let Some(p) = self.file.document.page_mut(&page) {
            let col = p.buffer().line(line).chars().count();
            p.set_cursor(Cursor { line, col });
        }
        self.expanded = Some(page);
        self.focus = Pane::Section;
        self.after_input(now);
    }

    fn click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        match self.screen.hit(&self.scene(), x, y) {
            Hit::Text { pane, cursor } => self.click_text(pane, cursor, now),
            Hit::LinkLabel { pane, line } => {
                let Some(from) = self.scene().page_in(pane).map(|p| p.id().clone()) else {
                    return;
                };
                if let Some(target) = self.file.document.create_link(&from, line) {
                    self.open_page(&target, now);
                }
            }
            Hit::Section(index) => self.expand(index, now),
            Hit::IndexEntry(entry) => {
                if let Some(id) = self.workspace.index().get(entry).cloned() {
                    self.open_page(&id, now);
                }
            }
            Hit::Nothing => {}
        }
    }

    /// The page under the pointer (`hit`), for the right-click menu; the
    /// primary page if there is none.
    fn page_at(&self, hit: &Hit) -> Option<NodeId> {
        let scene = self.scene();
        match hit {
            Hit::Text { pane, .. } | Hit::LinkLabel { pane, .. } => {
                scene.page_in(*pane).map(|p| p.id().clone())
            }
            Hit::Section(index) => self.screen.section(&scene, *index).map(|(page, _)| page),
            Hit::IndexEntry(entry) => self.workspace.index().get(*entry).cloned(),
            Hit::Nothing => self.workspace.primary().cloned(),
        }
    }

    /// Opens the right-click menu at the pointer.
    fn open_menu(&mut self) {
        let (x, y) = self.pointer_xy();
        let hit = self.screen.hit(&self.scene(), x, y);
        if let Hit::Text { pane, .. } = hit {
            self.focus = pane;
        }
        let page = self.page_at(&hit);
        let subjects = page
            .as_ref()
            .and_then(|id| self.file.document.page(id))
            .map(|p| p.subjects().to_vec())
            .unwrap_or_default();
        let spec = MenuSpec {
            can_copy: self.selected_text().is_some(),
            can_paste: self.focused_page().is_some(),
            delete: page
                .as_ref()
                .and_then(|id| self.file.document.page(id))
                .map(|p| p.title().to_owned()),
            subjects,
        };
        self.hover = Hit::Nothing;
        let (width, height) = self.window_size();
        let menu = Menu::new(&spec, x, y, width, height, &self.metrics);
        self.mode = Mode::Menu { menu, page };
        self.set_cursor_icon(CursorIcon::Default);
        self.request_redraw();
    }

    fn run_menu_action(&mut self, action: MenuAction, page: Option<NodeId>, now: Instant) {
        match action {
            MenuAction::Cut => self.copy_selection(true, now),
            MenuAction::Copy => self.copy_selection(false, now),
            MenuAction::Paste => self.paste(now),
            MenuAction::AddSubject => {
                if let Some(page) = page {
                    let own = self
                        .file
                        .document
                        .page(&page)
                        .map(|p| p.subjects().to_vec())
                        .unwrap_or_default();
                    let items = self
                        .file
                        .document
                        .all_subjects()
                        .into_iter()
                        .filter(|s| !own.contains(s))
                        .map(PickItem::plain)
                        .collect();
                    let picker = Picker::new("Add subject:", items, true, "Type a new subject");
                    self.mode = Mode::Subject { picker, page };
                    self.blink.restart(now);
                }
            }
            MenuAction::DeleteNote => {
                if let Some(page) = page {
                    let title = self
                        .file
                        .document
                        .page(&page)
                        .map_or("", |p| p.title().trim());
                    let question = if title.is_empty() {
                        "Delete this untitled note?".to_owned()
                    } else {
                        format!("Delete \u{201c}{title}\u{201d}?")
                    };
                    let lines = vec![question, "Links to it are removed too.".to_owned()];
                    let dialog = Confirm::new(lines, "Delete");
                    self.mode = Mode::ConfirmDelete { dialog, page };
                }
            }
            MenuAction::Open => self.choose_file(),
            MenuAction::Settings => self.open_settings(now),
            MenuAction::OpenSubject(subject) => {
                let target = self.file.document.subject_page_or_create(&subject);
                self.open_page(&target, now);
            }
        }
        self.request_redraw();
    }

    fn add_subject(&mut self, page: &NodeId, subject: &str, now: Instant) {
        let subject = subject.trim();
        if subject.is_empty() {
            return;
        }
        if let Some(page) = self.file.document.page_mut(page) {
            page.add_subject(subject);
            self.set_status(format!("Added subject \u{201c}{subject}\u{201d}"));
            self.changed(now);
        }
    }

    /// Handles a key press in a picker.
    fn picker_key(&mut self, picker: &mut Picker, event: &KeyEvent) -> PickerKey {
        let key = &event.logical_key;
        let mods = self.modifiers;
        match key {
            Key::Named(NamedKey::Escape) => return PickerKey::Close,
            Key::Named(NamedKey::Enter) => {
                return picker.choice().map_or(PickerKey::Stay, PickerKey::Chosen)
            }
            Key::Named(NamedKey::Tab) => picker.complete(),
            _ if shortcut_for(key, mods.control_key()) == Some(Shortcut::Paste) => {
                if let Some(text) = self.clipboard_text() {
                    picker.insert(&text);
                }
            }
            _ => {
                if let Some(command) = command_for(key, event.text.as_deref(), self.mods()) {
                    picker.apply(command);
                }
            }
        }
        PickerKey::Stay
    }

    fn mods(&self) -> Mods {
        let m = self.modifiers;
        Mods {
            ctrl: m.control_key(),
            shift: m.shift_key(),
            other: m.alt_key() || m.super_key(),
        }
    }

    /// The picker for font setting `name`: its default, then every
    /// installed monospace family, with `current` selected.
    fn font_picker(&self, name: &str, current: &str) -> Picker {
        let default = PickItem {
            label: font_default_label(name, &self.system_font),
            value: String::new(),
        };
        let families = fonts::monospace_families().into_iter().map(PickItem::plain);
        let items = std::iter::once(default).chain(families).collect();
        let label = if name == LINK_FONT {
            "Link font:"
        } else {
            "Font:"
        };
        Picker::new(label, items, false, "No matching fonts").with_value(current)
    }

    /// An edit key in the settings editor (no picker or dialog open).
    fn settings_key(
        &mut self,
        editor: &mut SettingsEditor,
        shortcut: Option<Shortcut>,
        command: Option<EditCommand>,
    ) {
        let before = editor.text();
        match shortcut {
            Some(Shortcut::Paste) => {
                if let Some(text) = self.clipboard_text() {
                    editor.insert(&text);
                }
            }
            Some(Shortcut::Copy | Shortcut::Cut) => {
                let text = editor.selected_text();
                if !text.is_empty() {
                    self.copy(&text);
                    if shortcut == Some(Shortcut::Cut) {
                        editor.apply(EditCommand::Delete);
                    }
                }
            }
            Some(Shortcut::SelectAll) => editor.apply(EditCommand::SelectAll),
            Some(Shortcut::Save) => {}
            None => {
                if let Some(command) = command {
                    editor.apply(command);
                }
            }
        }
        let after = editor.text();
        if after != before {
            let path = editor.path().to_path_buf();
            self.settings_changed(&after, &path);
        }
    }

    /// A left click in the settings editor. The editor goes back into
    /// `self.mode` unless the click closed it.
    fn settings_click(&mut self, mut editor: Box<SettingsEditor>, x: f32, y: f32, now: Instant) {
        let (width, height) = self.window_size();
        let m = &self.metrics;
        if let Some((name, picker)) = editor.picker.take() {
            match picker.item_at(x, y, width, height, m) {
                Some(index) => {
                    if let Some(font) = picker.value_at(index) {
                        self.set_setting(&mut editor, name, &font);
                    }
                }
                None if picker.contains(x, y, width, height, m) => {
                    editor.picker = Some((name, picker));
                }
                // A click outside closes the picker.
                None => {}
            }
        } else if let Some(dialog) = editor.confirm.take() {
            match dialog.button_at(x, y) {
                Some(ConfirmButton::Confirm) => self.reset_settings(&mut editor),
                Some(ConfirmButton::Cancel) => {}
                // The dialog is modal: other clicks do nothing.
                None => editor.confirm = Some(dialog),
            }
        } else {
            match editor.hit(x, y, m) {
                SettingsHit::Text(cursor) => {
                    let double = self.is_double_click(Target::Settings, cursor, now);
                    let moved = if double {
                        editor.select_word(cursor)
                    } else {
                        editor.move_to(cursor, self.modifiers.shift_key())
                    };
                    // Clicks on comments and names place nothing.
                    if moved || double {
                        self.press(Target::Settings, cursor, double, now);
                    }
                }
                SettingsHit::FontLink(name) => {
                    let current = editor.value(name);
                    editor.picker = Some((name, self.font_picker(name, &current)));
                }
                SettingsHit::Reset => {
                    let lines = vec!["Reset all settings to their defaults?".to_owned()];
                    editor.confirm = Some(Confirm::new(lines, "Reset"));
                }
                SettingsHit::Discard => {
                    let original = editor.original().to_owned();
                    let path = editor.path().to_path_buf();
                    self.settings_changed(&original, &path);
                    return;
                }
                SettingsHit::Close => return,
                SettingsHit::Nothing => {}
            }
        }
        self.mode = Mode::Settings(editor);
    }

    /// Puts every setting back to its default, after confirmation.
    fn reset_settings(&mut self, editor: &mut SettingsEditor) {
        editor.reset();
        let path = editor.path().to_path_buf();
        self.settings_changed(&editor.text(), &path);
    }

    /// Puts `value` into setting `name` in the settings editor.
    fn set_setting(&mut self, editor: &mut SettingsEditor, name: &str, value: &str) {
        editor.set_value(name, value);
        let path = editor.path().to_path_buf();
        self.settings_changed(&editor.text(), &path);
    }

    /// Opens the settings file in the settings editor, creating it with
    /// the defaults if it does not exist.
    fn open_settings(&mut self, now: Instant) {
        let path = self.settings_path.clone();
        let text = match storage::read_settings(&path) {
            // Settings added since the file was written show up too.
            Ok(Some(text)) => {
                let completed = complete(&text);
                if completed != text {
                    if let Err(err) = storage::write_atomic(&path, &completed) {
                        self.set_status(format!("Could not update {}: {err}", path.display()));
                    }
                }
                completed
            }
            Ok(None) => {
                let text = default_settings();
                if let Err(err) = storage::write_atomic(&path, &text) {
                    self.set_status(format!("Could not create {}: {err}", path.display()));
                }
                text
            }
            Err(err) => {
                self.set_status(format!("Could not read {}: {err}", path.display()));
                return;
            }
        };
        self.mode = Mode::Settings(Box::new(SettingsEditor::new(path, &text)));
        self.blink.restart(now);
    }

    /// Saves the settings editor's text and applies it, after every edit.
    fn settings_changed(&mut self, text: &str, path: &Path) {
        if let Err(err) = storage::write_atomic(path, text) {
            self.set_status(format!("Could not save settings: {err}"));
        }
        self.apply_settings(Settings::parse(text, &self.settings));
    }

    /// Shows the desktop's file dialog on a background thread.
    fn choose_file(&mut self) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let dir = self
            .path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = dialog::choose_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::FileChosen(chosen));
        });
    }

    /// Switches to the notes file at `path`, saving the current one first.
    fn open_file(&mut self, path: PathBuf) {
        if self.unsaved_since.is_some() {
            self.save();
        }
        match storage::load(&path) {
            Ok(file) => {
                self.workspace = Workspace::new(&file.document, &file.open);
                self.file = file;
                self.path = path;
                self.screen = Screen::default();
                self.mode = Mode::Normal;
                self.collapse();
                self.unsaved_since = None;
                if let Some(gui) = &self.gui {
                    gui.window.set_title(&window_title(&self.path));
                }
                self.set_status(format!("Opened {}", self.path.display()));
            }
            Err(err) => self.set_status(format!("Could not open {}: {err}", path.display())),
        }
    }

    fn set_cursor_icon(&self, icon: CursorIcon) {
        if let Some(gui) = &self.gui {
            gui.window.set_cursor(icon);
        }
    }

    /// Recomputes what the pointer is over and sets the pointer shape.
    fn update_hover(&mut self) {
        let (x, y) = self.pointer_xy();
        let (width, height) = self.window_size();
        match &mut self.mode {
            Mode::Menu { menu, .. } => {
                let item = menu.item_at(x, y, &self.metrics);
                if menu.set_hover(item) {
                    self.request_redraw();
                }
                return;
            }
            Mode::Subject { picker, .. } => {
                let item = picker.item_at(x, y, width, height, &self.metrics);
                if picker.set_hover(item) {
                    self.request_redraw();
                }
                return;
            }
            Mode::Settings(editor) => {
                let icon = if let Some((_, picker)) = &mut editor.picker {
                    let item = picker.item_at(x, y, width, height, &self.metrics);
                    if picker.set_hover(item) {
                        self.request_redraw();
                    }
                    CursorIcon::Default
                } else if let Some(dialog) = &mut editor.confirm {
                    let icon = confirm_hover(dialog, x, y);
                    self.request_redraw();
                    icon
                } else {
                    let hit = editor.hit(x, y, &self.metrics);
                    let link = !matches!(hit, SettingsHit::Text(_) | SettingsHit::Nothing);
                    let hover = if link { hit } else { SettingsHit::Nothing };
                    if editor.hover != hover {
                        editor.hover = hover;
                        self.request_redraw();
                    }
                    match hit {
                        SettingsHit::Text(_) => CursorIcon::Text,
                        SettingsHit::Nothing => CursorIcon::Default,
                        _ => CursorIcon::Pointer,
                    }
                };
                self.set_cursor_icon(icon);
                return;
            }
            Mode::ConfirmDelete { dialog, .. } => {
                let icon = confirm_hover(dialog, x, y);
                self.request_redraw();
                self.set_cursor_icon(icon);
                return;
            }
            Mode::Normal => {}
        }
        let hover = self.screen.hit(&self.scene(), x, y);
        if hover == self.hover {
            return;
        }
        self.set_cursor_icon(match hover {
            Hit::LinkLabel { .. } | Hit::Section(_) | Hit::IndexEntry(_) => CursorIcon::Pointer,
            Hit::Text { .. } => CursorIcon::Text,
            Hit::Nothing => CursorIcon::Default,
        });
        self.hover = hover;
        self.request_redraw();
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, lines) => {
                -lines * WHEEL_LINES * self.metrics.line_height()
            }
            MouseScrollDelta::PixelDelta(pos) => -pos.y as f32,
        };
        let picker = match &mut self.mode {
            Mode::Normal => None,
            Mode::Subject { picker, .. } => Some(picker),
            Mode::Settings(editor) => match &mut editor.picker {
                Some((_, picker)) => Some(picker),
                None if editor.confirm.is_some() => return,
                None => {
                    editor.scroll_by(dy);
                    self.drag_to_pointer();
                    self.update_hover();
                    self.request_redraw();
                    return;
                }
            },
            Mode::Menu { .. } | Mode::ConfirmDelete { .. } => return,
        };
        if let Some(picker) = picker {
            let rows = (dy / self.metrics.line_height()).round() as i32;
            picker.scroll_by(if rows == 0 { dy.signum() as i32 } else { rows });
            self.update_hover();
            self.request_redraw();
            return;
        }
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        let (width, height) = self.window_size();
        let scene = Scene {
            document: &self.file.document,
            theme: &self.settings.theme,
            workspace: &self.workspace,
            metrics: &self.metrics,
            width,
            height,
            expanded: self.expanded.as_ref(),
            focus: self.focus,
        };
        let (x, y) = self.pointer_xy();
        self.screen.scroll_by(&scene, x, y, dy);
        self.drag_to_pointer();
        self.update_hover();
        self.request_redraw();
    }

    fn left_click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.click(now),
            Mode::Menu { menu, page } => {
                let action = menu
                    .item_at(x, y, &self.metrics)
                    .and_then(|item| menu.action(item));
                match action {
                    Some(action) => self.run_menu_action(action, page, now),
                    // A click on a disabled item keeps the menu open; any
                    // click outside closes it without doing anything else.
                    None if menu.contains(x, y) => self.mode = Mode::Menu { menu, page },
                    None => {}
                }
                self.update_hover();
                self.request_redraw();
            }
            Mode::ConfirmDelete { dialog, page } => {
                match dialog.button_at(x, y) {
                    Some(ConfirmButton::Confirm) => self.delete_page(&page, now),
                    Some(ConfirmButton::Cancel) => {}
                    // The dialog is modal: other clicks do nothing.
                    None => self.mode = Mode::ConfirmDelete { dialog, page },
                }
                self.update_hover();
                self.request_redraw();
            }
            Mode::Subject { picker, page } => {
                let (width, height) = self.window_size();
                let m = &self.metrics;
                match picker.item_at(x, y, width, height, m) {
                    Some(index) => {
                        if let Some(subject) = picker.value_at(index) {
                            self.add_subject(&page, &subject, now);
                        }
                    }
                    None if picker.contains(x, y, width, height, m) => {
                        self.mode = Mode::Subject { picker, page };
                    }
                    // Clicking elsewhere cancels the picker and acts normally.
                    None => self.click(now),
                }
                self.request_redraw();
            }
            Mode::Settings(editor) => {
                self.settings_click(editor, x, y, now);
                self.blink.restart(now);
                self.update_hover();
                self.request_redraw();
            }
        }
    }

    fn handle_key(&mut self, event: &KeyEvent, now: Instant) {
        let mods = self.modifiers;
        let escape = event.logical_key == Key::Named(NamedKey::Escape);
        let shortcut = shortcut_for(&event.logical_key, mods.control_key());
        let command = command_for(&event.logical_key, event.text.as_deref(), self.mods());

        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => match shortcut {
                Some(Shortcut::Copy) => self.copy_selection(false, now),
                Some(Shortcut::Cut) => self.copy_selection(true, now),
                Some(Shortcut::Paste) => self.paste(now),
                Some(Shortcut::SelectAll) => self.edit(EditCommand::SelectAll, now),
                Some(Shortcut::Save) => self.save(),
                None if escape && self.expanded.is_some() => {
                    self.collapse();
                    self.after_input(now);
                }
                None => {
                    if let Some(command) = command {
                        self.edit(command, now);
                    }
                }
            },
            Mode::ConfirmDelete { dialog, page } => match &event.logical_key {
                Key::Named(NamedKey::Enter) => self.delete_page(&page, now),
                Key::Named(NamedKey::Escape) => {}
                _ => self.mode = Mode::ConfirmDelete { dialog, page },
            },
            menu @ Mode::Menu { .. } => {
                // Escape closes the menu; other keys are ignored.
                if !escape {
                    self.mode = menu;
                }
            }
            Mode::Subject { mut picker, page } => {
                match self.picker_key(&mut picker, event) {
                    PickerKey::Stay => self.mode = Mode::Subject { picker, page },
                    PickerKey::Close => {}
                    PickerKey::Chosen(subject) => self.add_subject(&page, &subject, now),
                }
                self.blink.restart(now);
            }
            Mode::Settings(mut editor) => {
                let keep_open = if let Some((name, mut picker)) = editor.picker.take() {
                    match self.picker_key(&mut picker, event) {
                        PickerKey::Stay => editor.picker = Some((name, picker)),
                        PickerKey::Close => {}
                        PickerKey::Chosen(font) => self.set_setting(&mut editor, name, &font),
                    }
                    true
                } else if let Some(dialog) = editor.confirm.take() {
                    match &event.logical_key {
                        Key::Named(NamedKey::Enter) => self.reset_settings(&mut editor),
                        Key::Named(NamedKey::Escape) => {}
                        _ => editor.confirm = Some(dialog),
                    }
                    true
                } else if escape {
                    false
                } else {
                    self.settings_key(&mut editor, shortcut, command);
                    true
                };
                if keep_open {
                    self.mode = Mode::Settings(editor);
                }
                self.blink.restart(now);
            }
        }
        self.update_hover();
        self.request_redraw();
    }
}

fn window_title(path: &Path) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name} — notegraph")
}

fn create_gui(event_loop: &ActiveEventLoop, title: &str) -> Result<Gui, Box<dyn Error>> {
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_name("notegraph", "")
        .with_inner_size(INITIAL_SIZE);
    let window = Rc::new(event_loop.create_window(attributes)?);
    let context = Context::new(window.clone())?;
    let surface = Surface::new(&context, window.clone())?;
    let clipboard = match window.display_handle()?.as_raw() {
        // SAFETY: the display outlives the clipboard: `Gui` is dropped in
        // `exiting`, before the event loop closes the connection.
        RawDisplayHandle::Wayland(handle) => {
            Some(unsafe { Clipboard::new(handle.display.as_ptr()) })
        }
        _ => None,
    };
    Ok(Gui {
        window,
        surface,
        clipboard,
    })
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gui.is_some() {
            return;
        }
        match create_gui(event_loop, &window_title(&self.path)) {
            Ok(gui) => {
                let scale = gui.window.scale_factor();
                gui.window.request_redraw();
                self.gui = Some(gui);
                self.set_scale(scale);
            }
            Err(err) => {
                eprintln!("notegraph: cannot open window: {err}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::FileChosen(result) => {
                self.dialog_open = false;
                match result {
                    Ok(Some(path)) => self.open_file(path),
                    Ok(None) => {}
                    Err(message) => self.set_status(message),
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let now = Instant::now();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(_) => {
                if matches!(self.mode, Mode::Menu { .. }) {
                    self.mode = Mode::Normal;
                }
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.set_scale(scale_factor);
                self.request_redraw();
            }
            WindowEvent::Focused(focused) => {
                self.blink.set_active(focused, now);
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.update_hover();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.handle_key(&event, now);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                self.drag_to_pointer();
                self.update_hover();
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = PhysicalPosition::new(-1.0, -1.0);
                self.update_hover();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.drag = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => match button {
                MouseButton::Left => self.left_click(now),
                MouseButton::Right
                    if !matches!(self.mode, Mode::Settings(_) | Mode::ConfirmDelete { .. }) =>
                {
                    self.mode = Mode::Normal;
                    self.open_menu();
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.blink.tick(now) {
            self.request_redraw();
        }
        let autosave_at = self.unsaved_since.map(|since| since + AUTOSAVE_DELAY);
        if autosave_at.is_some_and(|at| at <= now) {
            self.save();
        }
        let status_until = self.status.as_ref().map(|(_, at)| *at + STATUS_DURATION);
        if status_until.is_some_and(|until| until <= now) {
            self.status = None;
            self.request_redraw();
        }
        let wakeups = [
            self.blink.next_wakeup(),
            self.unsaved_since.map(|since| since + AUTOSAVE_DELAY),
            self.status.as_ref().map(|(_, at)| *at + STATUS_DURATION),
        ];
        let wakeup = wakeups.into_iter().flatten().min();
        event_loop.set_control_flow(wakeup.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if self.unsaved_since.is_some() {
            self.save();
        }
        self.gui = None;
    }
}

/// Updates a dialog's hovered link; the pointer shape for (`x`, `y`).
fn confirm_hover(dialog: &mut Confirm, x: f32, y: f32) -> CursorIcon {
    let button = dialog.button_at(x, y);
    dialog.hover = button;
    button.map_or(CursorIcon::Default, |_| CursorIcon::Pointer)
}

/// The link font the settings ask for: `link_font`, or the text
/// `family` when empty, in `link_style`, at `px`.
fn load_link_font(settings: &Settings, family: &str, px: f32) -> Result<LinkFont, FontError> {
    let link_family = if settings.link_font.is_empty() {
        family
    } else {
        &settings.link_font
    };
    LinkFont::load(link_family, px, settings.link_style)
}
