//! notegraph-core: UI-free document model, JSON Canvas I/O, markdown
//! parsing, and column layout. Frontends (GUI, TUI) drive this library.

pub mod canvas;
pub mod layout;
pub mod markdown;
pub mod model;

pub use canvas::Canvas;
pub use layout::{layout_paragraph, wrap_line, ParagraphLayout, WRAP_COLUMNS};
pub use markdown::{parse_paragraph, to_plain_text, Span, Style};
pub use model::{Document, Edge, Node, ParagraphLink};
