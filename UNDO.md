# Composer undo playground

`TextInputState` keeps grouped undo/redo chunks for a `TextField`. Run the
centred playground with:

```sh
just demo-undo
```

The component sits in the middle of the screen so only the composer and its
undo state compete for attention. The status row reports the undo and redo
depths, the cursor, and the last controller outcome.

## Keys

| Key | Action |
| --- | --- |
| `Ctrl+Z` / `Super+Z` | Undo the newest chunk |
| `Ctrl+Shift+Z` / `Super+Shift+Z` | Redo the newest undone chunk |
| `Ctrl+Y` | Yank the most recent kill |
| `Ctrl+U`, `Ctrl+K`, `Ctrl+W`, `Ctrl+Shift+W` | Kill to start/end/word |
| `Alt+Z` | Demo-only redo fallback |

`Alt+Z` exists only in the playground. A terminal that cannot distinguish
`Ctrl+Shift+Z` from `Ctrl+Z` would otherwise make redo impossible to evaluate
by hand. The library mapping is tested in `promptui-core/src/input.rs`.

## Grouping rules

- Consecutive typing is one insert chunk.
- Consecutive backspaces, forward deletes, word deletes, line kills and the
  delete-to-line spellings are one delete chunk, even when mixed.
- Typing or pasting over a selection is one sealed replace chunk.
- A paste or yank is one sealed chunk.
- `Ctrl+U` clearing the whole buffer is one sealed chunk.
- Cursor motion, selection changes, history recall, submit, a different edit
  kind, or undo/redo close the current run.
- Undo restores the buffer, cursor, selection, scroll offset and extmarks.
- Submit and history recall clear undo.

## Scenario checklist

| # | Steps | Expected |
| --- | --- | --- |
| 1 | Type `hello`, `Ctrl+Z` | Buffer empty, `undo 0 · redo 1` |
| 2 | Type `hello world`, `Ctrl+W`, `Backspace`, `Ctrl+Z` | `hello world` restored as one delete chunk, `undo 1 · redo 1` |
| 3 | Type `abc def`, `Backspace`, `Left`, `Backspace`, `Ctrl+Z`, `Ctrl+Z` | `abc de` after the first undo, then `abc def`; two delete chunks |
| 4 | Type `abc`, `Backspace` twice, type `x`, `Ctrl+Z`, `Ctrl+Z` | `a` after the first undo, then `abc` |
| 5 | Type `hello`, `Ctrl+U`, `Ctrl+Z` | `hello` restored by the whole-buffer chunk |
| 6 | Type `hello world`, `Ctrl+W`, `Ctrl+Y`, `Ctrl+Z`, `Ctrl+Z` | `hello ` after the first undo, then `hello world` |
| 7 | Type `hello`, select all (`Ctrl+A` is not select-all in this demo), or use the unit-test path for a selection; undo | Selection text restored |
| 8 | Type `abc`, `Ctrl+Z`, `Alt+Z` | `abc` restored, `undo 1 · redo 0` |
| 9 | Run at 120x40, 80x24 and 60x20 | No clipped composer, status row, or scenario text |

Scenario 7 is covered by `typing_over_a_selection_restores_the_selection_on_undo`
because the playground has no select-all binding.

## Captures

The stills under `screenshots/` were captured with the
`agentic-tui-capture-nix` skill:

```sh
tui-capture --size 120x40 --wait-for 'undo playground' \
  --keys 'hello world' --key C-z \
  --out screenshots/undo-type-run \
  --expect 'undo 0 · redo 1' \
  -- ./target/debug/undo
```

`tui-shot` renders the same screen to a PNG. The text capture proves the
status and buffer; opening the PNG proves the centred panel, the input border
and the status row are laid out correctly.
