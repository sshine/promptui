//! The terminal capability snapshot and terminal identity types.

use crate::color::{Rgb, ThemeMode};
use crate::parser::Event;

/// A terminal multiplexer detected between the application and the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Multiplexer {
    /// No multiplexer was detected.
    #[default]
    None,
    /// tmux.
    Tmux,
    /// Zellij.
    Zellij,
    /// GNU Screen.
    Screen,
    /// A multiplexer was detected but could not be identified.
    Unknown,
}

impl Multiplexer {
    /// Returns `true` for any multiplexer other than [`Multiplexer::None`].
    pub const fn is_some(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Returns a short human-readable name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Tmux => "tmux",
            Self::Zellij => "zellij",
            Self::Screen => "screen",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for Multiplexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The terminal's name and version.
///
/// Values are first inferred from environment variables. A successful
/// `XTVERSION` response replaces them and sets [`TerminalInfo::from_xtversion`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TerminalInfo {
    /// Terminal name, for example `kitty`, `ghostty`, or `iTerm2`.
    pub name: String,
    /// Terminal version, when known.
    pub version: String,
    /// Whether [`name`](Self::name) and [`version`](Self::version) came from
    /// an `XTVERSION` response rather than the environment.
    pub from_xtversion: bool,
}

impl TerminalInfo {
    /// Creates terminal information.
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            from_xtversion: false,
        }
    }

    /// Returns `true` when a terminal name is known.
    pub fn is_known(&self) -> bool {
        !self.name.is_empty()
    }
}

/// A snapshot of what the terminal is believed to support.
///
/// Every boolean starts `false` and every optional value starts `None`.
/// Environment detection ([`detect_from_env`](crate::detect_from_env)) fills
/// in conservative heuristics; app-driven probes refine the snapshot through
/// [`Parser`](crate::Parser) and [`Capabilities::apply`].
///
/// ```
/// use promptui_terminal::{Capabilities, Multiplexer};
///
/// let caps = Capabilities::default();
/// assert!(!caps.truecolor);
/// assert_eq!(caps.multiplexer, Multiplexer::None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// 24-bit RGB color output is available.
    pub truecolor: bool,
    /// ANSI color output should be used (false when `NO_COLOR` is set or
    /// `TERM=dumb`).
    pub color: bool,
    /// OSC 8 hyperlinks are supported.
    pub hyperlinks: bool,
    /// DEC mode 2026 synchronized output is supported.
    pub synchronized_output: bool,
    /// The Kitty keyboard protocol is supported.
    pub kitty_keyboard: bool,
    /// The Kitty graphics protocol is supported.
    pub kitty_graphics: bool,
    /// Sixel graphics are supported.
    pub sixel: bool,
    /// iTerm2's `OSC 1337;File` inline images are supported.
    pub iterm2_images: bool,
    /// Focus reporting (DEC mode 1004) is supported.
    pub focus_reporting: bool,
    /// Bracketed paste (DEC mode 2004) is supported.
    pub bracketed_paste: bool,
    /// OSC 52 clipboard writes are supported.
    pub osc52: bool,
    /// A terminal notification protocol is available.
    pub notifications: bool,
    /// The terminal understands OSC 7501 program status reports.
    pub program_status: bool,
    /// DEC mode 2027 grapheme cluster processing is available.
    pub grapheme_clusters: bool,
    /// DEC mode 2031 color-scheme update reports are available.
    pub color_scheme_updates: bool,
    /// The terminal answered a DA1 request.
    pub da1: bool,
    /// The terminal theme, when detected.
    pub theme: ThemeMode,
    /// The default foreground color, when queried.
    pub foreground: Option<Rgb>,
    /// The default background color, when queried.
    pub background: Option<Rgb>,
    /// Terminal name and version.
    pub terminal: TerminalInfo,
    /// Detected multiplexer.
    pub multiplexer: Multiplexer,
    /// The session appears to be remote (SSH, mosh, or a remote stream).
    pub remote: bool,
    /// A CI environment was detected.
    pub ci: bool,
    /// `NO_COLOR` was set to a non-empty value.
    pub no_color: bool,
}

impl Capabilities {
    /// Creates an empty capability snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a parsed terminal response to this snapshot.
    ///
    /// Unknown events are ignored. This is also called automatically by
    /// [`Parser::push_into`](crate::Parser::push_into).
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Da1 { .. } => self.da1 = true,
            Event::XtVersion { name, version } => {
                self.terminal.name = name.clone();
                self.terminal.version = version.clone();
                self.terminal.from_xtversion = true;
                crate::env::apply_terminal_profile(self, name, version);
            }
            Event::XtGetTcap(reply) => {
                if reply.supported {
                    if reply.name.eq_ignore_ascii_case("RGB")
                        || reply.name.eq_ignore_ascii_case("Tc")
                    {
                        self.truecolor = true;
                    } else if reply.name.eq_ignore_ascii_case("Ms") {
                        self.osc52 = true;
                    }
                }
            }
            Event::Decrpm { mode, status } => {
                let supported = status.is_supported();
                match mode {
                    1004 => self.focus_reporting = supported,
                    2004 => self.bracketed_paste = supported,
                    2026 => self.synchronized_output = supported,
                    2027 => self.grapheme_clusters = supported,
                    2031 => self.color_scheme_updates = supported,
                    _ => {}
                }
            }
            Event::ThemeColor { slot, color } => {
                match slot {
                    crate::osc::ThemeColorSlot::Foreground => self.foreground = Some(*color),
                    crate::osc::ThemeColorSlot::Background => self.background = Some(*color),
                    crate::osc::ThemeColorSlot::Cursor => {}
                }
                self.theme = ThemeMode::infer(self.foreground, self.background);
            }
            Event::KittyKeyboard { .. } => self.kitty_keyboard = true,
            Event::KittyGraphics { .. } => self.kitty_graphics = true,
            Event::ProgramStatusSupport { .. } | Event::ProgramStatus(_) => {
                self.program_status = true;
            }
            Event::Clipboard(_) => self.osc52 = true,
            Event::Iterm2Capabilities { notifications } => {
                if *notifications {
                    self.notifications = true;
                }
            }
            Event::Iterm2Image { .. } => self.iterm2_images = true,
            Event::NotificationQuery { .. } => self.notifications = true,
            Event::Hyperlink { .. } | Event::Notification(_) | Event::PointerShape(_) => {}
        }
    }
}
