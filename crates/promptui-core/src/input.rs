use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Abstraction over terminal key events.
///
/// Converts crossterm key events into a simpler enum that widgets can
/// pattern-match against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A printable character.
    Char(char),
    /// Bare Enter key (submit action in chat context).
    Enter,
    /// Shift+Enter or Alt+Enter (insert literal newline).
    Newline,
    Backspace,
    Delete,
    /// Tab key.
    Tab,

    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,

    /// Ctrl+Right: move cursor to next word boundary.
    WordForward,
    /// Ctrl+Left: move cursor to previous word boundary.
    WordBackward,
    /// Ctrl+Backspace, Ctrl+W, Ctrl+H or Alt+Backspace: delete word backward.
    ///
    /// [`crate::text_input::TextInputState`] routes this through its kill ring;
    /// a bare [`crate::widgets::text_field::TextField`] just deletes.
    DeleteWordBackward,
    /// Ctrl+U: delete from the cursor to the start of the logical line.
    ///
    /// [`crate::text_input::TextInputState`] kills the text instead, so Ctrl+Y
    /// can yank it back.
    KillToLineStart,
    /// Ctrl+K: delete from the cursor to the end of the logical line.
    ///
    /// [`crate::text_input::TextInputState`] kills the text instead.
    KillToLineEnd,

    /// Shift+Left: move cursor left while extending the selection.
    SelectLeft,
    /// Shift+Right: move cursor right while extending the selection.
    SelectRight,
    /// Shift+Up: move cursor up while extending the selection.
    SelectUp,
    /// Shift+Down: move cursor down while extending the selection.
    SelectDown,
    /// Shift+Home: extend the selection to the start of the line.
    SelectHome,
    /// Shift+End: extend the selection to the end of the line.
    SelectEnd,
    /// Cmd+Left: move the cursor to the start of the line.
    LineStart,
    /// Cmd+Right: move the cursor to the end of the line.
    LineEnd,
    /// Cmd+Delete: delete from the cursor to the end of the line.
    DeleteToLineEnd,
    /// Cmd+Backspace: delete from the start of the line to the cursor.
    DeleteToLineStart,
    /// Cmd+A / Super+A: select the entire buffer.
    SelectAll,

    /// Clear the entire buffer on demand.
    ///
    /// Ctrl+U maps to [`Input::KillToLineStart`] instead, so a composer can
    /// keep the killed text in a kill ring.
    ClearAll,

    /// Ctrl+A: toggle agent overview focus.
    CtrlA,

    /// Ctrl+Y: yank the most recent kill at the cursor.
    ///
    /// Only [`crate::text_input::TextInputState`] has a kill ring; a bare
    /// [`crate::widgets::text_field::TextField`] ignores this.
    Yank,

    /// Ctrl+Z or Super+Z: undo the last edit chunk.
    ///
    /// Only [`crate::text_input::TextInputState`] has an undo buffer; a bare
    /// [`crate::widgets::text_field::TextField`] ignores this.
    Undo,

    /// Ctrl+Shift+Z or Super+Shift+Z: redo the last undone edit chunk.
    ///
    /// Only [`crate::text_input::TextInputState`] has an undo buffer; a bare
    /// [`crate::widgets::text_field::TextField`] ignores this.
    Redo,

    Esc,
    /// An unrecognized key event.
    Unknown,
}

impl From<KeyEvent> for Input {
    fn from(key: KeyEvent) -> Self {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let sup = key.modifiers.contains(KeyModifiers::SUPER);

        match key.code {
            KeyCode::Enter if shift || alt => Input::Newline,
            KeyCode::Enter => Input::Enter,

            KeyCode::Tab => Input::Tab,

            KeyCode::Char('a') if sup => Input::SelectAll,
            KeyCode::Char('c') if ctrl => Input::Esc,
            KeyCode::Char('u') if ctrl => Input::ClearAll,
            KeyCode::Char('k') if ctrl => Input::KillToLineEnd,
            KeyCode::Char('w') if ctrl => Input::DeleteWordBackward,
            KeyCode::Char('h') if ctrl => Input::DeleteWordBackward,
            KeyCode::Char('y') if ctrl => Input::Yank,

            // Undo and redo. The shift check comes first: some terminals
            // report Ctrl+Shift+Z as `char('Z')`, others as `char('z')` with
            // both modifiers.
            KeyCode::Char(c) if ctrl && shift && c.eq_ignore_ascii_case(&'z') => Input::Redo,
            KeyCode::Char(c) if ctrl && c.eq_ignore_ascii_case(&'z') => Input::Undo,
            KeyCode::Char(c) if sup && shift && c.eq_ignore_ascii_case(&'z') => Input::Redo,
            KeyCode::Char(c) if sup && c.eq_ignore_ascii_case(&'z') => Input::Undo,

            KeyCode::Char('a') if ctrl => Input::CtrlA,

            // Shift+arrow / Home / End: extend the selection.
            KeyCode::Left if shift => Input::SelectLeft,
            KeyCode::Right if shift => Input::SelectRight,
            KeyCode::Up if shift => Input::SelectUp,
            KeyCode::Down if shift => Input::SelectDown,
            KeyCode::Home if shift => Input::SelectHome,
            KeyCode::End if shift => Input::SelectEnd,

            // Ctrl+arrow: word navigation.
            KeyCode::Right if ctrl => Input::WordForward,
            KeyCode::Left if ctrl => Input::WordBackward,
            KeyCode::Right if sup => Input::LineEnd,
            KeyCode::Left if sup => Input::LineStart,

            // Ctrl/Alt+Backspace: delete word; Cmd+Backspace: delete to line start.
            KeyCode::Backspace if ctrl => Input::DeleteWordBackward,
            KeyCode::Backspace if alt => Input::DeleteWordBackward,
            KeyCode::Backspace if sup => Input::DeleteToLineStart,
            KeyCode::Delete if sup => Input::DeleteToLineEnd,

            // Only accept plain chars (no Ctrl/Alt/Super modifiers) to avoid
            // interpreting escape sequences as printable text. Shift is kept
            // because it produces uppercase characters.
            KeyCode::Char(c) if !alt && !ctrl && !sup => Input::Char(c),

            KeyCode::Backspace => Input::Backspace,
            KeyCode::Delete => Input::Delete,
            KeyCode::Left => Input::Left,
            KeyCode::Right => Input::Right,
            KeyCode::Up => Input::Up,
            KeyCode::Down => Input::Down,
            KeyCode::Home => Input::Home,
            KeyCode::End => Input::End,
            KeyCode::PageUp => Input::PageUp,
            KeyCode::PageDown => Input::PageDown,
            KeyCode::Esc => Input::Esc,
            _ => Input::Unknown,
        }
    }
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseButton {
    /// Primary (left) button.
    #[default]
    Left,
    /// Secondary (right) button.
    Right,
    /// Middle button.
    Middle,
}

/// The kind of click that produced a mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClickKind {
    /// A single click.
    #[default]
    Single,
    /// A double click, typically selecting a word.
    Double,
    /// A triple click, typically selecting a line.
    Triple,
}

/// A small, framework-independent mouse event.
///
/// Coordinates are zero-based terminal cells relative to the rendered widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    /// The button that was pressed.
    pub button: MouseButton,
    /// Zero-based terminal column.
    pub column: u16,
    /// Zero-based terminal row.
    pub row: u16,
    /// The click kind.
    pub kind: ClickKind,
}

impl MouseEvent {
    /// Creates a left single-click event at `(column, row)`.
    pub const fn new(column: u16, row: u16) -> Self {
        Self {
            button: MouseButton::Left,
            column,
            row,
            kind: ClickKind::Single,
        }
    }

    /// Sets the button.
    pub const fn with_button(mut self, button: MouseButton) -> Self {
        self.button = button;
        self
    }

    /// Sets the click kind.
    pub const fn with_kind(mut self, kind: ClickKind) -> Self {
        self.kind = kind;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_enter_maps_to_enter() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(Input::from(key), Input::Enter);
    }

    #[test]
    fn shift_enter_maps_to_newline() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
        assert_eq!(Input::from(key), Input::Newline);
    }

    #[test]
    fn alt_enter_maps_to_newline() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(Input::from(key), Input::Newline);
    }

    #[test]
    fn char_maps_to_char() {
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(Input::from(key), Input::Char('a'));
    }

    #[test]
    fn ctrl_u_maps_to_kill_to_line_start() {
        let key = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(key), Input::ClearAll);
    }

    #[test]
    fn ctrl_k_maps_to_kill_to_line_end() {
        let key = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(key), Input::KillToLineEnd);
    }

    #[test]
    fn readline_word_kill_and_yank_spellings_are_folded() {
        for code in [KeyCode::Char('w'), KeyCode::Char('h')] {
            let key = KeyEvent::new(code, KeyModifiers::CONTROL);
            assert_eq!(Input::from(key), Input::DeleteWordBackward);
        }
        let alt_backspace = KeyEvent::new(KeyCode::Backspace, KeyModifiers::ALT);
        assert_eq!(Input::from(alt_backspace), Input::DeleteWordBackward);
        let ctrl_y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(ctrl_y), Input::Yank);
    }

    #[test]
    fn ctrl_z_and_shifted_variants_map_to_undo_and_redo() {
        for key in [
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('Z'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::SUPER),
        ] {
            assert_eq!(Input::from(key), Input::Undo);
        }
        for key in [
            KeyEvent::new(
                KeyCode::Char('z'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            KeyEvent::new(
                KeyCode::Char('Z'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            KeyEvent::new(
                KeyCode::Char('z'),
                KeyModifiers::SUPER | KeyModifiers::SHIFT,
            ),
        ] {
            assert_eq!(Input::from(key), Input::Redo);
        }
    }

    #[test]
    fn ctrl_c_maps_to_esc() {
        let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(key), Input::Esc);
    }

    #[test]
    fn ctrl_char_does_not_map_to_char() {
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(key), Input::Unknown);
    }

    #[test]
    fn alt_char_does_not_map_to_char() {
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT);
        assert_eq!(Input::from(key), Input::Unknown);
    }

    #[test]
    fn shift_arrows_map_to_select_variants() {
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT)),
            Input::SelectLeft
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)),
            Input::SelectRight
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT)),
            Input::SelectUp
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT)),
            Input::SelectDown
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Home, KeyModifiers::SHIFT)),
            Input::SelectHome
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::End, KeyModifiers::SHIFT)),
            Input::SelectEnd
        );
    }

    #[test]
    fn super_a_selects_all() {
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::SUPER);
        assert_eq!(Input::from(key), Input::SelectAll);
    }

    #[test]
    fn ctrl_a_stays_ctrl_a() {
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(Input::from(key), Input::CtrlA);
    }

    #[test]
    fn super_backspace_deletes_to_line_start() {
        let key = KeyEvent::new(KeyCode::Backspace, KeyModifiers::SUPER);
        assert_eq!(Input::from(key), Input::DeleteToLineStart);
    }

    #[test]
    fn super_delete_deletes_to_line_end() {
        let key = KeyEvent::new(KeyCode::Delete, KeyModifiers::SUPER);
        assert_eq!(Input::from(key), Input::DeleteToLineEnd);
    }

    #[test]
    fn super_arrows_move_to_line_bounds() {
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Left, KeyModifiers::SUPER)),
            Input::LineStart
        );
        assert_eq!(
            Input::from(KeyEvent::new(KeyCode::Right, KeyModifiers::SUPER)),
            Input::LineEnd
        );
    }

    #[test]
    fn super_char_does_not_map_to_char() {
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SUPER);
        assert_eq!(Input::from(key), Input::Unknown);
    }

    #[test]
    fn mouse_event_builders() {
        let event = MouseEvent::new(4, 2)
            .with_button(MouseButton::Right)
            .with_kind(ClickKind::Double);
        assert_eq!(event.button, MouseButton::Right);
        assert_eq!(event.column, 4);
        assert_eq!(event.row, 2);
        assert_eq!(event.kind, ClickKind::Double);
    }
}
