//! The layered keymap, matching engine and command dispatch.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    hash::Hash,
    time::{Duration, Instant},
};

use crossterm::event::{KeyEvent, KeyEventKind};

use crate::{
    Binding, Command, Condition, FocusMode, FocusTarget, KeySequence, KeyStroke, KeymapError, Layer,
};

const DEFAULT_LAYER_NAME: &str = "bindings";
const INTERCEPT_LAYER_NAME: &str = "$intercepts";

/// The result of feeding one key event to [`Keymap::handle_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyResult<C> {
    /// The key completed a binding and a command should run.
    Consumed {
        /// The command to dispatch.
        command: C,
        /// The complete sequence that matched.
        sequence: KeySequence,
        /// The layer that supplied the binding.
        layer: String,
        /// Whether the winning binding is a key intercept.
        intercepted: bool,
        /// Whether default input handling must not also see the key.
        prevent_default: bool,
    },
    /// The key is a valid prefix of one or more bindings; more input is needed.
    Pending(PendingSequence<C>),
    /// The key matched part of a binding but the sequence or its guards failed.
    Rejected {
        /// The sequence that was attempted.
        sequence: KeySequence,
        /// The layer whose binding rejected the key, when one was involved.
        layer: Option<String>,
        /// Why the key was rejected.
        reason: RejectReason,
    },
    /// The key is not part of any binding.
    NotFound,
}

impl<C> KeyResult<C> {
    /// Whether the result consumed the key and produced a command.
    #[must_use]
    pub fn is_consumed(&self) -> bool {
        matches!(self, Self::Consumed { .. })
    }

    /// Whether the result is waiting for more keys.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending(_))
    }

    /// Whether a matching binding rejected the key.
    #[must_use]
    pub fn is_rejected(&self) -> bool {
        matches!(self, Self::Rejected { .. })
    }

    /// Whether the key matched nothing.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound)
    }

    /// The command produced by a consumed result.
    #[must_use]
    pub fn command(&self) -> Option<&C> {
        match self {
            Self::Consumed { command, .. } => Some(command),
            _ => None,
        }
    }

    /// The sequence associated with the result, when there is one.
    #[must_use]
    pub fn sequence(&self) -> Option<&KeySequence> {
        match self {
            Self::Consumed { sequence, .. } | Self::Rejected { sequence, .. } => Some(sequence),
            Self::Pending(pending) => Some(&pending.sequence),
            Self::NotFound => None,
        }
    }

    /// The pending deadline, if this result is pending.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        match self {
            Self::Pending(pending) => pending.deadline,
            _ => None,
        }
    }

    /// Consume the result and return its command, if any.
    #[must_use]
    pub fn into_command(self) -> Option<C> {
        match self {
            Self::Consumed { command, .. } => Some(command),
            _ => None,
        }
    }
}

/// A partially matched multi-key sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSequence<C> {
    /// The keys entered so far.
    pub sequence: KeySequence,
    /// Commands whose bindings start with `sequence`.
    pub commands: Vec<C>,
    /// When the application should expire this pending sequence.
    ///
    /// This is `None` when the keymap has no configured timeout.
    pub deadline: Option<Instant>,
    /// Whether the sequence begins with the configured leader key.
    pub leader: bool,
}

impl<C> PendingSequence<C> {
    /// The keys entered so far.
    #[must_use]
    pub fn sequence(&self) -> &KeySequence {
        &self.sequence
    }

    /// The deadline for this pending sequence.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
}

/// Why a key sequence was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectReason {
    /// The sequence does not complete any binding and is no longer a prefix.
    UnknownSequence,
    /// A binding's enabled predicate returned `false`.
    Disabled,
    /// A binding's data condition did not match.
    Condition {
        /// The condition key.
        key: String,
        /// The required value.
        expected: String,
        /// The actual value in the keymap data, if present.
        actual: Option<String>,
    },
}

/// A binding visible to a help screen, in precedence order.
#[derive(Debug)]
pub struct ActiveBinding<'a, C> {
    /// The full shortcut.
    pub shortcut: &'a KeySequence,
    /// The command ID.
    pub command: &'a C,
    /// The layer that owns the binding.
    pub layer: &'a str,
    /// The layer priority.
    pub priority: i32,
    /// Command title, when metadata was registered.
    pub title: Option<&'a str>,
    /// Command description, when metadata was registered.
    pub description: Option<&'a str>,
    /// Command category, when metadata was registered.
    pub category: Option<&'a str>,
    /// Command group, when metadata was registered.
    pub group: Option<&'a str>,
    /// Whether the command is hidden from help screens.
    pub hidden: bool,
    /// The underlying binding.
    pub binding: &'a Binding<C>,
}

/// A binding's location and command in a conflict diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingLocation<C> {
    /// The layer name.
    pub layer: String,
    /// The layer priority.
    pub priority: i32,
    /// The bound command.
    pub command: C,
}

/// A shortcut registered by more than one layer.
///
/// `winner` is the binding that would win at dispatch time; `loser` is
/// shadowed. Same-layer duplicates are rejected at registration and never
/// appear here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict<C> {
    /// The duplicated shortcut.
    pub sequence: KeySequence,
    /// The higher-precedence binding.
    pub winner: BindingLocation<C>,
    /// The shadowed binding.
    pub loser: BindingLocation<C>,
}

/// A layered keymap with pending sequences, focus scopes and dispatch metadata.
///
/// # Example
///
/// ```
/// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
/// use promptui_keymap::Keymap;
///
/// let mut keymap = Keymap::<&str>::new();
/// keymap.bind("ctrl-s", "save")?;
///
/// let event = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
/// let result = keymap.handle_key(&event);
/// assert!(result.is_consumed());
/// assert_eq!(result.command(), Some(&"save"));
/// # Ok::<(), promptui_keymap::KeymapError>(())
/// ```
pub struct Keymap<C = String> {
    layers: Vec<Layer<C>>,
    commands: HashMap<C, Command<C>>,
    actions: HashMap<C, Box<dyn FnMut()>>,
    focus: Vec<FocusTarget>,
    data: BTreeMap<String, String>,
    pending: Option<PendingSequence<C>>,
    timeout: Option<Duration>,
    leader: Option<KeyStroke>,
    next_order: u64,
    default_layer: Option<usize>,
    intercept_layer: Option<usize>,
}

impl<C> Default for Keymap<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Keymap<C> {
    /// Create an empty keymap with a one-second sequence timeout.
    #[must_use]
    pub fn new() -> Self {
        Self {
            layers: Vec::new(),
            commands: HashMap::new(),
            actions: HashMap::new(),
            focus: Vec::new(),
            data: BTreeMap::new(),
            pending: None,
            timeout: Some(Duration::from_secs(1)),
            leader: None,
            next_order: 0,
            default_layer: None,
            intercept_layer: None,
        }
    }

    /// Set the pending-sequence timeout. `None` disables automatic expiry.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Change the pending-sequence timeout.
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    /// The configured pending-sequence timeout.
    #[must_use]
    pub fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    /// Set the leader key.
    #[must_use]
    pub fn with_leader(mut self, leader: KeyStroke) -> Self {
        self.leader = Some(leader);
        self
    }

    /// Set the leader key.
    pub fn set_leader(&mut self, leader: KeyStroke) {
        self.leader = Some(leader);
    }

    /// Set the leader key by parsing a single stroke.
    pub fn set_leader_str(&mut self, leader: &str) -> Result<(), KeymapError> {
        self.leader = Some(KeyStroke::parse(leader)?);
        Ok(())
    }

    /// The configured leader key.
    #[must_use]
    pub fn leader(&self) -> Option<KeyStroke> {
        self.leader
    }

    /// Set a data value used by binding conditions.
    pub fn set_data(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.data.insert(key.into(), value.into());
    }

    /// Remove a data value.
    pub fn remove_data(&mut self, key: &str) -> Option<String> {
        self.data.remove(key)
    }

    /// Set the conventional `mode` data entry.
    pub fn set_mode(&mut self, mode: impl Into<String>) {
        self.set_data("mode", mode);
    }

    /// The conventional `mode` data entry.
    #[must_use]
    pub fn mode(&self) -> Option<&str> {
        self.data.get("mode").map(String::as_str)
    }

    /// All binding condition data.
    #[must_use]
    pub fn data(&self) -> &BTreeMap<String, String> {
        &self.data
    }

    /// Add another data value during construction.
    #[must_use]
    pub fn with_data(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_data(key, value);
        self
    }

    /// Replace the focus path with a single focused target.
    ///
    /// Pending sequences are cancelled because a focus change invalidates the
    /// context in which they started.
    pub fn set_focus(&mut self, target: impl Into<FocusTarget>) {
        self.focus.clear();
        self.focus.push(target.into());
        self.cancel_pending();
    }

    /// Clear the focus path.
    pub fn clear_focus(&mut self) {
        self.focus.clear();
        self.cancel_pending();
    }

    /// Push a child focus target onto the focus path.
    pub fn push_focus(&mut self, target: impl Into<FocusTarget>) {
        self.focus.push(target.into());
        self.cancel_pending();
    }

    /// Pop the innermost focus target.
    pub fn pop_focus(&mut self) -> Option<FocusTarget> {
        let popped = self.focus.pop();
        if popped.is_some() {
            self.cancel_pending();
        }
        popped
    }

    /// The currently focused target.
    #[must_use]
    pub fn focus(&self) -> Option<&str> {
        self.focus.last().map(String::as_str)
    }

    /// The whole focus path, from outermost to innermost.
    #[must_use]
    pub fn focus_path(&self) -> &[FocusTarget] {
        &self.focus
    }

    /// Add a layer.
    ///
    /// A layer's name must be unique and it may not contain the same shortcut
    /// twice. Conflicting shortcuts across layers are allowed and reported by
    /// [`Keymap::conflicts`].
    pub fn add_layer(&mut self, mut layer: Layer<C>) -> Result<&mut Self, KeymapError> {
        if self
            .layers
            .iter()
            .any(|existing| existing.name == layer.name)
        {
            return Err(KeymapError::DuplicateLayer { layer: layer.name });
        }
        if let Some(sequence) = layer.duplicate_sequence() {
            return Err(KeymapError::Conflict {
                sequence: sequence.clone(),
                layer: layer.name.clone(),
            });
        }
        layer.order = self.next_order;
        self.next_order += 1;
        self.layers.push(layer);
        Ok(self)
    }

    /// Add a layer during construction.
    pub fn with_layer(mut self, layer: Layer<C>) -> Result<Self, KeymapError> {
        self.add_layer(layer)?;
        Ok(self)
    }

    /// All layers in insertion order.
    #[must_use]
    pub fn layers(&self) -> &[Layer<C>] {
        &self.layers
    }

    /// Find a layer by name.
    #[must_use]
    pub fn layer(&self, name: &str) -> Option<&Layer<C>> {
        self.layers.iter().find(|layer| layer.name == name)
    }

    /// All bindings across all layers, regardless of whether they are active.
    pub fn bindings(&self) -> impl Iterator<Item = &Binding<C>> {
        self.layers.iter().flat_map(|layer| layer.bindings())
    }

    /// Parse a shortcut and add it to the default layer.
    pub fn bind(&mut self, shortcut: &str, command: C) -> Result<&mut Self, KeymapError> {
        let sequence = KeySequence::parse_with_leader(shortcut, self.leader)?;
        self.bind_sequence(sequence, command)
    }

    /// Add a parsed shortcut to the default layer.
    pub fn bind_sequence(
        &mut self,
        shortcut: KeySequence,
        command: C,
    ) -> Result<&mut Self, KeymapError> {
        self.add_binding_to_default(Binding::new(command, shortcut))
    }

    /// Add an existing binding to the default layer.
    pub fn add_binding(&mut self, binding: Binding<C>) -> Result<&mut Self, KeymapError> {
        self.add_binding_to_default(binding)
    }

    /// Bind a leader-prefixed shortcut such as `s` as `<leader> s`.
    pub fn bind_leader(&mut self, shortcut: &str, command: C) -> Result<&mut Self, KeymapError> {
        let leader = self.leader.ok_or(KeymapError::LeaderNotConfigured)?;
        let suffix = KeySequence::parse(shortcut)?;
        let strokes = std::iter::once(leader).chain(suffix.into_strokes());
        self.bind_sequence(KeySequence::new(strokes), command)
    }

    /// Add a high-priority intercept binding.
    ///
    /// Intercepts are consulted before ordinary bindings and default to
    /// `prevent_default`.
    pub fn intercept(&mut self, shortcut: &str, command: C) -> Result<&mut Self, KeymapError> {
        let sequence = KeySequence::parse_with_leader(shortcut, self.leader)?;
        self.intercept_sequence(sequence, command)
    }

    /// Add a high-priority intercept binding from a parsed sequence.
    pub fn intercept_sequence(
        &mut self,
        sequence: KeySequence,
        command: C,
    ) -> Result<&mut Self, KeymapError> {
        let binding = Binding::new(command, sequence)
            .intercept()
            .prevent_default();
        let index = self.ensure_intercept_layer();
        if self.layers[index].contains_sequence(&binding.shortcut) {
            return Err(KeymapError::Conflict {
                sequence: binding.shortcut,
                layer: self.layers[index].name.clone(),
            });
        }
        self.layers[index].add(binding)?;
        Ok(self)
    }

    fn ensure_default_layer(&mut self) -> usize {
        if let Some(index) = self.default_layer {
            return index;
        }
        if let Some(index) = self
            .layers
            .iter()
            .position(|layer| layer.name == DEFAULT_LAYER_NAME)
        {
            self.default_layer = Some(index);
            return index;
        }
        let mut layer = Layer::new(DEFAULT_LAYER_NAME);
        layer.order = self.next_order;
        self.next_order += 1;
        self.layers.push(layer);
        let index = self.layers.len() - 1;
        self.default_layer = Some(index);
        index
    }

    fn ensure_intercept_layer(&mut self) -> usize {
        if let Some(index) = self.intercept_layer {
            return index;
        }
        let mut layer = Layer::new(INTERCEPT_LAYER_NAME)
            .priority(i32::MAX)
            .prevent_default();
        layer.order = self.next_order;
        self.next_order += 1;
        self.layers.push(layer);
        let index = self.layers.len() - 1;
        self.intercept_layer = Some(index);
        index
    }

    fn add_binding_to_default(&mut self, binding: Binding<C>) -> Result<&mut Self, KeymapError> {
        let index = self.ensure_default_layer();
        if self.layers[index].contains_sequence(&binding.shortcut) {
            return Err(KeymapError::Conflict {
                sequence: binding.shortcut,
                layer: self.layers[index].name.clone(),
            });
        }
        self.layers[index].add(binding)?;
        Ok(self)
    }

    /// Feed a key event to the keymap using the current time.
    ///
    /// Returns [`KeyResult::Consumed`] for a complete command,
    /// [`KeyResult::Pending`] while a multi-key sequence is incomplete,
    /// [`KeyResult::Rejected`] when guards or sequence continuation fail, and
    /// [`KeyResult::NotFound`] when the key belongs to no binding.
    pub fn handle_key(&mut self, key: &KeyEvent) -> KeyResult<C>
    where
        C: Clone,
    {
        self.handle_key_at(key, Instant::now())
    }

    /// Feed a key event at an explicit time.
    ///
    /// This is the deterministic variant of [`Keymap::handle_key`], useful for
    /// tests and for applications that drive the clock themselves.
    pub fn handle_key_at(&mut self, key: &KeyEvent, at: Instant) -> KeyResult<C>
    where
        C: Clone,
    {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return KeyResult::NotFound;
        }

        let expired = self
            .pending
            .as_ref()
            .and_then(|pending| pending.deadline)
            .is_some_and(|deadline| at >= deadline);
        if expired {
            self.pending = None;
        }

        let previous = self.pending.take();
        let had_pending = previous.is_some();
        let stroke = KeyStroke::from_key_event(key);
        let sequence = previous.map_or_else(
            || KeySequence::single(stroke),
            |pending| pending.sequence.appended(stroke),
        );

        match self.match_sequence(&sequence) {
            MatchOutcome::Exact {
                command,
                layer,
                intercepted,
                prevent_default,
            } => KeyResult::Consumed {
                command,
                sequence,
                layer,
                intercepted,
                prevent_default,
            },
            MatchOutcome::Prefix(commands) => {
                let deadline = self.timeout.and_then(|timeout| at.checked_add(timeout));
                let leader = self
                    .leader
                    .is_some_and(|leader| sequence.first() == Some(&leader));
                let pending = PendingSequence {
                    sequence,
                    commands,
                    deadline,
                    leader,
                };
                self.pending = Some(pending.clone());
                KeyResult::Pending(pending)
            }
            MatchOutcome::Rejected { layer, reason } => KeyResult::Rejected {
                sequence,
                layer,
                reason,
            },
            MatchOutcome::None if had_pending => KeyResult::Rejected {
                sequence,
                layer: None,
                reason: RejectReason::UnknownSequence,
            },
            MatchOutcome::None => KeyResult::NotFound,
        }
    }

    /// The deadline of the current pending sequence, if any.
    ///
    /// Applications can use this to schedule a timer and then call
    /// [`Keymap::expire_pending`] when it fires.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().and_then(|pending| pending.deadline)
    }

    /// The current pending sequence.
    #[must_use]
    pub fn pending(&self) -> Option<&PendingSequence<C>> {
        self.pending.as_ref()
    }

    /// Whether a sequence is pending.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Cancel the pending sequence, if any.
    pub fn cancel_pending(&mut self) -> Option<PendingSequence<C>> {
        self.pending.take()
    }

    /// Expire the pending sequence if `now` has reached its deadline.
    ///
    /// Returns the expired sequence so callers can report it or update a
    /// status line.
    pub fn expire_pending(&mut self, now: Instant) -> Option<PendingSequence<C>> {
        let expired = self
            .pending
            .as_ref()
            .and_then(|pending| pending.deadline)
            .is_some_and(|deadline| now >= deadline);
        if expired { self.pending.take() } else { None }
    }

    /// Find the highest-precedence active binding for a complete sequence.
    #[must_use]
    pub fn binding_for(&self, sequence: &KeySequence) -> Option<&Binding<C>> {
        self.ordered_candidates()
            .into_iter()
            .find(|candidate| {
                candidate.binding.shortcut == *sequence
                    && self.binding_guard(candidate.binding).is_ok()
            })
            .map(|candidate| candidate.binding)
    }

    /// All bindings that dispatch `command`, across all layers.
    #[must_use]
    pub fn bindings_for_command(&self, command: &C) -> Vec<&Binding<C>>
    where
        C: PartialEq,
    {
        self.bindings()
            .filter(|binding| binding.command == *command)
            .collect()
    }

    /// Active bindings in precedence order, suitable for a help screen.
    #[must_use]
    pub fn active_bindings(&self) -> Vec<ActiveBinding<'_, C>>
    where
        C: Eq + Hash,
    {
        self.ordered_candidates()
            .into_iter()
            .filter(|candidate| self.binding_guard(candidate.binding).is_ok())
            .map(|candidate| {
                let metadata = self.commands.get(&candidate.binding.command);
                ActiveBinding {
                    shortcut: &candidate.binding.shortcut,
                    command: &candidate.binding.command,
                    layer: &candidate.layer.name,
                    priority: candidate.layer.priority,
                    title: metadata.map(|command| command.title.as_str()),
                    description: metadata.and_then(|command| command.description.as_deref()),
                    category: metadata.and_then(|command| command.category.as_deref()),
                    group: metadata.and_then(|command| command.group.as_deref()),
                    hidden: metadata.is_some_and(|command| command.hidden),
                    binding: candidate.binding,
                }
            })
            .collect()
    }

    /// Shortcuts for all currently active bindings, in precedence order.
    #[must_use]
    pub fn active_keys(&self) -> Vec<KeySequence> {
        self.ordered_candidates()
            .into_iter()
            .filter(|candidate| self.binding_guard(candidate.binding).is_ok())
            .map(|candidate| candidate.binding.shortcut.clone())
            .collect()
    }

    /// Register command metadata for help screens and command palettes.
    pub fn register_command(&mut self, command: Command<C>) -> &mut Self
    where
        C: Clone + Eq + Hash,
    {
        self.commands.insert(command.id.clone(), command);
        self
    }

    /// Command metadata by ID.
    #[must_use]
    pub fn command(&self, id: &C) -> Option<&Command<C>>
    where
        C: Eq + Hash,
    {
        self.commands.get(id)
    }

    /// All registered command metadata.
    pub fn commands(&self) -> impl Iterator<Item = &Command<C>> {
        self.commands.values()
    }

    /// Register an action to run when a command is dispatched.
    pub fn set_action(&mut self, command: C, action: impl FnMut() + 'static) -> &mut Self
    where
        C: Eq + Hash,
    {
        self.actions.insert(command, Box::new(action));
        self
    }

    /// Run the action registered for `command`.
    ///
    /// Returns `true` when the command has a registered action, metadata or at
    /// least one binding. Commands may be dispatched even when the application
    /// wants to invoke them from a command palette rather than from a binding.
    pub fn dispatch_command(&mut self, command: &C) -> bool
    where
        C: Eq + Hash,
    {
        let ran_action = if let Some(action) = self.actions.get_mut(command) {
            action();
            true
        } else {
            false
        };
        ran_action
            || self.commands.contains_key(command)
            || self.bindings().any(|binding| binding.command == *command)
    }

    /// Alias for [`Keymap::dispatch_command`].
    pub fn perform_action(&mut self, command: &C) -> bool
    where
        C: Eq + Hash,
    {
        self.dispatch_command(command)
    }

    /// Run a closure with a command's metadata, if the command is registered.
    ///
    /// This is useful when the application's action list is kept outside the
    /// keymap and keyed by command ID.
    pub fn run_command<F, R>(&self, command: &C, action: F) -> Option<R>
    where
        C: Eq + Hash,
        F: FnOnce(&Command<C>) -> R,
    {
        self.commands.get(command).map(action)
    }

    /// Static conflict diagnostics across layers.
    ///
    /// Within a layer duplicate shortcuts are rejected at registration. Across
    /// layers duplicates are legal because priority and focus scopes decide the
    /// winner, but they may still surprise users and deserve a help-screen
    /// warning.
    #[must_use]
    pub fn conflicts(&self) -> Vec<Conflict<C>>
    where
        C: Clone,
    {
        let mut seen: HashMap<KeySequence, BindingLocation<C>> = HashMap::new();
        let mut conflicts = Vec::new();
        for layer in self.sorted_layers() {
            for binding in layer.bindings() {
                let location = BindingLocation {
                    layer: layer.name.clone(),
                    priority: layer.priority,
                    command: binding.command.clone(),
                };
                if let Some(winner) = seen.get(&binding.shortcut) {
                    conflicts.push(Conflict {
                        sequence: binding.shortcut.clone(),
                        winner: winner.clone(),
                        loser: location,
                    });
                } else {
                    seen.insert(binding.shortcut.clone(), location);
                }
            }
        }
        conflicts
    }

    /// Human-readable conflict diagnostics.
    #[must_use]
    pub fn conflict_report(&self) -> Vec<String>
    where
        C: Clone,
    {
        self.conflicts()
            .into_iter()
            .map(|conflict| {
                format!(
                    "{} in layer {:?} is shadowed by layer {:?} (priority {})",
                    conflict.sequence,
                    conflict.loser.layer,
                    conflict.winner.layer,
                    conflict.winner.priority
                )
            })
            .collect()
    }

    fn sorted_layers(&self) -> Vec<&Layer<C>> {
        let mut layers: Vec<_> = self.layers.iter().collect();
        layers.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| right.order.cmp(&left.order))
        });
        layers
    }

    fn ordered_candidates(&self) -> Vec<Candidate<'_, C>> {
        let mut candidates = Vec::new();
        for layer in self.sorted_layers() {
            if !self.layer_active(layer) {
                continue;
            }
            for binding in layer.bindings().iter().rev() {
                candidates.push(Candidate { layer, binding });
            }
        }
        candidates.sort_by(|left, right| {
            right
                .binding
                .intercept
                .cmp(&left.binding.intercept)
                .then_with(|| right.layer.priority.cmp(&left.layer.priority))
                .then_with(|| right.layer.order.cmp(&left.layer.order))
        });
        candidates
    }

    fn layer_active(&self, layer: &Layer<C>) -> bool {
        if !layer.is_enabled() || self.first_condition_failure(&layer.conditions).is_some() {
            return false;
        }
        match &layer.focus {
            None => true,
            Some(target) => match layer.focus_mode {
                FocusMode::Focus => self.focus.last() == Some(target),
                FocusMode::FocusWithin => self.focus.iter().any(|candidate| candidate == target),
            },
        }
    }

    fn first_condition_failure(&self, conditions: &[Condition]) -> Option<RejectReason> {
        for condition in conditions {
            let actual = self.data.get(&condition.key).cloned();
            if actual.as_deref() != Some(condition.value.as_str()) {
                return Some(RejectReason::Condition {
                    key: condition.key.clone(),
                    expected: condition.value.clone(),
                    actual,
                });
            }
        }
        None
    }

    fn binding_guard(&self, binding: &Binding<C>) -> Result<(), RejectReason> {
        if !binding.is_enabled() {
            return Err(RejectReason::Disabled);
        }
        if let Some(reason) = self.first_condition_failure(&binding.conditions) {
            return Err(reason);
        }
        Ok(())
    }

    fn match_sequence(&self, sequence: &KeySequence) -> MatchOutcome<C>
    where
        C: Clone,
    {
        let mut prefixes = Vec::new();
        for candidate in self.ordered_candidates() {
            let guard = self.binding_guard(candidate.binding);
            if guard.is_ok() && candidate.binding.shortcut.starts_with(sequence) {
                prefixes.push(candidate.binding.command.clone());
            }
            if candidate.binding.shortcut == *sequence {
                match guard {
                    Ok(()) => {
                        return MatchOutcome::Exact {
                            command: candidate.binding.command.clone(),
                            layer: candidate.layer.name.clone(),
                            intercepted: candidate.binding.intercept,
                            prevent_default: candidate.binding.prevent_default
                                || candidate.layer.prevent_default,
                        };
                    }
                    Err(reason) => {
                        let falls_through =
                            candidate.binding.fallthrough || candidate.layer.fallthrough;
                        if !falls_through {
                            return MatchOutcome::Rejected {
                                layer: Some(candidate.layer.name.clone()),
                                reason,
                            };
                        }
                    }
                }
            }
        }
        if prefixes.is_empty() {
            MatchOutcome::None
        } else {
            MatchOutcome::Prefix(prefixes)
        }
    }
}

impl<C: fmt::Debug> fmt::Debug for Keymap<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Keymap")
            .field("layers", &self.layers)
            .field("focus", &self.focus)
            .field("data", &self.data)
            .field("pending", &self.pending)
            .field("timeout", &self.timeout)
            .field("leader", &self.leader)
            .finish_non_exhaustive()
    }
}

struct Candidate<'a, C> {
    layer: &'a Layer<C>,
    binding: &'a Binding<C>,
}

enum MatchOutcome<C> {
    Exact {
        command: C,
        layer: String,
        intercepted: bool,
        prevent_default: bool,
    },
    Prefix(Vec<C>),
    Rejected {
        layer: Option<String>,
        reason: RejectReason,
    },
    None,
}
