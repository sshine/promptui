//! Exact OSC encodings and validation tests.

use promptui_terminal::osc::{
    ClipboardTarget, Iterm2Image, Notification, NotificationProtocol, PROGRAM_STATUS_QUERY,
    ProgramKind, ProgramState, ProgramStatus, ThemeColorSlot, clipboard_clear, clipboard_copy,
    encode_program_status, hyperlink, hyperlink_close, hyperlink_with_id, iterm2_image,
    notify_osc9, notify_osc99, notify_osc777, parse_clipboard_payload, parse_iterm2_file,
    parse_program_status, parse_program_status_query, parse_theme_response, pointer_style,
    pointer_style_custom, pointer_style_reset, program_status_query, theme_bg_query,
    theme_fg_query, theme_query, wrap_for_multiplexer, wrap_hyperlink,
};
use promptui_terminal::{Multiplexer, PointerShape, Rgb};

#[test]
fn hyperlink_exact_bytes_and_close() {
    assert_eq!(
        hyperlink("https://example.com").as_deref(),
        Ok("\x1b]8;;https://example.com\x1b\\")
    );
    assert_eq!(
        hyperlink_with_id("row-1", "https://example.com").as_deref(),
        Ok("\x1b]8;id=row-1;https://example.com\x1b\\")
    );
    assert_eq!(hyperlink_close(), "\x1b]8;;\x1b\\");
    assert_eq!(
        wrap_hyperlink("https://example.com", "link").as_deref(),
        Ok("\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\")
    );
    assert_eq!(hyperlink("").as_deref(), Ok("\x1b]8;;\x1b\\"));
}

#[test]
fn hyperlink_rejects_control_characters() {
    for bad in [
        "https://example.com/\x00",
        "https://example.com/\x1b",
        "https://example.com/\x07",
        "https://example.com/\u{009b}",
        "https://example.com/\u{009c}",
    ] {
        assert!(hyperlink(bad).is_err(), "expected rejection for {bad:?}");
    }
    assert!(hyperlink_with_id("bad id", "https://example.com").is_err());
    assert!(hyperlink_with_id("bad;id", "https://example.com").is_err());
    assert!(hyperlink_with_id("bad:id", "https://example.com").is_err());
}

#[test]
fn osc9_exact_and_escaping() {
    assert_eq!(
        notify_osc9("Build finished", None),
        "\x1b]9;Build finished\x1b\\"
    );
    assert_eq!(
        notify_osc9("Build finished", Some("CI")),
        "\x1b]9;CI: Build finished\x1b\\"
    );
    assert_eq!(
        notify_osc9("4;1;50\u{9c}\u{9b}21t", None),
        "\x1b]9; 4;1;50  21t\x1b\\"
    );
    assert_eq!(
        notify_osc9("line\nbreak\tend", None),
        "\x1b]9;line break end\x1b\\"
    );
    assert_eq!(
        notify_osc9("body", Some("title;with:colon")),
        "\x1b]9;title;with:colon: body\x1b\\"
    );
    assert_eq!(notify_osc9("", None), "\x1b]9;\x1b\\");
}

#[test]
fn osc777_exact_and_escaping() {
    assert_eq!(
        notify_osc777("Build finished", Some("CI")),
        "\x1b]777;notify;CI;Build finished\x1b\\"
    );
    assert_eq!(
        notify_osc777("build; done\n", Some("CI; title")),
        "\x1b]777;notify;CI  title;build  done \x1b\\"
    );
    assert_eq!(notify_osc777("done", None), "\x1b]777;notify;;done\x1b\\");
    assert_eq!(
        notify_osc777("body\x1b]9;evil", Some("title\x07")),
        "\x1b]777;notify;title ;body ]9 evil\x1b\\"
    );
}

#[test]
fn osc99_exact_and_id_validation() {
    assert_eq!(
        notify_osc99("build-1", "Build", Some("CI")).as_deref(),
        Ok(
            "\x1b]99;i=build-1:p=title:e=1:d=0;Q0k=\x1b\\\x1b]99;i=build-1:p=body:e=1:d=1;QnVpbGQ=\x1b\\"
        )
    );
    assert_eq!(
        notify_osc99("build-1", "世界", None).as_deref(),
        Ok("\x1b]99;i=build-1:p=body:e=1:d=1;5LiW55WM\x1b\\")
    );
    assert!(notify_osc99("bad id", "Build", None).is_err());
    assert!(notify_osc99("", "Build", None).is_err());
    assert!(notify_osc99("a;b", "Build", None).is_err());

    let notification = Notification::new("body").with_title("title");
    assert_eq!(notification.title, Some("title"));
    assert_eq!(NotificationProtocol::Osc9.as_str(), "osc9");
    assert_eq!(NotificationProtocol::Osc777.as_str(), "osc777");
    assert_eq!(NotificationProtocol::Osc99.as_str(), "osc99");
}

#[test]
fn pointer_exact_names_and_reset() {
    assert_eq!(
        pointer_style(PointerShape::Pointer),
        "\x1b]22;pointer\x1b\\"
    );
    assert_eq!(
        pointer_style(PointerShape::VerticalText),
        "\x1b]22;vertical-text\x1b\\"
    );
    assert_eq!(
        pointer_style(PointerShape::NwseResize),
        "\x1b]22;nwse-resize\x1b\\"
    );
    assert_eq!(pointer_style_reset(), "\x1b]22;\x1b\\");
    assert_eq!(
        pointer_style_custom("my-pointer").as_deref(),
        Ok("\x1b]22;my-pointer\x1b\\")
    );
    assert!(pointer_style_custom("my-pointer;evil").is_err());
    assert!(pointer_style_custom("MyPointer").is_err());
    for name in [
        "auto",
        "default",
        "none",
        "context-menu",
        "help",
        "pointer",
        "progress",
        "wait",
        "cell",
        "crosshair",
        "text",
        "vertical-text",
        "alias",
        "copy",
        "move",
        "no-drop",
        "not-allowed",
        "grab",
        "grabbing",
        "all-scroll",
        "col-resize",
        "row-resize",
        "n-resize",
        "e-resize",
        "s-resize",
        "w-resize",
        "ne-resize",
        "nw-resize",
        "se-resize",
        "sw-resize",
        "ew-resize",
        "ns-resize",
        "nesw-resize",
        "nwse-resize",
        "zoom-in",
        "zoom-out",
    ] {
        let shape = PointerShape::parse(name);
        assert!(shape.is_some(), "missing {name}");
        if let Some(shape) = shape {
            assert_eq!(shape.as_str(), name);
        }
    }
}

#[test]
fn program_status_exact_and_validation() {
    assert_eq!(program_status_query(), PROGRAM_STATUS_QUERY);
    assert_eq!(PROGRAM_STATUS_QUERY, "\x1b]7501;?\x1b\\");

    let status = ProgramStatus::new(ProgramState::Blocked)
        .with_id("eu-west")
        .with_kind(ProgramKind::Permission)
        .with_progress(10)
        .with_app("deploy")
        .with_title("世界")
        .with_message("Approve deploy to eu-west (production)?");
    assert_eq!(
        status.encode().as_deref(),
        Ok(
            "\x1b]7501;state=blocked:id=eu-west:kind=permission:progress=10:app=deploy:title=5LiW55WM:msg=QXBwcm92ZSBkZXBsb3kgdG8gZXUtd2VzdCAocHJvZHVjdGlvbik/\x1b\\"
        )
    );
    assert_eq!(
        encode_program_status(&ProgramState::Done.into()).as_deref(),
        Ok("\x1b]7501;state=done\x1b\\")
    );
    assert!(
        ProgramStatus::new(ProgramState::Working)
            .with_kind(ProgramKind::Auth)
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Working)
            .with_progress(101)
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Idle)
            .with_progress(1)
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Clear)
            .with_app("cargo")
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Done)
            .with_title("bad\ncontrol")
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Done)
            .with_id("bad id")
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Done)
            .with_id("a/b/c/d/e/f/g/h/i")
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Done)
            .with_app("a/b")
            .encode()
            .is_err()
    );
    assert!(
        ProgramStatus::new(ProgramState::Done)
            .with_title("x".repeat(193))
            .encode()
            .is_err()
    );
}

#[test]
fn program_status_parse_round_trip() {
    let query = parse_program_status_query(
        "7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth",
    );
    assert_eq!(
        query,
        Some(promptui_terminal::osc::ProgramStatusQuery {
            states: vec![
                "idle".to_owned(),
                "working".to_owned(),
                "done".to_owned(),
                "blocked".to_owned(),
                "error".to_owned()
            ],
            kinds: vec![
                "permission".to_owned(),
                "question".to_owned(),
                "auth".to_owned()
            ],
        })
    );
    assert!(parse_program_status_query("  ?:states=idle").is_some());
    assert_eq!(parse_program_status_query("not-a-query"), None);

    let parsed = parse_program_status(
        "state=blocked:id=eu-west:kind=permission:progress=10:app=deploy:title=5LiW55WM:msg=QXBwcm92ZQ==",
    );
    assert_eq!(
        parsed,
        Some(
            ProgramStatus::new(ProgramState::Blocked)
                .with_id("eu-west")
                .with_kind(ProgramKind::Permission)
                .with_progress(10)
                .with_app("deploy")
                .with_title("世界")
                .with_message("Approve")
        )
    );
    assert_eq!(parse_program_status("state=busy"), None);
    assert_eq!(parse_program_status("id=build"), None);
}

#[test]
fn theme_queries_and_color_forms() {
    assert_eq!(theme_fg_query(), "\x1b]10;?\x1b\\");
    assert_eq!(theme_bg_query(), "\x1b]11;?\x1b\\");
    assert_eq!(theme_query(), "\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
    assert_eq!(
        parse_theme_response("11;rgb:0000/0000/0000"),
        Some((ThemeColorSlot::Background, Rgb::new(0, 0, 0)))
    );
    assert_eq!(
        parse_theme_response("10;rgba:ffff/ffff/ffff/ffff"),
        Some((ThemeColorSlot::Foreground, Rgb::new(255, 255, 255)))
    );
    assert_eq!(
        parse_theme_response("12;#1af"),
        Some((ThemeColorSlot::Cursor, Rgb::new(0x10, 0xa0, 0xf0)))
    );
    assert_eq!(
        parse_theme_response("rgb:ffff/0000/8000"),
        Some((ThemeColorSlot::Foreground, Rgb::new(255, 0, 128)))
    );
    assert_eq!(parse_theme_response("11;not-a-color"), None);
    assert_eq!(parse_theme_response("99;rgb:0000/0000/0000"), None);
}

#[test]
fn clipboard_exact_and_parse() {
    assert_eq!(
        clipboard_copy("hello", ClipboardTarget::Clipboard).as_deref(),
        Ok("\x1b]52;c;aGVsbG8=\x1b\\")
    );
    assert_eq!(
        clipboard_copy("世界", ClipboardTarget::Primary).as_deref(),
        Ok("\x1b]52;p;5LiW55WM\x1b\\")
    );
    assert_eq!(
        clipboard_clear(ClipboardTarget::Secondary),
        "\x1b]52;q;\x1b\\"
    );
    assert_eq!(
        parse_clipboard_payload("c;aGVsbG8="),
        Some((ClipboardTarget::Clipboard, b"hello".to_vec()))
    );
    assert_eq!(
        parse_clipboard_payload("p;"),
        Some((ClipboardTarget::Primary, Vec::new()))
    );
    assert_eq!(parse_clipboard_payload("x;aGVsbG8="), None);
    assert_eq!(parse_clipboard_payload("c;!!!!"), None);
    assert!(clipboard_copy("", ClipboardTarget::Clipboard).is_err());
    assert!(clipboard_copy("a\0b", ClipboardTarget::Clipboard).is_err());
}

#[test]
fn iterm2_image_exact_and_parse() {
    assert_eq!(
        iterm2_image(&Iterm2Image::new("a.png"), b"abc").as_deref(),
        Ok("\x1b]1337;File=name=YS5wbmc=;inline=1:YWJj\x1b\\")
    );
    assert_eq!(
        iterm2_image(&Iterm2Image::new_inline(), b"abc").as_deref(),
        Ok("\x1b]1337;File=inline=1:YWJj\x1b\\")
    );
    let parsed = parse_iterm2_file("File=name=YS5wbmc=;inline=1:YWJj");
    assert_eq!(
        parsed,
        Some(promptui_terminal::osc::Iterm2ImageData {
            arguments: "name=YS5wbmc=;inline=1".to_owned(),
            name: Some("a.png".to_owned()),
            data: b"abc".to_vec(),
        })
    );
    assert_eq!(parse_iterm2_file("File=inline=1:"), None);
    assert_eq!(parse_iterm2_file("File=name=!!!;inline=1:YWJj"), None);
    assert!(iterm2_image(&Iterm2Image::new("a\nb"), b"abc").is_err());
    assert!(iterm2_image(&Iterm2Image::new_inline(), b"").is_err());
}

#[test]
fn multiplexer_wrapping_exact() {
    let sequence = "\x1b]9;hi\x1b\\";
    assert_eq!(wrap_for_multiplexer(sequence, Multiplexer::None), sequence);
    assert_eq!(
        wrap_for_multiplexer(sequence, Multiplexer::Zellij),
        sequence
    );
    assert_eq!(
        wrap_for_multiplexer(sequence, Multiplexer::Tmux),
        "\x1bPtmux;\x1b\x1b]9;hi\x1b\x1b\\\x1b\\"
    );
    assert_eq!(
        wrap_for_multiplexer(sequence, Multiplexer::Screen),
        "\x1bP\x1b]9;hi\x1b\\\x1b\\"
    );
    assert_eq!(
        wrap_for_multiplexer(sequence, Multiplexer::Unknown),
        sequence
    );
}
