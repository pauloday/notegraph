//! notegraph desktop frontend (FLTK).
//!
//! For now this is a minimal notepad: a single window holding one editor
//! with a blinking cursor.

mod editor;
mod keymap;

use fltk::{app, enums::Event, prelude::*, window::Window};

use editor::Editor;

const INITIAL_WIDTH: i32 = 800;
const INITIAL_HEIGHT: i32 = 600;

fn main() {
    let app = app::App::default();

    let mut window = Window::default()
        .with_size(INITIAL_WIDTH, INITIAL_HEIGHT)
        .with_label("notegraph");
    let mut editor = Editor::new(0, 0, INITIAL_WIDTH, INITIAL_HEIGHT);
    window.resizable(editor.widget());
    window.end();
    window.show();
    editor.focus();

    // FLTK closes windows on Escape by default; a text editor should only
    // close when the window manager asks it to.
    window.set_callback(|_| {
        if app::event() == Event::Close {
            app::quit();
        }
    });

    app.run().expect("FLTK event loop failed");
}
