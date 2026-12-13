//! Log notes: notes fed from outside notegraph, a session at a time.
//!
//! A log note has an input file, which the app creates. Whatever is
//! written to the file is the text of the note's live session; editing
//! that text in notegraph writes the file. When the file is deleted or
//! moved the session ends, and the app creates the file again, starting
//! a new session. Every session is kept, under the time it started.
//!
//! A log note also has **default contents**: text the app writes into
//! the input file each time it creates it (when the notes file opens,
//! and again after the file was removed or moved), but not when
//! something else overwrites the file. They are kept beside the
//! sessions, under [`DEFAULTS`], and shown and edited like one, but are
//! never live: a script kept there can run and overwrite the file with
//! its output, which becomes the session's text.
//!
//! A file note is the same without sessions: the text of a file that
//! already exists, kept in step with it both ways while it is open.
//!
//! This module is the model only: [`crate::Page`] shows a log note's
//! sessions, and the frontend does the file work.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// One session of a log note: what its input file held from when it was
/// created until it was deleted or moved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Session {
    /// A name the user gave it; `None` until they do.
    pub name: Option<String>,
    pub text: String,
}

/// What feeds a note from a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// A log note: notegraph creates its input file and keeps a session
    /// per file.
    #[default]
    Log,
    /// A file note: the text of a file that already exists, edited in
    /// place; nothing of it is kept in the notes file.
    File,
}

/// The key of a file note's one session: the file while it is open.
pub const FILE_SESSION: &str = "file";

/// The key of a log note's default contents among its sessions. It sorts
/// before every [`timestamp`], so the newest session is still the last.
pub const DEFAULTS: &str = "";

/// A log or file note's input file and sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    pub kind: Kind,
    /// The input file as typed: absolute, or starting `./` for one
    /// relative to the canvas file's folder. Empty until one is chosen.
    pub input: String,
    /// Sessions by start time, a [`timestamp`]: oldest first. A log
    /// note's default contents come first, under [`DEFAULTS`].
    pub sessions: BTreeMap<String, Session>,
    /// The session the input file feeds, while it exists.
    pub live: Option<String>,
    /// The last session to end, while none is live: the note follows
    /// the next one only if it was showing this one.
    pub ended: Option<String>,
    /// The session the note shows.
    pub shown: Option<String>,
    /// Whether the input file could not be used: a log note's already
    /// existed, a file note's does not exist.
    pub conflict: bool,
    /// Whether a log note's input file is made executable when created,
    /// so its default contents can be run as a script.
    pub executable: bool,
    /// The chords that run a log note, shown on its header. Not saved
    /// with the note: the app keeps them in the notes file's settings
    /// and puts them here.
    pub shortcuts: Vec<String>,
}

impl Log {
    /// A log with `input`, `sessions` and default contents `defaults`,
    /// showing the newest session (the default contents, if it has none).
    pub fn new(input: String, mut sessions: BTreeMap<String, Session>, defaults: String) -> Self {
        sessions.insert(
            DEFAULTS.to_owned(),
            Session {
                name: None,
                text: defaults,
            },
        );
        let shown = sessions.keys().next_back().cloned();
        Self {
            kind: Kind::Log,
            input,
            sessions,
            live: None,
            ended: None,
            shown,
            conflict: false,
            executable: false,
            shortcuts: Vec::new(),
        }
    }

    /// The default contents: what the input file holds when notegraph
    /// creates it. Empty for a file note.
    pub fn defaults(&self) -> &str {
        self.sessions.get(DEFAULTS).map_or("", |s| s.text.as_str())
    }

    /// The sessions that ran, without the default contents.
    pub fn runs(&self) -> impl Iterator<Item = (&String, &Session)> {
        self.sessions.iter().filter(|(k, _)| *k != DEFAULTS)
    }
}

/// A file note reading `input`.
pub fn file(input: String) -> Log {
    Log {
        kind: Kind::File,
        input,
        ..Log::default()
    }
}

/// The shortest suffix of `path` that tells it apart from `others`: its
/// file name, and, while that is shared, parent directories until the
/// paths differ. Empty components and `.` are ignored.
pub fn display_path(path: &str, others: &[&str]) -> String {
    let components: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if components.is_empty() {
        return path.to_owned();
    }
    let others: Vec<Vec<&str>> = others
        .iter()
        .filter(|other| ***other != *path)
        .map(|other| {
            other
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect()
        })
        .collect();
    for len in 1..=components.len() {
        let start = components.len() - len;
        let suffix = &components[start..];
        if !others.iter().any(|other| {
            other.len() >= suffix.len() && &other[other.len() - suffix.len()..] == suffix
        }) {
            return suffix.join("/");
        }
    }
    path.to_owned()
}

/// `time` as a session key: RFC 3339 in UTC to the second, such as
/// `2026-12-08T09:30:00Z`. Keys sort in time order.
pub fn timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// A session key as the note shows it: `2026-12-08 09:30:00 UTC`.
pub fn display_time(key: &str) -> String {
    match key.strip_suffix('Z') {
        Some(time) => format!("{} UTC", time.replacen('T', " ", 1)),
        None => key.to_owned(),
    }
}

/// The date `days` after 1970-01-01 (Howard Hinnant's algorithm).
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timestamps_are_rfc3339_in_utc() {
        let at = |secs| timestamp(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_796_724_605), "2026-12-08T10:10:05Z");
        assert_eq!(display_time(&at(0)), "1970-01-01 00:00:00 UTC");
    }

    #[test]
    fn a_log_shows_its_newest_session() {
        let sessions = BTreeMap::from([
            ("2026-01-02T00:00:00Z".to_owned(), Session::default()),
            ("2025-12-31T00:00:00Z".to_owned(), Session::default()),
        ]);
        let log = Log::new("./in.txt".into(), sessions, "echo hi".into());
        assert_eq!(log.shown.as_deref(), Some("2026-01-02T00:00:00Z"));
        assert_eq!(log.live, None);
        assert_eq!(log.defaults(), "echo hi");
        assert_eq!(log.runs().count(), 2);
    }

    #[test]
    fn a_log_without_sessions_shows_its_default_contents() {
        let log = Log::new("./in.txt".into(), BTreeMap::new(), String::new());
        assert_eq!(log.shown.as_deref(), Some(DEFAULTS));
        assert_eq!(log.runs().count(), 0);
    }

    #[test]
    fn display_path_uses_the_filename_and_then_parents_until_unique() {
        let paths = ["a/work.canvas", "b/work.canvas", "c/todo.md"];
        assert_eq!(display_path("a/work.canvas", &paths), "a/work.canvas");
        assert_eq!(display_path("b/work.canvas", &paths), "b/work.canvas");
        assert_eq!(display_path("c/todo.md", &paths), "todo.md");
        assert_eq!(display_path("", &paths), "");
    }
}
