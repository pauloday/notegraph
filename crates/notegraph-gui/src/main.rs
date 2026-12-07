//! notegraph desktop frontend: winit for windowing and input, softbuffer to
//! present a CPU-drawn framebuffer. No GPU, no widget toolkit.
//!
//! Usage: `notegraph [FILE]`. Notes are kept in FILE (a JSON Canvas file),
//! by default `$XDG_DATA_HOME/notegraph/notes.canvas`.

mod app;
mod blink;
mod canvas;
mod dialog;
mod editor;
mod fonts;
mod graph;
mod help;
mod keymap;
mod link;
mod outline;
mod overlay;
mod settings_view;
mod storage;
mod text;
mod view;
mod wallpaper;

use std::path::PathBuf;
use std::process::ExitCode;

use winit::event_loop::EventLoop;

use app::{App, UserEvent};

const USAGE: &str = "usage: notegraph [FILE]

Opens FILE (a JSON Canvas file, created if missing). Without FILE, notes are
kept in $XDG_DATA_HOME/notegraph/notes.canvas.";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let path = match (args.next(), args.next()) {
        (None, _) => storage::default_path(),
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        (Some(arg), None) => PathBuf::from(arg),
        (Some(_), Some(_)) => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match run(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("notegraph: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    // A file that exists but cannot be read is an error: starting empty
    // would overwrite it on the next autosave.
    let file =
        storage::load(&path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(proxy, path, file)?;
    event_loop.run_app(&mut app)?;
    Ok(())
}
