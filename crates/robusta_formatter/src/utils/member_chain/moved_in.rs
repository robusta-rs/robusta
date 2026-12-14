use super::{MemberChain, MemberChainSegment};
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::print::call_like_expression::arguments::{
    arguments_grouped_layout, can_group_array_argument,
};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use robusta_allocator::Vec;
use robusta_ast::Expression;
use robusta_formatter_core::{GroupId, write};
use robusta_span::{GetSpan, Span};

/// The arguments of a call, or an array initializer, that end a broken
/// chain's head where they break onto lines of their own. Broken that way,
/// they move in to line up with the chain's lines after them.
#[derive(Clone, Copy)]
pub struct MovedInBrackets {
    /// The call or the array initializer.
    pub span: Span,
    /// Whether the chain takes a header condition's double indent.
    pub dart: bool,
    /// The group that breaks after an operator, where the brackets end the
    /// head only once it breaks.
    pub where_broken: Option<GroupId>,
}

/// Write `brackets`, the arguments of the call at `span` or the array
/// initializer there, moved in where they end a broken chain's head.
pub fn write_moved_in_brackets<'a>(
    span: Span,
    brackets: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let Some(moved_in) = f.context().moved_in_brackets(span) else {
        brackets.fmt(f);
        return;
    };
    let Some(id) = moved_in.where_broken else {
        wrapped_indent(moved_in.dart, brackets).fmt(f);
        return;
    };
    let Some(brackets) = f.intern(brackets) else { return };
    let brackets = format_with(|f| f.write_element(brackets.clone()));
    write!(
        f,
        [
            if_group_breaks(&wrapped_indent(moved_in.dart, &brackets)).with_group_id(Some(id)),
            if_group_fits_on_line(&brackets).with_group_id(Some(id)),
        ]
    );
}

/// An operand whose closing brackets start its last line, where it breaks
/// inside them, before an operator or a `?` on a line of its own. The
/// brackets move in with the lines inside them to line up with that line.
#[derive(Clone, Copy)]
pub struct MovedInOperand {
    /// The operand.
    pub span: Span,
    /// The group that breaks after an assignment's operator or a `->`, where
    /// the operator lines indent only while it stays flat.
    pub operator_line: Option<GroupId>,
}

/// Writes `formatted`, the code of `node`, with the closing brackets of the
/// operand that `moved_in` names moved in: `node` itself, or an operand
/// inside it, or the head of a chain of two calls, which moves in where it
/// formats.
pub fn write_moved_in_operand<'a>(
    node: &AstNode<'_, 'a, Expression<'a>>,
    formatted: &impl Format<'a, JavaFormatContext<'a>>,
    moved_in: MovedInOperand,
    f: &mut JavaFormatter<'_, 'a>,
) {
    if node.span() == moved_in.span && closes_on_own_line(node, f) {
        write_indented(formatted, moved_in.operator_line, f);
    } else {
        let previous = f.context_mut().moved_in_operand.replace(moved_in);
        formatted.fmt(f);
        f.context_mut().moved_in_operand = previous;
    }
}

/// Writes `content` with its lines after the first indented, with an
/// `operator_line` only while that group stays flat.
pub(super) fn write_indented<'a>(
    content: &impl Format<'a, JavaFormatContext<'a>>,
    operator_line: Option<GroupId>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let Some(id) = operator_line else {
        indent(content).fmt(f);
        return;
    };
    let Some(content) = f.intern(content) else { return };
    let content = format_with(|f| f.write_element(content.clone()));
    write!(
        f,
        [
            if_group_breaks(&content).with_group_id(Some(id)),
            if_group_fits_on_line(&indent(&content)).with_group_id(Some(id))
        ]
    );
}

/// What moves in to line up with a broken chain's lines after its head.
#[derive(Clone, Copy)]
pub(super) enum MovedIn {
    /// The head, with every line after its first.
    Head,
    /// The call's arguments or the array initializer at this span, where they
    /// break onto lines of their own.
    Brackets(Span),
}

impl<'p, 'a> MemberChain<'p, 'a> {
    /// What moves in when the head breaks: the whole head where closing
    /// brackets end it on a line of their own whenever it breaks, or only the
    /// arguments or array initializer that end it where they break onto lines
    /// of their own. Grouping the first argument, or breaking before an array
    /// initializer, ends the head with other code.
    pub(super) fn moved_in(&self, f: &JavaFormatter<'_, 'a>) -> Option<MovedIn> {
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

/// Whether `expression` ends with closing brackets that start their line
/// where it breaks inside them: as [`closes_on_own_line`] tells, or as the
/// head of a chain of two calls, where the second call stays after them.
pub fn can_close_on_own_line<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    if closes_on_own_line(expression, f) {
        return true;
    }
    let Some(call) = expression.as_method_call() else { return false };
    if !matches!(call.target(), Some(Expression::MethodCall(head)) if head.member().is_none()) {
        return false;
    }
    let chain = MemberChain::new(f, call.in_arena(f.allocator()));
    chain.layout.breaks_between_two_calls()
        && !chain.has_comment
        && closes_on_own_line(&chain.head, f)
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
