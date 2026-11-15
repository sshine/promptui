//! Pseudo-terminal integration tests.
//!
//! Every test uses bounded waits and skips gracefully when the platform cannot
//! provide a pseudo-terminal. Sessions terminate their child process on drop.

use std::thread;
use std::time::{Duration, Instant};

use promptui_embedded_terminal::{CommandBuilder, EmbeddedTerminal, PtyError, PtySession};

const TIMEOUT: Duration = Duration::from_secs(5);

fn command(program: &str, args: &[&str]) -> CommandBuilder {
    let mut command = CommandBuilder::new(program);
    for arg in args {
        command.arg(*arg);
    }
    command
}

fn spawn(command: CommandBuilder, rows: u16, cols: u16) -> Option<PtySession> {
    match PtySession::spawn(command, rows, cols) {
        Ok(session) => Some(session),
        Err(error) => {
            eprintln!("skipping PTY test: {error}");
            None
        }
    }
}

#[test]
fn pty_session_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<PtySession>();
}

#[test]
fn rejects_zero_sized_terminals() {
    let cmd = command("sh", &["-c", "true"]);

    assert!(matches!(
        PtySession::spawn(cmd, 0, 80),
        Err(PtyError::InvalidSize)
    ));
    assert!(matches!(
        PtySession::spawn(command("sh", &["-c", "true"]), 24, 0),
        Err(PtyError::InvalidSize)
    ));
}

#[test]
fn spawns_short_command_and_captures_output() {
    let Some(mut session) = spawn(command("sh", &["-c", "printf hello"]), 24, 80) else {
        return;
    };

    let mut output = Vec::new();
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        output.extend(session.read_available(4096));
        if String::from_utf8_lossy(&output).contains("hello")
            && session.has_exited().unwrap_or(false)
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let status = session.wait_timeout(TIMEOUT).unwrap_or(None);
    output.extend(session.read_available(4096));

    assert!(
        String::from_utf8_lossy(&output).contains("hello"),
        "expected `hello` in output, got {output:?}"
    );
    assert!(status.is_some(), "child did not exit within {TIMEOUT:?}");
    assert!(
        status.is_some_and(|status| status.success()),
        "child did not exit successfully"
    );

    let start = Instant::now();
    while !session.has_reached_eof() && start.elapsed() < TIMEOUT {
        let _ = session.read_available(4096);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(session.has_reached_eof(), "reader did not reach EOF");
}

#[test]
fn writes_input_and_reads_reply() {
    let Some(mut session) = spawn(
        command("sh", &["-c", "read line; printf 'got:%s' \"$line\""]),
        24,
        80,
    ) else {
        return;
    };

    if let Err(error) = session.write_input(b"ping\n") {
        eprintln!("skipping PTY input test: {error}");
        return;
    }

    let mut output = Vec::new();
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        output.extend(session.read_available(4096));
        if String::from_utf8_lossy(&output).contains("got:ping") {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        String::from_utf8_lossy(&output).contains("got:ping"),
        "expected echoed reply, got {output:?}"
    );
    assert!(session.wait_timeout(TIMEOUT).unwrap_or(None).is_some());
}

#[test]
fn resize_updates_the_pty_size() {
    let Some(mut session) = spawn(command("sh", &["-c", "printf ready"]), 24, 80) else {
        return;
    };

    assert_eq!(
        session.size().map(|size| (size.rows, size.cols)).ok(),
        Some((24, 80))
    );
    assert!(session.resize(10, 40).is_ok());
    assert_eq!(
        session.size().map(|size| (size.rows, size.cols)).ok(),
        Some((10, 40))
    );
    assert!(matches!(session.resize(0, 40), Err(PtyError::InvalidSize)));

    let _ = session.wait_timeout(TIMEOUT);
}

#[test]
fn child_can_be_killed_and_reaped() {
    let Some(mut session) = spawn(command("sh", &["-c", "sleep 30"]), 24, 80) else {
        return;
    };

    thread::sleep(Duration::from_millis(100));
    match session.try_wait() {
        Ok(None) => {}
        Ok(Some(status)) => panic!("child exited before kill: {status:?}"),
        Err(error) => panic!("failed to poll child before kill: {error}"),
    }

    if let Err(error) = session.kill() {
        eprintln!("skipping PTY kill test: {error}");
        return;
    }

    let status = session.wait_timeout(TIMEOUT).unwrap_or(None);
    assert!(status.is_some(), "child was not reaped after kill");
    assert!(
        !status.is_some_and(|status| status.success()),
        "killed child reported success"
    );
}

#[test]
fn read_into_feeds_a_terminal() {
    let Some(mut session) = spawn(
        command("sh", &["-c", "printf '\\033[32mgreen\\033[0m'"]),
        24,
        80,
    ) else {
        return;
    };

    let mut terminal = EmbeddedTerminal::new(24, 80);
    let start = Instant::now();
    while start.elapsed() < TIMEOUT && !terminal.text().contains("green") {
        let _ = session.read_into(&mut terminal, 4096);
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        terminal.text().contains("green"),
        "terminal did not receive command output: {:?}",
        terminal.text()
    );
}

#[test]
fn close_input_rejects_further_writes() {
    let Some(mut session) = spawn(command("sh", &["-c", "sleep 30"]), 24, 80) else {
        return;
    };

    session.close_input();
    assert!(session.is_input_closed());
    assert!(matches!(
        session.write_input(b"ignored"),
        Err(PtyError::InputClosed)
    ));

    let _ = session.kill();
    let _ = session.wait_timeout(TIMEOUT);
}
