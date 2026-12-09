// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/print/binary_like_expression.rs

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::format_hoisted_leading_comments;
use crate::utils::assignment_like::AssignmentLikeLayout;
use crate::utils::is_header_condition;
use crate::utils::member_chain::closes_on_own_line;
use robusta_allocator::Allocator;
use robusta_ast::{BinaryExpression, Comment, Expression, InstanceofExpression};
use robusta_formatter_core::{GroupId, write};
use robusta_span::{GetSpan, Span};
use robusta_syntax::operator::BinaryOp;
use robusta_syntax::precedence::{GetPrecedence, Precedence};

/// A binary or `instanceof` expression.
#[derive(Clone, Copy)]
pub enum BinaryLikeExpression<'a, 'b> {
    Binary(&'b AstNode<'b, 'a, BinaryExpression<'a>>),
    Instanceof(&'b AstNode<'b, 'a, InstanceofExpression<'a>>),
}

impl<'a, 'b> BinaryLikeExpression<'a, 'b> {
    fn left(self) -> AstNode<'b, 'a, Expression<'a>> {
        match self {
            Self::Binary(binary) => binary.lhs(),
            Self::Instanceof(instanceof) => instanceof.operand(),
        }
    }

    fn right_span(self) -> Span {
        match self {
            Self::Binary(binary) => binary.rhs.span(),
            Self::Instanceof(instanceof) => instanceof.rhs.span(),
        }
    }

    fn parent(self) -> &'b AstNodes<'b, 'a> {
        match self {
            Self::Binary(binary) => binary.parent(),
            Self::Instanceof(instanceof) => instanceof.parent(),
        }
    }

    /// Whether this is a `&&` or `||` expression. These break apart from the
    /// other operators, `instanceof` among them, in a chain that mixes both.
    fn is_logical(self) -> bool {
        matches!(self, Self::Binary(binary) if is_logical(binary.op))
    }

    /// Whether `expression`, inside any parentheses, is a binary expression of this kind.
    fn is_same_kind(self, expression: &Expression<'_>) -> bool {
        match expression.without_parentheses() {
            Expression::Binary(binary) => is_logical(binary.op) == self.is_logical(),
            Expression::Instanceof(_) => !self.is_logical(),
            _ => false,
        }
    }

    /// Whether the parent, outside any parentheses, is a binary expression of this kind.
    fn has_same_kind_parent(self) -> bool {
        let mut parent = self.parent();
        while let AstNodes::ParenthesizedExpression(parenthesized) = parent {
            parent = parenthesized.parent();
        }
        match parent {
            AstNodes::BinaryExpression(binary) => is_logical(binary.op) == self.is_logical(),
            AstNodes::InstanceofExpression(_) => !self.is_logical(),
            _ => false,
        }
    }

    /// The left side when the chain continues through it, a binary expression
    /// that [`should_flatten`] accepts. It is in the arena, as it is the parent
    /// of the sides formatted after it, so a chain is walked without recursion.
    fn flattened_left(self, allocator: &'b Allocator) -> Option<Self> {
        let Self::Binary(binary) = self else { return None };
        let left = binary.lhs().as_binary()?;
        should_flatten(binary.op, left.op).then(|| Self::Binary(left.in_arena(allocator)))
    }
}

impl GetSpan for BinaryLikeExpression<'_, '_> {
    fn span(&self) -> Span {
        match self {
            Self::Binary(binary) => binary.span,
            Self::Instanceof(instanceof) => instanceof.span,
        }
    }
}

const fn is_logical(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::And | BinaryOp::Or)
}

/// Whether a left operand with `operator` joins the chain of `parent_operator`
/// rather than keeping a group of its own.
fn should_flatten(parent_operator: BinaryOp, operator: BinaryOp) -> bool {
    let precedence = operator.precedence();
    if parent_operator.precedence() != precedence {
        return false;
    }

    match precedence {
        // `a == b == c` reads as `(a == b) == c`
        // `a << 3 << 4` reads as `(a << 3) << 4`
        Precedence::Equals | Precedence::Shift => false,
        Precedence::Multiply => {
            // `a * 3 % 5` reads as `(a * 3) % 5`
            if parent_operator == BinaryOp::Rem || operator == BinaryOp::Rem {
                return false;
            }

            // `a * 3 / 5` reads as `(a * 3) / 5`
            parent_operator == operator
        }
        _ => true,
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for BinaryLikeExpression<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let parent = self.parent();
        let is_header_condition = is_header_condition(parent, self.span());

        let mut innermost = *self;
        let mut depth = 0;
        while let Some(left) = innermost.flattened_left(f.allocator()) {
            innermost = left;
            depth += 1;
        }
        let operands = Operands {
            innermost,
            depth,
            inside_condition: is_header_condition,
            indent: OperatorIndent::None,
            is_followed: false,
        };

        // The parentheses of a member's object or a prefix operator's operand
        // group and indent it: `(a + b).c`, `!(a || b)`.
        if (parent.is_parenthesized_member_object() || parent.is_parenthesized_unary_operand())
            && !is_header_condition
        {
            write!(f, [operands]);
        } else if should_not_indent_if_parent_indents(parent)
            || should_indent_if_parent_inlines(parent)
        {
            // The right side of an assignment, or its conditional's test, starts on the
            // operator's line while the group that breaks after the operator stays flat.
            let indent = match f.context_mut().take_assignment_layout(self.span()) {
                Some((AssignmentLikeLayout::FirstThatFits(id), _)) => {
                    OperatorIndent::OnOperatorLine(id)
                }
                _ => OperatorIndent::None,
            };
            write!(f, [group(&Operands { indent, ..operands })]);
        } else if is_header_condition || takes_whole_indent(parent) {
            write!(f, [group(&wrapped_indent(is_header_condition, &operands))]);
        } else {
            let is_followed = is_followed_by_operator(parent, self.span());
            let indent = OperatorIndent::Indent;
            write!(f, [group(&Operands { indent, is_followed, ..operands })]);
        }
    }
}

/// The operands of a chain of binary expressions that [`should_flatten`]
/// joins, from its innermost one up `depth` levels to its root.
#[derive(Clone, Copy)]
struct Operands<'a, 'b> {
    innermost: BinaryLikeExpression<'a, 'b>,
    depth: usize,
    /// Whether the chain is a header's condition, where `&&` and `||` break together.
    inside_condition: bool,
    indent: OperatorIndent,
    /// Whether an operator outside the chain starts a line after it.
    is_followed: bool,
}

/// Whether the operators of a chain indent past its first operand.
#[derive(Clone, Copy)]
enum OperatorIndent {
    /// They do not, as the parent indents the chain.
    None,
    /// They do, so closing brackets that start a line keep the operator after them.
    Indent,
    /// As [`Self::Indent`] while the group that breaks after an assignment's
    /// operator stays flat, and the chain starts on the operator's line, and
    /// as [`Self::None`] once it breaks.
    OnOperatorLine(GroupId),
}

impl OperatorIndent {
    fn indents(self) -> bool {
        !matches!(self, Self::None)
    }

    /// The group that must stay flat for the operators to indent.
    fn operator_line(self) -> Option<GroupId> {
        match self {
            Self::OnOperatorLine(id) => Some(id),
            Self::None | Self::Indent => None,
        }
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for Operands<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let left = self.innermost.left();
        let mut left_id = None;
        let line = if self.indent.indents() && closes_on_own_line(&left, f) {
            let id = f.state().group_id("binary_left");
            left_id = Some(id);
            OperatorLine::AfterBrackets { brackets: id, operator_line: self.indent.operator_line() }
        } else {
            OperatorLine::Break
        };
        write!(f, [group(&left).with_group_id(left_id).first_operand()]);
        let right_sides = format_once(|f| self.format_right_sides(line, f));
        match self.indent {
            OperatorIndent::None => write!(f, [right_sides]),
            OperatorIndent::Indent => write!(f, [indent(&right_sides)]),
            OperatorIndent::OnOperatorLine(id) => {
                let Some(right_sides) = f.intern(&right_sides) else { return };
                let right_sides = format_with(|f| f.write_element(right_sides.clone()));
                write!(
                    f,
                    [
                        if_group_breaks(&right_sides).with_group_id(Some(id)),
                        if_group_fits_on_line(&indent(&right_sides)).with_group_id(Some(id))
                    ]
                );
            }
        }
    }
}

impl<'a> Operands<'a, '_> {
    /// Writes the right sides, the first one after `line`.
    fn format_right_sides(&self, mut line: OperatorLine, f: &mut JavaFormatter<'_, 'a>) {
        let mut current = self.innermost;
        line = self.format_right_side(current, line, self.depth > 0, f);
        for level in 1..=self.depth {
            let BinaryLikeExpression::Binary(binary) = current else { unreachable!() };
            // A flattened left side prints without its wrapper; the root's wrapper prints its own.
            binary.format_trailing_comments(f);
            current = match binary.parent() {
                AstNodes::BinaryExpression(parent) => BinaryLikeExpression::Binary(parent),
                _ => unreachable!(),
            };
            line = self.format_right_side(current, line, level < self.depth, f);
        }
    }

    /// Writes the operator of `binary` after `line`, and its right side, grouped
    /// on their own unless a neighbor is the same kind of binary expression:
    /// `a + b + c` breaks at every operator together, while the operands of
    /// `a + b` stay together. Returns the line before the next operator, which
    /// `has_next` tells there is.
    fn format_right_side(
        &self,
        binary: BinaryLikeExpression<'a, '_>,
        line: OperatorLine,
        has_next: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> OperatorLine {
        let left_end = binary.left().span().end;
        let right_start = binary.right_span().start;
        let has_comment =
            f.comments().all_comments_in_range(left_end, right_start).next().is_some();
        let line = if has_comment { OperatorLine::Break } else { line };
        // Closing brackets that end the right side keep the next operator too.
        let closes = match binary {
            BinaryLikeExpression::Binary(binary) => {
                self.indent.indents() && has_next && closes_on_own_line(&binary.rhs(), f)
            }
            BinaryLikeExpression::Instanceof(_) => false,
        };
        let right_id = closes.then(|| f.state().group_id("binary_right"));
        // A joined right side's lines indent from the joined line only where
        // no later operator line would then share their indent.
        let dedents = if has_next { closes } else { !self.is_followed };
        let operator_and_right = format_once(|f| match binary {
            BinaryLikeExpression::Binary(binary) => {
                let right = binary.rhs();
                let right = format_with(|f| {
                    if right_id.is_some() {
                        write!(f, [group(&right).with_group_id(right_id)]);
                    } else {
                        right.fmt(f);
                    }
                });
                let span = binary.rhs.span();
                line.write_operator_and_operand(binary.op.as_str(), &right, span, dedents, f);
            }
            BinaryLikeExpression::Instanceof(instanceof) => {
                let right = instanceof.rhs();
                let span = instanceof.rhs.span();
                line.write_operator_and_operand("instanceof", &right, span, dedents, f);
            }
        });

        let is_right_same_kind = match binary {
            BinaryLikeExpression::Binary(node) => binary.is_same_kind(&node.rhs),
            BinaryLikeExpression::Instanceof(_) => false,
        };
        let should_group = !(binary.has_same_kind_parent()
            || binary.is_same_kind(&binary.left())
            || is_right_same_kind
            || (self.inside_condition && binary.is_logical()));

        if should_group {
            // A line comment printed between the sides breaks the line before the operator,
            // as does one moved behind a postfix operator ending the left side.
            let should_break = f.comments().moved_line_comment_at(left_end).is_some()
                || f.comments()
                    .printed_comments()
                    .iter()
                    .rev()
                    .take_while(|comment| {
                        left_end < comment.span.start && right_start > comment.span.end
                    })
                    .any(Comment::is_line);
            write!(f, [group(&operator_and_right).should_expand(should_break)]);
        } else {
            write!(f, [operator_and_right]);
        }
        right_id.map_or(OperatorLine::Break, |brackets| OperatorLine::AfterBrackets {
            brackets,
            operator_line: self.indent.operator_line(),
        })
    }
}

/// Whether an operator of an enclosing binary, `instanceof`, or conditional
/// expression comes after the expression at `span`, which then does not end
/// that expression.
fn is_followed_by_operator(parent: &AstNodes<'_, '_>, span: Span) -> bool {
    match parent {
        AstNodes::BinaryExpression(binary) => {
            binary.lhs.span() == span || is_followed_by_operator(binary.parent(), binary.span)
        }
        AstNodes::InstanceofExpression(_) => true,
        AstNodes::ConditionalExpression(conditional) => {
            conditional.when_false.span() != span
                || is_followed_by_operator(conditional.parent(), conditional.span)
        }
        AstNodes::ParenthesizedExpression(parenthesized) => {
            is_followed_by_operator(parenthesized.parent(), parenthesized.span)
        }
        _ => false,
    }
}

/// Whether the parent indents the expression already, so its operators do not indent again.
fn should_not_indent_if_parent_indents(parent: &AstNodes<'_, '_>) -> bool {
    match parent {
        AstNodes::ForStatement(_) | AstNodes::LambdaExpression(_) => true,
        // The parentheses of a conditional's test break inside, and the
        // conditional decides as if they were absent: `(a || b) ? c : d`.
        AstNodes::ParenthesizedExpression(parenthesized) => {
            parent.is_parenthesized_conditional_test()
                && should_not_indent_if_parent_indents(parenthesized.parent())
        }
        AstNodes::ConditionalExpression(conditional) => {
            !matches!(
                conditional.parent(),
                AstNodes::ReturnStatement(_)
                    | AstNodes::ThrowStatement(_)
                    | AstNodes::YieldStatement(_)
                    | AstNodes::MethodCall(_)
                    | AstNodes::ClassInstanceCreation(_)
                    | AstNodes::QualifiedClassInstanceCreation(_)
                    | AstNodes::ConstructorInvocation(_)
                    | AstNodes::EnumConstant(_)
            ) && !is_header_condition(conditional.parent(), conditional.span)
        }
        _ => false,
    }
}

/// Whether the expression indents as a whole, so the operators of a chain
/// inside it indent past those that join it:
///
/// ```java
/// return firstOperand
///     + secondOperand
///   > limit;
/// ```
///
/// `return`, `throw`, and `yield` take the expression without parentheses of
/// their own, and a header condition's conditional indents its test with its
/// branches.
fn takes_whole_indent(parent: &AstNodes<'_, '_>) -> bool {
    match parent {
        AstNodes::ReturnStatement(_)
        | AstNodes::ThrowStatement(_)
        | AstNodes::YieldStatement(_) => true,
        AstNodes::ConditionalExpression(conditional) => {
            is_header_condition(conditional.parent(), conditional.span)
        }
        _ => false,
    }
}

/// There are cases where the parent decides to inline the element; in
/// these cases the decide to actually break on a new line and indent it.
///
/// This function checks what the parents adheres to this behaviour
fn should_indent_if_parent_inlines(parent: &AstNodes<'_, '_>) -> bool {
    matches!(
        parent,
        AstNodes::AssignmentExpression(_)
            | AstNodes::ElementValuePair(_)
            | AstNodes::VariableDeclarator(_)
    )
}

/// The line break or space before an operator that starts its line, where
/// the expression breaks, unless the line before holds closing brackets.
#[derive(Clone, Copy)]
pub enum OperatorLine {
    /// A line break where the expression breaks.
    Break,
    /// A space where the group of the operand before breaks, whose closing
    /// brackets then start their line, and otherwise [`Self::Break`]. With an
    /// `operator_line`, only while that group, which breaks after an
    /// assignment's operator, stays flat.
    AfterBrackets { brackets: GroupId, operator_line: Option<GroupId> },
}

impl OperatorLine {
    /// Writes the line, `operator`, and `operand`. Where the operator joins
    /// the line before and `dedents`, the operand's own wrapped lines indent
    /// from that line, so a `dedent` takes back the indent that the operator
    /// lines add. Otherwise they keep that indent, past the operator lines.
    pub fn write_operator_and_operand<'a>(
        self,
        operator: &'static str,
        operand: &dyn Format<'a, JavaFormatContext<'a>>,
        operand_span: Span,
        dedents: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        match self {
            Self::Break => {
                format_operator_and_break(operator, operand_span, f);
                operand.fmt(f);
            }
            Self::AfterBrackets { brackets, operator_line } if !dedents => {
                let joined = space();
                let own_line = soft_line_break_or_space();
                write_after_brackets(brackets, operator_line, &joined, &own_line, f);
                write!(f, [operator, space(), operand]);
            }
            Self::AfterBrackets { brackets, operator_line } => {
                let Some(operand) = f.intern(operand) else { return };
                let operand = format_with(|f| f.write_element(operand.clone()));
                let joined =
                    format_with(|f| write!(f, [space(), operator, space(), dedent(&operand)]));
                let own_line = format_with(|f| {
                    write!(f, [soft_line_break_or_space(), operator, space(), operand]);
                });
                write_after_brackets(brackets, operator_line, &joined, &own_line, f);
            }
        }
    }
}

/// `joined` where the `brackets` group breaks and the `operator_line` group,
/// if any, stays flat, and otherwise `own_line`.
fn write_after_brackets<'a>(
    brackets: GroupId,
    operator_line: Option<GroupId>,
    joined: &impl Format<'a, JavaFormatContext<'a>>,
    own_line: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let after_breaks = format_with(|f| match operator_line {
        Some(id) => write!(
            f,
            [
                if_group_fits_on_line(joined).with_group_id(Some(id)),
                if_group_breaks(own_line).with_group_id(Some(id)),
            ]
        ),
        None => joined.fmt(f),
    });
    write!(
        f,
        [
            if_group_breaks(&after_breaks).with_group_id(Some(brackets)),
            if_group_fits_on_line(own_line).with_group_id(Some(brackets)),
        ]
    );
}

/// `<soft break><operator><space>`, with the operand's leading comments
/// hoisted above the operator when one of them ends its line.
pub fn format_operator_and_break<'a>(
    operator: impl Format<'a, JavaFormatContext<'a>>,
    operand_span: Span,
    f: &mut JavaFormatter<'_, 'a>,
) {
    write!(
        f,
        [
            soft_line_break_or_space(),
            format_hoisted_leading_comments(operand_span),
            operator,
            space()
        ]
    );
}
