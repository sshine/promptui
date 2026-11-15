//! Terminal capability detection and OSC helpers for promptui.
//!
//! This crate is **app-driven**: it encodes and parses terminal capability
//! queries and OSC messages, but the caller owns all terminal I/O. That keeps
//! it usable from a full-screen TUI, a plain command, a test harness, or an
//! embedded terminal without assuming a particular event loop.
//!
//! # Pipeline
//!
//! 1. Start with [`detect_from_env`] for conservative environment heuristics.
//! 2. Write [`queries`] to the terminal.
//! 3. Feed terminal response bytes to [`Parser::push_into`], which updates
//!    [`Capabilities`] and returns parsed [`Event`]s. If replies share a stream
//!    with user keys, demultiplex them before parsing; the parser consumes
//!    complete control sequences, including ones it does not recognize.
//! 4. Use the [`osc`] helpers to encode OSC 8 links, notifications,
//!    program status, pointer shapes, theme queries, clipboard writes, and
//!    iTerm2 images.
//!
//! ```
//! use promptui_terminal::{Capabilities, Parser, detect_from_env, queries};
//!
//! let mut capabilities = detect_from_env();
//! let probe = queries();
//! // The application writes `probe` to its output stream.
//! assert!(probe.starts_with(b"\x1b[>0q"));
//!
//! // Later, incoming bytes may be split arbitrarily.
//! let mut parser = Parser::new();
//! parser.push_into(b"\x1b]11;rgb:0000/0000/0000\x1b", &mut capabilities);
//! parser.push_into(b"\\", &mut capabilities);
//! assert_eq!(capabilities.theme, promptui_terminal::ThemeMode::Dark);
//! ```
//!
//! # Safety
//!
//! Terminal control sequences are injection-sensitive. Link targets and
//! identifiers reject control characters; notification and status text
//! replaces them with spaces. The parser is bounded, tolerates split
//! sequences and arbitrary input, and never panics on malformed bytes.
//!
//! # Choosing features without probing
//!
//! [`detect_from_env`] covers `COLORTERM`, `TERM`, `TERM_PROGRAM`,
//! `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `FORCE_HYPERLINK`, `WT_SESSION`,
//! `VTE_VERSION`, `TMUX`, `STY`, Zellij variables, SSH/mosh variables, `CI`,
//! `TERM_FEATURES`, and the common terminal-family hints. Probes are still the
//! source of truth for colors, theme, synchronized output, and exact protocol
//! support.

#![warn(missing_docs)]

mod base64;
pub mod capabilities;
pub mod color;
pub mod env;
pub mod osc;
pub mod parser;
pub mod probe;

pub use capabilities::{Capabilities, Multiplexer, TerminalInfo};
pub use color::{Rgb, ThemeMode};
pub use env::{EnvSnapshot, detect_from_env, detect_from_env_map};
pub use osc::{
    ClipboardTarget, Iterm2Image, Notification, NotificationProtocol, PointerShape, ProgramKind,
    ProgramState, ProgramStatus, clipboard_clear, clipboard_copy, hyperlink, hyperlink_with_id,
    iterm2_image, notify_osc9, notify_osc99, notify_osc777, pointer_style, wrap_hyperlink,
};
pub use parser::{ClipboardEvent, DecrpmStatus, Event, NotificationEvent, Parser, TermcapReply};
pub use probe::{
    DA1, DECRQM_1004, DECRQM_2004, DECRQM_2026, DECRQM_2027, DECRQM_2031, KITTY_GRAPHICS_QUERY,
    KITTY_KEYBOARD_QUERY, OSC10_QUERY, OSC11_QUERY, PROGRAM_STATUS_QUERY, ProbeOptions,
    XTGETTCAP_MS, XTGETTCAP_RGB, XTGETTCAP_TC, XTVERSION, probe, queries, queries_for_env,
    queries_with,
};
