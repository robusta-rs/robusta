use robusta_ast::{Expression, StringLiteral};
use robusta_formatter_core::write;
use robusta_lexer::{Translated, translate};
use robusta_syntax::line_terminator::{split_lines, terminator_len};

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::source_text::{ends_with_escaped_carriage_return, merges_with_line_break_before};
use crate::utils::expression::leftmost;
use crate::utils::starts_header_condition;

const DELIMITER: &str = r#"""""#;

/// Writes the text block (JLS §3.10.6). Its lines align with the opening when
/// it starts a line, and otherwise take the enclosing continuation indent.
/// The indentation the compiler leaves them is preserved.
pub fn format_text_block<'a>(
    literal: &AstNode<'_, 'a, StringLiteral<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let content = format_once(|f| {
        let mut lines = text_block_lines(literal.raw).peekable();
        let opening = lines.next().expect("a text block has an opening line");
        text(opening.text).fmt(f);
        // A text block's blank lines are part of its value, so all of them print.
        let mut line_breaks = 0;
        while let Some(line) = lines.next() {
            if line.escaped_break.is_empty() {
                line_breaks += 1;
            } else {
                write_line_breaks(line_breaks, f);
                // A space keeps the escapes from joining the line break
                // before them, and the compiler strips it with its blank line.
                if line_breaks > 0
                    && merges_with_line_break_before(line.escaped_break, f.options().line_ending)
                {
                    token(" ").fmt(f);
                }
                line_breaks = 0;
                text(line.escaped_break).fmt(f);
                // With `text_blocks`, a text block breaks the groups around it
                // as its line breaks do, even where only escapes spell them.
                if f.options().text_blocks {
                    expand_parent().fmt(f);
                }
            }
            if line.text.is_empty() {
                // A `\r` and the `\n` right after it are one line break (JLS
                // §3.4), so a blank line after an escaped `\r` keeps a space.
                if ends_with_escaped_carriage_return(line.escaped_break) {
                    token(" ").fmt(f);
                }
                continue;
            }
            if line_breaks == 0 {
                // The line starts after escapes, partway along a printed line.
                line_indent().fmt(f);
            } else {
                write_line_breaks(line_breaks, f);
                line_breaks = 0;
            }
            // A `\` keeps the line break out of the string (JLS §3.10.7). The
            // compiler keeps white space before it, but drops it before `"""`.
            if lines.peek().is_none()
                && f.options().text_blocks
                && let (Some(text_line), delimiter) = split_closing_line(line.text)
            {
                write!(f, [text(text_line), token("\\"), hard_line_break(), text(delimiter)]);
            } else {
                text(line.text).fmt(f);
            }
        }
    });
    let levels =
        if !f.options().text_blocks && starts_header_condition(literal.parent(), literal.span) {
            2
        } else {
            1
        };
    indent_from_line(&content).with_levels(levels).fmt(f);
}

/// Writes `count` line breaks, each the end of a line or a blank line.
fn write_line_breaks(count: usize, f: &mut JavaFormatter<'_, '_>) {
    match count {
        0 => {}
        1 => hard_line_break().fmt(f),
        _ => exact_line_breaks(count).fmt(f),
    }
}

/// Whether `expression` is a text block.
pub fn is_text_block(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::StringLiteral(literal) if literal.is_text_block())
}

/// Whether `expression` is a text block placed as an array literal, as one is
/// by default. With `text_blocks`, its lines break every group around it
/// instead, so its opening `"""` starts a wrapped line.
pub fn is_array_like_text_block(expression: &Expression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    is_text_block(expression) && !f.options().text_blocks
}

/// Whether the closing `"""` of the text block `literal` starts its line, so
/// the code after it is placed as after a line of closing brackets. With
/// `text_blocks`, one after text moves to a line of its own.
pub fn closing_delimiter_starts_line(
    literal: &StringLiteral<'_>,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    f.options().text_blocks || {
        let closing =
            text_block_lines(literal.raw).last().expect("a text block has a closing line");
        split_closing_line(closing.text).0.is_none()
    }
}

/// Whether the line breaks before `expression` because, with `text_blocks`, it
/// starts with a text block, whose opening `"""` starts a wrapped line.
pub fn breaks_before_text_block(expression: &Expression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    wrapped_text_block_start(expression, f).is_some()
}

/// Where the text block that starts an expression opens when `text_blocks` is
/// enabled, even if the literal is inside parentheses.
pub fn wrapped_text_block_start(
    expression: &Expression<'_>,
    f: &JavaFormatter<'_, '_>,
) -> Option<u32> {
    if !f.options().text_blocks {
        return None;
    }
    match leftmost(expression) {
        Expression::StringLiteral(literal) if literal.is_text_block() => Some(literal.span.start),
        _ => None,
    }
}

/// The last of [`text_block_lines`] split into the text before its closing
/// `"""`, without the white space after it, or `None` when the closing `"""`
/// starts the line, and the closing `"""`, each as the source spells it.
pub fn split_closing_line(line: &str) -> (Option<&str>, &str) {
    let translated = translate(line);
    let cooked = &*translated.cooked;
    let before = cooked.strip_suffix(DELIMITER).expect("a text block ends with its delimiter");
    let text = before.trim_end_matches(is_java_white_space).len();
    let text = (text > 0).then(|| &line[..spelled_offset(&translated, text)]);
    (text, &line[spelled_offset(&translated, before.len())..])
}

/// A line of a text block, as the source spells it.
pub struct TextBlockLine<'a> {
    /// The Unicode escapes that spell the line break before the line, empty
    /// where a line terminator ends the line before it or the line opens the
    /// text block.
    pub escaped_break: &'a str,
    /// The line without the indentation the compiler removes.
    pub text: &'a str,
}

/// The lines of the text block `raw`.
///
/// The first line is the opening `"""` and any white space after it. A blank
/// line is empty, and a closing `"""` that starts its line has no white space
/// before it. The compiler removes the indentation every content line and the
/// closing line share, as `String.stripIndent` does, so any indentation the
/// same lines share in its place keeps the string's value.
///
/// Unicode escapes are translated before the compiler finds the lines, their
/// white space, and the delimiters (JLS §3.3), so an escape counts as the
/// character it spells, and one that spells a line break ends a line. A line
/// break that a line terminator and an escape spell together, such as a
/// `\r` before `\u000a`, is one, and its escape spells it on its own.
pub fn text_block_lines(raw: &str) -> impl Iterator<Item = TextBlockLine<'_>> {
    let translated = translate(raw);
    let incidental = split_lines(&translated.cooked)
        .skip(1)
        .filter(|line| !is_blank(line))
        .map(|line| line.chars().take_while(|&c| is_java_white_space(c)).count())
        .min()
        .unwrap_or_default();
    TextBlockLines { raw, translated, incidental, next: Some(0) }
}

struct TextBlockLines<'a> {
    raw: &'a str,
    translated: Translated<'a>,
    incidental: usize,
    /// Where the next line starts in the translated text, or the line break
    /// before it when it is not the first.
    next: Option<usize>,
}

impl<'a> Iterator for TextBlockLines<'a> {
    type Item = TextBlockLine<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut start = self.next?;
        let cooked = &*self.translated.cooked;
        let spelled = |offset| spelled_offset(&self.translated, offset);
        let is_first = start == 0;
        let mut escaped_break = "";
        if !is_first {
            let line_break = terminator_len(cooked, start);
            escaped_break =
                self.raw[spelled(start)..spelled(start + line_break)].trim_matches(['\r', '\n']);
            start += line_break;
        }
        let end = cooked[start..].find(['\r', '\n']).map_or(cooked.len(), |end| start + end);
        self.next = (end < cooked.len()).then_some(end);

        let line = &cooked[start..end];
        let text_start = if is_first {
            start
        } else if is_blank(line) {
            end
        } else if line.trim_start_matches(is_java_white_space) == DELIMITER {
            end - DELIMITER.len()
        } else {
            start + line.char_indices().nth(self.incidental).map_or(line.len(), |(start, _)| start)
        };
        Some(TextBlockLine { escaped_break, text: &self.raw[spelled(text_start)..spelled(end)] })
    }
}

/// Where the character at `offset` in the translation of source text starts
/// in the text as the source spells it.
pub fn spelled_offset(translated: &Translated<'_>, offset: usize) -> usize {
    let offset = u32::try_from(offset).expect("a literal fits a span");
    translated.map_offset(offset) as usize
}

fn is_blank(line: &str) -> bool {
    line.chars().all(is_java_white_space)
}

/// Java's `Character.isWhitespace`, which `String.stripIndent` counts as one
/// character each: a space, line, or paragraph separator other than a no-break
/// space, or one of the control characters tab through carriage return and
/// the four information separators.
fn is_java_white_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1C}'..='\u{20}'
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205F}'
            | '\u{3000}'
    )
}
