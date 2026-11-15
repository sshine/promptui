//! App-driven capability queries.
//!
//! This crate never opens a terminal or writes to one. The application writes
//! the bytes returned by [`queries`] to its output stream and feeds the
//! terminal's replies to [`Parser`](crate::Parser). The trailing DA1 request
//! acts as a sentinel: terminals answer requests in order, so the DA1 reply
//! tells the application that every earlier query has been answered or
//! ignored.

use crate::capabilities::Multiplexer;
use crate::env::EnvSnapshot;

/// Primary device attributes (DA1). Also used as the end-of-probes sentinel.
pub const DA1: &str = "\x1b[c";
/// XTVERSION terminal name/version query.
pub const XTVERSION: &str = "\x1b[>0q";
/// XTGETTCAP request for the `RGB` terminfo capability (truecolor).
pub const XTGETTCAP_RGB: &str = "\x1bP+q524742\x1b\\";
/// XTGETTCAP request for the `Tc` terminfo capability (truecolor).
pub const XTGETTCAP_TC: &str = "\x1bP+q5463\x1b\\";
/// XTGETTCAP request for the `Ms` terminfo capability (OSC 52 clipboard).
pub const XTGETTCAP_MS: &str = "\x1bP+q4d73\x1b\\";
/// OSC 10 foreground color query.
pub const OSC10_QUERY: &str = "\x1b]10;?\x1b\\";
/// OSC 11 background color query.
pub const OSC11_QUERY: &str = "\x1b]11;?\x1b\\";
/// DECRQM request for mode 2026 (synchronized output).
pub const DECRQM_2026: &str = "\x1b[?2026$p";
/// DECRQM request for mode 2027 (grapheme clusters).
pub const DECRQM_2027: &str = "\x1b[?2027$p";
/// DECRQM request for mode 1004 (focus reporting).
pub const DECRQM_1004: &str = "\x1b[?1004$p";
/// DECRQM request for mode 2004 (bracketed paste).
pub const DECRQM_2004: &str = "\x1b[?2004$p";
/// DECRQM request for mode 2031 (color-scheme updates).
pub const DECRQM_2031: &str = "\x1b[?2031$p";
/// Kitty keyboard protocol query.
pub const KITTY_KEYBOARD_QUERY: &str = "\x1b[?u";
/// Kitty graphics protocol query that asks for an invalid 0x0 image.
///
/// A supporting terminal answers with an OK or a protocol error; either reply
/// proves that the protocol is implemented.
pub const KITTY_GRAPHICS_QUERY: &str = "\x1b_Gi=31337,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";
/// OSC 7501 program status query.
pub const PROGRAM_STATUS_QUERY: &str = crate::osc::PROGRAM_STATUS_QUERY;

/// Options controlling which capability queries are emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeOptions {
    /// Include XTGETTCAP truecolor and clipboard queries.
    pub terminfo: bool,
    /// Include OSC 10 and OSC 11 color queries.
    pub theme: bool,
    /// Include DECRQM requests for focus, bracketed paste, sync, and mode 2031.
    pub modes: bool,
    /// Include the Kitty keyboard query.
    pub kitty_keyboard: bool,
    /// Include the Kitty graphics query.
    pub kitty_graphics: bool,
    /// Include the OSC 7501 program status query.
    pub program_status: bool,
    /// Append DA1 as a sentinel after every other query.
    pub sentinel: bool,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            terminfo: true,
            theme: true,
            modes: true,
            kitty_keyboard: true,
            kitty_graphics: true,
            program_status: true,
            sentinel: true,
        }
    }
}

impl ProbeOptions {
    /// Creates the full default probe set.
    pub const fn new() -> Self {
        Self {
            terminfo: true,
            theme: true,
            modes: true,
            kitty_keyboard: true,
            kitty_graphics: true,
            program_status: true,
            sentinel: true,
        }
    }

    /// Disables XTGETTCAP queries.
    pub const fn without_terminfo(mut self) -> Self {
        self.terminfo = false;
        self
    }

    /// Disables theme color queries.
    pub const fn without_theme(mut self) -> Self {
        self.theme = false;
        self
    }

    /// Disables mode queries.
    pub const fn without_modes(mut self) -> Self {
        self.modes = false;
        self
    }

    /// Disables Kitty protocol queries.
    pub const fn without_kitty(mut self) -> Self {
        self.kitty_keyboard = false;
        self.kitty_graphics = false;
        self
    }

    /// Disables the trailing DA1 sentinel.
    pub const fn without_sentinel(mut self) -> Self {
        self.sentinel = false;
        self
    }
}

/// Returns the full capability probe, as bytes to write to the terminal.
///
/// The order is significant: name/version first, then terminfo capabilities,
/// colors, mode state, Kitty protocols, program status, and finally DA1.
///
/// ```
/// use promptui_terminal::{DA1, XTVERSION, queries};
///
/// let bytes = queries();
/// assert!(bytes.starts_with(XTVERSION.as_bytes()));
/// assert!(bytes.ends_with(DA1.as_bytes()));
/// ```
pub fn queries() -> Vec<u8> {
    queries_with(ProbeOptions::default())
}

/// Returns the full capability probe.
///
/// This is an alias for [`queries`] that emphasizes the app-driven probe
/// operation.
pub fn probe() -> Vec<u8> {
    queries()
}

/// Returns a capability probe using explicit options.
pub fn queries_with(options: ProbeOptions) -> Vec<u8> {
    let mut output = String::new();
    output.push_str(XTVERSION);
    if options.terminfo {
        output.push_str(XTGETTCAP_RGB);
        output.push_str(XTGETTCAP_TC);
        output.push_str(XTGETTCAP_MS);
    }
    if options.theme {
        output.push_str(OSC10_QUERY);
        output.push_str(OSC11_QUERY);
    }
    if options.modes {
        output.push_str(DECRQM_2026);
        output.push_str(DECRQM_2027);
        output.push_str(DECRQM_1004);
        output.push_str(DECRQM_2004);
        output.push_str(DECRQM_2031);
    }
    if options.kitty_keyboard {
        output.push_str(KITTY_KEYBOARD_QUERY);
    }
    if options.kitty_graphics {
        output.push_str(KITTY_GRAPHICS_QUERY);
    }
    if options.program_status {
        output.push_str(PROGRAM_STATUS_QUERY);
    }
    if options.sentinel {
        output.push_str(DA1);
    }
    output.into_bytes()
}

/// Returns a probe adjusted for the current environment.
///
/// GNU Screen does not reliably forward OSC color or graphics queries, and it
/// prints the body of an unsupported DCS sequence as text. Queries that Screen
/// would mishandle are omitted. tmux answers the queries it implements, so it
/// receives the normal probe except for graphics, whose replies cannot
/// describe the outer terminal.
///
/// ```
/// use promptui_terminal::{EnvSnapshot, queries_for_env};
///
/// let env = EnvSnapshot::from_pairs([("TERM", "screen-256color"), ("STY", "123.pts-0.host")]);
/// let Ok(probe) = String::from_utf8(queries_for_env(&env)) else { return };
/// assert!(!probe.contains("\x1b]11;?"));
/// ```
pub fn queries_for_env(env: &EnvSnapshot) -> Vec<u8> {
    let caps = crate::detect_from_env_map(env);
    let inside_screen = caps.multiplexer == Multiplexer::Screen;
    let options = ProbeOptions {
        terminfo: !inside_screen,
        theme: !inside_screen,
        modes: !inside_screen,
        kitty_keyboard: !inside_screen,
        kitty_graphics: !inside_screen && caps.multiplexer != Multiplexer::Tmux,
        program_status: !inside_screen,
        sentinel: true,
    };
    queries_with(options)
}
