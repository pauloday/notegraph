//! The browser build: the app compiled to WebAssembly, run by winit's web
//! backend in a page whose JavaScript shim (`web/shim/` in the
//! repository) stands in for the desktop. The shim gives the app its
//! files (a GitHub repository, or the browser's own storage), the
//! clipboard and the file dialogs; this module is the Rust side of that
//! contract, the functions on the page's `notegraphHost` object. Nothing
//! else in the app knows it runs in a browser.

pub mod clipboard;
pub mod dialog;
pub mod fonts;
pub mod fs;

use std::path::PathBuf;

use wasm_bindgen::prelude::*;
use winit::event_loop::EventLoop;
use winit::platform::web::EventLoopExtWebSys;

use crate::app::{App, UserEvent};
use crate::storage;

#[wasm_bindgen(js_namespace = notegraphHost)]
extern "C" {
    /// The notes file to open, as a path in the shim's files; none for
    /// the default file (the scratch pad).
    #[wasm_bindgen(js_name = startPath)]
    fn start_path() -> Option<String>;
    /// Writes a line to the browser's console (stderr, here).
    #[wasm_bindgen(js_name = log)]
    pub(crate) fn log(message: &str);
    /// Shows a message the app cannot go on after, in the page.
    #[wasm_bindgen(js_name = fatal)]
    fn fatal(message: &str);
}

/// The local time zone's offset from UTC in seconds.
pub fn utc_offset() -> i64 {
    -(js_sys::Date::new_0().get_timezone_offset() as i64) * 60
}

/// Starts the app on the file the shim names; the shim calls this once
/// its files are ready. Returns at once: the browser runs the event loop.
#[wasm_bindgen(js_name = startNotegraph)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| log(&format!("notegraph panicked: {info}"))));
    let path = start_path().map_or_else(storage::default_path, PathBuf::from);
    if let Err(err) = run(path.clone()) {
        fatal(&format!("cannot open {}: {err}", path.display()));
    }
}

fn run(path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let file = storage::load(&path)?;
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let app = App::new(proxy, path, file)?;
    event_loop.spawn_app(app);
    Ok(())
}
