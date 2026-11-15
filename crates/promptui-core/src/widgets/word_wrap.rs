use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Horizontal alignment for text that has already been wrapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    /// Pad on the right, leaving the text at the start of the line.
    #[default]
    Left,
    /// Distribute padding on both sides. For an odd amount of padding the
    /// extra column is placed on the right, so `width / 2` is always the
    /// left padding.
    Center,
    /// Pad on the left, leaving the text at the end of the line.
    Right,
}

impl TextAlign {
    /// Compute `(left, right)` padding for a line of `line_width` cells.
    ///
    /// Padding saturates at zero, so a line wider than `width` is never
    /// truncated and is returned without padding. This makes alignment safe
    /// for wide graphemes and for content that is already too wide.
    pub const fn padding(self, line_width: usize, width: usize) -> (usize, usize) {
        let padding = width.saturating_sub(line_width);
        match self {
            Self::Left => (0, padding),
            Self::Center => (padding / 2, padding - padding / 2),
            Self::Right => (padding, 0),
        }
    }
}

/// How display width is measured.
///
/// Both methods delegate to [`unicode-width`]. They differ only in how
/// East-Asian ambiguous characters are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidthMethod {
    /// Standard Unicode width: East-Asian ambiguous characters are one cell.
    ///
    /// This maps to [`UnicodeWidthStr::width`] and is a good default for
    /// terminals configured for Western locales.
    #[default]
    Unicode,
    /// Wide/CJK width: East-Asian ambiguous characters are two cells.
    ///
    /// This maps to [`UnicodeWidthStr::width_cjk`]. It corresponds to the
    /// behaviour of many `wcwidth` implementations in CJK locales.
    UnicodeWide,
}

impl WidthMethod {
    /// Display width of a single character, or zero for control characters.
    pub fn char_width(self, ch: char) -> usize {
        match self {
            Self::Unicode => ch.width(),
            Self::UnicodeWide => ch.width_cjk(),
        }
        .unwrap_or(0)
    }

    /// Display width of a string without special handling for tabs.
    ///
    /// `unicode-width` understands emoji presentation and ZWJ sequences,
    /// combining marks, and default-ignorable code points.
    pub fn str_width(self, text: &str) -> usize {
        match self {
            Self::Unicode => UnicodeWidthStr::width(text),
            Self::UnicodeWide => text.width_cjk(),
        }
    }
}

/// Where wrapping is allowed to break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreakBehavior {
    /// Break at Unicode line-break opportunities (whitespace, CJK boundaries,
    /// hyphens, and so on), falling back to grapheme boundaries for words
    /// that are wider than the available line.
    #[default]
    Word,
    /// Fill each line up to the configured width, breaking at grapheme
    /// boundaries. This is useful for pre-formatted or non-prose content.
    ///
    /// Grapheme clusters are never split, so combining marks stay attached to
    /// their base character.
    Character,
}

/// Configuration for wrapping and aligning text.
///
/// The default is a left-aligned, word-wrapped line of width 80 using
/// [`WidthMethod::Unicode`] with four-column tab stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapConfig {
    /// Maximum display width of a wrapped line, in terminal cells.
    pub width: u16,
    /// Horizontal alignment applied after wrapping.
    pub alignment: TextAlign,
    /// Where lines may be broken.
    pub break_behavior: BreakBehavior,
    /// How display width is measured.
    pub width_method: WidthMethod,
    /// Distance between tab stops. A value of zero makes tabs zero-width.
    ///
    /// Tabs are measured relative to the start of each wrapped line. Alignment
    /// expands tabs to spaces so that the resulting display width is stable.
    pub tab_width: u16,
}

/// Alias for [`WrapConfig`], for callers that prefer the name `WrapOptions`.
pub type WrapOptions = WrapConfig;

impl WrapConfig {
    /// Create a configuration for `width` cells with the default settings.
    pub const fn new(width: u16) -> Self {
        Self {
            width,
            alignment: TextAlign::Left,
            break_behavior: BreakBehavior::Word,
            width_method: WidthMethod::Unicode,
            tab_width: 4,
        }
    }

    /// Set the horizontal alignment applied after wrapping.
    pub const fn with_alignment(mut self, alignment: TextAlign) -> Self {
        self.alignment = alignment;
        self
    }

    /// Set where lines may be broken.
    pub const fn with_break_behavior(mut self, break_behavior: BreakBehavior) -> Self {
        self.break_behavior = break_behavior;
        self
    }

    /// Set how display width is measured.
    pub const fn with_width_method(mut self, width_method: WidthMethod) -> Self {
        self.width_method = width_method;
        self
    }

    /// Set the distance between tab stops.
    pub const fn with_tab_width(mut self, tab_width: u16) -> Self {
        self.tab_width = tab_width;
        self
    }
}

impl Default for WrapConfig {
    fn default() -> Self {
        Self::new(80)
    }
}

/// Count the number of visual lines needed to display `text` within `width`
/// columns.
///
/// This is the legacy convenience wrapper around [`count_wrapped_lines_with`]
/// using the default [`WrapConfig`] settings. It returns at least 1 for any
/// input (including empty strings and a width of zero).
pub fn count_wrapped_lines(text: &str, width: u16) -> u16 {
    count_wrapped_lines_with(text, &WrapConfig::new(width))
}

/// Count visual lines using an explicit [`WrapConfig`].
pub fn count_wrapped_lines_with(text: &str, config: &WrapConfig) -> u16 {
    let mut count = 0u16;
    for_each_wrapped_line(text, config, |_, _| {
        count = count.saturating_add(1);
    });
    count
}

/// Break `text` into visual lines that fit within `width` columns.
///
/// This is the legacy convenience wrapper around [`wrap_lines_with`] using the
/// default [`WrapConfig`] settings. It returns byte-offset ranges into `text`;
/// concatenating those ranges always reproduces `text` exactly.
pub fn wrap_lines(text: &str, width: u16) -> Vec<(usize, usize)> {
    wrap_lines_with(text, &WrapConfig::new(width))
}

/// Break `text` into byte ranges using an explicit [`WrapConfig`].
///
/// Lines are greedy: each line takes as much content as fits before looking
/// for the next break opportunity. With [`BreakBehavior::Word`], the Unicode
/// line-breaking algorithm supplies break opportunities, including CJK
/// boundaries; words wider than the configured width fall back to grapheme
/// boundaries. With [`BreakBehavior::Character`], every grapheme boundary is
/// a possible break.
///
/// A single grapheme (or a tab stop) wider than the configured width cannot be
/// split and is emitted on its own over-wide line. All other lines are at most
/// `config.width` cells wide.
pub fn wrap_lines_with(text: &str, config: &WrapConfig) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for_each_wrapped_line(text, config, |start, end| ranges.push((start, end)));
    ranges
}

fn for_each_wrapped_line<F>(text: &str, config: &WrapConfig, mut emit: F)
where
    F: FnMut(usize, usize),
{
    if config.width == 0 || text.is_empty() {
        emit(0, text.len());
        return;
    }

    let width = usize::from(config.width);
    let mut line_start = 0usize;
    let mut line_width = 0usize;
    let mut last_break: Option<usize> = None;
    let mut breaks = linebreaks(text).peekable();

    for (start, grapheme) in text.grapheme_indices(true) {
        let end = start + grapheme.len();

        // Discard break opportunities inside the current grapheme. UAX #14
        // normally avoids these, but we must never split a grapheme cluster.
        while let Some(&(idx, _)) = breaks.peek() {
            if idx >= end {
                break;
            }
            breaks.next();
        }

        let mut grapheme_width =
            width_of_grapheme(grapheme, config.width_method, config.tab_width, line_width);

        if line_width > 0 && line_width.saturating_add(grapheme_width) > width {
            // First try the most recent word/CJK break opportunity.
            if let Some(brk) = last_break.take()
                && brk > line_start
            {
                emit(line_start, brk);
                line_start = brk;
                line_width = display_width(
                    &text[line_start..start],
                    config.width_method,
                    config.tab_width,
                );
                grapheme_width =
                    width_of_grapheme(grapheme, config.width_method, config.tab_width, line_width);
            }

            // If the current grapheme still does not fit (for example a long
            // word with no break opportunity), hard-break before it.
            if line_width > 0 && line_width.saturating_add(grapheme_width) > width {
                emit(line_start, start);
                line_start = start;
                line_width = 0;
                last_break = None;
                grapheme_width =
                    width_of_grapheme(grapheme, config.width_method, config.tab_width, 0);
            }
        }

        line_width = line_width.saturating_add(grapheme_width);

        // Consume line-break opportunities at the end of this grapheme.
        while let Some(&(idx, opportunity)) = breaks.peek() {
            if idx < end {
                breaks.next();
                continue;
            }
            if idx > end {
                break;
            }

            match opportunity {
                BreakOpportunity::Allowed => {
                    if config.break_behavior == BreakBehavior::Word {
                        last_break = Some(idx);
                    }
                    breaks.next();
                }
                BreakOpportunity::Mandatory => {
                    breaks.next();
                    // `linebreaks` reports the end of the text as mandatory.
                    // Do not create a trailing empty line for it.
                    if idx < text.len() {
                        emit(line_start, idx);
                        line_start = idx;
                        line_width = 0;
                        last_break = None;
                    }
                }
            }
        }
    }

    emit(line_start, text.len());
}

/// Convenience: get the visual line slices from a string.
pub fn wrap_line_strs(text: &str, width: u16) -> Vec<&str> {
    wrap_line_strs_with(text, &WrapConfig::new(width))
}

/// Get visual line slices using an explicit [`WrapConfig`].
pub fn wrap_line_strs_with<'a>(text: &'a str, config: &WrapConfig) -> Vec<&'a str> {
    wrap_lines_with(text, config)
        .into_iter()
        .map(|(start, end)| &text[start..end])
        .collect()
}

/// Display width of `text`, treating tabs as advancing to the next tab stop.
///
/// Control characters and default-ignorable code points take no cells.
/// Combining marks are measured together with their base grapheme, and emoji
/// ZWJ/presentation sequences are handled by `unicode-width`.
pub fn display_width(text: &str, width_method: WidthMethod, tab_width: u16) -> usize {
    let mut width = 0usize;
    for grapheme in text.graphemes(true) {
        width = width.saturating_add(width_of_grapheme(grapheme, width_method, tab_width, width));
    }
    width
}

/// Expand tabs to spaces, using tab stops measured from the start of `text`.
///
/// The result contains no tab characters and has the same display width as the
/// input under the same `width_method` and `tab_width`.
pub fn expand_tabs(text: &str, width_method: WidthMethod, tab_width: u16) -> String {
    if !text.contains('\t') {
        return text.to_owned();
    }

    let mut expanded = String::with_capacity(text.len());
    let mut width = 0usize;
    for grapheme in text.graphemes(true) {
        if grapheme == "\t" {
            let spaces = tab_advance(width, tab_width);
            for _ in 0..spaces {
                expanded.push(' ');
            }
            width = width.saturating_add(spaces);
        } else {
            expanded.push_str(grapheme);
            width =
                width.saturating_add(width_of_grapheme(grapheme, width_method, tab_width, width));
        }
    }
    expanded
}

/// Align one already-wrapped line to the width in `config`.
///
/// Tabs are expanded to spaces first, so prepending padding cannot change tab
/// stops. A line wider than the configured width is returned unpadded rather
/// than truncated. Lines that fit are padded to exactly `config.width` display
/// cells.
pub fn align_line(line: &str, config: &WrapConfig) -> String {
    let expanded = expand_tabs(line, config.width_method, config.tab_width);
    let line_width = display_width(&expanded, config.width_method, 0);
    let (left, right) = config
        .alignment
        .padding(line_width, usize::from(config.width));

    let mut aligned = String::with_capacity(expanded.len().saturating_add(left + right));
    aligned.extend(std::iter::repeat_n(' ', left));
    aligned.push_str(&expanded);
    aligned.extend(std::iter::repeat_n(' ', right));
    aligned
}

/// Align a collection of already-wrapped lines to the width in `config`.
pub fn align_lines<'a, I>(lines: I, config: &WrapConfig) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    lines
        .into_iter()
        .map(|line| align_line(line, config))
        .collect()
}

/// Wrap `text` and apply the configured alignment to every resulting line.
///
/// Each returned line has exactly `config.width` display cells, except lines
/// containing a grapheme wider than the configured width, which cannot be
/// truncated without losing content.
pub fn wrap_aligned_lines(text: &str, config: &WrapConfig) -> Vec<String> {
    align_lines(wrap_line_strs_with(text, config), config)
}

fn width_of_grapheme(
    grapheme: &str,
    width_method: WidthMethod,
    tab_width: u16,
    column: usize,
) -> usize {
    if grapheme == "\t" {
        return tab_advance(column, tab_width);
    }

    // Control characters (including line breaks) and graphemes consisting
    // solely of default-ignorable code points occupy no terminal cells.
    if grapheme
        .chars()
        .all(|ch| ch.is_control() || is_default_ignorable(ch))
    {
        return 0;
    }

    width_method.str_width(grapheme)
}

fn tab_advance(column: usize, tab_width: u16) -> usize {
    let tab_width = usize::from(tab_width);
    if tab_width == 0 {
        return 0;
    }
    tab_width - (column % tab_width)
}

/// Code points with the Unicode `Default_Ignorable_Code_Point` property.
///
/// `unicode-width` already assigns these zero width, but keeping the check
/// explicit documents the guarantee and protects graphemes containing only
/// invisible characters (for example a lone zero-width space).
fn is_default_ignorable(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(text: &str) -> usize {
        display_width(text, WidthMethod::Unicode, 4)
    }

    // --- count_wrapped_lines ---

    #[test]
    fn empty_string_is_one_line() {
        assert_eq!(count_wrapped_lines("", 10), 1);
    }

    #[test]
    fn short_string_is_one_line() {
        assert_eq!(count_wrapped_lines("hello", 10), 1);
    }

    #[test]
    fn wraps_at_word_boundary() {
        // "hello world" in width 7: "hello " (6) then "world" (5)
        assert_eq!(count_wrapped_lines("hello world", 7), 2);
    }

    #[test]
    fn long_word_breaks_at_width() {
        assert_eq!(count_wrapped_lines("abcdefghij", 5), 2);
    }

    #[test]
    fn multiple_wraps() {
        assert_eq!(count_wrapped_lines("aa bb cc dd", 5), 3);
    }

    #[test]
    fn zero_width_returns_one() {
        assert_eq!(count_wrapped_lines("hello", 0), 1);
    }

    #[test]
    fn exact_width_no_wrap() {
        assert_eq!(count_wrapped_lines("abcde", 5), 1);
    }

    #[test]
    fn one_over_exact_width_wraps() {
        assert_eq!(count_wrapped_lines("abcdef", 5), 2);
    }

    #[test]
    fn count_and_wrap_agree() {
        // Regression: count_wrapped_lines and wrap_lines must always agree.
        let cases = [
            ("hello world", 7),
            ("aaa bbb ccc ddd", 9),
            ("abcdefghijklmno", 5),
            ("a b c d e f g h", 3),
            ("the quick brown fox jumps", 10),
            ("xxxx yyyy zzzz", 6),
        ];
        for (text, w) in cases {
            let count = count_wrapped_lines(text, w);
            let lines = wrap_lines(text, w);
            assert_eq!(
                count as usize,
                lines.len(),
                "mismatch for {:?} at width {}: count={}, wrap_lines={}",
                text,
                w,
                count,
                lines.len()
            );
        }
    }

    #[test]
    fn three_line_wrap_count() {
        // "aaa bbb ccc ddd" in width 9:
        // Line 1: "aaa bbb " (8 cols)
        // Line 2: "ccc ddd" (7 cols)
        // = 2 lines
        assert_eq!(count_wrapped_lines("aaa bbb ccc ddd", 9), 2);
    }

    #[test]
    fn cascading_wraps_correct_count() {
        // Regression: after a word-break, the new line's column tracking must be
        // accurate so subsequent breaks happen at the right position.
        // "aaa bbb ccc ddd eee" in width 8:
        // Line 1: "aaa bbb " (8)
        // Line 2: "ccc ddd " (8)
        // Line 3: "eee" (3)
        // = 3 lines
        assert_eq!(count_wrapped_lines("aaa bbb ccc ddd eee", 8), 3);
    }

    #[test]
    fn four_wraps_from_continuous_typing() {
        // Simulates typing into a width-9 field with cursor reserve already applied.
        // Each word is 4 chars + space = 5.
        // "aaaa bbbb cccc dddd eeee" (24 chars)
        // Width 9:
        // Line 1: "aaaa " (5) + "bbbb" would be 9, but "bbbb " is 10 > 9
        //   Actually: "aaaa bbbb" is 9 chars/cols, fits exactly.
        //   Then ' ' would make it 10 > 9? No, "aaaa bbbb " is 10.
        //   Wait: "aaaa " = 5 cols. "aaaa b" = 6. ... "aaaa bbbb" = 9. Fits.
        //   "aaaa bbbb " = 10 > 9 → break. Line 1: "aaaa bbbb " but break at space.
        //   Hmm, the space is at col 5 and col 10. Break at col 10? No, col 10 > width.
        //   When we reach the space after "bbbb": col would be 10 > 9, so we break.
        //   last_break is at col 5 (after "aaaa "). New line starts with "bbbb".
        //   col = 10 - 5 = 5. Then add space: col = 5 + 1 = 6.
        // That gets complex. Let's just verify the count.
        let text = "aaaa bbbb cccc dddd eeee";
        let count = count_wrapped_lines(text, 9);
        let lines = wrap_line_strs(text, 9);
        assert_eq!(count as usize, lines.len());
        // Verify the actual splits make visual sense
        for line in &lines {
            let line_width = width(line);
            assert!(
                line_width <= 9,
                "line {:?} has display width {} > 9",
                line,
                line_width
            );
        }
    }

    // --- wrap_lines / wrap_line_strs ---

    #[test]
    fn wrap_lines_basic() {
        let lines = wrap_line_strs("hello world", 7);
        assert_eq!(lines, vec!["hello ", "world"]);
    }

    #[test]
    fn wrap_lines_no_break_needed() {
        let lines = wrap_line_strs("hello", 10);
        assert_eq!(lines, vec!["hello"]);
    }

    #[test]
    fn wrap_lines_long_word() {
        let lines = wrap_line_strs("abcdefghij", 5);
        assert_eq!(lines, vec!["abcde", "fghij"]);
    }

    #[test]
    fn wrap_lines_multiple() {
        let lines = wrap_line_strs("aa bb cc dd", 5);
        assert_eq!(lines, vec!["aa ", "bb ", "cc dd"]);
    }

    #[test]
    fn wrap_lines_empty() {
        let lines = wrap_line_strs("", 10);
        assert_eq!(lines, vec![""]);
    }

    #[test]
    fn wrap_lines_no_line_exceeds_width() {
        let cases = [
            ("the quick brown fox jumps over the lazy dog", 10),
            ("abcdef ghijkl mnopqr stuvwx", 8),
            ("a b c d e f g h i j k l m", 3),
        ];
        for (text, w) in cases {
            let lines = wrap_line_strs(text, w);
            for line in &lines {
                let line_width = width(line);
                assert!(
                    line_width <= w as usize,
                    "at width {w}, line {line:?} has display width {line_width}"
                );
            }
        }
    }

    #[test]
    fn wrap_lines_concatenation_equals_original() {
        let cases = [
            ("hello world foo bar", 7),
            ("aaa bbb ccc", 5),
            ("abcdefghij", 3),
            ("x y z", 2),
        ];
        for (text, w) in cases {
            let lines = wrap_line_strs(text, w);
            let joined: String = lines.concat();
            assert_eq!(
                joined, text,
                "concatenated wrap lines don't match original for {:?} at width {}",
                text, w
            );
        }
    }

    #[test]
    fn wrap_cascading_word_breaks() {
        // Regression: after a word break, column tracking must be correct.
        let lines = wrap_line_strs("aaa bbb ccc ddd eee", 8);
        assert_eq!(lines, vec!["aaa bbb ", "ccc ddd ", "eee"]);
    }

    // --- TextAlign ---

    #[test]
    fn align_left_pads_on_the_right() {
        let config = WrapConfig::new(10);
        assert_eq!(align_line("abc", &config), "abc       ");
    }

    #[test]
    fn align_center_even_padding() {
        let config = WrapConfig::new(10).with_alignment(TextAlign::Center);
        // "abcd" is 4 wide; 6 columns of padding split 3/3.
        assert_eq!(align_line("abcd", &config), "   abcd   ");
    }

    #[test]
    fn align_center_odd_padding_is_consistent() {
        let config = WrapConfig::new(10).with_alignment(TextAlign::Center);
        // "abcde" is 5 wide; 5 columns of padding split 2/3.
        assert_eq!(align_line("abcde", &config), "  abcde   ");
        assert_eq!(
            TextAlign::Center.padding(5, 10),
            (2, 3),
            "odd padding must always put the extra cell on the right"
        );
    }

    #[test]
    fn align_right_pads_on_the_left() {
        let config = WrapConfig::new(10).with_alignment(TextAlign::Right);
        assert_eq!(align_line("abc", &config), "       abc");
    }

    #[test]
    fn align_right_saturates_for_too_wide_lines() {
        let config = WrapConfig::new(3).with_alignment(TextAlign::Right);
        assert_eq!(align_line("abcdef", &config), "abcdef");
    }

    #[test]
    fn align_preserves_display_width_with_wide_graphemes() {
        let config = WrapConfig::new(8).with_alignment(TextAlign::Center);
        let aligned = align_line("日本", &config);
        assert_eq!(aligned, "  日本  ");
        assert_eq!(width(&aligned), 8);
    }

    #[test]
    fn align_preserves_display_width_with_emoji() {
        let config = WrapConfig::new(6).with_alignment(TextAlign::Center);
        let aligned = align_line("👩‍💻", &config);
        assert_eq!(width(&aligned), 6);
    }

    #[test]
    fn align_lines_aligns_each_line() {
        let config = WrapConfig::new(5).with_alignment(TextAlign::Right);
        let aligned = align_lines(["a", "bb", "ccc"], &config);
        assert_eq!(aligned, vec!["    a", "   bb", "  ccc"]);
    }

    #[test]
    fn wrap_aligned_lines_applies_alignment_after_wrapping() {
        let config = WrapConfig::new(6).with_alignment(TextAlign::Center);
        let lines = wrap_aligned_lines("ab cd ef", &config);
        assert_eq!(lines, vec!["ab cd ", "  ef  "]);
        for line in &lines {
            assert_eq!(width(line), 6, "line {line:?} should be padded to width 6");
        }
    }

    // --- Unicode width ---

    #[test]
    fn combining_marks_stay_with_their_base() {
        let text = "e\u{0301}x";
        assert_eq!(width("e\u{0301}"), 1);
        let lines = wrap_line_strs(text, 1);
        assert_eq!(lines, vec!["e\u{0301}", "x"]);
    }

    #[test]
    fn zero_width_and_default_ignorable_take_no_cells() {
        assert_eq!(width("a\u{200B}b"), 2);
        assert_eq!(width("\u{200B}"), 0);
        assert_eq!(width("\u{200D}"), 0);
        let lines = wrap_line_strs("a\u{200B}b", 2);
        assert_eq!(lines, vec!["a\u{200B}b"]);
    }

    #[test]
    fn cjk_wraps_without_exceeding_width() {
        let text = "日本語";
        let lines = wrap_line_strs(text, 4);
        assert_eq!(lines, vec!["日本", "語"]);
        for line in &lines {
            assert!(width(line) <= 4);
        }
        assert_eq!(lines.concat(), text);
    }

    #[test]
    fn emoji_zwj_sequence_is_two_cells_and_not_split() {
        let emoji = "👩‍💻";
        assert_eq!(width(emoji), 2);
        let text = format!("a{emoji}b");
        let lines = wrap_line_strs(&text, 3);
        assert_eq!(lines, vec![format!("a{emoji}"), "b".to_owned()]);
        assert_eq!(lines.concat(), text);
    }

    #[test]
    fn width_methods_differ_for_ambiguous_characters() {
        let ambiguous = "·";
        assert_eq!(display_width(ambiguous, WidthMethod::Unicode, 4), 1);
        assert_eq!(display_width(ambiguous, WidthMethod::UnicodeWide, 4), 2);

        let config = WrapConfig::new(2).with_width_method(WidthMethod::UnicodeWide);
        let lines = wrap_line_strs_with("··", &config);
        assert_eq!(lines, vec!["·", "·"]);
    }

    // --- tabs ---

    #[test]
    fn tabs_expand_to_the_next_tab_stop() {
        assert_eq!(display_width("a\tb", WidthMethod::Unicode, 4), 5);
        assert_eq!(display_width("\tx", WidthMethod::Unicode, 4), 5);
        assert_eq!(display_width("abcd\tx", WidthMethod::Unicode, 4), 9);
        assert_eq!(display_width("a\tb", WidthMethod::Unicode, 0), 2);
    }

    #[test]
    fn tabs_are_wrapped_at_tab_stops() {
        let config = WrapConfig::new(4).with_tab_width(4);
        let lines = wrap_line_strs_with("a\tb", &config);
        assert_eq!(lines, vec!["a\t", "b"]);
        assert_eq!(display_width(lines[0], WidthMethod::Unicode, 4), 4);
    }

    #[test]
    fn alignment_expands_tabs_without_changing_width() {
        let config = WrapConfig::new(6).with_tab_width(4);
        let aligned = align_line("a\tb", &config);
        assert_eq!(aligned, "a   b ");
        assert_eq!(width(&aligned), 6);
        assert!(!aligned.contains('\t'));
    }

    #[test]
    fn expand_tabs_preserves_display_width() {
        for text in ["a\tb", "\t", "ab\tcd\te", "日本\tx"] {
            let expanded = expand_tabs(text, WidthMethod::Unicode, 4);
            assert!(!expanded.contains('\t'));
            assert_eq!(
                display_width(text, WidthMethod::Unicode, 4),
                display_width(&expanded, WidthMethod::Unicode, 0),
                "expand_tabs changed the display width of {text:?}"
            );
        }
    }

    // --- break behavior ---

    #[test]
    fn character_break_behavior_ignores_word_boundaries() {
        let config = WrapConfig::new(5).with_break_behavior(BreakBehavior::Character);
        let lines = wrap_line_strs_with("hello world", &config);
        assert_eq!(lines, vec!["hello", " worl", "d"]);
    }

    #[test]
    fn word_break_behavior_prefers_whitespace() {
        let config = WrapConfig::new(7);
        let lines = wrap_line_strs_with("hello world", &config);
        assert_eq!(lines, vec!["hello ", "world"]);
    }

    #[test]
    fn count_and_wrap_agree_for_unicode_and_configs() {
        let cases = [
            ("日本語の文章です", 5),
            ("a\u{200B}b e\u{0301}x 👩‍💻", 4),
            ("a\tb\tc", 5),
            ("aa bb cc dd", 5),
            ("abcdefghij", 3),
        ];
        let configs = [
            WrapConfig::new(5),
            WrapConfig::new(5).with_break_behavior(BreakBehavior::Character),
            WrapConfig::new(5).with_width_method(WidthMethod::UnicodeWide),
            WrapConfig::new(5).with_tab_width(2),
        ];

        for (text, _) in cases {
            for config in configs {
                let count = count_wrapped_lines_with(text, &config);
                let lines = wrap_lines_with(text, &config);
                assert_eq!(
                    count as usize,
                    lines.len(),
                    "mismatch for {text:?} with {config:?}"
                );
            }
        }
    }

    #[test]
    fn no_line_exceeds_width_for_unicode_and_tabs() {
        let cases = [
            "日本語の文章です",
            "a\u{200B}b e\u{0301}x 👩‍💻",
            "a\tb\tc\td",
            "the quick brown fox jumps",
            "abcdefghijklmnop",
        ];
        let configs = [
            WrapConfig::new(4),
            WrapConfig::new(7).with_break_behavior(BreakBehavior::Character),
            WrapConfig::new(9).with_width_method(WidthMethod::UnicodeWide),
            WrapConfig::new(10).with_tab_width(3),
        ];

        for text in cases {
            for config in configs {
                for line in wrap_line_strs_with(text, &config) {
                    let line_width = display_width(line, config.width_method, config.tab_width);
                    assert!(
                        line_width <= usize::from(config.width),
                        "line {line:?} has width {line_width} > {} for {config:?}",
                        config.width
                    );
                }
            }
        }
    }

    #[test]
    fn concatenation_invariant_holds_for_unicode_and_tabs() {
        let cases = [
            "hello world foo bar",
            "日本語の文章です",
            "a\u{200B}b e\u{0301}x 👩‍💻",
            "a\tb\tc\td",
            "one-two-three-four",
        ];
        let configs = [
            WrapConfig::new(4),
            WrapConfig::new(7).with_break_behavior(BreakBehavior::Character),
            WrapConfig::new(9).with_width_method(WidthMethod::UnicodeWide),
            WrapConfig::new(10).with_tab_width(3),
        ];

        for text in cases {
            for config in configs {
                let joined: String = wrap_line_strs_with(text, &config).concat();
                assert_eq!(joined, text, "concatenation failed for {config:?}");
            }
        }
    }

    #[test]
    fn materialized_newline_forces_a_line_break() {
        let lines = wrap_line_strs("ab\ncd", 10);
        assert_eq!(lines, vec!["ab\n", "cd"]);
        assert_eq!(lines.concat(), "ab\ncd");
    }
}
