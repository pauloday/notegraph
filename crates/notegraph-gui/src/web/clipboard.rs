//! The clipboard, through the shim: copies go to the system clipboard,
//! and a paste reads the text the shim caught from the browser's paste
//! event just before the key reached the app.

use std::io;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(js_namespace = notegraphHost)]
extern "C" {
    #[wasm_bindgen(js_name = clipboardRead)]
    fn clipboard_read() -> Option<String>;
    #[wasm_bindgen(js_name = clipboardWrite)]
    fn clipboard_write(text: &str);
}

/// The clipboard, as `smithay_clipboard::Clipboard` is used on the desktop.
pub struct Clipboard;

impl Clipboard {
    pub fn new() -> Self {
        Self
    }

    pub fn load(&self) -> io::Result<String> {
        clipboard_read().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "clipboard empty"))
    }

    pub fn store<T: Into<String>>(&self, text: T) {
        clipboard_write(&text.into());
    }
}
