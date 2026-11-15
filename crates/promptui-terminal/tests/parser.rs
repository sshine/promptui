//! Probe byte encoding and incremental parser tests.

use promptui_terminal::osc::ThemeColorSlot;
use promptui_terminal::{
    Capabilities, DA1, DECRQM_1004, DECRQM_2004, DECRQM_2026, DECRQM_2027, DECRQM_2031,
    EnvSnapshot, Event, KITTY_GRAPHICS_QUERY, KITTY_KEYBOARD_QUERY, OSC10_QUERY, OSC11_QUERY,
    PROGRAM_STATUS_QUERY, Parser, ProbeOptions, Rgb, ThemeMode, XTGETTCAP_MS, XTGETTCAP_RGB,
    XTGETTCAP_TC, XTVERSION, queries, queries_for_env, queries_with,
};

#[test]
fn full_probe_has_exact_order_and_bytes() {
    let expected = [
        XTVERSION,
        XTGETTCAP_RGB,
        XTGETTCAP_TC,
        XTGETTCAP_MS,
        OSC10_QUERY,
        OSC11_QUERY,
        DECRQM_2026,
        DECRQM_2027,
        DECRQM_1004,
        DECRQM_2004,
        DECRQM_2031,
        KITTY_KEYBOARD_QUERY,
        KITTY_GRAPHICS_QUERY,
        PROGRAM_STATUS_QUERY,
        DA1,
    ]
    .concat();
    assert_eq!(queries(), expected.as_bytes());
    assert_eq!(promptui_terminal::probe(), expected.as_bytes());
}

#[test]
fn probe_options_select_queries() {
    let options = ProbeOptions::new()
        .without_terminfo()
        .without_theme()
        .without_modes()
        .without_kitty()
        .without_sentinel();
    let actual = String::from_utf8(queries_with(options)).unwrap_or_default();
    assert_eq!(actual, format!("{XTVERSION}{PROGRAM_STATUS_QUERY}"));
}

#[test]
fn screen_probe_omits_unsafe_queries() {
    let env = EnvSnapshot::from_pairs([("TERM", "screen-256color"), ("STY", "1.pts-0.host")]);
    let probe = String::from_utf8(queries_for_env(&env)).unwrap_or_default();
    assert_eq!(probe, format!("{XTVERSION}{DA1}"));
}

#[test]
fn tmux_probe_keeps_queries_but_omits_graphics() {
    let env = EnvSnapshot::from_pairs([("TERM", "tmux-256color"), ("TMUX", "1")]);
    let probe = String::from_utf8(queries_for_env(&env)).unwrap_or_default();
    assert!(probe.contains(OSC11_QUERY));
    assert!(probe.contains(KITTY_KEYBOARD_QUERY));
    assert!(!probe.contains(KITTY_GRAPHICS_QUERY));
    assert!(probe.ends_with(DA1));
}

#[test]
fn parses_every_reply_byte_by_byte() {
    let input = [
        b"\x1b]11;rgb:0000/0000/0000\x1b\\".as_slice(),
        b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\".as_slice(),
        b"\x1b[?2026;1$y".as_slice(),
        b"\x1b[?2027;2$y".as_slice(),
        b"\x1b[?1004;1$y".as_slice(),
        b"\x1b[?2004;2$y".as_slice(),
        b"\x1b[?2031;3$y".as_slice(),
        b"\x1b[?0u".as_slice(),
        b"\x1b_Gi=31337;OK\x1b\\".as_slice(),
        b"\x1bP>|kitty(0.40.1)\x1b\\".as_slice(),
        b"\x1bP1+r524742=74727565\x1b\\".as_slice(),
        b"\x1bP1+r4d73=31\x1b\\".as_slice(),
        b"\x1b]7501;?:states=idle,working:error\x1b\\".as_slice(),
        b"\x1b[?62;c".as_slice(),
    ]
    .concat();

    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();
    let mut events = Vec::new();
    for byte in input {
        events.extend(parser.push_into(&[byte], &mut capabilities));
    }

    assert_eq!(capabilities.background, Some(Rgb::new(0, 0, 0)));
    assert_eq!(capabilities.foreground, Some(Rgb::new(255, 255, 255)));
    assert_eq!(capabilities.theme, ThemeMode::Dark);
    assert!(capabilities.synchronized_output);
    assert!(capabilities.grapheme_clusters);
    assert!(capabilities.focus_reporting);
    assert!(capabilities.bracketed_paste);
    assert!(capabilities.color_scheme_updates);
    assert!(capabilities.kitty_keyboard);
    assert!(capabilities.kitty_graphics);
    assert!(capabilities.truecolor);
    assert!(capabilities.osc52);
    assert!(capabilities.program_status);
    assert!(capabilities.da1);
    assert_eq!(capabilities.terminal.name, "kitty");
    assert_eq!(capabilities.terminal.version, "0.40.1");
    assert!(capabilities.terminal.from_xtversion);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Da1 { .. }))
    );
    assert!(parser.pending().is_empty());
}

#[test]
fn split_osc_and_csi_across_chunks() {
    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();

    assert!(parser.push_into(b"\x1b]1", &mut capabilities).is_empty());
    assert!(parser.push_into(b"1;rgb:00", &mut capabilities).is_empty());
    assert!(parser.push_into(b"00/0000", &mut capabilities).is_empty());
    let events = parser.push_into(b"/0000\x1b", &mut capabilities);
    assert!(events.is_empty());
    let events = parser.push_into(b"\\", &mut capabilities);
    assert_eq!(
        events,
        vec![Event::ThemeColor {
            slot: ThemeColorSlot::Background,
            color: Rgb::new(0, 0, 0),
        }]
    );
    assert_eq!(capabilities.theme, ThemeMode::Dark);

    assert!(
        parser
            .push_into(b"\x1b[?2026", &mut capabilities)
            .is_empty()
    );
    let events = parser.push_into(b";1$y", &mut capabilities);
    assert_eq!(events.len(), 1);
    assert!(capabilities.synchronized_output);
}

#[test]
fn malformed_and_unknown_replies_are_ignored() {
    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();
    let chunks: &[&[u8]] = &[
        b"plain text",
        b"\x1b",
        b"[",
        b"\x1b[?not-a-mode$y",
        b"\x1b]11;rgb:zzzz/0000/0000\x1b\\",
        b"\x1b]8;;https://example.com/\x01bad\x1b\\",
        b"\x1b]999;unknown\x1b\\",
        b"\x1bP1+rzzz\x1b\\",
        b"\x1bP0+r\x1b\\",
        b"\x1b_Gnot-a-graphics-reply\x1b\\",
        b"\x1b]1337;Unknown=1\x1b\\",
        b"\x1b]7501;state=busy\x1b\\",
    ];
    for chunk in chunks {
        let _ = parser.push_into(chunk, &mut capabilities);
    }
    assert!(capabilities.background.is_none());
    assert_eq!(capabilities.theme, ThemeMode::Unknown);
    assert!(!capabilities.truecolor);
    assert!(!capabilities.program_status);
    assert!(parser.pending().is_empty());
}

#[test]
fn oversized_sequences_are_bounded_and_resynchronize() {
    let mut parser = Parser::with_max_buffer(24);
    let oversized = vec![b']'; 100];
    let mut chunk = b"\x1b".to_vec();
    chunk.extend_from_slice(&oversized);
    let _ = parser.push(&chunk);
    assert!(parser.pending().len() <= parser.max_buffer());

    let mut capabilities = Capabilities::default();
    let events = parser.push_into(b"\x1b[?2026;1$y", &mut capabilities);
    assert_eq!(events.len(), 1);
    assert!(capabilities.synchronized_output);
}

#[test]
fn decrpm_status_semantics() {
    let mut parser = Parser::new();
    for (reply, expected) in [
        (&b"\x1b[?2026;0$y"[..], false),
        (b"\x1b[?2026;1$y", true),
        (b"\x1b[?2026;2$y", true),
        (b"\x1b[?2026;3$y", true),
        (b"\x1b[?2026;4$y", false),
    ] {
        let mut capabilities = Capabilities::default();
        let _ = parser.push_into(reply, &mut capabilities);
        assert_eq!(capabilities.synchronized_output, expected, "{reply:?}");
    }
}

#[test]
fn xtversion_identity_and_heuristics() {
    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();
    let events = parser.push_into(b"\x1bP>|ghostty 1.1.3\x1b\\", &mut capabilities);
    assert_eq!(
        events,
        vec![Event::XtVersion {
            name: "ghostty".to_owned(),
            version: "1.1.3".to_owned(),
        }]
    );
    assert_eq!(capabilities.terminal.name, "ghostty");
    assert_eq!(capabilities.terminal.version, "1.1.3");
    assert!(capabilities.terminal.from_xtversion);
    assert!(capabilities.truecolor);
    assert!(capabilities.hyperlinks);
    assert!(capabilities.kitty_keyboard);
    assert!(capabilities.kitty_graphics);
    assert!(capabilities.sixel);
}

#[test]
fn xtgettcap_positive_and_negative() {
    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();
    let _ = parser.push_into(b"\x1bP1+r524742=74727565\x1b\\", &mut capabilities);
    assert!(capabilities.truecolor);
    let _ = parser.push_into(b"\x1bP0+r5463\x1b\\", &mut capabilities);
    assert!(capabilities.truecolor);
    let _ = parser.push_into(b"\x1bP1+r4d73=31\x1b\\", &mut capabilities);
    assert!(capabilities.osc52);
}

#[test]
fn theme_light_and_dark_from_responses() {
    let mut parser = Parser::new();
    let mut capabilities = Capabilities::default();
    let _ = parser.push_into(b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\", &mut capabilities);
    assert_eq!(capabilities.theme, ThemeMode::Light);
    let _ = parser.push_into(b"\x1b]10;rgb:0000/0000/0000\x1b\\", &mut capabilities);
    assert_eq!(capabilities.theme, ThemeMode::Light);
    let _ = parser.push_into(b"\x1b]11;#000000\x1b\\", &mut capabilities);
    assert_eq!(capabilities.theme, ThemeMode::Dark);
    assert_eq!(capabilities.background, Some(Rgb::new(0, 0, 0)));
}

#[test]
fn hyperlink_and_notification_events() {
    let mut parser = Parser::new();
    let events = parser.push(
        b"\x1b]8;id=row-1;https://example.com\x1b\\\x1b]8;;\x1b\\\x1b]9;hello\x1b\\\x1b]777;notify;Title;Body\x1b\\",
    );
    assert_eq!(
        events,
        vec![
            Event::Hyperlink {
                url: Some("https://example.com".to_owned()),
                id: Some("row-1".to_owned()),
            },
            Event::Hyperlink {
                url: None,
                id: None,
            },
            Event::Notification(promptui_terminal::NotificationEvent {
                protocol: promptui_terminal::NotificationProtocol::Osc9,
                title: None,
                body: "hello".to_owned(),
            }),
            Event::Notification(promptui_terminal::NotificationEvent {
                protocol: promptui_terminal::NotificationProtocol::Osc777,
                title: Some("Title".to_owned()),
                body: "Body".to_owned(),
            }),
        ]
    );
}

#[test]
fn pointer_clipboard_and_iterm_events() {
    let mut parser = Parser::new();
    let events = parser.push(
        b"\x1b]22;pointer\x1b\\\x1b]22;\x1b\\\x1b]52;c;aGVsbG8=\x1b\\\x1b]1337;Capabilities=No\x1b\\",
    );
    assert_eq!(events.len(), 4);
    assert_eq!(
        events[0],
        Event::PointerShape(Some(promptui_terminal::PointerShape::Pointer))
    );
    assert_eq!(events[1], Event::PointerShape(None));
    assert_eq!(
        events[2],
        Event::Clipboard(promptui_terminal::ClipboardEvent {
            target: promptui_terminal::ClipboardTarget::Clipboard,
            data: b"hello".to_vec(),
        })
    );
    assert_eq!(
        events[3],
        Event::Iterm2Capabilities {
            notifications: true
        }
    );
}
