//! Behavioural tests for layered bindings, sequences and dispatch.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use promptui_keymap::{
    Binding, Command, KeyResult, KeySequence, KeyStroke, Keymap, Layer, RejectReason, ShortcutError,
};

type TestKeymap = Keymap<&'static str>;

fn key(name: &str) -> Result<KeyEvent, ShortcutError> {
    Ok(KeyStroke::parse(name)?.into())
}

fn sequence(name: &str) -> Result<KeySequence, ShortcutError> {
    KeySequence::parse(name)
}

fn command_of(result: KeyResult<&'static str>) -> &'static str {
    match result {
        KeyResult::Consumed { command, .. } => command,
        other => panic!("expected a consumed key, got {other:?}"),
    }
}

fn pending(result: KeyResult<&'static str>) -> promptui_keymap::PendingSequence<&'static str> {
    match result {
        KeyResult::Pending(pending) => pending,
        other => panic!("expected a pending key, got {other:?}"),
    }
}

#[test]
fn simple_binding_consumes_and_dispatches() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("a", "alpha")?;

    let result = keymap.handle_key(&key("a")?);
    assert!(result.is_consumed());
    assert_eq!(result.command(), Some(&"alpha"));
    assert_eq!(command_of(result), "alpha");

    assert!(keymap.handle_key(&key("b")?).is_not_found());
    Ok(())
}

#[test]
fn modifiers_are_normalized_by_crokey() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "save")?;
    keymap.bind("shift-a", "append")?;
    keymap.bind("alt-enter", "insert-line")?;

    assert_eq!(command_of(keymap.handle_key(&key("ctrl-s")?)), "save");
    assert_eq!(command_of(keymap.handle_key(&key("shift-a")?)), "append");
    assert_eq!(
        command_of(keymap.handle_key(&key("alt-enter")?)),
        "insert-line"
    );

    let upper = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT);
    assert_eq!(command_of(keymap.handle_key(&upper)), "append");
    Ok(())
}

#[test]
fn multi_key_sequence_is_pending_then_consumed() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("g g", "top")?;
    keymap.bind("g d", "definition")?;

    let result = keymap.handle_key(&key("g")?);
    let pending = pending(result);
    assert_eq!(pending.sequence, sequence("g")?);
    assert_eq!(pending.commands, vec!["definition", "top"]);
    assert!(!pending.leader);
    assert!(keymap.is_pending());
    assert!(keymap.deadline().is_some());

    assert_eq!(command_of(keymap.handle_key(&key("d")?)), "definition");
    assert!(!keymap.is_pending());
    assert!(keymap.deadline().is_none());

    let _ = keymap.handle_key(&key("g")?);
    assert_eq!(command_of(keymap.handle_key(&key("g")?)), "top");
    Ok(())
}

#[test]
fn unknown_sequence_continuation_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("g g", "top")?;
    let _ = keymap.handle_key(&key("g")?);

    let result = keymap.handle_key(&key("x")?);
    let KeyResult::Rejected {
        sequence: attempted,
        layer,
        reason,
    } = result
    else {
        panic!("expected rejection");
    };
    assert_eq!(attempted, sequence("g x")?);
    assert_eq!(layer, None);
    assert_eq!(reason, RejectReason::UnknownSequence);
    assert!(!keymap.is_pending());
    Ok(())
}

#[test]
fn leader_sequences_expire_at_the_deadline() -> Result<(), Box<dyn std::error::Error>> {
    let base = Instant::now();
    let mut keymap = TestKeymap::new()
        .with_timeout(Some(Duration::from_millis(100)))
        .with_leader(KeyStroke::parse("space")?);
    keymap.bind_leader("s", "save")?;

    let first = keymap.handle_key_at(&key("space")?, base);
    let pending = pending(first);
    assert!(pending.leader);
    assert_eq!(pending.deadline, Some(base + Duration::from_millis(100)));
    assert_eq!(keymap.deadline(), Some(base + Duration::from_millis(100)));

    let second = keymap.handle_key_at(&key("s")?, base + Duration::from_millis(50));
    assert_eq!(command_of(second), "save");

    let first = keymap.handle_key_at(&key("space")?, base);
    assert!(first.is_pending());
    // The second key arrives after the timeout: the leader is discarded and `s`
    // is treated as a fresh key, which is not bound.
    assert!(
        keymap
            .handle_key_at(&key("s")?, base + Duration::from_millis(200))
            .is_not_found()
    );
    assert!(!keymap.is_pending());
    Ok(())
}

#[test]
fn pending_sequence_can_be_expired_explicitly() -> Result<(), Box<dyn std::error::Error>> {
    let base = Instant::now();
    let mut keymap = TestKeymap::new()
        .with_timeout(Some(Duration::from_millis(50)))
        .with_leader(KeyStroke::parse("space")?);
    keymap.bind_leader("f", "find")?;

    let _ = keymap.handle_key_at(&key("space")?, base);
    assert!(keymap.expire_pending(base).is_none());
    let expired = keymap.expire_pending(base + Duration::from_millis(50));
    let Some(expired) = expired else {
        panic!("pending sequence should have expired");
    };
    assert_eq!(expired.sequence, sequence("space")?);
    assert!(!keymap.is_pending());

    // A keymap without a timeout keeps pending sequences indefinitely.
    let mut no_timeout = TestKeymap::new()
        .with_timeout(None)
        .with_leader(KeyStroke::parse("space")?);
    no_timeout.bind_leader("f", "find")?;
    let _ = no_timeout.handle_key_at(&key("space")?, base);
    assert!(no_timeout.deadline().is_none());
    assert!(
        no_timeout
            .expire_pending(base + Duration::from_secs(60))
            .is_none()
    );
    Ok(())
}

#[test]
fn layer_priority_and_newest_first_ordering() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "default")?;
    keymap.add_layer(
        Layer::new("project")
            .priority(10)
            .bind("ctrl-s", "project-save")?,
    )?;
    assert_eq!(
        command_of(keymap.handle_key(&key("ctrl-s")?)),
        "project-save"
    );

    let mut keymap = TestKeymap::new();
    keymap.add_layer(Layer::new("older").bind("ctrl-x", "older")?)?;
    keymap.add_layer(Layer::new("newer").bind("ctrl-x", "newer")?)?;
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-x")?)), "newer");

    let mut keymap = TestKeymap::new();
    keymap.add_layer(Layer::new("fixed").priority(5).bind("a", "old")?)?;
    keymap.add_layer(Layer::new("newest").priority(5).bind("a", "new")?)?;
    assert_eq!(command_of(keymap.handle_key(&key("a")?)), "new");
    Ok(())
}

#[test]
fn focus_containment_and_exact_focus() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-e", "global")?;
    keymap.add_layer(
        Layer::new("editor")
            .priority(10)
            .focus_within("editor")
            .bind("ctrl-e", "editor")?,
    )?;
    keymap.add_layer(
        Layer::new("prompt")
            .priority(20)
            .focus("prompt")
            .bind("ctrl-p", "prompt")?,
    )?;

    keymap.push_focus("app");
    keymap.push_focus("editor");
    assert_eq!(keymap.focus(), Some("editor"));
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-e")?)), "editor");

    // FocusWithin remains active while a child is focused.
    keymap.push_focus("prompt");
    assert_eq!(
        command_of(keymap.handle_key(&key("ctrl-e")?)),
        "editor",
        "parent focus layer should stay active within its subtree"
    );
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-p")?)), "prompt");

    // Focus mode only matches the innermost target.
    keymap.pop_focus();
    assert!(
        keymap.handle_key(&key("ctrl-p")?).is_not_found(),
        "exact focus layer must deactivate after focus leaves"
    );

    keymap.set_focus("chat");
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-e")?)), "global");
    Ok(())
}

#[test]
fn focus_changes_clear_pending_sequences() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("g g", "top")?;
    let _ = keymap.handle_key(&key("g")?);
    assert!(keymap.is_pending());

    keymap.set_focus("editor");
    assert!(!keymap.is_pending());

    let _ = keymap.handle_key(&key("g")?);
    assert!(keymap.is_pending());
    keymap.push_focus("prompt");
    assert!(!keymap.is_pending());

    let _ = keymap.handle_key(&key("g")?);
    assert!(keymap.is_pending());
    let _ = keymap.pop_focus();
    assert!(!keymap.is_pending());
    Ok(())
}

#[test]
fn disabled_layer_falls_back_to_lower_priority() -> Result<(), Box<dyn std::error::Error>> {
    let enabled = Rc::new(Cell::new(false));
    let gate = Rc::clone(&enabled);

    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "fallback")?;
    keymap.add_layer(
        Layer::new("optional")
            .priority(10)
            .enabled_when(move || gate.get())
            .bind("ctrl-s", "optional")?,
    )?;

    assert_eq!(command_of(keymap.handle_key(&key("ctrl-s")?)), "fallback");
    enabled.set(true);
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-s")?)), "optional");
    Ok(())
}

#[test]
fn binding_conditions_fall_through_when_requested() -> Result<(), Box<dyn std::error::Error>> {
    let mut strict = TestKeymap::new();
    strict.bind("ctrl-s", "fallback")?;
    let mut insert = Layer::new("insert").priority(10);
    insert.add(
        Binding::new("insert-save", sequence("ctrl-s")?)
            .when("mode", "insert")
            .fallthrough(),
    )?;
    strict.add_layer(insert)?;
    strict.set_mode("normal");
    assert_eq!(command_of(strict.handle_key(&key("ctrl-s")?)), "fallback");
    strict.set_mode("insert");
    assert_eq!(
        command_of(strict.handle_key(&key("ctrl-s")?)),
        "insert-save"
    );

    let mut strict = TestKeymap::new();
    let mut insert = Layer::new("insert").priority(10);
    insert.add(Binding::new("insert-save", sequence("ctrl-s")?).when("mode", "insert"))?;
    strict.add_layer(insert)?;
    strict.set_mode("normal");
    let result = strict.handle_key(&key("ctrl-s")?);
    let KeyResult::Rejected { reason, layer, .. } = result else {
        panic!("guarded binding should reject without fallthrough");
    };
    let RejectReason::Condition {
        key,
        expected,
        actual,
    } = reason
    else {
        panic!("expected a condition rejection");
    };
    assert_eq!(key, "mode");
    assert_eq!(expected, "insert");
    assert_eq!(actual.as_deref(), Some("normal"));
    assert_eq!(layer.as_deref(), Some("insert"));
    Ok(())
}

#[test]
fn layer_fallthrough_and_binding_predicates() -> Result<(), Box<dyn std::error::Error>> {
    // A layer-level fallthrough also applies to bindings whose guards fail.
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "fallback")?;
    let mut insert = Layer::new("insert").priority(10).fallthrough();
    insert.add(Binding::new("insert-save", sequence("ctrl-s")?).when("mode", "insert"))?;
    keymap.add_layer(insert)?;
    keymap.set_mode("normal");
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-s")?)), "fallback");

    // Binding enabled predicates participate in the same fallthrough rules.
    let enabled = Rc::new(Cell::new(false));
    let gate = Rc::clone(&enabled);
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-p", "fallback")?;
    let mut optional = Layer::new("optional").priority(10);
    optional.add(
        Binding::new("optional", sequence("ctrl-p")?)
            .enabled_when(move || gate.get())
            .fallthrough(),
    )?;
    keymap.add_layer(optional)?;

    assert_eq!(command_of(keymap.handle_key(&key("ctrl-p")?)), "fallback");
    enabled.set(true);
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-p")?)), "optional");

    // Without fallthrough the disabled predicate rejects the key.
    let mut keymap = TestKeymap::new();
    let mut optional = Layer::new("optional").priority(10);
    optional.add(Binding::new("optional", sequence("ctrl-p")?).enabled_when(|| false))?;
    keymap.add_layer(optional)?;
    let result = keymap.handle_key(&key("ctrl-p")?);
    assert!(matches!(
        result,
        KeyResult::Rejected {
            reason: RejectReason::Disabled,
            ..
        }
    ));
    Ok(())
}

#[test]
fn layer_conditions_skip_the_layer() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("a", "normal")?;
    keymap.add_layer(
        Layer::new("insert")
            .priority(10)
            .when("mode", "insert")
            .bind("a", "insert")?,
    )?;

    keymap.set_mode("normal");
    assert_eq!(command_of(keymap.handle_key(&key("a")?)), "normal");
    keymap.set_mode("insert");
    assert_eq!(command_of(keymap.handle_key(&key("a")?)), "insert");
    keymap.remove_data("mode");
    assert_eq!(command_of(keymap.handle_key(&key("a")?)), "normal");
    Ok(())
}

#[test]
fn prevent_default_is_reported_on_consumed_keys() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.add_binding(Binding::new("save", sequence("ctrl-s")?).prevent_default())?;

    let result = keymap.handle_key(&key("ctrl-s")?);
    let KeyResult::Consumed {
        prevent_default,
        intercepted,
        ..
    } = result
    else {
        panic!("expected a consumed key");
    };
    assert!(prevent_default);
    assert!(!intercepted);

    keymap.add_layer(
        Layer::new("modal")
            .priority(10)
            .prevent_default()
            .bind("esc", "cancel")?,
    )?;
    let result = keymap.handle_key(&key("esc")?);
    assert!(matches!(
        result,
        KeyResult::Consumed {
            prevent_default: true,
            ..
        }
    ));
    Ok(())
}

#[test]
fn intercepts_win_over_normal_bindings() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "normal")?;
    keymap.intercept("ctrl-s", "intercept-save")?;

    let result = keymap.handle_key(&key("ctrl-s")?);
    let KeyResult::Consumed {
        command,
        intercepted,
        prevent_default,
        layer,
        ..
    } = result
    else {
        panic!("expected intercept to consume the key");
    };
    assert_eq!(command, "intercept-save");
    assert!(intercepted);
    assert!(prevent_default);
    assert_eq!(layer, "$intercepts");

    // An intercept flag also outranks a higher-priority ordinary layer.
    let mut keymap = TestKeymap::new();
    keymap.add_layer(
        Layer::new("ordinary")
            .priority(100)
            .bind("ctrl-k", "ordinary")?,
    )?;
    let mut intercepting = Layer::new("intercept").priority(-100);
    intercepting.add(Binding::new("intercept", sequence("ctrl-k")?).intercept())?;
    keymap.add_layer(intercepting)?;
    assert_eq!(command_of(keymap.handle_key(&key("ctrl-k")?)), "intercept");
    Ok(())
}

#[test]
fn conflicts_are_rejected_within_a_layer_and_reported_across_layers()
-> Result<(), Box<dyn std::error::Error>> {
    let layer = Layer::new("duplicate").bind("x", "first")?;
    let error = layer.bind("x", "second");
    assert!(matches!(
        error,
        Err(promptui_keymap::KeymapError::Conflict { .. })
    ));

    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "base")?;
    let error = keymap.bind("ctrl-s", "again");
    assert!(matches!(
        error,
        Err(promptui_keymap::KeymapError::Conflict { .. })
    ));

    keymap.add_layer(
        Layer::new("override")
            .priority(10)
            .bind("ctrl-s", "override")?,
    )?;
    let conflicts = keymap.conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].winner.layer, "override");
    assert_eq!(conflicts[0].winner.command, "override");
    assert_eq!(conflicts[0].loser.layer, "bindings");
    assert_eq!(conflicts[0].loser.command, "base");
    let report = keymap.conflict_report();
    assert_eq!(report.len(), 1);
    assert!(report[0].contains("override"));
    assert!(report[0].contains("bindings"));

    let duplicate_name = keymap.add_layer(Layer::new("override").priority(20));
    assert!(matches!(
        duplicate_name,
        Err(promptui_keymap::KeymapError::DuplicateLayer { .. })
    ));
    Ok(())
}

#[test]
fn command_metadata_and_dispatch() -> Result<(), Box<dyn std::error::Error>> {
    let hits = Rc::new(Cell::new(0));
    let counter = Rc::clone(&hits);
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "save")?;
    keymap.register_command(
        Command::new("save", "Save file")
            .description("Write the buffer to disk")
            .category("File")
            .group("Editing"),
    );
    keymap.set_action("save", move || counter.set(counter.get() + 1));

    assert!(keymap.dispatch_command(&"save"));
    assert!(keymap.perform_action(&"save"));
    assert_eq!(hits.get(), 2);
    assert!(!keymap.dispatch_command(&"unknown"));

    let title = keymap.run_command(&"save", |command| command.title.clone());
    assert_eq!(title.as_deref(), Some("Save file"));
    let missing = keymap.run_command(&"unknown", |command| command.title.clone());
    assert!(missing.is_none());

    let metadata = keymap.command(&"save");
    let Some(metadata) = metadata else {
        panic!("command metadata should be registered");
    };
    assert_eq!(metadata.category.as_deref(), Some("File"));
    assert_eq!(metadata.group.as_deref(), Some("Editing"));
    assert!(!metadata.hidden);
    assert_eq!(keymap.commands().count(), 1);
    Ok(())
}

#[test]
fn active_keys_and_help_metadata_follow_precedence() -> Result<(), Box<dyn std::error::Error>> {
    let mut keymap = TestKeymap::new();
    keymap.bind("ctrl-s", "save")?;
    keymap.bind("ctrl-q", "quit")?;
    keymap.register_command(Command::new("save", "Save file").category("File"));
    keymap.register_command(Command::new("quit", "Quit").hidden());

    let active = keymap.active_bindings();
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].shortcut, &sequence("ctrl-q")?);
    assert_eq!(active[1].shortcut, &sequence("ctrl-s")?);
    assert_eq!(active[0].title, Some("Quit"));
    assert!(active[0].hidden);
    assert_eq!(active[1].title, Some("Save file"));
    assert_eq!(
        keymap.active_keys(),
        vec![sequence("ctrl-q")?, sequence("ctrl-s")?]
    );

    let binding = keymap.binding_for(&sequence("ctrl-s")?);
    assert_eq!(binding.map(|binding| binding.command), Some("save"));
    assert_eq!(keymap.bindings_for_command(&"save").len(), 1);
    assert_eq!(keymap.bindings_for_command(&"missing").len(), 0);

    keymap.add_layer(
        Layer::new("editor")
            .priority(10)
            .focus("editor")
            .bind("ctrl-s", "editor-save")?,
    )?;
    keymap.set_focus("editor");
    let active = keymap.active_bindings();
    assert_eq!(active[0].command, &"editor-save");
    assert_eq!(active[0].layer, "editor");

    keymap.set_focus("chat");
    let active = keymap.active_bindings();
    assert_eq!(active.len(), 2);
    assert!(
        !active
            .iter()
            .any(|binding| binding.command == &"editor-save"),
        "editor layer must deactivate outside its focus scope"
    );
    Ok(())
}

#[test]
fn crokey_shortcuts_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    for text in [
        "ctrl-s",
        "shift-a",
        "alt-enter",
        "f6",
        "space",
        "ctrl-x ctrl-s",
        "g g",
        "ctrl-alt-shift-g-y",
    ] {
        let shortcut = sequence(text)?;
        let formatted = shortcut.to_string();
        let reparsed = sequence(&formatted)?;
        assert_eq!(reparsed, shortcut, "round trip failed for {text:?}");
    }

    let combination = KeyStroke::parse("ctrl-i-u")?;
    let reparsed = KeyStroke::parse(&combination.to_string())?;
    assert_eq!(reparsed, combination);

    let leader = KeyStroke::parse("space")?;
    let leader_sequence = KeySequence::parse_with_leader("<leader> s", Some(leader))?;
    assert_eq!(leader_sequence.to_string(), "Space s");
    assert_eq!(sequence(&leader_sequence.to_string())?, leader_sequence);
    assert!(matches!(
        KeySequence::parse("<leader> s"),
        Err(ShortcutError::LeaderNotConfigured)
    ));
    Ok(())
}
