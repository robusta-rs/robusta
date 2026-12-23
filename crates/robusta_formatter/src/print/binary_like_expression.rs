// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/print/binary_like_expression.rs

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::format_hoisted_leading_comments;
use crate::print::return_or_throw_statement::value_starts_next_line;
use crate::utils::assignment_like::AssignmentLikeLayout;
use crate::utils::is_header_condition;
use crate::utils::member_chain::{
    ClosingBrackets, CodeAfterBrackets, MovedInOperand, call_follows_closing_brackets,
    can_close_on_own_line, closing_brackets_owner, lined_up_chain, operand_that_keeps_its_operator,
    starting_chain, write_after_brackets, write_after_brackets_where_it_fits,
    write_moved_in_operand,
};
use crate::utils::operator_indent::OperatorIndent;
use crate::utils::small_expression::is_small_one_line_expression;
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

    /// Whether the right side is a small expression on one line, or after
    /// `instanceof` a type or a type pattern, so its operator stays after
    /// closing brackets. A text block in it breaks the line before the
    /// operator, as an array literal that breaks does in Oxc.
    fn is_right_small(self) -> bool {
        match self {
            Self::Binary(binary) => is_small_one_line_expression(&binary.rhs),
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

    /// Whether the parent or a side is a binary expression of this kind, so
    /// the operators break together rather than each in a group of its own.
    fn has_same_kind_neighbor(self) -> bool {
        let is_right_same_kind = match self {
            Self::Binary(binary) => self.is_same_kind(&binary.rhs),
            Self::Instanceof(_) => false,
        };
        self.has_same_kind_parent() || self.is_same_kind(&self.left()) || is_right_same_kind
    }

    /// `expression` where it is a binary or `instanceof` expression, also in
    /// [parentheses that hug it](AstNode::hugged_expression), in the arena, as
    /// the parent of the sides formatted after it.
    fn of(expression: &AstNode<'b, 'a, Expression<'a>>, f: &JavaFormatter<'_, 'a>) -> Option<Self> {
        let allocator = f.allocator();
        if let Some(parenthesized) = expression.as_parenthesized() {
            return Self::of(&parenthesized.in_arena(allocator).hugged_expression(f)?, f);
        }
        if let Some(binary) = expression.as_binary() {
            return Some(Self::Binary(binary.in_arena(allocator)));
        }
        Some(Self::Instanceof(expression.as_instanceof()?.in_arena(allocator)))
    }

    /// Whether a comment comes between the left side and the right side.
    fn has_comment_before_right(self, f: &JavaFormatter<'_, 'a>) -> bool {
        f.comments()
            .all_comments_in_range(self.left().span().end, self.right_span().start)
            .next()
            .is_some()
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
            indent: OperatorIndent::NONE,
            is_followed: false,
        };

        if let Some(around) = f.context_mut().take_operators_around(self.span()) {
            // A first operand's own operators, or a conditional's test's,
            // start their lines one indent past the operators around it.
            let indent = around.nested();
            write!(f, [group(&Operands { indent, is_followed: true, ..operands })]);
        } else if (parent.is_parenthesized_member_object()
            || parent.is_parenthesized_unary_operand())
            && !is_header_condition
        {
            // The parentheses of a member's object or a prefix operator's operand
            // group and indent it: `(a + b).c`, `!(a || b)`.
            write!(f, [operands]);
        } else if should_not_indent_if_parent_indents(parent, self.span(), f)
            || should_indent_if_parent_inlines(parent)
        {
            // The code after an assignment's operator or a `->` starts on the
            // operator's line while the group that breaks after the operator
            // stays flat.
            let indent = match f.context_mut().take_assignment_layout(self.span()) {
                Some(AssignmentLikeLayout::FirstThatFits(id)) => {
                    OperatorIndent::on_operator_line(id)
                }
                _ => OperatorIndent::NONE,
            };
            write!(f, [group(&Operands { indent, ..operands })]);
        } else if is_header_condition {
            write!(f, [group(&wrapped_indent(true, &operands))]);
        } else {
            let is_followed = is_followed_by_operator(parent, self.span());
            let indent = OperatorIndent::INDENT;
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

impl<'a> Format<'a, JavaFormatContext<'a>> for Operands<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let left = self.innermost.left();
        let line = self.line_after(&left, self.innermost, f);
        // The chain that starts the operands starts its line where they do.
        if let (Some(id), Some(chain)) = (self.indent.operator_line(), starting_chain(&left)) {
            let layout = AssignmentLikeLayout::FirstThatFits(id);
            f.context_mut().set_assignment_layout(chain.span, layout);
        }
        // A first operand's own operators indent past these.
        let operand = left.without_parentheses();
        if matches!(operand, Expression::Binary(_) | Expression::Instanceof(_)) {
            f.context_mut().set_operators_around(operand.span(), self.indent);
        }
        // Where the code around these operands takes its own line in every
        // layout, their operator still chooses for the brackets, which move in
        // at least as far as that code indents.
        let around = f.context().moved_in_operand_in(left.span());
        if around.is_none_or(|around| around.joined.is_none())
            && self.stays_after_brackets_where_it_fits(&left, line, f)
        {
            let tail = format_once(|f| {
                write_operator_and_right(self.innermost, OperatorLine::Break, None, false, f);
            });
            let around = around.map_or(OperatorIndent::NONE, |moved_in| moved_in.indent);
            let after = CodeAfterBrackets::Operator { indent: self.indent, around };
            write_after_brackets_where_it_fits(&left, &left, &tail, after, f);
            return;
        }
        // The closing brackets that end the first operand move in with the
        // lines inside them to line up with an operator line after them, or
        // with the `?` after a conditional's test that this starts. Where this
        // operator takes the line after them, they line up with it rather
        // than with the operators around these, which indent less.
        let handed = f.context_mut().take_moved_in_operand(left.span());
        // An operator after a call on the brackets' line takes its own line
        // in the layout of the code around these operands that puts it there.
        let line = match line {
            OperatorLine::AfterBrackets { brackets, operator_line, .. } => {
                let own_line = handed.and_then(|handed| {
                    let layout = handed.layouts?.own_line?;
                    Some(OwnLineLayout { layout, cast_line: handed.cast_line })
                });
                OperatorLine::AfterBrackets { brackets, operator_line, own_line }
            }
            line => line,
        };
        let own = (self.indent.indents() && matches!(line, OperatorLine::OwnLine { .. }))
            .then(|| first_operand_with_closing_brackets(&left, f))
            .flatten()
            .map(|operand| MovedInOperand::new(operand.span(), self.indent));
        let moved_in = own.or(handed);
        // A conditional whose `?` can stay after the brackets tells them
        // which of its layouts keeps it there.
        let left_brackets = line.brackets().map(|group| ClosingBrackets {
            group,
            layouts: handed.and_then(|handed| handed.layouts),
        });
        write_brackets_group(
            &left,
            left_brackets,
            |brackets, f| {
                let left_group = format_with(|f| match brackets {
                    Some(brackets) => brackets.write(&left, true, f),
                    None => group(&left).first_operand().fmt(f),
                });
                if let Some(moved_in) = moved_in {
                    write_moved_in_operand(&left, &left_group, moved_in, f);
                } else {
                    write!(f, [left_group]);
                }
            },
            f,
        );
        let right_sides = format_once(|f| self.format_right_sides(line, f));
        self.indent.write(&right_sides, f);
    }
}

impl<'a> Operands<'a, '_> {
    /// The line before the operator of `binary`, after `operand`. After
    /// closing brackets that start their line, the operator stays only before
    /// a small right side, where the operators indent past the brackets and it
    /// has a group of its own, as operators of one kind break together. An
    /// operator that lines up with the brackets stays only where it fits.
    fn line_after(
        &self,
        operand: &AstNode<'_, 'a, Expression<'a>>,
        binary: BinaryLikeExpression<'a, '_>,
        f: &JavaFormatter<'_, 'a>,
    ) -> OperatorLine {
        // An operator nested in an enclosing one's operand follows the same
        // closing brackets, so it reads the group handed to their owner.
        let brackets = |operand: &AstNode<'_, 'a, Expression<'a>>| {
            closing_brackets_owner(operand, f)
                .and_then(|owner| f.context().closing_brackets_group(owner))
                .map_or_else(|| f.state().group_id("binary_operand"), |brackets| brackets.group)
        };
        if binary.is_right_small() && !binary.has_same_kind_neighbor() {
            if self.indent.indents() && can_close_on_own_line(operand, f) {
                let lines_up = lined_up_chain(operand, f).is_some();
                let indent = if lines_up { self.indent.past_indented_lines() } else { self.indent };
                if indent.indents() {
                    let operator_line = indent.operator_line();
                    let brackets = brackets(operand);
                    return OperatorLine::AfterBrackets { brackets, operator_line, own_line: None };
                }
            }
        } else if let Some(operand) = first_operand_with_closing_brackets(operand, f) {
            return OperatorLine::OwnLine { brackets: brackets(&operand) };
        }
        OperatorLine::Break
    }

    /// Whether the operator after `line` and its small right side stay after
    /// a call, or an operator, that stays after the closing brackets that end
    /// `operand` only where they fit there, and otherwise take their own line
    /// with the brackets moved in, where nothing around these operands
    /// chooses among layouts for the brackets. After bare brackets the
    /// operator keeps its column either way.
    fn stays_after_brackets_where_it_fits(
        &self,
        operand: &AstNode<'_, 'a, Expression<'a>>,
        line: OperatorLine,
        f: &JavaFormatter<'_, 'a>,
    ) -> bool {
        let binary = self.innermost;
        if binary.has_comment_before_right(f) {
            return false;
        }
        match line {
            OperatorLine::AfterBrackets { .. } => call_follows_closing_brackets(operand, f),
            OperatorLine::Break => {
                self.indent.indents()
                    && binary.is_right_small()
                    && !binary.has_same_kind_neighbor()
                    && operand_that_keeps_its_operator(operand, f).is_some()
            }
            OperatorLine::OwnLine { .. } => false,
        }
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
        let has_comment = binary.has_comment_before_right(f);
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
        let right_id = next_line.brackets();
        // A joined right side's lines indent from the joined line only where
        // no later operator line would then share their indent.
        let dedents = !has_next && !self.is_followed;
        // The last operand of a header's condition takes the header's group.
        let right_id =
            right_id.or_else(|| f.context_mut().take_last_condition_operand(binary.right_span()));
        let operator_and_right =
            format_once(|f| write_operator_and_right(binary, line, right_id, dedents, f));

        let should_group =
            !(binary.has_same_kind_neighbor() || (self.inside_condition && binary.is_logical()));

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

/// Writes the operator of `binary` after `line`, and its right side, in the
/// group `right_id` of the closing brackets that end it, if any.
fn write_operator_and_right<'a>(
    binary: BinaryLikeExpression<'a, '_>,
    line: OperatorLine,
    right_id: Option<GroupId>,
    dedents: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match binary {
        BinaryLikeExpression::Binary(binary) => {
            let right = binary.rhs();
            let right = format_with(|f| {
                if let Some(id) = right_id {
                    let write = |brackets, f: &mut JavaFormatter<'_, 'a>| match brackets {
                        Some(brackets) => ClosingBrackets::write(brackets, &right, false, f),
                        None => group(&right).fmt(f),
                    };
                    write_brackets_group(&right, Some(ClosingBrackets::new(id)), write, f);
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
    }
}

/// The operand whose closing brackets start the line that `expression` can
/// end on, where that operand breaks inside them: `expression` itself where
/// it [`can_close_on_own_line`], or the first operand of a binary or
/// `instanceof` expression of one operator, also in parentheses, whose small
/// right side stays on that line.
pub fn first_operand_with_closing_brackets<'a, 'b>(
    expression: &AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    if can_close_on_own_line(expression, f) {
        return Some(*expression);
    }
    let binary = BinaryLikeExpression::of(expression, f)?;
    if let BinaryLikeExpression::Binary(binary) = binary
        && binary.lhs().as_binary().is_some_and(|left| should_flatten(binary.op, left.op))
    {
        return None;
    }
    if !binary.is_right_small() || binary.has_comment_before_right(f) {
        return None;
    }
    first_operand_with_closing_brackets(&binary.left(), f)
}

/// The first operand of `expression`, a binary or `instanceof` expression
/// of one operator other than `&&` and `||`, also in parentheses, whose small
/// right side, with no comment before it, stays on the line of closing brackets
/// that end that operand where they break, as an `&&` after the expression
/// would stay.
pub fn operand_before_small_operator<'a, 'b>(
    expression: &AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    let binary = BinaryLikeExpression::of(expression, f)?;
    let stays = !binary.is_logical()
        && binary.is_right_small()
        && !binary.has_same_kind_neighbor()
        && !binary.has_comment_before_right(f);
    stays.then(|| binary.left())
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
pub fn write_brackets_group<'a>(
    operand: &AstNode<'_, 'a, Expression<'a>>,
    brackets: Option<ClosingBrackets>,
    write: impl FnOnce(Option<ClosingBrackets>, &mut JavaFormatter<'_, 'a>),
    f: &mut JavaFormatter<'_, 'a>,
) {
    let owner = brackets.and_then(|brackets| {
        let operand = first_operand_with_closing_brackets(operand, f)?;
        Some((closing_brackets_owner(&operand, f)?, brackets))
    });
    let Some(owner) = owner else {
        write(brackets, f);
        return;
    };
    let shared = f.context().closing_brackets_group(owner.0);
    if shared.is_some_and(|shared| shared.group == owner.1.group) {
        write(None, f);
        return;
    }
    let enclosing = f.context_mut().replace_closing_brackets_group(Some(owner));
    write(None, f);
    if let Some((_, brackets)) = f.context_mut().replace_closing_brackets_group(enclosing) {
        write!(f, [group(&format_with(|_| {})).with_group_id(Some(brackets.group))]);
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

/// Whether the parent indents the expression at `span` already, so its operators do not indent
/// again. `return`, `throw`, and `yield` indent only a value that a comment puts on the next line.
fn should_not_indent_if_parent_indents(
    parent: &AstNodes<'_, '_>,
    span: Span,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    match parent {
        AstNodes::ReturnStatement(_)
        | AstNodes::ThrowStatement(_)
        | AstNodes::YieldStatement(_) => value_starts_next_line(parent.span().start, span.start, f),
        // A conditional's branches align past its `?` and `:`, and so does the
        // test of a conditional that is the alternate of another. The test of any
        // other conditional takes the operators around it.
        AstNodes::ForStatement(_)
        | AstNodes::LambdaExpression(_)
        | AstNodes::SwitchRule(_)
        | AstNodes::ConditionalExpression(_) => true,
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
    /// assignment's operator or a `->`, stays flat. With an `own_line`, as
    /// [`Self::OwnLine`] in that layout of the code around.
    AfterBrackets {
        brackets: GroupId,
        operator_line: Option<GroupId>,
        own_line: Option<OwnLineLayout>,
    },
    /// A line break where the group of the operand before breaks, whose
    /// closing brackets then start their line, and otherwise [`Self::Break`].
    OwnLine { brackets: GroupId },
}

/// The layout of the code around an operator that puts it on its own line.
#[derive(Clone, Copy)]
pub struct OwnLineLayout {
    /// The group that breaks in the layout.
    layout: GroupId,
    /// The group that breaks after the `)` of a cast before the operator.
    /// Where it does, the operator takes its own line only where it does not
    /// fit after the brackets.
    cast_line: Option<GroupId>,
}

impl OwnLineLayout {
    /// `own_line` in the layout, `after_cast_line` in it where the line breaks
    /// after the cast's `)`, and `other` in the other layouts.
    fn write<'a>(
        self,
        own_line: &impl Format<'a, JavaFormatContext<'a>>,
        after_cast_line: &impl Format<'a, JavaFormatContext<'a>>,
        other: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let own_line = format_with(|f| match self.cast_line {
            Some(id) => write!(
                f,
                [
                    if_group_breaks(after_cast_line).with_group_id(Some(id)),
                    if_group_fits_on_line(own_line).with_group_id(Some(id)),
                ]
            ),
            None => own_line.fmt(f),
        });
        write!(
            f,
            [
                if_group_breaks(&own_line).with_group_id(Some(self.layout)),
                if_group_fits_on_line(other).with_group_id(Some(self.layout)),
            ]
        );
    }
}

impl OperatorLine {
    /// The group of the closing brackets before the operator, if any.
    const fn brackets(self) -> Option<GroupId> {
        match self {
            Self::AfterBrackets { brackets, .. } | Self::OwnLine { brackets } => Some(brackets),
            Self::Break => None,
        }
    }

    /// Writes the line break of [`Self::OwnLine`] where its brackets break,
    /// outside the group of the operator and its operand, which is then
    /// measured from the start of its own line. The break does not break the
    /// groups around it, which can stay flat after an operand that breaks.
    fn write_own_line(self, f: &mut JavaFormatter<'_, '_>) {
        let line = hard_line_break().without_expand_parent();
        match self {
            Self::OwnLine { brackets } => {
                write!(f, [if_group_breaks(&line).with_group_id(Some(brackets))]);
            }
            Self::AfterBrackets { brackets, own_line: Some(layout), .. } => {
                let line = if_group_breaks(&line).with_group_id(Some(brackets));
                let empty = format_with(|_| {});
                layout.write(&line, &empty, &empty, f);
            }
            _ => {}
        }
    }

    /// Writes the line, `operator`, and `operand`. Where the operator joins
    /// the line before and `dedents`, the operand's own wrapped lines indent
    /// from that line, so a `dedent` takes back the indent that the operator
    /// lines add. Otherwise they keep that indent, past the operator lines.
    /// After closing brackets, the layouts around are measured with `operand`
    /// flat, so it never breaks to keep the code after it on its line.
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
            Self::AfterBrackets { brackets, operator_line, own_line: Some(layout) } => {
                let Some(operand) = f.intern(operand) else { return };
                let operand = format_with(|f| f.write_element(operand.clone()));
                let write = |line: Self, f: &mut JavaFormatter<'_, 'a>| {
                    line.write_operator_and_operand(operator, &operand, operand_span, dedents, f);
                };
                let own_line = format_with(|f| write(Self::OwnLine { brackets }, f));
                let after = Self::AfterBrackets { brackets, operator_line, own_line: None };
                let after = format_with(|f| write(after, f));
                let after_cast_line = format_with(|f| write(Self::Break, f));
                layout.write(&own_line, &after_cast_line, &after, f);
            }
            Self::AfterBrackets { brackets, operator_line, .. } if !dedents => {
                let joined = space();
                let own_line = soft_line_break_or_space();
                write_after_brackets(brackets, operator_line, &joined, &own_line, f);
                write!(f, [operator, space(), group(&operand).measure_flat()]);
            }
            Self::AfterBrackets { brackets, operator_line, .. } => {
                let Some(operand) = f.intern(&group(&operand).measure_flat()) else { return };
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
