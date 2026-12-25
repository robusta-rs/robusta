use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatLeadingComments, format_dangling_comments, format_opening_bracket_comment,
};
use robusta_formatter_core::{GroupId, format_args, write};
use robusta_span::{GetSpan, Span};

/// A bracketed list's frame: `open`, the entries one level deeper, and
/// `close`, breaking together as the group `group_id`.
pub fn format_delimited_frame<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    open: impl Format<'ast, JavaFormatContext<'ast>>,
    close: &'static str,
    group_id: Option<GroupId>,
    entries: impl FnOnce(&mut JavaFormatter<'_, 'ast>),
) {
    write!(
        f,
        [group(&format_args!(open, soft_block_indent(&format_once(entries)), close))
            .with_group_id(group_id)]
    );
}

/// An `entry` of a list that puts it on a line of its own where the list
/// breaks, with the comments before it as [`FormatLeadingComments::Entry`].
pub fn format_list_entry<'ast, T: Format<'ast, JavaFormatContext<'ast>> + GetSpan>(
    entry: T,
) -> impl Format<'ast, JavaFormatContext<'ast>> {
    format_with(move |f| {
        FormatLeadingComments::Entry(entry.span()).fmt(f);
        entry.fmt(f);
    })
}

/// `bracket`, then a line comment on its line before `entries_start`, which
/// stays there and breaks the group around it.
pub fn format_opening_bracket<'ast>(
    bracket: &'static str,
    entries_start: u32,
) -> impl Format<'ast, JavaFormatContext<'ast>> {
    format_with(move |f| {
        bracket.fmt(f);
        format_opening_bracket_comment(entries_start, f);
    })
}

/// What a `(` holds when a line comment before `content_start` stays on the
/// `(`'s line: the comment, then `content` one level deeper, breaking as one
/// group so `)` starts a line of its own. `content` stays on one line where it
/// fits. Returns `false`, printing nothing, when no such comment is pending.
pub fn format_after_opening_paren_comment<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    content_start: u32,
    content: &impl Format<'ast, JavaFormatContext<'ast>>,
) -> bool {
    if f.comments().opening_bracket_line_comment(content_start).is_empty() {
        return false;
    }
    let comments = format_with(|f| {
        format_opening_bracket_comment(content_start, f);
    });
    write!(f, [group(&format_args!(comments, soft_block_indent(&group(content))))]);
    true
}

/// Empty brackets ending at `span.end`, which keep the comments between them,
/// so `f(/* why */)` does not push the comment out of the parentheses. A line
/// comment on the `open` bracket's line stays there, with `close` on a line of
/// its own.
pub fn format_empty_brackets(
    f: &mut JavaFormatter<'_, '_>,
    open: &'static str,
    close: &'static str,
    span: Span,
) {
    open.fmt(f);
    if format_opening_bracket_comment(span.end, f) {
        write!(
            f,
            [
                format_dangling_comments(span).with_soft_block_indent(),
                line_suffix_boundary(),
                close
            ]
        );
    } else {
        write!(f, [format_dangling_comments(span).with_soft_block_indent(), close]);
    }
}

/// An undelimited list after a keyword, which ends its line when the list
/// breaks, with each entry on a line one level deeper.
pub fn format_list_after_keyword<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    count: usize,
    render: impl FnMut(&mut JavaFormatter<'_, 'ast>, usize),
) {
    write!(
        f,
        [group(&soft_line_indent_or_space(&format_once(|f| {
            format_list_entries(f, count, render);
        })))]
    );
}

fn format_list_entries<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    count: usize,
    mut render: impl FnMut(&mut JavaFormatter<'_, 'ast>, usize),
) {
    for index in 0..count {
        if index > 0 {
            soft_line_break_or_space().fmt(f);
        }
        render(f, index);
    }
}

/// The source end of an argument list's `)`, including an empty list.
pub fn argument_list_end<T: GetSpan>(f: &JavaFormatter<'_, '_>, items: &[T], open: u32) -> u32 {
    let items_end = items.last().map_or(open, |item| item.span().end);
    f.comments().position_after_character(items_end, b')')
}
