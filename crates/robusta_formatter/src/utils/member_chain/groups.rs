// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/groups.rs

use crate::formatter::Comments;
use crate::formatter::prelude::*;
use robusta_ast::{ArrayAccess, Expression};
use robusta_formatter_core::{FormatElement, FormatElements, GroupId, write};
use robusta_span::{GetSpan, Span};
use smallvec::SmallVec;
use std::ops::Range;

/// A group of members, formatted once for every layout that prints it.
pub(super) type Group<'a> = Option<FormatElement<'a>>;

pub(super) fn write_group<'a>(f: &mut JavaFormatter<'_, 'a>, group: &Group<'a>) {
    if let Some(group) = group {
        f.write_element(group.clone());
    }
}

/// The groups after a broken chain's head, each on a line of its own, as in
/// Oxc only the members after the head indent.
pub(super) struct TailLines<'t, 'a> {
    pub(super) tail: &'t [Group<'a>],
    /// Whether a blank line comes before each group.
    pub(super) empty_lines: &'t [bool],
    /// Whether each group can follow the brackets that close the call before
    /// it: [`super::MemberChain::follows_call`], without a blank line before it.
    pub(super) follows_call: SmallVec<[Option<ClosingBrackets>; 4]>,
    /// The groups before `rest` end the first line where it fits.
    pub(super) rest: usize,
    /// Whether the groups take a header condition's double indent.
    pub(super) dart: bool,
}

impl<'a> TailLines<'_, 'a> {
    fn write_lines(&self, f: &mut JavaFormatter<'_, 'a>, groups: Range<usize>, line: Line) {
        for index in groups {
            if self.empty_lines[index] {
                write!(f, [empty_line()]);
            } else {
                write!(f, [line]);
            }
            write_group(f, &self.tail[index]);
        }
    }

    /// Write the groups from `start` to `rest`, which join the line before
    /// them where they fit.
    pub(super) fn write_first_line(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
        let groups = format_with(|f| self.write_lines(f, start..self.rest, soft_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }

    /// Write the groups from `start` on lines of their own.
    pub(super) fn write_own_lines(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
        let groups =
            format_with(|f| self.write_lines(f, start..self.tail.len(), hard_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }

    /// Write the groups from `start` after the head or group `previous`. When
    /// `previous` breaks, its closing brackets end up alone on their line, so
    /// group `start` follows them instead of starting a further-indented line.
    pub(super) fn write_after_brackets(
        &self,
        f: &mut JavaFormatter<'_, 'a>,
        start: usize,
        previous: GroupId,
    ) {
        let attached = format_with(|f| {
            let id = f.state().group_id("member_chain_group");
            let group_content = format_with(|f| write_group(f, &self.tail[start]));
            write!(f, [group(&group_content).with_group_id(Some(id))]);
            if let Some(Some(brackets)) = self.follows_call.get(start + 1) {
                self.write_after_brackets(f, start + 1, brackets.id().unwrap_or(id));
            } else {
                self.write_rest(f, start + 1);
            }
        });
        let own_lines = format_with(|f| self.write_rest(f, start));
        write!(
            f,
            [
                if_group_breaks(&attached).with_group_id(Some(previous)),
                if_group_fits_on_line(&own_lines).with_group_id(Some(previous)),
            ]
        );
    }

    /// Write the groups from `start` as a chain writes them after its head.
    pub(super) fn write_rest(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
        if start == self.tail.len() {
            return;
        }
        if start < self.rest {
            write!(f, [group(&format_with(|f| self.write_first_line(f, start)))]);
        }
        self.write_own_lines(f, start.max(self.rest));
    }
}

#[derive(Clone, Copy)]
pub(super) enum ClosingBrackets {
    EnclosingGroup,
    DelimitedGroup(Span, GroupId),
}

impl ClosingBrackets {
    pub(super) fn id(self) -> Option<GroupId> {
        match self {
            Self::EnclosingGroup => None,
            Self::DelimitedGroup(_, id) => Some(id),
        }
    }
}

pub(super) fn intern_group<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    brackets: Option<ClosingBrackets>,
    content: impl FnOnce(&mut JavaFormatter<'_, 'a>),
) -> Group<'a> {
    f.intern(&format_once(|f| {
        if let Some(ClosingBrackets::DelimitedGroup(span, id)) = brackets {
            let previous = f.context_mut().closing_bracket_group.replace((span, id));
            content(f);
            f.context_mut().closing_bracket_group = previous;
        } else {
            content(f);
        }
    }))
}

pub(super) fn will_break(group: &Group<'_>) -> bool {
    group.as_ref().is_some_and(FormatElement::will_break)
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
