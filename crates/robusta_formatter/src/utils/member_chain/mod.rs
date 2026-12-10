// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/member_chain/mod.rs

mod chain_member;
mod groups;

pub use chain_member::MemberChainSegment;
pub use groups::{MemberGroups, MemberKind};

use crate::JavaLabels;
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::print::call_like_expression::arguments::{
    arguments_grouped_layout, can_group_array_argument, is_function_like,
};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use crate::source_text::{character_end, line_breaks};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::small_expression::is_small_expression;
use crate::utils::{is_header_condition, starts_line};
use fast_glob::glob_match;
use groups::{Group, TailLines, will_break, write_group};
use robusta_allocator::Vec;
use robusta_ast::{Expression, MethodCall};
use robusta_formatter_core::{IndentWidth, LabelId, best_fitting, text_width, write};
use robusta_span::{GetSpan, Span};
use smallvec::SmallVec;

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
        let layout = MemberChainLayout::new(head.inner(), &groups, merges);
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

/// What moves in to line up with a broken chain's lines after its head.
#[derive(Clone, Copy)]
enum MovedIn {
    /// The head, with every line after its first.
    Head,
    /// The call's arguments or the array initializer at this span, where they
    /// break onto lines of their own.
    Brackets(Span),
}

/// Where a chain breaks when it does not fit.
pub struct MemberChainLayout {
    /// The groups that start a line when the chain breaks.
    tail: usize,
    merges_first_group: bool,
    head_is_indivisible: bool,
    /// Whether the chain, its head included, has only two calls.
    has_two_calls: bool,
}

impl MemberChainLayout {
    /// The layout of a chain of `groups` after `head`.
    pub fn new(head: &Expression<'_>, groups: &MemberGroups, merges_first_group: bool) -> Self {
        let calls = groups.calls() + usize::from(matches!(head, Expression::MethodCall(_)));
        Self {
            tail: groups.count() - usize::from(merges_first_group),
            merges_first_group,
            head_is_indivisible: head_is_indivisible(head),
            has_two_calls: calls == 2,
        }
    }

    /// Whether more than one group can start a line, or one after a head that
    /// no layout can shorten.
    pub fn is_member_call_chain(&self) -> bool {
        self.tail > 1 || (self.tail > 0 && self.head_is_indivisible)
    }

    /// Whether a chain of only two calls breaks between them only where each
    /// then fits on one line. Oxc breaks such a chain only inside its calls,
    /// unless a receiver before them takes a line of its own.
    pub fn breaks_between_two_calls(&self) -> bool {
        self.has_two_calls && !self.is_member_call_chain()
    }

    /// Whether the chain can break. It also can before one group when a
    /// comment or blank line separates its members, which `separated` tells,
    /// or between two calls.
    pub fn can_break(&self, separated: bool) -> bool {
        self.is_member_call_chain() || (self.tail > 0 && (separated || self.has_two_calls))
    }

    /// Whether group `group` starts a line when the chain breaks.
    pub fn starts_line(&self, group: usize) -> bool {
        group > 0 || !self.merges_first_group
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
        if !separated && self.layout.breaks_between_two_calls() {
            self.format_two_calls(f, format_head);
            return;
        }

        let root = *self.segments.last().expect("a chain ends with its root call");
        let dart = is_header_condition(root.parent(), root.span());
        // The first line of a broken chain is its first operand, which stays
        // on one line after an assignment operator while it can. The lines
        // after it start wrapped lines, so closing brackets that end the head
        // on a line of their own move in to line up with them, as dart format
        // lines them up.
        let moved_in = self.moved_in(f);
        let moved_in_brackets = match moved_in {
            Some(MovedIn::Brackets(span)) => Some((span, dart)),
            Some(MovedIn::Head) | None => None,
        };
        let head = f.intern(&format_once(|f| {
            let previous =
                std::mem::replace(&mut f.context_mut().moved_in_brackets, moved_in_brackets);
            format_head(f, self.tail[0]);
            f.context_mut().moved_in_brackets = previous;
        }));
        let ends = self.tail.iter().copied().skip(1).chain([self.segments.len()]);
        let tail: SmallVec<[Group<'a>; 4]> = self
            .tail
            .iter()
            .zip(ends)
            .map(|(&start, end)| f.intern(&format_once(|f| self.format_group(f, start, end))))
            .collect();

        let format_one_line = format_with(|f| {
            write_group(f, &head);
            for group in &tail {
                write_group(f, group);
            }
        });

        let lines = TailLines {
            tail: &tail,
            empty_lines: &empty_lines,
            rest: self.first_line_end(f).map_or(0, |end| end + 1),
            dart,
        };
        let format_head = format_with(|f| {
            let head = format_with(|f| write_group(f, &head));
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
            if separated || self.groups_should_break(&head, &tail) {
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

impl<'p, 'a> MemberChain<'p, 'a> {
    /// Format a chain of only two calls that
    /// [breaks between them](MemberChainLayout::breaks_between_two_calls), as
    /// a longer chain does, where each call then fits on one line.
    fn format_two_calls(
        &self,
        f: &mut JavaFormatter<'_, 'a>,
        format_head: impl FnOnce(&mut JavaFormatter<'_, 'a>, usize),
    ) {
        // Such a chain has one group after its head.
        let start = self.tail[0];
        let head = f.intern(&format_once(|f| format_head(f, start)));
        let call = f.intern(&format_once(|f| self.format_group(f, start, self.segments.len())));
        if will_break(&head) || will_break(&call) {
            // A call that breaks does not fit on one line.
            write_group(f, &head);
            write_group(f, &call);
            return;
        }

        let root = *self.segments.last().expect("a chain ends with its root call");
        let dart = is_header_condition(root.parent(), root.span());
        let id = f.state().group_id("member_chain_calls");
        let format_head = format_with(|f| write_group(f, &head));
        let format_call = format_with(|f| write_group(f, &call));
        // The call on its own line is a group, as the head is, so the chain
        // breaks between its calls only where the call fits there flat, a
        // grouped argument included.
        let call_line = format_with(|f| write!(f, [soft_line_break(), group(&format_call)]));
        // The first line of the chain broken between its calls is its first
        // operand, which stays on one line after an assignment operator while
        // it can.
        let lines = format_with(|f| {
            write!(
                f,
                [
                    group(&format_head).first_operand(),
                    if_group_breaks(&wrapped_indent(dart, &call_line)).with_group_id(Some(id)),
                    if_group_fits_on_line(&format_call).with_group_id(Some(id)),
                ]
            );
        });
        let chain = group(&lines).with_group_id(Some(id)).breaks_into_flat_lines();
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &chain)]);
    }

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

    /// What moves in when the head breaks: the whole head where closing
    /// brackets end it on a line of their own whenever it breaks, or only the
    /// arguments or array initializer that end it where they break onto lines
    /// of their own. Grouping the first argument, or breaking before an array
    /// initializer, ends the head with other code.
    fn moved_in(&self, f: &JavaFormatter<'_, 'a>) -> Option<MovedIn> {
        let arguments = if let Some(last) = self.tail[0].checked_sub(1) {
            let MemberChainSegment::Method(call, _) = self.segments[last] else { return None };
            call.args()
        } else if let Some(array) = self.head.as_array_creation() {
            let init = array.init.as_ref()?;
            return can_group_array_argument(init.span, init.elements.is_empty(), f)
                .then_some(MovedIn::Brackets(init.span));
        } else if let Some(arguments) = self.head_arguments(f) {
            arguments
        } else {
            return closes_on_own_line(&self.head, f).then_some(MovedIn::Head);
        };
        if !can_break_before_closing_parenthesis(&arguments, f) {
            None
        } else if groups_first_argument(&arguments, f) {
            Some(MovedIn::Brackets(arguments.parent().span()))
        } else {
            Some(MovedIn::Head)
        }
    }

    /// The arguments of a head that is a call, or a class instance creation
    /// without a body.
    fn head_arguments(
        &self,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<AstNode<'p, 'a, Vec<'a, Expression<'a>>>> {
        let allocator = f.allocator();
        if let Some(call) = self.head.as_method_call() {
            return Some(call.in_arena(allocator).args());
        }
        if let Some(creation) = self.head.as_class_instance_creation() {
            let creation = creation.in_arena(allocator);
            return creation.body.is_none().then(|| creation.args());
        }
        let creation = self.head.as_qualified_class_instance_creation()?.in_arena(allocator);
        creation.body.is_none().then(|| creation.args())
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
    head.is_literal()
}
