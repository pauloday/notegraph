//! The desktop's dialogs, run as separate processes so they cost no
//! memory until used: `kdialog` (KDE), else `zenity` (GNOME and others).
//! The file choosers pick `.canvas` files.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The answer of a file dialog: the path chosen, `None` if the user
/// cancelled, or why no dialog could be shown.
pub type Answer = Result<Option<PathBuf>, String>;

/// Asks the user for a `.canvas` file to open, starting in `dir`, and
/// calls `done` with the answer once the dialog closes, without blocking
/// the app (the dialog runs on a background thread).
pub fn choose_canvas_file(dir: PathBuf, done: impl FnOnce(Answer) + Send + 'static) {
    show("Open notes", false, true, dir, done);
}

/// Asks the user where to put a new `.canvas` file, starting in `dir`,
/// asking before overwriting an existing file, and calls `done` with the
/// answer once the dialog closes.
pub fn choose_new_canvas_file(dir: PathBuf, done: impl FnOnce(Answer) + Send + 'static) {
    show("New canvas", true, true, dir, done);
}

/// Asks the user for a note's input file, starting in `dir`: a file
/// that exists (`existing`, a file note's), else where to save one (a log
/// note's, which notegraph creates). Calls `done` with the answer once
/// the dialog closes.
pub fn choose_input_file(dir: PathBuf, existing: bool, done: impl FnOnce(Answer) + Send + 'static) {
    show("Input file", !existing, false, dir, done);
}

/// Shows a file dialog on a background thread and calls `done` with its
/// answer there. In the browser the page's shim shows it instead.
fn show(
    title: &'static str,
    save: bool,
    canvas_filter: bool,
    dir: PathBuf,
    done: impl FnOnce(Answer) + Send + 'static,
) {
    #[cfg(target_arch = "wasm32")]
    crate::web::dialog::ask(title, save, canvas_filter, &dir, done);
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        done(choose(&FileDialog {
            title,
            save,
            canvas_filter,
            dir: &dir,
        }))
    });
}

/// A file dialog to show: its title, whether it picks where to save
/// (else a file to open), whether it offers `.canvas` files first, and
/// the folder it starts in.
struct FileDialog<'a> {
    title: &'a str,
    save: bool,
    canvas_filter: bool,
    dir: &'a Path,
}

impl FileDialog<'_> {
    /// `kdialog`'s arguments for this dialog.
    fn kdialog_args(&self) -> Vec<String> {
        let kind = if self.save {
            "--getsavefilename"
        } else {
            "--getopenfilename"
        };
        let mut args = vec![
            "--title".to_owned(),
            self.title.to_owned(),
            kind.to_owned(),
            self.dir.display().to_string(),
        ];
        if self.canvas_filter {
            args.push("*.canvas|JSON Canvas files (*.canvas)\n*|All files".to_owned());
        }
        args
    }

    /// `zenity`'s arguments for this dialog. A save dialog asks before
    /// overwriting a file only when it picks a `.canvas` file: a log
    /// note's input file must not exist yet anyway.
    fn zenity_args(&self) -> Vec<String> {
        let mut args = vec!["--file-selection".to_owned()];
        if self.save {
            args.push("--save".to_owned());
            if self.canvas_filter {
                args.push("--confirm-overwrite".to_owned());
            }
        }
        args.push(format!("--title={}", self.title));
        args.push(format!("--filename={}/", self.dir.display()));
        if self.canvas_filter {
            args.push("--file-filter=JSON Canvas files | *.canvas".to_owned());
            args.push("--file-filter=All files | *".to_owned());
        }
        args
    }
}

/// Shows `dialog` with `kdialog` (KDE), else `zenity`, and returns the
/// path chosen; `Ok(None)` when cancelled.
fn choose(dialog: &FileDialog) -> Result<Option<PathBuf>, String> {
    let output = match Command::new("kdialog").args(dialog.kdialog_args()).output() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Command::new("zenity").args(dialog.zenity_args()).output()
        }
        other => other,
    };
    match output {
        Ok(output) => {
            log_dialog_stderr(&output);
            Ok(chosen_path(&output))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Err("no file dialog found: install kdialog or zenity".into())
        }
        Err(err) => Err(format!("file dialog failed: {err}")),
    }
}

/// Logs what a dialog printed to stderr when it exited non-success, so a
/// process failure is told apart from the user cancelling.
fn log_dialog_stderr(output: &Output) {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        if !stderr.is_empty() {
            eprintln!("notegraph: file dialog stderr: {stderr}");
        }
    }
}

/// The path a dialog printed, or `None` if it was cancelled.
fn chosen_path(output: &Output) -> Option<PathBuf> {
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let path = text.trim_end_matches(['\n', '\r']);
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    fn output(code: i32, stdout: &str) -> Output {
        Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
        }
    }

    #[test]
    fn each_dialog_gets_the_arguments_it_always_had() {
        let dir = Path::new("/notes");
        let new_canvas = FileDialog {
            title: "New canvas",
            save: true,
            canvas_filter: true,
            dir,
        };
        assert_eq!(
            new_canvas.kdialog_args(),
            [
                "--title",
                "New canvas",
                "--getsavefilename",
                "/notes",
                "*.canvas|JSON Canvas files (*.canvas)\n*|All files",
            ]
        );
        assert_eq!(
            new_canvas.zenity_args(),
            [
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--title=New canvas",
                "--filename=/notes/",
                "--file-filter=JSON Canvas files | *.canvas",
                "--file-filter=All files | *",
            ]
        );
        let input = FileDialog {
            title: "Input file",
            save: false,
            canvas_filter: false,
            dir,
        };
        assert_eq!(
            input.kdialog_args(),
            ["--title", "Input file", "--getopenfilename", "/notes"]
        );
        assert_eq!(
            input.zenity_args(),
            [
                "--file-selection",
                "--title=Input file",
                "--filename=/notes/"
            ]
        );
    }

    #[test]
    fn reads_the_chosen_path() {
        assert_eq!(
            chosen_path(&output(0, "/home/me/work.canvas\n")),
            Some(PathBuf::from("/home/me/work.canvas"))
        );
    }

    #[test]
    fn cancel_or_empty_output_is_none() {
        assert_eq!(chosen_path(&output(1, "")), None);
        assert_eq!(chosen_path(&output(0, "\n")), None);
    }
}
