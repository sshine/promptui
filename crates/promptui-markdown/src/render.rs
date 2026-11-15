//! Layout and rendering for [`Markdown`].
//!
//! Markdown is first laid out into lines and code blocks, then drawn with
//! clipping and scrolling. Layout is recomputed from the block model on every
//! render, which keeps streaming updates simple and predictable.

use pulldown_cmark::Alignment;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::StatefulWidget;
use unicode_width::UnicodeWidthChar;

use promptui_code::{Code, CodeState};

use crate::{Block, CellTarget, CodeBlock, Inline, List, Markdown, Table};

#[derive(Debug, Clone)]
pub(crate) struct RenderSpan {
    pub text: String,
    pub style: Style,
    pub target: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RenderLine {
    pub x: u16,
    pub spans: Vec<RenderSpan>,
}

#[derive(Debug, Clone)]
pub(crate) enum RenderItem {
    Line(RenderLine),
    Code {
        block: CodeBlock,
        x: u16,
        height: u16,
    },
}

pub(crate) fn items_height(items: &[RenderItem]) -> u16 {
    items.iter().fold(0u16, |total, item| match item {
        RenderItem::Line(_) => total.saturating_add(1),
        RenderItem::Code { height, .. } => total.saturating_add(*height),
    })
}

pub(crate) fn layout_blocks<'a>(
    markdown: &Markdown,
    blocks: impl Iterator<Item = &'a Block>,
    width: u16,
    x_offset: u16,
    depth: usize,
    out: &mut Vec<RenderItem>,
) {
    let blocks: Vec<&Block> = blocks.collect();
    for (index, block) in blocks.iter().enumerate() {
        layout_block(markdown, block, width, x_offset, depth, out);
        if index + 1 < blocks.len() {
            out.push(RenderItem::Line(RenderLine {
                x: x_offset,
                spans: Vec::new(),
            }));
        }
    }
}

fn layout_block(
    markdown: &Markdown,
    block: &Block,
    width: u16,
    x_offset: u16,
    depth: usize,
    out: &mut Vec<RenderItem>,
) {
    let available = width.saturating_sub(x_offset);
    match block {
        Block::Heading { level, inlines } => {
            let mut spans = Vec::new();
            if !markdown.conceal() {
                spans.push(RenderSpan {
                    text: format!("{} ", "#".repeat((*level).clamp(1, 6) as usize)),
                    style: markdown.style.muted,
                    target: None,
                });
            }
            spans.extend(inline_spans(markdown, inlines, markdown.style.heading));
            push_wrapped(out, spans, x_offset, available);
        }
        Block::Paragraph(inlines) => {
            let spans = inline_spans(markdown, inlines, markdown.style.text);
            push_wrapped(out, spans, x_offset, available);
        }
        Block::Code(code) => {
            let code_width = available.max(1);
            let height = code_widget(markdown, code).content_height(code_width);
            out.push(RenderItem::Code {
                block: code.clone(),
                x: x_offset,
                height,
            });
        }
        Block::List(list) => layout_list(markdown, list, width, x_offset, depth, out),
        Block::Quote(blocks) => layout_quote(markdown, blocks, width, x_offset, depth, out),
        Block::Rule => {
            let text = if markdown.conceal() {
                "─".repeat(available as usize)
            } else {
                "---".to_string()
            };
            out.push(RenderItem::Line(RenderLine {
                x: x_offset,
                spans: vec![RenderSpan {
                    text,
                    style: markdown.style.rule,
                    target: None,
                }],
            }));
        }
        Block::Table(table) => layout_table(markdown, table, width, x_offset, out),
        Block::Html(html) => {
            if !markdown.conceal() {
                let spans = vec![RenderSpan {
                    text: html.clone(),
                    style: markdown.style.muted,
                    target: None,
                }];
                push_wrapped(out, spans, x_offset, available);
            }
        }
    }
}

fn layout_list(
    markdown: &Markdown,
    list: &List,
    width: u16,
    x_offset: u16,
    depth: usize,
    out: &mut Vec<RenderItem>,
) {
    let indent = x_offset.saturating_add((depth as u16).saturating_mul(2));
    for (index, item) in list.items.iter().enumerate() {
        let marker = if let Some(checked) = item.checked {
            format!("[{}] ", if checked { 'x' } else { ' ' })
        } else if list.ordered {
            format!("{}. ", list.start.saturating_add(index as u64))
        } else {
            "- ".to_string()
        };
        let marker_width = text_width(&marker);
        let content_x = indent.saturating_add(marker_width);
        let mut item_items = Vec::new();
        layout_blocks(
            markdown,
            item.blocks.iter(),
            width,
            content_x,
            depth + 1,
            &mut item_items,
        );

        let marker_span = RenderSpan {
            text: marker,
            style: markdown.style.muted,
            target: None,
        };
        if let Some(RenderItem::Line(line)) = item_items.first_mut() {
            line.x = indent;
            line.spans.insert(0, marker_span);
        } else {
            out.push(RenderItem::Line(RenderLine {
                x: indent,
                spans: vec![marker_span],
            }));
        }
        out.extend(item_items);
    }
}

fn layout_quote(
    markdown: &Markdown,
    blocks: &[Block],
    width: u16,
    x_offset: u16,
    depth: usize,
    out: &mut Vec<RenderItem>,
) {
    let inner_x = x_offset.saturating_add(2);
    let mut inner = Vec::new();
    layout_blocks(markdown, blocks.iter(), width, inner_x, depth, &mut inner);
    for item in inner {
        match item {
            RenderItem::Line(mut line) => {
                let extra = line.x.saturating_sub(inner_x);
                let mut spans = vec![RenderSpan {
                    text: format!("│{}", " ".repeat(extra as usize)),
                    style: markdown.style.quote,
                    target: None,
                }];
                spans.append(&mut line.spans);
                line.x = x_offset;
                line.spans = spans;
                out.push(RenderItem::Line(line));
            }
            RenderItem::Code { block, x, height } => {
                out.push(RenderItem::Code {
                    block,
                    x: x.max(inner_x),
                    height,
                });
            }
        }
    }
}

fn layout_table(
    markdown: &Markdown,
    table: &Table,
    width: u16,
    x_offset: u16,
    out: &mut Vec<RenderItem>,
) {
    let style = markdown.table_style;
    let borders = style.borders;
    let padding = style.padding;
    let columns = table
        .alignments
        .len()
        .max(table.header.len())
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return;
    }

    let mut widths = vec![1usize; columns];
    for (index, cell) in table.header.iter().enumerate() {
        if let Some(slot) = widths.get_mut(index) {
            *slot = (*slot).max(text_width(&cell_text(cell)) as usize);
        }
    }
    for row in &table.rows {
        for (index, cell) in row.iter().enumerate() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = (*slot).max(text_width(&cell_text(cell)) as usize);
            }
        }
    }

    let separator_width = if borders {
        columns + 1
    } else {
        columns.saturating_sub(1) * 2
    };
    let available = (width as usize)
        .saturating_sub(x_offset as usize)
        .saturating_sub(separator_width)
        .saturating_sub(columns * padding * 2);
    while widths.iter().sum::<usize>() > available.max(columns) {
        let Some((widest, _)) = widths.iter().enumerate().max_by_key(|(_, value)| **value) else {
            break;
        };
        if let Some(value) = widths.get_mut(widest)
            && *value > 1
        {
            *value -= 1;
        } else {
            break;
        }
    }

    let segment_width = |index: usize| {
        widths
            .get(index)
            .copied()
            .unwrap_or(1)
            .saturating_add(padding * 2)
    };

    if borders {
        let mut spans = vec![border_span(markdown, "┌")];
        for index in 0..columns {
            spans.push(border_span(markdown, &"─".repeat(segment_width(index))));
            spans.push(border_span(
                markdown,
                if index + 1 == columns { "┐" } else { "┬" },
            ));
        }
        out.push(RenderItem::Line(RenderLine { x: x_offset, spans }));
    }

    if !table.header.is_empty() {
        let spans = table_row_spans(
            markdown,
            &table.header,
            &widths,
            &table.alignments,
            padding,
            style.header.patch(markdown.style.table_header),
            borders,
        );
        out.push(RenderItem::Line(RenderLine { x: x_offset, spans }));
        if borders {
            let mut spans = vec![border_span(markdown, "├")];
            for index in 0..columns {
                spans.push(border_span(markdown, &"─".repeat(segment_width(index))));
                spans.push(border_span(
                    markdown,
                    if index + 1 == columns { "┤" } else { "┼" },
                ));
            }
            out.push(RenderItem::Line(RenderLine { x: x_offset, spans }));
        }
    }

    for row in &table.rows {
        let spans = table_row_spans(
            markdown,
            row,
            &widths,
            &table.alignments,
            padding,
            markdown.style.text,
            borders,
        );
        out.push(RenderItem::Line(RenderLine { x: x_offset, spans }));
    }

    if borders {
        let mut spans = vec![border_span(markdown, "└")];
        for index in 0..columns {
            spans.push(border_span(markdown, &"─".repeat(segment_width(index))));
            spans.push(border_span(
                markdown,
                if index + 1 == columns { "┘" } else { "┴" },
            ));
        }
        out.push(RenderItem::Line(RenderLine { x: x_offset, spans }));
    }
}

fn table_row_spans(
    markdown: &Markdown,
    row: &[Vec<Inline>],
    widths: &[usize],
    alignments: &[Alignment],
    padding: usize,
    base: Style,
    borders: bool,
) -> Vec<RenderSpan> {
    let mut spans = Vec::new();
    if borders {
        spans.push(border_span(markdown, "│"));
    }
    let columns = widths.len();
    for index in 0..columns {
        let cell = row.get(index);
        let content_width = widths.get(index).copied().unwrap_or(1);
        let alignment = alignments.get(index).copied().unwrap_or(Alignment::None);
        let mut cell_spans = cell
            .map(|cell| inline_spans(markdown, cell, base))
            .unwrap_or_default();
        truncate_spans(&mut cell_spans, content_width);
        let text_width = spans_width(&cell_spans);
        let remaining = content_width.saturating_sub(text_width);
        let (left, right) = alignment_padding(remaining, alignment);

        if padding > 0 {
            spans.push(RenderSpan {
                text: " ".repeat(padding),
                style: markdown.style.text,
                target: None,
            });
        }
        if left > 0 {
            spans.push(RenderSpan {
                text: " ".repeat(left),
                style: base,
                target: None,
            });
        }
        spans.append(&mut cell_spans);
        if right > 0 {
            spans.push(RenderSpan {
                text: " ".repeat(right),
                style: base,
                target: None,
            });
        }
        if padding > 0 {
            spans.push(RenderSpan {
                text: " ".repeat(padding),
                style: markdown.style.text,
                target: None,
            });
        }

        if index + 1 < columns {
            if borders {
                spans.push(border_span(markdown, "│"));
            } else {
                spans.push(RenderSpan {
                    text: "  ".to_string(),
                    style: base,
                    target: None,
                });
            }
        }
    }
    if borders {
        spans.push(border_span(markdown, "│"));
    }
    spans
}

fn alignment_padding(remaining: usize, alignment: Alignment) -> (usize, usize) {
    match alignment {
        Alignment::Right => (remaining, 0),
        Alignment::Center => (remaining / 2, remaining - remaining / 2),
        Alignment::Left | Alignment::None => (0, remaining),
    }
}

fn border_span(markdown: &Markdown, text: &str) -> RenderSpan {
    RenderSpan {
        text: text.to_string(),
        style: markdown
            .table_style
            .border
            .patch(markdown.style.table_border),
        target: None,
    }
}

fn inline_spans(markdown: &Markdown, inlines: &[Inline], base: Style) -> Vec<RenderSpan> {
    let mut spans = Vec::new();
    for inline in inlines {
        if markdown.conceal() && inline.style.raw {
            continue;
        }
        let mut style = base;
        if inline.style.code {
            style = style.patch(markdown.style.code);
        }
        if inline.style.math {
            style = style.patch(markdown.style.math);
        }
        if inline.style.link {
            style = style.patch(markdown.style.link);
        }
        if inline.style.emphasis {
            style = style.patch(markdown.style.emphasis);
        }
        if inline.style.strong {
            style = style.patch(markdown.style.strong);
        }
        if inline.style.strikethrough {
            style = style.patch(markdown.style.strikethrough);
        }

        let text = if markdown.conceal() {
            inline.text.clone()
        } else {
            source_text(inline)
        };
        if text.is_empty() {
            continue;
        }
        push_span(
            &mut spans,
            RenderSpan {
                text,
                style,
                target: inline.target.clone(),
            },
        );
    }
    spans
}

fn source_text(inline: &Inline) -> String {
    let mut text = inline.text.clone();
    if inline.style.math {
        text = format!("${text}$");
    }
    if inline.style.code {
        text = format!("`{text}`");
    }
    if inline.style.strikethrough {
        text = format!("~~{text}~~");
    }
    if inline.style.emphasis {
        text = format!("*{text}*");
    }
    if inline.style.strong {
        text = format!("**{text}**");
    }
    if inline.style.link
        && let Some(target) = &inline.target
    {
        text = format!("[{text}]({target})");
    }
    text
}

fn cell_text(cell: &[Inline]) -> String {
    cell.iter().map(|inline| inline.text.as_str()).collect()
}

fn push_wrapped(out: &mut Vec<RenderItem>, spans: Vec<RenderSpan>, x: u16, width: u16) {
    if spans.is_empty() {
        return;
    }
    for line in wrap_spans(spans, width) {
        if line.is_empty() {
            continue;
        }
        out.push(RenderItem::Line(RenderLine { x, spans: line }));
    }
}

fn wrap_spans(spans: Vec<RenderSpan>, width: u16) -> Vec<Vec<RenderSpan>> {
    let width = width.max(1) as usize;
    let mut lines = Vec::new();
    let mut line: Vec<RenderSpan> = Vec::new();
    let mut column = 0usize;
    let mut saw_content = false;

    for span in spans {
        for ch in span.text.chars() {
            if ch == '\n' {
                lines.push(std::mem::take(&mut line));
                column = 0;
                saw_content = false;
                continue;
            }
            let cell_width = char_width(ch);
            if cell_width == 0 {
                continue;
            }
            if column > 0 && column + cell_width > width {
                if let Some((prefix, suffix)) = split_at_last_space(&line) {
                    line.clear();
                    if !prefix.is_empty() {
                        lines.push(prefix);
                    }
                    line = suffix;
                    column = spans_width(&line);
                } else {
                    lines.push(std::mem::take(&mut line));
                    column = 0;
                }
                saw_content = !line.is_empty();
            }
            if column == 0 && ch == ' ' {
                continue;
            }
            push_span(
                &mut line,
                RenderSpan {
                    text: ch.to_string(),
                    style: span.style,
                    target: span.target.clone(),
                },
            );
            column += cell_width;
            saw_content = true;
        }
    }
    if saw_content || !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

fn split_at_last_space(spans: &[RenderSpan]) -> Option<(Vec<RenderSpan>, Vec<RenderSpan>)> {
    let mut flat: Vec<(char, Style, Option<String>)> = Vec::new();
    for span in spans {
        for ch in span.text.chars() {
            flat.push((ch, span.style, span.target.clone()));
        }
    }
    let position = flat.iter().rposition(|(ch, _, _)| *ch == ' ')?;
    let prefix = chars_to_spans(flat.get(..position).unwrap_or(&[]));
    let suffix = chars_to_spans(flat.get(position + 1..).unwrap_or(&[]));
    Some((prefix, suffix))
}

fn chars_to_spans(chars: &[(char, Style, Option<String>)]) -> Vec<RenderSpan> {
    let mut spans = Vec::new();
    for (ch, style, target) in chars {
        push_span(
            &mut spans,
            RenderSpan {
                text: ch.to_string(),
                style: *style,
                target: target.clone(),
            },
        );
    }
    spans
}

fn push_span(spans: &mut Vec<RenderSpan>, span: RenderSpan) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == span.style
        && last.target == span.target
    {
        last.text.push_str(&span.text);
        return;
    }
    spans.push(span);
}

fn truncate_spans(spans: &mut Vec<RenderSpan>, width: usize) {
    let mut remaining = width;
    let mut keep = Vec::new();
    for span in spans.drain(..) {
        if remaining == 0 {
            break;
        }
        let mut text = String::new();
        for ch in span.text.chars() {
            let cell_width = char_width(ch);
            if cell_width > remaining {
                break;
            }
            text.push(ch);
            remaining = remaining.saturating_sub(cell_width);
        }
        if !text.is_empty() {
            keep.push(RenderSpan {
                text,
                style: span.style,
                target: span.target,
            });
        }
    }
    *spans = keep;
}

fn spans_width(spans: &[RenderSpan]) -> usize {
    spans
        .iter()
        .flat_map(|span| span.text.chars())
        .map(char_width)
        .sum()
}

fn text_width(text: &str) -> u16 {
    text.chars()
        .map(char_width)
        .sum::<usize>()
        .min(u16::MAX as usize) as u16
}

fn char_width(ch: char) -> usize {
    UnicodeWidthChar::width(ch).unwrap_or(0)
}

fn code_widget(markdown: &Markdown, block: &CodeBlock) -> Code {
    Code::new(block.code.clone())
        .with_filetype(block.language.clone())
        .with_line_numbers(false)
        .with_theme(markdown.style.syntax)
}

pub(crate) fn render_items(
    markdown: &Markdown,
    area: Rect,
    buf: &mut Buffer,
    items: &[RenderItem],
    scroll: u16,
    follow_tail: bool,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(" ");
                cell.set_style(markdown.style.background.patch(markdown.style.text));
            }
        }
    }
    markdown.targets.borrow_mut().clear();

    let total = items_height(items) as usize;
    let max_scroll = total.saturating_sub(area.height as usize);
    let offset = if follow_tail {
        max_scroll
    } else {
        (scroll as usize).min(max_scroll)
    };

    let mut cursor = 0usize;
    let mut y = area.y;
    for item in items {
        let height = match item {
            RenderItem::Line(_) => 1,
            RenderItem::Code { height, .. } => *height as usize,
        };
        let end = cursor.saturating_add(height);
        if end <= offset {
            cursor = end;
            continue;
        }
        if y >= area.bottom() {
            break;
        }
        let local = offset.saturating_sub(cursor);
        match item {
            RenderItem::Line(line) => {
                if local == 0 {
                    render_line(markdown, area, buf, y, line);
                    y = y.saturating_add(1);
                }
            }
            RenderItem::Code { block, x, .. } => {
                let visible = height.saturating_sub(local);
                if visible == 0 {
                    cursor = end;
                    continue;
                }
                let rect = Rect::new(
                    area.x.saturating_add(*x),
                    y,
                    area.width.saturating_sub(*x),
                    (visible as u16).min(area.bottom().saturating_sub(y)),
                );
                let code = code_widget(markdown, block);
                let mut state = CodeState {
                    scroll: local.min(u16::MAX as usize) as u16,
                    follow_tail: false,
                };
                if let Some(renderer) = &markdown.code_renderer {
                    if !renderer(block, rect, buf) {
                        StatefulWidget::render(&code, rect, buf, &mut state);
                    }
                } else {
                    StatefulWidget::render(&code, rect, buf, &mut state);
                }
                y = y.saturating_add(rect.height);
            }
        }
        cursor = end;
    }
}

fn render_line(markdown: &Markdown, area: Rect, buf: &mut Buffer, y: u16, line: &RenderLine) {
    let mut x = area.x.saturating_add(line.x);
    if x >= area.right() {
        return;
    }
    for span in &line.spans {
        let start = x;
        for ch in span.text.chars() {
            let cell_width = char_width(ch);
            if cell_width == 0 {
                continue;
            }
            if x.saturating_add(cell_width as u16) > area.right() {
                break;
            }
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(&ch.to_string());
                cell.set_style(span.style);
            }
            x = x.saturating_add(cell_width as u16);
        }
        if let Some(target) = &span.target
            && x > start
        {
            markdown.targets.borrow_mut().push(CellTarget {
                x: start,
                width: x.saturating_sub(start),
                y,
                target: target.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_at_width() {
        let spans = vec![RenderSpan {
            text: "abcdef".to_string(),
            style: Style::default(),
            target: None,
        }];
        let lines = wrap_spans(spans, 3);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.first().map(|line| spans_width(line)), Some(3));
    }

    #[test]
    fn wraps_at_word_boundaries() {
        let spans = vec![RenderSpan {
            text: "hello world".to_string(),
            style: Style::default(),
            target: None,
        }];
        let lines = wrap_spans(spans, 7);
        assert_eq!(lines.len(), 2);
        let first: String = lines
            .first()
            .map(|line| line.iter().map(|span| span.text.as_str()).collect())
            .unwrap_or_default();
        let second: String = lines
            .get(1)
            .map(|line| line.iter().map(|span| span.text.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(first, "hello");
        assert_eq!(second, "world");
    }

    #[test]
    fn alignment_padding_is_correct() {
        assert_eq!(alignment_padding(4, Alignment::Left), (0, 4));
        assert_eq!(alignment_padding(4, Alignment::Right), (4, 0));
        assert_eq!(alignment_padding(5, Alignment::Center), (2, 3));
    }
}
