//! notegraph desktop frontend: winit for windowing and input, wl_shm
//! buffers (`present`) to show a CPU-drawn framebuffer (or, when the
//! `gpu_rendering` setting is on, OpenGL to draw it). No widget toolkit.
//!
//! Usage: `notegraph [FILE]`. Notes are kept in FILE (a JSON Canvas file),
//! by default `$XDG_DATA_HOME/notegraph/notes.canvas`.

mod app;
mod backdrop;
mod blink;
mod canvas;
mod dialog;
mod editor;
mod fonts;
mod gpu;
mod graph;
mod help;
mod keymap;
mod link;
mod logfiles;
mod outline;
mod overlay;
mod present;
mod settings_view;
mod storage;
mod text;
mod view;
mod wallpaper;

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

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
    if let Some(path) = app.restart_path() {
        // The renderer setting changed: start again in place, on the same
        // file. The window is closed and the file saved by now.
        let exe = std::env::current_exe()?;
        return Err(Command::new(exe).arg(path).exec().into());
    }
    Ok(())
}
