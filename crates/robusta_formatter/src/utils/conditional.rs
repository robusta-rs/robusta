// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/utils/conditional.rs

use robusta_ast::{ConditionalExpression, Expression};
use robusta_formatter_core::{FormatElements, GroupId, best_fitting, write};
use robusta_span::{GetSpan, Span};

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::FormatTrailingComments;
use crate::print::FormatWrite;
use crate::print::binary_like_expression::{
    OperatorIndent, first_operand_with_closing_brackets, format_operator_and_break,
    operand_that_keeps_its_operator,
};
use crate::source_text;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::is_header_condition;
use crate::utils::member_chain::{
    BracketsLayouts, ClosingBrackets, MovedInOperand, closes_on_own_line, innermost_cast,
    one_call_chain, two_call_chain, write_moved_in_operand,
};
use crate::utils::small_expression::is_small_one_line_expression;

/// Prints the comments from `start`, the end of an operand, that trail it
/// before the next operand at `end`: those up to the first that ends its line,
/// or else those before `operator`. A comment on a later line leads the next
/// operand.
fn format_trailing_comments(start: u32, end: u32, operator: u8, f: &mut JavaFormatter<'_, '_>) {
    let count = trailing_comment_count(start, end, operator, f);
    let comments = &f.comments().unprinted_comments()[..count];
    FormatTrailingComments::Comments(comments).fmt(f);
}

fn trailing_comment_count(
    mut start: u32,
    end: u32,
    operator: u8,
    f: &JavaFormatter<'_, '_>,
) -> usize {
    let comments = f.comments();
    // A comment moved behind the operand already ended the trailing run.
    if comments.moved_comment_at(start).is_some() {
        return 0;
    }
    let source = f.source_text();
    let pending = comments.unprinted_comments();
    let mut before_operator = None;
    for (index, comment) in pending.iter().enumerate() {
        if comment.span.end > end {
            return before_operator.unwrap_or(index);
        }
        if source.contains_newline_between(start, comment.span.start) {
            return index;
        }
        if comment.is_line() || comment.followed_by_newline() {
            return index + 1;
        }
        if before_operator.is_none()
            && source_text::character_end(source.slice_range(start, comment.span.start), operator)
                .is_some()
        {
            before_operator = Some(index);
        }
        start = comment.span.end;
    }
    before_operator.unwrap_or(pending.len())
}

/// Where a conditional sits, which decides how it indents. The test of a
/// conditional is never a conditional without parentheses (JLS §15.25).
#[derive(Clone, Copy)]
enum ConditionalLayout {
    /// This conditional isn't a branch of another conditional.
    ///
    /// ```java
    /// return a ? b : c;
    /// ```
    Root,
    /// Conditional that is the consequent of another conditional.
    ///
    /// ```java
    /// condition1
    ///   ? condition2
    ///     ? consequent2 // <-- consequent and alternate get indented
    ///     : alternate2
    ///   : alternate1;
    /// ```
    NestedConsequent,
    /// Conditional that is the alternate of another conditional.
    ///
    /// The test of a nested alternate is aligned with the parent's `:`.
    ///
    /// ```java
    /// outerCondition
    ///   ? consequent
    ///   : nestedAlternate
    ///       + binary // <- notice how the content is aligned to the `: `
    ///     ? consequentOfNestedAlternate
    ///     : alternateOfNestedAlternate;
    /// ```
    NestedAlternate,
}

impl<'a> AstNode<'_, 'a, ConditionalExpression<'a>> {
    fn layout(&self) -> ConditionalLayout {
        match self.parent() {
            AstNodes::ConditionalExpression(parent) if parent.when_true.span() == self.span => {
                ConditionalLayout::NestedConsequent
            }
            AstNodes::ConditionalExpression(_) => ConditionalLayout::NestedAlternate,
            _ => ConditionalLayout::Root,
        }
    }

    /// Writes the test, whose own operators start their lines one indent
    /// past `around`, the indent of the `?` and `:` past its first line. A
    /// test that is the alternate of another conditional aligns instead.
    fn format_test(&self, around: Option<OperatorIndent>, f: &mut JavaFormatter<'_, 'a>) {
        if let (Some(around), Expression::Binary(_) | Expression::Instanceof(_)) =
            (around, &self.condition)
        {
            f.context_mut().set_operators_around(self.condition.span(), around);
        }
        let condition = self.condition();
        let condition_end = condition.span().end;
        format_content_without_comments_after(&condition, condition_end, f);
        format_trailing_comments(condition_end, self.when_true.span().start, b'?', f);
    }

    /// Writes `? consequent : alternate`, with a line before each operator,
    /// each branch aligned past its operator.
    fn format_consequent_and_alternate(&self, f: &mut JavaFormatter<'_, 'a>) {
        let when_true = self.when_true();
        let when_false = self.when_false();
        let when_true_end = when_true.span().end;
        format_operator_and_break("?", when_true.span(), f);
        format_branch(
            &format_once(|f| {
                format_content_without_comments_after(&when_true, when_true_end, f);
                format_trailing_comments(when_true_end, when_false.span().start, b':', f);
            }),
            f,
        );
        format_operator_and_break(":", when_false.span(), f);
        format_branch(&when_false, f);
    }

    fn write_root(&self, f: &mut JavaFormatter<'_, 'a>) {
        let parent = self.parent();
        let is_header_condition = is_header_condition(parent, self.span);
        // As a member's object, `)` takes a line of its own when the conditional
        // breaks, after the comments that end its last operand's line:
        // ```java
        // (veryLongCondition
        //   ? a
        //   : b // comment
        // ).more
        // ```
        let closes_member_object = parent.is_parenthesized_member_object()
            && !is_header_condition
            && !should_extra_indent(parent.parent(), parent.span());
        write!(
            f,
            [group(&format_once(|f| {
                // A header condition indents its test with its branches.
                let around =
                    if is_header_condition { OperatorIndent::NONE } else { OperatorIndent::INDENT };
                let test = format_once(|f| self.format_test(Some(around), f));
                let tail = format_once(|f| self.format_consequent_and_alternate(f));
                if is_header_condition {
                    wrapped_indent(
                        true,
                        &format_once(|f| {
                            write!(f, [group(&test).first_operand(), tail]);
                        }),
                    )
                    .fmt(f);
                } else if self.stays_after_test(f) {
                    write_after_test_where_it_fits(&self.condition(), &test, &tail, f);
                } else if let Some(operand) =
                    first_operand_with_closing_brackets(&self.condition(), f)
                {
                    // The `?` takes its own line, so the closing brackets
                    // that end the test move in to line up with it.
                    let moved_in = MovedInOperand {
                        span: operand.span(),
                        indent: OperatorIndent::INDENT,
                        layouts: None,
                    };
                    let test = group(&test).first_operand();
                    write_moved_in_operand(&self.condition(), &test, moved_in, f);
                    write!(f, [indent(&tail)]);
                } else {
                    write!(f, [group(&test).first_operand(), indent(&tail)]);
                }
                if closes_member_object {
                    self.format_trailing_comments(f);
                    soft_line_break().fmt(f);
                }
            }))]
        );
    }

    /// Whether the conditional can stay whole on the line of closing brackets
    /// that end its test, the head of a test that is a [chain of two
    /// calls](two_call_chain), or its test's first operand before an operator
    /// that stays there too: an `&&` in place of the `?` would stay there,
    /// and both branches are small expressions on one line.
    fn stays_after_test(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        let test_end = self.condition.span().end;
        let condition = self.condition();
        is_small_one_line_expression(&self.when_true)
            && is_small_one_line_expression(&self.when_false)
            && f.comments()
                .all_comments_in_range(test_end, self.when_true.span().start)
                .next()
                .is_none()
            && (closes_on_own_line(&condition, f)
                || two_call_chain(&condition, f).is_some()
                || operand_that_keeps_its_operator(&condition, f).is_some())
    }
}

/// Writes `test`, the code of `condition`, and `tail`, the
/// `? consequent : alternate` after it, by the first of these layouts that
/// fits: all on one line; the test on one line and each operator on a line
/// of its own; the same with the test broken after the closing brackets
/// that end its first operand, which stay flat; the tail on the line of the
/// closing brackets that end the broken test; or each operator on a line of
/// its own, with the test's closing brackets moved in to line up with them.
///
/// A group that breaks only in the layout with the tail after the brackets
/// tells the code that moves them in which layout prints. A cast moves in
/// only its operand: where the line breaks after its `)`, its operand's
/// lines indent past it already. A [chain of one call](one_call_chain) moves
/// in where it formats, as its call on a line of its own lines up with the
/// operators already. Brackets before an operator that stays after them,
/// and those that end the head of a chain of two calls, which chooses where
/// it breaks, also [break by those groups](BracketsLayouts), as only that
/// layout is measured with them broken; the third layout, which exists only
/// for them, keeps them flat where they fit.
fn write_after_test_where_it_fits<'a>(
    condition: &AstNode<'_, 'a, Expression<'a>>,
    test: &impl Format<'a, JavaFormatContext<'a>>,
    tail: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let operand = operand_that_keeps_its_operator(condition, f);
    let chain = two_call_chain(condition, f);
    let moves_in_itself =
        innermost_cast(condition.inner()).is_some() || one_call_chain(condition, f).is_some();
    let breaks_by_layouts = operand.is_some() || chain.is_some();
    let joined =
        (breaks_by_layouts || moves_in_itself).then(|| f.state().group_id("joined_layout"));
    let layouts = joined.filter(|_| breaks_by_layouts).map(|joined| {
        let flat = f.state().group_id("flat_brackets_layout");
        BracketsLayouts { joined, flat }
    });
    let flat = layouts.map(|layouts| layouts.flat);
    let moved_in = joined.map(|joined| MovedInOperand {
        span: operand.as_ref().map_or(chain.unwrap_or(condition.span()), GetSpan::span),
        indent: OperatorIndent::on_operator_line(joined),
        layouts,
    });
    // A chain of two calls takes the group of its closing brackets, with
    // the layouts that break them.
    let chain_brackets = chain.map(|chain| {
        let group = f.state().group_id("test_brackets");
        (chain, ClosingBrackets { group, layouts })
    });
    let test = format_with(|f| {
        let enclosing = f.context_mut().replace_closing_brackets_group(chain_brackets);
        match moved_in {
            Some(moved_in) => write_moved_in_operand(condition, test, moved_in, f),
            None => test.fmt(f),
        }
        f.context_mut().replace_closing_brackets_group(enclosing);
    });
    let Some(test) = f.intern(&test) else { return };
    let Some(tail) = f.intern(tail) else { return };
    let breaks = test.will_break();
    let test = format_with(|f| f.write_element(test.clone()));
    let tail = format_with(|f| f.write_element(tail.clone()));
    // Writes the groups that tell the layouts apart, of which `breaking`
    // breaks. The others stay flat whatever else breaks, also where the
    // last layout prints without being measured.
    let layout = |breaking: Option<GroupId>| {
        format_with(move |f| {
            for id in [joined, flat].into_iter().flatten() {
                let empty = format_with(|_| {});
                let layout = group(&empty).with_group_id(Some(id));
                if breaking == Some(id) {
                    layout.should_expand(true)
                } else {
                    layout.last_resort()
                }
                .fmt(f);
            }
        })
    };
    let own_lines = format_with(|f| write!(f, [indent(&group(&tail).should_expand(true))]));
    let after_test = format_with(|f| {
        // Brackets that break by `joined` break alone, so the operator and
        // the right side after them are measured flat, as they print.
        let test = group(&test).should_expand(flat.is_none()).fits_last_line(true).first_operand();
        write!(f, [layout(joined), test, indent(&group(&tail))]);
    });
    let moved_in = format_with(|f| {
        let test = group(&test).first_operand();
        if joined.is_some() {
            write!(f, [layout(None), test, own_lines]);
        } else {
            write!(f, [indent(&test), own_lines]);
        }
    });
    if breaks {
        write!(f, [expand_parent(), best_fitting!(after_test, moved_in)]);
        return;
    }
    let one_line = format_with(|f| write!(f, [layout(None), test, indent(&tail)]));
    let test_line = format_with(|f| {
        write!(f, [layout(None), group(&test).first_operand(), own_lines]);
    });
    if flat.is_none() {
        write!(f, [best_fitting!(one_line, test_line, after_test, moved_in)]);
        return;
    }
    let flat_brackets = format_with(|f| {
        let test = group(&test).should_expand(true).first_operand();
        write!(f, [layout(flat), test, own_lines]);
    });
    write!(f, [best_fitting!(one_line, test_line, flat_brackets, after_test, moved_in)]);
}

/// A branch aligns two columns past its `? ` or `: `, or indents with tabs.
fn format_branch<'a>(
    branch: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    if f.options().indent_style.is_space() {
        align(2, branch).fmt(f);
    } else {
        indent(branch).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ConditionalExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let tail = format_once(|f| self.format_consequent_and_alternate(f));
        match self.layout() {
            ConditionalLayout::Root => self.write_root(f),
            // The `dedent` removes the parent's alignment of this consequent, so
            // the `indent` indents it one level past the parent's `?`.
            ConditionalLayout::NestedConsequent => {
                self.format_test(Some(OperatorIndent::NONE), f);
                dedent(&indent(&tail)).fmt(f);
            }
            ConditionalLayout::NestedAlternate => {
                align(2, &format_once(|f| self.format_test(None, f))).fmt(f);
                tail.fmt(f);
            }
        }
    }
}

/// Whether the parentheses at `span` around a conditional break inside, as the
/// object of a member chain that a declaration, an assignment, `return`,
/// `throw`, `yield`, or a unary operator takes whole:
///
/// ```java
/// return (
///   a
///     ? b
///     : c
/// ).member;
/// ```
pub fn should_extra_indent(mut parent: &AstNodes<'_, '_>, mut span: Span) -> bool {
    let start = span;
    loop {
        match parent {
            AstNodes::MethodCall(call) if call.callee.span() == span => {}
            member if member.is_member_object_span(span) => {}
            _ => break,
        }
        span = parent.span();
        parent = parent.parent();
    }
    // Without a member chain there is nothing to indent.
    if span == start {
        return false;
    }
    match parent {
        AstNodes::VariableDeclarator(declarator) => {
            declarator.init.as_ref().is_some_and(|init| init.span() == span)
        }
        AstNodes::AssignmentExpression(assignment) => assignment.value.span() == span,
        AstNodes::ReturnStatement(statement) => {
            statement.value.as_ref().is_some_and(|value| value.span() == span)
        }
        AstNodes::ThrowStatement(statement) => statement.value.span() == span,
        AstNodes::YieldStatement(statement) => statement.value.span() == span,
        AstNodes::UnaryExpression(unary) => unary.operand.span() == span,
        AstNodes::UpdateExpression(update) => update.prefix && update.target.span() == span,
        _ => false,
    }
}
