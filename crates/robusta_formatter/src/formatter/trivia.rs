// Adapted from https://github.com/oxc-project/oxc/blob/cf50f9bff808764c0bb7c21591843827816a4f2d/crates/oxc_formatter/src/formatter/trivia.rs

//! Comment printing, the layer over the queries in [`super::comments`].
//!
//! Each pass writes the comments a query returns and marks them printed.
//!
//! - Leading: before a node, keeping a blank line after a comment where the
//!   source has one.
//! - Trailing: a block comment on the node's line prints in place, and any
//!   other comment rides a line suffix to the next line break.
//! - Dangling: in an empty container, one comment per line, indented as its
//!   [`DanglingIndentMode`] says.

use crate::formatter::prelude::*;
use crate::{CommentLineStrategy, JavaLabels};
use robusta_ast::Comment;
use robusta_formatter_core::{FormatElement, GroupId, LabelId, Tag, normalize_newlines_in, write};

use robusta_span::Span;
use robusta_syntax::line_terminator::{
    contains_line_terminator, split_lines, split_lines_with_endings,
};

use crate::formatter::javadoc::{format_javadoc_comment, javadoc_options};
use crate::source_text::{
    ends_with_escaped_carriage_return, merges_with_line_break_after, merges_with_line_break_before,
    starts_with_escaped_line_feed,
};

/// Whether `current` and `next` are alignable block comments with nothing
/// between them. Nestled comments stay adjacent, as written.
pub fn should_nestle_adjacent_comments(
    current: Comment,
    next: Comment,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    if current.span.end != next.span.start
        || !is_alignable_block_comment(current, f)
        || !is_alignable_block_comment(next, f)
    {
        return false;
    }
    // A Javadoc that can become single-line would lose its adjacency on the next pass.
    let can_collapse = |comment| {
        javadoc_options(comment, f)
            .is_some_and(|options| options.comment_line_strategy == CommentLineStrategy::SingleLine)
    };
    !can_collapse(current) && !can_collapse(next)
}

/// Formats the leading comments of the node at `span`.
pub const fn format_leading_comments<'c>(span: Span) -> FormatLeadingComments<'c> {
    FormatLeadingComments::Node(span)
}

/// Formats leading comments.
#[derive(Clone, Copy, Debug)]
pub enum FormatLeadingComments<'c> {
    Node(Span),
    /// A run a printer selected that is not a node's leading pass, so no
    /// separator printed elsewhere sits between it and what follows.
    Comments(&'c [Comment]),
}

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatLeadingComments<'_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        fn format_leading_comments_impl(
            comments: &[Comment],
            // The following node's start, which bounds each comment's line
            // count (see `lines_after_skipping_terminators`).
            following_start: Option<u32>,
            f: &mut JavaFormatter<'_, '_>,
        ) {
            // Whether code comes before the comment on its line, not only comments.
            let mut after_code = false;
            for (index, comment) in comments.iter().copied().enumerate() {
                f.context_mut().comments_mut().increment_printed_count(&comment);
                let previous = index.checked_sub(1).map(|previous| comments[previous]);
                after_code = f.lines_before(comment.span) == 0
                    && (after_code
                        || previous.is_none_or(|previous| {
                            f.comments().token_start_after(previous.span.end) < comment.span.start
                        }));
                let next = comments.get(index + 1).copied();
                let nestle =
                    next.is_some_and(|next| should_nestle_adjacent_comments(comment, next, f));
                let line_count = f
                    .source_text()
                    .lines_after_skipping_terminators(comment.span.end, following_start);
                format_comment_text(comment).fmt(f);
                match line_count {
                    0 if comment.is_block() => maybe_space(!nestle).fmt(f),
                    // A comment ending a line it shares with code may join what follows.
                    1 if comment.is_block() && after_code => soft_line_break_or_space().fmt(f),
                    0 | 1 => format_comment_line_end(comment, next, hard_line_break(), f),
                    _ => format_comment_line_end(comment, next, empty_line(), f),
                }
            }
        }

        let (comments, following_start) = match *self {
            Self::Node(span) => (f.comments().comments_before(span.start), Some(span.start)),
            Self::Comments(comments) => (comments, None),
        };
        if comments.is_empty() {
            return;
        }
        format_leading_comments_impl(comments, following_start, f);
    }
}

/// Leading comments hoisted before a leading operator, when one of them ends its line.
pub const fn format_hoisted_leading_comments(span: Span) -> FormatHoistedLeadingComments {
    FormatHoistedLeadingComments(span)
}

/// See [`format_hoisted_leading_comments`].
pub struct FormatHoistedLeadingComments(Span);

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatHoistedLeadingComments {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        if f.comments().has_leading_own_line_comment(self.0.start) {
            FormatLeadingComments::Node(self.0).fmt(f);
        }
    }
}

/// Formats the trailing comments of the node at `preceding_span`.
pub const fn format_trailing_comments<'c>(
    enclosing_span: Span,
    preceding_span: Span,
    following_span_start: u32,
) -> FormatTrailingComments<'c> {
    FormatTrailingComments::Node((enclosing_span, preceding_span, following_span_start))
}

/// Formats trailing comments.
#[derive(Clone, Copy, Debug)]
pub enum FormatTrailingComments<'c> {
    /// `(enclosing_span, preceding_span, following_span_start)`
    Node((Span, Span, u32)),
    /// Comments a printer selected.
    Comments(&'c [Comment]),
    /// The same-line comments moved behind the `;` that ends a statement or
    /// declaration, printed as its dangling comments: a line comment among them
    /// ends the line without expanding the group around it.
    Dangling(&'c [Comment]),
    /// Block comments a printer keeps on its current line, wherever they
    /// started: those after an assignment's operator.
    Inline(&'c [Comment]),
}

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatTrailingComments<'_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        match *self {
            Self::Node((enclosing_span, preceding_span, following_span_start)) => {
                let comments = f.comments().get_trailing_comments(
                    enclosing_span,
                    preceding_span,
                    following_span_start,
                );
                format_trailing_comments_impl(comments, TrailingRun::Trailing, f);
            }
            Self::Comments(comments) => {
                format_trailing_comments_impl(comments, TrailingRun::Trailing, f);
            }
            Self::Dangling(comments) => {
                format_trailing_comments_impl(comments, TrailingRun::Dangling, f);
            }
            Self::Inline(comments) => {
                format_trailing_comments_impl(comments, TrailingRun::Inline, f);
            }
        }
    }
}

/// Where a run of trailing comments sits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrailingRun {
    Trailing,
    /// A line comment already rides the line the run trails.
    AfterLineComment,
    /// See [`FormatTrailingComments::Dangling`].
    Dangling,
    /// See [`FormatTrailingComments::Inline`].
    Inline,
}

/// Formats trailing `comments`.
fn format_trailing_comments_impl(
    comments: &[Comment],
    run: TrailingRun,
    f: &mut JavaFormatter<'_, '_>,
) {
    let after_line_comment = run == TrailingRun::AfterLineComment;
    let mut total_lines_before = usize::from(after_line_comment);
    let mut previous_is_line = after_line_comment;
    let mut previous_comment: Option<Comment> = None;
    for &comment in comments {
        f.context_mut().comments_mut().increment_printed_count(&comment);
        let line_count = if run == TrailingRun::Inline {
            0
        } else {
            let lines = f.lines_before(comment.span);
            let starts_after_moved_block = previous_comment
                .is_some_and(|previous| f.comments().starts_after_moved_block(previous, comment));
            lines.max(usize::from(starts_after_moved_block))
        };
        total_lines_before += line_count;
        let nestle = previous_comment
            .is_some_and(|previous| should_nestle_adjacent_comments(previous, comment, f));

        // A comment that already sits on a later line, or follows a line
        // comment, has no place left on the current output line and must ride
        // a line suffix to the next break.
        if total_lines_before > 0 || previous_is_line {
            write!(
                f,
                [line_suffix(&format_once(|f| {
                    match line_count {
                        _ if nestle => {}
                        // On the line of the comment before it. A block
                        // comment can sit beside it, but a line comment ended
                        // the line and forces a break.
                        0 if !previous_is_line => space().fmt(f),
                        0 | 1 => hard_line_break().fmt(f),
                        _ => empty_line().fmt(f),
                    }
                    format_comment_text(comment).fmt(f);
                }))]
            );
        } else {
            // Still on the line it trails. A line comment is deferred, or it
            // would swallow what the caller writes next. A block comment prints
            // here, since deferring it would carry it past the next token, as
            // past the `}` before an `else`.
            let content = format_once(|f| {
                maybe_space(!nestle).fmt(f);
                format_comment_text(comment).fmt(f);
            });
            if comment.is_line() {
                line_suffix(&content).fmt(f);
                if run != TrailingRun::Dangling {
                    expand_parent().fmt(f);
                }
            } else {
                content.fmt(f);
            }
        }
        previous_comment = Some(comment);
        previous_is_line = comment.is_line();
    }
}

/// Formats the dangling comments of the node at `span`.
pub const fn format_dangling_comments(span: Span) -> FormatDanglingComments {
    FormatDanglingComments::Node { span, indent: DanglingIndentMode::None }
}

/// Formats dangling comments, one per line except adjacent aligned block
/// comments.
#[derive(Clone, Copy, Debug)]
pub enum FormatDanglingComments {
    Node { span: Span, indent: DanglingIndentMode },
}

/// How an empty container indents its dangling comments.
#[derive(Clone, Copy, Debug)]
pub enum DanglingIndentMode {
    /// Every comment on its own line, in a block indent, as in an empty body.
    Block,
    /// A soft block indent, so a lone block comment can stay inline, as in
    /// `f(/* c */)`. A line comment ends with a line break.
    Soft,
    /// No indent.
    None,
}

impl FormatDanglingComments {
    /// Indents the comments with a [block](DanglingIndentMode::Block) indent.
    #[must_use]
    pub const fn with_block_indent(self) -> Self {
        self.with_indent_mode(DanglingIndentMode::Block)
    }

    /// Indents the comments with a [soft block](DanglingIndentMode::Soft) indent.
    #[must_use]
    pub const fn with_soft_block_indent(self) -> Self {
        self.with_indent_mode(DanglingIndentMode::Soft)
    }

    const fn with_indent_mode(self, indent: DanglingIndentMode) -> Self {
        let Self::Node { span, .. } = self;
        Self::Node { span, indent }
    }
}

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatDanglingComments {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let Self::Node { span, indent } = *self;
        let comments = f.comments().comments_before(span.end);
        if comments.is_empty() {
            return;
        }
        let format_dangling_comments = format_once(|f| {
            for (index, &comment) in comments.iter().enumerate() {
                f.context_mut().comments_mut().increment_printed_count(&comment);
                let next = comments.get(index + 1).copied();
                let nestle =
                    next.is_some_and(|next| should_nestle_adjacent_comments(comment, next, f));
                if index == 0 && f.lines_before(comment.span) > 0 {
                    // Line breaks before what follows, across a separator before the end.
                    let lines_after = match next {
                        Some(next) => f.source_text().get_lines_before(next.span, None),
                        None => f
                            .source_text()
                            .lines_after_skipping_terminators(comment.span.end, Some(span.end)),
                    };
                    if lines_after > 0 {
                        expand_parent().fmt(f);
                    }
                }
                format_comment_text(comment).fmt(f);
                if comment.is_line() || (next.is_some() && !nestle) {
                    // A blank line between them is kept, as between statements
                    let line = if next.is_some_and(|next| f.lines_before(next.span) > 1) {
                        empty_line()
                    } else {
                        hard_line_break()
                    };
                    format_comment_line_end(comment, next, line, f);
                }
            }
        });
        match indent {
            DanglingIndentMode::Block => block_indent(&format_dangling_comments).fmt(f),
            DanglingIndentMode::Soft => group(&soft_block_indent(&format_dangling_comments)).fmt(f),
            DanglingIndentMode::None => format_dangling_comments.fmt(f),
        }
    }
}

/// `comments` on the current line while it fits, followed by `after`, which
/// holds the break after them. When the line does not fit, the group `id`
/// breaks before them instead, and `after_break` follows them on their new
/// line. Both lines are indented as [`wrapped_indent`] indents them.
pub fn comments_before_break<'f, 'a>(
    id: GroupId,
    double: bool,
    comments: &'f dyn Format<'a, JavaFormatContext<'a>>,
    after_break: &'f dyn Format<'a, JavaFormatContext<'a>>,
    after: &'f dyn Format<'a, JavaFormatContext<'a>>,
) -> impl Format<'a, JavaFormatContext<'a>> + 'f {
    format_with(move |f| {
        write!(
            f,
            [
                group(&wrapped_indent(double, &soft_line_break())).with_group_id(Some(id)),
                comments,
                if_group_breaks(&wrapped_indent(double, &after_break)).with_group_id(Some(id)),
                if_group_fits_on_line(&after).with_group_id(Some(id)),
            ]
        );
    })
}

/// Format comments before a token, preserving their source gaps. After a
/// line comment, the token starts the next line.
pub fn format_comment_slice_before_token(comments: &[Comment], f: &mut JavaFormatter<'_, '_>) {
    format_comment_slice_with_postfix(comments, None, f);
}

/// Keep a block after a moved postfix operator on its own line.
pub fn format_comment_slice_with_postfix(
    comments: &[Comment],
    postfix_end: Option<u32>,
    f: &mut JavaFormatter<'_, '_>,
) {
    let mut line_already_written = false;
    for (index, &comment) in comments.iter().enumerate() {
        f.context_mut().comments_mut().increment_printed_count(&comment);
        let after_postfix = comment.is_block()
            && postfix_end.is_some_and(|end| {
                comment.span.start >= end && index > 0 && comments[index - 1].span.end <= end
            });
        let lines = f.lines_before(comment.span).max(usize::from(after_postfix));
        let next = comments.get(index + 1).copied();
        if comment.is_line() && lines == 0 && !line_already_written {
            line_suffix(&format_once(|f| {
                space().fmt(f);
                format_comment_text(comment).fmt(f);
                format_comment_trailing_whitespace(comment, next, f);
            }))
            .fmt(f);
            hard_line_break().fmt(f);
        } else {
            if !line_already_written {
                if lines > 0 {
                    hard_line_break().fmt(f);
                } else {
                    let nestle = index > 0
                        && should_nestle_adjacent_comments(comments[index - 1], comment, f);
                    maybe_space(!nestle).fmt(f);
                }
            }
            format_comment_text(comment).fmt(f);
            if comment.is_line() {
                format_comment_line_end(comment, next, hard_line_break(), f);
            }
        }
        line_already_written = comment.is_line();
    }
}

/// Print the comments between `from` and punctuation ending before `upto`
/// in place, up to the last documentation comment. Behind a `;`, `,`, `:`,
/// `<`, or `(`, the comment would document a declaration that follows. A `///`
/// comment ends its line, so the punctuation starts the next whenever the last
/// comment printed is one, even one the code before `from` printed, with or
/// without a space before it. Returns where the printed comments end.
pub fn format_documentation_comments_before(
    from: u32,
    upto: u32,
    f: &mut JavaFormatter<'_, '_>,
) -> u32 {
    let comments = f.comments().documentation_comment_run(from, upto);
    format_comment_slice_before_token(comments, f);
    if f.comments().printed_comments().last().is_some_and(|comment| {
        comment.is_line() && comment.is_documentation() && comment.span.end <= upto
    }) {
        line_suffix_boundary().fmt(f);
    }
    comments.last().map_or(from, |comment| comment.span.end)
}

/// Print a line comment on the line of the opening bracket just printed,
/// before `pos`, as trailing the bracket, so it keeps that line. Returns whether
/// there was one: the brackets then break, with the closing one on a line of
/// its own.
pub fn format_opening_bracket_comment(pos: u32, f: &mut JavaFormatter<'_, '_>) -> bool {
    let comments = f.comments().opening_bracket_line_comment(pos);
    format_trailing_comments_impl(comments, TrailingRun::Trailing, f);
    if let Some(&comment) = comments.first() {
        format_blank_line_after_bracket_comment(comment, f);
    }
    !comments.is_empty()
}

/// After `comment`, a line comment kept on the line of the opening bracket
/// before it, keep one blank line where the source has one between it and the
/// next comment, with no token between them, as between the comments of a run.
pub fn format_blank_line_after_bracket_comment(comment: Comment, f: &mut JavaFormatter<'_, '_>) {
    let comments = f.comments();
    if comments.unprinted_comments().first().is_some_and(|next| {
        comments.token_start_after(comment.span.end) > next.span.start
            && f.lines_before(next.span) > 1
    }) {
        empty_line().fmt(f);
    }
}

/// Print the first `count` pending comments, the line that a line comment
/// moved behind the code before them cannot take, starting a new line.
/// Returns where they end.
pub fn format_line_after_moved_comment(count: usize, f: &mut JavaFormatter<'_, '_>) -> u32 {
    let comments = &f.comments().unprinted_comments()[..count];
    format_trailing_comments_impl(comments, TrailingRun::AfterLineComment, f);
    comments[count - 1].span.end
}

/// End `comment`'s line with `line`, with `next` printed after it.
fn format_comment_line_end(
    comment: Comment,
    next: Option<Comment>,
    line: Line,
    f: &mut JavaFormatter<'_, '_>,
) {
    format_comment_trailing_whitespace(comment, next, f);
    line.fmt(f);
}

/// Trailing spaces make a Markdown hard break when another line of the `///`
/// comment follows, and are code text on its last line when that is code.
fn format_comment_trailing_whitespace(
    comment: Comment,
    next: Option<Comment>,
    f: &mut JavaFormatter<'_, '_>,
) {
    let whitespace = trailing_whitespace(f.source_text().text_for(&comment.span));
    let comments = f.comments();
    if !whitespace.is_empty()
        && (next.is_some_and(|next| comments.is_next_markdown_line(comment, next))
            || comments.ends_markdown_code(comment))
    {
        text(whitespace).fmt(f);
    }
}

pub fn trailing_whitespace(text: &str) -> &str {
    &text[text.trim_end_matches([' ', '\t']).len()..]
}

struct FormatCommentText(Comment);

/// Writes `comment` and leaves its line open.
const fn format_comment_text(comment: Comment) -> FormatCommentText {
    FormatCommentText(comment)
}

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatCommentText {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let comment = self.0;
        if comment.is_block() {
            // A pending line comment ends its line before a block comment starts.
            line_suffix_boundary().fmt(f);
        }
        f.write_element(FormatElement::Tag(Tag::StartLabelled(LabelId::of(JavaLabels::Comment))));
        if let Some(options) = javadoc_options(comment, f) {
            format_javadoc_comment(comment, options, f);
        } else {
            let content = f.source_text().text_for(&comment.span);
            if comment.is_multiline_block() {
                let content = spell_line_breaks(content, f);
                // Line up the stars under the first one, wherever the comment
                // starts. Any other comment's later lines stay as written.
                if is_alignable_comment(content) {
                    let line_ending = f.options().line_ending;
                    let lines = format_once(|f| {
                        for (index, line) in split_lines(content).enumerate() {
                            let line = if index == 0 {
                                line.trim_end_matches([' ', '\t'])
                            } else {
                                write!(f, [hard_line_break(), text(" ")]);
                                line.trim_matches([' ', '\t'])
                            };
                            text(line).fmt(f);
                            if merges_with_line_break_after(line, line_ending) {
                                text(" ").fmt(f);
                            }
                        }
                    });
                    align_to_column(&lines).fmt(f);
                } else {
                    let normalized = normalize_newlines_in(content, f.allocator());
                    text(normalized).fmt(f);
                    // Line breaks written as `\u000a` escapes break the group
                    // as written ones do.
                    if !contains_line_terminator(content) {
                        expand_parent().fmt(f);
                    }
                }
            } else {
                text(content.trim_end_matches([' ', '\t'])).fmt(f);
            }
        }
        f.write_element(FormatElement::Tag(Tag::EndLabelled));
    }
}

/// `content` spelling each of its line breaks once printed (JLS §3.4). A line
/// break that a line terminator and a Unicode escape spell together, such as
/// `\r` before `\u000a`, is written as its escape alone, and a space keeps
/// apart two line breaks that would otherwise print as one.
fn spell_line_breaks<'a>(content: &'a str, f: &JavaFormatter<'_, 'a>) -> &'a str {
    let line_ending = f.options().line_ending;
    let mut spelled = String::new();
    let mut last_end = 0;
    let mut end = 0;
    // A line whose line break its escaped `\r` spells alone, which then ends
    // the text before the next line break.
    let mut joined_line = None;
    for line in split_lines_with_endings(content) {
        let line_text = line.trim_end_matches(['\r', '\n']);
        let start = end + line_text.len();
        end += line.len();
        let before = joined_line.take().filter(|_| line_text.is_empty()).unwrap_or(line_text);
        // An escaped `\n` after the line break may follow a `\r` it takes.
        let after = &content[end..];
        let printed_after = after
            .strip_prefix('\r')
            .filter(|rest| starts_with_escaped_line_feed(rest))
            .unwrap_or(after);
        let (space_before, terminator, space_after) = match &line[line_text.len()..] {
            "" => break,
            "\n" if ends_with_escaped_carriage_return(line_text) => {
                let separate = starts_with_escaped_line_feed(printed_after);
                if !separate {
                    joined_line = Some(line_text);
                }
                (separate, "", false)
            }
            "\r" if starts_with_escaped_line_feed(after) => {
                (ends_with_escaped_carriage_return(before), "", false)
            }
            terminator => (
                merges_with_line_break_after(before, line_ending),
                terminator,
                merges_with_line_break_before(printed_after, line_ending),
            ),
        };
        if space_before || terminator.is_empty() || space_after {
            spelled.push_str(&content[last_end..start]);
            spelled.push_str(if space_before { " " } else { "" });
            spelled.push_str(terminator);
            spelled.push_str(if space_after { " " } else { "" });
            last_end = end;
        }
    }
    if last_end == 0 {
        return content;
    }
    spelled.push_str(&content[last_end..]);
    f.allocator().alloc_str(&spelled)
}

/// A comment a printer selected, marked printed and written in place: a line
/// comment ends its line.
#[must_use = "formatted comments must be written to the formatter"]
#[derive(Clone, Copy, Debug)]
pub struct FormatCommentBeforeContent(Comment);

impl FormatCommentBeforeContent {
    pub const fn new(comment: Comment) -> Self {
        Self(comment)
    }
}

impl<'a> Format<'a, crate::JavaFormatContext<'a>> for FormatCommentBeforeContent {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        f.context_mut().comments_mut().increment_printed_count(&self.0);
        format_comment_text(self.0).fmt(f);
        if self.0.is_line() {
            hard_line_break().fmt(f);
        }
    }
}

/// Whether a block comment has later physical lines and each starts with `*`.
/// An escaped line break starts no physical line.
fn is_alignable_comment(text: &str) -> bool {
    let mut lines = split_lines(text).skip(1).peekable();
    lines.peek().is_some()
        && lines.all(|line| line.trim_start_matches([' ', '\t']).starts_with('*'))
}

/// A multi-line block comment that [`is_alignable_comment`] as printed.
pub fn is_alignable_block_comment(comment: Comment, f: &JavaFormatter<'_, '_>) -> bool {
    comment.is_multiline_block()
        && is_alignable_comment(spell_line_breaks(f.source_text().text_for(&comment.span), f))
}
