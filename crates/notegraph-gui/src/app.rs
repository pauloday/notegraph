//! The winit application: window, input routing, menus, autosave.
//!
//! Links, labels and the menu are in [`links`]; the settings editor's
//! handling is in [`settings_mode`].

mod links;
mod log_notes;
mod map_keys;
mod session;
mod settings_mode;
mod vim_keys;

use std::cell::RefCell;
use std::error::Error;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use notegraph_core::grid;
use notegraph_core::map_keys::MapKeys;
use notegraph_core::multicanvas::{self, Moving};
use notegraph_core::session::{Pin, Session};
use notegraph_core::settings::{Values, Wallpaper};
use notegraph_core::vim::{Mode as VimMode, Vim};
use notegraph_core::{
    Canvas as CanvasFile, Cursor, Document, EditCommand, LinkId, NodeId, Settings, TextBuffer,
    Workspace,
};
use smithay_clipboard::Clipboard;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{CursorIcon, Window, WindowId};

use crate::blink::Blink;
use crate::canvas::{Canvas, Recording};
use crate::dialog;
use crate::gpu::GpuSurface;
use crate::graph::{Dragged, Editing, GraphView, MapBackdrop, MapHit, Stage};
use crate::help::Help;
use crate::keymap::{command_for, shortcut_for, Mods, Shortcut};
use crate::link::LinkFont;
use crate::logfiles::LogFiles;
use crate::overlay::{
    draw_status, Choice, Click, Confirm, ConfirmButton, Menu, MenuAction, Picker,
};
use crate::present::{ShmFrame, ShmSurface};
use crate::settings_view::SettingsEditor;
use crate::storage;
use crate::text::FontError;
use crate::view::Rect;
use crate::view::{
    BarPart, Expanded, Focus, Fonts, Hit, LabelEdit, Metrics, Pane, Panel, Recolor, Scene, Screen,
    Side, PRESETS,
};

const INITIAL_SIZE: LogicalSize<f64> = LogicalSize::new(1000.0, 700.0);
/// How long after the last change the file is saved.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(1);
/// How long a status message stays on screen.
const STATUS_DURATION: Duration = Duration::from_secs(4);
/// How often the open notes file is checked for changes made on disk.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// Lines scrolled per mouse-wheel notch.
const WHEEL_LINES: f32 = 3.0;

/// How much one wheel notch zooms the canvas view.
const ZOOM_STEP: f32 = 1.15;
/// Longest gap between the clicks of a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// How much of a panel a click on its scrollbar track scrolls.
pub(super) const PAGE_FRACTION: f32 = 0.9;

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub enum UserEvent {
    /// The file dialog closed: a chosen path, `None` if cancelled, or why
    /// no dialog could be shown.
    FileChosen(Result<Option<PathBuf>, String>),
    /// The file dialog for a new canvas file to link to this one closed.
    AddCanvasPath(Result<Option<PathBuf>, String>),
    /// The file dialog for an existing canvas file to link closed.
    LinkCanvasPath(Result<Option<PathBuf>, String>),
    /// The file dialog for a log note's input file closed, as above.
    LogFileChosen(NodeId, Result<Option<PathBuf>, String>),
}

/// How frames reach the window.
enum Presenter {
    /// Drawn on the CPU into a shared-memory buffer.
    Software(ShmSurface),
    /// Recorded, then drawn with OpenGL.
    Gpu(Box<GpuSurface>, Recording),
}

/// A frame being drawn: the buffer to draw into, or the recording to
/// draw with the GPU.
enum Frame<'a> {
    Software(ShmFrame<'a>),
    Gpu(&'a mut GpuSurface, &'a mut Recording),
}

/// Window resources, which exist only while the application is resumed.
struct Gui {
    // Declared before the window, so dropped before it.
    presenter: Presenter,
    window: Rc<Window>,
    clipboard: Option<Clipboard>,
}

/// What a note picker is for.
#[derive(Debug, Clone)]
enum Purpose {
    /// Open the chosen note (the index).
    Open,
    /// Link this paragraph (page, line) to the chosen note.
    Link((NodeId, usize)),
    /// Centre the chosen note in the canvas view.
    Centre,
    /// Make the chosen wallpaper the map's background.
    Wallpaper,
    /// Make the chosen wallpaper (empty: the map's) this group's
    /// background.
    GroupWallpaper(NodeId),
    /// Show the chosen session of this log note.
    LogSession(NodeId),
}

/// What the window is showing on top of (or instead of) the panels.
enum Mode {
    Normal,
    /// The right-click menu, with the page it was opened on.
    Menu {
        menu: Menu,
        page: Option<NodeId>,
        link: Option<LinkId>,
    },
    /// The help page.
    Help(Help),
    /// Asking whether to delete `page`.
    ConfirmDelete {
        dialog: Confirm,
        page: NodeId,
    },
    /// Asking whether to remove a link that has a label.
    ConfirmUnlink {
        dialog: Confirm,
        link: LinkId,
    },
    /// The open notes file changed on disk: reload it, keep the open
    /// version, or ignore until the next change.
    ConfirmFileChanged {
        dialog: Confirm,
    },
    /// Picking a note from a list.
    PickNote {
        picker: Box<Picker>,
        purpose: Purpose,
    },
    Settings(Box<SettingsEditor>),
    /// The canvas view, instead of the panels.
    Graph(GraphView),
}

/// What a key press does in a [`Picker`].
enum PickerKey {
    /// Keep the picker open.
    Stay,
    Close,
    /// Enter chose this.
    Chosen(Choice),
}

/// What a left-button drag acts on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// Selects text in an editor.
    Pane(Pane),
    /// Selects text in the settings editor.
    Settings,
    /// Selects text in a label box.
    Label(LinkId),
    /// Moves a scrollbar thumb held this far below its top.
    Scrollbar(Panel, f32),
    /// Moves the settings scrollbar's thumb, held this far below its top.
    SettingsBar(f32),
    /// Pans the canvas view; the pointer was last here.
    Pan(f32, f32),
    /// Selects text in the note typed into in the canvas view.
    MapNote,
    /// Moves the selected note in the canvas view's overview; the
    /// pointer was pressed here.
    MoveNote(f32, f32),
    /// Moves a group's block in the canvas view's group overview; the
    /// pointer was pressed here.
    MoveGroup(f32, f32),
    /// Moves the scrollbar thumb of the note selected in the canvas
    /// view, held this far below its top.
    MapThumb(f32),
    /// Moves a whole canvas in the canvas overview (see
    /// `App::canvas_drag`).
    MoveCanvas,
}

pub struct App {
    /// The canvas view under a menu or picker opened on it, to go back to
    /// once that closes.
    map: Option<GraphView>,
    /// The note selected in the canvas view.
    map_note: Option<NodeId>,
    /// The group whose block is being dragged in the group overview.
    map_group: Option<NodeId>,
    /// Whether keys go to the selected note's text (at full size).
    map_typing: bool,
    /// The map's keys: what is half typed, and whether a note is moved.
    map_keys: MapKeys,
    /// The note `]` and `[` go round the links of.
    map_hub: Option<NodeId>,
    /// The group whose label is typed into on the map, and its text.
    group_label: Option<(NodeId, TextBuffer)>,
    /// While a group is drawn in the overview: where the pointer was
    /// pressed, once it has been.
    grouping: Option<Option<(f32, f32)>>,
    /// The group the canvas view's menu was opened in.
    menu_group: Option<NodeId>,
    /// Notes pinned on the map's screen, kept while the map is closed.
    pins: Vec<Pin>,
    /// When the last left click on a note in the canvas view was, and
    /// the note, to detect double-clicks.
    map_last_click: Option<(Instant, NodeId)>,
    /// When the last left click on a note in the right panel was, and
    /// the note, to detect double-clicks that open it.
    note_last_click: Option<(Instant, NodeId)>,
    gui: Option<Gui>,
    proxy: EventLoopProxy<UserEvent>,
    path: PathBuf,
    file: CanvasFile,
    workspace: Workspace,
    settings: Settings,
    /// The user's default settings, for whatever the notes file leaves
    /// out, and where they are kept.
    defaults: Values,
    defaults_path: PathBuf,
    fonts: Fonts,
    /// The family used when the font setting is empty.
    system_font: String,
    scale: f64,
    metrics: Metrics,
    screen: Screen,
    mode: Mode,
    /// The expanded section, if any.
    expanded: Option<Expanded>,
    /// The sections expanded so far, most recent first: in overflow the
    /// right panel orders by this, like a stack.
    section_stack: Vec<(NodeId, usize)>,
    focus: Focus,
    /// The label being edited, and its text.
    label: Option<(LinkId, TextBuffer)>,
    /// The vim mode and half-typed command, while vim keys are on.
    vim: Vim,
    /// The map's background tiles drawn so far, while the map shows.
    backdrop: RefCell<MapBackdrop>,
    /// What the left button is dragging, while it is held.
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
    /// The open file's own name, for its box in the canvas overview.
    file_name: String,
    /// The canvas files linked to the open one, loaded for the canvas
    /// overview.
    others: Vec<crate::graph::LoadedCanvas>,
    /// The linked canvas the note selected on the map, or the group
    /// being dragged, is in; `None` for the open file.
    map_canvas: Option<NodeId>,
    /// The canvas dragged in the canvas overview, and where every canvas
    /// was when the drag began.
    canvas_drag: Option<(NodeId, Vec<multicanvas::CanvasSlot>)>,
    /// Where every canvas goes if the canvas dragged is dropped now: the
    /// map shows it so.
    canvas_preview: Option<Vec<multicanvas::CanvasSlot>>,
    /// The canvas the map menu was opened on, in the canvas overview.
    menu_canvas: Option<NodeId>,
    /// Watches the open notes file for changes made outside the app.
    watch: storage::Watch,
    /// The input files of log notes, created and watched.
    log_files: LogFiles,
    /// When the input files were last looked at.
    log_polled: Option<Instant>,
    /// When the document first changed since the last save.
    unsaved_since: Option<Instant>,
    /// The pointer has moved since what it is over was last worked out.
    /// Pointers report far more often than frames are drawn, so that is
    /// done once a frame, or before the next click or key.
    hover_stale: bool,
    /// Whether the GPU renderer was asked for at start. The renderer is
    /// chosen once; when the setting changes the app restarts.
    gpu_at_start: bool,
    /// Set when the app should exit and start again (on the current
    /// file), to switch renderer.
    restart: bool,
    /// What the notes file kept of how the app looked, shown once the
    /// window has its size.
    pending_session: Option<Session>,
    /// The window's size when last drawn, to keep the map's centre where
    /// it is as the window resizes.
    drawn_size: (f32, f32),
}

/// Whether a click placing the cursor at `cursor` is on the checkbox of
/// paragraph `text` (its first line, the title, has none): on the `[ ]`,
/// or just after it, where a click on its right half lands.
fn on_checkbox(text: &str, cursor: Cursor) -> bool {
    cursor.line > 0
        && notegraph_core::markdown::parse(text)
            .check
            .is_some_and(|c| (c.col..=c.col + 3).contains(&cursor.col))
}

impl App {
    pub fn new(
        proxy: EventLoopProxy<UserEvent>,
        path: PathBuf,
        file: CanvasFile,
    ) -> Result<Self, FontError> {
        let mut status = None;
        let defaults_path = storage::defaults_path();
        let defaults = storage::load_defaults(&defaults_path);
        let mut settings = Settings::from_values(&file.settings, &defaults);
        let mut fonts = match Fonts::load(&settings.font, settings.font_size) {
            Ok(fonts) => fonts,
            Err(err) => {
                status = Some((format!("{err}; using the system font"), Instant::now()));
                settings.font.clear();
                Fonts::load("", settings.font_size)?
            }
        };
        match load_info_font(&settings, &fonts.family, settings.font_size) {
            Ok(link) => fonts.info = link,
            Err(err) => {
                status = Some((
                    format!("{err}; using the text font for links"),
                    Instant::now(),
                ));
                settings.info_font.clear();
            }
        }
        let system_font =
            crate::fonts::locate("").map_or_else(|| fonts.family.clone(), |f| f.family);
        let workspace = Workspace::new(&file.document, &file.open, &file.edited);
        let gpu_at_start = settings.gpu_rendering;
        let mut app = Self {
            gui: None,
            proxy,
            path: path.clone(),
            file,
            workspace,
            settings,
            defaults,
            defaults_path,
            fonts,
            system_font,
            scale: 1.0,
            metrics: Metrics::default(),
            screen: Screen::default(),
            mode: Mode::Normal,
            map: None,
            map_note: None,
            map_group: None,
            map_typing: false,
            map_keys: MapKeys::default(),
            map_hub: None,
            group_label: None,
            grouping: None,
            menu_group: None,
            pins: Vec::new(),
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            others: Vec::new(),
            map_canvas: None,
            canvas_drag: None,
            canvas_preview: None,
            menu_canvas: None,
            map_last_click: None,
            note_last_click: None,
            expanded: None,
            section_stack: Vec::new(),
            focus: Focus::Pane(Pane::Primary),
            label: None,
            vim: Vim::default(),
            backdrop: RefCell::default(),
            drag: None,
            last_click: None,
            blink: Blink::new(Instant::now()),
            modifiers: ModifiersState::empty(),
            pointer: PhysicalPosition::new(0.0, 0.0),
            hover: Hit::Nothing,
            status,
            dialog_open: false,
            watch: storage::Watch::new(&path),
            log_files: LogFiles::default(),
            log_polled: None,
            unsaved_since: None,
            hover_stale: false,
            gpu_at_start,
            restart: false,
            pending_session: None,
            drawn_size: (0.0, 0.0),
        };
        app.pending_session = Some(app.file.session.clone());
        app.set_scale(1.0);
        app.open_log_files();
        app.others = load_linked_canvases(&app.path, &app.file, &app.defaults);
        Ok(app)
    }

    /// Re-derives font sizes from the display scale and the settings.
    fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
        let size = self.settings.font_size;
        let info_size = self.settings.info_size.unwrap_or(size);
        let scale = scale as f32;
        self.fonts.set_size(size * scale, info_size * scale);
        self.metrics = Metrics::new(&mut self.fonts, scale).with_border(self.settings.border_width);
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
        let link_changed = settings.info_font != self.settings.info_font
            || settings.info_style != self.settings.info_style;
        if font_changed || link_changed {
            match load_info_font(&settings, &self.fonts.family, px) {
                Ok(link) => self.fonts.info = link,
                Err(_) => {
                    settings.info_font = self.settings.info_font.clone();
                    settings.info_style = self.settings.info_style;
                }
            }
        }
        // The renderer cannot be swapped under a live window: start again.
        self.restart = settings.gpu_rendering != self.gpu_at_start;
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
        build_scene(SceneParts {
            file: &self.file,
            settings: &self.settings,
            workspace: &self.workspace,
            metrics: &self.metrics,
            size: self.window_size(),
            mode: &self.mode,
            expanded: self.expanded.as_ref(),
            focus: self.focus,
            label: &self.label,
            vim: self.settings.vim.then(|| self.vim.mode().letter()),
            blinking: self.blink.active(),
            menu_group: self.menu_group.as_ref(),
            pins: &self.pins,
            section_stack: &self.section_stack,
            current_file: &self.file_name,
            canvases: &self.others,
            canvas_slots: self
                .canvas_preview
                .as_deref()
                .unwrap_or(&self.file.canvas_layout),
        })
    }

    /// Runs `f` with the screen taken out of `self`, so it can change
    /// while a scene borrows the rest.
    fn with_screen(&mut self, f: impl FnOnce(&mut Screen, &Scene)) {
        let mut screen = std::mem::take(&mut self.screen);
        f(&mut screen, &self.scene());
        self.screen = screen;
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

    /// A file dialog could not be shown or failed: say so on screen and
    /// in the log, so a missing kdialog/zenity is not silent.
    fn dialog_failed(&mut self, message: &str) {
        eprintln!("notegraph: {message}");
        self.set_status(message);
    }

    fn redraw(&mut self) {
        self.back_to_map();
        self.catch_up_pan();
        self.catch_up_hover();
        let (w, h) = self.window_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(w as u32), NonZeroU32::new(h as u32))
        else {
            return;
        };
        if let Some(session) = self.pending_session.take() {
            // The map is placed by the window's size, known only now.
            self.restore(&session);
        } else if self.drawn_size != (w, h) && self.drawn_size != (0.0, 0.0) {
            let (dx, dy) = ((w - self.drawn_size.0) / 2.0, (h - self.drawn_size.1) / 2.0);
            let map = match &mut self.mode {
                Mode::Graph(view) => Some(view),
                _ => self.map.as_mut(),
            };
            if let Some(view) = map {
                // Resized about its centre.
                view.origin = ((view.origin.0 + dx).round(), (view.origin.1 + dy).round());
            }
        }
        self.drawn_size = (w, h);
        let size = self.window_size();
        let moving = self.moving_offset();
        let moving_group = match (&self.drag, &self.map_group) {
            (Some(Target::MoveGroup(..)), Some(group)) => {
                self.moving_offset().map(|offset| (group, offset))
            }
            _ => None,
        };
        let pointer = self.pointer_xy();
        let grouping = self
            .grouping
            .map(|start| start.map(|start| rect_between(start, pointer)));
        let Some(gui) = &mut self.gui else { return };
        let scene = build_scene(SceneParts {
            file: &self.file,
            settings: &self.settings,
            workspace: &self.workspace,
            metrics: &self.metrics,
            size,
            mode: &self.mode,
            expanded: self.expanded.as_ref(),
            focus: self.focus,
            label: &self.label,
            vim: self.settings.vim.then(|| self.vim.mode().letter()),
            blinking: self.blink.active(),
            menu_group: self.menu_group.as_ref(),
            pins: &self.pins,
            section_stack: &self.section_stack,
            current_file: &self.file_name,
            canvases: &self.others,
            canvas_slots: self
                .canvas_preview
                .as_deref()
                .unwrap_or(&self.file.canvas_layout),
        });
        let (m, theme) = (&self.metrics, &self.settings.theme);
        let fonts = &mut self.fonts;
        if !matches!(self.mode, Mode::Graph(_)) {
            // Back to full size after the canvas view's zoom.
            fonts.zoom(1.0);
        }
        let cursor = self.blink.visible();
        let fail = |err: &dyn Error| eprintln!("notegraph: failed to draw: {err}");
        let mut frame = match &mut gui.presenter {
            Presenter::Software(surface) => match surface.frame(width.get(), height.get()) {
                Ok(buffer) => Frame::Software(buffer),
                Err(err) => return fail(&*err),
            },
            Presenter::Gpu(surface, recording) => Frame::Gpu(surface, recording),
        };
        let mut canvas = match &mut frame {
            Frame::Software(buffer) => Canvas::new(buffer, w as usize, h as usize),
            Frame::Gpu(_, recording) => Canvas::record(recording, w as usize, h as usize),
        };
        if let Some(view) = match &self.mode {
            Mode::Graph(view) => Some(view),
            _ => self.map.as_ref(),
        } {
            let editing = Editing {
                note: self.map_note.as_ref(),
                typing: self.map_typing,
                group_label: self.group_label.as_ref().map(|(g, b)| (g, b)),
                label: self.label.as_ref().map(|(link, buffer)| (*link, buffer)),
                cursor,
                backdrop: Some(&self.backdrop),
                moving,
                moving_group,
                grouping,
                canvas: self.map_canvas.as_ref(),
            };
            view.draw(&mut canvas, fonts, &scene, &editing);
            // Menus and pickers over it are drawn at full size.
            fonts.zoom(1.0);
        } else {
            // The texture's memory goes with the map.
            self.backdrop.take();
            if !matches!(self.mode, Mode::Settings(_)) {
                // Pickers and dialogs own the cursor while open.
                let editor_cursor = cursor && matches!(self.mode, Mode::Normal | Mode::Menu { .. });
                self.screen
                    .draw(&mut canvas, &scene, fonts, editor_cursor, &self.hover);
            }
        }
        match &mut self.mode {
            Mode::Settings(editor) => {
                editor.draw(
                    &mut canvas,
                    fonts,
                    m,
                    theme,
                    (w, h),
                    cursor,
                    &self.system_font,
                );
            }
            Mode::PickNote { picker, .. } => {
                picker.draw(&mut canvas, fonts, m, theme, w, h, cursor)
            }
            Mode::Menu { menu, .. } => menu.draw(&mut canvas, fonts, m, theme),
            Mode::Help(help) => help.draw(&mut canvas, fonts, m, theme, (w, h)),
            Mode::Graph(_) => {}
            Mode::ConfirmDelete { dialog, .. }
            | Mode::ConfirmUnlink { dialog, .. }
            | Mode::ConfirmFileChanged { dialog } => {
                dialog.draw(&mut canvas, fonts, m, theme, (w, h))
            }
            Mode::Normal => {}
        }
        let map_prompt = match self.mode {
            Mode::Graph(_) => self.map_keys.prompt(),
            _ => None,
        };
        let prompt = self.settings.vim.then(|| self.vim.prompt()).flatten();
        let prompt = prompt.or(map_prompt);
        if let Some(message) = prompt.as_ref().or(self.status.as_ref().map(|(m, _)| m)) {
            draw_status(&mut canvas, fonts, m, theme, message, (w, h));
        }
        // Asks the compositor to say when it next wants a frame, so redraws
        // keep to the display's pace instead of piling up between them.
        gui.window.pre_present_notify();
        let shown = match frame {
            Frame::Software(buffer) => buffer.present(),
            Frame::Gpu(surface, recording) => surface.present(recording),
        };
        if let Err(err) = shown {
            fail(&*err);
        }
    }

    /// Records a change to the document and shows the cursor.
    fn changed(&mut self, now: Instant) {
        self.unsaved_since.get_or_insert(now);
        self.write_log_files();
        self.after_input(now);
    }

    /// Restarts the blink and keeps the cursor in view after input.
    fn after_input(&mut self, now: Instant) {
        self.settle_log_input(now);
        self.blink.restart(now);
        self.screen.follow_cursor = true;
        self.follow_map_cursor();
        self.update_hover();
        self.request_redraw();
    }

    /// On the map, scrolls the note typed into, if it is taller than it
    /// shows, to keep its cursor in sight.
    fn follow_map_cursor(&mut self) {
        let (Mode::Graph(view), Some(note)) = (&self.mode, &self.map_note) else {
            return;
        };
        if self.label.is_some() || !self.map_typing {
            return;
        }
        let mut view = view.clone();
        view.follow_cursor(&self.scene(), note);
        self.mode = Mode::Graph(view);
    }

    /// Puts what the app shows in the notes file, to save with it; what
    /// the file kept, should it not be shown yet.
    fn keep_session(&mut self) {
        self.file.session = match &self.pending_session {
            Some(pending) => pending.clone(),
            None => self.session(),
        };
    }

    fn save(&mut self) {
        self.file.open = self.workspace.order().to_vec();
        self.file.edited = self.workspace.edited().to_vec();
        match storage::save(&self.path, &self.file) {
            Ok(()) => {
                self.unsaved_since = None;
                self.watch.note_current();
            }
            Err(err) => self.set_status(format!("Could not save {}: {err}", self.path.display())),
        }
    }

    /// Whether the open notes file changed on disk since it was last
    /// loaded or saved; if so, asks what to do about it. A change is
    /// reported once, until the next one.
    fn poll_file_change(&mut self) -> bool {
        if !self.watch.poll() {
            return false;
        }
        let dialog = Confirm::with_middle(
            vec![
                "The notes file changed on disk:".into(),
                self.path.display().to_string(),
            ],
            "Reload",
            Some("Keep mine"),
        );
        self.mode = Mode::ConfirmFileChanged { dialog };
        self.set_status("The notes file changed on disk");
        self.request_redraw();
        true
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

    /// The editor pane with keyboard focus, if an editor has it.
    fn focused_pane(&self) -> Option<Pane> {
        match self.focus {
            Focus::Pane(pane) => Some(pane),
            Focus::Label(_) => None,
        }
    }

    /// The page in the focused editor.
    fn focused_page(&self) -> Option<NodeId> {
        let pane = self.focused_pane()?;
        self.scene().page_in(pane).map(|p| p.id().clone())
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
        let Some(pane) = self.focused_pane() else {
            return;
        };
        let columns = self.screen.columns(&self.scene(), pane);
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
            self.workspace.touch(&id);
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
            self.workspace.touch(&id);
            self.settle();
            self.changed(now);
        }
    }

    /// Collapses the expanded section if its note is gone (removing its
    /// links keeps it open until Esc), and stops editing a label whose
    /// link is gone.
    fn settle(&mut self) {
        if let Some((link, _)) = &self.label {
            if self.file.document.link(*link).is_none() {
                self.leave_label();
            }
        }
        if self.expanded.is_some() && self.scene().page_in(Pane::Section).is_none() {
            self.collapse();
        }
    }

    /// Opens `page` in the main panel. The page it replaces is deleted if
    /// it is empty: empty notes are not kept.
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

    /// Asks whether to delete `page`.
    fn ask_delete(&mut self, page: NodeId) {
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
        let lines = vec![question, "Its links are removed too.".to_owned()];
        let dialog = Confirm::new(lines, "Delete");
        self.mode = Mode::ConfirmDelete { dialog, page };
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
        if self.map_note.as_ref() == Some(page) {
            self.map_note = None;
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

    /// Esc with nothing open: stops editing a label, collapses the
    /// expanded section (unless it is pinned), or closes the main note if
    /// it is empty, deleting it with its links. Otherwise it does nothing.
    fn escape(&mut self, now: Instant) {
        if self.label.is_some() {
            self.leave_label();
        } else if self.expanded.is_some() {
            if !self.pinned() {
                self.collapse();
            }
        } else {
            let primary = self.workspace.primary().cloned();
            let empty = primary
                .as_ref()
                .and_then(|id| self.file.document.page(id))
                .is_some_and(|p| p.is_empty());
            if let (true, Some(id)) = (empty && self.file.document.pages().len() > 1, primary) {
                self.file.document.delete_page(&id);
                self.workspace.sync(&self.file.document);
                self.settle();
                self.changed(now);
                return;
            }
        }
        self.after_input(now);
    }

    /// Places the cursor for a click on text: Shift extends the selection,
    /// a double-click selects a word.
    fn click_text(&mut self, pane: Pane, cursor: Cursor, now: Instant) {
        self.leave_label();
        // A click ends a visual selection.
        if self.vim.mode() == VimMode::Visual {
            self.vim.reset();
        }
        // Leaving the expanded section collapses it, unless it is pinned.
        if pane == Pane::Primary && self.expanded.is_some() && !self.pinned() {
            self.collapse();
        }
        self.focus = Focus::Pane(pane);
        let double = self.is_double_click(Target::Pane(pane), cursor, now);
        let shift = self.modifiers.shift_key();
        let mut on_check = false;
        if let Some(id) = self.focused_page() {
            if let Some(page) = self.file.document.page_mut(&id) {
                if double {
                    page.select_word(cursor);
                } else {
                    page.move_to(cursor, shift);
                }
                on_check = !shift && on_checkbox(page.buffer().line(cursor.line), cursor);
            }
        }
        if !double && !shift {
            if let Some(id) = self.focused_page() {
                if self.log_click(&id, cursor, now) {
                    self.after_input(now);
                    return;
                }
            }
        }
        if on_check {
            // A click on a task's box ticks or clears it.
            self.edit(EditCommand::ToggleCheck, now);
            self.after_input(now);
            return;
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

    /// Follows the pointer with whatever is being dragged.
    fn drag_to_pointer(&mut self) {
        match self.drag {
            Some(Target::Pane(pane)) => self.drag_to(pane),
            Some(Target::Settings) => self.drag_settings(),
            Some(Target::Label(link)) => self.drag_label(link),
            Some(Target::Scrollbar(panel, grab)) => self.drag_thumb(panel, grab),
            Some(Target::SettingsBar(grab)) => self.drag_settings_bar(grab),
            Some(Target::MapNote) => self.drag_map_note(),
            Some(Target::MapThumb(grab)) => self.drag_map_thumb(grab),
            Some(Target::MoveNote(..) | Target::MoveGroup(..)) => self.request_redraw(),
            Some(Target::MoveCanvas) => self.drag_canvas(),
            // Pointers report far more often than frames are drawn: the
            // pan is applied once, when the frame is drawn.
            Some(Target::Pan(..)) => self.request_redraw(),
            None => {}
        }
    }

    /// Pans the map as far as the pointer has moved since the last pan.
    fn catch_up_pan(&mut self) {
        let Some(Target::Pan(x0, y0)) = self.drag else {
            return;
        };
        let (x, y) = self.pointer_xy();
        if (x, y) == (x0, y0) {
            return;
        }
        if let Mode::Graph(view) = &self.mode {
            let mut view = view.clone();
            view.pan(&self.scene(), x - x0, y - y0);
            self.mode = Mode::Graph(view);
            self.drag = Some(Target::Pan(x, y));
        }
    }

    /// How far the note or group being moved in the canvas view has been
    /// dragged.
    fn moving_offset(&self) -> Option<(f32, f32)> {
        let Some(Target::MoveNote(x0, y0) | Target::MoveGroup(x0, y0)) = self.drag else {
            return None;
        };
        let (x, y) = self.pointer_xy();
        Some((x - x0, y - y0))
    }

    /// Drops the group being dragged in the group or canvas overview into
    /// the cell under it: the group and the notes seated in it move
    /// there, into another canvas's file if the cell is in its strip.
    fn drop_group(&mut self, now: Instant) {
        let (Mode::Graph(view), Some(id), Some(offset)) =
            (&self.mode, self.map_group.clone(), self.moving_offset())
        else {
            return;
        };
        let view = view.clone();
        let from = self.map_canvas.take().unwrap_or_else(|| NodeId::from(""));
        let target = view.drop_target(&self.scene(), &from, Dragged::Group(&id), offset);
        self.drag = None;
        self.map_group = None;
        let Some((to, cell)) = target else {
            return self.request_redraw();
        };
        self.drop_into(view, (&from, &to), Moving::Group(&id), cell, now);
    }

    /// Drops the note being moved in the canvas view into the cell under
    /// it, swapping with the note there; the file keeps the new places.
    /// A pinned note moves its pin instead, leaving the file alone.
    fn drop_note(&mut self, now: Instant) {
        let (Mode::Graph(view), Some(id), Some(offset)) =
            (&self.mode, self.map_note.clone(), self.moving_offset())
        else {
            return;
        };
        let mut view = view.clone();
        if let Some(from) = self.map_canvas.take() {
            // A linked canvas's note: into whichever canvas it is over.
            let target = view.drop_target(&self.scene(), &from, Dragged::Note(&id), offset);
            self.drag = None;
            self.map_note = None;
            let Some((to, cell)) = target else {
                return self.request_redraw();
            };
            return self.drop_into(view, (&from, &to), Moving::Note(&id), cell, now);
        }
        if self.pins.iter().any(|p| p.note == id) {
            let scene = self.scene();
            let at = view
                .nodes(&scene)
                .into_iter()
                .find(|n| n.page == id)
                .map(|n| {
                    links::pin_fraction(
                        (n.rect.x + offset.0, n.rect.y + offset.1),
                        (scene.width, scene.height),
                    )
                });
            if let (Some(at), Some(pin)) = (at, self.pins.iter_mut().find(|p| p.note == id)) {
                pin.at = at;
            }
            self.drag = None;
            self.request_redraw();
            return;
        }
        let here = NodeId::from("");
        let target = view.drop_target(&self.scene(), &here, Dragged::Note(&id), offset);
        self.drag = None;
        if let Some((to, cell)) = target.clone().filter(|(to, _)| *to != here) {
            // Over a linked canvas's strip: the note moves files.
            self.map_note = None;
            return self.drop_into(view, (&here, &to), Moving::Note(&id), cell, now);
        }
        let cell = target.map(|(_, cell)| cell);
        let shift = cell.and_then(|cell| grid::move_note(&mut self.file.document, &id, cell));
        match shift {
            Some(shift) => {
                // The grid starts at 0 again: pan so nothing jumps.
                view.follow_shift(&self.scene(), shift);
                self.mode = Mode::Graph(view);
                self.changed(now);
            }
            None => self.request_redraw(),
        }
    }

    /// Extends the selection in the note typed into in the canvas view
    /// to the pointer, while it is over that note.
    fn drag_map_note(&mut self) {
        let (x, y) = self.pointer_xy();
        let (Mode::Graph(view), Some(id)) = (&self.mode, &self.map_note) else {
            return;
        };
        let MapHit::Note(over, cursor) =
            view.hit(&self.scene(), x, y, None, self.map_note.as_ref())
        else {
            return;
        };
        if over != *id {
            return;
        }
        if let Some(page) = self.file.document.page_mut(&over) {
            if page.cursor() != cursor {
                page.move_to(cursor, true);
                self.blink.restart(Instant::now());
                self.request_redraw();
            }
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

    /// Moves a scrollbar thumb held `grab` pixels below its top to the
    /// pointer.
    fn drag_thumb(&mut self, panel: Panel, grab: f32) {
        let (_, y) = self.pointer_xy();
        let scene = self.scene();
        let Some(bar) = self.screen.scrollbar(&scene, panel) else {
            return;
        };
        let scroll = bar.scroll_for(y - grab);
        self.with_screen(|screen, scene| screen.set_scroll(scene, panel, scroll));
        self.request_redraw();
    }

    /// A press on the scrollbar of the note selected in the canvas view:
    /// the thumb starts a drag, the track above or below it scrolls by
    /// most of the note. The note stays selected. Whether it was there.
    fn map_scrollbar_press(&mut self, view: &GraphView, x: f32, y: f32) -> bool {
        let Some(note) = self.map_note.clone() else {
            return false;
        };
        let scene = self.scene();
        let Some(bar) = view.note_scrollbar(&scene, &note) else {
            return false;
        };
        if !bar.track.contains(x, y) {
            return false;
        }
        let page = bar.track.h * PAGE_FRACTION;
        let dy = match bar.part_at(y) {
            BarPart::Thumb => {
                self.drag = Some(Target::MapThumb(y - bar.thumb.y));
                return true;
            }
            BarPart::Before => -page,
            BarPart::After => page,
        };
        let mut view = view.clone();
        view.scroll_note(&scene, &note, dy);
        self.mode = Mode::Graph(view);
        self.request_redraw();
        true
    }

    /// Ends drawing a group, dragged from `start` to the pointer: a group
    /// round the overview's cells the rectangle touches, if any.
    fn finish_group(&mut self, start: (f32, f32), now: Instant) {
        self.grouping = None;
        let Mode::Graph(view) = &self.mode else {
            return;
        };
        let rect = rect_between(start, self.pointer_xy());
        let Some((a, b)) = view.group_cells(&self.scene(), &rect) else {
            return;
        };
        let mut view = view.clone();
        let (_, shift) = grid::add_group(&mut self.file.document, a, b);
        view.follow_shift(&self.scene(), shift);
        self.mode = Mode::Graph(view);
        self.changed(now);
    }

    /// Drags the selected map note's scrollbar thumb, held `grab` below
    /// its top.
    fn drag_map_thumb(&mut self, grab: f32) {
        let (_, y) = self.pointer_xy();
        let (Mode::Graph(view), Some(note)) = (&self.mode, &self.map_note) else {
            return;
        };
        let mut view = view.clone();
        view.drag_note_thumb(&self.scene(), note, y - grab);
        self.mode = Mode::Graph(view);
        self.request_redraw();
    }

    /// A press on a scrollbar: the thumb starts a drag; the track above or
    /// below it scrolls by most of a panel.
    fn scrollbar_press(&mut self, panel: Panel, part: BarPart) {
        let (_, y) = self.pointer_xy();
        let scene = self.scene();
        let Some(bar) = self.screen.scrollbar(&scene, panel) else {
            return;
        };
        let page = bar.track.h * PAGE_FRACTION;
        let scroll = self.screen.scroll(&scene, panel);
        let target = match part {
            BarPart::Thumb => {
                self.drag = Some(Target::Scrollbar(panel, y - bar.thumb.y));
                return;
            }
            BarPart::Before => scroll - page,
            BarPart::After => scroll + page,
        };
        self.with_screen(|screen, scene| screen.set_scroll(scene, panel, target));
        self.request_redraw();
    }

    fn click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        let hit = self.screen.hit(&self.scene(), x, y);
        if self.double_click_section(&hit, now) {
            return;
        }
        if !matches!(hit, Hit::Label { .. } | Hit::Scrollbar(..)) {
            self.leave_label();
        }
        match hit {
            Hit::Text { pane, cursor } => self.click_text(pane, cursor, now),
            Hit::Band { side, line } if self.expanded.is_some() => {
                self.move_link_end(side, line, now)
            }
            Hit::Band { line, .. } => self.start_add_link(line, now),
            Hit::Section(index) => self.expand(index, now),
            Hit::Pin(index) => self.pin(index, now),
            Hit::TogglePin => self.toggle_pin(now),
            Hit::Edit(index) => {
                if let Some(shown) = self.screen.section(&self.scene(), index) {
                    self.open_page(&shown.page, now);
                }
            }
            Hit::EditExpanded => {
                if let Some(page) = self.expanded.as_ref().map(|e| e.page.clone()) {
                    self.open_page(&page, now);
                }
            }
            Hit::Label { link, cursor } => self.start_label(link, cursor, now),
            Hit::Scrollbar(panel, part) => self.scrollbar_press(panel, part),
            Hit::Nothing => self.after_input(now),
        }
    }

    /// Opens the note in the right panel that `hit` is on in the main
    /// panel, if this click completes a double-click on it. Returns
    /// whether it did.
    fn double_click_section(&mut self, hit: &Hit, now: Instant) -> bool {
        let in_section = matches!(
            hit,
            Hit::Section(_)
                | Hit::Text {
                    pane: Pane::Section,
                    ..
                }
                | Hit::Band {
                    side: Side::Section,
                    ..
                }
        );
        let primary = self.workspace.primary().cloned();
        let page = in_section
            .then(|| self.paragraph_at(hit).map(|(page, _)| page))
            .flatten()
            .filter(|page| Some(page) != primary.as_ref());
        let first = self.note_last_click.take();
        let Some(page) = page else {
            return false;
        };
        if first.is_some_and(|(at, p)| now - at < DOUBLE_CLICK && p == page) {
            self.leave_label();
            self.open_page(&page, now);
            self.last_click = None;
            self.drag = None;
            self.request_redraw();
            return true;
        }
        self.note_last_click = Some((now, page));
        false
    }

    /// A middle-button press in the editors: switches to the canvas view
    /// on the note under the pointer, typing into it, placed so the text
    /// under the pointer stays there, and pans while the button is held.
    fn middle_press(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        let hit = self.screen.hit(&self.scene(), x, y);
        let Some((page, line)) = self.paragraph_at(&hit) else {
            return;
        };
        let cursor = match hit {
            Hit::Text { cursor, .. } => cursor,
            _ => Cursor { line, col: 0 },
        };
        self.leave_label();
        if self.workspace.primary() != Some(&page) {
            self.open_page(&page, now);
        }
        if let (Hit::Text { .. }, Some(p)) = (&hit, self.file.document.page_mut(&page)) {
            p.move_to(cursor, false);
        }
        let mut view = GraphView::new(&self.scene());
        view.align(&self.scene(), &page, line, (x, y));
        self.mode = Mode::Graph(view);
        self.map_note = Some(page);
        self.map_typing = true;
        self.drag = Some(Target::Pan(x, y));
        self.set_cursor_icon(CursorIcon::Grabbing);
        self.blink.restart(now);
        self.request_redraw();
    }

    fn mods(&self) -> Mods {
        let m = self.modifiers;
        Mods {
            ctrl: m.control_key(),
            shift: m.shift_key(),
            other: m.alt_key() || m.super_key(),
        }
    }

    fn shortcut(&self, event: &KeyEvent) -> Option<Shortcut> {
        shortcut_for(&event.logical_key, self.modifiers.control_key())
    }

    fn command(&self, event: &KeyEvent) -> Option<EditCommand> {
        command_for(&event.logical_key, event.text.as_deref(), self.mods())
    }

    /// Handles a key press in a picker.
    fn picker_key(&mut self, picker: &mut Picker, event: &KeyEvent) -> PickerKey {
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => return PickerKey::Close,
            Key::Named(NamedKey::Enter) => {
                return picker.pick().map_or(PickerKey::Stay, PickerKey::Chosen)
            }
            Key::Named(NamedKey::Tab) => picker.complete(),
            _ if self.shortcut(event) == Some(Shortcut::Paste) => {
                if let Some(text) = self.clipboard_text() {
                    picker.insert(&text);
                }
            }
            _ => {
                if let Some(command) = self.command(event) {
                    picker.apply(command);
                }
            }
        }
        PickerKey::Stay
    }

    /// The folder a file dialog starts in: the notes file's.
    fn dialog_dir(&self) -> PathBuf {
        self.path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    /// Shows the desktop's file dialog on a background thread.
    fn choose_file(&mut self) {
        if self.dialog_open {
            eprintln!("notegraph: a file dialog is already open");
            return;
        }
        self.dialog_open = true;
        let dir = self.dialog_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            eprintln!(
                "notegraph: opening the open-file dialog in {}",
                dir.display()
            );
            let chosen = dialog::choose_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::FileChosen(chosen));
        });
    }

    /// Shows the desktop's save dialog, for where to put a new canvas
    /// file to link to this one, on a background thread.
    fn choose_add_canvas(&mut self) {
        if self.dialog_open {
            eprintln!("notegraph: a file dialog is already open");
            return;
        }
        self.dialog_open = true;
        let dir = self.dialog_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = dialog::choose_new_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::AddCanvasPath(chosen));
        });
    }

    /// Shows the desktop's open dialog, for an existing canvas file to
    /// link to this one, on a background thread.
    fn choose_link_canvas(&mut self) {
        if self.dialog_open {
            eprintln!("notegraph: a file dialog is already open");
            return;
        }
        self.dialog_open = true;
        let dir = self.dialog_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = dialog::choose_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::LinkCanvasPath(chosen));
        });
    }

    /// Makes a fresh canvas file at `path` unless one is there already,
    /// links it to this file, and zooms out to the canvas overview.
    fn add_canvas_link(&mut self, path: PathBuf, now: Instant) {
        if let Err(err) = storage::create(&path) {
            self.set_status(format!("Could not create {}: {err}", path.display()));
            return;
        }
        let dir = self.dialog_dir();
        let file = path
            .strip_prefix(&dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        self.file
            .canvases
            .push(notegraph_core::multicanvas::CanvasLink {
                id: NodeId::generate(),
                file,
            });
        self.changed(now);
        self.others = load_linked_canvases(&self.path, &self.file, &self.defaults);
        if let Mode::Graph(view) = &mut self.mode {
            view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
        } else if let Some(view) = self.map.clone() {
            let mut view = view;
            view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
            self.mode = Mode::Graph(view);
        }
        self.request_redraw();
    }

    /// Links the existing canvas file at `path` to this file. It is not
    /// copied or opened here.
    fn link_canvas(&mut self, path: PathBuf, now: Instant) {
        let dir = self.dialog_dir();
        let file = path
            .strip_prefix(&dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        if self.file.canvases.iter().any(|link| link.file == file) {
            self.set_status(format!("{} is already linked", path.display()));
            return;
        }
        self.file
            .canvases
            .push(notegraph_core::multicanvas::CanvasLink {
                id: NodeId::generate(),
                file,
            });
        self.changed(now);
        self.others = load_linked_canvases(&self.path, &self.file, &self.defaults);
        self.request_redraw();
    }

    /// Removes the linked canvas the menu was opened on, then opens that
    /// file in another window.
    fn unlink_canvas(&mut self, now: Instant) {
        let Some(id) = self.menu_canvas.clone() else {
            return;
        };
        let Some(at) = self.file.canvases.iter().position(|link| link.id == id) else {
            return;
        };
        let link = self.file.canvases.remove(at);
        self.file
            .canvas_layout
            .retain(|s| s.canvas != link.id.as_str());
        self.menu_canvas = None;
        self.changed(now);
        self.others = load_linked_canvases(&self.path, &self.file, &self.defaults);
        self.save();
        let path = self.dialog_dir().join(&link.file);
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(&path).spawn();
        } else {
            self.open_file(path);
        }
    }

    /// Puts a note or group dragged on the map from canvas `from` into
    /// cell `cell` of canvas `to` (each `""` for the open file): moved
    /// on its grid when they are the same canvas, else moved between
    /// the two files (see [`multicanvas::move_between`]), which are both
    /// saved.
    fn drop_into(
        &mut self,
        mut view: GraphView,
        (from, to): (&NodeId, &NodeId),
        what: Moving,
        cell: grid::Cell,
        now: Instant,
    ) {
        if from == to {
            let document = match self.others.iter_mut().find(|c| c.id == *from) {
                Some(other) => &mut other.canvas.document,
                None => &mut self.file.document,
            };
            let shift = match what {
                Moving::Note(page) => grid::move_note(document, page, cell),
                Moving::Group(group) => grid::move_group(document, group, cell),
            };
            let Some(shift) = shift else {
                return self.request_redraw();
            };
            if from.as_str().is_empty() {
                view.follow_shift(&self.scene(), shift);
                self.mode = Mode::Graph(view);
                return self.changed(now);
            }
            self.save_linked(&[from]);
            return self.request_redraw();
        }
        let (src_path, dst_path) = (self.canvas_path(from), self.canvas_path(to));
        let moved = {
            let (src, dst) = self.two_canvases(from, to);
            let (Some(src), Some(dst)) = (src, dst) else {
                return self.request_redraw();
            };
            multicanvas::move_between(src, &src_path, dst, &dst_path, what, cell)
        };
        let Some(moved) = moved else {
            self.set_status("There is no room for the group there");
            return self.request_redraw();
        };
        // Any other canvas linked to a moved note follows it.
        let mut followed = Vec::new();
        for other in &mut self.others {
            if other.id != *from
                && other.id != *to
                && multicanvas::retarget(
                    &mut other.canvas.link_edges,
                    &moved.notes,
                    &src_path,
                    &dst_path,
                )
            {
                followed.push(other.id.clone());
            }
        }
        let here = from.as_str().is_empty() || to.as_str().is_empty();
        if !here {
            multicanvas::retarget(
                &mut self.file.link_edges,
                &moved.notes,
                &src_path,
                &dst_path,
            );
        }
        // Nothing in the open file jumps when its grid shifts.
        let scene = self.scene();
        if from.as_str().is_empty() {
            view.follow_shift(&scene, moved.src_shift);
        } else if to.as_str().is_empty() {
            view.follow_shift(&scene, moved.dst_shift);
        }
        self.mode = Mode::Graph(view);
        if self.file.document.pages().is_empty() {
            self.file.document = Document::new();
        }
        self.workspace.sync(&self.file.document);
        self.settle();
        let mut saved: Vec<&NodeId> = vec![from, to];
        saved.extend(followed.iter());
        self.save_linked(&saved);
        self.changed(now);
        self.save();
    }

    /// Mutable access to two different canvases, the open file's (`""`)
    /// or linked ones, in the order asked.
    fn two_canvases(
        &mut self,
        a: &NodeId,
        b: &NodeId,
    ) -> (Option<&mut CanvasFile>, Option<&mut CanvasFile>) {
        let mut own = Some(&mut self.file);
        let mut first = None;
        let mut second = None;
        if a.as_str().is_empty() {
            first = own.take();
        } else if b.as_str().is_empty() {
            second = own.take();
        }
        for other in &mut self.others {
            if other.id == *a && first.is_none() {
                first = Some(&mut other.canvas);
            } else if other.id == *b && second.is_none() {
                second = Some(&mut other.canvas);
            }
        }
        (first, second)
    }

    /// The full path of canvas `id`'s file (`""`: the open file), which
    /// names it in inter-canvas links.
    fn canvas_path(&self, id: &NodeId) -> String {
        match self.others.iter().find(|c| c.id == *id) {
            Some(other) => other.path.clone(),
            None => full_path(&self.path),
        }
    }

    /// Writes the linked canvases `ids` to their files; the open file
    /// (`""`) is saved as usual.
    fn save_linked(&mut self, ids: &[&NodeId]) {
        let mut failed = None;
        for other in self.others.iter().filter(|o| ids.contains(&&o.id)) {
            if let Err(err) = storage::save(Path::new(&other.path), &other.canvas) {
                let message = format!("Could not save {}: {err}", other.file);
                eprintln!("notegraph: {message}");
                failed = Some(message);
            }
        }
        if let Some(message) = failed {
            self.set_status(message);
        }
    }

    /// Switches to the notes file at `path`, saving the current one first.
    fn open_file(&mut self, path: PathBuf) {
        self.keep_session();
        self.save();
        // A file opened from the canvas view opens in it.
        let in_map = self.map.is_some() || matches!(self.mode, Mode::Graph(_));
        match storage::load(&path) {
            Ok(file) => self.adopt_file(file, path, in_map),
            Err(err) => self.set_status(format!("Could not open {}: {err}", path.display())),
        }
    }

    /// Reloads the open notes file from disk, discarding local edits.
    fn reload_file(&mut self) {
        let path = self.path.clone();
        let in_map = self.map.is_some() || matches!(self.mode, Mode::Graph(_));
        match storage::load(&path) {
            Ok(file) => self.adopt_file(file, path, in_map),
            Err(err) => self.set_status(format!("Could not reload {}: {err}", path.display())),
        }
    }

    /// Makes `file` the open one, at `path`.
    fn adopt_file(&mut self, file: CanvasFile, path: PathBuf, in_map: bool) {
        self.close_log_files();
        self.workspace = Workspace::new(&file.document, &file.open, &file.edited);
        let settings = Settings::from_values(&file.settings, &self.defaults);
        self.file = file;
        self.apply_settings(settings);
        self.path = path;
        self.file_name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.others = load_linked_canvases(&self.path, &self.file, &self.defaults);
        self.watch = storage::Watch::new(&self.path);
        self.screen = Screen::default();
        self.mode = Mode::Normal;
        self.collapse();
        self.map = None;
        self.map_note = None;
        self.label = None;
        if in_map {
            self.mode = Mode::Graph(GraphView::new(&self.scene()));
        }
        self.unsaved_since = None;
        self.pending_session = Some(self.file.session.clone());
        self.request_redraw();
        if let Some(gui) = &self.gui {
            gui.window.set_title(&window_title(&self.path));
        }
        self.open_log_files();
        self.set_status(format!("Opened {}", self.path.display()));
    }

    fn set_cursor_icon(&self, icon: CursorIcon) {
        if let Some(gui) = &self.gui {
            gui.window.set_cursor(icon);
        }
    }

    /// A left click in the canvas view: into a note's text or a label to
    /// type there, while the zoom shows all the text; else it pans.
    fn map_click(&mut self, view: &GraphView, x: f32, y: f32, now: Instant) {
        // Drawing a group: the press starts its rectangle, in the
        // overview only.
        if self.grouping.is_some() {
            self.grouping = (view.stage() == Stage::Overview).then_some(Some((x, y)));
            return;
        }
        // Groups' labels are over everything: a click edits one.
        let typed = self
            .group_label
            .as_ref()
            .map(|(g, b)| (g.clone(), b.text()));
        let typed = typed.as_ref().map(|(g, t)| (g, t.as_str()));
        if let Some((group, col)) = view.group_tag_at(&self.scene(), typed, x, y) {
            self.start_group_label(group, col, now);
            return;
        }
        self.group_label = None;
        if self.map_scrollbar_press(view, x, y) {
            return;
        }
        let editing = self.label.as_ref().map(|(link, _)| *link);
        let (hit, clicked) = {
            let scene = self.scene();
            (
                view.hit(&scene, x, y, editing, self.map_note.as_ref()),
                view.note_at(&scene, x, y),
            )
        };
        let first = self
            .map_last_click
            .take()
            .filter(|(at, id)| now - *at < DOUBLE_CLICK && clicked.as_ref() == Some(id));
        if let Some((_, id)) = first {
            // A double-click on a note edits it in the editor, the cursor
            // where it was clicked.
            self.leave_label();
            self.map = None;
            self.map_note = None;
            self.mode = Mode::Normal;
            self.open_page(&id, now);
            if let (MapHit::Note(hit_id, cursor), Some(page)) =
                (&hit, self.file.document.page_mut(&id))
            {
                if *hit_id == id {
                    page.set_cursor(*cursor);
                }
            }
            self.focus = Focus::Pane(Pane::Primary);
            self.drag = None;
            self.set_cursor_icon(CursorIcon::Text);
            self.after_input(now);
            return;
        }
        if let Some(id) = clicked.clone() {
            self.map_last_click = Some((now, id));
        }
        match hit {
            MapHit::Note(id, cursor) => {
                self.leave_label();
                if let Some(page) = self.file.document.page_mut(&id) {
                    page.move_to(
                        cursor,
                        self.modifiers.shift_key() && self.map_note == Some(id.clone()),
                    );
                }
                if self.workspace.primary() != Some(&id) {
                    self.open_page(&id, now);
                }
                if self.vim.mode() == VimMode::Visual {
                    self.vim.reset();
                }
                self.map_note = Some(id);
                self.map_typing = true;
                self.drag = Some(Target::MapNote);
            }
            MapHit::Label(link, col) => {
                self.map_note = None;
                if editing != Some(link) {
                    self.leave_label();
                    let text = self.file.document.link(link).map_or("", |l| &l.label);
                    self.label = Some((link, TextBuffer::from_text(text)));
                }
                if let Some((_, buffer)) = &mut self.label {
                    buffer.move_to(Cursor { line: 0, col }, false);
                }
                self.focus = Focus::Label(link);
            }
            MapHit::Nothing => {
                // Zoomed out, a click on a note selects it, and dragging
                // pans either way.
                self.map_note = None;
                self.map_group = None;
                self.map_canvas = None;
                self.leave_label();
                self.drag = Some(Target::Pan(x, y));
                if view.reflowed() {
                    self.overview_press(view, clicked, (x, y), now);
                }
            }
        }
        self.after_input(now);
    }

    /// A press in an overview, on this file's note `clicked` or elsewhere:
    /// dragging a note moves it, this file's or a linked canvas's; in the
    /// canvas overview a group is dragged by its block or any note in it,
    /// and a canvas by the rest of its part of the map.
    fn overview_press(
        &mut self,
        view: &GraphView,
        clicked: Option<NodeId>,
        (x, y): (f32, f32),
        now: Instant,
    ) {
        let here = NodeId::from("");
        let (note, group, canvas) = {
            let scene = self.scene();
            let note = match clicked {
                Some(id) => Some((here.clone(), id)),
                None => view.neighbour_note_at(&scene, x, y),
            };
            let in_canvases = view.stage() == Stage::CanvasOverview;
            let document = |canvas: &NodeId| match self.others.iter().find(|c| c.id == *canvas) {
                Some(other) => &other.canvas.document,
                None => &self.file.document,
            };
            let group = match &note {
                Some((canvas, id)) => {
                    grid::group_of(document(canvas), id).map(|g| (canvas.clone(), g))
                }
                None => view
                    .group_at(&scene, x, y)
                    .map(|g| (here.clone(), g))
                    .or_else(|| view.neighbour_group_at(&scene, x, y)),
            }
            .filter(|_| in_canvases);
            let canvas = in_canvases.then(|| view.canvas_at(&scene, x, y));
            (note, group, canvas)
        };
        let linked = |canvas: NodeId| (!canvas.as_str().is_empty()).then_some(canvas);
        if let Some((canvas, group)) = group {
            self.map_canvas = linked(canvas);
            self.map_group = Some(group);
            self.drag = Some(Target::MoveGroup(x, y));
        } else if let Some((canvas, id)) = note {
            if canvas == here && self.workspace.primary() != Some(&id) {
                self.open_page(&id, now);
            }
            self.map_canvas = linked(canvas);
            self.map_note = Some(id);
            self.map_typing = false;
            self.drag = Some(Target::MoveNote(x, y));
        } else if let Some(canvas) = canvas {
            let ids: Vec<&str> = self.others.iter().map(|c| c.id.as_str()).collect();
            let slots = multicanvas::slots(&self.file.canvas_layout, &ids);
            self.canvas_drag = Some((canvas, slots));
            self.drag = Some(Target::MoveCanvas);
        }
    }

    /// Shows where the canvas being dragged would go, judged against
    /// where every canvas was when the drag began.
    fn drag_canvas(&mut self) {
        let (Some((moving, start)), Mode::Graph(view)) = (self.canvas_drag.clone(), &self.mode)
        else {
            return;
        };
        let view = view.clone();
        let (x, y) = self.pointer_xy();
        self.canvas_preview = Some(start.clone());
        let target = view.canvas_drop(&self.scene(), &moving, x, y);
        let mut slots = start;
        if let Some((target, drop)) = target {
            multicanvas::place(&mut slots, moving.as_str(), target.as_str(), drop);
        }
        self.canvas_preview = Some(slots);
        self.request_redraw();
    }

    /// Leaves the canvas dragged where it is shown: the file keeps every
    /// canvas's slot from now on.
    fn drop_canvas(&mut self, now: Instant) {
        self.drag = None;
        let start = self.canvas_drag.take().map(|(_, slots)| slots);
        match self.canvas_preview.take() {
            Some(slots) if Some(&slots) != start.as_ref() => {
                self.file.canvas_layout = slots;
                self.changed(now);
            }
            _ => self.request_redraw(),
        }
    }

    /// A key press while typing into note `id` in the canvas view, whose
    /// text wraps at `columns`.
    fn map_key(&mut self, id: &NodeId, columns: usize, event: &KeyEvent, now: Instant) {
        let shortcut = self.shortcut(event);
        let command = self.command(event);
        let paste = match shortcut {
            Some(Shortcut::Paste) => self.clipboard_text(),
            _ => None,
        };
        let Some(page) = self.file.document.page_mut(id) else {
            return;
        };
        let before = page.buffer().lines().to_vec();
        let mut copied = None;
        match (shortcut, command) {
            (Some(Shortcut::Paste), _) => {
                if let Some(text) = paste {
                    page.insert(&text);
                }
            }
            (Some(Shortcut::Copy | Shortcut::Cut), _) => {
                copied = page.buffer().selected_text();
                if shortcut == Some(Shortcut::Cut) && copied.is_some() {
                    page.apply(EditCommand::Backspace, columns);
                }
            }
            (Some(Shortcut::SelectAll), _) => page.apply(EditCommand::SelectAll, columns),
            (Some(Shortcut::Save), _) => self.save(),
            (None, Some(command)) => page.apply(command, columns),
            (None, None) => {}
        }
        let Some(page) = self.file.document.page(id) else {
            return;
        };
        let edited = page.buffer().lines() != before.as_slice();
        if let Some(text) = copied.filter(|t| !t.is_empty()) {
            self.copy(&text);
        }
        if edited {
            self.workspace.touch(id);
            self.changed(now);
        } else {
            self.after_input(now);
        }
    }

    /// Returns to the canvas view once a menu or picker opened on it has
    /// closed.
    fn back_to_map(&mut self) {
        if matches!(self.mode, Mode::Normal) {
            if let Some(view) = self.map.take() {
                self.mode = Mode::Graph(view);
            }
        }
    }

    /// Recomputes what the pointer is over, sets the pointer shape and
    /// redraws.
    fn update_hover(&mut self) {
        self.refresh_hover();
        self.request_redraw();
    }

    /// Works out what the pointer is over, if it has moved since.
    fn catch_up_hover(&mut self) {
        if std::mem::take(&mut self.hover_stale) {
            self.refresh_hover();
        }
    }

    /// Recomputes what the pointer is over and sets the pointer shape.
    fn refresh_hover(&mut self) {
        self.hover_stale = false;
        self.back_to_map();
        if matches!(self.drag, Some(Target::Pan(..))) {
            // Nothing is hovered while the map is dragged.
            return;
        }
        let (x, y) = self.pointer_xy();
        let (width, height) = self.window_size();
        // Text can be clicked into in the canvas view; elsewhere it pans.
        let on_bar = |view: &GraphView| {
            let note = self.map_note.as_ref()?;
            let bar = view.note_scrollbar(&self.scene(), note)?;
            bar.track.contains(x, y).then_some(())
        };
        let map_icon = match &self.mode {
            Mode::Graph(_) if self.grouping.is_some() => CursorIcon::Crosshair,
            Mode::Graph(view) if on_bar(view).is_some() => CursorIcon::Default,
            Mode::Graph(view) if view.group_tag_at(&self.scene(), None, x, y).is_some() => {
                CursorIcon::Text
            }
            Mode::Graph(view) => {
                match view.hit(&self.scene(), x, y, None, self.map_note.as_ref()) {
                    MapHit::Note(..) | MapHit::Label(..) => CursorIcon::Text,
                    MapHit::Nothing => CursorIcon::Grab,
                }
            }
            _ => CursorIcon::Grab,
        };
        let icon = match &mut self.mode {
            Mode::Menu { menu, .. } => {
                menu.point(x, y, &self.metrics);
                CursorIcon::Default
            }
            Mode::PickNote { picker, .. } => {
                let item = picker.item_at(x, y, width, height, &self.metrics);
                picker.set_hover(item);
                CursorIcon::Default
            }
            Mode::Settings(_) => self.settings_hover(x, y),
            Mode::Help(_) => CursorIcon::Default,
            Mode::Graph(_) => map_icon,
            Mode::ConfirmDelete { dialog, .. }
            | Mode::ConfirmUnlink { dialog, .. }
            | Mode::ConfirmFileChanged { dialog } => {
                let button = dialog.button_at(x, y);
                dialog.hover = button;
                button.map_or(CursorIcon::Default, |_| CursorIcon::Pointer)
            }
            Mode::Normal => {
                let hover = self.screen.hit(&self.scene(), x, y);
                let icon = match hover {
                    Hit::Text { .. } | Hit::Label { .. } => CursorIcon::Text,
                    Hit::Nothing => CursorIcon::Default,
                    _ => CursorIcon::Pointer,
                };
                self.hover = hover;
                icon
            }
        };
        self.set_cursor_icon(icon);
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(columns, lines) => {
                let line = WHEEL_LINES * self.metrics.line_height();
                (-columns * line, -lines * line)
            }
            MouseScrollDelta::PixelDelta(pos) => (-pos.x as f32, -pos.y as f32),
        };
        if let Mode::Graph(view) = &self.mode {
            let mut view = view.clone();
            let (x, y) = self.pointer_xy();
            let scene = self.scene();
            // Over the note being typed into, taller than it shows, the
            // wheel scrolls its text.
            let scrolled = self.map_note.as_ref().is_some_and(|note| {
                view.note_at(&scene, x, y).as_ref() == Some(note)
                    && view.scroll_note(&scene, note, dy)
            });
            if scrolled {
                self.mode = Mode::Graph(view);
                self.request_redraw();
                return;
            }
            // Elsewhere it zooms about the pointer: up is in.
            let notch = WHEEL_LINES * self.metrics.line_height();
            let factor = ZOOM_STEP.powf(-(dx + dy) / notch);
            view.zoom_at(&self.scene(), factor, self.pointer_xy());
            if view.reflowed() {
                // Labels are hidden; the note stays selected, though its
                // text, no longer all shown, is not typed into.
                self.leave_label();
            }
            self.mode = Mode::Graph(view);
            self.request_redraw();
            return;
        }
        let size = self.window_size();
        let picker = match &mut self.mode {
            Mode::Normal => None,
            Mode::PickNote { picker, .. } => Some(&mut **picker),
            Mode::Settings(editor) => match &mut editor.picker {
                Some((_, picker)) => Some(picker),
                None if editor.confirm.is_some() || editor.style_dialog.is_some() => return,
                None => {
                    editor.scroll_by(dy);
                    self.drag_to_pointer();
                    self.update_hover();
                    return;
                }
            },
            Mode::Help(help) => {
                let rows = (dy / self.metrics.line_height()).round() as isize;
                let rows = if rows == 0 {
                    dy.signum() as isize
                } else {
                    rows
                };
                help.scroll(rows, size, &self.metrics);
                self.request_redraw();
                return;
            }
            Mode::Menu { .. }
            | Mode::ConfirmDelete { .. }
            | Mode::ConfirmUnlink { .. }
            | Mode::ConfirmFileChanged { .. }
            | Mode::Graph(_) => return,
        };
        if let Some(picker) = picker {
            let rows = (dy / self.metrics.line_height()).round() as i32;
            picker.scroll_by(if rows == 0 { dy.signum() as i32 } else { rows });
            self.update_hover();
            return;
        }
        let (x, y) = self.pointer_xy();
        self.with_screen(|screen, scene| screen.scroll_by(scene, x, y, dy));
        self.drag_to_pointer();
        self.update_hover();
    }

    fn left_click(&mut self, now: Instant) {
        let (x, y) = self.pointer_xy();
        let (width, height) = self.window_size();
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.click(now),
            Mode::Menu {
                mut menu,
                page,
                link,
            } => match menu.click(x, y, &self.metrics) {
                Click::Run(action) => self.run_menu_action(action, page, link, now),
                // A click on a heading keeps the menu open, as does one
                // expanding a submenu; any click outside closes it
                // without doing anything else.
                Click::Stay => self.mode = Mode::Menu { menu, page, link },
                Click::Close => {}
            },
            Mode::ConfirmDelete { dialog, page } => match dialog.button_at(x, y) {
                Some(ConfirmButton::Confirm) => self.delete_page(&page, now),
                Some(ConfirmButton::Cancel) | Some(ConfirmButton::Middle) => {}
                // The dialog is modal: other clicks do nothing.
                None => self.mode = Mode::ConfirmDelete { dialog, page },
            },
            Mode::ConfirmUnlink { dialog, link } => match dialog.button_at(x, y) {
                Some(ConfirmButton::Confirm) => self.unlink(link, now),
                Some(ConfirmButton::Cancel) | Some(ConfirmButton::Middle) => {}
                None => self.mode = Mode::ConfirmUnlink { dialog, link },
            },
            Mode::ConfirmFileChanged { dialog } => match dialog.button_at(x, y) {
                Some(ConfirmButton::Confirm) => self.reload_file(),
                Some(ConfirmButton::Middle) => {
                    // Keep the open version: the next save overwrites the
                    // file. The change was already recorded as seen.
                    self.unsaved_since = Some(now);
                    self.set_status("Kept the open version; the next save overwrites the file");
                }
                Some(ConfirmButton::Cancel) => {}
                // The dialog is modal: other clicks do nothing.
                None => self.mode = Mode::ConfirmFileChanged { dialog },
            },
            Mode::PickNote { picker, purpose } => {
                let m = &self.metrics;
                match picker.item_at(x, y, width, height, m) {
                    Some(index) => {
                        if let Some(id) = picker.value_at(index) {
                            self.note_chosen(purpose, Choice::Item(id), now);
                        }
                    }
                    None if picker.contains(x, y, width, height, m) => {
                        self.mode = Mode::PickNote { picker, purpose };
                    }
                    // A click outside cancels the picker.
                    None => {}
                }
            }
            Mode::Settings(editor) => self.settings_click(editor, x, y, now),
            // Any click closes the help.
            Mode::Help(_) => {}
            Mode::Graph(view) => {
                self.mode = Mode::Graph(view.clone());
                self.map_click(&view, x, y, now);
            }
        }
        self.blink.restart(now);
        self.update_hover();
    }

    /// Runs the command `event`'s key has (see `keymap::COMMAND_KEYS`),
    /// or opens the menu from the keyboard. Returns whether it did.
    fn command_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        let mods = self.mods();
        if crate::keymap::is_menu_key(&event.logical_key, mods) {
            self.open_keyboard_menu(false);
            return true;
        }
        let Some(action) = crate::keymap::command_key(&event.logical_key, mods) else {
            return false;
        };
        match action {
            MenuAction::Map if matches!(self.mode, Mode::Graph(_)) => {
                // The map's key leaves it again.
                self.map_note = None;
                self.map_keys.reset();
                self.group_label = None;
                self.grouping = None;
                self.leave_label();
                self.mode = Mode::Normal;
                self.after_input(now);
            }
            action => {
                // Run as from the menu, which keeps the map aside.
                if let Mode::Graph(view) = std::mem::replace(&mut self.mode, Mode::Normal) {
                    self.map = Some(view);
                }
                self.run_menu_action(action, None, None, now);
            }
        }
        true
    }

    /// Opens the menu, or the command palette, from the keyboard: for
    /// the editor's cursor or the map's selected note, its first command
    /// chosen.
    fn open_keyboard_menu(&mut self, palette: bool) {
        self.leave_label();
        match self.mode {
            Mode::Graph(_) => self.open_map_menu(true),
            Mode::Normal => self.open_menu(true),
            _ => return,
        }
        let at = self.pointer_xy();
        if let Mode::Menu { menu, .. } = &mut self.mode {
            if palette {
                *menu = Menu::palette(menu.clone(), &self.metrics).with_pointer(at);
            } else {
                menu.select_first();
            }
        }
    }

    /// A key while the menu is open: typing finds commands, the arrows
    /// (or Ctrl+J and Ctrl+K, Tab and Shift+Tab) choose one, Enter runs
    /// it, Esc forgets what was typed and then closes the menu.
    fn menu_key(
        &mut self,
        mut menu: Menu,
        page: Option<NodeId>,
        link: Option<LinkId>,
        event: &KeyEvent,
        now: Instant,
    ) {
        let mods = self.mods();
        let m = &self.metrics;
        let ctrl_letter = |letter: &str| {
            mods.ctrl
                && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case(letter))
        };
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                if !menu.close_sub() && !menu.clear_filter(m) {
                    return;
                }
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(action) = menu.enter() {
                    self.run_menu_action(action, page, link, now);
                    return;
                }
            }
            Key::Named(NamedKey::ArrowDown) => menu.move_rows(1),
            Key::Named(NamedKey::ArrowUp) => menu.move_rows(-1),
            Key::Named(NamedKey::ArrowRight) => menu.right(),
            Key::Named(NamedKey::ArrowLeft) => menu.left(),
            Key::Named(NamedKey::Tab) => {
                menu.move_items(if mods.shift { -1 } else { 1 }, true);
            }
            Key::Named(NamedKey::Backspace) => {
                menu.backspace(m);
            }
            _ if ctrl_letter("j") => menu.move_rows(1),
            _ if ctrl_letter("k") => menu.move_rows(-1),
            _ if mods.ctrl || mods.other => {}
            _ => {
                if let Some(text) = event.text.as_deref() {
                    menu.type_text(text, m);
                }
            }
        }
        self.mode = Mode::Menu { menu, page, link };
    }

    fn handle_key(&mut self, event: &KeyEvent, now: Instant) {
        let escape = event.logical_key == Key::Named(NamedKey::Escape);
        let enter = event.logical_key == Key::Named(NamedKey::Enter);
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal if self.command_key(event, now) => {}
            Mode::Normal if escape && self.label.is_some() => self.escape(now),
            Mode::Normal if self.label.is_some() => self.label_key(event, now),
            Mode::Normal if self.panel_key(event, now) => {}
            Mode::Normal if self.log_enter(event, now) => {}
            Mode::Normal if self.vim_edit_key(event, now) => {}
            Mode::Normal if escape => self.escape(now),
            Mode::Normal => match self.shortcut(event) {
                Some(Shortcut::Copy) => self.copy_selection(false, now),
                Some(Shortcut::Cut) => self.copy_selection(true, now),
                Some(Shortcut::Paste) => self.paste(now),
                Some(Shortcut::SelectAll) => self.edit(EditCommand::SelectAll, now),
                Some(Shortcut::Save) => self.save(),
                None => {
                    if let Some(command) = self.command(event) {
                        self.edit(command, now);
                    }
                }
            },
            Mode::ConfirmDelete { dialog, page } => {
                if enter {
                    self.delete_page(&page, now);
                } else if !escape {
                    self.mode = Mode::ConfirmDelete { dialog, page };
                }
            }
            Mode::ConfirmUnlink { dialog, link } => {
                if enter {
                    self.unlink(link, now);
                } else if !escape {
                    self.mode = Mode::ConfirmUnlink { dialog, link };
                }
            }
            Mode::ConfirmFileChanged { dialog } => {
                if enter {
                    self.reload_file();
                } else if !escape {
                    self.mode = Mode::ConfirmFileChanged { dialog };
                }
            }
            Mode::Menu { menu, page, link } => self.menu_key(menu, page, link, event, now),
            Mode::PickNote {
                mut picker,
                purpose,
            } => match self.picker_key(&mut picker, event) {
                PickerKey::Stay => self.mode = Mode::PickNote { picker, purpose },
                PickerKey::Close => {}
                PickerKey::Chosen(choice) => self.note_chosen(purpose, choice, now),
            },
            Mode::Settings(editor) => self.settings_key(editor, event),
            Mode::Help(mut help) => {
                // j, k and the arrows scroll it; any other key closes it.
                let size = self.window_size();
                let rows = match &event.logical_key {
                    Key::Named(NamedKey::ArrowDown) => 1,
                    Key::Named(NamedKey::ArrowUp) => -1,
                    Key::Character(c) if c == "j" => 1,
                    Key::Character(c) if c == "k" => -1,
                    _ => 0,
                };
                if rows != 0 {
                    help.scroll(rows, size, &self.metrics);
                    self.mode = Mode::Help(help);
                }
            }
            Mode::Graph(view) => {
                // Esc stops drawing a group or typing first, then leaves
                // the canvas.
                self.mode = Mode::Graph(view.clone());
                if self.command_key(event, now) {
                } else if self.group_label.is_some() {
                    self.group_label_key(event, now);
                } else if self.grouping.is_some() {
                    if escape {
                        self.grouping = None;
                    }
                } else if self.label.is_some() {
                    if escape {
                        self.leave_label();
                    } else {
                        self.label_key(event, now);
                    }
                } else if let Some(id) = self.map_note.clone().filter(|_| self.typing_on_map(&view))
                {
                    self.map_text_key(&id, view.columns(&self.scene()), event, now);
                    self.follow_map_cursor();
                } else {
                    self.map_nav_key(event, now);
                }
            }
        }
        self.blink.restart(now);
        self.update_hover();
    }
}

/// The parts of the app a [`Scene`] is built from.
struct SceneParts<'a> {
    file: &'a CanvasFile,
    settings: &'a Settings,
    workspace: &'a Workspace,
    metrics: &'a Metrics,
    size: (f32, f32),
    mode: &'a Mode,
    expanded: Option<&'a Expanded>,
    focus: Focus,
    label: &'a Option<(LinkId, TextBuffer)>,
    vim: Option<char>,
    /// Whether the cursor blinks: the window has the keyboard.
    blinking: bool,
    /// The group the canvas view's menu was opened in.
    menu_group: Option<&'a NodeId>,
    pins: &'a [Pin],
    /// The sections expanded so far, most recent first.
    section_stack: &'a [(NodeId, usize)],
    /// The open file's own name, for its box in the canvas overview.
    current_file: &'a str,
    /// The canvas files linked to the open one.
    canvases: &'a [crate::graph::LoadedCanvas],
    /// Where each canvas sits in the grid of canvases.
    canvas_slots: &'a [multicanvas::CanvasSlot],
}

/// Loads the canvas files `file` links, their paths relative to `path`'s
/// directory, each with its background (`defaults` where it has none of
/// its own). A file that fails to load stands in empty.
fn load_linked_canvases(
    path: &Path,
    file: &notegraph_core::jsoncanvas::Canvas,
    defaults: &Values,
) -> Vec<crate::graph::LoadedCanvas> {
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    file.canvases
        .iter()
        .map(|link| {
            let at = dir.join(&link.file);
            let canvas = storage::load(&at)
                .unwrap_or_else(|_| notegraph_core::jsoncanvas::Canvas::default());
            crate::graph::LoadedCanvas {
                id: link.id.clone(),
                file: link.file.clone(),
                path: full_path(&at),
                wallpaper: Settings::from_values(&canvas.settings, defaults).wallpaper,
                canvas,
            }
        })
        .collect()
}

/// `path` in full, symbolic links resolved where it exists, as
/// inter-canvas links name canvas files.
fn full_path(path: &Path) -> String {
    let full = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path));
    full.unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .into_owned()
}

/// The rectangle with corners `a` and `b`.
fn rect_between(a: (f32, f32), b: (f32, f32)) -> Rect {
    Rect {
        x: a.0.min(b.0),
        y: a.1.min(b.1),
        w: (a.0 - b.0).abs(),
        h: (a.1 - b.1).abs(),
    }
}

/// What the panels show, from the app's state.
fn build_scene(parts: SceneParts<'_>) -> Scene<'_> {
    let primary = parts.workspace.primary();
    let highlight = match parts.mode {
        // The paragraph being linked stays marked while its note is chosen.
        Mode::PickNote {
            purpose: Purpose::Link((page, line)),
            ..
        } if Some(page) == primary => Some(*line),
        _ => None,
    };
    let (width, height) = parts.size;
    Scene {
        document: &parts.file.document,
        theme: &parts.settings.theme,
        workspace: parts.workspace,
        metrics: parts.metrics,
        width,
        height,
        expanded: parts.expanded,
        focus: parts.focus,
        highlight,
        label_edit: parts.label.as_ref().map(|(link, buffer)| LabelEdit {
            link: *link,
            buffer,
        }),
        // Only while typing: the cursor blinks in the focused window.
        dim_others: parts.settings.dim_others && parts.blinking,
        note_size: previewed_note_size(parts.mode, parts.settings)
            .unwrap_or((parts.settings.note_width, parts.settings.note_height)),
        panel_help: parts.settings.panel_help,
        max_visible_sections: parts.settings.max_visible_sections,
        section_stack: parts.section_stack,
        vim: parts.vim,
        wallpaper: previewed_wallpaper(parts.mode).unwrap_or(parts.settings.wallpaper),
        recolor: menu_recolor(parts.mode, parts.menu_group),
        group_background: previewed_group_wallpaper(parts.mode),
        pins: parts.pins,
        current_file: parts.current_file,
        canvases: parts.canvases,
        canvas_slots: parts.canvas_slots,
    }
}

/// The background hovered or selected in its picker, previewed on the
/// map behind it.
fn previewed_wallpaper(mode: &Mode) -> Option<Wallpaper> {
    match mode {
        Mode::PickNote {
            picker,
            purpose: Purpose::Wallpaper,
        } => picker
            .previewed()
            .and_then(|name| Wallpaper::parse(&name))
            .or_else(|| Wallpaper::parse(picker.text())),
        _ => None,
    }
}

/// The group background hovered or selected in its picker, previewed in
/// the group behind it: the group and its background (`None`, the map's).
fn previewed_group_wallpaper(mode: &Mode) -> Option<(&NodeId, Option<Wallpaper>)> {
    let Mode::PickNote {
        picker,
        purpose: Purpose::GroupWallpaper(group),
    } = mode
    else {
        return None;
    };
    let wallpaper = match picker.previewed() {
        Some(name) if name.is_empty() => None,
        Some(name) => Some(Wallpaper::parse(&name)?),
        None => Some(Wallpaper::parse(picker.text())?),
    };
    Some((group, wallpaper))
}

/// The note size hovered in the map's menu, previewed on the map
/// behind it: (width, height) with the other kept.
fn previewed_note_size(mode: &Mode, settings: &Settings) -> Option<(f32, f32)> {
    let Mode::Menu { menu, .. } = mode else {
        return None;
    };
    let (width, height) = (settings.note_width, settings.note_height);
    match menu.hovered()? {
        MenuAction::NoteWidth(percent) => Some((f32::from(percent), height)),
        MenuAction::NoteHeight(percent) => Some((width, f32::from(percent))),
        _ => None,
    }
}

/// The color hovered in the right-click menu, previewed on the note or
/// link it was opened on.
fn menu_recolor<'a>(mode: &'a Mode, group: Option<&'a NodeId>) -> Option<Recolor<'a>> {
    let Mode::Menu { menu, page, link } = mode else {
        return None;
    };
    let name = |preset: Option<u8>| {
        preset.and_then(|n| PRESETS.get(usize::from(n).checked_sub(1)?).copied())
    };
    match menu.hovered()? {
        MenuAction::NoteColor(preset) => Some(Recolor {
            page: Some(page.as_ref()?),
            link: None,
            group: None,
            color: name(preset),
        }),
        MenuAction::LinkColor(preset) => Some(Recolor {
            page: None,
            link: Some((*link)?),
            group: None,
            color: name(preset),
        }),
        MenuAction::GroupColor(preset) => Some(Recolor {
            page: None,
            link: None,
            group: Some(group?),
            color: name(preset),
        }),
        _ => None,
    }
}

/// The link font the settings ask for: `info_font`, or the text
/// `family` when empty, in `info_style`, at `px`.
fn load_info_font(settings: &Settings, family: &str, px: f32) -> Result<LinkFont, FontError> {
    let link_family = if settings.info_font.is_empty() {
        family
    } else {
        &settings.info_font
    };
    LinkFont::load(link_family, px, settings.info_style)
}

fn window_title(path: &Path) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name} — notegraph")
}

/// Opens the window, drawn with the GPU if `gpu` and that works. Says
/// why if it does not.
fn create_gui(
    event_loop: &ActiveEventLoop,
    title: &str,
    gpu: bool,
) -> Result<(Gui, Option<String>), Box<dyn Error>> {
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_name("notegraph", "")
        .with_inner_size(INITIAL_SIZE);
    let window = Rc::new(event_loop.create_window(attributes)?);
    let mut problem = None;
    let gpu_surface = if gpu {
        GpuSurface::new(&window)
            .map_err(|err| problem = Some(format!("GPU rendering failed ({err}); using the CPU")))
            .ok()
    } else {
        None
    };
    let presenter = match gpu_surface {
        Some(surface) => Presenter::Gpu(Box::new(surface), Recording::default()),
        None => Presenter::Software(ShmSurface::new(&window)?),
    };
    let clipboard = match window.display_handle()?.as_raw() {
        // SAFETY: the display outlives the clipboard: `Gui` is dropped in
        // `exiting`, before the event loop closes the connection.
        RawDisplayHandle::Wayland(handle) => {
            Some(unsafe { Clipboard::new(handle.display.as_ptr()) })
        }
        _ => None,
    };
    let gui = Gui {
        presenter,
        window,
        clipboard,
    };
    Ok((gui, problem))
}

impl App {
    /// The notes file to start again on, if the app exited to restart.
    pub fn restart_path(&self) -> Option<&Path> {
        self.restart.then_some(self.path.as_path())
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gui.is_some() {
            return;
        }
        match create_gui(event_loop, &window_title(&self.path), self.gpu_at_start) {
            Ok((gui, problem)) => {
                if let Some(problem) = problem {
                    eprintln!("notegraph: {problem}");
                    self.status = Some((problem, Instant::now()));
                }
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
                    Ok(Some(path)) => {
                        eprintln!("notegraph: open-file dialog chose {}", path.display());
                        self.open_file(path);
                    }
                    Ok(None) => eprintln!("notegraph: open-file dialog cancelled"),
                    Err(message) => self.dialog_failed(&message),
                }
            }
            UserEvent::AddCanvasPath(result) => {
                self.dialog_open = false;
                match result {
                    Ok(Some(path)) => {
                        eprintln!("notegraph: add-canvas dialog chose {}", path.display());
                        self.add_canvas_link(path, Instant::now());
                    }
                    Ok(None) => eprintln!("notegraph: add-canvas dialog cancelled"),
                    Err(message) => self.dialog_failed(&message),
                }
            }
            UserEvent::LinkCanvasPath(result) => {
                self.dialog_open = false;
                match result {
                    Ok(Some(path)) => {
                        eprintln!("notegraph: link-canvas dialog chose {}", path.display());
                        self.link_canvas(path, Instant::now());
                    }
                    Ok(None) => eprintln!("notegraph: link-canvas dialog cancelled"),
                    Err(message) => self.dialog_failed(&message),
                }
            }
            UserEvent::LogFileChosen(id, result) => {
                self.dialog_open = false;
                match result {
                    Ok(Some(path)) => {
                        eprintln!("notegraph: input-file dialog chose {}", path.display());
                        self.log_file_chosen(&id, path, Instant::now());
                    }
                    Ok(None) => eprintln!("notegraph: input-file dialog cancelled"),
                    Err(message) => self.dialog_failed(&message),
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let now = Instant::now();
        if !matches!(
            event,
            WindowEvent::CursorMoved { .. } | WindowEvent::RedrawRequested
        ) {
            // Clicks and keys act on what the pointer is over now.
            self.catch_up_hover();
        }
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
                if focused {
                    self.poll_file_change();
                }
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
                self.hover_stale = true;
                self.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = PhysicalPosition::new(-1.0, -1.0);
                self.update_hover();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left | MouseButton::Middle,
                ..
            } => {
                if let Some(Target::MoveNote(..)) = self.drag {
                    self.drop_note(now);
                }
                if let Some(Target::MoveGroup(..)) = self.drag {
                    self.drop_group(now);
                }
                if let Some(Target::MoveCanvas) = self.drag {
                    self.drop_canvas(now);
                }
                if let Some(Some(start)) = self.grouping {
                    self.finish_group(start, now);
                }
                self.catch_up_pan();
                self.drag = None;
                self.update_hover();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => match button {
                MouseButton::Left => self.left_click(now),
                MouseButton::Middle if matches!(self.mode, Mode::Graph(_)) => {
                    let (x, y) = self.pointer_xy();
                    self.drag = Some(Target::Pan(x, y));
                }
                MouseButton::Middle if matches!(self.mode, Mode::Normal) => {
                    self.middle_press(now);
                }
                MouseButton::Right if matches!(self.mode, Mode::Menu { .. }) => {
                    // A right-click with a menu open only closes it.
                    self.mode = Mode::Normal;
                    self.menu_group = None;
                    self.update_hover();
                }
                MouseButton::Right if matches!(self.mode, Mode::Graph(_)) => {
                    self.open_map_menu(false);
                }
                MouseButton::Right if matches!(self.mode, Mode::Normal) => {
                    self.open_menu(false);
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.restart {
            // `exiting` saves; `main` then starts the app again.
            return event_loop.exit();
        }
        let now = Instant::now();
        if self.blink.tick(now) {
            self.request_redraw();
        }
        self.tick_log_files(now);
        let file_changed = self.poll_file_change();
        let autosave_at = self.unsaved_since.map(|since| since + AUTOSAVE_DELAY);
        if autosave_at.is_some_and(|at| at <= now) && !file_changed {
            self.save();
        }
        let status_until = self.status.as_ref().map(|(_, at)| *at + STATUS_DURATION);
        if status_until.is_some_and(|until| until <= now) {
            self.status = None;
            self.request_redraw();
        }
        // A spare frame buffer goes once frames stop needing it.
        let presenter = self.gui.as_mut().and_then(|gui| match &mut gui.presenter {
            Presenter::Software(surface) => Some(surface),
            Presenter::Gpu(..) => None,
        });
        let trim_at = presenter.and_then(|surface| {
            surface.trim(now);
            surface.next_trim()
        });
        let wakeups = [
            trim_at,
            self.blink.next_wakeup(),
            self.unsaved_since.map(|since| since + AUTOSAVE_DELAY),
            self.status.as_ref().map(|(_, at)| *at + STATUS_DURATION),
            self.next_log_poll(now),
            Some(now + WATCH_INTERVAL),
        ];
        let wakeup = wakeups.into_iter().flatten().min();
        event_loop.set_control_flow(wakeup.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.keep_session();
        self.save();
        self.close_log_files();
        self.gui = None;
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_click_on_a_tasks_box_or_just_after_it_is_on_the_checkbox() {
        let at = |line, col| Cursor { line, col };
        for col in 2..=5 {
            assert!(on_checkbox("- [ ] milk", at(1, col)), "{col}");
        }
        assert!(!on_checkbox("- [ ] milk", at(1, 1)));
        assert!(!on_checkbox("- [ ] milk", at(1, 6)));
        assert!(!on_checkbox("- milk", at(1, 3)));
        assert!(!on_checkbox("- [ ] title", at(0, 3)), "the title has none");
    }
    use super::*;
    use crate::overlay::ColorChoices;
    use crate::view::FONT_SIZE;

    #[test]
    fn a_groups_background_picker_previews_its_choice_in_the_group() {
        use settings_mode::group_background_picker;
        let group = NodeId::from("g");
        let mode = |current: &str| Mode::PickNote {
            picker: Box::new(group_background_picker(current)),
            purpose: Purpose::GroupWallpaper(group.clone()),
        };
        assert_eq!(
            previewed_group_wallpaper(&mode("marble")),
            Some((&group, Some(Wallpaper::Marble)))
        );
        // The first entry is the map's own background.
        let same = mode("");
        let Mode::PickNote { picker, .. } = &same else {
            unreachable!()
        };
        assert_eq!(picker.text(), settings_mode::GROUP_SAME_AS_MAP);
        assert_eq!(picker.pick(), Some(Choice::Item(String::new())));
        assert_eq!(previewed_group_wallpaper(&same), Some((&group, None)));
    }

    #[test]
    fn a_hovered_note_size_in_the_map_menu_is_previewed() {
        let mut fonts = Fonts::load("", FONT_SIZE).unwrap();
        let m = Metrics::new(&mut fonts, 1.0);
        let settings = Settings::default();
        let sizes = Some((settings.note_width, Some(settings.note_height)));
        let mut menu = Menu::map(
            &ColorChoices::default(),
            None,
            sizes,
            false,
            0.0,
            0.0,
            800.0,
            600.0,
            &m,
        );
        let find = |menu: &Menu, action: MenuAction| {
            (0..64)
                .find(|&i| menu.action(i) == Some(action.clone()))
                .unwrap()
        };
        let mode = |menu: &Menu| Mode::Menu {
            menu: menu.clone(),
            page: None,
            link: None,
        };
        assert_eq!(previewed_note_size(&mode(&menu), &settings), None);
        menu.set_hover(Some(find(&menu, MenuAction::NoteWidth(50))));
        assert_eq!(
            previewed_note_size(&mode(&menu), &settings),
            Some((50.0, settings.note_height))
        );
        menu.set_hover(Some(find(&menu, MenuAction::NoteHeight(60))));
        assert_eq!(
            previewed_note_size(&mode(&menu), &settings),
            Some((settings.note_width, 60.0))
        );
    }
}
