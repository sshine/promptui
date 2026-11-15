# Caching and incremental layout plan

Status: deferred design. This document is the handoff for a future agent. The
0.2.0 work implements the functional scroll, Markdown, editing and rendering
APIs, but deliberately does not implement the row-height, incremental-layout
or parse-tree caches described here.

The reason for deferring is that a cache is only useful when an actual caller
feeds it realistic content. Adding a cache without a workload risks locking in
an API that the widgets cannot use, adding invalidation bugs, and making the
first real benchmark misleading. This document defines the workload, the
invariants, and an implementation order so the cache can be built against real
usage rather than guessed at.

## Reference: what OpenTUI changed

OpenTUI's relevant work between 2026-08-21 and 2026-11-14:

- **0.7.0 — incremental layout.** An edit in a text view lays out only the
  lines that changed. A 10,000-line textarea lays out one line per keystroke,
  not 10,000. Text measurement at the render width reuses the previous layout;
  at another width only edited lines are measured.
- **0.8.0 — native scroll and shared animation clock.** A small change repaints
  only the rows around it. ScrollBox keeps its position when it and its content
  grow in the same frame. Scroll anchoring keeps a row stable through layout
  changes.
- **0.9.0 — `layoutMode: "list"`.** Children are laid out as a column without a
  flex pass over every row. Unchanged rows keep their solved size. Appending
  one row to a 1,000-row select costs 1.54M instructions in list mode versus
  22.39M before row-size reuse.
- **0.9.0 — Code lifecycle.** `Code::finish()` frees the parse tree once a
  stream stops growing; the next edit parses again. A transcript with 100
  written files uses 36 MB less heap.
- **0.9.0 — shared immutable themes and diff signs.** Views share theme and
  sign data instead of copying it.

OpenTUI can do this because it has a retained native scene. Ratatui is
immediate-mode: every frame asks each widget to render into a `Buffer`. We
cannot retain nodes, but we can retain **measurements and parsed artifacts**
keyed by content and width. That is the ratatui-shaped equivalent of the
above.

## Goals

1. A long `MessageList`/`ScrollBox` with thousands of rows must render a frame
   in work proportional to the viewport and the changed rows, not the total
   row count.
2. Appending to a followed transcript must not re-measure every prior row.
3. Scrolling must not re-wrap every row.
4. Resizing to a new width may invalidate all rows once; resizing back should
   be cheap if the previous width is still cached.
5. `Code` must release its parse tree when a stream finishes and must not
   re-parse unchanged code.
6. Cache invalidation must be explicit and testable. Stale output is worse
   than slow output.

## Non-goals

- A retained scene, Yoga/flexbox, or a native paint pipeline.
- Caching terminal cells or `Buffer` contents. Ratatui owns the back buffer.
- Replacing `ratatui::layout` or implementing a general constraint solver.
- Caching every widget by default. Start with the widgets that have a
  demonstrated workload: `MessageList`, `ScrollBox`, `TodoList`, `Code`,
  `Diff`, and `Markdown`.
- Persisting caches across processes.

## Existing surfaces to build on

- `promptui-core::widgets::scroll_box::Scrollable` currently exposes
  `content_height(width)` and `render_scrolled(area, buf, scroll_offset)`.
  Both are called every frame and both walk the content.
- `MessageList` stores `ContentBlock`s and computes wrapped heights in
  `content_height`; `render_scrolled` re-wraps visible blocks.
- `word_wrap::wrap_lines` and `count_wrapped_lines` are pure functions. They
  are the measurement boundary.
- `TruncatedBlock` already caps height, which is a natural place to short-
  circuit measurement.
- `Code`/`Diff`/`Markdown` live in separate crates and can own their caches
  without changing core.

The first implementation should introduce a cache abstraction in core and
then let each widget opt in.

## Proposed core abstraction

```rust
/// Identifies one measured row or block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowKey(pub u64);

/// A revision of a widget's content. Bumping it invalidates measurements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);

/// Width-dependent measurement key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeasureKey {
    pub revision: Revision,
    pub width: u16,
}
```

Do **not** key only by `RowKey` and assume order is stable. Appending is common,
but inserting a message or expanding a tool block shifts every later row. Use
stable block IDs assigned by the widget, not vector indexes.

A row cache can be:

```rust
pub struct RowHeightCache {
    width: u16,
    revision: Revision,
    heights: HashMap<RowKey, RowMeasurement>,
    total: u32,
    // Optional: MRU by width so resize-back is cheap without retaining every
    // old width. Keep this bounded.
    previous_widths: VecDeque<(u16, HashMap<RowKey, RowMeasurement>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowMeasurement {
    pub height: u16,
    pub revision: Revision,
}
```

Rules:

- `measure(key, content, width)` returns a cached height only if the row's
  revision and the requested width match.
- `remove(key)` subtracts its height from `total`.
- `insert_after(anchor, key, height)` adds and updates `total`.
- `set_width(width)` clears or swaps to a per-width cache, then recomputes
  lazily.
- `total()` is a checked sum; never let `u16` overflow. Internally use `u32`
  and saturate at `u16::MAX` only at the API edge.
- A row's height must be independent of the viewport height. If a widget's
  height depends on the viewport, it cannot use this cache.

## Widget integration

### MessageList / ScrollBox

Introduce a stable `BlockId` for each `ContentBlock` (monotonic, assigned on
insert). `ContentBlock` gets a content revision or a cheap `content_hash()`.

`MessageList` implements a new trait instead of the current simple
`Scrollable`:

```rust
pub trait MeasuredContent {
    fn revision(&self) -> Revision;
    fn block_count(&self) -> usize;
    fn block_id(&self, index: usize) -> BlockId;
    fn measure_block(&self, id: BlockId, width: u16) -> u16;
    fn render_block(&self, id: BlockId, area: Rect, buf: &mut Buffer);
}
```

`ScrollBox` owns the `RowHeightCache` and asks for only the blocks that
intersect the viewport. The visible range is found by prefix sums. For a
large list, keep a Fenwick tree or a chunked prefix-sum array rather than
walking every row:

```rust
pub struct HeightIndex {
    // Sum of heights for each fixed-size block of rows.
    chunks: Vec<u32>,
    chunk_rows: usize,
}
```

A Fenwick tree is simpler and adequate up to tens of thousands of rows. A
chunked index is easier to debug and has better locality. Choose one after a
benchmark.

`render_scrolled` becomes a viewport query:

```rust
fn render_viewport(&self, area: Rect, buf: &mut Buffer, first_row: u32);
```

The ScrollBox computes `first_row` from the offset and the height index, then
renders only the rows whose heights intersect `area`. Rows partially above
the viewport need a per-row clip offset; either render into a scratch buffer
or pass a row-local skip to the widget.

### List layout mode

Offer an explicit mode rather than silently changing layout:

```rust
pub enum LayoutMode {
    /// Measure every row each frame. Current behavior.
    Flex,
    /// Reuse unchanged row measurements; rows never grow or shrink.
    List,
}

pub fn layout_mode(&mut self, mode: LayoutMode);
```

In `List` mode:

- Rows are stacked in order and do not flex-grow or flex-shrink.
- Appending a row measures only the new row.
- Removing a row subtracts its measured height.
- Changing a row's content bumps its revision and re-measures only that row.
- Width changes invalidate the width-dependent cache.
- A row taller than the viewport is still clipped; no special-casing.

This is the ratatui analogue of OpenTUI's `layoutMode: "list"`. Document that
it is a measurement mode, not a constraint solver.

### Viewport culling

`ScrollBox` should compute the visible row range before calling content. The
content implementation must not be asked for heights of off-screen rows.
Tests should count measurement calls, not just compare pixels.

Add a `measure_calls()` test hook behind `#[cfg(test)]` or a `Metrics` struct
that is cheap in release builds.

### Scroll follow and anchors

The 0.2.0 scroll work already adds follow-tail and `ensure_visible`. The cache
must preserve these semantics:

- At bottom with follow enabled, new content does not change the visible
  content; the offset grows by the new content height.
- Scrolled up, new content does not move the viewport. Store the anchor as a
  `(BlockId, row_offset)` pair, not a raw pixel offset.
- An anchor to a removed block resolves to the nearest surviving block.
- `ensure_visible` computes from the height index, then clamps to
  `[0, total - viewport]`.
- A resize while following stays at bottom. A resize while anchored keeps the
  anchored row at the same viewport offset when possible.

Tests: append while following, append while scrolled up, insert above the
viewport, remove the anchored block, resize, and scroll to bottom to resume
follow.

### Text measurement cache

The pure wrap functions are the right boundary. Add:

```rust
pub struct WrapCache {
    width: u16,
    entries: HashMap<u64, WrappedText>, // key = content hash
}

pub struct WrappedText {
    pub lines: Vec<String>,
    pub display_widths: Vec<u16>,
    pub total_height: u16,
}
```

Use a content hash that includes the text, width, alignment, tab width and
width method. Do not hash only length. A simple `DefaultHasher` is fine for a
cache key; collisions are handled by storing the actual text/revision and
comparing on hit, or by using a 128-bit hash.

Do not cache every short string. Set a threshold (for example, only strings
longer than 64 bytes or rows already marked expensive) after profiling.

### Code parse-tree cache

`promptui-code::Code` already has `finish()`. The cache work should make the
lifecycle concrete:

- While streaming, keep the tree-sitter `Tree` and `Parser`; reparse only the
  changed range.
- On `finish()`, drop the tree and parser, keep the highlight spans or a
  compact style layer, and mark `finished = true`.
- On the next edit, recreate the parser and parse from scratch (or reuse the
  last tree if the edit is small).
- Do not retain per-line styled strings if the style layer can be applied at
  paint time.
- For `Diff`, share theme/sign data across rows instead of cloning per row,
  mirroring OpenTUI 0.9.0.

Tests: parse-tree drop after finish (use a test-only counter), no reparse on
unchanged text, append-only reparse, theme change without reparse, and memory
bounded over many streamed blocks.

### Markdown streaming cache

The Markdown widget has committed and open blocks. Cache:

- the committed block list and their rendered styles,
- the open block's source and parse state,
- inline-hook output keyed by block revision and hook revision.

When new text arrives, only the open block is reparsed. When the open block
closes, it becomes committed and its cache entry is frozen. A hook rerun
should not reparse the document.

### Diff layout cache

Cache per-row gutter width, wrapping and highlight spans. A split diff should
share the theme and sign allocations between the two code views. Invalidate
only the changed hunk on edits.

## Invalidation rules

Write these as tests, not comments only:

| Change | Invalidate |
| --- | --- |
| Text of row | that row's measurement and style spans |
| Insert/remove row | height index; keep other row measurements |
| Width | all width-dependent measurements; retain bounded previous widths |
| Theme/style | style spans, not row heights |
| Alignment/wrap options | row measurements and wrapped lines |
| Tab width/width method | row measurements and wrapped lines |
| Code filetype change | parse tree and highlight spans |
| Markdown hook change | inline-hook output, not block parse |
| Scroll position | nothing; only the viewport range |
| Visibility/park | animation state, not measurements |

## Benchmarks and workloads

Add a `benches/` or example-driven benchmark that uses realistic content:

1. **Append to 1,000-message transcript.** Measure total render time, measure
   calls, and allocations for appending one message at bottom while following.
2. **Append while scrolled up.** Same, and assert the viewport did not move.
3. **Scroll one page in a 10,000-row list.** Measure rendered rows and
   measurement calls.
4. **Resize 80x24 -> 120x40 -> 80x24.** Record the second 80x24 cost; it should
   be near zero if the previous-width cache is retained.
5. **Stream 1,000 code blocks.** Measure peak heap and parse-tree count after
   `finish()`.
6. **Markdown streaming append.** Measure reparsed blocks per append.

Use `std::hint::black_box` and report both time and allocation counts. A cache
that is fast but allocates per row has not solved the problem.

## Implementation order

1. Land the pure measurement API and `RowHeightCache` with exhaustive unit
   tests. No widget integration.
2. Integrate `MessageList` only. Add measure-call counters and benchmarks.
3. Integrate `ScrollBox` viewport queries and anchoring.
4. Add `LayoutMode::List` and document the compatibility behavior.
5. Add wrap cache after profiling real `MessageList` content.
6. Add Code parse-tree lifecycle and Markdown block cache in their crates.
7. Add Diff cache and shared theme/sign data.
8. Only then consider a generic cache for arbitrary widgets.

Do not skip step 2's counters. They are how we know the cache is used.

## Risks and open questions

- Ratatui's `Widget` API has no measurement phase. A cached widget must expose
  its own `height(width)` and the caller must use it. Decide whether to add a
  `MeasuredWidget` trait or keep it per-widget.
- A row's height can depend on more than width (font/terminal width method,
  wrapping mode). Include all of it in the key.
- Partial rows at the top of a viewport require clipping. A scratch buffer is
  simple but allocates; a row-local skip is faster but invasive. Benchmark.
- Removing the anchored block is inherently ambiguous. Prefer the next block,
  then the previous, and document it.
- Caches must be bounded. Use a per-width LRU and an entry limit; never let a
  long-lived app grow without bound.
- Tests must compare output with and without the cache. Add a debug mode that
  disables the cache and verifies identical buffers.

## Acceptance criteria

- A 10,000-row list scrolls and appends without per-row measurement.
- Resize-back is cheaper than the first resize.
- All existing snapshot tests pass with the cache enabled and disabled.
- Measure-call and allocation counters prove the intended work reduction.
- `Code` releases its tree on `finish()`.
- Markdown appends reparse only the open block.
- Documentation states which widgets use the cache and how to opt out.

## References

- OpenTUI 0.7.0 release notes: incremental layout and per-line measurement.
- OpenTUI 0.8.0 release notes: native scroll, anchors, shared animation clock.
- OpenTUI 0.9.0 release notes: `layoutMode: "list"`, Code `finish()`, shared
  themes, native Markdown block engine.
- OpenTUI source: `packages/core/src/Renderable.ts` (`layoutMode`),
  `packages/core/src/renderables/ScrollBox.ts`, and
  `packages/rust/crates/opentui/src/widget/scroll.rs`.
