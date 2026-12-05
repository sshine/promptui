//! A reusable composer controller.
//!
//! [`TextInputState`] owns the parts of a chat-style composer that outlive a
//! single [`TextField`]: submitted history, the stack of unsent drafts stashed
//! while browsing that history, and a kill ring. It deliberately does not own
//! a terminal, an event loop, or any global state. Callers keep the
//! `TextField`, route [`Input`] events through [`TextInputState::handle`], and
//! render the field as usual.
//!
//! # History and the draft stack
//!
//! Submitted commands form the base of a single stack, oldest first. The
//! first Up that leaves the composer at its absolute start stashes the current
//! unsent text as a *composer draft* on top of the sent entries, then shows the
//! newest sent command. Further Up walks older; Down walks newer. Down past the
//! newest sent command reaches the composer draft, and further Down reaches any
//! drafts made by editing recalled entries.
//!
//! Editing a recalled sent command never modifies the sent entry. Instead it
//! creates (or updates and moves to the newest end) a single unsent copy of
//! that entry. Editing the same sent command twice therefore leaves one copy,
//! not two. The composer draft and all such copies stay on the stack in the
//! order they were placed there.
//!
//! While the live composer is being edited, Up and Down stay inside a
//! multi-line or wrapped field and only fall back to history at its absolute
//! visual edges, measured by [`TextField::is_at_visual_start`] and
//! [`TextField::is_at_visual_end`]. Once browsing starts, Up and Down always
//! walk the stack, so a recalled multi-line entry does not trap the cursor.
//!
//! Browsing ends when a command is submitted: the submitted text is recorded
//! as a normal sent entry and the draft stack is cleared. Down at the newest
//! draft is a no-op, so the stack is preserved until submission.
//!
//! # Kill ring and clipboard
//!
//! Ctrl+U, Ctrl+K, Ctrl+W/Ctrl+Backspace/Ctrl+H/Alt+Backspace, and Ctrl+Y are
//! routed through [`KillRing`]. The ring stores plain strings and never touches
//! an OS clipboard. An application that wants to mirror kills to the system
//! clipboard can pass a [`ClipboardSink`] to
//! [`TextInputState::handle_with_clipboard`]; promptui-core has no clipboard
//! dependency of its own.

use crate::input::Input;
use crate::selection::{Position, Selection};
use crate::widgets::text_field::{TextField, TextFieldAction};

/// What handling one input event did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputOutcome {
    /// The field content or cursor changed.
    Edited,
    /// Enter submitted the field content.
    Submit(String),
    /// The input was not consumed or changed nothing.
    Ignored,
    /// The input moved through input history. The flag is whether the state is
    /// still browsing afterwards.
    HistoryBrowsing(bool),
}

/// An optional, app-agnostic way to mirror a kill to an external clipboard.
///
/// promptui-core never reads or writes the system clipboard itself. Pass an
/// implementation to [`TextInputState::handle_with_clipboard`] to copy each
/// killed string, e.g. to arboard and an OSC 52 fallback.
pub trait ClipboardSink {
    /// Copy `text` to the external clipboard. Best-effort; failures are the
    /// sink's concern.
    fn copy(&self, text: &str);
}

/// A sent command with a stable identity for matching unsent copies.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SentEntry {
    id: u64,
    text: String,
}

/// An unsent draft on the browsing stack.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    /// The sent entry this draft was copied from, or `None` for the composer's
    /// own draft.
    source: Option<u64>,
    text: String,
}

/// Submitted input plus the stack of unsent drafts used while browsing it.
///
/// Entries are addressed by a single composite index: sent commands first in
/// submission order, then drafts in the order they were placed on the stack.
#[derive(Debug, Clone)]
pub struct InputHistory {
    sent: Vec<SentEntry>,
    drafts: Vec<Draft>,
    /// Composite index of the shown entry while browsing, or `None` for live
    /// composer editing.
    pos: Option<usize>,
    next_id: u64,
    max_entries: usize,
}

impl Default for InputHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl InputHistory {
    /// The default cap on submitted commands.
    pub const DEFAULT_MAX_ENTRIES: usize = 500;

    /// Creates an empty history capped at [`Self::DEFAULT_MAX_ENTRIES`].
    pub fn new() -> Self {
        Self {
            sent: Vec::new(),
            drafts: Vec::new(),
            pos: None,
            next_id: 0,
            max_entries: Self::DEFAULT_MAX_ENTRIES,
        }
    }

    /// The maximum number of submitted commands kept.
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Changes the cap and trims the oldest sent commands immediately.
    pub fn set_max_entries(&mut self, max: usize) {
        self.max_entries = max.max(1);
        self.trim();
    }

    /// Number of submitted commands, not counting unsent drafts.
    pub fn len(&self) -> usize {
        self.sent.len()
    }

    /// Whether no command has been submitted.
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// Whether the composer is currently walking the stack.
    pub fn browsing(&self) -> bool {
        self.pos.is_some()
    }

    /// Whether the current stack position is a sent entry rather than an
    /// unsent draft. The app can use this to leave the composer border in
    /// its normal colour while the unsent draft is shown.
    pub fn current_is_sent(&self) -> bool {
        self.pos.is_some_and(|pos| pos < self.sent.len())
    }

    /// Submitted commands, oldest first.
    pub fn sent_texts(&self) -> impl Iterator<Item = &str> {
        self.sent.iter().map(|entry| entry.text.as_str())
    }

    /// Unsent drafts, including the composer draft, in stack order.
    pub fn draft_texts(&self) -> impl Iterator<Item = &str> {
        self.drafts.iter().map(|draft| draft.text.as_str())
    }

    /// Every stack entry in order: sent commands, then drafts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.sent_texts().chain(self.draft_texts())
    }

    /// The text currently shown while browsing, if any.
    pub fn current_text(&self) -> Option<&str> {
        self.text_at(self.pos?)
    }

    /// Records a submitted command and ends the browse session.
    ///
    /// Empty submissions and a repeat of the most recent command are ignored,
    /// matching the readline-style history used by irciii. A successful record
    /// pushes the command and trims the oldest entries past the cap.
    pub fn record(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.reset();
        if text.is_empty() || self.sent.last().is_some_and(|last| last.text == text) {
            return;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.sent.push(SentEntry { id, text });
        self.trim();
    }

    /// Ends browsing and clears the draft stack, keeping submitted commands.
    ///
    /// A submit uses this through [`Self::record`]; an application can also
    /// call it to abandon a browse session.
    pub fn reset(&mut self) {
        self.drafts.clear();
        self.pos = None;
    }

    /// Forgets all submitted commands and drafts.
    pub fn clear(&mut self) {
        self.sent.clear();
        self.reset();
    }

    /// The number of entries currently on the stack.
    fn stack_len(&self) -> usize {
        self.sent.len() + self.drafts.len()
    }

    fn text_at(&self, pos: usize) -> Option<&str> {
        if pos < self.sent.len() {
            self.sent.get(pos).map(|entry| entry.text.as_str())
        } else {
            self.drafts
                .get(pos - self.sent.len())
                .map(|draft| draft.text.as_str())
        }
    }

    /// Stashes `current` as the composer draft and points at the newest sent
    /// command. Returns false when there is nothing to browse.
    fn start_browsing(&mut self, current: &str) -> bool {
        if self.sent.is_empty() {
            return false;
        }
        self.drafts.clear();
        self.drafts.push(Draft {
            source: None,
            text: current.to_string(),
        });
        self.pos = Some(self.sent.len() - 1);
        true
    }

    fn step_back(&mut self) -> bool {
        match self.pos {
            Some(pos) if pos > 0 => {
                self.pos = Some(pos - 1);
                true
            }
            _ => false,
        }
    }

    fn step_forward(&mut self) -> bool {
        match self.pos {
            Some(pos) if pos + 1 < self.stack_len() => {
                self.pos = Some(pos + 1);
                true
            }
            _ => false,
        }
    }

    /// Reflect an edit made while browsing.
    ///
    /// Editing a sent entry detaches into its single unsent copy. Editing a
    /// copied draft updates it and moves it to the newest end. The composer
    /// draft is updated in place.
    fn note_edit(&mut self, text: String) {
        let Some(pos) = self.pos else {
            return;
        };
        if pos < self.sent.len() {
            let id = self.sent[pos].id;
            self.upsert_copy(id, text);
            self.pos = Some(self.stack_len() - 1);
            return;
        }

        let index = pos - self.sent.len();
        let Some(draft) = self.drafts.get_mut(index) else {
            return;
        };
        draft.text = text;
        if draft.source.is_none() {
            return;
        }
        let draft = self.drafts.remove(index);
        self.drafts.push(draft);
        self.pos = Some(self.stack_len() - 1);
    }

    /// Inserts or replaces the unique copy of sent entry `source` and puts it
    /// at the newest end.
    fn upsert_copy(&mut self, source: u64, text: String) {
        let source = Some(source);
        if let Some(index) = self.drafts.iter().position(|draft| draft.source == source) {
            let mut draft = self.drafts.remove(index);
            draft.text = text;
            self.drafts.push(draft);
        } else {
            self.drafts.push(Draft { source, text });
        }
    }

    fn trim(&mut self) {
        if self.sent.len() > self.max_entries {
            let excess = self.sent.len() - self.max_entries;
            self.sent.drain(0..excess);
            if self.pos.is_some() {
                self.reset();
            }
        }
    }
}

/// Kills kept for the lifetime of the composer.
///
/// Ctrl+U and Ctrl+K push line prefixes/suffixes, Ctrl+W and the other
/// backward-word spellings push words, and Ctrl+Y yanks the most recent kill at
/// the cursor. Only strings are stored; see [`ClipboardSink`].
#[derive(Debug, Clone, Default)]
pub struct KillRing {
    entries: Vec<String>,
}

impl KillRing {
    /// Creates an empty kill ring.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes a kill. Empty text is ignored.
    pub fn push(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.entries.push(text);
        }
    }

    /// The most recent kill, if any.
    pub fn yank(&self) -> Option<&str> {
        self.entries.last().map(String::as_str)
    }

    /// Whether nothing has been killed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The number of kills kept.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Forgets every kill.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// The reusable composer state: input history, kill ring, and boundary policy.
///
/// The caller owns the [`TextField`] and passes it in. This type never owns a
/// terminal or event loop, holds no globals, and does no clipboard I/O.
#[derive(Debug, Clone, Default)]
pub struct TextInputState {
    /// Submitted commands and the unsent draft stack.
    pub history: InputHistory,
    /// Text killed by Ctrl+U, Ctrl+K and word-delete spellings.
    pub kill: KillRing,
}

impl TextInputState {
    /// Creates an empty composer state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a browse session is active.
    ///
    /// Browsing starts on the first Up that leaves the composer and lasts
    /// until a submit (or [`InputHistory::reset`]).
    pub fn is_browsing(&self) -> bool {
        self.history.browsing()
    }

    /// Handles one input event, leaving clipboard mirroring to the caller.
    ///
    /// This is [`Self::handle_with_clipboard`] without a clipboard sink.
    pub fn handle(&mut self, field: &mut TextField, input: Input, width: u16) -> InputOutcome {
        self.handle_with_clipboard(field, input, width, None)
    }

    /// Handles one input event and mirrors kills to `clipboard`, if given.
    ///
    /// `width` is the field's total widget width, as for
    /// [`TextField::required_height`]. It is used only to decide whether Up and
    /// Down are at the absolute visual edges of the field.
    pub fn handle_with_clipboard(
        &mut self,
        field: &mut TextField,
        input: Input,
        width: u16,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        match input {
            Input::Up => self.vertical(field, width, true),
            Input::Down => self.vertical(field, width, false),
            Input::KillToLineStart => self.kill_line_start(field, clipboard),
            Input::ClearAll => self.kill_all(field, clipboard),
            Input::KillToLineEnd => self.kill_line_end(field, clipboard),
            Input::DeleteWordBackward => self.kill_word_backward(field, clipboard),
            Input::Yank => self.yank(field),
            other => self.delegate(field, other),
        }
    }

    /// Inserts pasted text at the cursor and keeps a browse session consistent.
    ///
    /// Bracketed paste has no [`Input`] variant, so applications should call
    /// this instead of [`TextField::insert_str`] directly.
    pub fn insert_str(&mut self, field: &mut TextField, text: &str) -> bool {
        let before = field.content();
        if !field.insert_str(text) {
            return false;
        }
        self.note_edit(field, &before);
        true
    }

    fn delegate(&mut self, field: &mut TextField, input: Input) -> InputOutcome {
        let before = field.content();
        match field.input(input) {
            TextFieldAction::Submit(text) => {
                self.history.record(text.clone());
                InputOutcome::Submit(text)
            }
            TextFieldAction::Edited => {
                self.note_edit(field, &before);
                InputOutcome::Edited
            }
            TextFieldAction::Ignored => InputOutcome::Ignored,
        }
    }

    fn vertical(&mut self, field: &mut TextField, width: u16, up: bool) -> InputOutcome {
        // Once browsing starts, Up/Down always walk the stack, even when the
        // shown entry is multi-line or the cursor is mid-line. Boundary motion
        // is only for the live composer before browsing starts.
        if self.is_browsing() {
            return if up {
                self.recall_back(field)
            } else {
                self.recall_forward(field)
            };
        }

        let Some((line_start, line_end)) = field.cursor_line_bounds(width) else {
            return InputOutcome::Ignored;
        };

        if up {
            if field.is_at_visual_start(width) {
                return self.recall_back(field);
            }
            // On the first visual line, Up goes to its start; otherwise it
            // moves to the previous visual line.
            if line_start == Position::new(0, 0) {
                field.set_cursor(line_start);
            } else {
                let _ = field.input(Input::Up);
            }
            return InputOutcome::Edited;
        }

        // Down while editing live text either moves within the field or, at the
        // absolute end, does nothing. History only moves forward while
        // browsing, which is handled above.
        if field.is_at_visual_end(width) {
            return InputOutcome::Ignored;
        }
        // On the last visual line, Down goes to its end; otherwise it moves to
        // the next visual line.
        if field.is_on_last_visual_line(width) {
            field.set_cursor(line_end);
        } else {
            let _ = field.input(Input::Down);
        }
        InputOutcome::Edited
    }

    fn recall_back(&mut self, field: &mut TextField) -> InputOutcome {
        let moved = match self.history.pos {
            None => self.history.start_browsing(&field.content()),
            Some(0) => false,
            Some(_) => self.history.step_back(),
        };
        if moved {
            self.show_current(field);
            InputOutcome::HistoryBrowsing(self.is_browsing())
        } else {
            InputOutcome::Ignored
        }
    }

    fn recall_forward(&mut self, field: &mut TextField) -> InputOutcome {
        if self.history.step_forward() {
            self.show_current(field);
            InputOutcome::HistoryBrowsing(self.is_browsing())
        } else {
            InputOutcome::Ignored
        }
    }

    /// Replace the field with the entry at the browse position, cursor at end.
    fn show_current(&self, field: &mut TextField) {
        let Some(text) = self.history.current_text().map(str::to_owned) else {
            return;
        };
        field.clear();
        let _ = field.insert_str(&text);
    }

    fn note_edit(&mut self, field: &mut TextField, before: &str) {
        let after = field.content();
        if after == before {
            return;
        }
        self.history.note_edit(after);
    }

    fn kill_all(
        &mut self,
        field: &mut TextField,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        let content = field.content();
        if content.is_empty() {
            return InputOutcome::Ignored;
        }
        self.kill.push(content.clone());
        if let Some(clipboard) = clipboard {
            clipboard.copy(&content);
        }
        field.clear();
        self.history.note_edit(String::new());
        InputOutcome::Edited
    }

    fn kill_line_start(
        &mut self,
        field: &mut TextField,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        let before = field.content();
        let killed = take_selection(field).or_else(|| {
            let cursor = field.cursor();
            if cursor.col == 0 {
                None
            } else {
                take_range(field, Position::new(cursor.row, 0), cursor)
            }
        });
        self.finish_kill(field, &before, killed, clipboard)
    }

    fn kill_line_end(
        &mut self,
        field: &mut TextField,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        let before = field.content();
        let killed = take_selection(field).or_else(|| {
            let cursor = field.cursor();
            let line_lengths: Vec<usize> = field
                .content()
                .split('\n')
                .map(|line| line.chars().count())
                .collect();
            let line_len = line_lengths.get(cursor.row).copied().unwrap_or(0);
            let end = if cursor.col < line_len {
                Position::new(cursor.row, line_len)
            } else if cursor.row + 1 < line_lengths.len() {
                // Ctrl+K at the end of a line kills the newline, joining the
                // next logical line.
                Position::new(cursor.row + 1, 0)
            } else {
                return None;
            };
            take_range(field, cursor, end)
        });
        self.finish_kill(field, &before, killed, clipboard)
    }

    fn kill_word_backward(
        &mut self,
        field: &mut TextField,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        let before = field.content();
        let killed = take_selection(field).or_else(|| {
            let end = field.cursor();
            if end.row == 0 && end.col == 0 {
                return None;
            }
            // Reuse the field's word-boundary rules, then kill the range it
            // would have deleted.
            let _ = field.input(Input::WordBackward);
            let start = field.cursor();
            take_range(field, start, end)
        });
        self.finish_kill(field, &before, killed, clipboard)
    }

    fn finish_kill(
        &mut self,
        field: &mut TextField,
        before: &str,
        killed: Option<String>,
        clipboard: Option<&dyn ClipboardSink>,
    ) -> InputOutcome {
        let Some(text) = killed else {
            return InputOutcome::Ignored;
        };
        if let Some(sink) = clipboard {
            sink.copy(&text);
        }
        self.kill.push(text);
        self.note_edit(field, before);
        InputOutcome::Edited
    }

    fn yank(&mut self, field: &mut TextField) -> InputOutcome {
        let Some(text) = self.kill.yank().map(str::to_owned) else {
            return InputOutcome::Ignored;
        };
        let before = field.content();
        if field.insert_str(&text) {
            self.note_edit(field, &before);
            InputOutcome::Edited
        } else {
            InputOutcome::Ignored
        }
    }
}

/// Takes and deletes the active selection, if there is one.
fn take_selection(field: &mut TextField) -> Option<String> {
    let text = field.selected_text()?;
    if field.delete_selection() {
        Some(text)
    } else {
        None
    }
}

/// Selects `start..end`, extracts it, and deletes it.
fn take_range(field: &mut TextField, start: Position, end: Position) -> Option<String> {
    if start == end {
        return None;
    }
    field.set_selection(Selection::new(start, end));
    let text = field.selected_text()?;
    if field.delete_selection() {
        Some(text)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use crate::widgets::padding::Padding;

    fn field() -> TextField {
        let mut field = TextField::new(Theme::default());
        field.set_padding(Padding::uniform(0));
        field
    }

    fn type_text(state: &mut TextInputState, field: &mut TextField, width: u16, text: &str) {
        for ch in text.chars() {
            let input = if ch == '\n' {
                Input::Newline
            } else {
                Input::Char(ch)
            };
            let _ = state.handle(field, input, width);
        }
    }

    fn sent(state: &TextInputState) -> Vec<&str> {
        state.history.sent_texts().collect()
    }

    fn drafts(state: &TextInputState) -> Vec<&str> {
        state.history.draft_texts().collect()
    }

    #[test]
    fn up_and_down_stash_and_restore_the_composer_draft() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("first");

        type_text(&mut state, &mut field, 80, "new");
        assert_eq!(field.cursor(), Position::new(0, 3));

        // The first Up only moves to the start of the visual line.
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.cursor(), Position::new(0, 0));
        assert!(!state.is_browsing());

        // The second Up stashes "new" and shows the newest sent command.
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "first");
        assert_eq!(field.cursor(), Position::new(0, 5));
        assert_eq!(drafts(&state), vec!["new"]);

        // Down walks newer and restores the stashed draft.
        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "new");
        assert_eq!(field.cursor(), Position::new(0, 3));
    }

    #[test]
    fn editing_a_recalled_entry_creates_an_unsent_copy() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("first");

        type_text(&mut state, &mut field, 80, "new");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "first");

        // Editing the recalled sent entry makes an unsent copy and leaves the
        // sent entry untouched.
        assert_eq!(
            state.handle(&mut field, Input::Char('!'), 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "first!");
        assert_eq!(sent(&state), vec!["first"]);
        assert_eq!(drafts(&state), vec!["new", "first!"]);

        // Up goes to the previous draft, then back through sent history.
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "new");
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "first");

        // Down returns to "new", then to the edited copy.
        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "new");
        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "first!");
    }

    #[test]
    fn two_edited_entries_produce_two_drafts_in_creation_order() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("alpha");
        state.history.record("beta");

        type_text(&mut state, &mut field, 80, "draft");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta");

        // Edit beta, then walk back to alpha and edit it too.
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert_eq!(field.content(), "beta!");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "draft");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "alpha");
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert_eq!(field.content(), "alpha!");

        assert_eq!(sent(&state), vec!["alpha", "beta"]);
        assert_eq!(drafts(&state), vec!["draft", "beta!", "alpha!"]);

        // Up walks the drafts newest first, then the sent history.
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta!");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "draft");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta");
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "alpha");
    }

    #[test]
    fn editing_the_same_sent_entry_twice_replaces_and_moves_its_copy() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("alpha");
        state.history.record("beta");

        type_text(&mut state, &mut field, 80, "draft");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert_eq!(field.content(), "beta!");
        assert_eq!(drafts(&state), vec!["draft", "beta!"]);

        // Go back to beta (not its copy) and edit it again.
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta");
        let _ = state.handle(&mut field, Input::Char('?'), 80);
        assert_eq!(field.content(), "beta?");
        assert_eq!(drafts(&state), vec!["draft", "beta?"]);
        assert_eq!(sent(&state), vec!["alpha", "beta"]);

        // Add a copy for alpha, then edit beta's copy while it is not newest.
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "alpha");
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert_eq!(drafts(&state), vec!["draft", "beta?", "alpha!"]);

        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "beta?");
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert_eq!(field.content(), "beta?!");
        // beta's copy moved past alpha's copy instead of duplicating.
        assert_eq!(drafts(&state), vec!["draft", "alpha!", "beta?!"]);
    }

    #[test]
    fn multi_line_up_and_down_only_recall_at_absolute_edges() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("older");

        type_text(&mut state, &mut field, 80, "one\ntwo\nthree");
        assert_eq!(field.cursor(), Position::new(2, 5));

        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.cursor(), Position::new(1, 3));
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.cursor(), Position::new(0, 3));
        assert!(!state.is_browsing());

        // On the first visual line, Up moves to its start rather than recalling.
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.cursor(), Position::new(0, 0));
        assert_eq!(field.content(), "one\ntwo\nthree");
        assert!(!state.is_browsing());

        // Only the next Up, already at the absolute edge, recalls.
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "older");

        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "one\ntwo\nthree");
        assert_eq!(field.cursor(), Position::new(2, 5));

        // Down at the newest draft is a no-op.
        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::Ignored
        );
        assert_eq!(field.content(), "one\ntwo\nthree");
    }

    #[test]
    fn wrapped_lines_use_visual_boundaries_before_history() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("old");

        type_text(&mut state, &mut field, 80, "abcdefgh");
        // Width 6 means content 4, wrap 3: "abc", "def", "gh".
        assert_eq!(field.cursor(), Position::new(0, 8));

        assert_eq!(state.handle(&mut field, Input::Up, 6), InputOutcome::Edited);
        assert_eq!(field.cursor(), Position::new(0, 5));
        assert_eq!(state.handle(&mut field, Input::Up, 6), InputOutcome::Edited);
        assert_eq!(field.cursor(), Position::new(0, 2));
        assert_eq!(state.handle(&mut field, Input::Up, 6), InputOutcome::Edited);
        assert_eq!(field.cursor(), Position::new(0, 0));
        assert!(!state.is_browsing());

        assert_eq!(
            state.handle(&mut field, Input::Up, 6),
            InputOutcome::HistoryBrowsing(true)
        );
        assert_eq!(field.content(), "old");
    }

    #[test]
    fn empty_up_and_down_are_no_ops() {
        let mut field = field();
        let mut state = TextInputState::new();

        type_text(&mut state, &mut field, 80, "abc");
        // Down at the absolute end with no browse session is empty.
        assert_eq!(
            state.handle(&mut field, Input::Down, 80),
            InputOutcome::Ignored
        );
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Edited
        );
        assert_eq!(
            state.handle(&mut field, Input::Up, 80),
            InputOutcome::Ignored
        );
        assert!(!state.is_browsing());
        assert_eq!(field.content(), "abc");
    }

    #[test]
    fn submit_on_a_fresh_composer_records_exactly_one_entry() {
        let mut field = field();
        let mut state = TextInputState::new();
        type_text(&mut state, &mut field, 80, "hello");

        assert_eq!(
            state.handle(&mut field, Input::Enter, 80),
            InputOutcome::Submit("hello".to_string())
        );
        assert_eq!(state.history.len(), 1);
        assert_eq!(sent(&state), vec!["hello"]);
        assert!(drafts(&state).is_empty());
        assert!(!state.is_browsing());
    }

    #[test]
    fn submit_records_the_current_text_and_resets_the_stack() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("first");

        type_text(&mut state, &mut field, 80, "new");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Char('!'), 80);
        assert!(state.is_browsing());
        assert_eq!(drafts(&state), vec!["new", "first!"]);

        assert_eq!(
            state.handle(&mut field, Input::Enter, 80),
            InputOutcome::Submit("first!".to_string())
        );
        assert_eq!(field.content(), "");
        assert!(!state.is_browsing());
        assert_eq!(sent(&state), vec!["first", "first!"]);
        assert!(drafts(&state).is_empty());
    }

    #[test]
    fn kill_and_yank_work_at_the_cursor() {
        let mut field = field();
        let mut state = TextInputState::new();
        type_text(&mut state, &mut field, 80, "hello world");

        // A word kill runs through the ring and back.
        assert_eq!(
            state.handle(&mut field, Input::DeleteWordBackward, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "hello ");
        assert_eq!(state.kill.yank(), Some("world"));
        assert_eq!(
            state.handle(&mut field, Input::Yank, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "hello world");

        // Kill to the end of the line, then yank it back at the cursor.
        let _ = state.handle(&mut field, Input::Home, 80);
        assert_eq!(
            state.handle(&mut field, Input::KillToLineEnd, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "");
        assert_eq!(state.kill.yank(), Some("hello world"));
        assert_eq!(
            state.handle(&mut field, Input::KillToLineStart, 80),
            InputOutcome::Ignored
        );
        assert_eq!(
            state.handle(&mut field, Input::Yank, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "hello world");
    }

    #[test]
    fn kill_to_line_end_joins_the_next_line() {
        let mut field = field();
        let mut state = TextInputState::new();
        type_text(&mut state, &mut field, 80, "one\ntwo");
        field.set_cursor(Position::new(0, 3));

        assert_eq!(
            state.handle(&mut field, Input::KillToLineEnd, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "onetwo");
        assert_eq!(state.kill.yank(), Some("\n"));
    }

    #[test]
    fn kills_while_browsing_detach_into_an_unsent_copy() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("first");
        type_text(&mut state, &mut field, 80, "new");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "first");

        let _ = state.handle(&mut field, Input::DeleteWordBackward, 80);
        assert_eq!(field.content(), "");
        assert_eq!(sent(&state), vec!["first"]);
        assert_eq!(drafts(&state), vec!["new", ""]);
    }

    #[test]
    fn a_clipboard_sink_sees_kills_without_a_core_dependency() {
        use std::cell::RefCell;

        #[derive(Default)]
        struct Recorder(RefCell<Vec<String>>);

        impl ClipboardSink for Recorder {
            fn copy(&self, text: &str) {
                self.0.borrow_mut().push(text.to_string());
            }
        }

        let mut field = field();
        let mut state = TextInputState::new();
        type_text(&mut state, &mut field, 80, "copy me");
        let recorder = Recorder::default();

        let outcome =
            state.handle_with_clipboard(&mut field, Input::DeleteWordBackward, 80, Some(&recorder));
        assert_eq!(outcome, InputOutcome::Edited);
        assert_eq!(recorder.0.borrow().as_slice(), &["me".to_string()]);
        assert_eq!(state.kill.yank(), Some("me"));
    }

    #[test]
    fn pasted_text_while_browsing_creates_a_draft() {
        let mut field = field();
        let mut state = TextInputState::new();
        state.history.record("first");
        type_text(&mut state, &mut field, 80, "new");
        let _ = state.handle(&mut field, Input::Up, 80);
        let _ = state.handle(&mut field, Input::Up, 80);
        assert_eq!(field.content(), "first");

        assert!(state.insert_str(&mut field, " pasted"));
        assert_eq!(field.content(), "first pasted");
        assert_eq!(sent(&state), vec!["first"]);
        assert_eq!(drafts(&state), vec!["new", "first pasted"]);
    }

    #[test]
    fn ctrl_u_kills_the_whole_buffer() {
        let mut field = field();
        let mut state = TextInputState::new();
        type_text(&mut state, &mut field, 80, "one two");
        field.set_cursor(Position::new(0, 4));
        assert_eq!(
            state.handle(&mut field, Input::ClearAll, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "");
        assert_eq!(state.kill.yank(), Some("one two"));
        assert_eq!(
            state.handle(&mut field, Input::Yank, 80),
            InputOutcome::Edited
        );
        assert_eq!(field.content(), "one two");
    }

    #[test]
    fn history_caps_old_entries_and_suppresses_repeats() {
        let mut history = InputHistory::new();
        history.set_max_entries(2);
        history.record("one");
        history.record("one");
        history.record("two");
        history.record("three");
        assert_eq!(history.len(), 2);
        assert_eq!(
            history.sent_texts().collect::<Vec<_>>(),
            vec!["two", "three"]
        );
    }
}
