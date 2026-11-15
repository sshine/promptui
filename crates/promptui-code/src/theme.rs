use ratatui::style::{Color, Modifier, Style};

use promptui_core::theme::Theme;

/// A semantic syntax class produced by tree-sitter highlighting.
///
/// The highlighter maps language-specific capture names onto these classes so
/// that widgets can apply a theme without knowing which grammar produced a
/// token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SemanticStyle {
    /// No specific capture. Rendered as ordinary text.
    #[default]
    Default,
    Keyword,
    Function,
    Type,
    Variable,
    Parameter,
    Property,
    Constant,
    Number,
    String,
    Escape,
    Comment,
    Operator,
    Punctuation,
    Attribute,
    Tag,
    Label,
    Heading,
    Bold,
    Italic,
    Link,
    Raw,
    List,
    Error,
}

impl SemanticStyle {
    /// Look up the semantic class for a capture name as used by tree-sitter
    /// highlight queries (for example `function.method`).
    pub fn from_capture(name: &str) -> Self {
        let mut best = Self::Default;
        let mut best_len = 0;
        for (capture, semantic) in CAPTURES {
            if !capture_matches(name, capture) {
                continue;
            }
            let len = capture.split('.').count();
            if len > best_len {
                best = *semantic;
                best_len = len;
            }
        }
        best
    }
}

fn capture_matches(capture: &str, recognized: &str) -> bool {
    let parts: Vec<&str> = capture.split('.').collect();
    recognized.split('.').all(|part| parts.contains(&part))
}

/// Capture names recognised by [`crate::SyntaxHighlighter`], paired with the
/// semantic class they map to.
///
/// The order is significant: `HighlightConfiguration::configure` stores the
/// index into this list, and the highlighter uses the same index to recover
/// the semantic class. Longer, more specific names win because tree-sitter
/// chooses the matching recognised name with the most dot-separated parts.
pub const CAPTURES: &[(&str, SemanticStyle)] = &[
    ("keyword", SemanticStyle::Keyword),
    ("keyword.function", SemanticStyle::Keyword),
    ("keyword.return", SemanticStyle::Keyword),
    ("function", SemanticStyle::Function),
    ("function.method", SemanticStyle::Function),
    ("function.macro", SemanticStyle::Function),
    ("function.builtin", SemanticStyle::Function),
    ("constructor", SemanticStyle::Type),
    ("type", SemanticStyle::Type),
    ("type.builtin", SemanticStyle::Type),
    ("variable", SemanticStyle::Variable),
    ("variable.parameter", SemanticStyle::Parameter),
    ("variable.member", SemanticStyle::Property),
    ("variable.builtin", SemanticStyle::Constant),
    ("property", SemanticStyle::Property),
    ("attribute", SemanticStyle::Attribute),
    ("tag", SemanticStyle::Tag),
    ("label", SemanticStyle::Label),
    ("constant", SemanticStyle::Constant),
    ("constant.builtin", SemanticStyle::Constant),
    ("boolean", SemanticStyle::Constant),
    ("number", SemanticStyle::Number),
    ("string", SemanticStyle::String),
    ("string.escape", SemanticStyle::Escape),
    ("string.special", SemanticStyle::String),
    ("string.special.key", SemanticStyle::Property),
    ("escape", SemanticStyle::Escape),
    ("comment", SemanticStyle::Comment),
    ("comment.documentation", SemanticStyle::Comment),
    ("operator", SemanticStyle::Operator),
    ("punctuation", SemanticStyle::Punctuation),
    ("punctuation.bracket", SemanticStyle::Punctuation),
    ("punctuation.delimiter", SemanticStyle::Punctuation),
    ("punctuation.special", SemanticStyle::Punctuation),
    ("text.title", SemanticStyle::Heading),
    ("text.strong", SemanticStyle::Bold),
    ("text.emphasis", SemanticStyle::Italic),
    ("text.literal", SemanticStyle::Raw),
    ("text.uri", SemanticStyle::Link),
    ("text.reference", SemanticStyle::Link),
    ("markup.heading", SemanticStyle::Heading),
    ("markup.bold", SemanticStyle::Bold),
    ("markup.italic", SemanticStyle::Italic),
    ("markup.link", SemanticStyle::Link),
    ("markup.link.url", SemanticStyle::Link),
    ("markup.raw", SemanticStyle::Raw),
    ("markup.list", SemanticStyle::List),
    ("none", SemanticStyle::Default),
];

/// Colours and text attributes for syntax-highlighted code.
///
/// Also carries the chrome styles used by the [`crate::Code`] widget (text,
/// background, gutters and selection).
#[derive(Debug, Clone, Copy)]
pub struct SyntaxTheme {
    pub background: Style,
    pub text: Style,
    pub line_number: Style,
    pub gutter: Style,
    pub selection: Style,
    pub keyword: Style,
    pub function: Style,
    pub type_name: Style,
    pub variable: Style,
    pub parameter: Style,
    pub property: Style,
    pub constant: Style,
    pub number: Style,
    pub string: Style,
    pub escape: Style,
    pub comment: Style,
    pub operator: Style,
    pub punctuation: Style,
    pub attribute: Style,
    pub tag: Style,
    pub label: Style,
    pub heading: Style,
    pub bold: Style,
    pub italic: Style,
    pub link: Style,
    pub raw: Style,
    pub list: Style,
    pub error: Style,
}

impl Default for SyntaxTheme {
    fn default() -> Self {
        Self {
            background: Style::default().bg(Color::Rgb(20, 20, 20)),
            text: Style::default().fg(Color::Rgb(220, 223, 228)),
            line_number: Style::default().fg(Color::Rgb(110, 115, 125)),
            gutter: Style::default().fg(Color::Rgb(70, 74, 82)),
            selection: Style::default().bg(Color::Rgb(38, 79, 120)),
            keyword: Style::default().fg(Color::Rgb(198, 120, 221)),
            function: Style::default().fg(Color::Rgb(97, 175, 239)),
            type_name: Style::default().fg(Color::Rgb(229, 192, 123)),
            variable: Style::default().fg(Color::Rgb(224, 108, 117)),
            parameter: Style::default().fg(Color::Rgb(209, 154, 102)),
            property: Style::default().fg(Color::Rgb(86, 182, 194)),
            constant: Style::default().fg(Color::Rgb(209, 154, 102)),
            number: Style::default().fg(Color::Rgb(209, 154, 102)),
            string: Style::default().fg(Color::Rgb(152, 195, 121)),
            escape: Style::default().fg(Color::Rgb(229, 192, 123)),
            comment: Style::default()
                .fg(Color::Rgb(92, 99, 112))
                .add_modifier(Modifier::ITALIC),
            operator: Style::default().fg(Color::Rgb(86, 182, 194)),
            punctuation: Style::default().fg(Color::Rgb(171, 178, 191)),
            attribute: Style::default().fg(Color::Rgb(229, 192, 123)),
            tag: Style::default().fg(Color::Rgb(224, 108, 117)),
            label: Style::default().fg(Color::Rgb(97, 175, 239)),
            heading: Style::default()
                .fg(Color::Rgb(97, 175, 239))
                .add_modifier(Modifier::BOLD),
            bold: Style::default().add_modifier(Modifier::BOLD),
            italic: Style::default().add_modifier(Modifier::ITALIC),
            link: Style::default()
                .fg(Color::Rgb(97, 175, 239))
                .add_modifier(Modifier::UNDERLINED),
            raw: Style::default().fg(Color::Rgb(152, 195, 121)),
            list: Style::default().fg(Color::Rgb(86, 182, 194)),
            error: Style::default()
                .fg(Color::Rgb(224, 108, 117))
                .add_modifier(Modifier::UNDERLINED),
        }
    }
}

impl SyntaxTheme {
    /// Derive a syntax theme whose chrome matches `theme` while keeping the
    /// default syntax palette.
    pub fn from_theme(theme: Theme) -> Self {
        Self {
            background: Style::default().bg(theme.panel_bg),
            text: Style::default().fg(theme.text),
            line_number: Style::default().fg(theme.text_muted),
            gutter: Style::default().fg(theme.border),
            selection: Style::default().bg(theme.secondary),
            ..Self::default()
        }
    }

    /// Style for a semantic token class.
    pub fn style(&self, style: SemanticStyle) -> Style {
        match style {
            SemanticStyle::Default => self.text,
            SemanticStyle::Keyword => self.keyword,
            SemanticStyle::Function => self.function,
            SemanticStyle::Type => self.type_name,
            SemanticStyle::Variable => self.variable,
            SemanticStyle::Parameter => self.parameter,
            SemanticStyle::Property => self.property,
            SemanticStyle::Constant => self.constant,
            SemanticStyle::Number => self.number,
            SemanticStyle::String => self.string,
            SemanticStyle::Escape => self.escape,
            SemanticStyle::Comment => self.comment,
            SemanticStyle::Operator => self.operator,
            SemanticStyle::Punctuation => self.punctuation,
            SemanticStyle::Attribute => self.attribute,
            SemanticStyle::Tag => self.tag,
            SemanticStyle::Label => self.label,
            SemanticStyle::Heading => self.heading,
            SemanticStyle::Bold => self.bold,
            SemanticStyle::Italic => self.italic,
            SemanticStyle::Link => self.link,
            SemanticStyle::Raw => self.raw,
            SemanticStyle::List => self.list,
            SemanticStyle::Error => self.error,
        }
    }
}

/// Colours for the [`crate::Diff`] widget.
#[derive(Debug, Clone, Copy)]
pub struct DiffTheme {
    pub background: Style,
    pub text: Style,
    pub line_number: Style,
    pub gutter: Style,
    pub hunk_header: Style,
    pub addition: Style,
    pub deletion: Style,
    pub context: Style,
}

impl Default for DiffTheme {
    fn default() -> Self {
        Self {
            background: Style::default().bg(Color::Rgb(20, 20, 20)),
            text: Style::default().fg(Color::Rgb(220, 223, 228)),
            line_number: Style::default().fg(Color::Rgb(110, 115, 125)),
            gutter: Style::default().fg(Color::Rgb(70, 74, 82)),
            hunk_header: Style::default()
                .fg(Color::Rgb(157, 124, 216))
                .bg(Color::Rgb(30, 30, 30)),
            addition: Style::default()
                .fg(Color::Rgb(127, 216, 143))
                .bg(Color::Rgb(23, 42, 29)),
            deletion: Style::default()
                .fg(Color::Rgb(224, 108, 117))
                .bg(Color::Rgb(52, 25, 28)),
            context: Style::default().fg(Color::Rgb(200, 204, 210)),
        }
    }
}

impl DiffTheme {
    /// Derive a diff theme whose chrome matches `theme`.
    pub fn from_theme(theme: Theme) -> Self {
        Self {
            background: Style::default().bg(theme.panel_bg),
            text: Style::default().fg(theme.text),
            line_number: Style::default().fg(theme.text_muted),
            gutter: Style::default().fg(theme.border),
            hunk_header: Style::default().fg(theme.accent).bg(theme.element_bg),
            addition: Style::default().fg(theme.success).bg(theme.element_bg),
            deletion: Style::default().fg(theme.error).bg(theme.element_bg),
            context: Style::default().fg(theme.text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_names_map_to_semantic_styles() {
        assert_eq!(
            SemanticStyle::from_capture("function.method"),
            SemanticStyle::Function
        );
        assert_eq!(
            SemanticStyle::from_capture("string.special.key"),
            SemanticStyle::Property
        );
        assert_eq!(
            SemanticStyle::from_capture("comment.documentation"),
            SemanticStyle::Comment
        );
        assert_eq!(
            SemanticStyle::from_capture("text.title"),
            SemanticStyle::Heading
        );
        assert_eq!(
            SemanticStyle::from_capture("not-a-capture"),
            SemanticStyle::Default
        );
    }

    #[test]
    fn theme_has_distinct_default_styles() {
        let theme = SyntaxTheme::default();
        assert_ne!(
            theme.style(SemanticStyle::Keyword),
            theme.style(SemanticStyle::String)
        );
        assert_eq!(theme.style(SemanticStyle::Default), theme.text);
    }
}
