//! Terminal notification protocols: OSC 9, OSC 777, and OSC 99.
//!
//! Notification text is human-readable and may come from untrusted sources.
//! Every helper replaces C0, DEL, and C1 control characters with spaces so a
//! title or message cannot terminate the OSC sequence or inject another one.
//! OSC 777 additionally replaces semicolons, which are its field separators.

use super::{OscError, Result, sanitize_text};
use crate::base64;

/// A terminal notification protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotificationProtocol {
    /// OSC 9, used by iTerm2, Apple Terminal, and ConEmu-compatible readers.
    Osc9,
    /// OSC 777 `notify`, used by WezTerm, VTE-family terminals, and others.
    Osc777,
    /// OSC 99, used by kitty and foot; supports separate title and body parts.
    Osc99,
}

impl NotificationProtocol {
    /// Returns the protocol's name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Osc9 => "osc9",
            Self::Osc777 => "osc777",
            Self::Osc99 => "osc99",
        }
    }
}

/// A notification with an optional title.
///
/// ```
/// use promptui_terminal::osc::Notification;
///
/// let notification = Notification::new("Build finished").with_title("CI");
/// assert_eq!(
///     notification.osc9(),
///     "\x1b]9;CI: Build finished\x1b\\"
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notification<'a> {
    /// The notification body.
    pub body: &'a str,
    /// An optional title.
    pub title: Option<&'a str>,
}

impl<'a> Notification<'a> {
    /// Creates a notification body.
    pub const fn new(body: &'a str) -> Self {
        Self { body, title: None }
    }

    /// Adds a title.
    pub const fn with_title(mut self, title: &'a str) -> Self {
        self.title = Some(title);
        self
    }

    /// Encodes an OSC 9 notification.
    ///
    /// When a title is present it is joined to the body with `": "`. If the
    /// first visible character is an ASCII digit, a space is inserted after
    /// `OSC 9;` because ConEmu-compatible terminals interpret a leading digit
    /// as a subcommand (progress, working directory, or tab title).
    pub fn osc9(&self) -> String {
        let title = self.title.map(|title| sanitize_text(title, false));
        let body = sanitize_text(self.body, false);
        let mut text = String::new();
        if let Some(title) = title
            && !title.is_empty()
        {
            text.push_str(&title);
            text.push_str(": ");
        }
        text.push_str(&body);
        let needs_leading_space = text
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit());
        let mut sequence = String::with_capacity(text.len() + 8);
        sequence.push_str("\x1b]9;");
        if needs_leading_space {
            sequence.push(' ');
        }
        sequence.push_str(&text);
        sequence.push_str("\x1b\\");
        sequence
    }

    /// Encodes an OSC 777 `notify` notification as
    /// `OSC 777 ; notify ; title ; body ST`.
    ///
    /// Semicolons and control characters in the title and body become spaces.
    pub fn osc777(&self) -> String {
        let title = sanitize_text(self.title.unwrap_or(""), true);
        let body = sanitize_text(self.body, true);
        let mut sequence = String::with_capacity(title.len() + body.len() + 20);
        sequence.push_str("\x1b]777;notify;");
        sequence.push_str(&title);
        sequence.push(';');
        sequence.push_str(&body);
        sequence.push_str("\x1b\\");
        sequence
    }

    /// Encodes OSC 99 title and body parts.
    ///
    /// Real terminals require a notification identifier so multiple parts can
    /// be associated. The `id` is restricted to a small ASCII set.
    ///
    /// ```
    /// use promptui_terminal::osc::Notification;
    ///
    /// let notification = Notification::new("Build").with_title("CI");
    /// assert_eq!(
    ///     notification.osc99("build-1").as_deref(),
    ///     Ok("\x1b]99;i=build-1:p=title:e=1:d=0;Q0k=\x1b\\\x1b]99;i=build-1:p=body:e=1:d=1;QnVpbGQ=\x1b\\")
    /// );
    /// ```
    pub fn osc99(&self, id: &str) -> Result<String> {
        validate_id(id)?;
        let mut sequence = String::new();
        if let Some(title) = self.title.filter(|title| !title.is_empty()) {
            push_osc99_part(&mut sequence, id, "title", false, title);
        }
        push_osc99_part(&mut sequence, id, "body", true, self.body);
        Ok(sequence)
    }
}

/// Encodes an OSC 9 notification.
///
/// ```
/// use promptui_terminal::notify_osc9;
///
/// assert_eq!(notify_osc9("Build finished", None), "\x1b]9;Build finished\x1b\\");
/// assert_eq!(notify_osc9("Build finished", Some("CI")), "\x1b]9;CI: Build finished\x1b\\");
/// ```
pub fn notify_osc9(body: &str, title: Option<&str>) -> String {
    let mut notification = Notification::new(body);
    if let Some(title) = title {
        notification = notification.with_title(title);
    }
    notification.osc9()
}

/// Encodes an OSC 777 notification.
///
/// ```
/// use promptui_terminal::notify_osc777;
///
/// assert_eq!(
///     notify_osc777("Build finished", Some("CI")),
///     "\x1b]777;notify;CI;Build finished\x1b\\"
/// );
/// ```
pub fn notify_osc777(body: &str, title: Option<&str>) -> String {
    let mut notification = Notification::new(body);
    if let Some(title) = title {
        notification = notification.with_title(title);
    }
    notification.osc777()
}

/// Encodes an OSC 99 notification with an identifier.
pub fn notify_osc99(id: &str, body: &str, title: Option<&str>) -> Result<String> {
    let mut notification = Notification::new(body);
    if let Some(title) = title {
        notification = notification.with_title(title);
    }
    notification.osc99(id)
}

fn push_osc99_part(sequence: &mut String, id: &str, part: &str, done: bool, text: &str) {
    sequence.push_str("\x1b]99;i=");
    sequence.push_str(id);
    sequence.push_str(":p=");
    sequence.push_str(part);
    sequence.push_str(":e=1:d=");
    sequence.push_str(if done { "1" } else { "0" });
    sequence.push(';');
    sequence.push_str(&base64::encode(text.as_bytes()));
    sequence.push_str("\x1b\\");
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(OscError::Empty("notification id"));
    }
    if id.len() > 128 {
        return Err(OscError::TooLong("notification id"));
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
    {
        return Err(OscError::Invalid(
            "notification id",
            "expected ASCII letters, digits, '.', '_', '~', or '-'",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc9_escapes_controls_and_digits() {
        assert_eq!(
            notify_osc9("4;1;50\u{9c}\u{9b}21t", None),
            "\x1b]9; 4;1;50  21t\x1b\\"
        );
        assert_eq!(
            notify_osc9("line\ntwo", Some("title\t")),
            "\x1b]9;title : line two\x1b\\"
        );
        assert_eq!(notify_osc9("done", Some("")), "\x1b]9;done\x1b\\");
    }

    #[test]
    fn osc777_escapes_field_separators() {
        assert_eq!(
            notify_osc777("build; done\n", Some("CI; title")),
            "\x1b]777;notify;CI  title;build  done \x1b\\"
        );
        assert_eq!(notify_osc777("done", None), "\x1b]777;notify;;done\x1b\\");
    }

    #[test]
    fn osc99_uses_base64_and_validates_id() {
        assert_eq!(
            notify_osc99("build-1", "Build", Some("CI")).as_deref(),
            Ok(
                "\x1b]99;i=build-1:p=title:e=1:d=0;Q0k=\x1b\\\x1b]99;i=build-1:p=body:e=1:d=1;QnVpbGQ=\x1b\\"
            )
        );
        assert!(notify_osc99("bad id", "Build", None).is_err());
        assert!(notify_osc99("", "Build", None).is_err());
    }
}
