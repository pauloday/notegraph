//! notegraph GUI: minimal software-rendered frontend (winit + softbuffer +
//! tiny-skia + cosmic-text). Core logic lives in notegraph-core.

mod app;
mod editor;
mod render;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use app::App;

struct Runner {
    app: App,
}

impl ApplicationHandler for Runner {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. } | StartCause::WaitCancelled { .. }) {
            if self.app.tick_blink(Instant::now()) {
                self.app.dirty = true;
            }
        }
        if self.app.dirty {
            if let Some(window) = &self.app.window {
                window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.app.next_blink));
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("notegraph")
                    .with_inner_size(winit::dpi::LogicalSize::new(900.0, 600.0)),
            )
            .expect("create window");
        let window = Rc::new(window);
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.app.window = Some(window.clone());
        self.app.context = Some(context);
        self.app.surface = Some(surface);
        self.app.dirty = true;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(surface) = &mut self.app.surface {
                    surface
                        .resize(NonZeroU32::new(size.width.max(1)).unwrap(), NonZeroU32::new(size.height.max(1)).unwrap())
                        .expect("resize surface");
                }
                self.app.dirty = true;
            }
            WindowEvent::RedrawRequested => {
                self.render_frame();
                self.app.dirty = false;
            }
            other => {
                self.app.handle_window_event(&other);
            }
        }
        if self.app.quit {
            event_loop.exit();
        }
    }
}

impl Runner {
    fn render_frame(&mut self) {
        let Some(window) = self.app.window.clone() else { return };
        let Some(mut surface) = self.app.surface.take() else { return };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        surface.resize(NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap()).ok();

        let result = self.app.renderer.render(
            &self.app.editor,
            self.app.menu.as_ref(),
            self.app.show_cursor,
            w,
            h,
        );
        if let Ok(mut buffer) = surface.buffer_mut() {
            let src = result.pixmap.data();
            for (dst, px) in buffer.iter_mut().zip(src.chunks_exact(4)) {
                *dst = u32::from_le_bytes([px[2], px[1], px[0], px[3]]);
            }
            let _ = buffer.present();
        }
        self.app.surface = Some(surface);
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    let mut runner = Runner { app: App::new() };
    event_loop.run_app(&mut runner).expect("run app");
}
