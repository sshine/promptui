//! Code and diff widgets with tree-sitter highlighting for promptui.
//!
//! * [`Code`] renders source text with line numbers, wrapping, scrolling and
//!   selection.
//! * [`Diff`] renders unified or split diffs parsed with the `similar` crate.
//! * [`SyntaxHighlighter`] maps tree-sitter capture names to semantic styles.
//!
//! Unknown languages and malformed input fall back to plain text; highlighting
//! never panics on invalid source.

mod code;
mod diff;
mod highlight;
mod theme;

pub use code::{Code, CodeState, TextPosition, TextSelection};
pub use diff::{Diff, DiffHunk, DiffLine, DiffLineKind, DiffRow, DiffState, DiffView};
pub use highlight::{HighlightSpan, Language, SyntaxHighlighter, plain_lines};
pub use theme::{CAPTURES, DiffTheme, SemanticStyle, SyntaxTheme};
