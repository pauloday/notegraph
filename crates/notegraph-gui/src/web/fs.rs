//! The browser's files: the subset of `std::fs` the app uses, over the
//! shim's virtual file system. Paths under `/gh/OWNER/REPO@BRANCH/` are
//! a GitHub repository's files (read from GitHub, and committed back by
//! the shim); every other path is kept in the browser's storage. The
//! shim answers synchronously, so these behave as the desktop's do.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wasm_bindgen::prelude::*;

#[wasm_bindgen(js_namespace = notegraphHost)]
extern "C" {
    /// The file's bytes; null when there is none.
    #[wasm_bindgen(js_name = fsRead, catch)]
    fn fs_read(path: &str) -> Result<Option<Vec<u8>>, JsValue>;
    /// `[kind (1 file, 2 folder), len, modified ms, created ms, inode,
    /// mode]`; null when there is nothing at `path`.
    #[wasm_bindgen(js_name = fsStat, catch)]
    fn fs_stat(path: &str) -> Result<Option<Vec<f64>>, JsValue>;
    /// Writes the file whole; with `create_new`, fails if it exists.
    #[wasm_bindgen(js_name = fsWrite, catch)]
    fn fs_write(path: &str, data: &[u8], create_new: bool) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = fsRemove, catch)]
    fn fs_remove(path: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = fsMkdirp, catch)]
    fn fs_mkdirp(path: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = fsRename, catch)]
    fn fs_rename(from: &str, to: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = fsChmod, catch)]
    fn fs_chmod(path: &str, mode: u32) -> Result<(), JsValue>;
    /// The path made absolute and normal, if something is there.
    #[wasm_bindgen(js_name = fsRealpath)]
    fn fs_realpath(path: &str) -> Option<String>;
}

/// The shim's error, `"CODE message"`, as an `io::Error`.
fn error(value: JsValue) -> io::Error {
    let text = value
        .as_string()
        .or_else(|| js_sys::Error::from(value).message().as_string())
        .unwrap_or_default();
    let (code, message) = text.split_once(' ').unwrap_or((&text, ""));
    let kind = match code {
        "ENOENT" => io::ErrorKind::NotFound,
        "EEXIST" => io::ErrorKind::AlreadyExists,
        "EACCES" => io::ErrorKind::PermissionDenied,
        "EISDIR" | "ENOTDIR" | "EINVAL" => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, message.to_owned())
}

fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "no such file or folder")
}

/// The path as the shim takes it.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A file's or folder's details.
#[derive(Debug, Clone)]
pub struct Metadata {
    kind: u8,
    len: u64,
    modified: f64,
    created: f64,
    ino: u64,
    mode: u32,
}

fn time(ms: f64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

impl Metadata {
    pub fn is_file(&self) -> bool {
        self.kind == 1
    }
    pub fn is_dir(&self) -> bool {
        self.kind == 2
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        Ok(time(self.modified))
    }
    pub fn created(&self) -> io::Result<SystemTime> {
        Ok(time(self.created))
    }
    pub fn permissions(&self) -> Permissions {
        Permissions { mode: self.mode }
    }
}

/// `std::os::unix::fs::MetadataExt`'s inode number.
pub trait MetadataExt {
    fn ino(&self) -> u64;
}

impl MetadataExt for Metadata {
    fn ino(&self) -> u64 {
        self.ino
    }
}

/// A file's mode bits (the shim keeps the execute bits, which a commit
/// carries to GitHub).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    mode: u32,
}

/// `std::os::unix::fs::PermissionsExt`'s mode bits.
pub trait PermissionsExt {
    fn mode(&self) -> u32;
    fn set_mode(&mut self, mode: u32);
}

impl PermissionsExt for Permissions {
    fn mode(&self) -> u32 {
        self.mode
    }
    fn set_mode(&mut self, mode: u32) {
        self.mode = mode;
    }
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let stat = fs_stat(&text(path.as_ref()))
        .map_err(error)?
        .ok_or_else(not_found)?;
    let field = |i: usize| stat.get(i).copied().unwrap_or(0.0);
    Ok(Metadata {
        kind: field(0) as u8,
        len: field(1) as u64,
        modified: field(2),
        created: field(3),
        ino: field(4) as u64,
        mode: field(5) as u32,
    })
}

pub fn exists(path: impl AsRef<Path>) -> io::Result<bool> {
    Ok(fs_stat(&text(path.as_ref())).map_err(error)?.is_some())
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    fs_read(&text(path.as_ref()))
        .map_err(error)?
        .ok_or_else(not_found)
}

pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(path)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8 text"))
}

pub fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    fs_write(&text(path.as_ref()), contents.as_ref(), false).map_err(error)
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    fs_remove(&text(path.as_ref())).map_err(error)
}

pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    fs_mkdirp(&text(path.as_ref())).map_err(error)
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    fs_rename(&text(from.as_ref()), &text(to.as_ref())).map_err(error)
}

pub fn set_permissions(path: impl AsRef<Path>, perms: Permissions) -> io::Result<()> {
    fs_chmod(&text(path.as_ref()), perms.mode).map_err(error)
}

pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    fs_realpath(&text(path.as_ref()))
        .map(PathBuf::from)
        .ok_or_else(not_found)
}

/// An open file, written through to the shim on every write.
#[derive(Debug)]
pub struct File {
    path: PathBuf,
    contents: Vec<u8>,
}

impl File {
    /// Creates `path`, failing if it exists.
    pub fn create_new(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        fs_write(&text(&path), &[], true).map_err(error)?;
        Ok(Self {
            path,
            contents: Vec::new(),
        })
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        metadata(&self.path)
    }
}

impl io::Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.contents.extend_from_slice(buf);
        fs_write(&text(&self.path), &self.contents, false).map_err(error)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
