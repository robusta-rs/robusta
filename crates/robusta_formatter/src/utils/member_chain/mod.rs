// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/mod.rs

mod after_brackets;
mod cast_breaks;
mod chain_member;
mod closing_brackets;
mod groups;
mod moved_in;
mod one_call;

pub use after_brackets::{
    CodeAfterBrackets, write_after_brackets, write_after_brackets_where_it_fits,
};
pub use cast_breaks::CastGroups;
pub use chain_member::MemberChainSegment;
pub use closing_brackets::{
    ClosingBrackets, MovedInBrackets, write_closing_brackets_group, write_moved_in_brackets,
};
pub use groups::{MemberGroups, MemberKind, follows_blank_line};
pub use moved_in::{
    MovedInOperand, call_follows_closing_brackets, can_close_on_own_line, closes_on_own_line,
    closing_brackets_owner, innermost_cast_or_assignment, keeps_code_after_closing_brackets,
    last_call_chain, lined_up_chain, operand_that_keeps_its_operator, write_moved_in_cast_operand,
    write_moved_in_operand,
};

use crate::JavaLabels;
use crate::ast_nodes::AstNode;
use crate::formatter::Comments;
use crate::formatter::prelude::*;
use crate::print::call_like_expression::arguments::is_function_like;
use crate::print::call_like_expression::direct_call::format_before_arguments;
use crate::utils::assignment_like::AssignmentLikeLayout;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::small_expression::is_small_expression;
use crate::utils::{
    is_header_condition, starts_code_after_operator, starts_header_condition, starts_line,
};
use fast_glob::glob_match;
use groups::{Group, TailGroup, TailLines, will_break, write_group};
use moved_in::{MovedIn, write_moved_in};
use robusta_ast::{Expression, MethodCall};
use robusta_formatter_core::{GroupId, IndentWidth, LabelId, best_fitting, text_width, write};
use robusta_span::GetSpan;
use smallvec::SmallVec;

/// Format the chain that ends at `root`, the call whose `write` called this.
///
/// The segments are collected without recursion; each one moves into the
/// arena so the segment it targets can keep it as its parent.
pub fn format_member_chain<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    root: &AstNode<'_, 'a, MethodCall<'a>>,
) {
    let layout = f.context_mut().take_assignment_layout(root.span());
    let brackets = f.context_mut().take_closing_brackets_group(root.span());
    let moved_in_operand = f.context_mut().take_moved_in_operand(root.span());
    let chain = MemberChain::after_operator(f, root, layout);
    MemberChain { brackets, moved_in_operand, ..chain }.fmt(f);
}

/// A chain of calls, rooted at its last call: the member accesses after that
/// call print around the chain.
#[derive(Clone)]
pub struct MemberChain<'p, 'a> {
    head: AstNode<'p, 'a, Expression<'a>>,
    /// The members after the head, in source order.
    segments: SmallVec<[MemberChainSegment<'p, 'a>; 4]>,
    /// The groups after the head's group, in source order.
    tail: SmallVec<[TailGroup; 4]>,
    layout: MemberChainLayout,
    /// Whether a comment sits between a member and the code before it.
    has_comment: bool,
    /// Whether a layout after an operator puts the first group on the head's
    /// line.
    can_merge_first_group: bool,
    /// The group that breaks after an operator, where the first group joins
    /// the head's line only once that group breaks and the chain starts the
    /// next line, as after a short name.
    merges_where_broken: Option<GroupId>,
    /// The group to write that breaks where the chain's closing brackets
    /// start its last line, which the code after the chain follows.
    brackets: Option<ClosingBrackets>,
    /// How those brackets move in where the code after the chain takes its own
    /// line, if they do.
    moved_in_operand: Option<MovedInOperand>,
}

impl<'p, 'a> MemberChain<'p, 'a> {
    pub fn new(f: &JavaFormatter<'_, 'a>, root: &'p AstNode<'p, 'a, MethodCall<'a>>) -> Self {
        Self::after_operator(f, root, None)
    }

    /// The chain, where with `layout` it starts the code after an operator.
    /// By the first layout that fits, it starts on the operator's line while
    /// that layout's group stays flat, and on the next line once it breaks.
    /// After a break after the operator, it starts the next line wherever it
    /// breaks.
    fn after_operator(
        f: &JavaFormatter<'_, 'a>,
        root: &'p AstNode<'p, 'a, MethodCall<'a>>,
        layout: Option<AssignmentLikeLayout>,
    ) -> Self {
        let allocator = f.allocator();
        let indents = || call_indents(root);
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

        let first_has_comment = segments.first().is_some_and(|first| first.has_comment(f));
        let mut has_comment = head_has_member_comment(head.inner(), f.comments());
        let one_call =
            segments.len() == 1 && head_takes_member_accesses(head.inner()) && !has_comment;
        let merges_where = |starts_line: bool| {
            merges_first_group(
                head.inner(),
                one_call,
                first_has_comment,
                starts_line.then(|| (f.options().indent_width, indents())),
                f.source_text().as_str(),
            )
        };
        let (merges, merges_where_broken) = match layout {
            Some(AssignmentLikeLayout::FirstThatFits(id))
                if !merges_where(false) && merges_where(true) =>
            {
                (false, Some(id))
            }
            Some(layout) => {
                (merges_where(layout == AssignmentLikeLayout::BreakAfterOperator), None)
            }
            None => (merges_where(starts_line(root.parent(), root.span())), None),
        };
        let mut groups = MemberGroups::default();
        let mut tail = SmallVec::new();
        for (start, segment) in segments.iter().enumerate() {
            let comment = if start == 0 { first_has_comment } else { segment.has_comment(f) };
            has_comment |= comment;
            if groups.push(segment.kind(f), comment).is_some_and(|group| group > 0 || !merges) {
                tail.push(TailGroup { start, has_comment: comment });
            }
        }
        let can_merge_first_group =
            starts_code_after_operator(root.parent(), root.span()) && merges_where(true);
        let layout = MemberChainLayout::new(head.inner(), &groups, merges);
        Self {
            head,
            segments,
            tail,
            layout,
            has_comment,
            can_merge_first_group,
            merges_where_broken,
            brackets: None,
            moved_in_operand: None,
        }
    }

    /// The chain with its first group on its head's line.
    fn merging_first_group(&self) -> Self {
        Self {
            tail: self.tail.iter().copied().skip(1).collect(),
            layout: self.layout.merging_first_group(),
            merges_where_broken: None,
            ..self.clone()
        }
    }

    /// The chain's last call.
    fn root(&self) -> &'p AstNode<'p, 'a, MethodCall<'a>> {
        let Some(MemberChainSegment::Method(call, _)) = self.segments.last() else {
            unreachable!("a chain ends with its root call")
        };
        call
    }

    /// The calls in the chain, from the root.
    fn calls(&self) -> impl Iterator<Item = &MethodCall<'a>> {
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

    /// Whether the groups break onto lines of their own, as in Oxc: when more
    /// than two calls have one with an argument that is not small, the head
    /// breaks, the last call breaks after a call with a lambda, or a group but
    /// the last breaks.
    fn groups_should_break(&self, head: &Group<'a>, tail: &[Group<'a>]) -> bool {
        let mut calls = 0;
        let mut has_complex_args = false;
        for call in self.calls() {
            calls += 1;
            has_complex_args = has_complex_args || !call.args.iter().all(is_small_expression);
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

    /// Whether `group` follows a blank line. The first group drops it in every
    /// layout when one of them merges the group with the head.
    fn needs_empty_line(&self, group: TailGroup, f: &JavaFormatter<'_, 'a>) -> bool {
        let segment = self.segments[group.start];
        // A comment keeps its own blank lines.
        if matches!(segment, MemberChainSegment::Array(_))
            || group.has_comment
            || (group.start == 0 && self.can_merge_first_group)
        {
            return false;
        }
        let target = segment.target();
        let gap = f.source_text().slice_range(target.span().end, segment.operand_start());
        follows_blank_line(target.inner(), gap)
    }
}

/// Where a chain breaks when it does not fit.
#[derive(Clone, Copy)]
pub struct MemberChainLayout {
    /// The groups that start a line when the chain breaks.
    tail: usize,
    merges_first_group: bool,
    /// The calls in the chain, its head included.
    calls: usize,
}

impl MemberChainLayout {
    /// The layout of a chain of `groups` after `head`.
    pub fn new(head: &Expression<'_>, groups: &MemberGroups, merges_first_group: bool) -> Self {
        Self {
            tail: groups.count() - usize::from(merges_first_group),
            merges_first_group,
            calls: groups.calls() + usize::from(matches!(head, Expression::MethodCall(_))),
        }
    }

    /// Whether more than one group can start a line.
    pub fn is_member_call_chain(&self) -> bool {
        self.tail > 1
    }

    /// Whether a chain of only two calls breaks between them only where each
    /// then fits on one line. Oxc breaks such a chain only inside its calls,
    /// unless a receiver before them takes a line of its own.
    pub fn breaks_between_two_calls(&self) -> bool {
        self.calls == 2 && !self.is_member_call_chain()
    }

    /// Whether a chain of one call breaks before it only where its line
    /// through the call's `(` would not fit otherwise. Oxc breaks such a
    /// chain only inside its head and arguments.
    pub fn breaks_before_one_call(&self) -> bool {
        self.calls == 1 && self.tail == 1
    }

    /// Whether the chain can break. It also can before one group when a
    /// comment or blank line separates its members, which `separated` tells,
    /// or between two calls or before one.
    pub fn can_break(&self, separated: bool) -> bool {
        self.is_member_call_chain() || (self.tail > 0 && (separated || self.calls <= 2))
    }

    /// Whether group `group` starts a line when the chain breaks.
    pub fn starts_line(&self, group: usize) -> bool {
        group > 0 || !self.merges_first_group
    }

    /// The layout with the first group on the head's line.
    fn merging_first_group(self) -> Self {
        Self {
            tail: self.tail - usize::from(!self.merges_first_group),
            merges_first_group: true,
            ..self
        }
    }
}

/// Whether a chain's first group prints on its head's line: after `this`, a
/// capitalized factory name, or an identifier or string literal whose spelling
/// fits the indent when the chain starts its line. `indent` holds the indent
/// width and how many indents the chain's calls take past the head there. A
/// chain of `one_call` with no comment in its head keeps it there only after
/// such a short name, as it breaks before the call only where its line would
/// not fit otherwise. A comment before the first group keeps it on its own
/// line.
pub fn merges_first_group(
    head: &Expression<'_>,
    one_call: bool,
    has_comment: bool,
    indent: Option<(IndentWidth, u8)>,
    source: &str,
) -> bool {
    if has_comment {
        return false;
    }
    let is_short = || {
        indent.is_some_and(|(width, indents)| {
            text_width(head.span().source_text(source), width)
                <= u32::from(width.value()) * u32::from(indents)
        })
    };
    match head {
        Expression::This(_) | Expression::QualifiedThis(_) => !one_call,
        Expression::Identifier(name) => (!one_call && is_factory(name.name)) || is_short(),
        Expression::StringLiteral(literal) => !literal.is_text_block() && is_short(),
        Expression::FieldAccess(access) => !one_call && is_factory(access.name.name),
        _ => false,
    }
}

/// How many indents the calls of the chain that ends at `root` take past its
/// head: two in a header condition, as its wrapped lines take, and three
/// where the chain starts an operator or conditional there, whose wrapped
/// lines take the two.
fn call_indents(root: &AstNode<'_, '_, MethodCall<'_>>) -> u8 {
    if is_header_condition(root.parent(), root.span()) {
        2
    } else if starts_header_condition(root.parent(), root.span()) {
        3
    } else {
        1
    }
}

fn is_factory(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
}

/// Whether a comment comes before the name of a field the head takes.
pub fn head_has_member_comment(mut head: &Expression<'_>, comments: &Comments<'_, '_>) -> bool {
    loop {
        head = match head {
            Expression::FieldAccess(access) => {
                if comments
                    .has_any_comment_in_range(access.target.span().end, access.name.span.start)
                {
                    return true;
                }
                &access.target
            }
            Expression::ArrayAccess(access) => &access.array,
            _ => return false,
        };
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for MemberChain<'_, 'a> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let empty_lines: SmallVec<[bool; 4]> =
            self.tail.iter().map(|&group| self.needs_empty_line(group, f)).collect();
        if !self.layout.can_break(self.is_separated(&empty_lines)) {
            // One line is the only layout. Nothing in it breaks outside its
            // own groups, so it needs neither interning nor a group, but for
            // the code after it.
            let chain = format_with(|f| self.format_head(f, self.segments.len()));
            write_closing_brackets_group(&chain, self.brackets, f);
            return;
        }
        let Some(operator_line) = self.merges_where_broken else {
            if !self.is_separated(&empty_lines) && self.layout.breaks_before_one_call() {
                // No brackets move in to line up with a call on its own line,
                // and the head and the call print once each, so they need no
                // interning but where an operator's brackets move in.
                let previous = f.context_mut().moved_in_brackets.take();
                let head = format_with(|f| self.format_head(f, self.tail[0].start));
                let head = format_with(|f| format_before_arguments(self.root().span, &head, f));
                let call =
                    format_with(|f| self.format_group(f, self.tail[0].start, self.segments.len()));
                self.write_one_call(&head, &call, f);
                f.context_mut().moved_in_brackets = previous;
                return;
            }
            let moved_in = self.moved_in_where_broken(&empty_lines, f);
            let (head, tail) = self.format_groups(moved_in, None, f);
            self.write_groups(&head, &tail, moved_in, &empty_lines, f);
            return;
        };

        // Both layouts write the same groups: the first one on the head's line
        // where the chain starts the next line, and on a line of its own where
        // the chain starts on the operator's line. A short name ends with no
        // brackets to move in.
        let merged = self.merging_first_group();
        let moved_in = merged.moved_in_where_broken(&empty_lines[1..], f);
        let (head, tail) = self.format_groups(moved_in, Some(operator_line), f);
        let merged_head = format_with(|f| {
            write_group(f, &head);
            write_group(f, &tail[0]);
        });
        let merged_head = Group::new(&merged_head, f);
        let merged_lines = format_with(|f| {
            let empty_lines = &empty_lines[1..];
            merged.write_groups(&merged_head, &tail[1..], moved_in, empty_lines, f);
        });
        let own_lines = format_with(|f| self.write_groups(&head, &tail, None, &empty_lines, f));
        write!(
            f,
            [
                if_group_breaks(&merged_lines).with_group_id(Some(operator_line)),
                if_group_fits_on_line(&own_lines).with_group_id(Some(operator_line)),
            ]
        );
    }
}

impl<'a> MemberChain<'_, 'a> {
    /// Whether a comment or a blank line, which `empty_lines` tells for each
    /// tail group, separates the members.
    fn is_separated(&self, empty_lines: &[bool]) -> bool {
        self.has_comment || empty_lines.contains(&true)
    }

    /// Whether a comment or a blank line separates the members, as
    /// [`Self::is_separated`] tells from the blank lines it is given.
    fn separates_members(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        self.has_comment || self.tail.iter().any(|&group| self.needs_empty_line(group, f))
    }

    /// Whether the chain takes a header condition's double indent.
    fn dart(&self) -> bool {
        let root = self.root();
        is_header_condition(root.parent(), root.span())
    }

    /// Format the head with `segments[..end]`, the members that join it.
    fn format_head(&self, f: &mut JavaFormatter<'_, 'a>, end: usize) {
        format_content_without_comments_after(&self.head, self.head.span().end, f);
        self.format_members(f, 0, end);
        self.format_trailing_comments(f, end);
    }

    /// What moves in when the chain breaks between its groups, other than
    /// between only two calls.
    fn moved_in_where_broken(
        &self,
        empty_lines: &[bool],
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<MovedIn> {
        let separated = self.is_separated(empty_lines);
        if !self.layout.can_break(separated)
            || (!separated
                && (self.layout.breaks_between_two_calls() || self.layout.breaks_before_one_call()))
        {
            None
        } else {
            self.moved_in(f)
        }
    }

    /// Format the head with the members that join it, and each tail group.
    /// Brackets that `moved_in` moves in do so only where `where_broken`
    /// breaks, when given.
    fn format_groups(
        &self,
        moved_in: Option<MovedIn>,
        where_broken: Option<GroupId>,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> (Group<'a>, SmallVec<[Group<'a>; 4]>) {
        let moved_in_brackets = match moved_in {
            Some(MovedIn::Brackets(span)) => {
                Some(MovedInBrackets { span, dart: self.dart(), where_broken })
            }
            Some(MovedIn::Head | MovedIn::Assignment) | None => None,
        };
        let previous = std::mem::replace(&mut f.context_mut().moved_in_brackets, moved_in_brackets);
        let head = format_once(|f| self.format_head(f, self.tail[0].start));
        let head = Group::new(&format_once(|f| self.write_head(&head, moved_in, f)), f);
        let ends = self.tail.iter().skip(1).map(|group| group.start).chain([self.segments.len()]);
        let tail = self
            .tail
            .iter()
            .zip(ends)
            .map(|(&TailGroup { start, .. }, end)| {
                let first = self.segments[start];
                let comments = f.intern(&format_once(|f| first.format_leading_comments(f)));
                let members = f.intern(&format_once(|f| self.format_group(f, start, end)));
                let trailing_comments =
                    f.intern(&format_once(|f| self.format_trailing_comments(f, end)));
                Group { comments, members, trailing_comments }
            })
            .collect();
        f.context_mut().moved_in_brackets = previous;
        (head, tail)
    }

    /// Write the chain from its formatted `head` and `tail` groups, which
    /// `empty_lines` tells a blank line before. The [brackets](Self::brackets)
    /// group, if any, is that of the whole chain where it cannot break before
    /// its calls, an empty one before the chain on one line, that of the last
    /// group where the chain breaks before it, or the one
    /// [`Self::write_two_calls`] writes.
    fn write_groups(
        &self,
        head: &Group<'a>,
        tail: &[Group<'a>],
        moved_in: Option<MovedIn>,
        empty_lines: &[bool],
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let brackets = self.brackets;
        let separated = self.is_separated(empty_lines);
        if !self.layout.can_break(separated) {
            let chain = format_with(|f| {
                write_group(f, head);
                for group in tail {
                    write_group(f, group);
                }
            });
            write_closing_brackets_group(&chain, brackets, f);
            return;
        }
        if !separated && self.layout.breaks_between_two_calls() {
            self.write_two_calls(head, &tail[0], f);
            return;
        }
        if !separated && self.layout.breaks_before_one_call() {
            let head = format_with(|f| write_group(f, head));
            let call = format_with(|f| write_group(f, &tail[0]));
            self.write_one_call(&head, &call, f);
            return;
        }

        // On one line, the chain moves in with the closing brackets that end it.
        // Code that chooses among layouts reads a chain that merges its first
        // group only on a line of its own as one of two calls. Where it does
        // not merge it, its brackets stay.
        let moved_in_operand = self.moved_in_operand.filter(|moved_in| moved_in.joined.is_none());
        let last_breaks = will_break(tail.last().unwrap_or(head));
        let one_line = format_with(|f| {
            if let Some(brackets) = brackets {
                brackets.write_before(last_breaks, f);
            }
            write_group(f, head);
            for group in tail {
                write_group(f, group);
            }
        });
        let format_one_line = format_with(|f| write_moved_in(&one_line, moved_in_operand, f));

        // The first line of a broken chain is its first operand, which stays
        // on one line after an assignment operator while it can. The lines
        // after it start wrapped lines, so closing brackets that end the head
        // on a line of their own move in to line up with them, as dart format
        // lines them up.
        let lines = TailLines {
            tail,
            empty_lines,
            rest: self.first_line_end(f).map_or(0, |end| end + 1),
            dart: self.dart(),
            brackets,
            moved_in: moved_in_operand.map(MovedInOperand::past_indented_lines),
        };
        let format_head = format_with(|f| {
            let head = format_with(|f| write_group(f, head));
            if matches!(moved_in, Some(MovedIn::Head)) {
                write!(f, [wrapped_indent(lines.dart, &head)]);
            } else {
                write!(f, [head]);
            }
        });
        let format_expanded = format_with(|f| {
            if lines.rest == 0 {
                write!(f, [group(&format_head).first_operand()]);
            } else if moved_in.is_some() {
                // The head alone is the first operand. The groups that end the
                // first line join it where it stays on one line and the whole
                // line fits; after its closing brackets they take lines of
                // their own.
                let id = f.state().group_id("member_chain_head");
                write!(f, [group(&format_head).with_group_id(Some(id)).first_operand()]);
                let first_line = format_with(|f| lines.write_first_line(f));
                write!(
                    f,
                    [
                        if_group_fits_on_line(&group(&first_line)).with_group_id(Some(id)),
                        if_group_breaks(&group(&first_line).should_expand(true))
                            .with_group_id(Some(id)),
                    ]
                );
            } else {
                // The groups that end the first line join the head where the
                // whole line fits.
                let first_line = format_with(|f| {
                    write!(f, [format_head]);
                    lines.write_first_line(f);
                });
                write!(f, [group(&first_line).first_operand()]);
            }
            lines.write_own_lines(f);
        });

        let format_content = format_with(|f| {
            if separated || self.groups_should_break(head, tail) {
                write!(f, [group(&format_expanded)]);
            } else {
                if last_breaks {
                    write!(f, [expand_parent()]);
                }
                if moved_in_operand.is_some_and(|moved_in| moved_in.where_it_fits) {
                    // The line breaks in a best fitting element do not expand
                    // the group around it, so the first line is measured flat.
                    let joined = format_with(|f| write!(f, [best_fitting!(one_line, one_line)]));
                    let joined = group(&joined).fits_last_line(true);
                    write!(f, [best_fitting!(joined, format_one_line, format_expanded)]);
                } else {
                    write!(f, [best_fitting!(format_one_line, format_expanded)]);
                }
            }
        });
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &format_content)]);
    }

    /// Write a chain of only two calls that
    /// [breaks between them](MemberChainLayout::breaks_between_two_calls), as
    /// a longer chain does, where each call then fits on one line. The
    /// [brackets](Self::brackets) group, if any, breaks where the chain
    /// breaks [inside its calls](Self::write_inside_calls) instead. Where the
    /// code after the chain [chooses among layouts](ClosingBrackets::layouts),
    /// the chain writes each of them as it is measured.
    fn write_two_calls(&self, head: &Group<'a>, call: &Group<'a>, f: &mut JavaFormatter<'_, 'a>) {
        let brackets = self.brackets;
        // Where an operator after the chain takes its own line, the closing
        // brackets that end the chain broken inside its calls move in with the
        // lines inside them.
        let moved_in = self.moved_in_operand;
        let format_head = format_with(|f| write_group(f, head));
        let format_call = format_with(|f| write_group(f, call));
        if will_break(head) || will_break(call) {
            // A call that breaks does not fit on one line. After a head that
            // breaks, the last call still stays flat where it fits.
            let calls = format_with(|f| self.write_inside_calls(&format_head, &format_call, f));
            match brackets.filter(|_| !will_break(call)) {
                Some(brackets) => {
                    brackets.write_chain(&format_head, &format_call, &calls, moved_in, f);
                }
                None => calls.fmt(f),
            }
            return;
        }

        let id = f.state().group_id("member_chain_calls");
        // The call on its own line is a group, as the head is, so the chain
        // breaks between its calls only where the call fits there flat, a
        // grouped argument included.
        let call_line = format_with(|f| {
            write!(f, [soft_line_break(), group(&format_call).measure_flat()]);
        });
        let call_line = wrapped_indent(self.dart(), &call_line);
        // The first line of the chain broken between its calls is its first
        // operand, which stays on one line after an assignment operator while
        // it can.
        let head = || group(&format_head).first_operand();
        // No closing brackets start the last line where the chain breaks
        // between its calls. The flat group comes before the call, which is
        // measured with the code after it.
        let between = format_with(|f| {
            write!(f, [head().measure_flat()]);
            if let Some(brackets) = brackets {
                brackets.write_before(false, f);
            }
            write!(f, [call_line]);
        });
        // The chain, broken between its calls or inside them.
        let lines_or_inside = format_with(|f| {
            let lines = format_with(|f| {
                if moved_in.is_none() && brackets.is_none() {
                    write!(
                        f,
                        [
                            head(),
                            if_group_breaks(&call_line).with_group_id(Some(id)),
                            if_group_fits_on_line(&format_call).with_group_id(Some(id)),
                        ]
                    );
                    return;
                }
                let inside = format_with(|f| self.write_inside_calls(&head(), &format_call, f));
                write!(
                    f,
                    [
                        if_group_breaks(&between).with_group_id(Some(id)),
                        if_group_fits_on_line(&inside).with_group_id(Some(id)),
                    ]
                );
            });
            write!(f, [group(&lines).with_group_id(Some(id)).breaks_into_flat_lines()]);
        });
        let chain = format_with(|f| match brackets {
            Some(brackets) => {
                brackets.write_chain(&format_head, &format_call, &lines_or_inside, moved_in, f);
            }
            None => lines_or_inside.fmt(f),
        });
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &chain)]);
    }

    /// The tail group that ends the first line when the chain breaks: the one
    /// with the chain's first call that `chain_break_after` names. There is
    /// none when that call is on the head's line already or in the last group,
    /// or a comment comes before a member up to that call.
    fn first_line_end(&self, f: &JavaFormatter<'_, 'a>) -> Option<usize> {
        let patterns = &f.options().chain_break_after;
        let is_named = |name: &str| patterns.iter().any(|pattern| glob_match(pattern, name));
        if matches!(self.head.inner(), Expression::MethodCall(call) if is_named(call.name())) {
            return None;
        }
        let call = self.segments.iter().position(|segment| {
            matches!(segment, MemberChainSegment::Method(_, member) if is_named(member.name.name))
        })?;
        let end = self.tail.partition_point(|group| group.start <= call).checked_sub(1)?;
        let is_last = end + 1 == self.tail.len();
        let separated = self.tail[..=end].iter().any(|group| group.has_comment);
        (!is_last && !separated).then_some(end)
    }

    /// Format the comments behind the code before `segments[end]`, on its line.
    fn format_trailing_comments(&self, f: &mut JavaFormatter<'_, 'a>, end: usize) {
        if let Some(next) = self.segments.get(end) {
            next.format_target_comments(f);
        }
    }

    /// Format `segments[start..end]` without the comments on the target's side
    /// of the first one.
    fn format_group(&self, f: &mut JavaFormatter<'_, 'a>, start: usize, end: usize) {
        self.segments[start].format(f);
        self.format_members(f, start + 1, end);
    }

    /// Format `segments[start..end]`, each after the comments on its target's
    /// side.
    fn format_members(&self, f: &mut JavaFormatter<'_, 'a>, start: usize, end: usize) {
        for segment in &self.segments[start..end] {
            segment.format_target_comments(f);
            segment.format(f);
        }
    }
}

/// The method chain that starts `code`: `code` itself, or the first operand
/// of its binary or `instanceof` operator, as [`starts_line`] reads them.
pub fn starting_chain<'e, 'a>(mut code: &'e Expression<'a>) -> Option<&'e MethodCall<'a>> {
    loop {
        code = match code {
            Expression::Binary(binary) => &binary.lhs,
            Expression::Instanceof(instanceof) => &instanceof.operand,
            Expression::MethodCall(call) if call.member().is_some() => return Some(call),
            _ => return None,
        };
    }
}

/// Whether the member accesses before a chain's first call join its head, as
/// they do unless the head is itself a call.
pub fn head_takes_member_accesses(head: &Expression<'_>) -> bool {
    !matches!(head, Expression::MethodCall(_))
}
