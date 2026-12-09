// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/mod.rs

mod chain_member;
pub mod simple_argument;

pub use chain_member::MemberChainSegment;

use crate::JavaLabels;
use crate::ast_nodes::AstNode;
use crate::formatter::Comments;
use crate::formatter::prelude::*;
use crate::print::call_like_expression::arguments::{arguments_grouped_layout, is_function_like};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use crate::source_text::{character_end, line_breaks};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::{is_header_condition, starts_line};
use fast_glob::glob_match;
use robusta_allocator::Vec;
use robusta_ast::{ArrayAccess, Expression, MethodCall};
use robusta_formatter_core::{
    FormatElement, FormatElements, GroupId, IndentWidth, LabelId, best_fitting, text_width, write,
};
use robusta_span::{GetSpan, Span};
use simple_argument::SimpleArgument;
use smallvec::SmallVec;
use std::ops::Range;

/// Format the chain that ends at `root`, the call whose `write` called this.
///
/// The segments are collected without recursion; each one moves into the
/// arena so the segment it targets can keep it as its parent.
pub fn format_member_chain<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    root: &AstNode<'_, 'a, MethodCall<'a>>,
) {
    MemberChain::new(f, root).fmt(f);
}

/// A chain of calls, rooted at its last call: the member accesses after that
/// call print around the chain.
pub struct MemberChain<'p, 'a> {
    head: AstNode<'p, 'a, Expression<'a>>,
    /// The members after the head, in source order.
    segments: SmallVec<[MemberChainSegment<'p, 'a>; 4]>,
    /// Where each group after the head's group starts in `segments`.
    tail: SmallVec<[usize; 4]>,
    layout: MemberChainLayout,
    /// Whether a comment sits between a member and the code before it.
    has_comment: bool,
}

impl<'p, 'a> MemberChain<'p, 'a> {
    pub fn new(f: &JavaFormatter<'_, 'a>, root: &'p AstNode<'p, 'a, MethodCall<'a>>) -> Self {
        let allocator = f.allocator();
        // The common Java chains (`a.b()` and `a.b.c()`) stay entirely on the stack.
        let mut segments = SmallVec::<[MemberChainSegment<'_, 'a>; 4]>::new();
        let root = MemberChainSegment::method(root, f);
        segments.push(root);
        let mut head = root.target();
        loop {
            let segment = match head.inner() {
                Expression::FieldAccess(_) => MemberChainSegment::Field(
                    head.as_field_access().expect("field access").in_arena(allocator),
                ),
                Expression::MethodCall(call) if call.member().is_some() => {
                    MemberChainSegment::method(
                        head.as_method_call().expect("method call").in_arena(allocator),
                        f,
                    )
                }
                Expression::ArrayAccess(_) => MemberChainSegment::Array(
                    head.as_array_access().expect("array access").in_arena(allocator),
                ),
                _ => break,
            };
            segments.push(segment);
            head = segment.target();
        }
        // A head that is not a call takes the member accesses before the first
        // call, so `this.a.b.c(x).d(y)` gains no break at `.a` or `.b`.
        if head_takes_member_accesses(head.inner()) {
            while !matches!(segments.last(), Some(MemberChainSegment::Method(..))) {
                segments.pop();
            }
        }
        if let Some(innermost) = segments.last() {
            head = innermost.target();
        }
        segments.reverse();

        let merges = segments.first().is_some_and(|first| {
            merges_first_group(
                head.inner(),
                first.has_comment(f),
                starts_line(root.parent(), root.span()).then_some(f.options().indent_width),
                f.source_text().as_str(),
            )
        });
        let mut has_comment = head_has_member_comment(head.inner(), |start, end| {
            f.comments().all_comments_in_range(start, end).next().is_some()
        });
        let mut groups = MemberGroups::default();
        let mut tail = SmallVec::new();
        for (index, segment) in segments.iter().enumerate() {
            let comment = segment.has_comment(f);
            has_comment |= comment;
            if groups.push(segment.kind(f), comment).is_some_and(|group| group > 0 || !merges) {
                tail.push(index);
            }
        }
        let layout = MemberChainLayout::new(head.inner(), groups.count(), merges);
        Self { head, segments, tail, layout, has_comment }
    }

    pub fn head(&self) -> &Expression<'a> {
        self.head.inner()
    }

    /// The calls in the chain, from the root.
    pub fn calls(&self) -> impl Iterator<Item = &MethodCall<'a>> {
        self.segments
            .iter()
            .rev()
            .filter_map(|segment| match segment {
                MemberChainSegment::Method(call, _) => Some(call.inner()),
                _ => None,
            })
            .chain(match self.head.inner() {
                Expression::MethodCall(call) => Some(&**call),
                _ => None,
            })
    }

    pub fn is_breakable(&self) -> bool {
        self.layout.is_member_call_chain()
    }

    /// Whether the groups break onto lines of their own, as in Oxc: when more
    /// than two calls have one with a complex argument, the head breaks, the
    /// last call breaks after a call with a lambda, or a group but the last
    /// breaks.
    fn groups_should_break(
        &self,
        head: &Group<'a>,
        tail: &[Group<'a>],
        f: &JavaFormatter<'_, 'a>,
    ) -> bool {
        let mut calls = 0;
        let mut has_complex_args = false;
        for call in self.calls() {
            calls += 1;
            has_complex_args = has_complex_args
                || !call.args.iter().all(|argument| SimpleArgument::new(argument, f).is_simple());
            if calls > 2 && has_complex_args {
                return true;
            }
        }

        if !tail.is_empty() && will_break(head) {
            return true;
        }

        // The chain ends with its root call, which is the first of `calls()`.
        let has_function_like_argument =
            self.calls().skip(1).any(|call| call.args.iter().any(is_function_like));
        let last = tail.last().unwrap_or(head);
        if will_break(last) && has_function_like_argument {
            return true;
        }

        tail.iter().rev().skip(1).any(will_break)
    }

    /// Whether the group starting at `segments[start]` follows a blank line.
    fn needs_empty_line(&self, start: usize, f: &JavaFormatter<'_, 'a>) -> bool {
        let segment = self.segments[start];
        if matches!(segment, MemberChainSegment::Array(_)) || segment.has_comment(f) {
            // A comment keeps its own blank lines.
            return false;
        }
        let target = segment.target();
        let gap = f.source_text().slice_range(target.span().end, segment.operand_start());
        follows_blank_line(target.inner(), gap)
    }
}

/// A group of members, formatted once for every layout that prints it.
type Group<'a> = Option<FormatElement<'a>>;

fn write_group<'a>(f: &mut JavaFormatter<'_, 'a>, group: &Group<'a>) {
    if let Some(group) = group {
        f.write_element(group.clone());
    }
}

/// The groups after a broken chain's head, each on a line of its own, as in
/// Oxc only the members after the head indent.
struct TailLines<'t, 'a> {
    tail: &'t [Group<'a>],
    /// Whether a blank line comes before each group.
    empty_lines: &'t [bool],
    /// Whether each group can follow the brackets that close the call before
    /// it: [`MemberChain::follows_call`], without a blank line before it.
    follows_call: SmallVec<[Option<ClosingBrackets>; 4]>,
    /// The groups before `rest` end the first line where it fits.
    rest: usize,
    /// Whether the groups take a header condition's double indent.
    dart: bool,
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
    fn write_first_line(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
        let groups = format_with(|f| self.write_lines(f, start..self.rest, soft_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }

    /// Write the groups from `start` on lines of their own.
    fn write_own_lines(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
        let groups =
            format_with(|f| self.write_lines(f, start..self.tail.len(), hard_line_break()));
        wrapped_indent(self.dart, &groups).fmt(f);
    }

    /// Write the groups from `start` after the head or group `previous`. When
    /// `previous` breaks, its closing brackets end up alone on their line, so
    /// group `start` follows them instead of starting a further-indented line.
    fn write_after_brackets(&self, f: &mut JavaFormatter<'_, 'a>, start: usize, previous: GroupId) {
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
    fn write_rest(&self, f: &mut JavaFormatter<'_, 'a>, start: usize) {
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
enum ClosingBrackets {
    EnclosingGroup,
    DelimitedGroup(Span, GroupId),
}

impl ClosingBrackets {
    fn id(self) -> Option<GroupId> {
        match self {
            Self::EnclosingGroup => None,
            Self::DelimitedGroup(_, id) => Some(id),
        }
    }
}

fn intern_group<'a>(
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

fn will_break(group: &Group<'_>) -> bool {
    group.as_ref().is_some_and(FormatElement::will_break)
}

/// Where a chain breaks when it does not fit.
pub struct MemberChainLayout {
    /// The groups that start a line when the chain breaks.
    tail: usize,
    merges_first_group: bool,
    head_is_indivisible: bool,
}

impl MemberChainLayout {
    /// The layout of a chain of `group_count` groups after `head`.
    pub fn new(head: &Expression<'_>, group_count: usize, merges_first_group: bool) -> Self {
        Self {
            tail: group_count - usize::from(merges_first_group),
            merges_first_group,
            head_is_indivisible: head_is_indivisible(head),
        }
    }

    /// Whether more than one group can start a line, or one after a head that
    /// no layout can shorten.
    pub fn is_member_call_chain(&self) -> bool {
        self.tail > 1 || (self.tail > 0 && self.head_is_indivisible)
    }

    /// Whether the chain can break. It also can before one group when a
    /// comment or blank line separates its members, which `separated` tells.
    pub fn can_break(&self, separated: bool) -> bool {
        self.is_member_call_chain() || (self.tail > 0 && separated)
    }

    /// Whether group `group` starts a line when the chain breaks.
    pub fn starts_line(&self, group: usize) -> bool {
        group > 0 || !self.merges_first_group
    }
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
}

impl Default for MemberGroups {
    fn default() -> Self {
        Self { count: 0, after_call: true }
    }
}

impl MemberGroups {
    /// Record the next member, and return the group it starts.
    pub fn push(&mut self, kind: MemberKind, has_comment: bool) -> Option<usize> {
        let starts = has_comment
            || (self.after_call && !matches!(kind, MemberKind::Index { attached: true }));
        match kind {
            MemberKind::Call => self.after_call = true,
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
}

/// Whether a chain's first group prints on its head's line: after `this`, a
/// capitalized factory name, or an identifier or string literal whose spelling
/// fits the indent when the chain starts its line. A comment before the first
/// group keeps it on its own line.
pub fn merges_first_group(
    head: &Expression<'_>,
    has_comment: bool,
    indent_width: Option<IndentWidth>,
    source: &str,
) -> bool {
    if has_comment {
        return false;
    }
    let is_short = || {
        indent_width.is_some_and(|width| {
            text_width(head.span().source_text(source), width) <= u32::from(width.value())
        })
    };
    match head {
        Expression::This(_) | Expression::QualifiedThis(_) => true,
        Expression::Identifier(name) => is_factory(name.name) || is_short(),
        Expression::StringLiteral(literal) => !literal.is_text_block() && is_short(),
        Expression::FieldAccess(access) => is_factory(access.name.name),
        _ => false,
    }
}

fn is_factory(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
}

/// Whether `has_comment_between` finds a comment before the name of a field
/// the head takes.
pub fn head_has_member_comment(
    mut head: &Expression<'_>,
    has_comment_between: impl Fn(u32, u32) -> bool,
) -> bool {
    loop {
        head = match head {
            Expression::FieldAccess(access) => {
                if has_comment_between(access.target.span().end, access.name.span.start) {
                    return true;
                }
                &access.target
            }
            Expression::ArrayAccess(access) => &access.array,
            _ => return false,
        };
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

impl<'a> Format<'a, JavaFormatContext<'a>> for MemberChain<'_, 'a> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let format_head = |f: &mut JavaFormatter<'_, 'a>, end: usize| {
            format_content_without_comments_after(&self.head, self.head.span().end, f);
            if let Some(first) = self.segments.first() {
                first.format_target_comments(f);
            }
            self.format_group(f, 0, end);
        };

        let empty_lines: SmallVec<[bool; 4]> =
            self.tail.iter().map(|&start| self.needs_empty_line(start, f)).collect();
        let separated = self.has_comment || empty_lines.contains(&true);
        if !self.layout.can_break(separated) {
            // One line is the only layout. Nothing in it breaks outside its
            // own groups, so it needs neither interning nor a group.
            format_head(f, self.segments.len());
            return;
        }

        let mut follows_call: SmallVec<[_; 4]> = empty_lines
            .iter()
            .zip(&self.tail)
            .map(|(&empty, &start)| {
                if empty || self.segments[start].has_comment(f) {
                    None
                } else {
                    self.delimited_group_before(start, f)
                }
            })
            .collect();
        let head = intern_group(f, follows_call[0], |f| format_head(f, self.tail[0]));
        let ends = self.tail.iter().copied().skip(1).chain([self.segments.len()]);
        let tail: SmallVec<[Group<'a>; 4]> = self
            .tail
            .iter()
            .zip(ends)
            .enumerate()
            .map(|(index, (&start, end))| {
                let brackets = follows_call.get(index + 1).copied().flatten();
                intern_group(f, brackets, |f| self.format_group(f, start, end))
            })
            .collect();

        let format_one_line = format_with(|f| {
            write_group(f, &head);
            for group in &tail {
                write_group(f, group);
            }
        });

        for ((&start, &empty), brackets) in
            self.tail.iter().zip(&empty_lines).zip(&mut follows_call)
        {
            if !empty {
                *brackets = self.follows_call(start, *brackets, f);
            }
        }
        let root = *self.segments.last().expect("a chain ends with its root call");
        let lines = TailLines {
            tail: &tail,
            empty_lines: &empty_lines,
            follows_call,
            rest: self.first_line_end(f).map_or(0, |end| end + 1),
            dart: is_header_condition(root.parent(), root.span()),
        };
        // The first line of a broken chain is its first operand, which stays
        // on one line after an assignment operator while it can.
        let format_head = format_with(|f| write_group(f, &head));
        let format_expanded = format_with(|f| {
            if let Some(id) = lines.follows_call[0].and_then(ClosingBrackets::id) {
                write!(f, [group(&format_head).first_operand()]);
                lines.write_after_brackets(f, 0, id);
            } else if lines.follows_call[0].is_some() {
                let id = f.state().group_id("member_chain_head");
                write!(f, [group(&format_head).with_group_id(Some(id)).first_operand()]);
                lines.write_after_brackets(f, 0, id);
            } else if lines.rest > 0 {
                // The groups that end the first line join the head where the
                // whole line fits.
                let first_line = format_with(|f| {
                    write_group(f, &head);
                    lines.write_first_line(f, 0);
                });
                write!(f, [group(&first_line).first_operand()]);
                lines.write_own_lines(f, lines.rest);
            } else {
                write!(f, [group(&format_head).first_operand()]);
                lines.write_own_lines(f, 0);
            }
        });

        let format_content = format_with(|f| {
            if separated || self.groups_should_break(&head, &tail, f) {
                write!(f, [group(&format_expanded)]);
            } else {
                if will_break(tail.last().unwrap_or(&head)) {
                    write!(f, [expand_parent()]);
                }
                write!(f, [best_fitting!(format_one_line, format_expanded)]);
            }
        });
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &format_content)]);
    }
}

impl<'a> MemberChain<'_, 'a> {
    /// The tail group that ends the first line when the chain breaks: the one
    /// with the chain's first call that `chain_break_after` names. There is
    /// none when that call is on the head's line already or in the last group,
    /// or a comment comes before a member up to the next line's first one.
    fn first_line_end(&self, f: &JavaFormatter<'_, 'a>) -> Option<usize> {
        let patterns = &f.options().chain_break_after;
        let is_named = |name: &str| patterns.iter().any(|pattern| glob_match(pattern, name));
        if matches!(self.head.inner(), Expression::MethodCall(call) if is_named(call.name())) {
            return None;
        }
        let call = self.segments.iter().position(|segment| {
            matches!(segment, MemberChainSegment::Method(_, member) if is_named(member.name.name))
        })?;
        let end = self.tail.partition_point(|&start| start <= call).checked_sub(1)?;
        let next = *self.tail.get(end + 1)?;
        let separated =
            self.segments[self.tail[0]..=next].iter().any(|segment| segment.has_comment(f));
        (!separated).then_some(end)
    }

    /// Whether the group at `start` can follow the closing brackets of the call
    /// that ends the head or the group before it, or of a parenthesized head:
    /// they can start a line, and no comment comes before the group.
    fn follows_call(
        &self,
        start: usize,
        delimited: Option<ClosingBrackets>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<ClosingBrackets> {
        if self.segments[start].has_comment(f) {
            return None;
        }
        if let Some(call) = self.call_before(start) {
            let args = call.args();
            if !can_break_before_closing_parenthesis(&args, f) {
                return None;
            }
            if groups_first_argument(&args, f) {
                return delimited;
            }
            return Some(ClosingBrackets::EnclosingGroup);
        }
        if start == 0 {
            delimited.or_else(|| {
                closes_on_own_line(&self.head, f).then_some(ClosingBrackets::EnclosingGroup)
            })
        } else {
            None
        }
    }

    fn delimited_group_before(
        &self,
        start: usize,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<ClosingBrackets> {
        if let Some(call) = self.call_before(start)
            && matches!(&call.args[..], [first, _] if is_function_like(first))
        {
            return Some(ClosingBrackets::DelimitedGroup(
                call.span,
                f.state().group_id("arguments"),
            ));
        }
        if start == 0
            && let Some(array) = self.head.as_array_creation()
            && let Some(init) = &array.init
        {
            let span = init.span;
            // An empty initializer needs a comment to break inside its braces.
            if !init.elements.is_empty()
                || f.comments().all_comments_in_range(span.start, span.end).next().is_some()
            {
                return Some(ClosingBrackets::DelimitedGroup(span, f.state().group_id("array")));
            }
        }
        None
    }

    fn call_before(&self, start: usize) -> Option<AstNode<'_, 'a, MethodCall<'a>>> {
        match start.checked_sub(1) {
            None => self.head.as_method_call(),
            Some(index) => match self.segments[index] {
                MemberChainSegment::Method(call, _) => Some(*call),
                _ => None,
            },
        }
    }

    /// Whether the chain cannot break before its only call: the head is a
    /// name, and no comment or blank line separates the members.
    fn breaks_only_in_its_call(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        let mut head = self.head.inner();
        while let Expression::FieldAccess(access) = head {
            head = &access.target;
        }
        let separated =
            self.has_comment || self.tail.iter().any(|&start| self.needs_empty_line(start, f));
        matches!(
            head,
            Expression::Identifier(_)
                | Expression::This(_)
                | Expression::QualifiedThis(_)
                | Expression::ClassLiteral(_)
        ) && self.calls().nth(1).is_none()
            && !self.layout.can_break(separated)
    }

    /// Format `segments[start..end]`, each followed by the comments before the
    /// next member that stay on its side.
    fn format_group(&self, f: &mut JavaFormatter<'_, 'a>, start: usize, end: usize) {
        for index in start..end {
            self.segments[index].format(f);
            if let Some(next) = self.segments.get(index + 1) {
                next.format_target_comments(f);
            }
        }
    }
}

/// Whether the member accesses before a chain's first call join its head, as
/// they do unless the head is itself a call.
pub fn head_takes_member_accesses(head: &Expression<'_>) -> bool {
    !matches!(head, Expression::MethodCall(_))
}

/// Whether `expression` ends with closing brackets that start their line
/// whenever it breaks, so the code after them can follow them: those of a
/// call or class instance creation, with nothing before them that breaks
/// instead, or parentheses that break inside, also behind a prefix operator
/// with no comment before its operand.
pub fn closes_on_own_line<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    if let Some(call) = expression.as_method_call() {
        arguments_close_on_own_line(&call.args(), f)
            && (call.member().is_none()
                || MemberChain::new(f, call.in_arena(f.allocator())).breaks_only_in_its_call(f))
    } else if let Some(creation) = expression.as_class_instance_creation() {
        creation.body.as_ref().map_or_else(
            || arguments_close_on_own_line(&creation.args(), f),
            |body| !body.members.is_empty(),
        )
    } else if let Some(creation) = expression.as_qualified_class_instance_creation() {
        creation.body.as_ref().map_or_else(
            || arguments_close_on_own_line(&creation.args(), f),
            |body| !body.members.is_empty(),
        )
    } else if let Some(unary) = expression.as_unary() {
        let operand = unary.operand();
        f.comments().all_comments_in_range(unary.span.start, operand.span().start).next().is_none()
            && closes_on_own_line(&operand, f)
    } else {
        expression.as_parenthesized().is_some_and(|expression| expression.breaks_inside(f))
    }
}

/// Whether the `)` after `args` starts its line when they break: not after a
/// text block's closing delimiter, nor after a grouped first argument, whose
/// closing line keeps the other arguments.
fn arguments_close_on_own_line<'a>(
    args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    can_break_before_closing_parenthesis(args, f) && !groups_first_argument(args, f)
}

fn can_break_before_closing_parenthesis<'a>(
    args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    args.last().is_some_and(|last| !f.source_text().text_for(last).ends_with("\"\"\""))
}

fn groups_first_argument<'a>(
    args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    args.len() == 2
        && arguments_grouped_layout(args, f)
            .is_some_and(GroupedCallArgumentLayout::is_grouped_first)
}

/// Whether the chain head is a single token that no layout can shorten.
///
/// Only such a head makes the dot after it the line's one break position, which
/// is what earns a chain of one group the right to break at all. The exception
/// is deliberate: `"long text".formatted(x)` may wrap before `.formatted`.
fn head_is_indivisible(head: &Expression<'_>) -> bool {
    matches!(
        head,
        Expression::IntLiteral(_)
            | Expression::FloatLiteral(_)
            | Expression::CharLiteral(_)
            | Expression::StringLiteral(_)
            | Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
    )
}
