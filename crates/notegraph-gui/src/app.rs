//! The winit application: window, input routing, autosave.

use std::error::Error;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use notegraph_core::{Canvas as CanvasFile, EditCommand, Workspace};
use smithay_clipboard::Clipboard;
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::ModifiersState;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{CursorIcon, Window, WindowId};

use crate::blink::Blink;
use crate::canvas::Canvas;
use crate::keymap::{command_for, shortcut_for, Shortcut};
use crate::storage;
use crate::view::{Fonts, Hit, Metrics, Scene, Screen, FONT_SIZE};

const INITIAL_SIZE: LogicalSize<f64> = LogicalSize::new(1000.0, 700.0);
/// How long after the last change the file is saved.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(1);
/// Lines scrolled per mouse-wheel notch.
const WHEEL_LINES: f32 = 3.0;

/// Window resources, which exist only while the application is resumed.
struct Gui {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    clipboard: Option<Clipboard>,
}

pub struct App {
    gui: Option<Gui>,
    path: PathBuf,
    file: CanvasFile,
    workspace: Workspace,
    fonts: Fonts,
    metrics: Metrics,
    screen: Screen,
    blink: Blink,
    modifiers: ModifiersState,
    pointer: PhysicalPosition<f64>,
    hover: Hit,
    /// When the document first changed since the last save.
    unsaved_since: Option<Instant>,
}

impl App {
    pub fn new(path: PathBuf, file: CanvasFile, mut fonts: Fonts) -> Self {
        let workspace = Workspace::new(&file.document, &file.open);
        let metrics = Metrics::new(&mut fonts, 1.0);
        Self {
            gui: None,
            path,
            file,
            workspace,
            fonts,
            metrics,
            screen: Screen::default(),
            blink: Blink::new(Instant::now()),
            modifiers: ModifiersState::empty(),
            pointer: PhysicalPosition::new(0.0, 0.0),
            hover: Hit::Nothing,
            unsaved_since: None,
        }
    }

    fn set_scale(&mut self, scale: f64) {
        self.fonts.set_size(FONT_SIZE * scale as f32);
        self.metrics = Metrics::new(&mut self.fonts, scale as f32);
    }

    fn window_size(&self) -> (f32, f32) {
        let size = self
            .gui
            .as_ref()
            .map(|gui| gui.window.inner_size())
            .unwrap_or_default();
        (size.width as f32, size.height as f32)
    }

    fn scene(&self) -> Scene<'_> {
        let (width, height) = self.window_size();
        Scene {
            document: &self.file.document,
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

    fn redraw(&mut self) {
        let Some(gui) = &mut self.gui else { return };
        let size = gui.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        let scene = Scene {
            document: &self.file.document,
            workspace: &self.workspace,
            metrics: &self.metrics,
            width: size.width as f32,
            height: size.height as f32,
        };
        let result = (|| {
            gui.surface.resize(width, height)?;
            let mut buffer = gui.surface.buffer_mut()?;
            let mut canvas = Canvas::new(&mut buffer, size.width as usize, size.height as usize);
            self.screen.draw(
                &mut canvas,
                &scene,
                &mut self.fonts,
                self.blink.visible(),
                &self.hover,
            );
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
            Err(err) => eprintln!("notegraph: could not save {}: {err}", self.path.display()),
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
        let Some(clipboard) = self.gui.as_ref().and_then(|gui| gui.clipboard.as_ref()) else {
            return;
        };
        let text = match clipboard.load() {
            Ok(text) => text,
            Err(err) => {
                eprintln!("notegraph: paste failed: {err}");
                return;
            }
        };
        let Some(id) = self.workspace.focused_page().cloned() else {
            return;
        };
        if let Some(page) = self.file.document.page_mut(&id) {
            page.insert(&text);
            self.changed(now);
        }
    }

    fn click(&mut self, now: Instant) {
        let (x, y) = (self.pointer.x as f32, self.pointer.y as f32);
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
                    self.workspace.sync(&self.file.document);
                    self.workspace.open(&target, Some(&from));
                    self.changed(now);
                }
            }
            Hit::IndexEntry(entry) => {
                if let Some(id) = self.workspace.index().get(entry).cloned() {
                    self.workspace.open(&id, None);
                    self.changed(now);
                }
            }
            Hit::Nothing => {}
        }
    }

    /// Recomputes what the pointer is over and sets the pointer shape.
    fn update_hover(&mut self) {
        let (x, y) = (self.pointer.x as f32, self.pointer.y as f32);
        let hover = self
            .screen
            .hit(&self.scene(), x, y, self.modifiers.control_key());
        if hover == self.hover {
            return;
        }
        if let Some(gui) = &self.gui {
            gui.window.set_cursor(match hover {
                Hit::Paragraph { .. } | Hit::IndexEntry(_) => CursorIcon::Pointer,
                Hit::Text { .. } => CursorIcon::Text,
                Hit::Nothing => CursorIcon::Default,
            });
        }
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
        let (width, height) = self.window_size();
        let scene = Scene {
            document: &self.file.document,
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

    fn handle_key(&mut self, event: &winit::event::KeyEvent, now: Instant) {
        let mods = self.modifiers;
        match shortcut_for(&event.logical_key, mods.control_key()) {
            Some(Shortcut::Paste) => self.paste(now),
            Some(Shortcut::Save) => self.save(),
            None => {
                let modified = mods.control_key() || mods.alt_key() || mods.super_key();
                let text = event.text.as_deref();
                if let Some(command) = command_for(&event.logical_key, text, modified) {
                    self.edit(command, now);
                }
            }
        }
    }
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

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gui.is_some() {
            return;
        }
        let name = self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        match create_gui(event_loop, &format!("{name} — notegraph")) {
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let now = Instant::now();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(_) => self.request_redraw(),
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
                button: MouseButton::Left,
                ..
            } => self.click(now),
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
        let autosave_at = self.unsaved_since.map(|since| since + AUTOSAVE_DELAY);
        let wakeup = [self.blink.next_wakeup(), autosave_at]
            .into_iter()
            .flatten()
            .min();
        event_loop.set_control_flow(wakeup.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if self.unsaved_since.is_some() {
            self.save();
        }
        self.gui = None;
    }
}
