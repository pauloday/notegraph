//! The desktop's dialogs, run as separate processes so they cost no
//! memory until used: `kdialog` (KDE), else `zenity` (GNOME and others).
//! The file choosers pick `.canvas` files; [`confirm`] asks a yes/no
//! question.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Asks the user for a `.canvas` file to open, starting in `dir`.
/// `Ok(None)` means the user cancelled. Blocks until the dialog closes.
pub fn choose_canvas_file(dir: &Path) -> Result<Option<PathBuf>, String> {
    let dir = dir.display().to_string();
    let kdialog = Command::new("kdialog")
        .args([
            "--title",
            "Open notes",
            "--getopenfilename",
            &dir,
            "*.canvas|JSON Canvas files (*.canvas)\n*|All files",
        ])
        .output();
    let output = match kdialog {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Open notes",
                &format!("--filename={dir}/"),
                "--file-filter=JSON Canvas files | *.canvas",
                "--file-filter=All files | *",
            ])
            .output(),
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

/// Asks the user where to put a new `.canvas` file, starting in `dir`,
/// asking before overwriting an existing file. `Ok(None)` means the
/// user cancelled. Blocks until the dialog closes.
pub fn choose_new_canvas_file(dir: &Path) -> Result<Option<PathBuf>, String> {
    let dir = dir.display().to_string();
    let kdialog = Command::new("kdialog")
        .args([
            "--title",
            "New canvas",
            "--getsavefilename",
            &dir,
            "*.canvas|JSON Canvas files (*.canvas)\n*|All files",
        ])
        .output();
    let output = match kdialog {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--title=New canvas",
                &format!("--filename={dir}/"),
                "--file-filter=JSON Canvas files | *.canvas",
                "--file-filter=All files | *",
            ])
            .output(),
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

/// Asks the user for a note's input file, starting in `dir`: a file
/// that exists (`existing`, a file note's), else where to save one (a log
/// note's, which notegraph creates). `Ok(None)` means the user
/// cancelled. Blocks until the dialog closes.
pub fn choose_input_file(dir: &Path, existing: bool) -> Result<Option<PathBuf>, String> {
    let dir = dir.display().to_string();
    let kind = if existing {
        "--getopenfilename"
    } else {
        "--getsavefilename"
    };
    let kdialog = Command::new("kdialog")
        .args(["--title", "Input file", kind, &dir])
        .output();
    let output = match kdialog {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let mut zenity = Command::new("zenity");
            zenity.args(["--file-selection", "--title=Input file"]);
            if !existing {
                zenity.arg("--save");
            }
            zenity.arg(format!("--filename={dir}/")).output()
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

/// Asks a yes/no `question`. `Ok(true)` means yes, `Ok(false)` no or
/// cancel. Blocks until the dialog closes.
pub fn confirm(question: &str) -> Result<bool, String> {
    let kdialog = Command::new("kdialog")
        .args(["--title", "notegraph", "--yesno", question])
        .output();
    let output = match kdialog {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Command::new("zenity")
            .args([
                "--question",
                "--title=notegraph",
                &format!("--text={question}"),
            ])
            .output(),
        other => other,
    };
    match output {
        Ok(output) => {
            log_dialog_stderr(&output);
            Ok(confirmed(&output))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Err("no confirm dialog found: install kdialog or zenity".into())
        }
        Err(err) => Err(format!("confirm dialog failed: {err}")),
    }
}

/// Whether a question dialog's exit status was "yes": kdialog and
/// zenity both exit 0 for the affirmative answer.
fn confirmed(output: &Output) -> bool {
    output.status.success()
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
    fn reads_the_chosen_path() {
        assert_eq!(
            chosen_path(&output(0, "/home/me/notes.canvas\n")),
            Some(PathBuf::from("/home/me/notes.canvas"))
        );
    }

    #[test]
    fn cancel_or_empty_output_is_none() {
        assert_eq!(chosen_path(&output(1, "")), None);
        assert_eq!(chosen_path(&output(0, "\n")), None);
    }

    #[test]
    fn a_question_dialogs_exit_status_says_yes_or_no() {
        assert!(confirmed(&output(0, "")));
        assert!(!confirmed(&output(1, "")));
    }
}
