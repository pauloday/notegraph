//! Frontend-agnostic core of notegraph.
//!
//! This crate holds the document model and editing logic. It has no UI,
//! windowing or rendering dependencies so any frontend (GUI, TUI, ...) can
//! drive it by translating its own input events into [`EditCommand`]s and
//! drawing the resulting state.
//!
//! - [`Document`]: all [`Page`]s and the [`Link`]s between their
//!   paragraphs; a page's first line is its title, which stands for the
//!   whole page in links.
//! - [`Workspace`]: which page is in the primary editor, and which pages
//!   were opened and edited most recently.
//! - [`jsoncanvas`]: reading and writing the JSON Canvas file format.
//! - [`grid`]: the grid notes are arranged on by hand.
//! - [`log`]: log notes, fed by an input file a session at a time.
//! - [`wrap`]: word wrapping in character columns.
//! - [`markdown`]: the headings, list items and emphasis a paragraph is
//!   drawn with.
//! - [`settings`]: the user settings, their text view and its editor rules.
//! - [`table`]: markdown pipe tables, kept aligned as they are edited.
//! - [`fuzzy`]: fuzzy matching for pick lists.
//! - [`completion`]: other notes' titles offered while a title is typed.
//! - [`vim`]: vim-style modal editing and search.
//! - [`map_keys`]: vim-style keys for getting about the map.
//! - [`session`]: what the app showed when it closed, kept in the file.
//! - [`stacks`]: the editor's side panel as a recent and a linked stack.
//! - [`scratch`]: the scratch pad, one canvas file for quick notes.
//! - [`cli`]: the command line's editing commands (notes, links, tags,
//!   log and file notes, groups), for scripts.
//! - [`viewport`]: scrolling and hit-testing math.
//! - [`buffer`], [`page`], [`document`], [`workspace`] and [`id`]: the
//!   modules behind the types above.

pub mod buffer;
pub mod cli;
pub mod completion;
pub mod document;
pub mod fuzzy;
pub mod grid;
pub mod id;
pub mod jsoncanvas;
pub mod log;
pub mod map_keys;
pub mod markdown;
pub mod multicanvas;
pub mod page;
pub mod scratch;
pub mod session;
pub mod settings;
pub mod stacks;
pub mod table;
pub mod viewport;
pub mod vim;
pub mod workspace;
pub mod wrap;

pub use buffer::{Cursor, EditCommand, Motion, ParagraphKey, TextBuffer};
pub use document::{Connection, Document, End, Link, LinkId};
pub use id::NodeId;
pub use jsoncanvas::Canvas;
pub use page::{Page, TITLE_PREFIX, WRAP_COLUMNS};
pub use settings::{Color, Settings, SettingsText, TextStyle, Theme};
pub use viewport::{column_at_x, Viewport};
pub use workspace::Workspace;
