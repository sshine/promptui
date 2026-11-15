//! Environment-driven terminal detection.
//!
//! Detection is deliberately heuristic and conservative. It never sends
//! escape sequences; use [`queries`](crate::queries) and
//! [`Parser`](crate::Parser) to confirm or refine the result.

use std::collections::BTreeMap;
use std::ffi::OsString;

use crate::capabilities::{Capabilities, Multiplexer, TerminalInfo};

/// An immutable snapshot of environment variables.
///
/// Using a snapshot makes detection deterministic and testable without
/// mutating the process environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvSnapshot {
    vars: BTreeMap<String, String>,
}

impl EnvSnapshot {
    /// Creates an empty snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures the current process environment.
    ///
    /// Variables whose names or values are not valid UTF-8 are ignored.
    pub fn from_current() -> Self {
        std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .collect()
    }

    /// Creates a snapshot from key/value pairs.
    ///
    /// ```
    /// use promptui_terminal::EnvSnapshot;
    ///
    /// let env = EnvSnapshot::from_pairs([("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")]);
    /// assert_eq!(env.get("TERM"), Some("xterm-kitty"));
    /// ```
    pub fn from_pairs<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            vars: pairs
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        }
    }

    /// Returns the value of a variable.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars.get(key).map(String::as_str)
    }

    /// Returns a variable's value, or an empty string when it is unset.
    pub fn get_or_empty(&self, key: &str) -> &str {
        self.get(key).unwrap_or("")
    }

    /// Returns `true` when a variable is present, even if its value is empty.
    pub fn contains(&self, key: &str) -> bool {
        self.vars.contains_key(key)
    }

    /// Inserts or replaces a variable.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<OsString>) {
        self.vars
            .insert(key.into(), value.into().to_string_lossy().into_owned());
    }

    /// Removes a variable.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        self.vars.remove(key)
    }
}

impl FromIterator<(String, String)> for EnvSnapshot {
    fn from_iter<T: IntoIterator<Item = (String, String)>>(iter: T) -> Self {
        Self {
            vars: iter.into_iter().collect(),
        }
    }
}

/// Detects terminal capabilities from the current process environment.
///
/// ```
/// let caps = promptui_terminal::detect_from_env();
/// println!("{} ({}), multiplexer={}", caps.terminal.name, caps.terminal.version, caps.multiplexer);
/// ```
pub fn detect_from_env() -> Capabilities {
    detect_from_env_map(&EnvSnapshot::from_current())
}

/// Detects terminal capabilities from a captured environment snapshot.
///
/// This is the testable form of [`detect_from_env`].
///
/// ```
/// use promptui_terminal::{detect_from_env_map, EnvSnapshot};
///
/// let env = EnvSnapshot::from_pairs([("TERM", "xterm-kitty"), ("TERM_PROGRAM", "kitty")]);
/// let caps = detect_from_env_map(&env);
/// assert!(caps.truecolor);
/// assert!(caps.hyperlinks);
/// ```
pub fn detect_from_env_map(env: &EnvSnapshot) -> Capabilities {
    let term = env.get_or_empty("TERM");
    let term_lower = term.to_ascii_lowercase();
    let program = env.get_or_empty("TERM_PROGRAM");
    let program_lower = program.to_ascii_lowercase();
    let program_version = env.get_or_empty("TERM_PROGRAM_VERSION");
    let colorterm = env.get_or_empty("COLORTERM");
    let colorterm_lower = colorterm.to_ascii_lowercase();
    let term_features = env.get_or_empty("TERM_FEATURES");

    let multiplexer = detect_multiplexer(env, term);
    let screen = multiplexer == Multiplexer::Screen;
    let dumb = term.eq_ignore_ascii_case("dumb");
    let no_color = env.get("NO_COLOR").is_some_and(|value| !value.is_empty());
    let clicolor_force = env
        .get("CLICOLOR_FORCE")
        .is_some_and(|value| !value.is_empty() && value != "0");
    let clicolor_disabled = env.get("CLICOLOR").is_some_and(|value| value == "0");
    let ci = env.get("CI").is_some_and(|value| {
        !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
    });
    let remote = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "MOSH_CONNECTION"]
        .iter()
        .any(|key| env.contains(key));

    let terminal = terminal_info(env, term, program, program_version, multiplexer);

    let mut caps = Capabilities {
        color: clicolor_force
            || (!no_color
                && !clicolor_disabled
                && !dumb
                && (!term.is_empty()
                    || !program.is_empty()
                    || !colorterm.is_empty()
                    || env.contains("WT_SESSION")
                    || ci
                    || cfg!(windows))),
        no_color,
        ci,
        remote,
        multiplexer,
        terminal,
        ..Capabilities::default()
    };

    let force_hyperlink = env.get("FORCE_HYPERLINK").map(|value| {
        !value.is_empty()
            && value != "0"
            && !value.eq_ignore_ascii_case("false")
            && !value.eq_ignore_ascii_case("off")
    });

    if dumb {
        caps.hyperlinks = force_hyperlink.unwrap_or(false);
        return caps;
    }

    let vte_version = env
        .get("VTE_VERSION")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);

    let mut truecolor = colorterm_lower == "truecolor"
        || colorterm_lower == "24bit"
        || term_lower.contains("truecolor")
        || term_lower.ends_with("-direct")
        || env.contains("WT_SESSION")
        || vte_version >= 3600
        || term_features_bits(term_features, "T").is_some_and(|bits| bits >= 24)
        || program_lower == "iterm.app"
        || program_lower == "wezterm"
        || program_lower == "vscode"
        || program_lower == "ghostty"
        || program_lower == "warpterminal"
        || program_lower == "hyper"
        || program_lower == "zed"
        || program_lower == "contour"
        || program_lower == "rio"
        || term_lower.contains("xterm-kitty")
        || term_lower.contains("xterm-ghostty")
        || term_lower.contains("wezterm")
        || term_lower.contains("alacritty")
        || term_lower.contains("foot")
        || term_lower.contains("contour")
        || term_lower.contains("rioterm")
        || term_lower.contains("kitty")
        || term_lower.contains("konsole")
        || env.contains("KITTY_WINDOW_ID")
        || env.contains("WEZTERM_PANE")
        || env.contains("GHOSTTY_RESOURCES_DIR")
        || env.contains("ALACRITTY_WINDOW_ID")
        || env.contains("KONSOLE_VERSION");
    if screen {
        truecolor = false;
    }

    let inferred_hyperlinks = !screen
        && (env.contains("DOMTERM")
            || vte_version >= 5202
            || has_any(
                &program_lower,
                &[
                    "hyper",
                    "iterm.app",
                    "terminology",
                    "wezterm",
                    "vscode",
                    "ghostty",
                    "zed",
                    "warpterminal",
                    "mintty",
                    "contour",
                    "rio",
                    "tabby",
                ],
            )
            || has_any(
                &term_lower,
                &[
                    "xterm-kitty",
                    "alacritty",
                    "xterm-ghostty",
                    "wezterm",
                    "foot",
                    "contour",
                    "mintty",
                    "rio",
                ],
            )
            || colorterm_lower == "xfce4-terminal"
            || env.contains("KONSOLE_VERSION")
            || env.contains("LC_TERMINAL")
            || (env.contains("WT_SESSION")
                && (term.is_empty() || term_lower.starts_with("xterm")))
            || term_features_has(term_features, "H"));
    let hyperlinks = force_hyperlink.unwrap_or(inferred_hyperlinks);
    let synchronized_output = !screen
        && (vte_version >= 6800
            || term_features_has(term_features, "Sy")
            || env.contains("WT_SESSION")
            || env.contains("KONSOLE_VERSION")
            || has_any(
                &program_lower,
                &["ghostty", "wezterm", "kitty", "iterm.app", "zed"],
            )
            || has_any(
                &term_lower,
                &[
                    "xterm-kitty",
                    "xterm-ghostty",
                    "wezterm",
                    "foot",
                    "contour",
                    "alacritty",
                    "rio",
                ],
            ));
    let kitty_keyboard = !screen
        && program_lower != "vscode"
        && (env.contains("KITTY_WINDOW_ID")
            || env.contains("GHOSTTY_RESOURCES_DIR")
            || env.contains("WEZTERM_PANE")
            || env.contains("KONSOLE_VERSION")
            || has_any(&program_lower, &["kitty", "ghostty", "wezterm", "foot"])
            || has_any(
                &term_lower,
                &["xterm-kitty", "xterm-ghostty", "wezterm", "foot", "konsole"],
            ));
    let kitty_graphics = !screen
        && multiplexer != Multiplexer::Tmux
        && program_lower != "vscode"
        && (env.contains("KITTY_WINDOW_ID")
            || env.contains("GHOSTTY_RESOURCES_DIR")
            || env.contains("WEZTERM_PANE")
            || env.contains("KONSOLE_VERSION")
            || has_any(&program_lower, &["kitty", "ghostty", "wezterm", "konsole"])
            || has_any(&term_lower, &["xterm-kitty", "xterm-ghostty", "wezterm"]));
    let sixel = !screen
        && multiplexer != Multiplexer::Tmux
        && (term_features_has(term_features, "Sx")
            || env.contains("WT_SESSION")
            || (term_lower.contains("xterm")
                && !term_lower.contains("kitty")
                && !term_lower.contains("ghostty"))
            || has_any(
                &term_lower,
                &[
                    "foot", "wezterm", "contour", "mintty", "sixel", "konsole", "rio",
                ],
            ));
    let iterm2_images = !multiplexer.is_some()
        && (program_lower == "iterm.app"
            || env.contains("ITERM_SESSION_ID")
            || env
                .get("LC_TERMINAL")
                .is_some_and(|value| value.eq_ignore_ascii_case("iTerm2"))
            || program_lower == "wezterm"
            || term_lower.contains("wezterm"));
    let focus_reporting = !dumb
        && (!term.is_empty() || !program.is_empty() || multiplexer.is_some() || cfg!(windows));
    let bracketed_paste = !dumb;
    let osc52 = !dumb
        && (multiplexer.is_some()
            || env.contains("WT_SESSION")
            || has_any(
                &program_lower,
                &["iterm.app", "vscode", "ghostty", "wezterm", "kitty"],
            )
            || has_any(
                &term_lower,
                &[
                    "xterm",
                    "256color",
                    "kitty",
                    "wezterm",
                    "alacritty",
                    "foot",
                    "contour",
                    "rio",
                    "ghostty",
                    "konsole",
                    "mintty",
                ],
            ));
    let notifications = !screen
        && (has_any(
            &program_lower,
            &["iterm.app", "apple_terminal", "ghostty", "wezterm", "kitty"],
        ) || has_any(
            &term_lower,
            &[
                "xterm-kitty",
                "xterm-ghostty",
                "wezterm",
                "foot",
                "vte",
                "gnome",
                "tilix",
                "terminator",
                "xfce",
                "rxvt",
                "contour",
            ],
        ) || env.contains("WT_SESSION")
            || term_features_has(term_features, "No"));

    caps.truecolor = truecolor;
    caps.hyperlinks = hyperlinks;
    caps.synchronized_output = synchronized_output;
    caps.kitty_keyboard = kitty_keyboard;
    caps.kitty_graphics = kitty_graphics;
    caps.sixel = sixel;
    caps.iterm2_images = iterm2_images;
    caps.focus_reporting = focus_reporting;
    caps.bracketed_paste = bracketed_paste;
    caps.osc52 = osc52;
    caps.notifications = notifications;
    caps
}

fn detect_multiplexer(env: &EnvSnapshot, term: &str) -> Multiplexer {
    let term_lower = term.to_ascii_lowercase();
    let program = env.get_or_empty("TERM_PROGRAM");
    if env.contains("TMUX") || program == "tmux" || term_lower.starts_with("tmux") {
        Multiplexer::Tmux
    } else if env.contains("ZELLIJ")
        || env.contains("ZELLIJ_SESSION_NAME")
        || env.contains("ZELLIJ_PANE_ID")
    {
        Multiplexer::Zellij
    } else if env.contains("STY") || (term_lower.starts_with("screen") && !env.contains("TMUX")) {
        Multiplexer::Screen
    } else {
        Multiplexer::None
    }
}

fn terminal_info(
    env: &EnvSnapshot,
    term: &str,
    program: &str,
    program_version: &str,
    multiplexer: Multiplexer,
) -> TerminalInfo {
    if !program.is_empty() && multiplexer != Multiplexer::Zellij {
        return TerminalInfo::new(program, program_version);
    }
    let (name, version) = if env.contains("WT_SESSION") {
        ("Windows Terminal", "")
    } else if env.contains("KITTY_WINDOW_ID") || term.eq_ignore_ascii_case("xterm-kitty") {
        ("kitty", "")
    } else if env.contains("GHOSTTY_RESOURCES_DIR") || term.eq_ignore_ascii_case("xterm-ghostty") {
        ("ghostty", "")
    } else if env.contains("WEZTERM_PANE") {
        ("WezTerm", "")
    } else if env.contains("ALACRITTY_WINDOW_ID") || term.contains("alacritty") {
        ("Alacritty", "")
    } else if env.contains("ITERM_SESSION_ID") {
        ("iTerm2", "")
    } else if env.contains("KONSOLE_VERSION") {
        ("Konsole", "")
    } else if env.contains("ZELLIJ") || env.contains("ZELLIJ_SESSION_NAME") {
        ("Zellij", "")
    } else if multiplexer == Multiplexer::Tmux {
        ("tmux", "")
    } else if multiplexer == Multiplexer::Screen {
        ("screen", "")
    } else if !term.is_empty() {
        (term, "")
    } else {
        ("", "")
    };
    TerminalInfo::new(name, version)
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// Applies known-terminal heuristics after an `XTVERSION` response.
pub(crate) fn apply_terminal_profile(caps: &mut Capabilities, name: &str, version: &str) {
    let name = name.to_ascii_lowercase();
    if name == "tmux" {
        caps.multiplexer = Multiplexer::Tmux;
    } else if name == "zellij" {
        caps.multiplexer = Multiplexer::Zellij;
    } else if name == "screen" {
        caps.multiplexer = Multiplexer::Screen;
    }
    let _ = version;

    let common = |caps: &mut Capabilities| {
        caps.focus_reporting = true;
        caps.bracketed_paste = true;
    };

    if name.contains("kitty") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.kitty_keyboard = true;
        caps.kitty_graphics = true;
        caps.grapheme_clusters = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("ghostty") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.kitty_keyboard = true;
        caps.kitty_graphics = true;
        caps.sixel = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("wezterm") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.kitty_keyboard = true;
        caps.kitty_graphics = true;
        caps.sixel = true;
        caps.iterm2_images = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("foot") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.kitty_keyboard = true;
        caps.sixel = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("alacritty") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("contour") || name.contains("rio") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.sixel = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("iterm") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.iterm2_images = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("windows terminal") || name.contains("windows_terminal") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.sixel = true;
        caps.osc52 = true;
        caps.notifications = true;
        common(caps);
    } else if name.contains("konsole") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.kitty_keyboard = true;
        caps.kitty_graphics = true;
        caps.sixel = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("vscode") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.osc52 = true;
        caps.kitty_keyboard = false;
        caps.kitty_graphics = false;
        common(caps);
    } else if name.contains("zed") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("xterm") {
        caps.truecolor = true;
        caps.synchronized_output = true;
        caps.sixel = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("mintty") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.sixel = true;
        caps.osc52 = true;
        common(caps);
    } else if name.contains("tmux") {
        caps.truecolor = true;
        caps.hyperlinks = true;
        caps.synchronized_output = true;
        caps.osc52 = true;
        caps.focus_reporting = true;
        caps.bracketed_paste = true;
    } else if name.contains("screen") {
        caps.truecolor = false;
        caps.sixel = false;
        caps.kitty_graphics = false;
        caps.iterm2_images = false;
        caps.bracketed_paste = true;
    }
}

fn term_features_bits(features: &str, key: &str) -> Option<u32> {
    let mut index = 0;
    let bytes = features.as_bytes();
    while index < bytes.len() {
        if !bytes[index].is_ascii_alphanumeric() {
            break;
        }
        if !bytes[index].is_ascii_uppercase() {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_lowercase() {
            index += 1;
        }
        let code = &features[start..index];
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if code == key {
            if digits_start == index {
                return Some(0);
            }
            return features[digits_start..index].parse().ok();
        }
    }
    None
}

fn term_features_has(features: &str, key: &str) -> bool {
    let mut index = 0;
    let bytes = features.as_bytes();
    while index < bytes.len() {
        if !bytes[index].is_ascii_alphanumeric() {
            break;
        }
        if !bytes[index].is_ascii_uppercase() {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_lowercase() {
            index += 1;
        }
        if &features[start..index] == key {
            return true;
        }
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    false
}
