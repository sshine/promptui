//! Environment detection matrix tests.

use promptui_terminal::{Capabilities, EnvSnapshot, Multiplexer, detect_from_env_map};

fn detect(pairs: &[(&str, &str)]) -> Capabilities {
    let env = EnvSnapshot::from_pairs(pairs.iter().copied());
    detect_from_env_map(&env)
}

#[test]
fn colorterm_truecolor_and_color() {
    let caps = detect(&[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")]);
    assert!(caps.color);
    assert!(caps.truecolor);
    assert!(!caps.no_color);
    assert_eq!(caps.multiplexer, Multiplexer::None);
}

#[test]
fn colorterm_24bit_is_truecolor() {
    let caps = detect(&[("TERM", "xterm"), ("COLORTERM", "24bit")]);
    assert!(caps.truecolor);
}

#[test]
fn no_color_disables_color_not_capability() {
    let caps = detect(&[
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("NO_COLOR", "1"),
    ]);
    assert!(caps.no_color);
    assert!(!caps.color);
    assert!(
        caps.truecolor,
        "NO_COLOR is policy, not an absence of color support"
    );
}

#[test]
fn empty_no_color_does_not_disable_color() {
    let caps = detect(&[("TERM", "xterm-256color"), ("NO_COLOR", "")]);
    assert!(!caps.no_color);
    assert!(caps.color);
}

#[test]
fn clicolor_controls_color() {
    let forced = detect(&[("TERM", "dumb"), ("CLICOLOR_FORCE", "1")]);
    assert!(forced.color);
    let disabled = detect(&[("TERM", "xterm-256color"), ("CLICOLOR", "0")]);
    assert!(!disabled.color);
    let forced_over_no_color = detect(&[
        ("TERM", "xterm-256color"),
        ("NO_COLOR", "1"),
        ("CLICOLOR_FORCE", "1"),
    ]);
    assert!(forced_over_no_color.color);
}

#[test]
fn known_terminal_names() {
    let kitty = detect(&[("TERM", "xterm-kitty")]);
    assert_eq!(kitty.terminal.name, "kitty");
    assert!(kitty.truecolor);
    assert!(kitty.hyperlinks);
    assert!(kitty.synchronized_output);
    assert!(kitty.kitty_keyboard);
    assert!(kitty.kitty_graphics);
    assert!(!kitty.sixel, "kitty does not implement Sixel");
    assert!(kitty.notifications);

    let ghostty = detect(&[("TERM", "xterm-ghostty")]);
    assert_eq!(ghostty.terminal.name, "ghostty");
    assert!(ghostty.truecolor);
    assert!(ghostty.kitty_keyboard);
    assert!(ghostty.kitty_graphics);

    let foot = detect(&[("TERM", "foot")]);
    assert!(foot.truecolor);
    assert!(foot.hyperlinks);
    assert!(foot.sixel);
    assert!(foot.notifications);

    let wezterm = detect(&[("TERM", "wezterm")]);
    assert!(wezterm.truecolor);
    assert!(wezterm.hyperlinks);
    assert!(wezterm.sixel);
    assert!(wezterm.iterm2_images);
}

#[test]
fn tom_and_environment_details() {
    let caps = detect(&[
        ("TERM_PROGRAM", "iTerm.app"),
        ("TERM_PROGRAM_VERSION", "3.5.0"),
        ("ITERM_SESSION_ID", "w0t0p0"),
    ]);
    assert_eq!(caps.terminal.name, "iTerm.app");
    assert_eq!(caps.terminal.version, "3.5.0");
    assert!(!caps.terminal.from_xtversion);
    assert!(caps.iterm2_images);
    assert!(caps.notifications);
    assert!(caps.truecolor);
    assert!(caps.hyperlinks);
}

#[test]
fn vscode_disables_kitty_protocols() {
    let caps = detect(&[("TERM_PROGRAM", "vscode"), ("TERM", "xterm-256color")]);
    assert!(caps.truecolor);
    assert!(caps.hyperlinks);
    assert!(!caps.kitty_keyboard);
    assert!(!caps.kitty_graphics);
}

#[test]
fn vte_versions_gate_features() {
    let old = detect(&[("TERM", "xterm-256color"), ("VTE_VERSION", "3000")]);
    assert!(!old.hyperlinks);
    assert!(!old.truecolor);

    let new = detect(&[("TERM", "xterm-256color"), ("VTE_VERSION", "5202")]);
    assert!(new.hyperlinks);
    assert!(new.truecolor);

    let sync = detect(&[("TERM", "xterm-256color"), ("VTE_VERSION", "6800")]);
    assert!(sync.synchronized_output);
}

#[test]
fn windows_terminal_detection() {
    let caps = detect(&[("TERM", "xterm-256color"), ("WT_SESSION", "1234")]);
    assert_eq!(caps.terminal.name, "Windows Terminal");
    assert!(caps.truecolor);
    assert!(caps.hyperlinks);
    assert!(caps.sixel);
    assert!(caps.notifications);
    assert!(caps.osc52);
}

#[test]
fn wt_session_needs_xterm_compatible_term_for_hyperlinks() {
    let caps = detect(&[("TERM", "tmux-256color"), ("WT_SESSION", "1234")]);
    assert!(caps.truecolor);
    assert!(
        !caps.hyperlinks,
        "tmux-256color is not a WT endpoint by itself"
    );
}

#[test]
fn force_hyperlink_overrides_heuristics() {
    let forced = detect(&[("TERM", "xterm-256color"), ("FORCE_HYPERLINK", "1")]);
    assert!(forced.hyperlinks);

    let disabled = detect(&[("TERM", "xterm-kitty"), ("FORCE_HYPERLINK", "0")]);
    assert!(!disabled.hyperlinks);

    let disabled_word = detect(&[("TERM", "xterm-kitty"), ("FORCE_HYPERLINK", "false")]);
    assert!(!disabled_word.hyperlinks);

    let off = detect(&[("TERM", "xterm-kitty"), ("FORCE_HYPERLINK", "off")]);
    assert!(!off.hyperlinks);

    let forced_in_dumb = detect(&[("TERM", "dumb"), ("FORCE_HYPERLINK", "1")]);
    assert!(forced_in_dumb.hyperlinks);
}

#[test]
fn term_dumb_disables_everything_but_force() {
    let caps = detect(&[("TERM", "dumb")]);
    assert!(!caps.color);
    assert!(!caps.truecolor);
    assert!(!caps.hyperlinks);
    assert!(!caps.kitty_keyboard);
    assert!(!caps.bracketed_paste);
}

#[test]
fn multiplexer_detection() {
    assert_eq!(
        detect(&[("TERM", "screen-256color"), ("STY", "1.pts-0.host")]).multiplexer,
        Multiplexer::Screen
    );
    assert_eq!(
        detect(&[
            ("TERM", "tmux-256color"),
            ("TMUX", "/tmp/tmux-1000/default,1,0")
        ])
        .multiplexer,
        Multiplexer::Tmux
    );
    assert_eq!(
        detect(&[("TERM", "xterm-256color"), ("ZELLIJ_SESSION_NAME", "work")]).multiplexer,
        Multiplexer::Zellij
    );
    assert_eq!(
        detect(&[("TERM_PROGRAM", "tmux"), ("TERM", "xterm-256color")]).multiplexer,
        Multiplexer::Tmux
    );
    assert_eq!(
        detect(&[("TERM", "screen-256color")]).multiplexer,
        Multiplexer::Screen
    );
}

#[test]
fn screen_is_conservative() {
    let caps = detect(&[
        ("TERM", "screen-256color"),
        ("STY", "1.pts-0.host"),
        ("COLORTERM", "truecolor"),
    ]);
    assert!(caps.color);
    assert!(!caps.truecolor, "Screen drops truecolor unless configured");
    assert!(!caps.hyperlinks);
    assert!(!caps.synchronized_output);
    assert!(!caps.kitty_keyboard);
    assert!(!caps.kitty_graphics);
    assert!(!caps.sixel);
    assert!(caps.osc52);
}

#[test]
fn tmux_keeps_host_capabilities() {
    let caps = detect(&[
        ("TERM", "tmux-256color"),
        ("TMUX", "1"),
        ("TERM_PROGRAM", "WezTerm"),
        ("COLORTERM", "truecolor"),
    ]);
    assert_eq!(caps.multiplexer, Multiplexer::Tmux);
    assert!(caps.truecolor);
    assert!(caps.hyperlinks);
    assert!(caps.kitty_keyboard);
    assert!(
        !caps.kitty_graphics,
        "tmux graphics replies cannot describe the outer terminal"
    );
    assert!(!caps.iterm2_images);
}

#[test]
fn zellij_uses_multiplexer_identity() {
    let caps = detect(&[
        ("TERM", "xterm-256color"),
        ("TERM_PROGRAM", "ghostty"),
        ("ZELLIJ_SESSION_NAME", "work"),
    ]);
    assert_eq!(caps.multiplexer, Multiplexer::Zellij);
    assert_eq!(caps.terminal.name, "Zellij");
}

#[test]
fn remote_and_ci_detection() {
    let remote = detect(&[
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("SSH_CONNECTION", "1.2.3.4 1234 5.6.7.8 22"),
    ]);
    assert!(remote.remote);
    assert!(remote.truecolor);

    let mosh = detect(&[("MOSH_CONNECTION", "1 2 3 4")]);
    assert!(mosh.remote);

    let ci = detect(&[("CI", "true")]);
    assert!(ci.ci);
    assert!(ci.color);

    let not_ci = detect(&[("CI", "false")]);
    assert!(!not_ci.ci);
}

#[test]
fn term_features_bitmap() {
    let caps = detect(&[("TERM", "xterm-256color"), ("TERM_FEATURES", "T24SySxHNo")]);
    assert!(caps.truecolor);
    assert!(caps.synchronized_output);
    assert!(caps.sixel);
    assert!(caps.hyperlinks);
    assert!(caps.notifications);
}

#[test]
fn konsole_and_alacritty_hints() {
    let konsole = detect(&[("TERM", "xterm-256color"), ("KONSOLE_VERSION", "22.04")]);
    assert_eq!(konsole.terminal.name, "Konsole");
    assert!(konsole.truecolor);
    assert!(konsole.hyperlinks);
    assert!(konsole.kitty_keyboard);
    assert!(konsole.kitty_graphics);
    assert!(konsole.sixel);
    assert!(konsole.synchronized_output);

    let alacritty = detect(&[("TERM", "alacritty"), ("ALACRITTY_WINDOW_ID", "1")]);
    assert_eq!(alacritty.terminal.name, "Alacritty");
    assert!(alacritty.truecolor);
    assert!(alacritty.hyperlinks);
    assert!(alacritty.synchronized_output);
}

#[test]
fn generic_terminals_are_conservative() {
    let caps = detect(&[("TERM", "xterm-256color")]);
    assert!(caps.color);
    assert!(!caps.truecolor);
    assert!(!caps.hyperlinks);
    assert!(!caps.iterm2_images);
    assert!(caps.bracketed_paste);
    assert!(caps.focus_reporting);
}
