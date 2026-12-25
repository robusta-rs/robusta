// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/groups.rs

use super::moved_in::{MovedInOperand, write_moved_in_chain};
use crate::formatter::Comments;
use crate::formatter::prelude::*;
use robusta_ast::{ArrayAccess, Expression};
use robusta_formatter_core::{FormatElement, FormatElements, write};
use robusta_span::GetSpan;
use std::ops::Range;

/// A group of members, formatted once for every layout that prints it.
#[derive(Clone)]
pub(super) struct Group<'a> {
    /// The comments before its first member, on lines of their own.
    pub(super) comments: Option<FormatElement<'a>>,
    pub(super) members: Option<FormatElement<'a>>,
}

impl<'a> Group<'a> {
    /// Formats `members`, with no comments before them.
    pub(super) fn new(
        members: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> Self {
        Self { comments: None, members: f.intern(members) }
    }

    /// The members, without the comments before them.
    pub(super) fn format_members(&self) -> impl Format<'a, JavaFormatContext<'a>> {
        format_with(|f| {
            if let Some(members) = &self.members {
                f.write_element(members.clone());
            }
        })
    }
}

pub(super) fn write_group<'a>(f: &mut JavaFormatter<'_, 'a>, group: &Group<'a>) {
    for element in [&group.comments, &group.members].into_iter().flatten() {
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
    /// How the closing brackets that end the last group move in past its line,
    /// if they do.
    pub(super) moved_in: Option<MovedInOperand>,
}

impl<'a> TailLines<'_, 'a> {
    fn write_lines(&self, f: &mut JavaFormatter<'_, 'a>, groups: Range<usize>, line: Line) {
        for index in groups {
            if self.empty_lines[index] {
                write!(f, [empty_line()]);
            } else {
                write!(f, [line]);
            }
            let group = &self.tail[index];
            if let Some(comments) = &group.comments {
                f.write_element(comments.clone());
            }
            let moved_in = self.moved_in.filter(|_| index + 1 == self.tail.len());
            write_moved_in_chain(&group.format_members(), moved_in, f);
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

pub(super) fn will_break(group: &Group<'_>) -> bool {
    [&group.comments, &group.members].into_iter().flatten().any(FormatElement::will_break)
}

/// Whether `group` [will break](will_break) only by breaks
/// [measured flat](robusta_formatter_core::builders::ExpandParent::measured_flat).
pub(super) fn will_break_measured_flat(group: &Group<'_>) -> bool {
    let elements = || [&group.comments, &group.members].into_iter().flatten();
    will_break(group)
        && elements().all(|element| !element.will_break() || element.will_break_measured_flat())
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
