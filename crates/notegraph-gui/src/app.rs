//! The winit application: window, input routing, menus, autosave.

use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use notegraph_core::settings::{complete, default_settings, FONT};
use notegraph_core::{Canvas as CanvasFile, EditCommand, NodeId, Settings, Workspace};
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
use crate::keymap::{command_for, shortcut_for, Shortcut};
use crate::overlay::{
    draw_status, Menu, MenuAction, MenuSpec, PickItem, Picker, SettingsClick, SettingsEditor,
};
use crate::storage;
use crate::text::FontError;
use crate::view::{Fonts, Hit, Metrics, Scene, Screen};

const INITIAL_SIZE: LogicalSize<f64> = LogicalSize::new(1000.0, 700.0);
/// How long after the last change the file is saved.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(1);
/// How long a status message stays on screen.
const STATUS_DURATION: Duration = Duration::from_secs(4);
/// Lines scrolled per mouse-wheel notch.
const WHEEL_LINES: f32 = 3.0;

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
    /// The right-click menu, with the text it would copy and the page it
    /// was opened on.
    Menu {
        menu: Menu,
        copy_text: Option<String>,
        page: Option<NodeId>,
    },
    /// Picking a subject to add to `page`.
    Subject {
        picker: Picker,
        page: NodeId,
    },
    Settings(SettingsEditor),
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
            Ok(text) => Settings::parse(text.as_deref().unwrap_or(""), &Settings::default()),
            Err(err) => {
                let message = format!("Could not read {}: {err}", settings_path.display());
                status = Some((message, Instant::now()));
                Settings::default()
            }
        };
        let fonts = match Fonts::load(&settings.font, settings.font_size) {
            Ok(fonts) => fonts,
            Err(err) => {
                status = Some((format!("{err}; using the system font"), Instant::now()));
                settings.font.clear();
                Fonts::load("", settings.font_size)?
            }
        };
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
        self.fonts.set_size(self.settings.font_size * scale as f32);
        self.metrics = Metrics::new(&mut self.fonts, scale as f32);
    }

    /// Switches to new settings. A font that is not installed (yet: it
    /// may be half typed) keeps the current font.
    fn apply_settings(&mut self, mut settings: Settings) {
        if settings == self.settings {
            return;
        }
        if settings.font != self.settings.font {
            match Fonts::load(&settings.font, settings.font_size * self.scale as f32) {
                Ok(fonts) => self.fonts = fonts,
                Err(_) => settings.font = self.settings.font.clone(),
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
                    editor.draw(&mut canvas, fonts, m, theme, h, cursor, system_font);
                    if let Some(picker) = &editor.picker {
                        picker.draw(&mut canvas, fonts, m, theme, w, h, cursor);
                    }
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

    /// Applies an editing command to the page in the focused editor.
    fn edit(&mut self, command: EditCommand, now: Instant) {
        let columns = self.scene().columns(self.workspace.focus());
        let Some(id) = self.workspace.focused_page().cloned() else {
            return;
        };
        let Some(page) = self.file.document.page_mut(&id) else {
            return;
        };
        let moves_only = matches!(
            command,
            EditCommand::Left
                | EditCommand::Right
                | EditCommand::Up
                | EditCommand::Down
                | EditCommand::LineStart
                | EditCommand::LineEnd
        );
        page.apply(command, columns);
        if moves_only {
            self.after_input(now);
        } else {
            self.changed(now);
        }
    }

    fn paste(&mut self, now: Instant) {
        let Some(text) = self.clipboard_text() else {
            return;
        };
        let Some(id) = self.workspace.focused_page().cloned() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            page.insert(&text);
            self.changed(now);
        }
    }

    /// Opens `page` in the left editor (everything else shifts right).
    fn open_page(&mut self, page: &NodeId, from: Option<&NodeId>, now: Instant) {
        self.workspace.sync(&self.file.document);
        self.workspace.open(page, from);
        self.changed(now);
    }

    fn click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        let edit = self.modifiers.control_key();
        match self.screen.hit(&self.scene(), x, y, edit) {
            Hit::Text { panel, cursor } => {
                self.workspace.set_focus(panel);
                if let Some(id) = self.workspace.page_in(panel).cloned() {
                    if let Some(page) = self.file.document.page_mut(&id) {
                        page.set_cursor(cursor);
                    }
                }
                self.after_input(now);
            }
            Hit::Paragraph { panel, line } => {
                let Some(from) = self.workspace.page_in(panel).cloned() else {
                    return;
                };
                if let Some(target) = self.file.document.follow_or_create_link(&from, line) {
                    self.open_page(&target, Some(&from), now);
                }
            }
            Hit::IndexEntry(entry) => {
                if let Some(id) = self.workspace.index().get(entry).cloned() {
                    self.open_page(&id, None, now);
                }
            }
            Hit::Nothing => {}
        }
    }

    /// Opens the right-click menu at the pointer.
    fn open_menu(&mut self) {
        let (x, y) = self.pointer_xy();
        let hit = self.screen.hit(&self.scene(), x, y, true);
        let mut copy_text = None;
        if let Hit::Text { panel, cursor } = &hit {
            self.workspace.set_focus(*panel);
            copy_text = self
                .workspace
                .page_in(*panel)
                .and_then(|id| self.file.document.page(id))
                .map(|page| page.buffer().line(cursor.line).to_owned())
                .filter(|text| !text.is_empty());
        }
        let page = self.workspace.focused_page().cloned();
        let subjects = page
            .as_ref()
            .and_then(|id| self.file.document.page(id))
            .map(|p| p.subjects().to_vec())
            .unwrap_or_default();
        let spec = MenuSpec {
            can_copy: copy_text.is_some(),
            can_paste: page.is_some(),
            subjects,
        };
        self.hover = Hit::Nothing;
        let (width, height) = self.window_size();
        let menu = Menu::new(&spec, x, y, width, height, &self.metrics);
        self.mode = Mode::Menu {
            menu,
            copy_text,
            page,
        };
        self.set_cursor_icon(CursorIcon::Default);
        self.request_redraw();
    }

    fn run_menu_action(
        &mut self,
        action: MenuAction,
        copy_text: Option<String>,
        page: Option<NodeId>,
        now: Instant,
    ) {
        match action {
            MenuAction::Copy => {
                if let Some(text) = copy_text {
                    self.copy(&text);
                }
            }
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
            MenuAction::Open => self.choose_file(),
            MenuAction::Settings => self.open_settings(now),
            MenuAction::OpenSubject(subject) => {
                let target = self.file.document.subject_page_or_create(&subject);
                self.open_page(&target, None, now);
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
                let modified = mods.control_key() || mods.alt_key() || mods.super_key();
                if let Some(command) = command_for(key, event.text.as_deref(), modified) {
                    picker.apply(command);
                }
            }
        }
        PickerKey::Stay
    }

    /// The font picker: the system default, then every installed
    /// monospace family.
    fn font_picker(&self) -> Picker {
        let system = PickItem {
            label: format!("System default ({})", self.system_font),
            value: String::new(),
        };
        let families = fonts::monospace_families().into_iter().map(PickItem::plain);
        let items = std::iter::once(system).chain(families).collect();
        Picker::new("Font:", items, false, "No matching fonts")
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
        self.mode = Mode::Settings(SettingsEditor::new(path, &text));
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
                let over_button = editor.over_button(x, y, &self.metrics, &self.system_font);
                let icon = match &mut editor.picker {
                    Some(picker) => {
                        let item = picker.item_at(x, y, width, height, &self.metrics);
                        if picker.set_hover(item) {
                            self.request_redraw();
                        }
                        CursorIcon::Default
                    }
                    None if over_button => CursorIcon::Pointer,
                    None => CursorIcon::Text,
                };
                self.set_cursor_icon(icon);
                return;
            }
            Mode::Normal => {}
        }
        let hover = self
            .screen
            .hit(&self.scene(), x, y, self.modifiers.control_key());
        if hover == self.hover {
            return;
        }
        self.set_cursor_icon(match hover {
            Hit::Paragraph { .. } | Hit::IndexEntry(_) => CursorIcon::Pointer,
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
            Mode::Settings(editor) => editor.picker.as_mut(),
            Mode::Menu { .. } => return,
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
        };
        let (x, y) = (self.pointer.x as f32, self.pointer.y as f32);
        self.screen.scroll_by(&scene, x, y, dy);
        self.update_hover();
        self.request_redraw();
    }

    fn left_click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.click(now),
            Mode::Menu {
                menu,
                copy_text,
                page,
            } => {
                let action = menu
                    .item_at(x, y, &self.metrics)
                    .and_then(|item| menu.action(item));
                match action {
                    Some(action) => self.run_menu_action(action, copy_text, page, now),
                    // A click on a disabled item keeps the menu open; any
                    // click outside closes it without doing anything else.
                    None if menu.contains(x, y) => {
                        self.mode = Mode::Menu {
                            menu,
                            copy_text,
                            page,
                        }
                    }
                    None => {}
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
            Mode::Settings(mut editor) => {
                let (width, height) = self.window_size();
                match editor.picker.take() {
                    Some(picker) => match picker.item_at(x, y, width, height, &self.metrics) {
                        Some(index) => {
                            if let Some(font) = picker.value_at(index) {
                                self.set_setting(&mut editor, FONT, &font);
                            }
                        }
                        None if picker.contains(x, y, width, height, &self.metrics) => {
                            editor.picker = Some(picker);
                        }
                        // A click outside closes the picker.
                        None => {}
                    },
                    None => {
                        let clicked = editor.click(x, y, &self.metrics, &self.system_font);
                        if clicked == SettingsClick::FontButton {
                            editor.picker = Some(self.font_picker());
                        }
                    }
                }
                self.mode = Mode::Settings(editor);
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
        let modified = mods.control_key() || mods.alt_key() || mods.super_key();
        let command = command_for(&event.logical_key, event.text.as_deref(), modified);

        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => match shortcut {
                Some(Shortcut::Paste) => self.paste(now),
                Some(Shortcut::Save) => self.save(),
                None => {
                    if let Some(command) = command {
                        self.edit(command, now);
                    }
                }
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
                let keep_open = match editor.picker.take() {
                    Some(mut picker) => {
                        match self.picker_key(&mut picker, event) {
                            PickerKey::Stay => editor.picker = Some(picker),
                            PickerKey::Close => {}
                            PickerKey::Chosen(font) => self.set_setting(&mut editor, FONT, &font),
                        }
                        true
                    }
                    None if escape => false,
                    None => {
                        let before = editor.text();
                        if shortcut == Some(Shortcut::Paste) {
                            if let Some(text) = self.clipboard_text() {
                                editor.insert(&text);
                            }
                        } else if let Some(command) = command {
                            editor.apply(command);
                        }
                        let after = editor.text();
                        if after != before {
                            let path = editor.path().to_path_buf();
                            self.settings_changed(&after, &path);
                        }
                        true
                    }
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
                self.update_hover();
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = PhysicalPosition::new(-1.0, -1.0);
                self.update_hover();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => match button {
                MouseButton::Left => self.left_click(now),
                MouseButton::Right if !matches!(self.mode, Mode::Settings(_)) => {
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
