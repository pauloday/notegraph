//! notegraph desktop frontend: winit for windowing and input, wl_shm
//! buffers (`present`) to show a CPU-drawn framebuffer (or, when the
//! `gpu_rendering` setting is on, OpenGL to draw it). No widget toolkit.
//!
//! Usage: `notegraph [FILE]`, `notegraph --version`, or
//! `notegraph layout FILE [--check]` to
//! arrange a file's notes on the grid from the command line. Notes are
//! kept in FILE (a JSON Canvas file), by default
//! `$XDG_DATA_HOME/notegraph/notes.canvas`.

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

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use winit::event_loop::EventLoop;

use app::{App, UserEvent};
use notegraph_core::{grid, Canvas};

const USAGE: &str = "usage: notegraph [FILE]
       notegraph layout FILE [--check]
       notegraph --version

Opens FILE (a JSON Canvas file, created if missing). Without FILE, notes are
kept in $XDG_DATA_HOME/notegraph/notes.canvas.

The `layout` subcommand arranges the notes in FILE on the map's grid and
saves the file back atomically; with --check it writes nothing and exits
non-zero when FILE's notes are not arranged, for scripts and CI.";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_ref().is_some_and(|arg| arg == "layout") {
        return layout_command(args);
    }
    let path = match (first, args.next()) {
        (None, _) => storage::default_path(),
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        (Some(arg), None) if arg == "-V" || arg == "--version" => {
            println!("notegraph {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        (Some(arg), None) if is_option(&arg) => {
            eprintln!(
                "notegraph: unknown option {}\n{USAGE}",
                arg.to_string_lossy()
            );
            return ExitCode::FAILURE;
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

/// Whether `arg` looks like an option (`-x`, `--name`) rather than a
/// file: an unknown one is an error, not a notes file to create. A file
/// whose name starts with `-` is still reached as `./-name`.
fn is_option(arg: &OsString) -> bool {
    arg.to_string_lossy().starts_with('-')
}

/// The `layout` subcommand's arguments: a file, and `--check`.
struct LayoutArgs {
    path: PathBuf,
    check: bool,
}

/// Parses the arguments after `layout`; `Err` on anything but one file
/// and an optional `--check`, to show the usage text.
fn parse_layout_args(args: impl Iterator<Item = OsString>) -> Result<LayoutArgs, ()> {
    let mut path = None;
    let mut check = false;
    for arg in args {
        if arg == "--check" {
            check = true;
        } else if is_option(&arg) {
            return Err(());
        } else if path.is_none() {
            path = Some(PathBuf::from(arg));
        } else {
            return Err(());
        }
    }
    Ok(LayoutArgs {
        path: path.ok_or(())?,
        check,
    })
}

/// Runs the `layout` subcommand: `notegraph layout FILE [--check]`.
fn layout_command(args: impl Iterator<Item = OsString>) -> ExitCode {
    let args = match parse_layout_args(args) {
        Ok(args) => args,
        Err(()) => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match layout(&args.path, args.check) {
        Ok((summary, code)) => {
            println!("{summary}");
            code
        }
        Err(err) => {
            eprintln!("notegraph: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Arranges `path`'s notes on the grid (see [`grid::layout_document`]) and
/// saves the file back atomically, or, when `check`, only reports whether
/// they are arranged, without writing. Returns the summary line and the
/// exit code.
fn layout(path: &Path, check: bool) -> Result<(String, ExitCode), Box<dyn std::error::Error>> {
    let json = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let mut canvas =
        Canvas::from_json(&json).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    if check {
        let arranged = grid::arranged(&canvas.document);
        let state = if arranged { "arranged" } else { "not arranged" };
        let code = if arranged {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
        return Ok((format!("{}: {state}", path.display()), code));
    }
    let already = grid::arranged(&canvas.document);
    grid::layout_document(&mut canvas.document);
    let notes = canvas.document.pages().len();
    canvas.save(path)?;
    let summary = if already {
        format!("{}: already arranged ({notes} notes)", path.display())
    } else {
        format!("{}: arranged {notes} notes", path.display())
    };
    Ok((summary, ExitCode::SUCCESS))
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

#[cfg(test)]
mod tests {
    use super::*;
    use notegraph_core::Document;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("notegraph-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A canvas file whose notes are not arranged: no `notegraph.grid`,
    /// so no cells are read from it.
    fn write_unarranged(path: &Path) {
        let mut document = Document::new();
        let root = document.pages()[0].id().clone();
        document.page_mut(&root).unwrap().insert("Root\none\ntwo");
        let child = document.create_linked_page(&root, 2).unwrap();
        document.page_mut(&child).unwrap().insert("Child\nbody");
        Canvas::new(document).save(path).unwrap();
    }

    #[test]
    fn options_are_not_taken_for_files() {
        assert!(is_option(&"--version".into()));
        assert!(is_option(&"-v".into()));
        assert!(!is_option(&"notes.canvas".into()));
        assert!(!is_option(&"./-odd.canvas".into()));
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(parse_layout_args(args(&["--chek", "a.canvas"]).into_iter()).is_err());
        assert!(parse_layout_args(args(&["a.canvas", "--check"]).into_iter()).is_ok());
    }

    #[test]
    fn layout_arranges_the_file_and_saves_it() {
        let dir = temp_dir("layout");
        let path = dir.join("notes.canvas");
        write_unarranged(&path);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("\"grid\""));

        let (summary, code) = layout(&path, false).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(summary.contains("arranged 2 notes"), "{summary}");

        let after = std::fs::read_to_string(&path).unwrap();
        let canvas = Canvas::from_json(&after).unwrap();
        assert!(grid::arranged(&canvas.document), "saved arranged");
        // Idempotent: laying out again changes nothing, not even a byte.
        let cells = grid::cells(&canvas.document);
        let (_, code) = layout(&path, false).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let again = Canvas::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(grid::cells(&again.document), cells);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn check_reports_arrangement_without_writing() {
        let dir = temp_dir("check");
        let path = dir.join("notes.canvas");
        write_unarranged(&path);
        let before = std::fs::read_to_string(&path).unwrap();

        let (summary, code) = layout(&path, true).unwrap();
        assert_eq!(code, ExitCode::FAILURE, "not arranged yet");
        assert!(summary.contains("not arranged"), "{summary}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            before,
            "check never writes"
        );

        let (_, code) = layout(&path, false).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let (summary, code) = layout(&path, true).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(summary.contains("arranged"), "{summary}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn layout_reports_a_missing_or_invalid_file_as_an_error() {
        let dir = temp_dir("layout-errors");
        let missing = dir.join("none.canvas");
        assert!(layout(&missing, false).is_err());
        assert!(layout(&missing, true).is_err());
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.canvas");
        std::fs::write(&bad, "not json").unwrap();
        assert!(layout(&bad, false).is_err());
        assert!(layout(&bad, true).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn layout_args_take_one_file_and_an_optional_check_flag() {
        let args =
            parse_layout_args(["notes.canvas".into(), "--check".into()].into_iter()).unwrap();
        assert_eq!(args.path, PathBuf::from("notes.canvas"));
        assert!(args.check);
        let args = parse_layout_args(["--check".into(), "n.canvas".into()].into_iter()).unwrap();
        assert_eq!(args.path, PathBuf::from("n.canvas"));
        assert!(args.check);
        let args = parse_layout_args(["n.canvas".into()].into_iter()).unwrap();
        assert!(!args.check);
        assert!(parse_layout_args([].into_iter()).is_err(), "no file");
        assert!(
            parse_layout_args(["a".into(), "b".into()].into_iter()).is_err(),
            "two files"
        );
    }
}
