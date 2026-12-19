//! Where notes live on disk, and saving them safely.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use notegraph_core::jsoncanvas::CanvasError;
use notegraph_core::settings::{values_from_json, values_to_json, Values};
use notegraph_core::Canvas;

use crate::sys::fs;

/// The file notegraph opens when given none, which is also the scratch
/// pad's unless a `scratch_file` setting names another:
/// `$XDG_DATA_HOME/notegraph/scratch.canvas`, falling back to
/// `~/.local/share/notegraph/scratch.canvas`.
pub fn default_path() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .join("notegraph")
        .join(notegraph_core::scratch::DEFAULT_FILE_NAME)
}

/// The scratch pad's file: `setting` (the `scratch_file` setting) with
/// `~/` read as the home folder and a relative path read from `dir`
/// (the notes file's folder); empty, the default file ([`default_path`]).
pub fn scratch_path(setting: &str, dir: &Path) -> PathBuf {
    let setting = setting.trim();
    if setting.is_empty() {
        return default_path();
    }
    if let Some(rest) = setting.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return Path::new(&home).join(rest);
        }
    }
    dir.join(setting)
}

/// The local time zone's offset from UTC in seconds, as `date +%z`
/// prints it; 0 (UTC) when that cannot be run. std has no time zones and
/// this is asked once per scratch note, so a child process is cheaper
/// than a time zone library.
pub fn utc_offset() -> i64 {
    #[cfg(target_arch = "wasm32")]
    return crate::web::utc_offset();
    #[cfg(not(target_arch = "wasm32"))]
    std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| notegraph_core::scratch::parse_offset(&text))
        .unwrap_or(0)
}

/// `$XDG_CONFIG_HOME/notegraph/defaults.json`, falling back to
/// `~/.config/notegraph/defaults.json`: the user's default settings.
pub fn defaults_path() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .join("notegraph")
        .join("defaults.json")
}

/// The default settings stored at `path`; none when it is missing or
/// unreadable.
pub fn load_defaults(path: &Path) -> Values {
    fs::read_to_string(path)
        .ok()
        .map(|json| values_from_json(&json))
        .unwrap_or_default()
}

/// Writes the default settings `values` to `path` atomically.
pub fn save_defaults(path: &Path, values: &Values) -> io::Result<()> {
    write_atomic(path, &values_to_json(values))
}

/// An XDG base directory: `$var` if set to an absolute path, else
/// `$HOME/fallback`.
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(fallback)))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Writes `text` to `path` atomically, creating its directory. The
/// helper lives in core (`jsoncanvas::write_atomic`); this is the GUI's
/// name for it.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    return notegraph_core::jsoncanvas::write_atomic(path, text);
    // The browser's files are written whole in one step already.
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, text)
    }
}

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Canvas(CanvasError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => err.fmt(f),
            Self::Canvas(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

/// Reads the canvas at `path`; a missing file is a fresh, empty document.
pub fn load(path: &Path) -> Result<Canvas, LoadError> {
    match fs::read_to_string(path) {
        Ok(json) => Canvas::from_json(&json).map_err(LoadError::Canvas),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Canvas::default()),
        Err(err) => Err(LoadError::Io(err)),
    }
}

/// Writes `canvas` to `path` atomically: a crash mid-save leaves the old
/// file intact.
pub fn save(path: &Path, canvas: &Canvas) -> io::Result<()> {
    write_atomic(path, &canvas.to_json())
}

/// Where the open version of notes file `path` is saved when the file
/// changed on disk and cannot be overwritten: beside it, as
/// `<name>.mine.canvas` (`work.canvas` gives `work.mine.canvas`).
pub fn conflict_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "notes".to_owned());
    path.with_file_name(format!("{stem}.mine.canvas"))
}

/// Creates a fresh, empty canvas at `path`; an existing file is left
/// alone. `Ok(true)` when the file was created.
pub fn create(path: &Path) -> io::Result<bool> {
    if fs::exists(path).unwrap_or(false) {
        return Ok(false);
    }
    save(path, &Canvas::default()).map(|_| true)
}

/// A file's identity on disk: modified time and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    mtime: std::time::SystemTime,
    len: u64,
}

/// The file's identity now, or `None` if it is missing or unreadable.
fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some(Stamp {
        mtime: meta.modified().ok()?,
        len: meta.len(),
    })
}

/// Watches the open notes file for changes made outside the app: each
/// [`Watch::poll`] compares the file's identity on disk with the one
/// last seen (loaded or saved).
#[derive(Debug)]
pub struct Watch {
    path: PathBuf,
    seen: Option<Stamp>,
}

impl Watch {
    /// Watches `path`, seeing its current identity as known.
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            seen: stamp_of(path),
        }
    }

    /// Records the file's current identity as known: after loading or
    /// saving it, so our own writes are not reported as external changes.
    pub fn note_current(&mut self) {
        self.seen = stamp_of(&self.path);
    }

    /// Whether the file changed on disk since it was last seen (a change
    /// is reported once, until the next one). A missing file counts as
    /// changed.
    pub fn poll(&mut self) -> bool {
        let now = stamp_of(&self.path);
        if now != self.seen {
            self.seen = now;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notegraph_core::settings::NoteShortcuts;
    use notegraph_core::Document;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("notegraph-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_scratch_file_is_the_setting_or_beside_the_default_notes() {
        let dir = Path::new("/notes");
        assert_eq!(
            scratch_path("pad.canvas", dir),
            PathBuf::from("/notes/pad.canvas")
        );
        assert_eq!(
            scratch_path("/x/pad.canvas", dir),
            PathBuf::from("/x/pad.canvas")
        );
        assert_eq!(
            scratch_path("  ", dir),
            default_path(),
            "the file opened by default"
        );
        assert!(default_path().ends_with("notegraph/scratch.canvas"));
        if let Some(home) = std::env::var_os("HOME") {
            assert_eq!(
                scratch_path("~/s.canvas", dir),
                Path::new(&home).join("s.canvas")
            );
        }
    }

    #[test]
    fn a_conflicting_save_goes_beside_the_file_as_a_canvas() {
        assert_eq!(
            conflict_path(Path::new("/a/work.canvas")),
            PathBuf::from("/a/work.mine.canvas")
        );
        assert_eq!(
            conflict_path(Path::new("work.json")),
            PathBuf::from("work.mine.canvas")
        );
    }

    #[test]
    fn missing_file_loads_as_empty_document() {
        let dir = temp_dir("missing");
        let canvas = load(&dir.join("none.canvas")).unwrap();
        assert_eq!(canvas.document.pages().len(), 1);
    }

    #[test]
    fn save_creates_directories_and_round_trips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("nested/work.canvas");
        let mut document = Document::new();
        let id = document.pages()[0].id().clone();
        document.page_mut(&id).unwrap().insert("Saved title");
        save(&path, &Canvas::new(document)).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded.document.pages()[0].title(), "Saved title");
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "no temp file left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn note_shortcut_settings_are_saved_into_the_canvas_file() {
        let dir = temp_dir("note-shortcuts");
        let path = dir.join("work.canvas");
        let mut document = Document::new();
        let id = document.pages()[0].id().clone();
        document.page_mut(&id).unwrap().insert("Saved title");
        let mut canvas = Canvas::new(document);
        canvas
            .settings
            .insert("run.Ctrl+B".into(), id.as_str().into());
        save(&path, &canvas).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(&format!("\"run.Ctrl+B\": \"{}\"", id.as_str())),
            "the entry is in the file: {text}"
        );
        let loaded = load(&path).unwrap();
        let shortcuts = NoteShortcuts::from_values(&loaded.settings);
        assert_eq!(shortcuts.note_for("Ctrl+B"), Some(id.as_str()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn defaults_round_trip_and_a_missing_file_is_empty() {
        let dir = temp_dir("defaults");
        let path = dir.join("config/defaults.json");
        assert!(load_defaults(&path).is_empty());
        let mut values = Values::new();
        values.insert("border_width".into(), 3.into());
        save_defaults(&path, &values).unwrap();
        assert_eq!(load_defaults(&path), values);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn watch_reports_an_external_change_once() {
        let dir = temp_dir("watch");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("work.canvas");
        std::fs::write(&path, "one").unwrap();
        let mut watch = Watch::new(&path);
        assert!(!watch.poll(), "just loaded");
        std::fs::write(&path, "two, longer").unwrap();
        assert!(watch.poll(), "changed on disk");
        assert!(!watch.poll(), "reported once");
        watch.note_current();
        assert!(!watch.poll(), "a save is not a change");
        std::fs::remove_file(&path).unwrap();
        assert!(watch.poll(), "deleting is a change");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_makes_a_fresh_file_once_and_never_clobbers() {
        let dir = temp_dir("create");
        let path = dir.join("new.canvas");
        assert!(create(&path).unwrap());
        let canvas = load(&path).unwrap();
        assert_eq!(canvas.document.pages().len(), 1);
        assert!(!create(&path).unwrap(), "already there: left alone");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_file_is_an_error_not_an_empty_document() {
        let dir = temp_dir("invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.canvas");
        std::fs::write(&path, "not json").unwrap();
        assert!(matches!(load(&path), Err(LoadError::Canvas(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
