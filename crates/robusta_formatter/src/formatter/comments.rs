// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/formatter/comments.rs

//! Comment queries for the formatter.
//!
//! Comments are not attached to AST nodes. Each node asks this table for its
//! comments by source position while it prints, and every comment prints
//! once, in source order.
//!
//! ## The cursor
//!
//! `printed_count` divides the table into printed and pending comments. The
//! cursor-based queries read only the pending ones, and printing a comment
//! advances the cursor ([`Comments::increment_printed_count`]). `view_limit`
//! hides the pending comments from a position on, so that a node can print
//! without its trailing comments ([`Comments::limit_comments_up_to`]).
//!
//! ## Leading, trailing and dangling comments
//!
//! - Leading: before a node prints, the pending comments ending at or before
//!   its start are its own, since everything before them has printed
//!   ([`Comments::comments_before`]).
//! - Trailing: after a node prints, [`Comments::get_trailing_comments`]
//!   decides which pending comments stay with it and which lead the next
//!   sibling.
//!   ```java
//!   int a = 1, // trails `a`
//!       b = 2;
//!   ```
//! - Dangling: an empty container prints the pending comments before its
//!   end, as in `{ /* empty */ }` or `f(/* none */)`.
//!
//! ## When the cursor is the wrong oracle
//!
//! The cursor answers what is left to print, so its answer changes as
//! printing proceeds. A layout decision asked more than once for the same
//! node, as when grouped call arguments format the grouped lambda again, or
//! asked after the node's leading comments printed, must ask the
//! position-based queries instead. They read every comment and depend only on
//! the source.
//!
//! ## Lexical scans
//!
//! Some queries scan the source between comments for a token (`)`, `;`, a
//! keyword's first byte), skipping comment text by span. They are lexical,
//! not syntactic: the scanned range must hold only trivia and tokens that
//! cannot contain the character, or a match inside a string literal would
//! count. Any character may be written as a Unicode escape (JLS §3.3), so the
//! scans read `\u0029` as `)`.

use robusta_allocator::{Allocator, Vec as ArenaVec};
use robusta_ast::Comment;
use robusta_formatter_core::SourceText;
use robusta_javadoc::{Javadoc, JavadocKind};
use robusta_span::Span;
use robusta_syntax::{identifier::is_horizontal_whitespace, unicode_escape};

use crate::formatter::javadoc::{DeclaredParameters, JavadocDeclarations, ends_in_code};
use crate::source_text::{self, SourceTextExt as _};

#[derive(Clone, Copy)]
struct MovedComment {
    /// Where the code the comment moved behind ends.
    end: u32,
    /// Where the line the comment rides continues: `end`, the end of a
    /// dropped separator that the code replaces, or the end of the code before
    /// the `;` ending at `end`.
    line_end: u32,
    comment: Comment,
    /// Whether the run is still pending for the outermost node ending at `end`.
    pending: bool,
}

pub struct Comments<'a, 'c> {
    source: SourceText<'a>,
    /// The lexer's table, with each rewritable `///` run as one comment.
    inner: &'c [Comment],
    printed_count: usize,
    view_limit: usize,
    moved_comment: Option<MovedComment>,
    declarations: JavadocDeclarations<'c>,
}

// Construction and the printed cursor / view state
impl<'a, 'c> Comments<'a, 'c> {
    pub(crate) fn new(source: SourceText<'a>, comments: &'c [Comment]) -> Self {
        Self {
            source,
            inner: comments,
            printed_count: 0,
            view_limit: comments.len(),
            moved_comment: None,
            declarations: JavadocDeclarations::default(),
        }
    }

    /// Supply the declarations that decide whether a comment is Javadoc;
    /// without them every comment stays ordinary.
    pub(crate) fn with_declarations(mut self, declarations: JavadocDeclarations<'c>) -> Self {
        self.declarations = declarations;
        self
    }

    /// Make each `///` run that may be rewritten one comment, so it prints
    /// whole.
    pub(crate) fn with_markdown_javadoc_runs(mut self, allocator: &'c Allocator) -> Self {
        let mut grouped = Vec::with_capacity(self.inner.len());
        let mut rest = self.inner;
        while let Some(&first) = rest.first() {
            let (span, consumed) = self
                .rewritable_markdown_javadoc(rest)
                .map_or((first.span, 1), |(document, consumed)| (document.span(), consumed));
            grouped.push(Comment { span, ..first });
            rest = &rest[consumed..];
        }
        if grouped.len() < self.inner.len() {
            self.inner = ArenaVec::from_iter_in(grouped, &allocator).into_arena_slice();
            self.view_limit = self.inner.len();
        }
        self
    }

    /// The comments not yet printed, in source order.
    pub(crate) fn unprinted_comments(&self) -> &'c [Comment] {
        &self.inner[self.printed_count..self.view_limit]
    }

    /// The comments already printed, in source order.
    pub(crate) fn printed_comments(&self) -> &'c [Comment] {
        &self.inner[..self.printed_count]
    }

    /// The span of the first comment not yet printed.
    pub(crate) fn first_unprinted_span(&self) -> Option<Span> {
        self.unprinted_comments().first().map(|comment| comment.span)
    }

    /// Mark `comment`, the first unprinted one, as printed.
    pub(crate) fn increment_printed_count(&mut self, comment: &Comment) {
        debug_assert_eq!(
            self.first_unprinted_span(),
            Some(comment.span),
            "the printed comment must be the first unprinted one"
        );
        self.printed_count += 1;
    }

    pub(crate) fn limit_comments_up_to(&mut self, end: u32) -> usize {
        let previous = self.view_limit;
        let pending = self.unprinted_comments();
        self.view_limit =
            self.printed_count + pending.partition_point(|comment| comment.span.start < end);
        previous
    }

    pub(crate) fn restore_view_limit(&mut self, previous: usize) {
        self.view_limit = previous;
    }
}

// Cursor-based queries: the pending comments, for printing
impl<'c> Comments<'_, 'c> {
    /// The unprinted comments that end at or before `pos`.
    pub(crate) fn comments_before(&self, pos: u32) -> &'c [Comment] {
        let comments = self.unprinted_comments();
        &comments[..comments.iter().take_while(|comment| comment.span.end <= pos).count()]
    }

    /// The leading run of pending comments before `pos` that start their line.
    pub(crate) fn own_line_comments_before(&self, pos: u32) -> &'c [Comment] {
        let comments = self.comments_before(pos);
        let count = comments.iter().take_while(|comment| comment.preceded_by_newline()).count();
        &comments[..count]
    }

    /// The first pending comment before `pos` when it is a line comment on the
    /// line of an opening bracket printed before it: one right after it, or
    /// one that trailed the code before a `(` and moved after. Otherwise empty.
    pub(crate) fn opening_bracket_line_comment(&self, pos: u32) -> &'c [Comment] {
        let comments = self.comments_before(pos);
        match comments.first() {
            Some(comment) if comment.is_line() && !comment.preceded_by_newline() => &comments[..1],
            _ => &[],
        }
    }

    /// Pending comments that end at or after `pos`.
    pub(crate) fn comments_after(&self, pos: u32) -> &'c [Comment] {
        let comments = self.unprinted_comments();
        &comments[comments.partition_point(|comment| comment.span.end < pos)..]
    }

    /// Pending comments between `start` and `end`, including one ending
    /// exactly at `start`.
    pub(crate) fn comments_in_range(&self, start: u32, end: u32) -> &'c [Comment] {
        let comments = self.comments_after(start);
        let end_index = comments.iter().take_while(|comment| comment.span.end <= end).count();
        &comments[..end_index]
    }

    /// The pending comments from `pos` on its line, up to the first that ends
    /// the line, or none when no comment does.
    pub(crate) fn end_of_line_comments_after(&self, pos: u32) -> &'c [Comment] {
        let run = self.same_line_comments_after(pos);
        if run.last().is_some_and(|comment| comment.is_line() || comment.followed_by_newline()) {
            run
        } else {
            &[]
        }
    }

    /// The pending comments from `pos` on its line, up to the first that ends
    /// the line, or else up to the code after them.
    pub(crate) fn same_line_comments_after(&self, mut pos: u32) -> &'c [Comment] {
        let comments = self.comments_after(pos);
        let mut count = 0;
        for &comment in comments {
            if !self.source.all_characters_match(pos, comment.span.start, is_end_of_line_gap_byte) {
                break;
            }
            count += 1;
            if comment.is_line() || comment.followed_by_newline() {
                break;
            }
            pos = comment.span.end;
        }
        &comments[..count]
    }

    /// The pending comments after `start` and before the first `character`
    /// outside a comment. None while a comment before `start` is pending,
    /// since that one prints first.
    pub(crate) fn comments_before_character(&self, start: u32, character: u8) -> &'c [Comment] {
        let comments = self.unprinted_comments();
        &comments[..self.count_before_character(comments, start, character)]
    }

    /// How many of `comments` come before the first `character` after `start`,
    /// skipping the text of every comment, printed ones included.
    fn count_before_character(&self, comments: &[Comment], mut start: u32, character: u8) -> usize {
        let printed = self.printed_comments();
        for comment in &printed[printed.partition_point(|comment| comment.span.start < start)..] {
            let gap = self.source.slice_range(start, comment.span.start);
            if source_text::character_end(gap, character).is_some() {
                return 0;
            }
            start = comment.span.end;
        }
        comments
            .iter()
            .take_while(|comment| {
                let before = comment.span.start >= start
                    && source_text::character_end(
                        self.source.slice_range(start, comment.span.start),
                        character,
                    )
                    .is_none();
                start = comment.span.end;
                before
            })
            .count()
    }

    /// The trailing comments owned by one syntax node.
    ///
    /// Before a following sibling, same-line comments stay with the preceding
    /// node and own-line comments remain available to the sibling's leading pass.
    ///
    /// `following_span_start` is the sibling's start, or `0` if none.
    /// `enclosing_span` bounds the comments returned.
    pub(crate) fn get_trailing_comments(
        &self,
        enclosing_span: Span,
        preceding_span: Span,
        following_span_start: u32,
    ) -> &'c [Comment] {
        let comments = self.unprinted_comments();
        let count = self.trailing_comment_count(
            comments,
            enclosing_span,
            preceding_span,
            following_span_start,
        );
        &comments[..count]
    }

    /// How many of `comments` [`Comments::get_trailing_comments`] gives the preceding node.
    pub(crate) fn trailing_comment_count(
        &self,
        comments: &[Comment],
        enclosing_span: Span,
        preceding_span: Span,
        following_span_start: u32,
    ) -> usize {
        if comments.is_empty() {
            return 0;
        }

        debug_assert!(
            comments.first().is_none_or(|comment| { comment.span.end > preceding_span.start })
        );

        if following_span_start == 0 {
            let comments = &comments[..comments
                .iter()
                .take_while(|comment| comment.span.end <= enclosing_span.end)
                .count()];

            // The enclosing node ends with the preceding node's `;`, like a
            // switch case: the comments before that `;` print after it,
            // outside an unbraced body's group.
            if enclosing_span.end == preceding_span.end {
                // The run may start on the code's line or a later one.
                for (index, comment) in comments.iter().enumerate() {
                    let mut position = comment.span.end;
                    let deferrable = comments[index + 1..].iter().all(|next| {
                        let gap =
                            self.source.all_characters_match(position, next.span.start, |byte| {
                                byte.is_ascii_whitespace()
                            });
                        position = next.span.end;
                        gap
                    });
                    if !deferrable {
                        continue;
                    }
                    let gap = self.source.slice_range(position, preceding_span.end);
                    let start =
                        unicode_escape::skip_whitespace(gap, 0, |byte| byte.is_ascii_whitespace());
                    let terminator = &gap[start as usize..];
                    if unicode_escape::SourceBytes::new(terminator)
                        .next_with_escapes(|byte| byte == b';')
                        == Some((b';', terminator.len()))
                    {
                        return index;
                    }
                }
                return comments.len();
            }

            let mut start = preceding_span.end;
            for (index, comment) in comments.iter().enumerate() {
                // A comment inside the preceding node trails it too.
                if start > comment.span.start {
                    continue;
                }
                if !self.source.all_characters_match(start, comment.span.start, |byte| {
                    byte.is_ascii_whitespace() || matches!(byte, b')' | b',' | b';')
                }) {
                    return index;
                }
                start = comment.span.end;
            }
            return comments.len();
        }

        let mut comment_index = 0;
        // The following node starts at or after the enclosing end (spans are
        // half-open), so every comment inside the enclosing node is trailing.
        let following_is_outside = following_span_start >= enclosing_span.end;

        while let Some(comment) = comments.get(comment_index) {
            if comment.span.end > following_span_start || comment.span.end > enclosing_span.end {
                break;
            }

            if !following_is_outside {
                // Own-line comments lead the following node.
                if comment.preceded_by_newline() {
                    break;
                }
                // End-of-line comments always trail the preceding node. One
                // still inside it, left for after its `;`, takes the comments
                // on that `;`'s line along.
                if comment.followed_by_newline() && comment.span.start >= preceding_span.end {
                    return comment_index + 1;
                }
            }

            comment_index += 1;
        }

        // The comments followed only by whitespace or `(` up to the following
        // node lead it.
        let mut gap_end = following_span_start;
        for (index, comment) in comments[..comment_index].iter().enumerate().rev() {
            if self.source.all_characters_match(comment.span.end, gap_end, |byte| {
                byte.is_ascii_whitespace() || byte == b'('
            }) {
                gap_end = comment.span.start;
            } else {
                return index + 1;
            }
        }
        0
    }

    /// The pending comments from `from` to `upto` up to the last
    /// documentation comment, and past the comments on its line when the run
    /// reaches a line after `from`. A break before code among them, such as
    /// the trailing `,` that an enum's `;` replaces, does not count, since that
    /// code does not print there.
    pub(crate) fn documentation_comment_run(&self, from: u32, upto: u32) -> &'c [Comment] {
        let comments = self.unprinted_comments();
        &comments[..self.documentation_run_len(comments, from, upto)]
    }

    fn documentation_run_len(&self, comments: &[Comment], from: u32, upto: u32) -> usize {
        let run = comments
            .iter()
            .take_while(|comment| comment.span.start >= from && comment.span.end <= upto)
            .count();
        let Some(last) = comments[..run].iter().rposition(Comment::is_documentation) else {
            return 0;
        };
        let mut count = last + 1;
        if self
            .all_comments_in_range(from, comments[last].span.end)
            .any(|comment| comment.preceded_by_newline() || comment.is_multiline_block())
        {
            while count < run
                && !self.source.contains_newline_between(
                    comments[count - 1].span.end,
                    comments[count].span.start,
                )
            {
                count += 1;
            }
        }
        count
    }

    /// Whether a pending comment lies within `span`.
    pub(crate) fn has_comment_in_span(&self, span: Span) -> bool {
        self.comments_before(span.end).iter().any(|comment| comment.span.end > span.start)
    }

    /// Whether an unprinted comment ends at or before `start`.
    pub(crate) fn has_comment_before(&self, start: u32) -> bool {
        !self.comments_before(start).is_empty()
    }

    /// Whether a pending comment before `start` ends its line.
    pub(crate) fn has_leading_own_line_comment(&self, start: u32) -> bool {
        self.comments_before(start).iter().any(Comment::followed_by_newline)
    }

    /// Whether the pending comments before `start` take lines of their own: the first starts a line,
    /// and one of them ends its line. Those on the line of the code they lead belong to that line.
    pub(crate) fn lead_on_own_line(&self, start: u32) -> bool {
        self.comments_before(start).first().is_some_and(Comment::preceded_by_newline)
            && self.has_leading_own_line_comment(start)
    }

    /// The last printed comment when it is a line comment starting at or after `pos`:
    /// a pending `line_suffix` the printer flushes at the next line break.
    pub(crate) fn printed_line_comment_after(&self, pos: u32) -> Option<Comment> {
        self.printed_comments()
            .last()
            .copied()
            .filter(|comment| comment.is_line() && comment.span.start >= pos)
    }

    /// The `///` comment printed last, when the next pending comment is another
    /// line of it.
    pub(crate) fn continued_markdown_line(&self) -> Option<Comment> {
        let next = self.printed_count;
        (next > 0
            && next < self.view_limit
            && self.is_next_markdown_line(self.inner[next - 1], self.inner[next]))
        .then(|| self.inner[next - 1])
    }

    /// Whether no pending comment leads, sits in, or trails the node at `span`,
    /// so its generated `fmt` can skip every comment query.
    #[inline]
    pub(crate) fn is_quiet(
        &self,
        span: Span,
        enclosing_span: impl Fn() -> Span,
        following_span_start: u32,
    ) -> bool {
        let quiet = self
            .unprinted_comments()
            .first()
            .is_none_or(|next| next.span.end > span.end && next.span.end > enclosing_span().end);
        debug_assert!(
            !quiet
                || (self.comments_before(span.start).is_empty()
                    && self
                        .get_trailing_comments(enclosing_span(), span, following_span_start)
                        .is_empty()),
            "a quiet node at {span:?} has comments to format"
        );
        quiet
    }
}

// Position-based queries: every comment, for layout decisions
impl<'c> Comments<'_, 'c> {
    /// Every comment contained in `[start, end]`.
    pub(crate) fn all_comments_in_range(
        &self,
        start: u32,
        end: u32,
    ) -> impl Iterator<Item = &'c Comment> + Clone {
        let first = self.inner.partition_point(|comment| comment.span.start < start);
        self.inner[first..].iter().take_while(move |comment| comment.span.end <= end)
    }

    /// Whether any comment is contained in `[start, end]`.
    pub(crate) fn has_any_comment_in_range(&self, start: u32, end: u32) -> bool {
        self.all_comments_in_range(start, end).next().is_some()
    }

    /// A line comment or an own-line comment before the token after `start`.
    /// Printed comments count toward the opener's layout too.
    pub(crate) fn comment_ends_line_before_opener(&self, start: u32) -> bool {
        self.all_comments_in_range(start, self.token_start_after(start))
            .any(|comment| comment.is_line() || comment.preceded_by_newline())
    }

    /// The start of the code at `pos` with the comments that lead it on its line.
    pub(crate) fn start_with_comments_on_line(&self, pos: u32) -> u32 {
        self.inner[..self.inner.partition_point(|comment| comment.span.end <= pos)]
            .iter()
            .rev()
            .take_while(|comment| {
                !comment.is_multiline_block()
                    && !comment.followed_by_newline()
                    && self.token_start_after(comment.span.end) == pos
            })
            .last()
            .map_or(pos, |comment| comment.span.start)
    }

    /// Every comment that starts at or after `pos`.
    fn all_comments_from(&self, pos: u32) -> &'c [Comment] {
        &self.inner[self.inner.partition_point(|comment| comment.span.start < pos)..]
    }

    /// The comments right after the code ending at `end` on its line that trail
    /// it: none when code other than a closing `}` follows them, which they
    /// lead instead. Code moved in front of a line comment would bring them
    /// onto its line.
    pub(crate) fn comments_trailing_on_line_after(&self, end: u32) -> &'c [Comment] {
        let run = self.source.comments_on_line_after(self.all_comments_from(end), end);
        let Some(last) = run.last() else {
            return run;
        };
        if last.is_line() || last.followed_by_newline() {
            return run;
        }
        let bytes = self.source.as_str().as_bytes();
        let next = self.token_start_after(last.span.end) as usize;
        let closes = bytes.get(next) == Some(&b'}')
            || unicode_escape::unicode_escape(bytes, next).is_some_and(|(value, _)| value == 0x7D);
        if closes { run } else { &[] }
    }

    /// The `//` comment that the rest of a header's line would bring behind the
    /// line comment `comment`. That line ends after the `{` ending at
    /// `brace_end`, or else at `end`, and the comment after it counts when it
    /// stays on the line. A comment that starts a line ends the search.
    pub(crate) fn line_comment_after_on_line(
        &self,
        comment: &Comment,
        brace_end: Option<u32>,
        end: u32,
    ) -> Option<&'c Comment> {
        let line_end = brace_end.unwrap_or(end);
        if let Some(next) = self
            .all_comments_in_range(comment.span.end, line_end)
            .find(|comment| comment.is_line() || comment.preceded_by_newline())
        {
            return (!next.preceded_by_newline()).then_some(next);
        }
        let next = self.comments_trailing_on_line_after(line_end).first()?;
        let stays = if brace_end.is_some() {
            self.line_comment_stays_after_brace(next)
        } else {
            next.is_line()
        };
        stays.then_some(next)
    }

    /// Position just past the first `character` at or after `start` outside a
    /// comment (a lexical scan, see the module doc). The grammar guarantees
    /// `character` occurs there at every call site.
    pub(crate) fn position_after_character(&self, start: u32, character: u8) -> u32 {
        let source_end = u32::try_from(self.source.len()).unwrap();
        let first = self.inner.partition_point(|comment| comment.span.end <= start);
        let mut from = start;
        for bound in
            self.inner[first..].iter().map(|comment| comment.span).chain([Span::empty(source_end)])
        {
            // A comment ending exactly at `from` lies before the range.
            if bound.start < from {
                continue;
            }
            if let Some(end) =
                source_text::character_end(self.source.slice_range(from, bound.start), character)
            {
                return from + u32::try_from(end).unwrap();
            }
            from = bound.end;
        }
        unreachable!("the caller guarantees the character occurs outside a comment")
    }

    /// Where the first token at or after `from` starts, past whitespace and
    /// comments.
    ///
    /// The AST keeps no node for the operand after a member separator, such as
    /// `this` in `Outer.this`, and the trailing pass reads the gap up to it.
    pub(crate) fn token_start_after(&self, from: u32) -> u32 {
        let mut position = self.skip_whitespace(from, |byte| byte.is_ascii_whitespace());
        let first = self.inner.partition_point(|comment| comment.span.start < from);
        for comment in &self.inner[first..] {
            if comment.span.start != position {
                break;
            }
            position = self.skip_whitespace(comment.span.end, |byte| byte.is_ascii_whitespace());
        }
        position
    }

    fn skip_whitespace(&self, position: u32, is_whitespace: impl Fn(u8) -> bool) -> u32 {
        unicode_escape::skip_whitespace(self.source.as_str(), position, is_whitespace)
    }
}

// Classification of a single comment (no cursor involved)
impl<'a> Comments<'a, '_> {
    /// Whether formatter policy may rewrite `comment` as Javadoc: it documents
    /// a declaration with literal delimiters and markup.
    pub(crate) fn should_format_javadoc(&self, comment: Comment) -> bool {
        Javadoc::from_comment(self.source.as_str(), &comment)
            .is_some_and(|document| self.is_rewritable(document))
    }

    /// Whether formatter policy may rewrite `document`.
    pub(crate) fn is_rewritable(&self, document: Javadoc<'_>) -> bool {
        // The compact `/**/` shares its star between delimiters, so it is kept as written.
        document.text() != "/**/"
            && document.has_literal_delimiters()
            && document.has_literal_markup()
            && self.declarations.is_attached(document)
    }

    /// The Markdown Javadoc run beginning at the front of `comments`, if it
    /// may be rewritten.
    fn rewritable_markdown_javadoc(&self, comments: &[Comment]) -> Option<(Javadoc<'a>, usize)> {
        Javadoc::from_comments(self.source.as_str(), comments).filter(|(document, _)| {
            document.kind() == JavadocKind::Markdown && self.is_rewritable(*document)
        })
    }

    /// The names `document`'s `@param` tags may document.
    pub(crate) fn declared_parameters(
        &self,
        document: Javadoc<'_>,
    ) -> Option<DeclaredParameters<'_>> {
        self.declarations.parameters(document)
    }

    /// Whether `next` is the line after `comment` in one `///` comment.
    pub(crate) fn is_next_markdown_line(&self, comment: Comment, next: Comment) -> bool {
        Javadoc::from_comments(self.source.as_str(), &[comment, next])
            .is_some_and(|(_, consumed)| consumed == 2)
    }

    /// Whether `comment` is the last line of a `///` comment printed as written
    /// and that line is Markdown code.
    pub(crate) fn ends_markdown_code(&self, comment: Comment) -> bool {
        let end = self.inner.partition_point(|line| line.span.start <= comment.span.start);
        if end == 0 || self.inner[end - 1] != comment {
            return false;
        }
        let mut start = end - 1;
        while start > 0 && self.is_next_markdown_line(self.inner[start - 1], self.inner[start]) {
            start -= 1;
        }
        Javadoc::from_comments(self.source.as_str(), &self.inner[start..end])
            .is_some_and(|(document, _)| !self.is_rewritable(document) && ends_in_code(document))
    }

    /// Whether `comment`, the first after a `{`, stays on the `{`'s line: a line
    /// comment that does not start a line, other than a `///` comment that a
    /// blank line ends, which stays on a line of its own, where the blank line
    /// keeps it apart from a `///` comment after it.
    pub(crate) fn line_comment_stays_after_brace(&self, comment: &Comment) -> bool {
        comment.is_line()
            && !comment.preceded_by_newline()
            && !(comment.is_documentation()
                && self.source.lines_after_skipping_terminators(comment.span.end, None) > 1)
    }
}

// Moved comment state (cursor-based)
impl<'c> Comments<'_, 'c> {
    /// Record that a line comment moved behind the code ending at `end`: the
    /// `;` that ends a statement or declaration, or a brace of a constructor's
    /// body. The comments after `line_end` on its line follow the comment.
    pub(crate) fn mark_line_comment_moved_behind(
        &mut self,
        end: u32,
        line_end: u32,
        comment: &Comment,
    ) {
        self.moved_comment =
            Some(MovedComment { end, line_end, comment: *comment, pending: false });
    }

    /// Defer comments moved behind `end` to the outermost node ending there.
    pub(crate) fn mark_comment_pending_behind(
        &mut self,
        end: u32,
        line_end: u32,
        comment: &Comment,
    ) {
        self.moved_comment = Some(MovedComment { end, line_end, comment: *comment, pending: true });
    }

    /// Whether the comments moved behind `end` are still pending.
    pub(crate) fn moved_comment_pending(&self, end: u32) -> bool {
        self.moved_comment_behind(end).is_some_and(|moved| moved.pending)
    }

    /// Records that the outermost node handled the deferred run.
    pub(crate) fn mark_moved_comment_taken(&mut self) {
        if let Some(moved) = &mut self.moved_comment {
            moved.pending = false;
        }
    }

    pub(crate) fn moved_line_comment_at(&self, end: u32) -> Option<Comment> {
        self.moved_comment_at(end).filter(Comment::is_line)
    }

    pub(crate) fn moved_comment_at(&self, end: u32) -> Option<Comment> {
        self.moved_comment_behind(end).map(|it| it.comment)
    }

    fn moved_comment_behind(&self, end: u32) -> Option<MovedComment> {
        self.moved_comment.filter(|it| it.end == end)
    }

    pub(crate) fn moved_block_before_semicolon(&self, end: u32) -> bool {
        self.moved_comment_behind(end)
            .is_some_and(|moved| moved.comment.is_block() && moved.line_end < end)
    }

    /// A block after the postfix operator keeps a separate line from the
    /// block brought from before it when both move behind the semicolon.
    pub(crate) fn starts_after_moved_block(&self, previous: Comment, comment: Comment) -> bool {
        comment.is_block()
            && self.moved_comment.is_some_and(|moved| {
                moved.comment.is_block()
                    && moved.comment.span.start <= previous.span.start
                    && previous.span.end <= moved.line_end
                    && comment.span.start >= moved.line_end
                    && comment.span.end <= moved.end
            })
    }

    /// The pending comments before `end` that follow the line comment moved
    /// behind it: those after a postfix operator moved in front of the
    /// comment, before the `;` that ends at `end`. They start lines of their
    /// own.
    pub(crate) fn comments_after_moved_comment_before(&self, end: u32) -> &'c [Comment] {
        let comments = self.comments_before(end);
        match self.moved_line_comment_at(end) {
            Some(moved) if !comments.contains(&moved) => comments,
            _ => &[],
        }
    }

    /// How many pending comments on the line of the line comment moved behind
    /// `end` start a line of their own, as [`Self::separated_line`] counts
    /// them.
    pub(crate) fn line_after_moved_comment(&self, end: u32) -> usize {
        self.moved_comment_behind(end)
            .filter(|it| it.comment.is_line())
            .map_or(0, |moved| Self::separated_line(self.moved_comment_line(moved)))
    }

    /// Whether the next pending comment should lead the code after `end`.
    pub(crate) fn code_follows_moved_comment(&self, end: u32) -> bool {
        self.moved_comment_behind(end).is_some_and(|moved| {
            if moved.comment.is_block() {
                return self.unprinted_comments().first() == Some(&moved.comment);
            }
            self.unprinted_comments().first().is_some_and(|next| next.span.start >= moved.line_end)
                && self.moved_comment_line(moved).is_empty()
        })
    }

    /// The pending comments on the line that `moved` rides from its
    /// `line_end`, past the `;` ending at its `end` where that is on the line.
    fn moved_comment_line(&self, moved: MovedComment) -> &'c [Comment] {
        let pending = self.unprinted_comments();
        let line = self.source.comments_on_line_after(pending, moved.line_end);
        let from = line.last().map_or(moved.line_end, |comment| comment.span.end);
        if from >= moved.end
            || !self.source.all_characters_match(from, moved.end, |byte| {
                is_horizontal_whitespace(byte) || byte == b';'
            })
        {
            return line;
        }
        let after = self.source.comments_on_line_after(&pending[line.len()..], moved.end);
        &pending[..line.len() + after.len()]
    }

    /// How many of `comments`, on the line of a moved line comment, start a
    /// line of their own because the comment cannot take them: one of them is
    /// a documentation comment, which would become part of it, or the first is
    /// a block comment, which starts the next line instead. Otherwise `0`.
    fn separated_line(comments: &[Comment]) -> usize {
        let separated = comments.first().is_some_and(Comment::is_block)
            || comments.iter().any(Comment::is_documentation);
        if separated { comments.len() } else { 0 }
    }
}

/// Whether `comment` stays on the line of an operator beside it: it neither
/// starts a line nor is a multi-line block ending one.
pub fn stays_on_operator_line(comment: &Comment) -> bool {
    !(comment.preceded_by_newline()
        || (comment.is_multiline_block() && comment.followed_by_newline()))
}

/// The bytes that may sit between a position and a comment still on its line
/// (`a = // c`, `case A: // c`, `x, // c`).
fn is_end_of_line_gap_byte(byte: u8) -> bool {
    is_horizontal_whitespace(byte) || matches!(byte, b'=' | b':' | b',')
}

#[cfg(test)]
mod tests {
    use robusta_ast::{CommentKind, CompilationUnit};

    use super::*;

    fn parse<'a>(allocator: &'a Allocator, source: &'a str) -> CompilationUnit<'a> {
        let parsed = robusta_parser::Source::from_str(source, allocator).parse();
        assert!(parsed.diagnostics.is_empty(), "{source:?}");
        parsed.unit
    }

    fn unit_comments<'a>(unit: &'a CompilationUnit<'a>) -> Comments<'a, 'a> {
        Comments::new(SourceText::new(unit.source_text), &unit.comments)
            .with_declarations(JavadocDeclarations::collect(unit))
    }

    fn block_comment(source: &str, text: &str) -> Comment {
        let start = source.find(text).expect("test comment exists");
        let end = start + text.len();
        let kind = if text.contains('\n') {
            CommentKind::MultiLineBlock
        } else {
            CommentKind::SingleLineBlock
        };
        Comment::new(u32::try_from(start).unwrap(), u32::try_from(end).unwrap(), kind)
    }

    #[test]
    fn nested_comment_limits_keep_the_outer_view() {
        let source = "/* a */ /* b */ /* c */ /* d */";
        let lexed = robusta_lexer::tokenize(source).comments;
        let mut comments = Comments::new(SourceText::new(source), &lexed);
        comments.increment_printed_count(&lexed[0]);

        let outer = comments.limit_comments_up_to(lexed[2].span.start);
        assert_eq!(comments.unprinted_comments(), &lexed[1..2]);

        let inner = comments.limit_comments_up_to(lexed[3].span.start);
        assert_eq!(comments.unprinted_comments(), &lexed[1..2]);
        comments.restore_view_limit(inner);
        assert_eq!(comments.unprinted_comments(), &lexed[1..2]);

        let before_cursor = comments.limit_comments_up_to(lexed[0].span.start);
        assert_eq!(comments.unprinted_comments(), []);
        comments.restore_view_limit(before_cursor);
        assert_eq!(comments.unprinted_comments(), &lexed[1..2]);

        comments.restore_view_limit(outer);
        assert_eq!(comments.unprinted_comments(), &lexed[1..]);
    }

    #[test]
    fn token_boundary_skips_escaped_whitespace_without_claiming_comments() {
        for whitespace in [
            " \t\r\n\u{c}",
            r"\u0020",
            r"\u0009",
            r"\u000a",
            r"\u000A",
            r"\u000c",
            r"\u000C",
            r"\u000d",
            r"\u000D",
            r"\uuu0020\uu0009",
        ] {
            let source = format!(r"a{whitespace}/* before */{whitespace}\u0028/* inside */)");
            let lexed = robusta_lexer::tokenize(&source);
            assert_eq!(lexed.errors.len(), 0);
            let comments = Comments::new(SourceText::new(&source), &lexed.comments);

            assert_eq!(
                comments.token_start_after(lexed.tokens[0].span.end),
                lexed.tokens[1].span.start
            );
            assert_eq!(comments.unprinted_comments().first().copied(), Some(lexed.comments[0]));
        }
    }

    #[test]
    fn position_after_character_skips_comments_and_reads_escapes() {
        for (source, end) in [
            ("a /* ) */ )", "a /* ) */ )"),
            ("a // )\n)", "a // )\n)"),
            (r"a /**/\u0029 b", r"a /**/\u0029"),
            ("a /* x */) )", "a /* x */)"),
        ] {
            let lexed = robusta_lexer::tokenize(source).comments;
            let comments = Comments::new(SourceText::new(source), &lexed);

            assert_eq!(
                comments.position_after_character(1, b')'),
                u32::try_from(end.len()).unwrap(),
                "{source:?}"
            );
        }
    }

    #[test]
    fn markdown_runs_keep_the_lexed_table_when_none_is_rewritten() {
        let allocator = Allocator::new();
        let source = "/* ordinary */";
        let lexed = [block_comment(source, source)];

        let comments =
            Comments::new(SourceText::new(source), &lexed).with_markdown_javadoc_runs(&allocator);
        assert!(std::ptr::eq(comments.unprinted_comments(), lexed.as_slice()));
    }

    #[test]
    fn markdown_runs_make_a_rewritable_run_one_comment() {
        let allocator = Allocator::new();
        let unit = parse(&allocator, "/// first\n/// second\nclass A {}");
        let comments = unit_comments(&unit).with_markdown_javadoc_runs(&allocator);

        let run = Comment { span: Span::new(0, 20), ..unit.comments[0] };
        assert_eq!(comments.unprinted_comments(), [run]);
    }

    #[test]
    fn markdown_runs_join_a_run_starting_after_code_only_when_it_is_rewritten() {
        let allocator = Allocator::new();
        let unit = parse(&allocator, "class A { int x = 1; /// foo\n/// bar\nint y = 2; }");
        let lexed = &unit.comments;

        let rewritten = unit_comments(&unit).with_markdown_javadoc_runs(&allocator);
        assert!(!rewritten.should_format_javadoc(lexed[1]));
        let run = Span::new(lexed[0].span.start, lexed[1].span.end);
        assert_eq!(rewritten.unprinted_comments(), [Comment { span: run, ..lexed[0] }]);

        let without_declarations = Comments::new(SourceText::new(unit.source_text), lexed)
            .with_markdown_javadoc_runs(&allocator);
        for separate in [unit_comments(&unit), without_declarations] {
            assert_eq!(separate.unprinted_comments(), lexed.as_slice());
        }
    }

    #[test]
    fn end_of_line_comments_cross_separators_up_to_the_comment_ending_the_line() {
        fn run(source: &str) -> Vec<&str> {
            let lexed = robusta_lexer::tokenize(source).comments;
            let comments = Comments::new(SourceText::new(source), &lexed);
            comments
                .end_of_line_comments_after(1)
                .iter()
                .map(|comment| comment.span.source_text(source))
                .collect()
        }

        assert_eq!(run("a = /* b */ // c\nd"), ["/* b */", "// c"]);
        assert_eq!(run("a: // b\nc"), ["// b"]);
        assert_eq!(run("a, /* b */\nc"), ["/* b */"]);
        assert_eq!(run("a /* b */ c // d\n"), Vec::<&str>::new());
        assert_eq!(run("a; // b\n"), Vec::<&str>::new());
    }

    #[test]
    fn structural_trailing_query_keeps_same_line_end_comments_with_the_previous_node() {
        let source = "a /* owner */\nb";
        let comments = robusta_lexer::tokenize(source).comments;
        let comment = comments[0];
        let comments = Comments::new(SourceText::new(source), &comments);

        assert_eq!(
            comments.get_trailing_comments(
                Span::new(0, u32::try_from(source.len()).unwrap()),
                Span::new(0, 1),
                u32::try_from(source.find('b').unwrap()).unwrap(),
            ),
            [comment]
        );
    }

    #[test]
    fn structural_trailing_query_leaves_own_line_comments_for_the_following_node() {
        let source = "a\n/* next */\nb";
        let comments = robusta_lexer::tokenize(source).comments;
        let comments = Comments::new(SourceText::new(source), &comments);

        assert_eq!(
            comments.get_trailing_comments(
                Span::new(0, u32::try_from(source.len()).unwrap()),
                Span::new(0, 1),
                u32::try_from(source.rfind('b').unwrap()).unwrap(),
            ),
            []
        );
    }

    #[test]
    fn structural_trailing_query_claims_comments_dangling_at_the_end_of_a_container() {
        let source = "{ a\n/* dangling */\n}";
        let comment = block_comment(source, "/* dangling */");
        let comments = [comment];
        let comments = Comments::new(SourceText::new(source), &comments);

        assert_eq!(
            comments.get_trailing_comments(
                Span::new(0, u32::try_from(source.len()).unwrap()),
                Span::new(2, 3),
                0,
            ),
            [comment]
        );
    }

    #[test]
    fn comments_before_character_stop_at_the_character() {
        for pipe in ["|", r"\uu007C"] {
            let source = format!("A /* a */\n/* b */ {pipe} /* c */ B");
            let lexed = [
                block_comment(&source, "/* a */"),
                block_comment(&source, "/* b */"),
                block_comment(&source, "/* c */"),
            ];
            let comments = Comments::new(SourceText::new(&source), &lexed);

            assert_eq!(comments.comments_before_character(1, b'|'), &lexed[..2], "{source:?}");
        }
    }

    #[test]
    fn comments_before_character_wait_for_a_pending_comment_before_the_start() {
        let source = "A /* a */ B /* b */ | C";
        let lexed = [block_comment(source, "/* a */"), block_comment(source, "/* b */")];
        let mut comments = Comments::new(SourceText::new(source), &lexed);
        let after_b = u32::try_from(source.find(" /* b").unwrap()).unwrap();

        assert_eq!(comments.comments_before_character(after_b, b'|'), []);
        comments.increment_printed_count(&lexed[0]);
        assert_eq!(comments.comments_before_character(after_b, b'|'), &lexed[1..]);
    }

    #[test]
    fn comments_before_character_skip_the_text_of_printed_comments() {
        for (source, printed, taken) in
            [("A /* | */ /* b */ | B", "/* | */", 1), ("A | /* a */ /* b */ B", "/* a */", 0)]
        {
            let comments = [block_comment(source, printed), block_comment(source, "/* b */")];
            let mut comments = Comments::new(SourceText::new(source), &comments);
            comments.increment_printed_count(&comments.unprinted_comments()[0]);

            assert_eq!(comments.comments_before_character(1, b'|').len(), taken, "{source:?}");
        }
    }

    #[test]
    fn javadoc_formatting_policy_rewrites_attached_comments_wherever_they_sit() {
        // `judged` is judged among the comments of `members`.
        let policy = |members: &str, judged: &str| {
            let allocator = Allocator::new();
            let source = format!("class A {{\n{members}\n}}");
            let unit = parse(&allocator, &source);
            let judged = *unit
                .comments
                .iter()
                .find(|comment| comment.span.source_text(unit.source_text) == judged)
                .expect("test comment exists");
            unit_comments(&unit).should_format_javadoc(judged)
        };
        let one_line = |members| policy(members, "/** one line */");

        assert!(policy("int x; /**\n * x\n */\nint y;", "/**\n * x\n */"));
        assert!(one_line("  /** one line */  \nint x;"));
        assert!(one_line("int x; /** one line */\nint y;"));
        assert!(one_line("  /** one line */ int x;"));
        assert!(one_line("int x; /* a */ /** one line */\nint y;"));
        assert!(!one_line("int x; /** one line */ /** later */\nint y;"));
        assert!(!one_line("{  /** one line */  \ndoThing(); }"));
        assert!(!policy("{ /**\n * x\n */\ndoThing(); }", "/**\n * x\n */"));
    }
}
