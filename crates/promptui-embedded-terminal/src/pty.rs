//! Pseudo-terminal sessions backed by [`portable_pty`].
//!
//! [`PtySession`] spawns a command in a pseudo-terminal, writes keyboard input
//! to it, and drains its output without blocking the caller. Output is read by
//! a background thread into a bounded channel, so a slow consumer applies
//! backpressure to the child instead of growing an unbounded buffer.
//!
//! The session owns the child process and terminates it in [`Drop`], so a
//! dropped session does not leave a child process behind.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};

use crate::EmbeddedTerminal;
use crate::error::PtyError;

/// Number of bytes requested from the pseudo-terminal in each background read.
const READ_CHUNK: usize = 8 * 1024;

/// Number of chunks that may be buffered between the reader thread and the
/// consumer. Each chunk is at most [`READ_CHUNK`] bytes.
const CHANNEL_CAPACITY: usize = 64;

enum ReaderEvent {
    Data(Vec<u8>),
    Eof,
    Error(String),
}

/// A spawned pseudo-terminal session.
///
/// The session contains the master side of the pty, a writer for terminal
/// input, and the child process. Output is continuously read on a background
/// thread and buffered in a bounded channel. Call [`PtySession::read_available`]
/// or [`PtySession::read_into`] regularly to consume it.
///
/// # Example
///
/// ```no_run
/// use promptui_embedded_terminal::{CommandBuilder, EmbeddedTerminal, PtySession};
///
/// # fn main() -> Result<(), promptui_embedded_terminal::PtyError> {
/// let mut command = CommandBuilder::new("sh");
/// command.args(["-c", "printf hello"]);
/// let mut session = PtySession::spawn(command, 24, 80)?;
/// let mut terminal = EmbeddedTerminal::new(24, 80);
///
/// session.read_into(&mut terminal, 8 * 1024);
/// # Ok(())
/// # }
/// ```
///
/// `PtySession` is [`Send`] but not [`Sync`]; use external synchronization to
/// access one session from multiple threads.
pub struct PtySession {
    master: Box<dyn MasterPty + Send>,
    writer: Option<Box<dyn Write + Send>>,
    child: Box<dyn Child + Send + Sync>,
    events: Receiver<ReaderEvent>,
    reader_thread: Option<JoinHandle<()>>,
    pending: VecDeque<u8>,
    eof: bool,
    reader_error: Option<String>,
    exit_status: Option<ExitStatus>,
}

impl PtySession {
    /// Spawns `command` in a new pseudo-terminal of the given size.
    ///
    /// The command inherits the current environment through
    /// [`CommandBuilder`]. A size of zero rows or columns is rejected with
    /// [`PtyError::InvalidSize`]; on platforms where pseudo-terminals are not
    /// available, the backend returns a [`PtyError::Open`] error instead of
    /// panicking.
    ///
    /// # Errors
    ///
    /// Returns an error if the pty cannot be opened, the command cannot be
    /// spawned, or the reader/writer handles cannot be created.
    pub fn spawn(command: CommandBuilder, rows: u16, cols: u16) -> Result<Self, PtyError> {
        if rows == 0 || cols == 0 {
            return Err(PtyError::InvalidSize);
        }

        let program = command.get_argv().first().map_or_else(
            || "<unknown>".to_owned(),
            |arg| arg.to_string_lossy().into_owned(),
        );

        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| PtyError::Open(error.into()))?;

        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|source| PtyError::Spawn {
                program,
                source: source.into(),
            })?;
        drop(pair.slave);

        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                terminate_child(&mut child);
                return Err(PtyError::Reader(error.into()));
            }
        };
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                terminate_child(&mut child);
                return Err(PtyError::Writer(error.into()));
            }
        };

        let (sender, events) = mpsc::sync_channel(CHANNEL_CAPACITY);
        let reader_thread = match thread::Builder::new()
            .name("promptui-pty-reader".to_owned())
            .spawn(move || reader_loop(reader, sender))
        {
            Ok(handle) => handle,
            Err(error) => {
                drop(writer);
                terminate_child(&mut child);
                return Err(PtyError::ReaderThread(error));
            }
        };

        Ok(Self {
            master: pair.master,
            writer: Some(writer),
            child,
            events,
            reader_thread: Some(reader_thread),
            pending: VecDeque::new(),
            eof: false,
            reader_error: None,
            exit_status: None,
        })
    }

    /// Spawns the user's default shell in a new pseudo-terminal.
    ///
    /// # Errors
    ///
    /// See [`PtySession::spawn`].
    pub fn spawn_shell(rows: u16, cols: u16) -> Result<Self, PtyError> {
        Self::spawn(CommandBuilder::new_default_prog(), rows, cols)
    }

    /// Writes bytes to the pseudo-terminal input.
    ///
    /// Writing may block if the kernel buffer is full. Call
    /// [`PtySession::close_input`] to send EOF to the child.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::InputClosed`] if the input side has been closed, or
    /// [`PtyError::Write`] if writing fails.
    pub fn write_input(&mut self, data: &[u8]) -> Result<(), PtyError> {
        let writer = self.writer.as_mut().ok_or(PtyError::InputClosed)?;
        writer.write_all(data).map_err(PtyError::Write)?;
        writer.flush().map_err(PtyError::Write)
    }

    /// Closes the input side of the pseudo-terminal.
    ///
    /// Dropping the writer sends end-of-file to the child. Subsequent calls to
    /// [`PtySession::write_input`] return [`PtyError::InputClosed`].
    pub fn close_input(&mut self) {
        self.writer = None;
    }

    /// Returns whether the input side has been closed.
    #[must_use]
    pub fn is_input_closed(&self) -> bool {
        self.writer.is_none()
    }

    /// Resizes the pseudo-terminal.
    ///
    /// The child process is notified through the platform's window-change
    /// mechanism (for example `SIGWINCH` on Unix).
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::InvalidSize`] for a zero dimension, or
    /// [`PtyError::Resize`] if the backend rejects the resize.
    pub fn resize(&mut self, rows: u16, cols: u16) -> Result<(), PtyError> {
        if rows == 0 || cols == 0 {
            return Err(PtyError::InvalidSize);
        }
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| PtyError::Resize(error.into()))
    }

    /// Returns the pseudo-terminal's current size.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Size`] if the backend cannot report the size.
    pub fn size(&self) -> Result<PtySize, PtyError> {
        self.master
            .get_size()
            .map_err(|error| PtyError::Size(error.into()))
    }

    /// Returns the child process identifier, if the platform provides one.
    #[must_use]
    pub fn process_id(&self) -> Option<u32> {
        self.child.process_id()
    }

    /// Drains up to `max_bytes` of output without blocking.
    ///
    /// Returns an empty vector when no output is currently buffered. Bytes
    /// that do not fit in `max_bytes` remain buffered for the next call. A
    /// `max_bytes` of zero always returns an empty vector.
    pub fn read_available(&mut self, max_bytes: usize) -> Vec<u8> {
        let mut output = Vec::with_capacity(max_bytes.min(READ_CHUNK));

        while output.len() < max_bytes {
            if !self.pending.is_empty() {
                let take = (max_bytes - output.len()).min(self.pending.len());
                output.extend(self.pending.drain(..take));
                continue;
            }

            match self.events.try_recv() {
                Ok(ReaderEvent::Data(data)) => self.pending.extend(data),
                Ok(ReaderEvent::Eof) => {
                    self.eof = true;
                    break;
                }
                Ok(ReaderEvent::Error(message)) => {
                    self.eof = true;
                    self.reader_error = Some(message);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.eof = true;
                    break;
                }
            }
        }

        output
    }

    /// Drains terminal output and feeds it to an [`EmbeddedTerminal`].
    ///
    /// Returns the number of bytes that were fed.
    pub fn read_into(&mut self, terminal: &mut EmbeddedTerminal, max_bytes: usize) -> usize {
        let data = self.read_available(max_bytes);
        terminal.feed(&data);
        data.len()
    }

    /// Returns the number of bytes currently buffered for reading.
    ///
    /// This does not include bytes still in the reader thread's channel.
    #[must_use]
    pub fn buffered_len(&self) -> usize {
        self.pending.len()
    }

    /// Returns whether the reader has reached end-of-file.
    #[must_use]
    pub fn has_reached_eof(&self) -> bool {
        self.eof
    }

    /// Returns the reader thread's error, if reading failed.
    ///
    /// On some platforms reading from the master side of a pty reports an
    /// input/output error after the child exits. Such an error also marks the
    /// session as having reached end-of-file.
    #[must_use]
    pub fn reader_error(&self) -> Option<&str> {
        self.reader_error.as_deref()
    }

    /// Polls the child process without blocking.
    ///
    /// Returns `Ok(Some(status))` if the child has exited, or `Ok(None)` if it
    /// is still running. The status is cached after the first successful poll.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Wait`] if the child status cannot be queried.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, PtyError> {
        if let Some(status) = &self.exit_status {
            return Ok(Some(status.clone()));
        }
        match self.child.try_wait().map_err(PtyError::Wait)? {
            Some(status) => {
                self.exit_status = Some(status.clone());
                Ok(Some(status))
            }
            None => Ok(None),
        }
    }

    /// Returns whether the child process has exited.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Wait`] if the child status cannot be queried.
    pub fn has_exited(&mut self) -> Result<bool, PtyError> {
        self.try_wait().map(|status| status.is_some())
    }

    /// Waits for the child process to exit.
    ///
    /// This blocks until the child exits. Use [`PtySession::wait_timeout`] when
    /// a bounded wait is required. The status is cached and can be queried
    /// again later.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Wait`] if waiting fails.
    pub fn wait(&mut self) -> Result<ExitStatus, PtyError> {
        if let Some(status) = &self.exit_status {
            return Ok(status.clone());
        }
        let status = self.child.wait().map_err(PtyError::Wait)?;
        self.exit_status = Some(status.clone());
        Ok(status)
    }

    /// Waits up to `timeout` for the child process to exit.
    ///
    /// Returns `Ok(Some(status))` if the child exited in time, or `Ok(None)` if
    /// the timeout elapsed first. The method polls at a short interval and does
    /// not block indefinitely.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Wait`] if polling the child status fails.
    pub fn wait_timeout(&mut self, timeout: Duration) -> Result<Option<ExitStatus>, PtyError> {
        if let Some(status) = &self.exit_status {
            return Ok(Some(status.clone()));
        }

        let start = Instant::now();
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(Some(status));
            }
            let elapsed = start.elapsed();
            if elapsed >= timeout {
                return Ok(None);
            }
            let remaining = timeout.saturating_sub(elapsed);
            thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }

    /// Sends a termination signal to the child process.
    ///
    /// This does not wait for the child to exit; call [`PtySession::wait`] or
    /// [`PtySession::wait_timeout`] afterwards. Dropping the session also
    /// terminates the child.
    ///
    /// # Errors
    ///
    /// Returns [`PtyError::Kill`] if the signal could not be delivered.
    pub fn kill(&mut self) -> Result<(), PtyError> {
        if self.exit_status.is_some() {
            return Ok(());
        }
        self.child.kill().map_err(PtyError::Kill)
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        // Dropping the writer first sends EOF to the child, which lets
        // well-behaved programs exit without a signal.
        self.writer = None;

        if self.exit_status.is_none() {
            let terminated = self.child.kill().is_ok();

            let start = Instant::now();
            while self.exit_status.is_none() && start.elapsed() < Duration::from_secs(2) {
                match self.child.try_wait() {
                    Ok(Some(status)) => {
                        self.exit_status = Some(status);
                        break;
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(10)),
                    Err(_) => break,
                }
            }

            if self.exit_status.is_none() && terminated {
                let _ = self.child.wait();
            }
        }

        if let Some(handle) = self.reader_thread.take()
            && handle.is_finished()
        {
            let _ = handle.join();
        }
    }
}

impl fmt::Debug for PtySession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PtySession")
            .field("pid", &self.child.process_id())
            .field("exit_status", &self.exit_status)
            .field("eof", &self.eof)
            .field("pending_bytes", &self.pending.len())
            .finish_non_exhaustive()
    }
}

fn reader_loop(mut reader: Box<dyn Read + Send>, sender: SyncSender<ReaderEvent>) {
    let mut buffer = vec![0_u8; READ_CHUNK];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => {
                let _ = sender.send(ReaderEvent::Eof);
                return;
            }
            Ok(count) => {
                let Some(data) = buffer.get(..count) else {
                    let _ = sender.send(ReaderEvent::Eof);
                    return;
                };
                if sender.send(ReaderEvent::Data(data.to_vec())).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                let _ = sender.send(ReaderEvent::Error(error.to_string()));
                return;
            }
        }
    }
}

fn terminate_child(child: &mut Box<dyn Child + Send + Sync>) {
    let _ = child.kill();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
        }
    }
    let _ = child.wait();
}
