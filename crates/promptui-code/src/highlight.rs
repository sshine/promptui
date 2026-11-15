//! Tree-sitter based syntax highlighting.
//!
//! [`SyntaxHighlighter`] wraps `tree-sitter` and `tree-sitter-highlight` and
//! turns grammar-specific capture names into [`SemanticStyle`]s. Unknown
//! languages and malformed input fall back to unstyled text instead of
//! panicking.

use std::collections::HashMap;

use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use crate::theme::{CAPTURES, SemanticStyle};

/// A language supported by [`SyntaxHighlighter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    /// No grammar; text is rendered without styling.
    #[default]
    Plain,
    Rust,
    Json,
    Toml,
    Yaml,
    Markdown,
}

impl Language {
    /// Detect a language from a filetype, file extension or fenced-code info
    /// string. Unknown values map to [`Language::Plain`].
    pub fn from_name(name: &str) -> Self {
        let token = name
            .trim()
            .trim_start_matches('.')
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .next()
            .unwrap_or("");
        match token.to_ascii_lowercase().as_str() {
            "rust" | "rs" => Self::Rust,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "markdown" | "md" | "mdx" => Self::Markdown,
            _ => Self::Plain,
        }
    }

    /// Canonical lower-case name used for display.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Plain => "text",
            Self::Rust => "rust",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Markdown => "markdown",
        }
    }

    /// Whether a tree-sitter grammar is available for this language.
    pub const fn is_supported(self) -> bool {
        !matches!(self, Self::Plain)
    }
}

/// A run of text with a semantic syntax class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub text: String,
    pub style: SemanticStyle,
}

impl HighlightSpan {
    fn new(text: impl Into<String>, style: SemanticStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

/// Reusable highlighter with lazily-initialised per-language configurations.
///
/// A `SyntaxHighlighter` can be kept alive for the lifetime of a widget. Call
/// [`clear`](Self::clear) to drop the cached grammars and parse state.
#[derive(Default)]
pub struct SyntaxHighlighter {
    configs: HashMap<Language, Option<HighlightConfiguration>>,
    highlighter: Highlighter,
}

impl std::fmt::Debug for SyntaxHighlighter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxHighlighter")
            .field("cached_languages", &self.configs.len())
            .finish_non_exhaustive()
    }
}

impl SyntaxHighlighter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Highlight `source` as `language`, returning one vector of spans per
    /// line.
    ///
    /// Lines are split on `\n`; a trailing newline therefore produces a
    /// trailing empty line. Unsupported languages return a single unstyled
    /// span per non-empty line.
    pub fn highlight_lines(&mut self, language: Language, source: &str) -> Vec<Vec<HighlightSpan>> {
        if !language.is_supported() {
            return plain_lines(source);
        }

        self.configs
            .entry(language)
            .or_insert_with(|| build_configuration(language));

        // Split the borrow so the immutable configuration and mutable
        // highlighter can be used at the same time.
        let configs = &self.configs;
        let highlighter = &mut self.highlighter;
        let Some(config) = configs.get(&language).and_then(Option::as_ref) else {
            return plain_lines(source);
        };

        let events = match highlighter.highlight(config, source.as_bytes(), None, None, |_| None) {
            Ok(events) => events,
            Err(_) => return plain_lines(source),
        };

        let mut lines = vec![Vec::new(); source.split('\n').count()];
        let starts = line_starts(source);
        let bytes = source.as_bytes();
        let mut stack: Vec<SemanticStyle> = Vec::new();

        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(highlight)) => {
                    stack.push(semantic_for(highlight.0));
                }
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let style = stack.last().copied().unwrap_or_default();
                    push_source_range(source, bytes, &starts, &mut lines, start, end, style);
                }
                Err(_) => return plain_lines(source),
            }
        }

        lines
    }

    /// Highlight `source`, detecting the language from `filetype`.
    pub fn highlight_str(&mut self, filetype: &str, source: &str) -> Vec<Vec<HighlightSpan>> {
        self.highlight_lines(Language::from_name(filetype), source)
    }

    /// Drop all cached grammars and parse state.
    pub fn clear(&mut self) {
        self.configs.clear();
        self.highlighter = Highlighter::new();
    }

    /// Whether a grammar has been loaded for `language`.
    pub fn is_loaded(&self, language: Language) -> bool {
        self.configs.get(&language).is_some_and(Option::is_some)
    }
}

fn semantic_for(index: usize) -> SemanticStyle {
    CAPTURES
        .get(index)
        .map(|(_, style)| *style)
        .unwrap_or_default()
}

fn build_configuration(language: Language) -> Option<HighlightConfiguration> {
    let (tree_sitter_language, query, name) = match language {
        Language::Plain => return None,
        Language::Rust => (
            tree_sitter_rust::LANGUAGE.into(),
            tree_sitter_rust::HIGHLIGHTS_QUERY,
            "rust",
        ),
        Language::Json => (
            tree_sitter_json::LANGUAGE.into(),
            tree_sitter_json::HIGHLIGHTS_QUERY,
            "json",
        ),
        Language::Toml => (
            tree_sitter_toml_ng::LANGUAGE.into(),
            tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
            "toml",
        ),
        Language::Yaml => (
            tree_sitter_yaml::LANGUAGE.into(),
            tree_sitter_yaml::HIGHLIGHTS_QUERY,
            "yaml",
        ),
        Language::Markdown => (
            tree_sitter_md::LANGUAGE.into(),
            tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
            "markdown",
        ),
    };

    let mut config = HighlightConfiguration::new(tree_sitter_language, name, query, "", "").ok()?;
    let names: Vec<&str> = CAPTURES.iter().map(|(name, _)| *name).collect();
    config.configure(&names);
    Some(config)
}

fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn line_index(starts: &[usize], offset: usize) -> usize {
    starts
        .partition_point(|start| *start <= offset)
        .saturating_sub(1)
}

fn align_forward(source: &str, mut offset: usize) -> usize {
    offset = offset.min(source.len());
    while offset < source.len() && !source.is_char_boundary(offset) {
        offset += 1;
    }
    offset
}

fn align_back(source: &str, mut offset: usize) -> usize {
    offset = offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[allow(clippy::too_many_arguments)]
fn push_source_range(
    source: &str,
    bytes: &[u8],
    starts: &[usize],
    lines: &mut [Vec<HighlightSpan>],
    start: usize,
    end: usize,
    style: SemanticStyle,
) {
    if lines.is_empty() {
        return;
    }
    let end = end.min(source.len());
    let mut position = start.min(end);

    while position < end {
        let index = line_index(starts, position).min(lines.len() - 1);
        let line_end = starts
            .get(index + 1)
            .copied()
            .unwrap_or(source.len())
            .min(end);
        let mut segment_end = line_end;

        // Trim the line terminator that belongs to the next line.
        while segment_end > position
            && matches!(
                bytes.get(segment_end.saturating_sub(1)),
                Some(b'\n' | b'\r')
            )
        {
            segment_end -= 1;
        }

        let segment_start = align_forward(source, position);
        let segment_end = align_back(source, segment_end);
        if segment_start < segment_end
            && let Some(text) = source.get(segment_start..segment_end)
        {
            push_span(&mut lines[index], text, style);
        }

        let next = line_end.max(position + 1).min(end);
        if next <= position {
            break;
        }
        position = next;
    }
}

fn push_span(spans: &mut Vec<HighlightSpan>, text: &str, style: SemanticStyle) {
    if let Some(last) = spans.last_mut()
        && last.style == style
    {
        last.text.push_str(text);
        return;
    }
    spans.push(HighlightSpan::new(text, style));
}

/// One unstyled span per line, used for unsupported languages and as a safe
/// fallback when highlighting fails.
pub fn plain_lines(source: &str) -> Vec<Vec<HighlightSpan>> {
    source
        .split('\n')
        .map(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.is_empty() {
                Vec::new()
            } else {
                vec![HighlightSpan::new(line, SemanticStyle::Default)]
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles(lines: &[Vec<HighlightSpan>]) -> Vec<SemanticStyle> {
        lines
            .iter()
            .flat_map(|line| line.iter().map(|span| span.style))
            .collect()
    }

    fn text_of(lines: &[Vec<HighlightSpan>]) -> String {
        lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn highlights_rust() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "fn main() {\n    let value = 42;\n}\n";
        let lines = highlighter.highlight_lines(Language::Rust, source);
        let styles = styles(&lines);
        assert!(styles.contains(&SemanticStyle::Keyword));
        assert!(styles.contains(&SemanticStyle::Function));
        assert!(styles.contains(&SemanticStyle::Constant));
        assert!(styles.contains(&SemanticStyle::Punctuation));
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn highlights_json() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "{\"key\": true, \"count\": 12}";
        let lines = highlighter.highlight_lines(Language::Json, source);
        let styles = styles(&lines);
        assert!(styles.contains(&SemanticStyle::String));
        assert!(styles.contains(&SemanticStyle::Constant));
        assert!(styles.contains(&SemanticStyle::Number));
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn highlights_toml() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "[package]\nname = \"promptui\"\n";
        let lines = highlighter.highlight_lines(Language::Toml, source);
        let styles = styles(&lines);
        assert!(styles.contains(&SemanticStyle::Property) || styles.contains(&SemanticStyle::Type));
        assert!(styles.contains(&SemanticStyle::String));
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn highlights_yaml() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "name: promptui\nenabled: true\n";
        let lines = highlighter.highlight_lines(Language::Yaml, source);
        let styles = styles(&lines);
        assert!(styles.contains(&SemanticStyle::Property));
        assert!(styles.contains(&SemanticStyle::Constant));
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn highlights_markdown() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "# Heading\n\nSee [the site][site].\n\n[site]: https://example.com\n";
        let lines = highlighter.highlight_lines(Language::Markdown, source);
        let styles = styles(&lines);
        assert!(styles.contains(&SemanticStyle::Heading));
        assert!(styles.contains(&SemanticStyle::Link));
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn unknown_language_falls_back_to_plain_text() {
        let mut highlighter = SyntaxHighlighter::new();
        let lines = highlighter.highlight_str("brainfuck", "+++[>+++<-]>");
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines
                .first()
                .and_then(|line| line.first())
                .map(|span| span.style),
            Some(SemanticStyle::Default)
        );
        assert_eq!(Language::from_name("brainfuck"), Language::Plain);
    }

    #[test]
    fn language_detection_handles_aliases_and_info_strings() {
        assert_eq!(Language::from_name("rs"), Language::Rust);
        assert_eq!(Language::from_name(".yaml"), Language::Yaml);
        assert_eq!(Language::from_name("rust,ignore"), Language::Rust);
        assert_eq!(Language::from_name(""), Language::Plain);
    }

    #[test]
    fn malformed_code_does_not_panic() {
        let mut highlighter = SyntaxHighlighter::new();
        let samples = [
            "fn main( { let x = \"unterminated",
            "{\"a\": [1, 2,",
            "[package\nname = ",
            "key: [unclosed\n  -",
            "# heading with *unclosed",
        ];
        for source in samples {
            let lines = highlighter.highlight_lines(Language::Rust, source);
            assert_eq!(text_of(&lines), source);
        }
    }

    #[test]
    fn highlight_lines_preserves_unicode() {
        let mut highlighter = SyntaxHighlighter::new();
        let source = "fn main() { let s = \"héllo → 世界\"; }";
        let lines = highlighter.highlight_lines(Language::Rust, source);
        assert_eq!(text_of(&lines), source);
    }

    #[test]
    fn trailing_newline_produces_trailing_empty_line() {
        let mut highlighter = SyntaxHighlighter::new();
        let lines = highlighter.highlight_lines(Language::Rust, "fn main() {}\n");
        assert_eq!(lines.len(), 2);
        assert!(lines.get(1).is_some_and(Vec::is_empty));
    }
}
