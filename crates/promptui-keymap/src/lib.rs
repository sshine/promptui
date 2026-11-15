//! Layered key bindings and command dispatch for promptui.
//!
//! `promptui-keymap` turns crossterm key events into named commands. It uses
//! [`crokey`] for parsing and formatting shortcuts, so configuration strings
//! like `Ctrl-s`, `g g` and `<leader> f` behave the same as key strokes typed
//! in a Kitty-capable terminal.
//!
//! Applications that enable the Kitty keyboard protocol can preprocess crossterm
//! events with [`Combiner`] and then feed the resulting key event to
//! [`Keymap::handle_key`].
//!
//! # Quick start
//!
//! ```
//! use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
//! use promptui_keymap::Keymap;
//!
//! let mut keymap = Keymap::<&str>::new();
//! keymap.bind("ctrl-s", "save")?;
//!
//! let event = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
//! let result = keymap.handle_key(&event);
//! assert_eq!(result.command(), Some(&"save"));
//!
//! let dispatch = keymap.dispatch_command(&"save");
//! assert!(dispatch);
//! # Ok::<(), promptui_keymap::KeymapError>(())
//! ```
//!
//! # Layers and focus
//!
//! Bindings live in [`Layer`]s. Higher priorities win; within the same
//! priority the newest layer wins. Layers can be scoped to the exact focus
//! ([`FocusMode::Focus`]) or to any ancestor on the focus path
//! ([`FocusMode::FocusWithin`]).
//!
//! ```
//! use promptui_keymap::{Keymap, Layer};
//!
//! let mut keymap = Keymap::<&str>::new();
//! keymap.add_layer(
//!     Layer::new("editor")
//!         .focus("editor")
//!         .bind("ctrl-s", "save")?,
//! )?;
//!
//! keymap.set_focus("editor");
//! assert_eq!(keymap.active_keys().len(), 1);
//!
//! keymap.set_focus("chat");
//! assert!(keymap.active_keys().is_empty());
//! # Ok::<(), promptui_keymap::KeymapError>(())
//! ```
//!
//! # Multi-key sequences and leaders
//!
//! Incomplete sequences return [`KeyResult::Pending`]. The application should
//! schedule a timer from [`Keymap::deadline`] and call
//! [`Keymap::expire_pending`] when it fires. Focus changes cancel pending
//! sequences automatically.
//!
//! ```
//! use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
//! use promptui_keymap::{KeyResult, KeyStroke, Keymap};
//!
//! let mut keymap = Keymap::<&str>::new().with_leader(KeyStroke::parse("space")?);
//! keymap.bind_leader("f", "find-file")?;
//!
//! let leader = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
//! let result = keymap.handle_key(&leader);
//! let KeyResult::Pending(pending) = result else {
//!     panic!("leader should start a pending sequence");
//! };
//! assert!(pending.leader);
//! assert!(keymap.deadline().is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod binding;
pub mod command;
pub mod error;
pub mod key;
pub mod keymap;
pub mod layer;

pub use binding::Binding;
pub use command::{Command, Condition, FocusMode, FocusTarget};
pub use crokey::Combiner;
pub use error::{KeymapError, ShortcutError};
pub use key::{KeySequence, KeyStroke, Shortcut};
pub use keymap::{
    ActiveBinding, BindingLocation, Conflict, KeyResult, Keymap, PendingSequence, RejectReason,
};
pub use layer::Layer;
