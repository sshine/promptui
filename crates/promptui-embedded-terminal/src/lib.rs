//! Embedded terminal widget for promptui.
//!
//! This crate provides two building blocks:
//!
//! * [`EmbeddedTerminal`] — a Ratatui widget that owns a [`vt100::Parser`],
//!   accepts raw terminal output with [`EmbeddedTerminal::feed`], and renders
//!   through [`tui_term::widget::PseudoTerminal`]. It also exposes text
//!   snapshots, cursor information, alternate-screen state, and scrollback
//!   helpers.
//! * [`PtySession`] — optional pseudo-terminal support built on
//!   [`portable_pty`]. It spawns a command, writes input, drains output
//!   without blocking, resizes the pty, reports the child's exit status, and
//!   terminates the child when dropped.
//!
//! # Example
//!
//! ```
//! use promptui_embedded_terminal::EmbeddedTerminal;
//!
//! let mut terminal = EmbeddedTerminal::with_scrollback(24, 80, 1000);
//! terminal.feed(b"\x1b[1;32mready\x1b[0m\r\n");
//!
//! assert_eq!(terminal.cursor_position(), (1, 0));
//! assert!(terminal.text().contains("ready"));
//! ```
//!
//! # Compatibility
//!
//! `tui-term` 0.3 is built against `vt100` 0.16, while this crate uses the
//! workspace's `vt100` 0.18. A private adapter translates the 0.18 screen to
//! the traits expected by `tui-term`, so the public API always exposes the
//! workspace version. The `vt100`, `tui_term`, and `portable_pty` crates are
//! re-exported to make version mismatches easy to avoid.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod pty;
mod widget;

pub use error::{BoxError, PtyError};
pub use pty::PtySession;
pub use widget::{EmbeddedTerminal, TerminalCursor, TerminalState};

pub use portable_pty;
pub use portable_pty::{CommandBuilder, ExitStatus, PtySize};
pub use tui_term;
pub use vt100;
