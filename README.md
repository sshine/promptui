# promptui

A TUI widget collection for [Ratatui][ratatui], modelled on the look and feel of OpenCode's CLI.

[ratatui]: https://ratatui.rs

## Widgets

| Widget | Purpose |
| --- | --- |
| `agent_overview` | Summary panel for a running agent |
| `agent_scope` | Nested agent context with focus handling |
| `border_box` | Rounded-border container |
| `breadcrumb` | Path-style navigation trail |
| `command_popup` | Slash-command palette with prefix completion |
| `confirm_dialog` | Centered confirmation modal over a dimmed background |
| `message_list` | Scrollable chat transcript |
| `notice` | Inline info, warning and error callouts |
| `padding` | Inset wrapper for any widget |
| `popup` | Filterable, scrollable selection overlay |
| `questionnaire` | Multi-question prompt flow |
| `scroll_box` | Viewport with scroll state |
| `scrollbar` | Standalone scrollbar indicator |
| `spinner` | Activity indicator |
| `status_bar` | Bottom bar with model, latency and hints |
| `streaming_text` | Character-by-character text reveal |
| `tab_bar` | Wrapping three-line tab strip with accent bars |
| `text_field` | Single-line input with cursor |
| `todo_list` | Checklist with progress |
| `truncated_block` | Height-capped block with overflow marker |
| `turn_activity` | Per-turn activity summary, one-line item rows and item details |
| `word_wrap` | Unicode-aware line breaking, alignment and width methods |

Widgets share a `theme` for colors and an `input`/`focus` layer for key routing.
The non-visual `text_input` module adds `TextInputState`, a reusable composer
controller with input history, unsent draft browsing, a kill ring and grouped
undo/redo. The `scroll` module adds `ScrollAccumulator` to fold mouse-wheel
bursts into one signed delta for `ScrollBox::scroll_by`, so a fast wheel or
trackpad does not trigger a redraw per SGR event.

## Workspace crates

| Crate | Provides |
| --- | --- |
| `promptui-core` | Core widgets, theme, input, focus, shared animation clock and text selection/extmarks |
| `promptui-code` | `Code` and `Diff` widgets with tree-sitter highlighting |
| `promptui-markdown` | Streaming CommonMark/GFM with tables, math, inline hooks and code blocks |
| `promptui-keymap` | Layered key bindings, sequences, commands and focus scopes |
| `promptui-terminal` | App-driven OSC helpers and terminal capability detection |
| `promptui-media` | `ProtocolImage` for Sixel/Kitty/iTerm2 and half-block images |
| `promptui-qrcode` | QR codes with a local block/octant renderer |
| `promptui-embedded-terminal` | `vt100` terminal widget with optional PTY sessions |
| `promptui-three` | Minimal offscreen `wgpu` renderer producing RGBA frames |

`promptui-three` is not published yet.

## Examples

```
cargo run -p promptui-examples --bin chat
cargo run -p promptui-examples --bin demo2
cargo run -p promptui-examples --bin demo3
cargo run -p promptui-examples --bin media
cargo run -p promptui-examples --bin qrcode
cargo run -p promptui-examples --bin three
cargo run -p promptui-examples --bin hello
cargo run -p promptui-examples --bin undo
```

`just demo-undo` runs the centred composer undo playground.

`media`, `qrcode` and `three` are focused viewers for the media, QR and 3D crates.

## Development

The repository ships a Nix flake with the toolchain, formatters and hooks:

```
nix develop
just --list
```

## License

MIT OR Apache-2.0.
