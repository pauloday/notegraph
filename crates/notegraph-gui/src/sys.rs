//! The few things the app asks of the system that work differently in
//! the browser build: files, the clock and the local time zone. On the
//! desktop each is std's own. In the browser (see the `web` module) the
//! page's JavaScript shim provides them, so the rest of the app does not
//! know where it runs: a log note's input file, a file note's file and
//! the notes file itself are all read and written through [`fs`].

/// std's file functions on the desktop; in the browser, the same subset
/// over the shim's files (a GitHub repository, or the browser's storage).
#[cfg(not(target_arch = "wasm32"))]
pub mod fs {
    pub use std::fs::*;
    pub use std::os::unix::fs::{MetadataExt, PermissionsExt};
}

#[cfg(target_arch = "wasm32")]
pub use crate::web::fs;

/// The time now, as std's `SystemTime` (the type core takes).
pub fn now() -> std::time::SystemTime {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
    }
    #[cfg(target_arch = "wasm32")]
    {
        use web_time::web::SystemTimeExt;
        web_time::SystemTime::now().to_std()
    }
}
