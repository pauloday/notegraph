//! The input files of log and file notes: a log note's created by notegraph, watched for
//! writes by polling (no watcher thread or library), written when the
//! note is edited, and removed when notegraph closes.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notegraph_core::NodeId;

use crate::sys::fs::{self, File, Metadata, MetadataExt, PermissionsExt};

/// How often the files are looked at.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

/// Adds or removes the execute bits of `path` (for whoever may read it).
fn set_mode(path: &Path, executable: bool) -> io::Result<()> {
    let mut perms = fs::metadata(path)?.permissions();
    let mode = perms.mode();
    let mode = match executable {
        true => mode | ((mode & 0o444) >> 2),
        false => mode & !0o111,
    };
    perms.set_mode(mode);
    fs::set_permissions(path, perms)
}

/// What tells one version of a file from another without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    inode: u64,
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        Self {
            inode: meta.ino(),
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

/// A file notegraph created for a log note.
#[derive(Debug)]
struct Watched {
    path: PathBuf,
    stamp: Stamp,
    /// The text the file was last known to hold.
    text: String,
    /// Whether notegraph created it (a log note's), so removes it when
    /// done; a file note's file is the user's.
    owned: bool,
}

/// What happened to a log note's input file since the last poll.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    /// Something else wrote it: it holds this text now.
    Written(NodeId, String),
    /// It was deleted or moved: the session is over.
    Gone(NodeId),
}

/// Why a log note's input file could not be used.
#[derive(Debug)]
pub enum OpenError {
    /// The file already existed: it is not notegraph's to take over.
    Exists,
    /// The folder it goes in does not exist (this one).
    NoFolder(PathBuf),
    Io(io::Error),
}

/// The input files notegraph created and is watching, by note.
#[derive(Debug, Default)]
pub struct LogFiles {
    files: HashMap<NodeId, Watched>,
}

impl LogFiles {
    /// The notes whose files are open.
    pub fn ids(&self) -> Vec<NodeId> {
        self.files.keys().cloned().collect()
    }

    /// Creates `path` for note `id`, holding `contents` (the note's
    /// default contents) and executable if `executable`, replacing any
    /// file it had. Returns when it was created: the new session's start.
    pub fn create(
        &mut self,
        id: &NodeId,
        path: PathBuf,
        contents: &str,
        executable: bool,
    ) -> Result<SystemTime, OpenError> {
        self.close(id);
        let mut file = match File::create_new(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpenError::Exists)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(
                    match path
                        .parent()
                        .filter(|dir| !fs::exists(dir).unwrap_or(false))
                    {
                        Some(dir) => OpenError::NoFolder(dir.to_owned()),
                        None => OpenError::Io(err),
                    },
                );
            }
            Err(err) => return Err(OpenError::Io(err)),
        };
        if !contents.is_empty() {
            file.write_all(contents.as_bytes())
                .and_then(|()| file.flush())
                .map_err(OpenError::Io)?;
        }
        if executable {
            set_mode(&path, true).map_err(OpenError::Io)?;
        }
        let meta = file.metadata().map_err(OpenError::Io)?;
        let created = meta.created().unwrap_or_else(|_| crate::sys::now());
        let watched = Watched {
            path,
            stamp: Stamp::of(&meta),
            text: contents.to_owned(),
            owned: true,
        };
        self.files.insert(id.clone(), watched);
        Ok(created)
    }

    /// Opens `path`, which must exist and hold UTF-8 text, for file note
    /// `id`: watched and written like a created file, but never removed.
    /// Returns its text. (Other bytes would be lost when the note writes
    /// the file back, so such a file is refused.)
    pub fn open(&mut self, id: &NodeId, path: PathBuf) -> io::Result<String> {
        self.close(id);
        let meta = fs::metadata(&path)?;
        if !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
        }
        let text = String::from_utf8(fs::read(&path)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8 text"))?;
        let watched = Watched {
            path,
            stamp: Stamp::of(&meta),
            text: text.clone(),
            owned: false,
        };
        self.files.insert(id.clone(), watched);
        Ok(text)
    }

    /// The file note `id` created or opened, while it is watched.
    pub fn path(&self, id: &NodeId) -> Option<&Path> {
        self.files.get(id).map(|w| w.path.as_path())
    }

    /// Makes log note `id`'s file executable or not, if notegraph
    /// created it. A mode change is not a write: the text is the same.
    pub fn set_executable(&mut self, id: &NodeId, executable: bool) -> io::Result<()> {
        let Some(watched) = self.files.get_mut(id).filter(|w| w.owned) else {
            return Ok(());
        };
        set_mode(&watched.path, executable)?;
        if let Ok(meta) = fs::metadata(&watched.path) {
            watched.stamp = Stamp::of(&meta);
        }
        Ok(())
    }

    /// Whether note `id` has a file being watched.
    pub fn is_open(&self, id: &NodeId) -> bool {
        self.files.contains_key(id)
    }

    /// Whether any file is being watched, so polling is needed.
    pub fn any(&self) -> bool {
        !self.files.is_empty()
    }

    /// Writes `text` to note `id`'s file, unless it holds it already.
    pub fn write(&mut self, id: &NodeId, text: &str) {
        let Some(watched) = self.files.get_mut(id) else {
            return;
        };
        if watched.text == text {
            return;
        }
        // A failed write is seen at the next poll, if the file is gone.
        if fs::write(&watched.path, text).is_ok() {
            if let Ok(meta) = fs::metadata(&watched.path) {
                watched.stamp = Stamp::of(&meta);
            }
            watched.text = text.to_owned();
        }
    }

    /// What changed since the last poll.
    pub fn poll(&mut self) -> Vec<Change> {
        let mut changes = Vec::new();
        for (id, watched) in &mut self.files {
            let meta = match fs::metadata(&watched.path) {
                Ok(meta) => meta,
                Err(_) => {
                    changes.push(Change::Gone(id.clone()));
                    continue;
                }
            };
            let stamp = Stamp::of(&meta);
            if stamp.inode != watched.stamp.inode && (watched.owned || !meta.is_file()) {
                // Moved away and another put in its place: not ours.
                // (A file note's file under a new inode is still the
                // user's file: editors save by writing a new file and
                // renaming it over the old one.)
                changes.push(Change::Gone(id.clone()));
                continue;
            }
            if stamp == watched.stamp {
                continue;
            }
            watched.stamp = stamp;
            let Ok(bytes) = fs::read(&watched.path) else {
                continue;
            };
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                // A file note's file is the user's: never written back
                // with its other bytes replaced.
                Err(_) if !watched.owned => {
                    changes.push(Change::Gone(id.clone()));
                    continue;
                }
                Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
            };
            if text != watched.text {
                watched.text = text.clone();
                changes.push(Change::Written(id.clone(), text));
            }
        }
        for change in &changes {
            if let Change::Gone(id) = change {
                self.files.remove(id);
            }
        }
        changes
    }

    /// Removes note `id`'s file, if notegraph created one. Errors are
    /// ignored: the file is no longer notegraph's concern.
    pub fn close(&mut self, id: &NodeId) {
        if let Some(watched) = self.files.remove(id) {
            remove_if_ours(&watched);
        }
    }

    /// Removes every file notegraph created, ignoring errors.
    pub fn close_all(&mut self) {
        for (_, watched) in self.files.drain() {
            remove_if_ours(&watched);
        }
    }
}

/// Removes `watched`'s file if notegraph created it and it is still that
/// one.
fn remove_if_ours(watched: &Watched) {
    let ours =
        watched.owned && fs::metadata(&watched.path).is_ok_and(|m| m.ino() == watched.stamp.inode);
    if ours {
        let _ = fs::remove_file(&watched.path);
    }
}

/// The file `input` names: a `./` path is relative to the folder of the
/// canvas file `canvas`; `~/` is the home folder.
pub fn resolve(input: &str, canvas: &Path) -> PathBuf {
    let input = input.trim();
    if let Some(rest) = input.strip_prefix("./") {
        let dir = canvas.parent().unwrap_or(Path::new("."));
        return dir.join(rest);
    }
    if let (Some(rest), Some(home)) = (input.strip_prefix("~/"), std::env::var_os("HOME")) {
        return Path::new(&home).join(rest);
    }
    PathBuf::from(input)
}

/// How a picked `path` is written in the note: `./` and the rest when it
/// is in the canvas file's folder or below it.
pub fn relative(path: &Path, canvas: &Path) -> String {
    let dir = canvas.parent().unwrap_or(Path::new("."));
    match path.strip_prefix(dir) {
        Ok(rest) if !dir.as_os_str().is_empty() => format!("./{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notegraph-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn paths_resolve_against_the_canvas_folder() {
        let canvas = Path::new("/notes/my.canvas");
        assert_eq!(resolve("./in.txt", canvas), Path::new("/notes/in.txt"));
        assert_eq!(resolve(" /tmp/in ", canvas), Path::new("/tmp/in"));
        assert_eq!(relative(Path::new("/notes/a/in"), canvas), "./a/in");
        assert_eq!(relative(Path::new("/tmp/in"), canvas), "/tmp/in");
    }

    #[test]
    fn files_are_created_watched_written_and_removed() {
        let dir = temp_dir("logfiles");
        let (a, b) = (NodeId::from("a"), NodeId::from("b"));
        let path = dir.join("in.txt");
        let mut files = LogFiles::default();
        files.create(&a, path.clone(), "", false).unwrap();
        assert!(path.exists());
        // Another note can't take the same file.
        assert!(matches!(
            files.create(&b, path.clone(), "", false),
            Err(OpenError::Exists)
        ));
        assert_eq!(files.poll(), []);
        // Something else writes it.
        fs::write(&path, "hello\n").unwrap();
        assert_eq!(files.poll(), [Change::Written(a.clone(), "hello\n".into())]);
        // notegraph's own writes are not news.
        files.write(&a, "edited");
        assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
        assert_eq!(files.poll(), []);
        // Moved away: gone, and the moved file is left alone.
        let moved = dir.join("moved.txt");
        fs::rename(&path, &moved).unwrap();
        assert_eq!(files.poll(), [Change::Gone(a.clone())]);
        assert!(!files.is_open(&a));
        files.create(&a, path.clone(), "", false).unwrap();
        files.close_all();
        assert!(!path.exists());
        assert!(moved.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_executable_log_file_is_created_and_toggled_executable() {
        let dir = temp_dir("logexec");
        let id = NodeId::from("a");
        let path = dir.join("run.log");
        let mut files = LogFiles::default();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o111;
        files.create(&id, path.clone(), "echo hi", true).unwrap();
        assert_ne!(mode(&path), 0, "made executable");
        assert_eq!(files.path(&id), Some(path.as_path()));
        files.set_executable(&id, false).unwrap();
        assert_eq!(mode(&path), 0);
        files.set_executable(&id, true).unwrap();
        assert_ne!(mode(&path), 0);
        assert_eq!(files.poll(), [], "a mode change is not a write");
        files.close_all();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_in_a_missing_folder_reports_the_folder() {
        let dir = temp_dir("logfolder");
        let missing = dir.join("logs/deep");
        let path = missing.join("run.log");
        let mut files = LogFiles::default();
        let id = NodeId::from("a");
        match files.create(&id, path.clone(), "", false) {
            Err(OpenError::NoFolder(folder)) => assert_eq!(folder, missing),
            other => panic!("expected NoFolder, got {other:?}"),
        }
        assert!(!files.is_open(&id));
        fs::create_dir_all(&missing).unwrap();
        files.create(&id, path.clone(), "", false).unwrap();
        files.close_all();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_created_file_holds_the_default_contents_until_overwritten() {
        let dir = temp_dir("logdefaults");
        let id = NodeId::from("a");
        let path = dir.join("run.log");
        let mut files = LogFiles::default();
        files.create(&id, path.clone(), "echo hi", false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "echo hi");
        assert_eq!(files.poll(), [], "its own contents are not news");
        fs::write(&path, "hi\n").unwrap();
        assert_eq!(files.poll(), [Change::Written(id.clone(), "hi\n".into())]);
        files.close_all();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_notes_file_is_opened_watched_and_never_removed() {
        let dir = temp_dir("filenote");
        let (id, path) = (NodeId::from("f"), dir.join("todo.md"));
        let mut files = LogFiles::default();
        assert!(files.open(&id, path.clone()).is_err(), "it must exist");
        fs::write(&path, "milk").unwrap();
        assert_eq!(files.open(&id, path.clone()).unwrap(), "milk");
        files.write(&id, "milk\neggs");
        assert_eq!(fs::read_to_string(&path).unwrap(), "milk\neggs");
        assert_eq!(files.poll(), []);
        // An editor's save: a new file renamed over the old one.
        let saved = dir.join("todo.md.new");
        fs::write(&saved, "milk\neggs\nbread").unwrap();
        fs::rename(&saved, &path).unwrap();
        assert_eq!(
            files.poll(),
            [Change::Written(id.clone(), "milk\neggs\nbread".into())],
            "still the same note's file"
        );
        // Bytes that are not text end the link rather than be rewritten.
        fs::write(&path, b"milk\xff").unwrap();
        assert_eq!(files.poll(), [Change::Gone(id.clone())]);
        assert!(files.open(&id, path.clone()).is_err(), "not text");
        files.close_all();
        assert!(path.exists(), "the user's file stays");
        fs::remove_dir_all(&dir).unwrap();
    }
}
