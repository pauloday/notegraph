//! GPU rendering is not offered in the browser build: the setting falls
//! back to drawing on the CPU, as when the desktop's GL fails.

use std::error::Error;

use winit::window::Window;

use crate::canvas::Recording;

/// Never made in the browser.
pub struct GpuSurface;

impl GpuSurface {
    pub fn new(_window: &Window) -> Result<Self, Box<dyn Error>> {
        Err("not available in the browser".into())
    }

    pub fn present(&mut self, _recording: &Recording) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}
