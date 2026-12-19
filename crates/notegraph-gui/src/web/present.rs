//! Presenting CPU-drawn frames in the browser: the frame is drawn into a
//! buffer of `0RGB` pixels, as on the desktop, and copied onto winit's
//! canvas with `putImageData`. Same interface as the desktop's
//! `present.rs`, which this replaces in the browser build.

use std::error::Error;

use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};
use web_time::Instant;
use winit::platform::web::WindowExtWebSys;
use winit::window::Window;

/// The window's canvas and the frame's pixels.
pub struct ShmSurface {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    pixels: Vec<u32>,
    rgba: Vec<u8>,
    size: (u32, u32),
}

/// A frame being drawn: its `0RGB` pixels, row by row.
pub struct ShmFrame<'a> {
    surface: &'a mut ShmSurface,
}

impl ShmSurface {
    /// Presents to `window`'s canvas, which it puts in the page.
    pub fn new(window: &Window) -> Result<Self, Box<dyn Error>> {
        let canvas: HtmlCanvasElement = window.canvas().ok_or("the window has no canvas")?;
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("no document")?;
        if canvas.parent_node().is_none() {
            let parent = document
                .get_element_by_id("notegraph")
                .map(|e| e.unchecked_into::<web_sys::Node>())
                .or_else(|| document.body().map(Into::into))
                .ok_or("no page body")?;
            parent
                .append_child(&canvas)
                .map_err(|_| "cannot add the canvas")?;
        }
        let _ = canvas.focus();
        let context = canvas
            .get_context("2d")
            .ok()
            .flatten()
            .ok_or("no 2D context")?
            .unchecked_into::<CanvasRenderingContext2d>();
        Ok(Self {
            canvas,
            context,
            pixels: Vec::new(),
            rgba: Vec::new(),
            size: (0, 0),
        })
    }

    /// A buffer of `width`×`height` pixels to draw the next frame into.
    pub fn frame(&mut self, width: u32, height: u32) -> Result<ShmFrame<'_>, Box<dyn Error>> {
        let size = (width.max(1), height.max(1));
        if size != self.size {
            self.size = size;
            let n = size.0 as usize * size.1 as usize;
            self.pixels = vec![0; n];
            self.rgba = vec![0; n * 4];
        }
        Ok(ShmFrame { surface: self })
    }

    /// Nothing to free: one buffer is kept.
    pub fn trim(&mut self, _now: Instant) {}

    pub fn next_trim(&self) -> Option<Instant> {
        None
    }
}

impl ShmFrame<'_> {
    /// Shows the frame on the canvas.
    pub fn present(self) -> Result<(), Box<dyn Error>> {
        let surface = self.surface;
        let (width, height) = surface.size;
        for (pixel, out) in surface.pixels.iter().zip(surface.rgba.chunks_exact_mut(4)) {
            out[0] = (pixel >> 16) as u8;
            out[1] = (pixel >> 8) as u8;
            out[2] = *pixel as u8;
            out[3] = 255;
        }
        if surface.canvas.width() != width || surface.canvas.height() != height {
            surface.canvas.set_width(width);
            surface.canvas.set_height(height);
        }
        let image =
            ImageData::new_with_u8_clamped_array_and_sh(Clamped(&surface.rgba), width, height)
                .map_err(|_| "cannot make the frame's image")?;
        surface
            .context
            .put_image_data(&image, 0.0, 0.0)
            .map_err(|_| "cannot draw the frame")?;
        Ok(())
    }
}

impl std::ops::Deref for ShmFrame<'_> {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        &self.surface.pixels
    }
}

impl std::ops::DerefMut for ShmFrame<'_> {
    fn deref_mut(&mut self) -> &mut [u32] {
        &mut self.surface.pixels
    }
}
