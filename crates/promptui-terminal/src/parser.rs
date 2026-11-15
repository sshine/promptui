//! Incremental parser for terminal capability responses.
//!
//! Terminal replies arrive in arbitrary chunks. A query and its reply may be
//! split across reads, and unrelated keyboard input may be interleaved. The
//! parser buffers only incomplete control sequences, ignores ordinary text,
//! discards malformed and unknown sequences, and never panics on input.
//!
//! ```
//! use promptui_terminal::{Capabilities, Parser};
//!
//! let mut parser = Parser::new();
//! let mut caps = Capabilities::default();
//!
//! let events = parser.push_into(b"\x1b]11;rgb:0000/0000/0000\x1b", &mut caps);
//! assert!(events.is_empty()); // sequence is incomplete
//! let events = parser.push_into(b"\\", &mut caps);
//! assert_eq!(events.len(), 1);
//! assert_eq!(caps.theme, promptui_terminal::ThemeMode::Dark);
//! ```

use std::fmt;

use crate::capabilities::Capabilities;
use crate::color::Rgb;
use crate::osc::{
    ClipboardTarget, Iterm2ImageData, NotificationProtocol, PointerShape, ProgramStatus,
    ProgramStatusQuery, ThemeColorSlot, parse_clipboard_payload, parse_iterm2_file,
    parse_program_status, parse_program_status_query, parse_theme_response,
};

const DEFAULT_MAX_BUFFER: usize = 8_192;

/// The DECRPM state of a terminal mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecrpmStatus {
    /// The terminal does not recognize the mode.
    Unrecognized,
    /// The mode is set.
    Set,
    /// The mode is reset.
    Reset,
    /// The mode is permanently set.
    PermanentlySet,
    /// The mode is permanently reset.
    PermanentlyReset,
}

impl DecrpmStatus {
    /// Parses a numeric DECRPM status value (`0..=4`).
    pub const fn from_value(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Unrecognized,
            1 => Self::Set,
            2 => Self::Reset,
            3 => Self::PermanentlySet,
            4 => Self::PermanentlyReset,
            _ => return None,
        })
    }

    /// Parses an ASCII DECRPM status digit (`b'0'..=b'4'`).
    pub const fn from_digit(digit: u8) -> Option<Self> {
        if digit.is_ascii_digit() {
            Self::from_value(digit - b'0')
        } else {
            None
        }
    }

    /// Whether the mode is implemented (set, reset, or permanently set).
    pub const fn is_supported(self) -> bool {
        matches!(self, Self::Set | Self::Reset | Self::PermanentlySet)
    }

    /// Whether the mode is currently set.
    pub const fn is_set(self) -> bool {
        matches!(self, Self::Set | Self::PermanentlySet)
    }
}

/// An XTGETTCAP reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermcapReply {
    /// The decoded capability name, such as `RGB`, `Tc`, or `Ms`.
    pub name: String,
    /// The decoded capability value, when the terminal supplied one.
    pub value: Option<String>,
    /// Whether the terminal reported the capability as present.
    pub supported: bool,
}

/// A parsed notification sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationEvent {
    /// The protocol that carried the notification.
    pub protocol: NotificationProtocol,
    /// The title, when the protocol has one.
    pub title: Option<String>,
    /// The notification body.
    pub body: String,
}

/// A parsed OSC 52 clipboard sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEvent {
    /// The selected clipboard.
    pub target: ClipboardTarget,
    /// Decoded clipboard bytes; empty for a clear request.
    pub data: Vec<u8>,
}

/// A response parsed from the terminal input stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Primary device attributes: `CSI ? params c`.
    Da1 {
        /// The reported attribute numbers.
        params: Vec<u16>,
    },
    /// `XTVERSION` terminal name and version.
    XtVersion {
        /// The terminal name.
        name: String,
        /// The terminal version, possibly empty.
        version: String,
    },
    /// An `XTGETTCAP` reply.
    XtGetTcap(TermcapReply),
    /// A DECRPM mode report.
    Decrpm {
        /// The mode number.
        mode: u16,
        /// The mode state.
        status: DecrpmStatus,
    },
    /// An OSC 10/11/12 color response.
    ThemeColor {
        /// Which color was reported.
        slot: ThemeColorSlot,
        /// The parsed color.
        color: Rgb,
    },
    /// A Kitty keyboard protocol query reply.
    KittyKeyboard {
        /// The reported progressive-enhancement flags.
        flags: u32,
    },
    /// A Kitty graphics protocol reply.
    KittyGraphics {
        /// Whether the reply was `OK`.
        ok: bool,
        /// The reply text after `G<metadata>;`.
        message: String,
    },
    /// An OSC 8 hyperlink sequence.
    Hyperlink {
        /// The link target, or `None` for a close sequence.
        url: Option<String>,
        /// The optional `id=` parameter.
        id: Option<String>,
    },
    /// An OSC 9 or OSC 777 notification.
    Notification(NotificationEvent),
    /// An OSC 7501 capability query reply.
    ProgramStatusSupport(ProgramStatusQuery),
    /// An OSC 7501 program status report.
    ProgramStatus(ProgramStatus),
    /// An OSC 22 pointer shape, or `None` for a reset.
    PointerShape(Option<PointerShape>),
    /// An OSC 52 clipboard sequence.
    Clipboard(ClipboardEvent),
    /// An iTerm2 `OSC 1337;Capabilities=` reply.
    Iterm2Capabilities {
        /// Whether the feature bitmap contains the notification feature.
        notifications: bool,
    },
    /// An iTerm2 `OSC 1337;File=` image.
    Iterm2Image {
        /// The parsed image.
        data: Iterm2ImageData,
    },
    /// A notification capability query reply.
    NotificationQuery {
        /// The protocol that answered.
        protocol: NotificationProtocol,
    },
}

impl Event {
    /// Returns the event name for diagnostics.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Da1 { .. } => "da1",
            Self::XtVersion { .. } => "xtversion",
            Self::XtGetTcap(_) => "xtgettcap",
            Self::Decrpm { .. } => "decrpm",
            Self::ThemeColor { .. } => "theme-color",
            Self::KittyKeyboard { .. } => "kitty-keyboard",
            Self::KittyGraphics { .. } => "kitty-graphics",
            Self::Hyperlink { .. } => "hyperlink",
            Self::Notification(_) => "notification",
            Self::ProgramStatusSupport(_) => "program-status-support",
            Self::ProgramStatus(_) => "program-status",
            Self::PointerShape(_) => "pointer-shape",
            Self::Clipboard(_) => "clipboard",
            Self::Iterm2Capabilities { .. } => "iterm2-capabilities",
            Self::Iterm2Image { .. } => "iterm2-image",
            Self::NotificationQuery { .. } => "notification-query",
        }
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An incremental parser for terminal capability responses.
///
/// The parser is bounded: at most [`Parser::max_buffer`] bytes are retained for
/// an incomplete sequence. A sequence that never terminates is discarded once
/// it exceeds the bound, and parsing resumes at the next escape byte.
#[derive(Debug, Clone)]
pub struct Parser {
    pending: Vec<u8>,
    max_buffer: usize,
    discarded: u64,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    /// Creates a parser with the default 8 KiB buffer bound.
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
            max_buffer: DEFAULT_MAX_BUFFER,
            discarded: 0,
        }
    }

    /// Creates a parser with a custom buffer bound.
    ///
    /// A bound of zero is treated as one byte.
    pub fn with_max_buffer(max_buffer: usize) -> Self {
        Self {
            pending: Vec::new(),
            max_buffer: max_buffer.max(1),
            discarded: 0,
        }
    }

    /// The maximum number of incomplete bytes retained.
    pub const fn max_buffer(&self) -> usize {
        self.max_buffer
    }

    /// The number of bytes discarded because a sequence exceeded the bound.
    pub const fn discarded(&self) -> u64 {
        self.discarded
    }

    /// The currently buffered incomplete bytes.
    pub fn pending(&self) -> &[u8] {
        &self.pending
    }

    /// Clears all buffered bytes without resetting counters.
    pub fn reset(&mut self) {
        self.pending.clear();
    }

    /// Feeds a chunk and returns every complete event it contains.
    ///
    /// Incomplete sequences are retained for the next call. Ordinary text
    /// between control sequences is ignored.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.append_bounded(bytes);
        let mut events = Vec::new();
        loop {
            let Some(escape) = self.pending.iter().position(|byte| *byte == 0x1b) else {
                self.pending.clear();
                break;
            };
            if escape > 0 {
                self.pending.drain(..escape);
            }
            if self.pending.len() < 2 {
                break;
            }
            let step = match self.pending[1] {
                b'[' => self.parse_csi(),
                b']' => self.parse_osc(),
                b'P' | b'_' => self.parse_string_control(self.pending[1]),
                _ => ScanResult::Drain {
                    bytes: 1,
                    event: None,
                },
            };
            match step {
                ScanResult::Drain { bytes, event } => {
                    self.pending.drain(..bytes.min(self.pending.len()));
                    if let Some(event) = event {
                        events.push(event);
                    }
                }
                ScanResult::Incomplete => {
                    if self.pending.len() >= self.max_buffer {
                        tracing::debug!(
                            buffered = self.pending.len(),
                            "discarding unterminated terminal capability response"
                        );
                        self.discarded = self.discarded.saturating_add(1);
                        self.pending.drain(..1);
                        continue;
                    }
                    break;
                }
            }
        }
        events
    }

    /// Feeds a chunk, applies every event to `capabilities`, and returns them.
    pub fn push_into(&mut self, bytes: &[u8], capabilities: &mut Capabilities) -> Vec<Event> {
        let events = self.push(bytes);
        for event in &events {
            capabilities.apply(event);
        }
        events
    }

    fn append_bounded(&mut self, bytes: &[u8]) {
        if bytes.len() >= self.max_buffer {
            self.discarded = self
                .discarded
                .saturating_add((bytes.len() - self.max_buffer) as u64);
            self.pending.clear();
            self.pending
                .extend_from_slice(&bytes[bytes.len() - self.max_buffer..]);
            return;
        }
        let overflow = self
            .pending
            .len()
            .saturating_add(bytes.len())
            .saturating_sub(self.max_buffer);
        if overflow > 0 {
            self.discarded = self.discarded.saturating_add(overflow as u64);
            self.pending.drain(..overflow.min(self.pending.len()));
        }
        self.pending.extend_from_slice(bytes);
    }

    fn parse_csi(&self) -> ScanResult {
        let mut index = 2;
        while index < self.pending.len() {
            let byte = self.pending[index];
            if byte == 0x1b {
                return ScanResult::Drain {
                    bytes: index,
                    event: None,
                };
            }
            if (0x40..=0x7e).contains(&byte) {
                let sequence = &self.pending[..=index];
                return ScanResult::Drain {
                    bytes: index + 1,
                    event: parse_csi_sequence(sequence),
                };
            }
            if !(0x20..=0x3f).contains(&byte) {
                return ScanResult::Drain {
                    bytes: index + 1,
                    event: None,
                };
            }
            index += 1;
        }
        ScanResult::Incomplete
    }

    fn parse_osc(&self) -> ScanResult {
        self.parse_string_terminator(2)
    }

    fn parse_string_control(&self, _kind: u8) -> ScanResult {
        self.parse_string_terminator(2)
    }

    fn parse_string_terminator(&self, start: usize) -> ScanResult {
        let mut index = start;
        while index < self.pending.len() {
            match self.pending[index] {
                0x07 => {
                    let event = self.parse_string_payload(start, index);
                    return ScanResult::Drain {
                        bytes: index + 1,
                        event,
                    };
                }
                0x1b => {
                    if index + 1 >= self.pending.len() {
                        return ScanResult::Incomplete;
                    }
                    if self.pending[index + 1] == b'\\' {
                        let event = self.parse_string_payload(start, index);
                        return ScanResult::Drain {
                            bytes: index + 2,
                            event,
                        };
                    }
                    return ScanResult::Drain {
                        bytes: index,
                        event: None,
                    };
                }
                _ => index += 1,
            }
        }
        ScanResult::Incomplete
    }

    fn parse_string_payload(&self, start: usize, end: usize) -> Option<Event> {
        let kind = *self.pending.get(1)?;
        let payload = std::str::from_utf8(&self.pending[start..end]).ok()?;
        match kind {
            b']' => parse_osc_payload(payload),
            b'P' => parse_dcs_payload(payload),
            b'_' => parse_apc_payload(payload),
            _ => None,
        }
    }
}

enum ScanResult {
    Drain { bytes: usize, event: Option<Event> },
    Incomplete,
}

fn parse_csi_sequence(sequence: &[u8]) -> Option<Event> {
    let final_byte = *sequence.last()?;
    let parameters = std::str::from_utf8(&sequence[2..sequence.len() - 1]).ok()?;
    match final_byte {
        b'c' => parse_da1(parameters),
        b'u' => parse_kitty_keyboard(parameters),
        b'y' => parse_decrpm(parameters),
        _ => None,
    }
}

fn parse_da1(parameters: &str) -> Option<Event> {
    let parameters = parameters.strip_prefix('?')?;
    let params = if parameters.is_empty() {
        Vec::new()
    } else {
        parameters
            .split(';')
            .filter(|value| !value.is_empty())
            .map(|value| value.parse::<u16>().ok())
            .collect::<Option<Vec<_>>>()?
    };
    Some(Event::Da1 { params })
}

fn parse_kitty_keyboard(parameters: &str) -> Option<Event> {
    let parameters = parameters.strip_prefix('?')?;
    let flags = parameters
        .split(';')
        .next()
        .filter(|value| !value.is_empty())
        .map_or(Some(0), |value| value.parse::<u32>().ok())?;
    Some(Event::KittyKeyboard { flags })
}

fn parse_decrpm(parameters: &str) -> Option<Event> {
    let parameters = parameters.strip_prefix('?')?.strip_suffix('$')?;
    let (mode, status) = parameters.split_once(';')?;
    let mode = mode.parse::<u16>().ok()?;
    let status = status.parse::<u16>().ok()?;
    let status = DecrpmStatus::from_value(u8::try_from(status).ok()?)?;
    Some(Event::Decrpm { mode, status })
}

fn parse_osc_payload(payload: &str) -> Option<Event> {
    let (code, rest) = payload.split_once(';')?;
    match code {
        "8" => parse_hyperlink(rest),
        "9" => Some(Event::Notification(NotificationEvent {
            protocol: NotificationProtocol::Osc9,
            title: None,
            body: rest.to_owned(),
        })),
        "777" => parse_osc777(rest),
        "7501" => {
            if rest.trim_start().starts_with('?') {
                parse_program_status_query(rest).map(Event::ProgramStatusSupport)
            } else {
                parse_program_status(rest).map(Event::ProgramStatus)
            }
        }
        "22" => Some(Event::PointerShape(if rest.trim().is_empty() {
            None
        } else {
            Some(PointerShape::parse(rest.trim())?)
        })),
        "10" | "11" | "12" => {
            let (slot, color) = parse_theme_response(payload)?;
            Some(Event::ThemeColor { slot, color })
        }
        "52" => parse_clipboard_payload(rest)
            .map(|(target, data)| Event::Clipboard(ClipboardEvent { target, data })),
        "1337" => parse_osc1337(rest),
        "99" => {
            if rest.contains("p=?") {
                Some(Event::NotificationQuery {
                    protocol: NotificationProtocol::Osc99,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_hyperlink(rest: &str) -> Option<Event> {
    let (parameters, url) = rest.split_once(';')?;
    let url = if url.is_empty() {
        None
    } else {
        if url.chars().any(char::is_control) {
            return None;
        }
        Some(url.to_owned())
    };
    let id = parameters.split(':').find_map(|parameter| {
        parameter
            .strip_prefix("id=")
            .filter(|id| !id.is_empty() && !id.chars().any(char::is_control))
            .map(str::to_owned)
    });
    Some(Event::Hyperlink { url, id })
}

fn parse_osc777(rest: &str) -> Option<Event> {
    let mut parts = rest.splitn(3, ';');
    if parts.next()? != "notify" {
        return None;
    }
    let title = parts.next()?;
    let body = parts.next().unwrap_or("");
    Some(Event::Notification(NotificationEvent {
        protocol: NotificationProtocol::Osc777,
        title: Some(title.to_owned()).filter(|title| !title.is_empty()),
        body: body.to_owned(),
    }))
}

fn parse_osc1337(rest: &str) -> Option<Event> {
    if let Some(capabilities) = rest.strip_prefix("Capabilities=") {
        return Some(Event::Iterm2Capabilities {
            notifications: feature_code_present(capabilities, "No"),
        });
    }
    if rest.starts_with("File=") {
        return parse_iterm2_file(rest).map(|data| Event::Iterm2Image { data });
    }
    None
}

fn parse_dcs_payload(payload: &str) -> Option<Event> {
    if let Some(version) = payload.strip_prefix(">|") {
        let (name, version) = parse_xtversion(version);
        if name.is_empty() {
            return None;
        }
        return Some(Event::XtVersion { name, version });
    }
    if let Some(rest) = payload.strip_prefix("1+r") {
        return parse_xtgettcap(rest, true);
    }
    if let Some(rest) = payload.strip_prefix("0+r") {
        return parse_xtgettcap(rest, false);
    }
    None
}

fn parse_xtgettcap(rest: &str, supported: bool) -> Option<Event> {
    let (name, value) = match rest.split_once('=') {
        Some((name, value)) => (decode_hex(name)?, Some(decode_hex(value)?)),
        None => (decode_hex(rest)?, None),
    };
    if name.is_empty() {
        return None;
    }
    Some(Event::XtGetTcap(TermcapReply {
        name,
        value,
        supported,
    }))
}

fn parse_apc_payload(payload: &str) -> Option<Event> {
    let payload = payload.strip_prefix('G')?;
    let (_, message) = payload.split_once(';')?;
    Some(Event::KittyGraphics {
        ok: message == "OK",
        message: message.to_owned(),
    })
}

fn parse_xtversion(value: &str) -> (String, String) {
    let value = value.trim();
    if let Some((name, rest)) = value.split_once('(')
        && let Some(version) = rest.strip_suffix(')')
    {
        return (truncate_boundary(name, 64), truncate_boundary(version, 32));
    }
    if let Some((name, version)) = value.split_once(' ') {
        return (truncate_boundary(name, 64), truncate_boundary(version, 32));
    }
    (truncate_boundary(value, 64), String::new())
}

fn truncate_boundary(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_owned();
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn decode_hex(value: &str) -> Option<String> {
    if !value.len().is_multiple_of(2) || !value.is_ascii() {
        return None;
    }
    let mut bytes = Vec::with_capacity(value.len() / 2);
    let raw = value.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        let pair = std::str::from_utf8(&raw[index..index + 2]).ok()?;
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
        index += 2;
    }
    String::from_utf8(bytes).ok()
}

fn feature_code_present(features: &str, code: &str) -> bool {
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
        if &features[start..index] == code {
            return true;
        }
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_split_sequences() {
        let mut parser = Parser::new();
        assert!(parser.push(b"\x1b]11;rgb:00").is_empty());
        assert!(parser.push(b"00/0000").is_empty());
        let events = parser.push(b"/0000\x1b\\");
        let [Event::ThemeColor { slot, color }] = events.as_slice() else {
            panic!("unexpected events: {events:?}");
        };
        assert_eq!(*slot, ThemeColorSlot::Background);
        assert_eq!(*color, Rgb::new(0, 0, 0));
    }

    #[test]
    fn parses_split_csi() {
        let mut parser = Parser::new();
        assert!(parser.push(b"\x1b[?20").is_empty());
        let events = parser.push(b"26;1$y");
        assert_eq!(
            events,
            vec![Event::Decrpm {
                mode: 2026,
                status: DecrpmStatus::Set,
            }]
        );
    }

    #[test]
    fn parses_dcs_and_apc() {
        let mut parser = Parser::new();
        let events = parser.push(b"\x1bP>|ghostty 1.1.3\x1b\\\x1b_Gi=1;OK\x1b\\");
        assert_eq!(
            events,
            vec![
                Event::XtVersion {
                    name: "ghostty".to_owned(),
                    version: "1.1.3".to_owned(),
                },
                Event::KittyGraphics {
                    ok: true,
                    message: "OK".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn parses_xtgettcap() {
        let mut parser = Parser::new();
        let events = parser.push(b"\x1bP1+r524742=74727565\x1b\\\x1bP0+r5463\x1b\\");
        assert_eq!(
            events,
            vec![
                Event::XtGetTcap(TermcapReply {
                    name: "RGB".to_owned(),
                    value: Some("true".to_owned()),
                    supported: true,
                }),
                Event::XtGetTcap(TermcapReply {
                    name: "Tc".to_owned(),
                    value: None,
                    supported: false,
                }),
            ]
        );
    }

    #[test]
    fn ignores_malformed_and_unknown() {
        let mut parser = Parser::new();
        assert!(parser.push(b"ordinary text").is_empty());
        assert_eq!(
            parser.push(b"\x1b[?999;1$y"),
            vec![Event::Decrpm {
                mode: 999,
                status: DecrpmStatus::Set,
            }]
        );
        assert!(parser.push(b"\x1b]999;nope\x1b\\").is_empty());
        assert!(
            parser
                .push(b"\x1b]8;;https://example.com/\x01evil\x1b\\")
                .is_empty()
        );
        assert!(parser.push(b"\x1b[?").is_empty());
        assert!(
            parser
                .push(b"1234567890123456789012345678901234567890")
                .is_empty()
        );
        assert!(parser.push(b"c").is_empty());
    }

    #[test]
    fn preserves_bound_and_resyncs() {
        let mut parser = Parser::with_max_buffer(32);
        parser.push(b"\x1b]11;rgb:0000/0000");
        assert!(parser.pending().len() < 32);
        let events = parser.push(b"/0000\x1b\\");
        assert_eq!(
            events,
            vec![Event::ThemeColor {
                slot: ThemeColorSlot::Background,
                color: Rgb::new(0, 0, 0),
            }]
        );

        let mut parser = Parser::with_max_buffer(16);
        parser.push(b"\x1b]11;unterminated");
        assert!(parser.pending().len() <= 16);
        assert!(parser.discarded() > 0);
        let events = parser.push(b"\x1b[?2026;2$y");
        assert_eq!(
            events,
            vec![Event::Decrpm {
                mode: 2026,
                status: DecrpmStatus::Reset,
            }]
        );
    }

    #[test]
    fn parses_hyperlinks_and_pointer_and_status() {
        let mut parser = Parser::new();
        let events = parser.push(
            b"\x1b]8;id=row-7;https://example.com\x1b\\\x1b]8;;\x1b\\\x1b]22;pointer\x1b\\\x1b]7501;?:states=idle,working\x1b\\",
        );
        assert_eq!(
            events,
            vec![
                Event::Hyperlink {
                    url: Some("https://example.com".to_owned()),
                    id: Some("row-7".to_owned()),
                },
                Event::Hyperlink {
                    url: None,
                    id: None,
                },
                Event::PointerShape(Some(PointerShape::Pointer)),
                Event::ProgramStatusSupport(ProgramStatusQuery {
                    states: vec!["idle".to_owned(), "working".to_owned()],
                    kinds: Vec::new(),
                }),
            ]
        );
    }
}
