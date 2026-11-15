//! Streaming CommonMark/GFM widget for promptui.
//!
//! [`Markdown`] parses markdown with `pulldown-cmark` and renders it with
//! ratatui. In streaming mode ([`Markdown::append`]) blocks that are already
//! followed by a blank line become *committed* and never change again; only the
//! trailing open blocks are re-parsed as new text arrives.

use std::cell::RefCell;

use pulldown_cmark::{Alignment, Options, Parser, Tag};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{StatefulWidget, Widget};

use promptui_code::SyntaxTheme;

mod render;

/// Inline formatting attributes for a run of markdown text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InlineStyle {
    pub emphasis: bool,
    pub strong: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub math: bool,
    pub link: bool,
    pub raw: bool,
}

/// A styled run of inline markdown text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub style: InlineStyle,
    /// Link or image destination, when the run is inside a link.
    pub target: Option<String>,
    pub title: Option<String>,
}

impl Inline {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: InlineStyle::default(),
            target: None,
            title: None,
        }
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }
}

/// A fenced or indented code block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// Language from the info string, or an empty string.
    pub language: String,
    pub code: String,
}

/// One item in an ordered or unordered list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// `Some(true)` for a checked task item, `Some(false)` for an unchecked
    /// task item, and `None` for an ordinary item.
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

/// An ordered or unordered list.
#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub ordered: bool,
    /// First number for ordered lists.
    pub start: u64,
    pub items: Vec<ListItem>,
}

/// A GFM table.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    /// Header cells. Empty for tables without a header.
    pub header: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
}

/// A parsed markdown block.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Code(CodeBlock),
    List(List),
    Quote(Vec<Block>),
    Rule,
    Table(Table),
    /// Raw HTML block. Hidden in conceal mode.
    Html(String),
}

/// Colours and attributes for markdown rendering.
#[derive(Debug, Clone, Copy)]
pub struct MarkdownStyle {
    pub background: Style,
    pub text: Style,
    pub muted: Style,
    pub heading: Style,
    pub emphasis: Style,
    pub strong: Style,
    pub strikethrough: Style,
    pub code: Style,
    pub link: Style,
    pub quote: Style,
    pub rule: Style,
    pub math: Style,
    pub table_border: Style,
    pub table_header: Style,
    /// Theme passed to [`promptui_code::Code`] for fenced code blocks.
    pub syntax: SyntaxTheme,
}

impl Default for MarkdownStyle {
    fn default() -> Self {
        Self {
            background: Style::default().bg(Color::Rgb(20, 20, 20)),
            text: Style::default().fg(Color::Rgb(238, 238, 238)),
            muted: Style::default().fg(Color::Rgb(128, 128, 128)),
            heading: Style::default()
                .fg(Color::Rgb(250, 178, 131))
                .add_modifier(Modifier::BOLD),
            emphasis: Style::default().add_modifier(Modifier::ITALIC),
            strong: Style::default().add_modifier(Modifier::BOLD),
            strikethrough: Style::default().add_modifier(Modifier::CROSSED_OUT),
            code: Style::default()
                .fg(Color::Rgb(127, 216, 143))
                .bg(Color::Rgb(30, 30, 30)),
            link: Style::default()
                .fg(Color::Rgb(92, 156, 245))
                .add_modifier(Modifier::UNDERLINED),
            quote: Style::default().fg(Color::Rgb(128, 128, 128)),
            rule: Style::default().fg(Color::Rgb(48, 48, 48)),
            math: Style::default()
                .fg(Color::Rgb(157, 124, 216))
                .add_modifier(Modifier::ITALIC),
            table_border: Style::default().fg(Color::Rgb(48, 48, 48)),
            table_header: Style::default().add_modifier(Modifier::BOLD),
            syntax: SyntaxTheme::default(),
        }
    }
}

/// Table border and spacing options.
#[derive(Debug, Clone, Copy)]
pub struct TableStyle {
    /// Draw outer and column borders.
    pub borders: bool,
    /// Spaces of padding on each side of a cell.
    pub padding: usize,
    pub border: Style,
    pub header: Style,
}

impl Default for TableStyle {
    fn default() -> Self {
        Self {
            borders: true,
            padding: 1,
            border: Style::default().fg(Color::Rgb(48, 48, 48)),
            header: Style::default().add_modifier(Modifier::BOLD),
        }
    }
}

/// Scroll state for rendering a [`Markdown`] as a
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MarkdownState {
    pub scroll: u16,
    pub follow_tail: bool,
}

impl MarkdownState {
    pub const fn new() -> Self {
        Self {
            scroll: 0,
            follow_tail: false,
        }
    }

    pub fn scroll_up(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_sub(rows);
        self.follow_tail = false;
    }

    pub fn scroll_down(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_add(rows);
        self.follow_tail = false;
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0;
        self.follow_tail = false;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll = u16::MAX;
        self.follow_tail = true;
    }
}

type InlineHook = Box<dyn Fn(&mut Inline)>;
type InlineFilter = Box<dyn Fn(&mut Inline) -> bool>;

#[derive(Default)]
struct Hooks {
    inline: Option<InlineHook>,
    filter: Option<InlineFilter>,
}

impl Hooks {
    fn apply(&self, inlines: &mut Vec<Inline>) {
        if self.inline.is_none() && self.filter.is_none() {
            return;
        }
        let mut kept = Vec::with_capacity(inlines.len());
        for mut inline in inlines.drain(..) {
            if let Some(filter) = &self.filter
                && !filter(&mut inline)
            {
                continue;
            }
            if let Some(hook) = &self.inline {
                hook(&mut inline);
            }
            kept.push(inline);
        }
        *inlines = kept;
    }
}

type CodeRenderer = Box<dyn Fn(&CodeBlock, Rect, &mut Buffer) -> bool>;

/// A streaming CommonMark/GFM markdown widget.
///
/// Committed blocks are immutable while streaming: once a block is followed by
/// a blank line, later calls to [`append`](Self::append) only re-parse the
/// trailing open blocks. This keeps already-rendered output stable.
///
/// ```
/// use promptui_markdown::Markdown;
///
/// let mut markdown = Markdown::new();
/// markdown.append("# Title\n\nHello");
/// assert_eq!(markdown.committed_blocks().len(), 1);
/// assert_eq!(markdown.open_blocks().len(), 1);
/// ```
pub struct Markdown {
    source: String,
    committed: Vec<Block>,
    open: Vec<Block>,
    committed_len: usize,
    streaming: bool,
    math: bool,
    conceal: bool,
    style: MarkdownStyle,
    table_style: TableStyle,
    hooks: Hooks,
    code_renderer: Option<CodeRenderer>,
    scroll: u16,
    follow_tail: bool,
    targets: RefCell<Vec<CellTarget>>,
}

impl std::fmt::Debug for Markdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Markdown")
            .field("streaming", &self.streaming)
            .field("math", &self.math)
            .field("conceal", &self.conceal)
            .field("committed", &self.committed.len())
            .field("open", &self.open.len())
            .finish_non_exhaustive()
    }
}

/// A link target recorded while rendering.
#[derive(Debug, Clone)]
struct CellTarget {
    x: u16,
    width: u16,
    y: u16,
    target: String,
}

impl Default for Markdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Markdown {
    /// Create an empty streaming markdown widget.
    pub fn new() -> Self {
        Self {
            source: String::new(),
            committed: Vec::new(),
            open: Vec::new(),
            committed_len: 0,
            streaming: true,
            math: false,
            conceal: true,
            style: MarkdownStyle::default(),
            table_style: TableStyle::default(),
            hooks: Hooks::default(),
            code_renderer: None,
            scroll: 0,
            follow_tail: false,
            targets: RefCell::new(Vec::new()),
        }
    }

    /// Create a non-streaming widget from a complete markdown document.
    pub fn from_markdown(markdown: impl Into<String>) -> Self {
        let mut widget = Self::new().with_streaming(false);
        widget.set_markdown(markdown);
        widget
    }

    /// Enable or disable streaming mode.
    pub fn with_streaming(mut self, streaming: bool) -> Self {
        self.set_streaming(streaming);
        self
    }

    /// Enable or disable the inline math extension.
    pub fn with_math(mut self, math: bool) -> Self {
        self.set_math(math);
        self
    }

    /// Conceal markdown syntax (default) or render it in source mode.
    pub fn with_conceal(mut self, conceal: bool) -> Self {
        self.conceal = conceal;
        self
    }

    pub fn with_style(mut self, style: MarkdownStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_table_style(mut self, style: TableStyle) -> Self {
        self.table_style = style;
        self
    }

    /// Install a hook that can rewrite every inline span and attach targets.
    pub fn with_inline_hook<F>(mut self, hook: F) -> Self
    where
        F: Fn(&mut Inline) + 'static,
    {
        self.hooks.inline = Some(Box::new(hook));
        self.rebuild_all();
        self
    }

    /// Install a hook that may rewrite and filter inline spans. Returning
    /// `false` drops the span.
    pub fn with_inline_hook_filter<F>(mut self, filter: F) -> Self
    where
        F: Fn(&mut Inline) -> bool + 'static,
    {
        self.hooks.filter = Some(Box::new(filter));
        self.rebuild_all();
        self
    }

    /// Install a renderer for fenced code blocks. Returning `true` means the
    /// hook handled the block and the built-in [`promptui_code::Code`] renderer
    /// is skipped.
    pub fn with_code_renderer<F>(mut self, renderer: F) -> Self
    where
        F: Fn(&CodeBlock, Rect, &mut Buffer) -> bool + 'static,
    {
        self.code_renderer = Some(Box::new(renderer));
        self
    }

    pub fn set_inline_hook<F>(&mut self, hook: F)
    where
        F: Fn(&mut Inline) + 'static,
    {
        self.hooks.inline = Some(Box::new(hook));
        self.rebuild_all();
    }

    pub fn set_inline_hook_filter<F>(&mut self, filter: F)
    where
        F: Fn(&mut Inline) -> bool + 'static,
    {
        self.hooks.filter = Some(Box::new(filter));
        self.rebuild_all();
    }

    pub fn set_code_renderer<F>(&mut self, renderer: F)
    where
        F: Fn(&CodeBlock, Rect, &mut Buffer) -> bool + 'static,
    {
        self.code_renderer = Some(Box::new(renderer));
    }

    pub fn markdown(&self) -> &str {
        &self.source
    }

    /// Replace the entire document.
    pub fn set_markdown(&mut self, markdown: impl Into<String>) {
        self.source = markdown.into();
        self.committed.clear();
        self.open.clear();
        self.committed_len = 0;
        self.rebuild();
    }

    /// Append a chunk of markdown.
    pub fn append(&mut self, chunk: &str) {
        self.source.push_str(chunk);
        self.rebuild();
    }

    pub const fn streaming(&self) -> bool {
        self.streaming
    }

    /// Toggle streaming mode. Turning streaming off commits all open blocks.
    pub fn set_streaming(&mut self, streaming: bool) {
        if self.streaming == streaming {
            return;
        }
        self.streaming = streaming;
        if streaming {
            self.rebuild_all();
        } else {
            self.rebuild();
        }
    }

    pub const fn math(&self) -> bool {
        self.math
    }

    pub fn set_math(&mut self, math: bool) {
        if self.math == math {
            return;
        }
        self.math = math;
        self.rebuild_all();
    }

    pub const fn conceal(&self) -> bool {
        self.conceal
    }

    pub fn set_conceal(&mut self, conceal: bool) {
        self.conceal = conceal;
    }

    pub fn style(&self) -> &MarkdownStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: MarkdownStyle) {
        self.style = style;
    }

    pub fn table_style(&self) -> &TableStyle {
        &self.table_style
    }

    pub fn set_table_style(&mut self, style: TableStyle) {
        self.table_style = style;
    }

    /// Blocks that will no longer change while streaming.
    pub fn committed_blocks(&self) -> &[Block] {
        &self.committed
    }

    /// Trailing blocks currently being streamed.
    pub fn open_blocks(&self) -> &[Block] {
        &self.open
    }

    /// All blocks in document order.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.committed.iter().chain(self.open.iter())
    }

    /// Full text height at `width`, including trailing spacing.
    pub fn content_height(&self, width: u16) -> u16 {
        let items = self.layout(width);
        render::items_height(&items)
    }

    /// Set the top row offset.
    pub fn set_scroll(&mut self, scroll: u16) {
        self.scroll = scroll;
        self.follow_tail = false;
    }

    pub const fn scroll(&self) -> u16 {
        self.scroll
    }

    pub fn scroll_up(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_sub(rows);
        self.follow_tail = false;
    }

    pub fn scroll_down(&mut self, rows: u16) {
        self.scroll = self.scroll.saturating_add(rows);
        self.follow_tail = false;
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0;
        self.follow_tail = false;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll = u16::MAX;
        self.follow_tail = true;
    }

    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        if follow {
            self.scroll = u16::MAX;
        }
    }

    pub const fn follow_tail(&self) -> bool {
        self.follow_tail
    }

    /// Return the link target at a rendered cell, if any.
    ///
    /// The target is recorded during rendering; call this after the widget has
    /// been drawn.
    pub fn target_at(&self, x: u16, y: u16) -> Option<String> {
        let targets = self.targets.borrow();
        targets
            .iter()
            .rev()
            .find(|target| {
                target.y == y && x >= target.x && x < target.x.saturating_add(target.width)
            })
            .map(|target| target.target.clone())
    }

    /// The parsed options including the math extension toggle.
    fn options(&self) -> Options {
        let mut options = Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_GFM;
        if self.math {
            options.insert(Options::ENABLE_MATH);
        }
        options
    }

    fn parse(&self, text: &str) -> Vec<Block> {
        parse_blocks(text, self.options(), &self.hooks)
    }

    fn rebuild(&mut self) {
        if !self.streaming {
            let blocks = self.parse(&self.source);
            self.committed = blocks;
            self.committed_len = self.source.len();
            self.open.clear();
            return;
        }

        let safe = safe_commit_len(&self.source);
        if safe > self.committed_len {
            let chunk = self.source[self.committed_len..safe].to_string();
            let blocks = self.parse(&chunk);
            self.committed.extend(blocks);
            self.committed_len = safe;
        }
        let open = self.source[self.committed_len..].to_string();
        self.open = self.parse(&open);
    }

    fn rebuild_all(&mut self) {
        self.committed.clear();
        self.open.clear();
        self.committed_len = 0;
        self.rebuild();
    }

    fn layout(&self, width: u16) -> Vec<render::RenderItem> {
        let mut items = Vec::new();
        render::layout_blocks(self, self.blocks(), width, 0, 0, &mut items);
        items
    }

    fn render_with(&self, area: Rect, buf: &mut Buffer, scroll: u16, follow_tail: bool) {
        let items = self.layout(area.width);
        render::render_items(self, area, buf, &items, scroll, follow_tail);
    }
}

impl Widget for &Markdown {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.render_with(area, buf, self.scroll, self.follow_tail);
    }
}

impl StatefulWidget for &Markdown {
    type State = MarkdownState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut MarkdownState) {
        let items = self.layout(area.width);
        let total = render::items_height(&items) as usize;
        let max_scroll = total.saturating_sub(area.height as usize);
        let effective = if state.follow_tail {
            max_scroll
        } else {
            (state.scroll as usize).min(max_scroll)
        };
        render::render_items(self, area, buf, &items, effective as u16, false);
        state.scroll = effective.min(u16::MAX as usize) as u16;
    }
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum TagKind {
    Paragraph,
    Heading(u8),
    Emphasis,
    Strong,
    Strikethrough,
    Link { target: String, title: String },
    Image { target: String, title: String },
    List { ordered: bool, start: u64 },
    Item,
    BlockQuote,
    CodeBlock { language: String },
    Table { alignments: Vec<Alignment> },
    TableHead,
    TableRow,
    TableCell,
    HtmlBlock,
    Other,
}

#[derive(Debug)]
enum Node {
    Tag { kind: TagKind, children: Vec<Node> },
    Text(String),
    Code(String),
    Math { text: String, display: bool },
    Html(String),
    Rule,
    Task(bool),
    Break { hard: bool },
}

fn node_for_tag(tag: Tag<'_>) -> TagKind {
    match tag {
        Tag::Paragraph => TagKind::Paragraph,
        Tag::Heading { level, .. } => TagKind::Heading(level as u8),
        Tag::Emphasis => TagKind::Emphasis,
        Tag::Strong => TagKind::Strong,
        Tag::Strikethrough => TagKind::Strikethrough,
        Tag::Link {
            dest_url, title, ..
        } => TagKind::Link {
            target: dest_url.into_string(),
            title: title.into_string(),
        },
        Tag::Image {
            dest_url, title, ..
        } => TagKind::Image {
            target: dest_url.into_string(),
            title: title.into_string(),
        },
        Tag::List(start) => TagKind::List {
            ordered: start.is_some(),
            start: start.unwrap_or(1),
        },
        Tag::Item => TagKind::Item,
        Tag::BlockQuote(_) => TagKind::BlockQuote,
        Tag::CodeBlock(kind) => {
            let language = match kind {
                pulldown_cmark::CodeBlockKind::Fenced(info) => {
                    info.split_whitespace().next().unwrap_or("").to_string()
                }
                pulldown_cmark::CodeBlockKind::Indented => String::new(),
            };
            TagKind::CodeBlock { language }
        }
        Tag::Table(alignments) => TagKind::Table { alignments },
        Tag::TableHead => TagKind::TableHead,
        Tag::TableRow => TagKind::TableRow,
        Tag::TableCell => TagKind::TableCell,
        Tag::HtmlBlock => TagKind::HtmlBlock,
        _ => TagKind::Other,
    }
}

fn parse_blocks(text: &str, options: Options, hooks: &Hooks) -> Vec<Block> {
    let mut root: Vec<Node> = Vec::new();
    let mut stack: Vec<(TagKind, Vec<Node>)> = Vec::new();

    for event in Parser::new_ext(text, options) {
        match event {
            pulldown_cmark::Event::Start(tag) => stack.push((node_for_tag(tag), Vec::new())),
            pulldown_cmark::Event::End(_) => {
                if let Some((kind, children)) = stack.pop() {
                    push_node(&mut root, &mut stack, Node::Tag { kind, children });
                }
            }
            pulldown_cmark::Event::Text(text) => {
                push_node(&mut root, &mut stack, Node::Text(text.into_string()));
            }
            pulldown_cmark::Event::Code(text) => {
                push_node(&mut root, &mut stack, Node::Code(text.into_string()));
            }
            pulldown_cmark::Event::InlineMath(text) => push_node(
                &mut root,
                &mut stack,
                Node::Math {
                    text: text.into_string(),
                    display: false,
                },
            ),
            pulldown_cmark::Event::DisplayMath(text) => push_node(
                &mut root,
                &mut stack,
                Node::Math {
                    text: text.into_string(),
                    display: true,
                },
            ),
            pulldown_cmark::Event::Html(text) => {
                push_node(&mut root, &mut stack, Node::Html(text.into_string()));
            }
            pulldown_cmark::Event::InlineHtml(text) => {
                push_node(&mut root, &mut stack, Node::Html(text.into_string()));
            }
            pulldown_cmark::Event::Rule => push_node(&mut root, &mut stack, Node::Rule),
            pulldown_cmark::Event::TaskListMarker(checked) => {
                push_node(&mut root, &mut stack, Node::Task(checked));
            }
            pulldown_cmark::Event::SoftBreak => {
                push_node(&mut root, &mut stack, Node::Break { hard: false })
            }
            pulldown_cmark::Event::HardBreak => {
                push_node(&mut root, &mut stack, Node::Break { hard: true })
            }
            pulldown_cmark::Event::FootnoteReference(_) => {}
        }
    }

    // Be tolerant of malformed event streams: close any unbalanced tags.
    while let Some((kind, children)) = stack.pop() {
        let node = Node::Tag { kind, children };
        if let Some((_, parent)) = stack.last_mut() {
            parent.push(node);
        } else {
            root.push(node);
        }
    }

    blocks_from_nodes(&root, hooks)
}

fn push_node(root: &mut Vec<Node>, stack: &mut [(TagKind, Vec<Node>)], node: Node) {
    if let Some((_, children)) = stack.last_mut() {
        children.push(node);
    } else {
        root.push(node);
    }
}

fn blocks_from_nodes(nodes: &[Node], hooks: &Hooks) -> Vec<Block> {
    let mut blocks = Vec::new();
    for node in nodes {
        if let Some(block) = block_from_node(node, hooks) {
            blocks.push(block);
        }
    }
    blocks
}

fn block_from_node(node: &Node, hooks: &Hooks) -> Option<Block> {
    match node {
        Node::Tag { kind, children } => match kind {
            TagKind::Paragraph => {
                let inlines = inlines_from_nodes(children, hooks);
                if inlines.is_empty() {
                    None
                } else {
                    Some(Block::Paragraph(inlines))
                }
            }
            TagKind::Heading(level) => Some(Block::Heading {
                level: *level,
                inlines: inlines_from_nodes(children, hooks),
            }),
            TagKind::CodeBlock { language } => Some(Block::Code(CodeBlock {
                language: language.clone(),
                code: text_content(children),
            })),
            TagKind::List { ordered, start } => Some(Block::List(List {
                ordered: *ordered,
                start: *start,
                items: list_items(children, hooks),
            })),
            TagKind::BlockQuote => Some(Block::Quote(blocks_from_nodes(children, hooks))),
            TagKind::Table { alignments } => {
                Some(Block::Table(table_from_nodes(children, alignments, hooks)))
            }
            TagKind::HtmlBlock => Some(Block::Html(text_content(children))),
            TagKind::Item => {
                let nested = blocks_from_nodes(children, hooks);
                if nested.is_empty() {
                    None
                } else {
                    Some(Block::Quote(nested))
                }
            }
            _ => {
                let inlines = inlines_from_nodes(children, hooks);
                if inlines.is_empty() {
                    None
                } else {
                    Some(Block::Paragraph(inlines))
                }
            }
        },
        Node::Rule => Some(Block::Rule),
        Node::Text(text) => Some(Block::Paragraph(vec![Inline::new(text.clone())])),
        _ => None,
    }
}

fn list_items(nodes: &[Node], hooks: &Hooks) -> Vec<ListItem> {
    let mut items = Vec::new();
    for node in nodes {
        let Node::Tag {
            kind: TagKind::Item,
            children,
        } = node
        else {
            continue;
        };
        let checked = children.iter().find_map(|child| match child {
            Node::Task(checked) => Some(*checked),
            Node::Tag { children, .. } => children.iter().find_map(|child| match child {
                Node::Task(checked) => Some(*checked),
                _ => None,
            }),
            _ => None,
        });
        items.push(ListItem {
            checked,
            blocks: blocks_from_nodes(children, hooks),
        });
    }
    items
}

fn table_from_nodes(nodes: &[Node], alignments: &[Alignment], hooks: &Hooks) -> Table {
    let mut header = Vec::new();
    let mut rows = Vec::new();
    for node in nodes {
        let Node::Tag { kind, children } = node else {
            continue;
        };
        match kind {
            TagKind::TableHead => header = table_cells(children, hooks),
            TagKind::TableRow => rows.push(table_cells(children, hooks)),
            _ => {}
        }
    }
    Table {
        alignments: alignments.to_vec(),
        header,
        rows,
    }
}

fn table_cells(nodes: &[Node], hooks: &Hooks) -> Vec<Vec<Inline>> {
    nodes
        .iter()
        .filter_map(|node| match node {
            Node::Tag {
                kind: TagKind::TableCell,
                children,
            } => Some(inlines_from_nodes(children, hooks)),
            _ => None,
        })
        .collect()
}

fn text_content(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(text) | Node::Code(text) => out.push_str(text),
            Node::Html(text) => out.push_str(text),
            Node::Math { text, .. } => out.push_str(text),
            Node::Break { hard } => {
                if *hard {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            Node::Tag { children, .. } => out.push_str(&text_content(children)),
            Node::Rule | Node::Task(_) => {}
        }
    }
    out
}

#[derive(Clone)]
struct InlineContext {
    style: InlineStyle,
    target: Option<String>,
    title: Option<String>,
}

fn inlines_from_nodes(nodes: &[Node], hooks: &Hooks) -> Vec<Inline> {
    let mut inlines = Vec::new();
    collect_inlines(
        nodes,
        &InlineContext {
            style: InlineStyle::default(),
            target: None,
            title: None,
        },
        &mut inlines,
    );
    hooks.apply(&mut inlines);
    inlines
}

fn collect_inlines(nodes: &[Node], context: &InlineContext, out: &mut Vec<Inline>) {
    for node in nodes {
        match node {
            Node::Text(text) => push_inline(out, text.clone(), context),
            Node::Code(text) => {
                let mut style = context.style;
                style.code = true;
                push_inline_with_style(out, text.clone(), style, context);
            }
            Node::Math { text, display } => {
                let mut style = context.style;
                style.math = true;
                let text = if *display {
                    format!("{text} ")
                } else {
                    text.clone()
                };
                push_inline_with_style(out, text, style, context);
            }
            Node::Html(text) => {
                let mut style = context.style;
                style.raw = true;
                push_inline_with_style(out, text.clone(), style, context);
            }
            Node::Break { hard } => {
                push_inline(out, if *hard { "\n" } else { " " }.to_string(), context);
            }
            Node::Rule | Node::Task(_) => {}
            Node::Tag { kind, children } => {
                let mut context = context.clone();
                match kind {
                    TagKind::Emphasis => context.style.emphasis = true,
                    TagKind::Strong => context.style.strong = true,
                    TagKind::Strikethrough => context.style.strikethrough = true,
                    TagKind::Link { target, title } => {
                        context.style.link = true;
                        context.target = Some(target.clone());
                        context.title = Some(title.clone());
                    }
                    TagKind::Image { target, title } => {
                        context.style.link = true;
                        context.target = Some(target.clone());
                        context.title = Some(title.clone());
                    }
                    _ => {}
                }
                collect_inlines(children, &context, out);
            }
        }
    }
}

fn push_inline(out: &mut Vec<Inline>, text: String, context: &InlineContext) {
    push_inline_with_style(out, text, context.style, context);
}

fn push_inline_with_style(
    out: &mut Vec<Inline>,
    text: String,
    style: InlineStyle,
    context: &InlineContext,
) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.style == style
        && last.target == context.target
        && last.title == context.title
    {
        last.text.push_str(&text);
        return;
    }
    out.push(Inline {
        text,
        style,
        target: context.target.clone(),
        title: context.title.clone(),
    });
}

/// Find the byte offset up to which the source can be committed without
/// splitting a fenced code block, list or indented block.
fn safe_commit_len(source: &str) -> usize {
    let mut best: Option<usize> = None;
    let mut fence: Option<(char, usize)> = None;
    let mut offset = 0usize;

    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        let leading = trimmed.trim_start();
        if let Some((marker, length)) = fence {
            if leading.starts_with(&marker.to_string().repeat(length)) {
                fence = None;
            }
            offset += line.len();
            continue;
        }
        if leading.starts_with("```") {
            fence = Some(('`', consecutive(leading, '`')));
        } else if leading.starts_with("~~~") {
            fence = Some(('~', consecutive(leading, '~')));
        } else if trimmed.trim().is_empty() {
            best = Some(offset + line.len());
        }
        offset += line.len();
    }

    // Do not commit a blank line that is followed by a list continuation or an
    // indented block; that would split a single list across the boundary.
    let mut candidate = best.unwrap_or(0);
    while candidate > 0 {
        let rest = source.get(candidate..).unwrap_or("");
        let next = rest.trim_start_matches(['\r', '\n']);
        let next_line = next.lines().next().unwrap_or("");
        if next.is_empty() || !continues_block(next_line) {
            return candidate;
        }
        // Search for an earlier blank line.
        let before = source.get(..candidate).unwrap_or("");
        let mut previous = None;
        let mut position = 0usize;
        for line in before.split_inclusive('\n') {
            let text = line.trim_end_matches(['\n', '\r']);
            if text.trim().is_empty() {
                previous = Some(position + line.len());
            }
            position += line.len();
        }
        match previous {
            Some(previous) if previous < candidate => candidate = previous,
            _ => return 0,
        }
    }
    0
}

fn consecutive(text: &str, marker: char) -> usize {
    text.chars().take_while(|ch| *ch == marker).count()
}

fn continues_block(line: &str) -> bool {
    if line.starts_with('\t') {
        return true;
    }
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent >= 2 {
        return true;
    }
    let trimmed = line.trim_start();
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && {
        let rest = &trimmed[digits..];
        rest.starts_with(". ") || rest.starts_with(") ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_and_paragraphs() {
        let markdown = Markdown::from_markdown("# Title\n\nHello, **world**.\n");
        let blocks: Vec<_> = markdown.blocks().collect();
        assert_eq!(blocks.len(), 2);
        assert!(matches!(
            blocks.first(),
            Some(Block::Heading { level: 1, .. })
        ));
        assert!(matches!(blocks.get(1), Some(Block::Paragraph(_))));
    }

    #[test]
    fn streaming_commits_blocks_and_keeps_them_stable() {
        let mut markdown = Markdown::new();
        markdown.append("# Title\n\n");
        assert_eq!(markdown.committed_blocks().len(), 1);
        assert!(markdown.open_blocks().is_empty());
        let committed_before = markdown.committed_blocks().to_vec();

        markdown.append("Hello");
        assert_eq!(markdown.committed_blocks(), committed_before.as_slice());
        assert_eq!(markdown.open_blocks().len(), 1);

        markdown.append(" world\n\n");
        assert_eq!(markdown.committed_blocks().len(), 2);
        let committed_after = markdown.committed_blocks().to_vec();
        markdown.append("More text");
        assert_eq!(markdown.committed_blocks(), committed_after.as_slice());
    }

    #[test]
    fn streaming_does_not_commit_inside_a_code_fence() {
        let mut markdown = Markdown::new();
        markdown.append("```rust\nfn main() {\n\n");
        assert!(markdown.committed_blocks().is_empty());
        assert!(matches!(
            markdown.open_blocks().first(),
            Some(Block::Code(_))
        ));

        markdown.append("}\n```\n\n");
        assert_eq!(markdown.committed_blocks().len(), 1);
        assert!(matches!(
            markdown.committed_blocks().first(),
            Some(Block::Code(_))
        ));
    }

    #[test]
    fn streaming_does_not_split_a_list_on_blank_lines() {
        let mut markdown = Markdown::new();
        markdown.append("- one\n\n- two\n");
        assert!(markdown.committed_blocks().is_empty());
        assert!(matches!(
            markdown.open_blocks().first(),
            Some(Block::List(_))
        ));
    }

    #[test]
    fn incomplete_markdown_is_tolerated() {
        let markdown = Markdown::from_markdown("**unclosed and `code\n\n```\nunclosed fence");
        let blocks: Vec<_> = markdown.blocks().collect();
        assert!(!blocks.is_empty());
    }

    #[test]
    fn math_is_enabled_by_toggle() {
        let without = Markdown::from_markdown("equation $x + y$");
        let Some(Block::Paragraph(plain)) = without.committed_blocks().first() else {
            panic!("expected paragraph");
        };
        assert!(plain.iter().any(|inline| inline.text.contains("$x + y$")));

        let with = Markdown::from_markdown("equation $x + y$").with_math(true);
        let Some(Block::Paragraph(inlines)) = with.committed_blocks().first() else {
            panic!("expected paragraph");
        };
        assert!(inlines.iter().any(|inline| inline.style.math));
        assert!(inlines.iter().any(|inline| inline.text.contains("x + y")));
    }

    #[test]
    fn inline_hook_can_attach_targets() {
        let markdown = Markdown::from_markdown("hello world").with_inline_hook(|inline| {
            if inline.text.contains("hello") {
                inline.target = Some("https://example.com".to_string());
            }
        });
        let Some(Block::Paragraph(inlines)) = markdown.committed_blocks().first() else {
            panic!("expected paragraph");
        };
        assert_eq!(
            inlines.first().and_then(|inline| inline.target.as_deref()),
            Some("https://example.com")
        );
    }

    #[test]
    fn inline_hook_filter_can_drop_spans() {
        let markdown =
            Markdown::from_markdown("keep *drop* keep").with_inline_hook_filter(|inline| {
                if inline.text == "drop" {
                    inline.style.strong = true;
                    return false;
                }
                true
            });
        let Some(Block::Paragraph(inlines)) = markdown.committed_blocks().first() else {
            panic!("expected paragraph");
        };
        let text: String = inlines.iter().map(|inline| inline.text.as_str()).collect();
        assert!(!text.contains("drop"));
    }

    #[test]
    fn task_items_are_tracked() {
        let markdown = Markdown::from_markdown("- [ ] todo\n- [x] done\n");
        let Some(Block::List(list)) = markdown.committed_blocks().first() else {
            panic!("expected list");
        };
        assert_eq!(
            list.items.first().and_then(|item| item.checked),
            Some(false)
        );
        assert_eq!(list.items.get(1).and_then(|item| item.checked), Some(true));
    }

    #[test]
    fn table_alignment_is_parsed() {
        let markdown = Markdown::from_markdown(
            "| Left | Center | Right |\n|:-----|:------:|------:|\n| a | b | c |\n",
        );
        let Some(Block::Table(table)) = markdown.committed_blocks().first() else {
            panic!("expected table");
        };
        assert_eq!(
            table.alignments,
            vec![Alignment::Left, Alignment::Center, Alignment::Right]
        );
        assert_eq!(table.header.len(), 3);
        assert_eq!(table.rows.len(), 1);
    }

    #[test]
    fn ordered_lists_keep_their_start() {
        let markdown = Markdown::from_markdown("3. three\n4. four\n");
        let Some(Block::List(list)) = markdown.committed_blocks().first() else {
            panic!("expected list");
        };
        assert!(list.ordered);
        assert_eq!(list.start, 3);
    }

    // -----------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------

    fn buffer_text(buffer: &Buffer) -> String {
        let area = buffer.area;
        let mut out = String::new();
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = buffer.cell((x, y)) {
                    out.push_str(cell.symbol());
                }
            }
            out.push('\n');
        }
        out
    }

    fn render(markdown: &Markdown, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        Widget::render(markdown, area, &mut buffer);
        buffer_text(&buffer)
    }

    #[test]
    fn renders_commonmark_fixture() {
        let source = "# Heading\n\nA **strong** and *emphasised* `code` paragraph.\n\n- one\n- two\n\n> quoted\n\n---\n";
        let markdown = Markdown::from_markdown(source);
        let text = render(&markdown, 60, 20);
        assert!(text.contains("Heading"));
        assert!(text.contains("strong"));
        assert!(text.contains("emphasised"));
        assert!(text.contains("code"));
        assert!(text.contains("- one"));
        assert!(text.contains("quoted"));
        assert!(text.contains('─'));
        assert!(!text.contains('#'), "syntax should be concealed by default");
    }

    #[test]
    fn renders_gfm_fixture() {
        let source = "~~gone~~\n\n- [ ] todo\n- [x] done\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let markdown = Markdown::from_markdown(source);
        let text = render(&markdown, 50, 20);
        assert!(text.contains("gone"));
        assert!(text.contains("[ ]"));
        assert!(text.contains("[x]"));
        assert!(text.contains("│"));
    }

    #[test]
    fn conceal_toggles_source_markers() {
        let concealed = Markdown::from_markdown("**bold** and *em*");
        let text = render(&concealed, 40, 2);
        assert!(text.contains("bold"));
        assert!(!text.contains("**"));

        let source_mode = Markdown::from_markdown("**bold** and *em*").with_conceal(false);
        let text = render(&source_mode, 40, 2);
        assert!(text.contains("**bold**"), "got {text:?}");
        assert!(text.contains("*em*"), "got {text:?}");
    }

    #[test]
    fn renders_code_fences_through_promptui_code() {
        let markdown = Markdown::from_markdown("```rust\nfn main() {\n    let x = 1;\n}\n```\n");
        let text = render(&markdown, 40, 6);
        assert!(text.contains("fn main()"), "got {text:?}");
        assert!(text.contains("let x = 1;"), "got {text:?}");
        assert!(!text.contains("```"));
        assert!(
            !text.contains('│'),
            "code blocks should not show line numbers"
        );
    }

    #[test]
    fn code_renderer_hook_can_override_rendering() {
        use std::cell::Cell;
        use std::rc::Rc;

        let called = Rc::new(Cell::new(false));
        let flag = Rc::clone(&called);
        let markdown = Markdown::from_markdown("```rust\nfn main() {}\n```\n").with_code_renderer(
            move |block, area, buffer| {
                flag.set(true);
                assert_eq!(block.language, "rust");
                buffer.set_string(area.x, area.y, "CUSTOM CODE", Style::default());
                true
            },
        );
        let text = render(&markdown, 40, 3);
        assert!(called.get());
        assert!(text.contains("CUSTOM CODE"), "got {text:?}");
    }

    #[test]
    fn target_at_finds_link_targets() {
        let markdown = Markdown::from_markdown("see [docs](https://example.com) now");
        let area = Rect::new(0, 0, 50, 2);
        let mut buffer = Buffer::empty(area);
        Widget::render(&markdown, area, &mut buffer);
        let mut found = None;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(target) = markdown.target_at(x, y) {
                    found = Some((x, y, target));
                    break;
                }
            }
        }
        let Some((_, _, target)) = found else {
            panic!("expected a link target");
        };
        assert_eq!(target, "https://example.com");
    }

    #[test]
    fn table_alignment_and_style() {
        let markdown = Markdown::from_markdown(
            "| Left | Center | Right |\n|:-----|:------:|------:|\n| a | b | c |\n",
        );
        let text = render(&markdown, 60, 8);
        assert!(text.contains("│ a    │   b    │     c │"), "got {text:?}");

        let borderless = Markdown::from_markdown(
            "| Left | Center | Right |\n|:-----|:------:|------:|\n| a | b | c |\n",
        )
        .with_table_style(TableStyle {
            borders: false,
            padding: 0,
            ..TableStyle::default()
        });
        let text = render(&borderless, 60, 8);
        assert!(!text.contains('│'));
        assert!(!text.contains('┌'));
        assert!(text.contains("Left  Center  Right"), "got {text:?}");
    }

    #[test]
    fn math_rendering_respects_toggle_and_conceal() {
        let math = Markdown::from_markdown("energy $E = mc^2$").with_math(true);
        let text = render(&math, 40, 2);
        assert!(text.contains("E = mc^2"));
        assert!(!text.contains('$'));

        let source = Markdown::from_markdown("energy $E = mc^2$")
            .with_math(true)
            .with_conceal(false);
        let text = render(&source, 40, 2);
        assert!(text.contains("$E = mc^2$"), "got {text:?}");
    }

    #[test]
    fn streaming_render_keeps_committed_rows_stable() {
        let mut markdown = Markdown::new();
        markdown.append("# Title\n\nHello");
        let before = render(&markdown, 40, 10);
        let first_before = before.lines().next().unwrap_or("");

        markdown.append(" world");
        let after = render(&markdown, 40, 10);
        assert_eq!(after.lines().next().unwrap_or(""), first_before);

        markdown.append("\n\nSecond paragraph");
        let after = render(&markdown, 40, 10);
        assert_eq!(after.lines().next().unwrap_or(""), first_before);
        assert!(after.contains("Second paragraph"));
    }

    #[test]
    fn scrolling_reveals_later_blocks() {
        let mut markdown = Markdown::from_markdown("first\n\nsecond\n\nthird\n\nfourth\n\nfifth\n");
        markdown.scroll_down(4);
        let text = render(&markdown, 20, 2);
        assert!(!text.contains("first"), "got {text:?}");
        assert!(
            text.contains("second") || text.contains("third"),
            "got {text:?}"
        );
    }

    #[test]
    fn malformed_markdown_renders_without_panicking() {
        let markdown = Markdown::from_markdown(
            "**unclosed emphasis\n\n```rust\nfn incomplete(\n\n| broken |\n|---\n",
        );
        let text = render(&markdown, 30, 10);
        assert!(!text.is_empty());
    }

    #[test]
    fn empty_markdown_renders_blank() {
        let markdown = Markdown::from_markdown("");
        let text = render(&markdown, 10, 2);
        assert_eq!(text, "          \n          \n");
    }
}
