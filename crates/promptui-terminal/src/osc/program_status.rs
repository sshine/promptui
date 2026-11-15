//! OSC 7501 program status reports.
//!
//! The protocol lets a program tell the terminal whether it is idle, working,
//! blocked, done, or has failed. See
//! <https://www.superlogical.com/rex/docs/build/program-status>.

use super::{OscError, Result, is_control};
use crate::base64;

/// The OSC 7501 capability query.
pub const PROGRAM_STATUS_QUERY: &str = "\x1b]7501;?\x1b\\";

const ID_MAX_BYTES: usize = 128;
const ID_SEGMENT_MAX_BYTES: usize = 32;
const ID_SEGMENTS_MAX: usize = 8;
const APP_MAX_BYTES: usize = 32;
const TITLE_MAX_BYTES: usize = 192;
const MESSAGE_MAX_BYTES: usize = 2_048;

/// A program state reported over OSC 7501.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ProgramState {
    /// At rest and waiting for the next instruction.
    #[default]
    Idle,
    /// Running.
    Working,
    /// Waiting for the user.
    Blocked,
    /// Finished, and the user has not seen the result yet.
    Done,
    /// Failed and stopped.
    Error,
    /// Removes the addressed record and every record beneath it.
    Clear,
}

impl ProgramState {
    /// The protocol spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
            Self::Clear => "clear",
        }
    }
}

impl std::fmt::Display for ProgramState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a program is blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgramKind {
    /// Waiting for permission.
    Permission,
    /// Waiting for an answer to a question.
    Question,
    /// Waiting for authentication.
    Auth,
}

impl ProgramKind {
    /// The protocol spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// A complete OSC 7501 program status record.
///
/// Reports replace the addressed record completely, so send every field the
/// terminal should keep on each update.
///
/// ```
/// use promptui_terminal::osc::{ProgramState, ProgramStatus};
///
/// let status = ProgramStatus::new(ProgramState::Working)
///     .with_id("build/test")
///     .with_app("cargo")
///     .with_title("Build")
///     .with_message("Compiling promptui-terminal");
/// let Ok(sequence) = status.encode() else { return };
/// assert!(sequence.starts_with("\x1b]7501;state=working:id=build/test:app=cargo:title="));
/// assert!(sequence.ends_with("\x1b\\"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramStatus {
    /// Record path such as `build/test`; `None` addresses the root record.
    pub id: Option<String>,
    /// Current state.
    pub state: ProgramState,
    /// Why the program is blocked.
    pub kind: Option<ProgramKind>,
    /// Completion percentage from 0 to 100.
    pub progress: Option<u8>,
    /// Stable program identifier such as `cargo`.
    pub app: Option<String>,
    /// Short record label.
    pub title: Option<String>,
    /// One line describing what the record is doing or waiting for.
    pub message: Option<String>,
}

impl ProgramStatus {
    /// Creates a status report for `state`.
    pub fn new(state: ProgramState) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }
    /// Sets the record path.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the program identifier.
    pub fn with_app(mut self, app: impl Into<String>) -> Self {
        self.app = Some(app.into());
        self
    }

    /// Sets the record title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the one-line message.
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Sets the blocked reason and progress.
    pub fn with_progress(mut self, progress: u8) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Sets why the program is blocked.
    pub fn with_kind(mut self, kind: ProgramKind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// Validates and encodes the report as `OSC 7501;... ST`.
    ///
    /// Titles and messages are base64-encoded, so they can contain any valid
    /// UTF-8 except control characters. Identifiers use the protocol's small
    /// ASCII alphabet.
    ///
    /// # Errors
    ///
    /// Returns [`OscError`] when the record violates a protocol rule, such as
    /// a `kind` on a non-blocked state, progress outside 0 to 100, an invalid
    /// path, or a control character in the title or message.
    pub fn encode(&self) -> Result<String> {
        self.validate()?;
        let mut sequence =
            String::with_capacity(128 + self.title.as_ref().map_or(0, String::len) * 2);
        sequence.push_str("\x1b]7501;state=");
        sequence.push_str(self.state.as_str());
        if let Some(id) = &self.id {
            sequence.push_str(":id=");
            sequence.push_str(id);
        }
        if let Some(kind) = self.kind {
            sequence.push_str(":kind=");
            sequence.push_str(kind.as_str());
        }
        if let Some(progress) = self.progress {
            sequence.push_str(":progress=");
            sequence.push_str(&progress.to_string());
        }
        if let Some(app) = &self.app {
            sequence.push_str(":app=");
            sequence.push_str(app);
        }
        if let Some(title) = &self.title {
            sequence.push_str(":title=");
            sequence.push_str(&base64::encode(title.as_bytes()));
        }
        if let Some(message) = &self.message {
            sequence.push_str(":msg=");
            sequence.push_str(&base64::encode(message.as_bytes()));
        }
        sequence.push_str("\x1b\\");
        Ok(sequence)
    }

    fn validate(&self) -> Result<()> {
        if self.state == ProgramState::Clear {
            if self.kind.is_some() || self.progress.is_some() {
                return Err(OscError::Invalid(
                    "program status",
                    "clear accepts no kind or progress",
                ));
            }
            if self.app.is_some() || self.title.is_some() || self.message.is_some() {
                return Err(OscError::Invalid(
                    "program status",
                    "clear accepts only an id",
                ));
            }
        }
        if self.kind.is_some() && self.state != ProgramState::Blocked {
            return Err(OscError::Invalid(
                "program status",
                "kind is only valid for blocked",
            ));
        }
        if let Some(progress) = self.progress {
            if progress > 100 {
                return Err(OscError::Invalid("progress", "must be between 0 and 100"));
            }
            if !matches!(self.state, ProgramState::Working | ProgramState::Blocked) {
                return Err(OscError::Invalid(
                    "program status",
                    "progress is only valid for working or blocked",
                ));
            }
        }
        if let Some(id) = &self.id {
            validate_id(id)?;
        }
        if let Some(app) = &self.app {
            validate_name(app, "app", APP_MAX_BYTES)?;
        }
        if let Some(title) = &self.title {
            validate_text(title, "title", TITLE_MAX_BYTES)?;
        }
        if let Some(message) = &self.message {
            validate_text(message, "message", MESSAGE_MAX_BYTES)?;
        }
        Ok(())
    }
}

impl From<ProgramState> for ProgramStatus {
    fn from(state: ProgramState) -> Self {
        Self::new(state)
    }
}

/// The capability information returned by an OSC 7501 query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramStatusQuery {
    /// Supported states, in the terminal's order.
    pub states: Vec<String>,
    /// Supported block kinds, in the terminal's order.
    pub kinds: Vec<String>,
}

/// Returns the OSC 7501 capability query.
pub const fn program_status_query() -> &'static str {
    PROGRAM_STATUS_QUERY
}

/// Validates and encodes a program status report.
///
/// ```
/// use promptui_terminal::osc::{ProgramState, encode_program_status};
///
/// let Ok(sequence) = encode_program_status(&ProgramState::Done.into()) else { return };
/// assert_eq!(sequence, "\x1b]7501;state=done\x1b\\");
/// ```
pub fn encode_program_status(status: &ProgramStatus) -> Result<String> {
    status.encode()
}

/// Parses an OSC 7501 query reply such as
/// `?:states=idle,working,done,blocked,error:kinds=permission,question,auth`.
///
/// Accepts the payload with or without the leading `7501;` prefix.
pub fn parse_program_status_query(payload: &str) -> Option<ProgramStatusQuery> {
    let payload = payload.strip_prefix("7501;").unwrap_or(payload);
    let fields = payload.trim_start().strip_prefix('?')?;
    let mut query = ProgramStatusQuery::default();
    for field in fields.split(':').filter(|field| !field.is_empty()) {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        let values = value
            .split(',')
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        match key {
            "states" => query.states = values,
            "kinds" => query.kinds = values,
            _ => {}
        }
    }
    Some(query)
}

/// Parses an OSC 7501 report into a [`ProgramStatus`].
///
/// Accepts the payload with or without the leading `7501;` prefix. Base64
/// title and message fields are decoded as UTF-8. Invalid fields make the
/// whole report invalid.
pub fn parse_program_status(payload: &str) -> Option<ProgramStatus> {
    let payload = payload.strip_prefix("7501;").unwrap_or(payload);
    if payload.starts_with('?') {
        return None;
    }
    let mut status = ProgramStatus::default();
    let mut saw_state = false;
    for field in payload.split(':') {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        match key {
            "state" => {
                status.state = parse_state(value)?;
                saw_state = true;
            }
            "id" => status.id = Some(value.to_owned()),
            "kind" => status.kind = Some(parse_kind(value)?),
            "progress" => status.progress = Some(value.parse().ok()?),
            "app" => status.app = Some(value.to_owned()),
            "title" => status.title = Some(decode_utf8(value)?),
            "msg" => status.message = Some(decode_utf8(value)?),
            _ => {}
        }
    }
    if !saw_state {
        return None;
    }
    Some(status)
}

fn parse_state(value: &str) -> Option<ProgramState> {
    Some(match value {
        "idle" => ProgramState::Idle,
        "working" => ProgramState::Working,
        "blocked" => ProgramState::Blocked,
        "done" => ProgramState::Done,
        "error" => ProgramState::Error,
        "clear" => ProgramState::Clear,
        _ => return None,
    })
}

fn parse_kind(value: &str) -> Option<ProgramKind> {
    Some(match value {
        "permission" => ProgramKind::Permission,
        "question" => ProgramKind::Question,
        "auth" => ProgramKind::Auth,
        _ => return None,
    })
}

fn decode_utf8(value: &str) -> Option<String> {
    String::from_utf8(base64::decode(value)?).ok()
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(OscError::Empty("program status id"));
    }
    if id.len() > ID_MAX_BYTES {
        return Err(OscError::TooLong("program status id"));
    }
    let segments = id.split('/').collect::<Vec<_>>();
    if segments.len() > ID_SEGMENTS_MAX {
        return Err(OscError::Invalid(
            "program status id",
            "at most 8 slash-separated segments",
        ));
    }
    for segment in segments {
        validate_name(segment, "program status id segment", ID_SEGMENT_MAX_BYTES)?;
    }
    Ok(())
}

fn validate_name(value: &str, field: &'static str, max: usize) -> Result<()> {
    if value.is_empty() {
        return Err(OscError::Empty(field));
    }
    if value.len() > max {
        return Err(OscError::TooLong(field));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-'))
    {
        return Err(OscError::Invalid(
            field,
            "expected ASCII letters, digits, '.', '_', '+', or '-'",
        ));
    }
    Ok(())
}

fn validate_text(value: &str, field: &'static str, max: usize) -> Result<()> {
    if value.len() > max {
        return Err(OscError::TooLong(field));
    }
    if value.chars().any(is_control) {
        return Err(OscError::ControlCharacter(field));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_encoding_and_order() {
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
    }

    #[test]
    fn validates_protocol_rules() {
        assert!(
            ProgramStatus::new(ProgramState::Working)
                .with_kind(ProgramKind::Permission)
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
            ProgramStatus::new(ProgramState::Done)
                .with_progress(10)
                .encode()
                .is_err()
        );
        assert!(
            ProgramStatus::new(ProgramState::Clear)
                .with_id("build")
                .encode()
                .is_ok()
        );
        assert!(
            ProgramStatus::new(ProgramState::Clear)
                .with_app("cargo")
                .encode()
                .is_err()
        );
        assert!(
            ProgramStatus::new(ProgramState::Done)
                .with_title("line\nbreak")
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
    }

    #[test]
    fn parses_query_and_report() {
        let query = parse_program_status_query(
            "7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth",
        );
        assert_eq!(
            query,
            Some(ProgramStatusQuery {
                states: vec![
                    "idle".into(),
                    "working".into(),
                    "done".into(),
                    "blocked".into(),
                    "error".into()
                ],
                kinds: vec!["permission".into(), "question".into(), "auth".into()],
            })
        );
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
}
