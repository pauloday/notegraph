//! notegraph desktop frontend: winit for windowing and input, softbuffer to
//! present a CPU-drawn framebuffer. No GPU, no widget toolkit.
//!
//! For now this is a minimal notepad: one window holding one editor with a
//! blinking cursor.

mod canvas;
mod editor;
mod keymap;
mod text;

use std::error::Error;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;

use smithay_clipboard::Clipboard;
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::ModifiersState;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{Window, WindowId};

use canvas::Canvas;
use editor::{Editor, FONT_SIZE};
use text::FontFace;

const INITIAL_SIZE: LogicalSize<f64> = LogicalSize::new(800.0, 600.0);

/// Window resources, which exist only while the application is resumed.
struct Gui {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    clipboard: Option<Clipboard>,
}

struct App {
    gui: Option<Gui>,
    editor: Editor,
    font: FontFace,
    modifiers: ModifiersState,
    pointer: PhysicalPosition<f64>,
}

impl App {
    fn new(font: FontFace) -> Self {
        Self {
            gui: None,
            editor: Editor::new(Instant::now()),
            font,
            modifiers: ModifiersState::empty(),
            pointer: PhysicalPosition::new(0.0, 0.0),
        }
    }

    fn set_scale(&mut self, scale: f64) {
        self.editor.set_scale(scale as f32);
        self.font.set_size(FONT_SIZE * scale as f32);
    }

    fn redraw(&mut self) {
        let Some(gui) = &mut self.gui else { return };
        let size = gui.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        if let Err(err) = present_frame(gui, &mut self.editor, &mut self.font, width, height) {
            eprintln!("notegraph: failed to draw: {err}");
        }
    }

    fn request_redraw(&self) {
        if let Some(gui) = &self.gui {
            gui.window.request_redraw();
        }
    }

    fn paste(&mut self) {
        let Some(clipboard) = self.gui.as_ref().and_then(|gui| gui.clipboard.as_ref()) else {
            return;
        };
        match clipboard.load() {
            Ok(text) => self.editor.insert(&text, Instant::now()),
            Err(err) => eprintln!("notegraph: paste failed: {err}"),
        }
    }
}

fn present_frame(
    gui: &mut Gui,
    editor: &mut Editor,
    font: &mut FontFace,
    width: NonZeroU32,
    height: NonZeroU32,
) -> Result<(), softbuffer::SoftBufferError> {
    gui.surface.resize(width, height)?;
    let mut buffer = gui.surface.buffer_mut()?;
    let (w, h) = (width.get() as usize, height.get() as usize);
    editor.draw(&mut Canvas::new(&mut buffer, w, h), h, font);
    buffer.present()
}

fn create_gui(event_loop: &ActiveEventLoop) -> Result<Gui, Box<dyn Error>> {
    let attributes = Window::default_attributes()
        .with_title("notegraph")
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
        match create_gui(event_loop) {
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
                self.editor.set_focused(focused, now);
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let mods = self.modifiers;
                if keymap::is_paste(&event.logical_key, mods.control_key()) {
                    self.paste();
                } else {
                    let modified = mods.control_key() || mods.alt_key() || mods.super_key();
                    let text = event.text.as_deref();
                    let Some(command) = keymap::command_for(&event.logical_key, text, modified)
                    else {
                        return;
                    };
                    self.editor.apply(command, now);
                }
                self.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer = position,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = (self.pointer.x as f32, self.pointer.y as f32);
                self.editor.click(x, y, &mut self.font, now);
                self.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.editor.tick(Instant::now()) {
            self.request_redraw();
        }
        event_loop.set_control_flow(match self.editor.next_wakeup() {
            Some(when) => ControlFlow::WaitUntil(when),
            None => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.gui = None;
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let font = FontFace::monospace(FONT_SIZE)?;
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut App::new(font))?;
    Ok(())
}
