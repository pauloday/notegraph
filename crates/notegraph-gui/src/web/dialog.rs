//! File dialogs, shown by the shim over the page: it lists the files of
//! the repository (or of the browser's storage) and answers later.

use std::path::{Path, PathBuf};

use wasm_bindgen::prelude::*;

#[wasm_bindgen(js_namespace = notegraphHost)]
extern "C" {
    /// Shows a dialog, then calls `done` with the path chosen (a
    /// string), null when cancelled, or `{error}`.
    #[wasm_bindgen(js_name = chooseFile)]
    fn choose_file(title: &str, save: bool, canvas_filter: bool, dir: &str, done: JsValue);
}

/// Shows the dialog and calls `done` with its answer once it closes.
pub fn ask(
    title: &str,
    save: bool,
    canvas_filter: bool,
    dir: &Path,
    done: impl FnOnce(Result<Option<PathBuf>, String>) + 'static,
) {
    let callback = Closure::once_into_js(move |answer: JsValue| {
        let result = if answer.is_null() || answer.is_undefined() {
            Ok(None)
        } else if let Some(path) = answer.as_string() {
            Ok(Some(PathBuf::from(path)))
        } else {
            let error = js_sys::Reflect::get(&answer, &"error".into())
                .ok()
                .and_then(|e| e.as_string())
                .unwrap_or_else(|| "the file dialog failed".into());
            Err(error)
        };
        done(result);
    });
    choose_file(title, save, canvas_filter, &dir.to_string_lossy(), callback);
}
