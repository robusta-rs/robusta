// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/groups.rs

use super::closing_brackets::{ClosingBrackets, write_closing_brackets_group};
use super::moved_in::{MovedInOperand, write_moved_in};
use crate::formatter::Comments;
use crate::formatter::prelude::*;
use crate::source_text::{character_end, line_breaks};
use robusta_ast::{ArrayAccess, Expression};
use robusta_formatter_core::{FormatElement, FormatElements, write};
use robusta_span::GetSpan;
use std::ops::Range;

/// Where a group after the head's group starts.
#[derive(Clone, Copy)]
pub(super) struct TailGroup {
    /// The index of its first member in the chain's segments.
    pub(super) start: usize,
    /// Whether a comment sits between that member and the code before it, kept
    /// from before the chain prints the comment.
    pub(super) has_comment: bool,
}

/// A group of members, formatted once for every layout that prints it.
#[derive(Clone)]
pub(super) struct Group<'a> {
    /// The comments before its first member, on lines of their own.
    pub(super) comments: Option<FormatElement<'a>>,
    pub(super) members: Option<FormatElement<'a>>,
    /// The comments behind its last member, on that member's line.
    pub(super) trailing_comments: Option<FormatElement<'a>>,
}

impl<'a> Group<'a> {
    /// Formats `members`, with no comments around them.
    pub(super) fn new(
        members: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> Self {
        Self { comments: None, members: f.intern(members), trailing_comments: None }
    }

    fn elements(&self) -> impl Iterator<Item = &FormatElement<'a>> {
        [&self.comments, &self.members, &self.trailing_comments].into_iter().flatten()
    }

    /// The members, without the comments around them.
    pub(super) fn format_members(&self) -> impl Format<'a, JavaFormatContext<'a>> {
        format_with(|f| {
            if let Some(members) = &self.members {
                f.write_element(members.clone());
            }
        })
    }
}

pub(super) fn write_group<'a>(f: &mut JavaFormatter<'_, 'a>, group: &Group<'a>) {
    for element in group.elements() {
        f.write_element(element.clone());
    }
}

/// The groups after a broken chain's head, each on a line of its own.
pub(super) struct TailLines<'t, 'a> {
    pub(super) tail: &'t [Group<'a>],
    /// Whether a blank line comes before each group.
    pub(super) empty_lines: &'t [bool],
    /// The groups before `rest` end the first line where it fits.
    pub(super) rest: usize,
    /// Whether the groups take a header condition's double indent.
    pub(super) dart: bool,
    /// The closing brackets that end the last group, whose group it takes.
    pub(super) brackets: Option<ClosingBrackets>,
    /// How the closing brackets that end the last group move in past its line,
    /// if they do.
    pub(super) moved_in: Option<MovedInOperand>,
}

impl<'a> TailLines<'_, 'a> {
    fn write_lines(&self, f: &mut JavaFormatter<'_, 'a>, groups: Range<usize>, line: Line) {
        for index in groups {
            // Outside the group of the first line, which a `//` comment would break.
            let previous = index.checked_sub(1).map(|index| &self.tail[index]);
            if let Some(comments) = previous.and_then(|group| group.trailing_comments.as_ref()) {
                f.write_element(comments.clone());
            }
            if self.empty_lines[index] {
                write!(f, [empty_line()]);
            } else {
                write!(f, [line]);
            }
            let group = &self.tail[index];
            if let Some(comments) = &group.comments {
                f.write_element(comments.clone());
            }
            let is_last = index + 1 == self.tail.len();
            let brackets = self.brackets.filter(|_| is_last);
            let members = group.format_members();
            let members = format_with(|f| write_closing_brackets_group(&members, brackets, f));
            write_moved_in(&members, self.moved_in.filter(|_| is_last), f);
        }
    }

    /// Write the groups before `rest`, which join the line before them where
    /// they fit.
    pub(super) fn write_first_line(&self, f: &mut JavaFormatter<'_, 'a>) {
        let groups = format_with(|f| self.write_lines(f, 0..self.rest, soft_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }

    /// Write the groups from `rest` on lines of their own.
    pub(super) fn write_own_lines(&self, f: &mut JavaFormatter<'_, 'a>) {
        let groups =
            format_with(|f| self.write_lines(f, self.rest..self.tail.len(), hard_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }
}

/// Whether `gap`, the whitespace and `.` between `target` and the member after
/// it, holds a blank line the chain keeps: two line breaks on one side of the
/// `.`. The one after a standalone call goes, as in Oxc.
pub fn follows_blank_line(target: &Expression<'_>, gap: &str) -> bool {
    if matches!(target, Expression::MethodCall(call) if call.member().is_none()) {
        return false;
    }
    let (before, after) = gap.split_at(character_end(gap, b'.').unwrap_or(0));
    line_breaks(before).nth(1).is_some() || line_breaks(after).nth(1).is_some()
}

pub(super) fn will_break(group: &Group<'_>) -> bool {
    group.elements().any(FormatElement::will_break)
}

/// What a chain member is, as [`MemberGroups`] reads it.
#[derive(Clone, Copy)]
pub enum MemberKind {
    /// `.name`
    Field,
    /// `.name(arguments)`
    Call,
    /// `[index]`, where `attached` keeps it in its target's group.
    Index { attached: bool },
}

impl MemberKind {
    pub(crate) fn index(access: &ArrayAccess<'_>, comments: &Comments<'_, '_>) -> Self {
        let attached = matches!(access.index, Expression::IntLiteral(_))
            || comments.comment_ends_line_before_opener(access.array.span().end);
        Self::Index { attached }
    }
}

/// Numbers a chain's groups in source order. As in Oxc, a field, call, or
/// index other than an attached one starts a group after a call, so the
/// members between two calls join the next call: `a()`, `.b.c()`, `[i].d()`.
/// A comment before a member also starts one.
pub struct MemberGroups {
    count: usize,
    after_call: bool,
    calls: usize,
}

impl Default for MemberGroups {
    fn default() -> Self {
        Self { count: 0, after_call: true, calls: 0 }
    }
}

impl MemberGroups {
    /// Record the next member, and return the group it starts.
    pub fn push(&mut self, kind: MemberKind, has_comment: bool) -> Option<usize> {
        let starts = has_comment
            || (self.after_call && !matches!(kind, MemberKind::Index { attached: true }));
        match kind {
            MemberKind::Call => {
                self.after_call = true;
                self.calls += 1;
            }
            MemberKind::Field | MemberKind::Index { attached: false } => self.after_call = false,
            MemberKind::Index { attached: true } => {}
        }
        starts.then(|| {
            self.count += 1;
            self.count - 1
        })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The number of calls among the members.
    pub fn calls(&self) -> usize {
        self.calls
    }
}
