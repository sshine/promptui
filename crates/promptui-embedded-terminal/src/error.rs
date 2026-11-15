//! Errors produced by pseudo-terminal sessions.

use std::io;

use thiserror::Error;

/// A boxed error returned by the platform pseudo-terminal backend.
///
/// `portable-pty` reports most failures as `anyhow::Error`. Boxing the
/// error keeps this crate's public API independent of `anyhow` while still
/// preserving the original error as the source of a [`PtyError`].
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Errors that can occur while spawning or controlling a pseudo-terminal.
#[derive(Debug, Error)]
pub enum PtyError {
    /// A terminal size of zero rows or zero columns was requested.
    #[error("terminal dimensions must be at least 1 row by 1 column")]
    InvalidSize,

    /// The platform failed to open a pseudo-terminal pair.
    #[error("failed to open a pseudo-terminal: {0}")]
    Open(#[source] BoxError),

    /// The command could not be spawned inside the pseudo-terminal.
    #[error("failed to spawn `{program}`: {source}")]
    Spawn {
        /// The program that was being spawned.
        program: String,
        /// The underlying backend error.
        #[source]
        source: BoxError,
    },

    /// A readable handle for the pseudo-terminal could not be created.
    #[error("failed to create a pseudo-terminal reader: {0}")]
    Reader(#[source] BoxError),

    /// A writable handle for the pseudo-terminal could not be created.
    #[error("failed to create a pseudo-terminal writer: {0}")]
    Writer(#[source] BoxError),

    /// Writing input to the pseudo-terminal failed.
    #[error("failed to write to the pseudo-terminal: {0}")]
    Write(#[source] io::Error),

    /// Resizing the pseudo-terminal failed.
    #[error("failed to resize the pseudo-terminal: {0}")]
    Resize(#[source] BoxError),

    /// Reading the current pseudo-terminal size failed.
    #[error("failed to read the pseudo-terminal size: {0}")]
    Size(#[source] BoxError),

    /// Polling the child process for its exit status failed.
    #[error("failed to poll the child process: {0}")]
    Wait(#[source] io::Error),

    /// Sending a termination signal to the child process failed.
    #[error("failed to terminate the child process: {0}")]
    Kill(#[source] io::Error),

    /// The background reader thread could not be started.
    #[error("failed to start the pseudo-terminal reader thread: {0}")]
    ReaderThread(#[source] io::Error),

    /// The input side of the pseudo-terminal has been closed explicitly.
    #[error("the pseudo-terminal input side is closed")]
    InputClosed,
}
