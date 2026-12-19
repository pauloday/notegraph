//! notegraph desktop frontend: winit for windowing and input, wl_shm
//! buffers (`present`) to show a CPU-drawn framebuffer (or, when the
//! `gpu_rendering` setting is on, OpenGL to draw it). No widget toolkit.
//!
//! Usage: `notegraph [FILE]`, `notegraph --version`,
//! `notegraph layout FILE [--check]` to
//! arrange a file's notes on the grid from the command line, or
//! `notegraph scratch [TEXT]` for the scratch pad, or the editing
//! commands of [`notegraph_core::cli`] (`note add`, `link`, ...). Notes are
//! kept in FILE (a JSON Canvas file), by default the scratch pad,
//! `$XDG_DATA_HOME/notegraph/scratch.canvas`.
//!
//! The same app also builds for the browser (`wasm32`): see the `web` module, which
//! the page's JavaScript shim starts instead of `main`.

// In the browser build, the desktop's command line, dialogs and GPU code
// go unused.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

mod app;
mod backdrop;
mod blink;
mod canvas;
mod dialog;
mod editor;
mod fonts;
#[cfg_attr(target_arch = "wasm32", path = "web/gpu.rs")]
mod gpu;
mod graph;
mod help;
mod keymap;
mod link;
mod logfiles;
mod outline;
mod overlay;
#[cfg_attr(target_arch = "wasm32", path = "web/present.rs")]
mod present;
mod settings_view;
mod storage;
mod sys;
mod text;
mod view;
mod wallpaper;
#[cfg(target_arch = "wasm32")]
mod web;

use std::ffi::OsString;
#[cfg(not(target_arch = "wasm32"))]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use winit::event_loop::EventLoop;

use app::{App, UserEvent};
use notegraph_core::{grid, Canvas};
/// CPU profiling, compiled in only with the `profiling` feature.
use spanprof as profile;

/// How the profiler names this app, and the spans its timing box shows.
const PROFILE: profile::Options = profile::Options {
    name: "notegraph",
    env_prefix: "NOTEGRAPH",
    hud_spans: &[
        ("frame", "frame"),
        ("key", "key"),
        ("pointer", "pointer"),
        ("wheel", "wheel"),
    ],
};

/// The usage text, with the editing commands' lines.
fn usage() -> String {
    USAGE.replace("{EDIT_USAGE}", notegraph_core::cli::USAGE)
}

const USAGE: &str = "usage: notegraph [FILE]
       notegraph layout FILE [--check]
       notegraph scratch [TEXT...]
{EDIT_USAGE}
       notegraph --version

Opens FILE (a JSON Canvas file, created if missing). Without FILE, notes are
kept in the scratch pad, $XDG_DATA_HOME/notegraph/scratch.canvas.

The `layout` subcommand arranges the notes in FILE on the map's grid and
saves the file back atomically; with --check it writes nothing and exits
non-zero when FILE's notes are not arranged, for scripts and CI.

The `scratch` subcommand opens the scratch pad (the scratch_file setting of
your default settings, else the default file above) on a new note. With TEXT, it adds TEXT to the scratch pad as a new note (its
first line the title, stamped with the time) without opening a window.

The note, link, tag, log, file and group commands edit FILE in place for
scripts (see docs/AGENT_NOTES.md): NOTE is a note's id or title, N a
paragraph number from 0 after the title. Commands that add a note or group
print its id. --stdin reads paragraphs, one a line, from standard input.";

/// In the browser the shim starts the app ([`web::start`]) once its
/// files are ready.
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_ref().is_some_and(|arg| arg == "layout") {
        return layout_command(args);
    }
    if first.as_ref().is_some_and(|arg| arg == "scratch") {
        return scratch_command(args);
    }
    if let Some(command) = first
        .as_ref()
        .map(|a| a.to_string_lossy().into_owned())
        .filter(|a| notegraph_core::cli::is_command(a))
    {
        return edit_command(command, args);
    }
    let path = match (first, args.next()) {
        (None, _) => storage::default_path(),
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        (Some(arg), None) if arg == "-V" || arg == "--version" => {
            println!("notegraph {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        (Some(arg), None) if is_option(&arg) => {
            eprintln!(
                "notegraph: unknown option {}\n{}",
                arg.to_string_lossy(),
                usage()
            );
            return ExitCode::FAILURE;
        }
        (Some(arg), None) => PathBuf::from(arg),
        (Some(_), Some(_)) => {
            eprintln!("{}", usage());
            return ExitCode::FAILURE;
        }
    };
    match run(path, false) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("notegraph: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Runs one of the editing commands (`note add`, `link`, ...): see
/// [`notegraph_core::cli`].
fn edit_command(command: String, args: impl Iterator<Item = OsString>) -> ExitCode {
    let args: Vec<String> = std::iter::once(command)
        .chain(args.map(|a| a.to_string_lossy().into_owned()))
        .collect();
    let mut stdin = || std::io::read_to_string(std::io::stdin()).unwrap_or_default();
    match notegraph_core::cli::run(&args, &mut stdin) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("notegraph {}: {err}", args[0]);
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
            eprintln!("{}", usage());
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

/// The scratch pad's file for the command line: the `scratch_file` of
/// the user's default settings, read from the default file's folder,
/// else the default file.
fn scratch_file() -> PathBuf {
    let defaults = storage::load_defaults(&storage::defaults_path());
    let settings = notegraph_core::Settings::from_values(&Default::default(), &defaults);
    let notes = storage::default_path();
    let dir = notes.parent().unwrap_or_else(|| Path::new("."));
    storage::scratch_path(&settings.scratch_file, dir)
}

/// Runs the `scratch` subcommand: with text, adds it to the scratch pad
/// as a note and saves; without, opens the scratch pad on a new note.
#[cfg(not(target_arch = "wasm32"))]
fn scratch_command(args: impl Iterator<Item = OsString>) -> ExitCode {
    let words: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    let path = scratch_file();
    let result = if words.is_empty() {
        run(path, true)
    } else {
        let stamp =
            notegraph_core::scratch::timestamp(std::time::SystemTime::now(), storage::utc_offset());
        jot(&path, &words.join(" "), &stamp).map_err(Into::into)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("notegraph: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Adds `text` to the scratch pad at `path` as a new note stamped
/// `stamp`, in its next free cell, and saves it atomically. The file is
/// made if missing; one that cannot be read is left alone.
fn jot(path: &Path, text: &str, stamp: &str) -> Result<(), String> {
    let mut canvas =
        storage::load(path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let (title, paragraphs) = notegraph_core::scratch::text_note(text, stamp);
    notegraph_core::scratch::add_note(&mut canvas, &title, paragraphs);
    storage::save(path, &canvas).map_err(|err| format!("cannot save {}: {err}", path.display()))
}

/// Opens the notes file at `path` in a window; with `new_note`, on a new
/// note ready to type into.
#[cfg(not(target_arch = "wasm32"))]
fn run(path: PathBuf, new_note: bool) -> Result<(), Box<dyn std::error::Error>> {
    // A file that exists but cannot be read is an error: starting empty
    // would overwrite it on the next autosave.
    let file =
        storage::load(&path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(proxy, path, file)?;
    if new_note {
        app.start_on_new_note();
    }
    let profiling = profile::start(PROFILE);
    let ran = event_loop.run_app(&mut app);
    profiling.finish();
    ran?;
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

    #[test]
    fn jotting_adds_a_stamped_note_to_the_scratch_pad_each_time() {
        let dir = temp_dir("jot");
        let path = dir.join("scratch.canvas");
        jot(&path, "Idea\nmore", "12-12-2026 15:22").unwrap();
        jot(&path, "Another", "12-12-2026 15:23").unwrap();
        let canvas = storage::load(&path).unwrap();
        let titles: Vec<&str> = canvas.document.pages().iter().map(|p| p.title()).collect();
        assert_eq!(titles, ["Idea", "Another"]);
        let first = &canvas.document.pages()[0];
        let paragraphs: Vec<&str> = first.paragraphs().collect();
        assert_eq!(paragraphs, ["more", "12-12-2026 15:22"]);
        let cells: Vec<_> = canvas.document.pages().iter().map(|p| p.cell()).collect();
        assert!(cells.iter().all(Option::is_some) && cells[0] != cells[1]);
        let _ = std::fs::remove_dir_all(&dir);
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
        assert!(!is_option(&"work.canvas".into()));
        assert!(!is_option(&"./-odd.canvas".into()));
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(parse_layout_args(args(&["--chek", "a.canvas"]).into_iter()).is_err());
        assert!(parse_layout_args(args(&["a.canvas", "--check"]).into_iter()).is_ok());
    }

    #[test]
    fn layout_arranges_the_file_and_saves_it() {
        let dir = temp_dir("layout");
        let path = dir.join("work.canvas");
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
        let path = dir.join("work.canvas");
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
        let args = parse_layout_args(["work.canvas".into(), "--check".into()].into_iter()).unwrap();
        assert_eq!(args.path, PathBuf::from("work.canvas"));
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
