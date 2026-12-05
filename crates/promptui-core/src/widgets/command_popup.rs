use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use crate::input::{Input, MouseEvent};
use crate::theme::Theme;
use crate::widgets::popup::{
    DEFAULT_POPUP_MAX_ROWS, Popup, PopupAction, PopupItem, PopupPlacement,
};

/// Display width reserved for a `/command` label before its summary.
const COMMAND_LABEL_WIDTH: usize = 12;

/// How a [`CommandPopup`] matches the typed `/prefix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandMatching {
    /// Only names and aliases that start with the prefix.
    Prefix,
    /// Prefix matches first, then substring matches over names, aliases and
    /// summaries. This is the default.
    #[default]
    PrefixThenSubstring,
}

/// One slash command offered by a [`CommandPopup`].
///
/// `name` is stored without the leading slash. Aliases are alternate names
/// (also without a slash) that match the same command during completion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSpec {
    /// Canonical command name, without a leading slash.
    pub name: String,
    /// One-line description shown next to the command.
    pub summary: String,
    /// Alternate names that match this command.
    pub aliases: Vec<String>,
    /// Optional grouping label for callers that group commands by topic.
    pub group: Option<String>,
}

impl CommandSpec {
    /// Creates a command with no aliases or group.
    pub fn new(name: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            summary: summary.into(),
            aliases: Vec::new(),
            group: None,
        }
    }

    /// Adds one alias.
    pub fn with_alias(mut self, alias: impl Into<String>) -> Self {
        self.aliases.push(alias.into());
        self
    }

    /// Replaces the aliases.
    pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the group label.
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Ranks how well this command matches `query`.
    ///
    /// Lower scores sort first: exact name, name prefix, exact alias, alias
    /// prefix, name substring, alias substring, summary substring. Returns
    /// `None` when the command does not match. An empty query matches
    /// everything with score 0.
    pub fn match_score(&self, query: &str, matching: CommandMatching) -> Option<u32> {
        let query = normalise(query);
        if query.is_empty() {
            return Some(0);
        }

        let name = self.name.to_lowercase();
        if name == query {
            return Some(0);
        }
        if name.starts_with(&query) {
            return Some(1);
        }

        let mut alias_prefix = false;
        let mut alias_exact = false;
        let mut alias_substring = false;
        for alias in &self.aliases {
            let alias = alias.to_lowercase();
            alias_exact |= alias == query;
            alias_prefix |= alias.starts_with(&query);
            alias_substring |= alias.contains(&query);
        }
        if alias_exact {
            return Some(2);
        }
        if alias_prefix {
            return Some(3);
        }

        if matching == CommandMatching::Prefix {
            return None;
        }

        if name.contains(&query) {
            return Some(4);
        }
        if alias_substring {
            return Some(5);
        }
        if self.summary.to_lowercase().contains(&query) {
            return Some(6);
        }
        None
    }
}

impl PopupItem for CommandSpec {
    fn label(&self) -> &str {
        &self.name
    }

    fn summary(&self) -> &str {
        &self.summary
    }
}

/// What accepting a command popup produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandCompletion {
    /// Replace the current input with this text, e.g. `/model `.
    Insert(String),
}

/// A slash-command palette built on [`Popup`].
///
/// The trigger is a bare `/prefix`: a leading slash followed by text with no
/// whitespace. `"/"` shows every command, `"/mo"` narrows the list, and
/// `"/model "` or `"//text"` closes it. Prefix matches rank first; substring
/// matches over names, aliases and summaries follow by default.
///
/// The popup renders `/name` in the theme's primary accent and bold, with the
/// summary in the muted text color. Accepting a command yields
/// [`CommandCompletion::Insert`] with the canonical name and a trailing space.
///
/// # Example
///
/// ```
/// use promptui_core::input::Input;
/// use promptui_core::theme::Theme;
/// use promptui_core::widgets::command_popup::{
///     CommandCompletion, CommandPopup, CommandSpec,
/// };
/// use promptui_core::widgets::popup::PopupAction;
///
/// let mut popup = CommandPopup::new(
///     Theme::default(),
///     vec![CommandSpec::new("model", "Choose a model")],
/// );
///
/// assert!(popup.sync_from_input("/mo"));
/// assert_eq!(popup.handle_input(Input::Enter), PopupAction::Accept(0));
/// assert_eq!(
///     popup.completion(),
///     Some(CommandCompletion::Insert("/model ".to_string()))
/// );
/// ```
pub struct CommandPopup {
    popup: Popup<CommandSpec>,
    matching: CommandMatching,
    /// The current trigger prefix, or `None` when the input is not a trigger.
    prefix: Option<String>,
    /// A prefix the user dismissed with Esc; stay closed until the input moves
    /// to a different prefix.
    dismissed_prefix: Option<String>,
}

impl CommandPopup {
    /// Creates a closed command popup.
    pub fn new(theme: Theme, commands: Vec<CommandSpec>) -> Self {
        let mut popup = Popup::new(theme, commands);
        popup.set_placement(PopupPlacement::Above);
        popup.set_label_prefix("/");
        popup.set_label_width(Some(COMMAND_LABEL_WIDTH));
        popup.set_label_style(
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        );
        popup.set_summary_style(Style::default().fg(theme.text_muted));
        popup.set_max_rows(DEFAULT_POPUP_MAX_ROWS);

        let mut popup = Self {
            popup,
            matching: CommandMatching::default(),
            prefix: None,
            dismissed_prefix: None,
        };
        popup.refresh_filter();
        popup
    }

    /// The `/prefix` trigger parsed from `input`, without the slash.
    ///
    /// Returns `None` when the input is not a bare slash command: no leading
    /// slash, a second slash (`//text`), or any whitespace.
    pub fn trigger_prefix(input: &str) -> Option<&str> {
        let prefix = input.strip_prefix('/')?;
        if prefix.starts_with('/') || prefix.contains(char::is_whitespace) {
            return None;
        }
        Some(prefix)
    }

    /// Whether `input` currently triggers the command popup.
    pub fn is_triggered(input: &str) -> bool {
        Self::trigger_prefix(input).is_some()
    }

    /// The current trigger prefix, if the input was a bare command prefix.
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }

    /// Replaces all commands.
    pub fn set_commands(&mut self, commands: Vec<CommandSpec>) {
        self.popup.set_items(commands);
    }

    /// Every command, including commands hidden by the current prefix.
    pub fn commands(&self) -> &[CommandSpec] {
        self.popup.items()
    }

    /// Updates the query and open state from the whole input line.
    ///
    /// Returns whether the popup is visible afterwards. The selection resets
    /// to the first match when the prefix changes, while re-syncing the same
    /// prefix leaves it alone.
    pub fn sync_from_input(&mut self, input: &str) -> bool {
        match Self::trigger_prefix(input) {
            Some(prefix) => {
                if self.dismissed_prefix.as_deref() == Some(prefix) {
                    self.popup.close();
                    return false;
                }
                self.dismissed_prefix = None;
                if self.prefix.as_deref() != Some(prefix) {
                    self.prefix = Some(prefix.to_string());
                    self.popup.set_query(prefix);
                    self.popup.select_first();
                }
                self.popup.open();
                self.is_visible()
            }
            None => {
                self.prefix = None;
                self.dismissed_prefix = None;
                self.popup.close();
                false
            }
        }
    }

    /// Commands matching the current prefix, in ranked display order.
    pub fn visible_commands(&self) -> Vec<&CommandSpec> {
        self.popup.visible_items().collect()
    }

    /// The selected command, if the popup is open and has matches.
    pub fn selected_command(&self) -> Option<&CommandSpec> {
        if self.popup.is_open() {
            self.popup.selected_item()
        } else {
            None
        }
    }

    /// The completion for the selected command, if any.
    pub fn completion(&self) -> Option<CommandCompletion> {
        self.selected_command()
            .map(|command| CommandCompletion::Insert(format!("/{} ", command.name)))
    }

    /// Sets the matching strategy. Rebuilds the visible list in place.
    pub fn set_matching(&mut self, matching: CommandMatching) {
        self.matching = matching;
        self.refresh_filter();
    }

    /// The current matching strategy.
    pub fn matching(&self) -> CommandMatching {
        self.matching
    }

    /// The generic popup underneath, for styling and layout options.
    pub fn popup(&self) -> &Popup<CommandSpec> {
        &self.popup
    }

    /// The generic popup underneath, mutably.
    pub fn popup_mut(&mut self) -> &mut Popup<CommandSpec> {
        &mut self.popup
    }

    /// Whether the popup should be drawn right now.
    pub fn is_visible(&self) -> bool {
        self.popup.is_open() && !self.popup.is_empty()
    }

    /// The preferred height, including border rows.
    pub fn desired_height(&self) -> u16 {
        self.popup.desired_height()
    }

    /// Renders above `anchor` and returns the occupied rectangle.
    pub fn render(&mut self, anchor: Rect, bounds: Rect, buf: &mut Buffer) -> Option<Rect> {
        self.popup.render(anchor, bounds, buf)
    }

    /// Handles navigation and acceptance keys through the underlying popup.
    ///
    /// Esc closes the palette and remembers the current prefix, so repeated
    /// [`Self::sync_from_input`] calls with the same input stay closed until
    /// the prefix changes.
    pub fn handle_input(&mut self, input: Input) -> PopupAction {
        let action = self.popup.handle_input(input);
        if action == PopupAction::Dismiss {
            self.dismissed_prefix = self.prefix.clone();
        }
        action
    }

    /// Handles a mouse click inside a rectangle returned by [`Self::render`].
    pub fn handle_mouse(&mut self, event: MouseEvent, area: Rect) -> PopupAction {
        self.popup.handle_mouse(event, area)
    }

    fn refresh_filter(&mut self) {
        let matching = self.matching;
        self.popup
            .set_ranked_filter(move |command, query| command.match_score(query, matching));
    }
}

fn normalise(query: &str) -> String {
    query.trim_start_matches('/').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands() -> Vec<CommandSpec> {
        vec![
            CommandSpec::new("model", "Choose a model"),
            CommandSpec::new("mode", "Set modes"),
            CommandSpec::new("remote", "A remote thing"),
            CommandSpec::new("help", "Show help").with_alias("h"),
        ]
    }

    fn popup() -> CommandPopup {
        CommandPopup::new(Theme::default(), commands())
    }

    fn labels(popup: &CommandPopup) -> Vec<&str> {
        popup
            .visible_commands()
            .into_iter()
            .map(|command| command.name.as_str())
            .collect()
    }

    #[test]
    fn trigger_requires_a_bare_slash_prefix() {
        assert_eq!(CommandPopup::trigger_prefix("/"), Some(""));
        assert_eq!(CommandPopup::trigger_prefix("/mo"), Some("mo"));
        assert_eq!(CommandPopup::trigger_prefix("/model "), None);
        assert_eq!(CommandPopup::trigger_prefix("//model"), None);
        assert_eq!(CommandPopup::trigger_prefix("model"), None);
        assert_eq!(CommandPopup::trigger_prefix("/model\n"), None);
        assert!(CommandPopup::is_triggered("/"));
        assert!(!CommandPopup::is_triggered("//"));
    }

    #[test]
    fn sync_opens_and_closes_with_the_trigger() {
        let mut popup = popup();
        assert!(!popup.is_visible());
        assert!(popup.sync_from_input("/mo"));
        assert!(popup.is_visible());
        assert_eq!(labels(&popup), vec!["model", "mode", "remote"]);
        assert!(!popup.sync_from_input("/model "));
        assert!(!popup.is_visible());
    }

    #[test]
    fn prefix_matches_rank_before_substring_matches() {
        let mut popup = popup();
        popup.sync_from_input("/mo");
        assert_eq!(labels(&popup), vec!["model", "mode", "remote"]);
    }

    #[test]
    fn strict_prefix_mode_hides_substring_matches() {
        let mut popup = popup();
        popup.set_matching(CommandMatching::Prefix);
        popup.sync_from_input("/mo");
        assert_eq!(labels(&popup), vec!["model", "mode"]);
    }

    #[test]
    fn aliases_match_but_complete_to_the_canonical_name() {
        let mut popup = popup();
        popup.set_matching(CommandMatching::Prefix);
        popup.sync_from_input("/h");
        assert_eq!(labels(&popup), vec!["help"]);
        assert_eq!(
            popup.completion(),
            Some(CommandCompletion::Insert("/help ".to_string()))
        );
    }

    #[test]
    fn selection_resets_to_the_first_match_when_the_prefix_changes() {
        let mut popup = popup();
        popup.sync_from_input("/m");
        popup.handle_input(Input::Down);
        assert_eq!(popup.popup().selected_index(), 1);
        popup.sync_from_input("/mo");
        assert_eq!(popup.popup().selected_index(), 0);
    }

    #[test]
    fn selected_command_and_completion() {
        let mut popup = popup();
        popup.sync_from_input("/mod");
        assert_eq!(
            popup.selected_command().map(|c| c.name.as_str()),
            Some("model")
        );
        assert_eq!(
            popup.completion(),
            Some(CommandCompletion::Insert("/model ".to_string()))
        );
    }

    #[test]
    fn no_match_means_no_completion() {
        let mut popup = popup();
        popup.sync_from_input("/zzz");
        assert!(!popup.is_visible());
        assert_eq!(popup.selected_command(), None);
        assert_eq!(popup.completion(), None);
        assert_eq!(popup.handle_input(Input::Enter), PopupAction::None);
    }

    #[test]
    fn esc_dismisses_the_command_popup_until_the_prefix_changes() {
        let mut popup = popup();
        popup.sync_from_input("/mo");
        assert_eq!(popup.handle_input(Input::Esc), PopupAction::Dismiss);
        assert!(!popup.is_visible());

        // A per-frame sync with the same input must not reopen it.
        assert!(!popup.sync_from_input("/mo"));
        assert!(!popup.is_visible());

        assert!(popup.sync_from_input("/mod"));
        assert!(popup.is_visible());
    }

    #[test]
    fn match_score_prefers_exact_then_prefix_then_substring() {
        let command = CommandSpec::new("model", "Choose a model").with_alias("m");
        assert_eq!(
            command.match_score("model", CommandMatching::PrefixThenSubstring),
            Some(0)
        );
        assert_eq!(
            command.match_score("mo", CommandMatching::PrefixThenSubstring),
            Some(1)
        );
        assert_eq!(
            command.match_score("m", CommandMatching::PrefixThenSubstring),
            Some(1)
        );
        assert_eq!(
            command.match_score("ode", CommandMatching::PrefixThenSubstring),
            Some(4)
        );
        assert_eq!(
            command.match_score("choose", CommandMatching::PrefixThenSubstring),
            Some(6)
        );
        assert_eq!(command.match_score("choose", CommandMatching::Prefix), None);
    }
}
