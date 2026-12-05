use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Widget};
use unicode_width::UnicodeWidthStr;

use crate::input::Input;
use crate::theme::Theme;
use crate::widgets::padding::Padding;

/// What a [`ConfirmDialog`] consumed from a key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    /// The confirm key was pressed.
    Confirm,
    /// The cancel/dismiss key was pressed.
    Cancel,
    /// The key was not a dialog key.
    None,
}

/// A raw key shortcut for dialogs.
///
/// [`Input`] cannot represent every shortcut: promptui maps Ctrl+C to
/// [`Input::Esc`], so a dialog that confirms on Ctrl+C must be able to match
/// the raw event first. A shortcut matches the key code and modifiers exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyShortcut {
    /// The key code to match.
    pub code: KeyCode,
    /// The modifiers to match exactly.
    pub modifiers: KeyModifiers,
}

impl KeyShortcut {
    /// Creates a shortcut.
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self { code, modifiers }
    }

    /// Creates a shortcut for a bare character.
    pub const fn char(ch: char) -> Self {
        Self::new(KeyCode::Char(ch), KeyModifiers::NONE)
    }

    /// Creates a shortcut for Ctrl+character.
    pub const fn ctrl(ch: char) -> Self {
        Self::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    /// Whether `key` matches this shortcut.
    pub fn matches(self, key: KeyEvent) -> bool {
        self.code == key.code && self.modifiers == key.modifiers
    }
}

/// A centered confirmation modal over a dimmed background.
///
/// The dialog is presentation and key interpretation only; it does not own
/// open/closed state, so the caller decides when to show it. Rendering fills a
/// centered box with the theme's element background, optionally bordered, and
/// dims every cell in the frame outside it. Title and body text are rendered
/// with Ratatui lines, which are display-width aware.
///
/// The confirm and cancel keys are configurable [`Input`]s. For shortcuts that
/// promptui's input layer maps elsewhere (notably Ctrl+C), set a raw
/// [`KeyShortcut`] and call [`ConfirmDialog::handle_key`].
///
/// # Example
///
/// ```
/// use promptui_core::input::Input;
/// use promptui_core::theme::Theme;
/// use promptui_core::widgets::confirm_dialog::{ConfirmAction, ConfirmDialog};
///
/// let mut dialog = ConfirmDialog::new(
///     Theme::default(),
///     "Quit?",
///     "Do you want to quit?\nConfirm by pressing ^C again.",
/// );
/// dialog.set_confirm_key(Input::Char('y'));
/// assert_eq!(dialog.handle_input(Input::Char('y')), ConfirmAction::Confirm);
/// assert_eq!(dialog.handle_input(Input::Esc), ConfirmAction::Cancel);
/// ```
pub struct ConfirmDialog {
    theme: Theme,
    title: String,
    body: String,
    confirm_key: Input,
    cancel_key: Input,
    confirm_shortcut: Option<KeyShortcut>,
    cancel_shortcut: Option<KeyShortcut>,
    border: bool,
    border_color: Color,
    alignment: Alignment,
    padding: Padding,
    dim_background: bool,
}

impl ConfirmDialog {
    /// Creates a bordered dialog with centered text.
    ///
    /// `body` may contain newlines. The default confirm key is Enter and the
    /// default cancel/dismiss key is Esc.
    pub fn new(theme: Theme, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            theme,
            title: title.into(),
            body: body.into(),
            confirm_key: Input::Enter,
            cancel_key: Input::Esc,
            confirm_shortcut: None,
            cancel_shortcut: None,
            border: true,
            border_color: theme.primary,
            alignment: Alignment::Center,
            padding: Padding::symmetric(2, 1),
            dim_background: true,
        }
    }

    /// The dialog title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Replaces the title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// The body text, including newlines.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Replaces the body text. Newlines create separate lines.
    pub fn set_body(&mut self, body: impl Into<String>) {
        self.body = body.into();
    }

    /// The key that confirms.
    pub fn confirm_key(&self) -> Input {
        self.confirm_key
    }

    /// Sets the key that confirms.
    pub fn set_confirm_key(&mut self, input: Input) {
        self.confirm_key = input;
    }

    /// The key that cancels or dismisses.
    pub fn cancel_key(&self) -> Input {
        self.cancel_key
    }

    /// Sets the key that cancels or dismisses.
    pub fn set_cancel_key(&mut self, input: Input) {
        self.cancel_key = input;
    }

    /// Sets a raw confirm shortcut, checked before the [`Input`] key.
    pub fn set_confirm_shortcut(&mut self, shortcut: KeyShortcut) {
        self.confirm_shortcut = Some(shortcut);
    }

    /// Sets a raw cancel shortcut, checked before the [`Input`] key.
    pub fn set_cancel_shortcut(&mut self, shortcut: KeyShortcut) {
        self.cancel_shortcut = Some(shortcut);
    }

    /// Whether a border is drawn.
    pub fn has_border(&self) -> bool {
        self.border
    }

    /// Enables or disables the border.
    pub fn set_border(&mut self, border: bool) {
        self.border = border;
    }

    /// The border color.
    pub fn border_color(&self) -> Color {
        self.border_color
    }

    /// Sets the border color.
    pub fn set_border_color(&mut self, color: Color) {
        self.border_color = color;
    }

    /// The text alignment used for the title and body.
    pub fn alignment(&self) -> Alignment {
        self.alignment
    }

    /// Sets the text alignment.
    pub fn set_alignment(&mut self, alignment: Alignment) {
        self.alignment = alignment;
    }

    /// The padding between the border and the text.
    pub fn padding(&self) -> Padding {
        self.padding
    }

    /// Sets the padding between the border and the text.
    pub fn set_padding(&mut self, padding: Padding) {
        self.padding = padding;
    }

    /// Whether the frame behind the dialog is dimmed.
    pub fn dims_background(&self) -> bool {
        self.dim_background
    }

    /// Enables or disables dimming the rest of the frame.
    pub fn set_dim_background(&mut self, dim: bool) {
        self.dim_background = dim;
    }

    /// Handles a promptui [`Input`] key. Non-dialog keys return
    /// [`ConfirmAction::None`].
    pub fn handle_input(&mut self, input: Input) -> ConfirmAction {
        if input == self.confirm_key {
            ConfirmAction::Confirm
        } else if input == self.cancel_key {
            ConfirmAction::Cancel
        } else {
            ConfirmAction::None
        }
    }

    /// Handles a raw key event, checking configured [`KeyShortcut`]s first.
    ///
    /// This exists for shortcuts such as Ctrl+C that [`Input`] maps to another
    /// key. When no raw shortcut matches, the event is interpreted through
    /// [`Input::from`] and [`ConfirmDialog::handle_input`].
    pub fn handle_key(&mut self, key: KeyEvent) -> ConfirmAction {
        if let Some(shortcut) = self.confirm_shortcut
            && shortcut.matches(key)
        {
            return ConfirmAction::Confirm;
        }
        if let Some(shortcut) = self.cancel_shortcut
            && shortcut.matches(key)
        {
            return ConfirmAction::Cancel;
        }
        self.handle_input(Input::from(key))
    }

    /// The centered rectangle this dialog would occupy in `area`.
    ///
    /// Returns `None` when the dialog cannot fit. The dialog is sized to its
    /// widest body line (or title when unbordered) plus padding and border, and
    /// clamped to `area`.
    pub fn area(&self, area: Rect) -> Option<Rect> {
        if area.width == 0 || area.height == 0 {
            return None;
        }

        let body_lines = self.body_lines();
        let body_width = body_lines
            .iter()
            .map(|line| UnicodeWidthStr::width(*line))
            .max()
            .unwrap_or(0);
        let title_width = UnicodeWidthStr::width(self.title.as_str());
        let title_in_content = !self.border && !self.title.is_empty();
        let content_width = body_width.max(if title_in_content || body_width == 0 {
            title_width
        } else {
            0
        });
        if content_width == 0 {
            return None;
        }
        let border_rows = u16::from(self.border) * 2;
        let title_rows = u16::from(title_in_content);
        let content_height = body_lines.len() as u16 + title_rows;
        let width = content_width
            .saturating_add(usize::from(self.padding.horizontal()))
            .saturating_add(usize::from(border_rows))
            .min(usize::from(area.width)) as u16;
        let height = content_height
            .saturating_add(self.padding.vertical())
            .saturating_add(border_rows)
            .min(area.height);
        if width == 0 || height == 0 || (self.border && (width < 3 || height < 3)) {
            return None;
        }

        let x = area.x + area.width.saturating_sub(width) / 2;
        let y = area.y + area.height.saturating_sub(height) / 2;
        Some(Rect::new(x, y, width, height))
    }

    /// Renders the dialog and returns the rectangle it occupied.
    ///
    /// Every cell in `area` is dimmed first when background dimming is enabled,
    /// then the dialog box is drawn on top.
    pub fn render(&self, area: Rect, buf: &mut Buffer) -> Option<Rect> {
        let dialog = self.area(area)?;

        if self.dim_background {
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(cell.style().add_modifier(Modifier::DIM));
                    }
                }
            }
        }

        let bg = Style::default()
            .bg(self.theme.element_bg)
            .remove_modifier(Modifier::DIM);
        fill_rect(buf, dialog, bg);

        let inner = if self.border {
            let border_style = Style::default()
                .fg(self.border_color)
                .bg(self.theme.element_bg);
            let mut block = Block::default()
                .borders(Borders::ALL)
                .border_style(border_style)
                .style(bg);
            if !self.title.is_empty() {
                block = block.title(self.title.as_str()).title_style(
                    Style::default()
                        .fg(self.border_color)
                        .bg(self.theme.element_bg)
                        .add_modifier(Modifier::BOLD),
                );
            }
            block.render(dialog, buf);
            Rect::new(
                dialog.x.saturating_add(1),
                dialog.y.saturating_add(1),
                dialog.width.saturating_sub(2),
                dialog.height.saturating_sub(2),
            )
        } else {
            dialog
        };

        let text_x = inner.x.saturating_add(self.padding.left);
        let text_width = inner
            .width
            .saturating_sub(self.padding.left)
            .saturating_sub(self.padding.right);
        let mut text_y = inner.y.saturating_add(self.padding.top);
        let text_style = Style::default()
            .fg(self.theme.text)
            .bg(self.theme.element_bg);
        let title_style = Style::default()
            .fg(self.border_color)
            .bg(self.theme.element_bg)
            .add_modifier(Modifier::BOLD);

        if !self.border && !self.title.is_empty() {
            Line::from(Span::styled(self.title.clone(), title_style))
                .alignment(self.alignment)
                .render(Rect::new(text_x, text_y, text_width, 1), buf);
            text_y = text_y.saturating_add(1);
        }

        let bottom = inner.bottom().saturating_sub(self.padding.bottom);
        for (offset, line) in self.body_lines().iter().enumerate() {
            let y = text_y.saturating_add(offset as u16);
            if y >= bottom {
                break;
            }
            Line::from(Span::styled((*line).to_string(), text_style))
                .alignment(self.alignment)
                .render(Rect::new(text_x, y, text_width, 1), buf);
        }

        Some(dialog)
    }

    fn body_lines(&self) -> Vec<&str> {
        if self.body.is_empty() {
            vec![""]
        } else {
            self.body.split('\n').collect()
        }
    }
}

fn fill_rect(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_char(' ');
                cell.set_style(style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog() -> ConfirmDialog {
        ConfirmDialog::new(
            Theme::default(),
            "Quit?",
            "Do you want to quit?\nConfirm by pressing ^C again.",
        )
    }

    #[test]
    fn default_keys_confirm_on_enter_and_cancel_on_esc() {
        let mut dialog = dialog();
        assert_eq!(dialog.handle_input(Input::Enter), ConfirmAction::Confirm);
        assert_eq!(dialog.handle_input(Input::Esc), ConfirmAction::Cancel);
        assert_eq!(dialog.handle_input(Input::Char('x')), ConfirmAction::None);
    }

    #[test]
    fn confirm_and_cancel_keys_are_configurable() {
        let mut dialog = dialog();
        dialog.set_confirm_key(Input::Char('y'));
        dialog.set_cancel_key(Input::Char('n'));
        assert_eq!(
            dialog.handle_input(Input::Char('y')),
            ConfirmAction::Confirm
        );
        assert_eq!(dialog.handle_input(Input::Char('n')), ConfirmAction::Cancel);
        assert_eq!(dialog.handle_input(Input::Enter), ConfirmAction::None);
    }

    #[test]
    fn raw_shortcut_beats_the_input_mapping() {
        let mut dialog = dialog();
        dialog.set_confirm_shortcut(KeyShortcut::ctrl('c'));
        let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        // Input would map Ctrl+C to Esc, but the raw shortcut is checked first.
        assert_eq!(dialog.handle_key(key), ConfirmAction::Confirm);

        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(dialog.handle_key(esc), ConfirmAction::Cancel);
    }

    #[test]
    fn dialog_is_centered_and_sized_to_its_body() {
        let area = Rect::new(0, 0, 60, 20);
        let dialog = dialog();
        let rect = dialog.area(area).expect("dialog fits");

        // Widest body line + horizontal padding (4) + border (2).
        let body_width = UnicodeWidthStr::width("Confirm by pressing ^C again.");
        assert_eq!(rect.width, body_width as u16 + 6);
        // Two body lines + vertical padding (2) + border (2).
        assert_eq!(rect.height, 6);
        assert_eq!(rect.x, (60 - rect.width) / 2);
        assert_eq!(rect.y, (20 - rect.height) / 2);
    }

    #[test]
    fn borderless_title_occupies_a_content_row() {
        let mut dialog = dialog();
        dialog.set_border(false);
        let area = Rect::new(0, 0, 60, 20);
        let unbordered = dialog.area(area).expect("dialog fits");
        dialog.set_border(true);
        let bordered = dialog.area(area).expect("dialog fits");
        assert_eq!(bordered.height, unbordered.height + 1);
    }

    #[test]
    fn unicode_width_drives_the_geometry() {
        let dialog = ConfirmDialog::new(Theme::default(), "", "日本語");
        let area = Rect::new(0, 0, 40, 12);
        let rect = dialog.area(area).expect("dialog fits");
        // Six display cells + padding (4) + border (2), not three chars.
        assert_eq!(rect.width, 12);
    }

    #[test]
    fn render_dimms_the_background_and_draws_the_body() {
        let area = Rect::new(0, 0, 60, 20);
        let mut buf = Buffer::empty(area);
        let dialog = dialog();
        let rect = dialog.render(area, &mut buf).expect("dialog renders");

        assert!(
            buf[(0, 0)].style().add_modifier.contains(Modifier::DIM),
            "outside cells are dimmed"
        );
        assert!(
            !buf[(rect.x, rect.y)]
                .style()
                .add_modifier
                .contains(Modifier::DIM),
            "the dialog itself is not dimmed"
        );

        let title: String = (rect.x..rect.right())
            .map(|x| buf[(x, rect.y)].symbol())
            .collect();
        assert!(title.contains("Quit?"), "title={title:?}");

        let body: String = (rect.y + 2..rect.y + 4)
            .map(|y| {
                (rect.x + 1..rect.right() - 1)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(body.contains("Do you want to quit?"), "body={body:?}");
        assert!(
            body.contains("Confirm by pressing ^C again."),
            "body={body:?}"
        );
    }

    #[test]
    fn render_returns_none_when_nothing_fits() {
        let dialog = dialog();
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 2));
        assert_eq!(dialog.render(Rect::new(0, 0, 4, 2), &mut buf), None);
    }
}
