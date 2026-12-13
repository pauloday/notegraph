//! Log and file notes in the app: their input files kept in step with
//! their live sessions, and the links on their header lines.

use std::path::{Path, PathBuf};
use std::time::Instant;

use notegraph_core::log::{self, Kind};
use notegraph_core::page::{LogLine, LogLink};
use notegraph_core::{Cursor, NodeId};
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::{App, Mode, Purpose, UserEvent};
use crate::dialog;
use crate::logfiles::{self, Change, OpenError};
use crate::overlay::{Confirm, PickItem, Picker};

/// How a log note's default contents are listed among its sessions.
const DEFAULTS_LABEL: &str = "default contents";

/// The folders of `missing` (notes and the folders their input files
/// need), each once, in order.
fn distinct_folders(missing: &[(NodeId, PathBuf)]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for (_, dir) in missing {
        if !dirs.contains(dir) {
            dirs.push(dir.clone());
        }
    }
    dirs
}

/// The question asking to create `dirs`, and its button's label.
fn folder_question(dirs: &[PathBuf]) -> (Vec<String>, &'static str) {
    let one = dirs.len() == 1;
    let mut lines = vec![if one {
        "A log note's input file is in a folder that does not exist:".to_owned()
    } else {
        "Log notes' input files are in folders that do not exist:".to_owned()
    }];
    lines.extend(dirs.iter().map(|d| format!("  {}", d.display())));
    lines.push(String::new());
    lines.push(if one {
        "Create it, so the note can start its session?".to_owned()
    } else {
        "Create them, so the notes can start their sessions?".to_owned()
    });
    let label = if one {
        "Create folder"
    } else {
        "Create folders"
    };
    (lines, label)
}

impl App {
    /// Creates the input file of every log note that names one, in the
    /// open file and every linked canvas, starting their sessions, and
    /// opens every file note's file: at start and when a notes file is
    /// opened.
    pub(super) fn open_log_files(&mut self) {
        let ids: Vec<NodeId> = std::iter::once(&self.file.document)
            .chain(self.others.iter().map(|o| &o.canvas.document))
            .flat_map(|d| d.pages())
            .filter(|p| p.log().is_some_and(|l| !l.input.trim().is_empty()))
            .map(|p| p.id().clone())
            .collect();
        for id in ids {
            self.start_log_file(&id);
        }
        self.refresh_note_shortcuts();
    }

    /// After canvases were loaded again: starts the log and file notes
    /// not running yet (those of a canvas newly linked), and closes the
    /// input files of notes no canvas has any more.
    pub(super) fn sync_log_files(&mut self) {
        let documents = || {
            std::iter::once(&self.file.document)
                .chain(self.others.iter().map(|o| &o.canvas.document))
        };
        let gone: Vec<NodeId> = self
            .log_files
            .ids()
            .into_iter()
            .filter(|id| !documents().any(|d| d.page(id).is_some_and(|p| p.log().is_some())))
            .collect();
        for id in gone {
            self.log_files.close(&id);
        }
        let idle: Vec<NodeId> = documents()
            .flat_map(|d| d.pages())
            .filter(|p| {
                p.log()
                    .is_some_and(|l| !l.input.trim().is_empty() && !l.conflict)
            })
            .filter(|p| !self.log_files.is_open(p.id()))
            .map(|p| p.id().clone())
            .collect();
        for id in idle {
            self.start_log_file(&id);
        }
        self.refresh_note_shortcuts();
    }

    /// The canvas file whose note `id` is: the open file's path, or a
    /// linked canvas's.
    fn path_of_note(&self, id: &NodeId) -> Option<PathBuf> {
        if self.file.document.page(id).is_some() {
            return Some(self.path.clone());
        }
        let other = self
            .others
            .iter()
            .find(|o| o.canvas.document.page(id).is_some())?;
        Some(PathBuf::from(&other.path))
    }

    /// Notes that note `id`, which may be in a linked canvas, changed in
    /// a way its file keeps.
    fn log_note_changed(&mut self, canvas: Option<NodeId>, now: Instant) {
        if let Some(canvas) = canvas {
            if !self.linked_dirty.contains(&canvas) {
                self.linked_dirty.push(canvas);
            }
        }
        self.unsaved_since.get_or_insert(now);
    }

    /// Creates log note `id`'s input file and starts a session, or shows
    /// that the file already existed; for a file note, opens its file, or
    /// shows that it does not exist. The note may be in any canvas loaded;
    /// a `./` path is from its own file's folder.
    fn start_log_file(&mut self, id: &NodeId) {
        let Some(canvas) = self.path_of_note(id) else {
            return;
        };
        let Some((input, kind, defaults, executable)) =
            self.page_anywhere_mut(id).and_then(|(_, p)| {
                p.log().map(|l| {
                    let executable = p.log_executable();
                    (l.input.clone(), l.kind, p.log_defaults(), executable)
                })
            })
        else {
            return;
        };
        let path = logfiles::resolve(&input, &canvas);
        if kind == Kind::File {
            return self.open_text_file(id, path);
        }
        let result = self.log_files.create(id, path, &defaults, executable);
        let Some((_, page)) = self.page_anywhere_mut(id) else {
            return;
        };
        match result {
            Ok(created) => {
                page.set_log_conflict(false);
                page.start_log_session(log::timestamp(created));
            }
            Err(OpenError::Exists) => page.set_log_conflict(true),
            Err(OpenError::NoFolder(dir)) => {
                page.set_log_conflict(false);
                self.missing_log_folder(id, dir);
            }
            Err(OpenError::Io(err)) => {
                page.set_log_conflict(false);
                self.set_status(format!("Could not create {input}: {err}"));
            }
        }
        self.request_redraw();
    }

    /// Log note `id`'s input file goes in `dir`, which does not exist:
    /// asks whether to create it (with any other folders already
    /// missing), unless the user already said no to it.
    fn missing_log_folder(&mut self, id: &NodeId, dir: PathBuf) {
        if self.declined_log_folders.contains(&dir) {
            self.set_status(format!(
                "Not creating {}: the log note there has no input file",
                dir.display()
            ));
            return;
        }
        if !self.missing_log_folders.iter().any(|(n, _)| n == id) {
            self.missing_log_folders.push((id.clone(), dir));
        }
        self.ask_make_log_folders();
    }

    /// The folders waiting to be created, each once, in the order asked.
    fn missing_folders(&self) -> Vec<PathBuf> {
        distinct_folders(&self.missing_log_folders)
    }

    /// Shows (or updates) the question about the missing folders, unless
    /// another dialog or menu is open: then it waits for the next note
    /// that needs one, and says so in the status line.
    pub(super) fn ask_make_log_folders(&mut self) {
        let dirs = self.missing_folders();
        if dirs.is_empty() {
            return;
        }
        let free = matches!(
            self.mode,
            Mode::Normal | Mode::Graph(_) | Mode::ConfirmMakeFolders { .. }
        );
        if !free {
            self.set_status("A log note's input file is in a folder that does not exist");
            return;
        }
        let (lines, label) = folder_question(&dirs);
        self.enter_mode(Mode::ConfirmMakeFolders {
            dialog: Confirm::new(lines, label),
        });
        self.request_redraw();
    }

    /// The user agreed: creates the missing folders and starts the notes
    /// that waited on them.
    pub(super) fn make_log_folders(&mut self, now: Instant) {
        let dirs = self.missing_folders();
        let waiting = std::mem::take(&mut self.missing_log_folders);
        let mut failed = None;
        for dir in &dirs {
            if let Err(err) = std::fs::create_dir_all(dir) {
                // Not asked again, so the notes below don't ask at once.
                self.declined_log_folders.insert(dir.clone());
                failed = Some(format!("Could not create {}: {err}", dir.display()));
            }
        }
        for (id, _) in &waiting {
            self.start_log_file(id);
            if let Some((canvas, _)) = self.page_anywhere_mut(id) {
                self.log_note_changed(canvas, now);
            }
        }
        match failed {
            Some(message) => self.set_status(message),
            None if dirs.len() == 1 => self.set_status(format!("Created {}", dirs[0].display())),
            None => self.set_status(format!("Created {} folders", dirs.len())),
        }
    }

    /// The user said no: the notes stay without input files, and these
    /// folders are not asked about again while the app runs.
    pub(super) fn decline_log_folders(&mut self) {
        for (_, dir) in std::mem::take(&mut self.missing_log_folders) {
            self.declined_log_folders.insert(dir);
        }
        self.set_status("Not created: those log notes have no input file");
    }

    /// Opens file note `id`'s file at `path`: its text becomes the
    /// note's.
    fn open_text_file(&mut self, id: &NodeId, path: PathBuf) {
        let result = self.log_files.open(id, path);
        let Some((_, page)) = self.page_anywhere_mut(id) else {
            return;
        };
        match result {
            Ok(text) => {
                page.set_log_conflict(false);
                page.start_log_session(log::FILE_SESSION.to_owned());
                page.set_live_text(&text);
            }
            Err(_) => page.set_log_conflict(true),
        }
        self.request_redraw();
    }

    /// Makes `input` log note `id`'s input file: the old one's session
    /// ends and its file goes, and the new file starts a session.
    pub(super) fn use_log_input(&mut self, id: &NodeId, input: String, now: Instant) {
        let input = input.trim().to_owned();
        let Some(page) = self.file.document.page_mut(id) else {
            return;
        };
        if page.log().is_none_or(|l| l.input == input && !l.conflict) {
            return;
        }
        self.log_files.close(id);
        page.end_log_session();
        page.set_log_conflict(false);
        page.set_log_input(input.clone());
        if !input.is_empty() {
            self.start_log_file(id);
        }
        self.changed(now);
    }

    /// Takes up the path typed on a log note's input line once the cursor
    /// has left it.
    pub(super) fn settle_log_input(&mut self, now: Instant) {
        let Some(id) = self.focused_page() else {
            return;
        };
        let Some(page) = self.file.document.page(&id) else {
            return;
        };
        let cursor = page.cursor().line;
        let typed = page.typed_input().map(str::to_owned);
        let (Some(log), Some(typed)) = (page.log(), typed) else {
            return;
        };
        let on_input = matches!(page.log_line(cursor), Some(LogLine::Input | LogLine::Links));
        if !on_input && typed.trim() != log.input {
            self.use_log_input(&id, typed, now);
        }
    }

    /// Writes each live session's text to its input file, where it
    /// differs.
    pub(super) fn write_log_files(&mut self) {
        if !self.log_files.any() {
            return;
        }
        for page in self.file.document.pages() {
            if let Some(text) = page.live_text() {
                self.log_files.write(page.id(), &text);
            }
        }
    }

    /// Takes in what changed in the input files: new text, or a file gone,
    /// which ends its session and is created again for the next.
    pub(super) fn poll_log_files(&mut self, now: Instant) {
        let gone: Vec<NodeId> = self
            .file
            .document
            .pages()
            .iter()
            .filter(|p| p.log().is_none() && self.log_files.is_open(p.id()))
            .map(|p| p.id().clone())
            .collect();
        for id in gone {
            self.log_files.close(&id);
        }
        for change in self.log_files.poll() {
            match change {
                Change::Written(id, text) => {
                    // The note may be in a canvas that is not the active one.
                    let Some((canvas, page)) = self.page_anywhere_mut(&id) else {
                        continue;
                    };
                    if page.set_live_text(&text) {
                        self.log_note_changed(canvas, now);
                        self.request_redraw();
                    }
                }
                Change::Gone(id) => {
                    let Some((canvas, page)) = self.page_anywhere_mut(&id) else {
                        continue;
                    };
                    page.end_log_session();
                    if page.log().is_some_and(|l| l.kind == Kind::File) {
                        // The user's file is gone: nothing to make again.
                        page.set_log_conflict(true);
                        self.request_redraw();
                    } else {
                        self.start_log_file(&id);
                        self.log_note_changed(canvas, now);
                    }
                }
            }
        }
    }

    /// Removes every input file notegraph created: on closing, or before
    /// opening another notes file.
    pub(super) fn close_log_files(&mut self) {
        self.log_files.close_all();
    }

    /// Enter on a log note's input or session line: on its label, opens
    /// its picker; after it, takes what was typed and goes down to the
    /// session's text. Returns whether `event` was that.
    pub(super) fn log_enter(&mut self, event: &KeyEvent, now: Instant) -> bool {
        let mods = self.mods();
        if event.logical_key != Key::Named(NamedKey::Enter) || mods.ctrl || mods.other() {
            return false;
        }
        let Some(id) = self.focused_page() else {
            return false;
        };
        let Some(page) = self.file.document.page(&id) else {
            return false;
        };
        let cursor = page.cursor();
        if page.log_line(cursor.line).is_none() {
            return false;
        }
        if let Some(link) = page.log_link_at(cursor.line, cursor.col) {
            self.open_log_link(&id, link, now);
            return true;
        }
        let body = page.body_start();
        if let Some(page) = self.file.document.page_mut(&id) {
            page.set_cursor(Cursor { line: body, col: 0 });
        }
        self.settle_log_input(now);
        self.changed(now);
        true
    }

    /// A click at `cursor` in log note `id`: on a header label, opens its
    /// picker. Returns whether it was.
    pub(super) fn log_click(&mut self, id: &NodeId, cursor: Cursor, now: Instant) -> bool {
        let Some(page) = self.file.document.page(id) else {
            return false;
        };
        let Some(link) = page.log_link_at(cursor.line, cursor.col) else {
            return false;
        };
        self.open_log_link(id, link, now);
        true
    }

    /// What a header line's link does: the input file's opens the file
    /// dialog, the session's the session picker, the checkbox makes the
    /// file executable or not, Run runs it, and the shortcut links record
    /// or delete a shortcut that runs it.
    fn open_log_link(&mut self, id: &NodeId, link: LogLink, now: Instant) {
        match link {
            LogLink::Input => self.choose_log_file(id),
            LogLink::Session => self.pick_log_session(id, now),
            LogLink::Executable => self.toggle_log_executable(id, now),
            LogLink::Run => self.run_log_file(id, now),
            LogLink::AddShortcut => self.record_note_shortcut(id, None),
            LogLink::Shortcut(i) => self.record_note_shortcut(id, Some(i)),
            LogLink::DeleteShortcut(i) => self.delete_note_shortcut(id, i),
        }
    }

    /// Flips whether log note `id`'s input file is executable, on the
    /// note and on the file it has now.
    fn toggle_log_executable(&mut self, id: &NodeId, now: Instant) {
        let Some((canvas, page)) = self.page_anywhere_mut(id) else {
            return;
        };
        let executable = !page.log_executable();
        page.set_log_executable(executable);
        if let Err(err) = self.log_files.set_executable(id, executable) {
            self.set_status(format!("Could not change the file's mode: {err}"));
        }
        self.log_note_changed(canvas, now);
        self.request_redraw();
    }

    /// Runs log note `id`'s input file, from the notes file's folder,
    /// in the background: directly if it starts with `#!`, else with
    /// `sh`. What it prints goes nowhere; a script writes its file. If
    /// the file no longer holds the default contents (a run replaced
    /// them with its output), the session ends and a new one starts
    /// from them first, so Run always runs the script.
    pub(super) fn run_log_file(&mut self, id: &NodeId, now: Instant) {
        let stale = self
            .page_anywhere_mut(id)
            .is_some_and(|(_, p)| p.live_text().is_some_and(|t| t != p.log_defaults()));
        if stale {
            self.log_files.close(id);
            if let Some((canvas, page)) = self.page_anywhere_mut(id) {
                page.end_log_session();
                self.start_log_file(id);
                self.log_note_changed(canvas, now);
            }
        }
        // Absolute, since the command runs from another folder.
        let Some(path) = self
            .log_files
            .path(id)
            .and_then(|p| std::fs::canonicalize(p).ok())
        else {
            self.set_status("Nothing to run: the input file is not there");
            return;
        };
        let dir = self
            .path_of_note(id)
            .and_then(|c| c.parent().map(Path::to_owned));
        let shebang = std::fs::read(&path).is_ok_and(|b| b.starts_with(b"#!"));
        let mut command = if shebang {
            std::process::Command::new(&path)
        } else {
            let mut sh = std::process::Command::new("sh");
            sh.arg(&path);
            sh
        };
        if let Some(dir) = dir.filter(|d| !d.as_os_str().is_empty()) {
            command.current_dir(dir);
        }
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match command.spawn() {
            Ok(mut child) => {
                // Reaped when it ends, without holding up the app.
                std::thread::spawn(move || child.wait());
                self.set_status(format!("Running {}", path.display()));
            }
            Err(err) => self.set_status(format!("Could not run {}: {err}", path.display())),
        }
    }

    /// Asks for log note `id`'s input file with the desktop's dialog.
    fn choose_log_file(&mut self, id: &NodeId) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let dir = self
            .path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let page = self.file.document.page(id);
        let existing = page
            .and_then(|p| p.log())
            .is_some_and(|l| l.kind == Kind::File);
        let (proxy, id) = (self.proxy.clone(), id.clone());
        std::thread::spawn(move || {
            // A file note's file exists; a log note's is made.
            let chosen = dialog::choose_input_file(&dir, existing);
            let _ = proxy.send_event(UserEvent::LogFileChosen(id, chosen));
        });
    }

    /// The file dialog for log note `id` closed with `path`.
    pub(super) fn log_file_chosen(&mut self, id: &NodeId, path: PathBuf, now: Instant) {
        let input = logfiles::relative(&path, &self.path);
        self.use_log_input(id, input, now);
    }

    /// Lists log note `id`'s sessions, newest first, then its default
    /// contents, to show one.
    fn pick_log_session(&mut self, id: &NodeId, now: Instant) {
        let Some(page) = self.file.document.page(id) else {
            return;
        };
        let Some(log) = page.log() else {
            return;
        };
        let live = log.live.clone();
        let items: Vec<PickItem> = page
            .log_sessions()
            .into_iter()
            .rev()
            .map(|(key, session)| {
                let mut label = match key.as_str() {
                    log::DEFAULTS => DEFAULTS_LABEL.to_owned(),
                    _ => log::display_time(&key),
                };
                if let Some(name) = &session.name {
                    label = format!("{label}  {name}");
                }
                if live.as_ref() == Some(&key) {
                    label.push_str("  (live)");
                }
                PickItem {
                    label,
                    value: key,
                    group: "",
                }
            })
            .collect();
        let shown = log.shown.clone().unwrap_or_default();
        let picker =
            Picker::new("choose a session", items, false, "No sessions yet").with_value(&shown);
        self.open_picker(picker, Purpose::LogSession(id.clone()), now);
    }

    /// Session `key` of log note `id` was picked: shows it.
    pub(super) fn log_session_chosen(&mut self, id: &NodeId, key: &str, now: Instant) {
        if let Some(page) = self.file.document.page_mut(id) {
            page.show_log_session(key);
            self.workspace.touch(id);
            self.after_input(now);
        }
    }

    /// When the input files should next be looked at, if any are open.
    pub(super) fn next_log_poll(&self, now: Instant) -> Option<Instant> {
        self.log_files.any().then(|| {
            let last = self.log_polled.unwrap_or(now);
            last + logfiles::POLL_INTERVAL
        })
    }

    /// Polls the input files if it is time.
    pub(super) fn tick_log_files(&mut self, now: Instant) {
        if !self.log_files.any() {
            self.log_polled = None;
            return;
        }
        let due = self
            .log_polled
            .is_none_or(|at| now >= at + logfiles::POLL_INTERVAL);
        if due {
            self.log_polled = Some(now);
            self.poll_log_files(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_folders_are_asked_about_once_each() {
        let (a, b, c) = (NodeId::from("a"), NodeId::from("b"), NodeId::from("c"));
        let logs = PathBuf::from("/notes/logs");
        let runs = PathBuf::from("/notes/runs");
        let missing = [(a, logs.clone()), (b, runs.clone()), (c, logs.clone())];
        let dirs = distinct_folders(&missing);
        assert_eq!(dirs, [logs.clone(), runs]);
        let (lines, label) = folder_question(&dirs);
        assert_eq!(label, "Create folders");
        assert_eq!(lines[1], "  /notes/logs");
        assert!(lines.last().unwrap().starts_with("Create them"));
        let (lines, label) = folder_question(&[logs]);
        assert_eq!(label, "Create folder");
        assert_eq!(
            lines[0],
            "A log note's input file is in a folder that does not exist:"
        );
    }
}
