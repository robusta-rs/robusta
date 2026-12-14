// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/print/binary_like_expression.rs

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::format_hoisted_leading_comments;
use crate::utils::assignment_like::AssignmentLikeLayout;
use crate::utils::member_chain::{
    MovedInOperand, can_close_on_own_line, closing_brackets_owner, starting_chain,
    write_moved_in_operand,
};
use crate::utils::small_expression::is_small_expression;
use crate::utils::{is_call, is_header_condition};
use robusta_allocator::Allocator;
use robusta_ast::{BinaryExpression, Comment, Expression, InstanceofExpression, InstanceofRhs};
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

    /// Whether the right side is a small expression, or after `instanceof`
    /// a type or a type pattern, so its operator stays after closing
    /// brackets.
    fn is_right_small(self) -> bool {
        match self {
            Self::Binary(binary) => is_small_expression(&binary.rhs),
            Self::Instanceof(instanceof) => {
                !matches!(instanceof.rhs, InstanceofRhs::RecordPattern(_))
            }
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
            // The code after an assignment's operator or a `->`, or its conditional's test,
            // starts on the operator's line while the group that breaks after the operator
            // stays flat.
            let indent = match f.context_mut().take_assignment_layout(self.span()) {
                Some(AssignmentLikeLayout::FirstThatFits(id)) => OperatorIndent::OnOperatorLine(id),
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
    /// operator or a `->` stays flat, and the chain starts on the operator's
    /// line, and as [`Self::None`] once it breaks.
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
        let line = self.line_after(&left, self.innermost, f);
        if let OperatorLine::AfterBrackets { brackets, .. } | OperatorLine::OwnLine { brackets } =
            line
        {
            left_id = Some(brackets);
        }
        // The chain that starts the operands starts its line where they do.
        if let (Some(id), Some(chain)) = (self.indent.operator_line(), starting_chain(&left)) {
            let layout = AssignmentLikeLayout::FirstThatFits(id);
            f.context_mut().set_assignment_layout(chain.span, layout);
        }
        // The closing brackets that end the first operand move in with the
        // lines inside them to line up with an operator line after them, or
        // with the `?` after a conditional's test that this starts.
        let moved_in = f.context_mut().take_moved_in_operand(left.span()).or_else(|| {
            if !self.indent.indents() || !self.has_own_line_after_first_operand(line, f) {
                return None;
            }
            let operand = first_operand_with_closing_brackets(&left, f)?;
            Some(MovedInOperand {
                span: operand.span(),
                operator_line: self.indent.operator_line(),
            })
        });
        write_brackets_group(
            &left,
            left_id,
            |id, f| {
                let left_group = group(&left).with_group_id(id).first_operand();
                if let Some(moved_in) = moved_in {
                    write_moved_in_operand(&left, &left_group, moved_in, f);
                } else {
                    write!(f, [left_group]);
                }
            },
            f,
        );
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
    /// The line before the operator of `binary`, after `operand`. After
    /// closing brackets that start their line, the operator stays only before
    /// a small right side, and only where the operators indent; otherwise it
    /// takes its own line.
    fn line_after(
        &self,
        operand: &AstNode<'_, 'a, Expression<'a>>,
        binary: BinaryLikeExpression<'a, '_>,
        f: &JavaFormatter<'_, 'a>,
    ) -> OperatorLine {
        // An operator nested in an enclosing one's operand follows the same
        // closing brackets, so it reads the group handed to their owner.
        let brackets = |operand: &AstNode<'_, 'a, Expression<'a>>| {
            closing_brackets_owner(operand.inner())
                .and_then(|owner| f.context().closing_brackets_group(owner))
                .unwrap_or_else(|| f.state().group_id("binary_operand"))
        };
        if binary.is_right_small() {
            if self.indent.indents() && can_close_on_own_line(operand, f) {
                let operator_line = self.indent.operator_line();
                return OperatorLine::AfterBrackets { brackets: brackets(operand), operator_line };
            }
        } else if let Some(operand) = first_operand_with_closing_brackets(operand, f) {
            return OperatorLine::OwnLine { brackets: brackets(&operand) };
        }
        OperatorLine::Break
    }

    /// Whether an operator takes its own line after the first operand's
    /// closing brackets where they break, with `line` before the first
    /// operator: that one, or a later one after operators that stay on the
    /// line of the brackets.
    fn has_own_line_after_first_operand(
        &self,
        line: OperatorLine,
        f: &JavaFormatter<'_, 'a>,
    ) -> bool {
        match line {
            OperatorLine::Break => return false,
            OperatorLine::OwnLine { .. } => return true,
            OperatorLine::AfterBrackets { .. } => {}
        }
        let mut current = self.innermost;
        for _ in 0..self.depth {
            let BinaryLikeExpression::Binary(binary) = current else { return false };
            let AstNodes::BinaryExpression(parent) = binary.parent() else { return false };
            let parent = BinaryLikeExpression::Binary(parent);
            if !parent.is_right_small() || !can_close_on_own_line(&binary.rhs(), f) {
                return true;
            }
            current = parent;
        }
        false
    }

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
        // A comment keeps the operator off the line of the brackets before.
        let line = match line {
            OperatorLine::AfterBrackets { .. } if has_comment => OperatorLine::Break,
            line => line,
        };
        // The next operator follows the right side as it follows the first operand.
        let next_line = match (binary, binary.parent()) {
            (BinaryLikeExpression::Binary(binary), AstNodes::BinaryExpression(parent))
                if has_next =>
            {
                self.line_after(&binary.rhs(), BinaryLikeExpression::Binary(parent), f)
            }
            _ => OperatorLine::Break,
        };
        let closes = matches!(next_line, OperatorLine::AfterBrackets { .. });
        let right_id = match next_line {
            OperatorLine::AfterBrackets { brackets, .. } | OperatorLine::OwnLine { brackets } => {
                Some(brackets)
            }
            OperatorLine::Break => None,
        };
        // A joined right side's lines indent from the joined line only where
        // no later operator line would then share their indent.
        let dedents = if has_next { closes } else { !self.is_followed };
        // The last operand of a header's condition takes the header's group.
        let right_id =
            right_id.or_else(|| f.context_mut().take_last_condition_operand(binary.right_span()));
        let operator_and_right = format_once(|f| match binary {
            BinaryLikeExpression::Binary(binary) => {
                let right = binary.rhs();
                let right = format_with(|f| {
                    if right_id.is_some() {
                        let write = |id, f: &mut JavaFormatter<'_, 'a>| {
                            write!(f, [group(&right).with_group_id(id)]);
                        };
                        write_brackets_group(&right, right_id, write, f);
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

        line.write_own_line(f);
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
        next_line
    }
}

/// The operand whose closing brackets start the line that `expression` can
/// end on, where that operand breaks inside them: `expression` itself where
/// it [`can_close_on_own_line`], or the first operand of a binary or
/// `instanceof` expression of one operator whose small right side stays on
/// that line.
pub fn first_operand_with_closing_brackets<'a, 'b>(
    expression: &AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    if can_close_on_own_line(expression, f) {
        return Some(*expression);
    }
    let allocator = f.allocator();
    let (binary, left) = if let Some(binary) = expression.as_binary() {
        let binary = binary.in_arena(allocator);
        if binary.lhs().as_binary().is_some_and(|left| should_flatten(binary.op, left.op)) {
            return None;
        }
        (BinaryLikeExpression::Binary(binary), binary.lhs())
    } else {
        let instanceof = expression.as_instanceof()?.in_arena(allocator);
        (BinaryLikeExpression::Instanceof(instanceof), instanceof.operand())
    };
    let left_end = left.span().end;
    if !binary.is_right_small()
        || f.comments().all_comments_in_range(left_end, binary.right_span().start).next().is_some()
    {
        return None;
    }
    first_operand_with_closing_brackets(&left, f)
}

/// Writes `operand` by `write`, which groups it with the id it is given.
/// `brackets` names the group that breaks where closing brackets start the
/// operand's last line: the group around `operand`, or, where those brackets
/// end a method chain in it or follow a cast, the group that the chain or the
/// cast gives it, as only [their owner](closing_brackets_owner) knows which of
/// its breaks leave them there. Where the owner takes no handoff, a flat group
/// takes `brackets`, and no closing brackets start the line. An operator
/// nested in an enclosing one's operand shares its group, which the enclosing
/// one hands to the owner.
fn write_brackets_group<'a>(
    operand: &AstNode<'_, 'a, Expression<'a>>,
    brackets: Option<GroupId>,
    write: impl FnOnce(Option<GroupId>, &mut JavaFormatter<'_, 'a>),
    f: &mut JavaFormatter<'_, 'a>,
) {
    let owner = brackets.and_then(|id| {
        let operand = first_operand_with_closing_brackets(operand, f)?;
        Some((closing_brackets_owner(operand.inner())?, id))
    });
    let Some(owner) = owner else {
        write(brackets, f);
        return;
    };
    if f.context().closing_brackets_group(owner.0) == Some(owner.1) {
        write(None, f);
        return;
    }
    let enclosing = f.context_mut().replace_closing_brackets_group(Some(owner));
    write(None, f);
    if let Some((_, id)) = f.context_mut().replace_closing_brackets_group(enclosing) {
        write!(f, [group(&format_with(|_| {})).with_group_id(Some(id))]);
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
/// `return`, `throw`, and `yield` do not: their value starts on the keyword's line, without
/// parentheses around it.
fn should_not_indent_if_parent_indents(parent: &AstNodes<'_, '_>) -> bool {
    match parent {
        AstNodes::ForStatement(_) | AstNodes::LambdaExpression(_) | AstNodes::SwitchRule(_) => true,
        // The parentheses of a conditional's test break inside, and the
        // conditional decides as if they were absent: `(a || b) ? c : d`.
        AstNodes::ParenthesizedExpression(parenthesized) => {
            parent.is_parenthesized_conditional_test()
                && should_not_indent_if_parent_indents(parenthesized.parent())
        }
        AstNodes::ConditionalExpression(conditional) => {
            let parent = conditional.parent();
            !matches!(
                parent,
                AstNodes::ReturnStatement(_)
                    | AstNodes::ThrowStatement(_)
                    | AstNodes::YieldStatement(_)
            ) && !is_call(parent)
                && !is_header_condition(parent, conditional.span)
        }
        _ => false,
    }
}

/// Whether the expression indents as a whole, as the test of a header
/// condition's conditional does with its branches.
fn takes_whole_indent(parent: &AstNodes<'_, '_>) -> bool {
    match parent {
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
    /// assignment's operator or a `->`, stays flat.
    AfterBrackets { brackets: GroupId, operator_line: Option<GroupId> },
    /// A line break where the group of the operand before breaks, whose
    /// closing brackets then start their line, and otherwise [`Self::Break`].
    OwnLine { brackets: GroupId },
}

impl OperatorLine {
    /// Writes the line break of [`Self::OwnLine`] where its brackets break,
    /// outside the group of the operator and its operand, which is then
    /// measured from the start of its own line. The break does not break the
    /// groups around it, which can stay flat after an operand that breaks.
    fn write_own_line(self, f: &mut JavaFormatter<'_, '_>) {
        if let Self::OwnLine { brackets } = self {
            let line = soft_line_break_or_space();
            let line = group(&line).expand_alone();
            write!(f, [if_group_breaks(&line).with_group_id(Some(brackets))]);
        }
    }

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
            // The line break where the brackets break is written before.
            Self::OwnLine { brackets } => {
                write!(
                    f,
                    [
                        if_group_fits_on_line(&soft_line_break_or_space())
                            .with_group_id(Some(brackets)),
                        format_hoisted_leading_comments(operand_span),
                        operator,
                        space(),
                        operand
                    ]
                );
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
