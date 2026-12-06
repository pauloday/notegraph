//! Frontend-agnostic core of notegraph.
//!
//! This crate holds the document model and editing logic. It has no UI,
//! windowing or rendering dependencies so any frontend (FLTK GUI, TUI, ...)
//! can drive it by translating its own input events into [`EditCommand`]s
//! and drawing the resulting [`TextBuffer`] state.

pub mod buffer;
pub mod viewport;

pub use buffer::{Cursor, EditCommand, TextBuffer};
pub use viewport::{column_at_x, Viewport};
