use super::cast_breaks::{CastBreaks, write_cast_breaks};
use super::closing_brackets::BracketsLayouts;
use super::{MemberChain, MemberChainSegment};
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::print::binary_like_expression::operand_before_small_operator;
use crate::print::call_like_expression::arguments::{
    arguments_grouped_layout, can_group_array_argument,
};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use crate::print::member_expression::MemberLayout;
use crate::print::text_block::{breaks_before_text_block, closing_delimiter_starts_line};
use crate::utils::operator_indent::OperatorIndent;
use robusta_allocator::Vec;
use robusta_ast::{AssignmentExpression, CastExpression, Expression, MethodCall};
use robusta_formatter_core::{GroupId, write};
use robusta_span::{GetSpan, Span};
use std::iter::successors;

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
    /// How far the brackets move in: as far as the operator lines indent.
    pub indent: OperatorIndent,
    /// How far they move in where the code after them stays on their line: as
    /// far as the lines of the code around that code indent.
    pub around: OperatorIndent,
    /// The group that breaks in the layout that keeps the code after the
    /// brackets on their line.
    pub joined: Option<GroupId>,
    /// The layouts that decide whether the brackets break, where the code
    /// after them chooses among layouts.
    pub layouts: Option<BracketsLayouts>,
    /// The groups that tell whether a cast before the brackets breaks.
    pub cast_breaks: Option<CastBreaks>,
    /// The group that breaks after the operator of an assignment that ends
    /// with the brackets, whose lines then indent once already.
    pub assignment_line: Option<GroupId>,
    /// The group that breaks in the layout measured with the value of that
    /// assignment on its operator's line.
    pub joined_value: Option<GroupId>,
}

impl MovedInOperand {
    /// The operand at `span`, whose brackets move in by `indent` before code
    /// that takes its own line in every layout.
    pub const fn new(span: Span, indent: OperatorIndent) -> Self {
        Self {
            span,
            indent,
            around: OperatorIndent::NONE,
            joined: None,
            layouts: None,
            cast_breaks: None,
            assignment_line: None,
            joined_value: None,
        }
    }

    /// The operand where the lines that hold its brackets indent once already.
    pub(super) const fn past_indented_lines(self) -> Self {
        Self {
            indent: self.indent.past_indented_lines(),
            around: self.around.past_indented_lines(),
            ..self
        }
    }

    /// Writes `content`, which ends with the brackets, with its lines after
    /// the first moved in, and one indent less where the line breaks after an
    /// [assignment's operator](Self::assignment_line) or a [cast's
    /// `)`](CastBreaks::line), which indents them already.
    pub fn write<'a>(
        self,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let (line, moved_in) = if let Some(line) = self.assignment_line {
            (line, Self { assignment_line: None, ..self })
        } else if let Some(breaks) = self.cast_breaks {
            (breaks.line, Self { cast_breaks: None, ..self })
        } else {
            self.write_from_first_line(content, f);
            return;
        };
        let Some(content) = f.intern(content) else { return };
        let content = format_with(|f| f.write_element(content.clone()));
        let content: &dyn Format<'a, JavaFormatContext<'a>> = &content;
        let past_line = moved_in.past_indented_lines();
        write!(
            f,
            [
                if_group_breaks(&format_with(|f| past_line.write(&content, f)))
                    .with_group_id(Some(line)),
                if_group_fits_on_line(&format_with(|f| moved_in.write(&content, f)))
                    .with_group_id(Some(line)),
            ]
        );
    }

    /// Writes `content` as [`Self::write`] does where its first line does not
    /// indent past the code around it.
    fn write_from_first_line<'a>(
        self,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let Some(joined) = self.joined else {
            self.indent.write(content, f);
            return;
        };
        let Some(content) = f.intern(content) else { return };
        let content = format_with(|f| f.write_element(content.clone()));
        // Where the operator after a call on their line takes its own line,
        // they line up with it, one indent past the code after it.
        let own_line = self.layouts.and_then(|layouts| layouts.own_line);
        let lined_up = format_with(|f| match own_line {
            Some(id) => write!(
                f,
                [
                    if_group_breaks(&indent(&content)).with_group_id(Some(id)),
                    if_group_fits_on_line(&content).with_group_id(Some(id)),
                ]
            ),
            None => content.fmt(f),
        });
        let moved_in = format_with(|f| self.indent.write(&lined_up, f));
        let content = format_with(|f| self.around.write(&content, f));
        // Where a chain's head stays flat, the code after the chain follows its
        // last call's own brackets, which move in no further than where that
        // code stays on their line.
        if let Some(layouts) = self.layouts {
            let layouts = BracketsLayouts { joined_operator: None, ..layouts };
            layouts.write(&content, &content, &moved_in, f);
            return;
        }
        write!(
            f,
            [
                if_group_breaks(&content).with_group_id(Some(joined)),
                if_group_fits_on_line(&moved_in).with_group_id(Some(joined)),
            ]
        );
    }
}

/// Writes `content`, which ends with the closing brackets of the operand that
/// `moved_in` describes, moved in where there is one.
pub fn write_moved_in<'a>(
    content: &impl Format<'a, JavaFormatContext<'a>>,
    moved_in: Option<MovedInOperand>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match moved_in {
        Some(moved_in) => moved_in.write(content, f),
        None => content.fmt(f),
    }
}

/// Writes `formatted`, the code of `node`, with the closing brackets of the
/// operand that `moved_in` names moved in: `node` itself, or an operand
/// inside it, or the head of a chain of two calls, which moves in where it
/// formats. Behind a cast or an assignment they move in where it formats its
/// operand or its value, and from another chain that can break before a call,
/// also behind a prefix operator, where the chain formats.
pub fn write_moved_in_operand<'a>(
    node: &AstNode<'_, 'a, Expression<'a>>,
    formatted: &impl Format<'a, JavaFormatContext<'a>>,
    mut moved_in: MovedInOperand,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let owner = (node.span() == moved_in.span)
        .then(|| {
            outermost_assignment(node.inner())
                .or_else(|| innermost_cast_or_assignment(node.inner()).map(GetSpan::span))
                .or_else(|| chain_that_moves_in(node, f))
        })
        .flatten();
    if let Some(owner) = owner {
        moved_in.span = owner;
    }
    if moved_in.cast_breaks.is_none() {
        moved_in.cast_breaks = write_cast_breaks(node.inner(), f);
    }
    if owner.is_none() && node.span() == moved_in.span && closes_on_own_line(node, f) {
        moved_in.write(formatted, f);
    } else {
        let previous = f.context_mut().moved_in_operand.replace(moved_in);
        formatted.fmt(f);
        f.context_mut().moved_in_operand = previous;
    }
}

/// The span of the chain that `expression` is, also in parentheses or behind a
/// prefix operator, that can break before a call, and so moves its closing
/// brackets in itself: a call on a line of its own indents already.
fn chain_that_moves_in<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    last_call_chain(expression, f)
        .or_else(|| one_call_chain(expression, f))
        .or_else(|| two_call_chain(expression, f))
}

/// The span of the chain of one call that can break before it, which
/// `expression` is, also in parentheses or behind a prefix operator. It moves
/// its closing brackets in itself, only where the call stays on the line of
/// its head.
pub fn one_call_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    if let Some(unary) = expression.as_unary() {
        return one_call_chain(&unary.operand(), f);
    }
    if let Some(parenthesized) = expression.as_parenthesized() {
        return one_call_chain(&parenthesized.hugged_expression(f)?, f);
    }
    let call = expression.as_method_call().filter(|call| call.member().is_some())?;
    MemberChain::new(f, call.in_arena(f.allocator())).is_one_call_chain(f).then_some(call.span)
}

/// Whether a call follows the closing brackets that end the head of the
/// chain that `expression` is, or a prefix operator or a cast applies to, and
/// stays on their line where they break: a [chain of two
/// calls](two_call_chain) or a [chain of one call](one_call_after_brackets).
pub fn call_follows_closing_brackets<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    two_call_chain(expression, f).is_some() || one_call_after_brackets(expression, f).is_some()
}

/// The span of the chain of one call, which `expression` is or a prefix
/// operator or a cast with no comment before its operand applies to, whose
/// head is not a name, so its call stays on the line of the closing brackets
/// that end the head where they break. Like a [chain of two
/// calls](two_call_chain), it chooses whether they break, so it takes their
/// group.
pub fn one_call_after_brackets<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    chain_behind_operators(expression, f, &|call| {
        if !has_brackets(call.inner()) {
            return false;
        }
        let chain = MemberChain::new(f, call.in_arena(f.allocator()));
        chain.is_one_call_chain(f) && !chain.head_is_name()
    })
}

/// The [operand before a small operator](operand_before_small_operator)
/// whose closing brackets keep that operator on their line where they break.
pub fn operand_that_keeps_its_operator<'a, 'b>(
    expression: &AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    operand_before_small_operator(expression, f)
        .filter(|left| keeps_code_after_closing_brackets(left, f))
}

/// Whether `expression` tells which of the layouts of the code after it keep
/// that code on the line of its closing brackets. They start that line
/// whenever it breaks, or it is a chain whose [last call follows those of its
/// head](call_follows_closing_brackets), which chooses whether they break.
/// Another chain that can break between its calls instead does not tell.
pub fn keeps_code_after_closing_brackets<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    closes_on_own_line(expression, f)
        || (call_follows_closing_brackets(expression, f) && can_close_on_own_line(expression, f))
}

/// The span of the chain of two calls, which `expression` is or a prefix
/// operator or a cast with no comment before its operand applies to, whose
/// head ends with closing brackets that keep the second call on their line
/// where they break. It chooses whether they break, so it takes their group.
pub fn two_call_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    chain_behind_operators(expression, f, &|call| {
        has_brackets(call.inner())
            && MemberChain::new(f, call.in_arena(f.allocator())).closes_before_second_call(f)
    })
}

/// The span of the chain, which `expression` is or a prefix operator or a
/// cast with no comment before its operand applies to, that breaks before its
/// calls, and whose last call's arguments close on their own line where they
/// break.
pub fn last_call_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    chain_behind_operators(expression, f, &|call| {
        // Without arguments, the last call ends with no brackets to break.
        !call.args.is_empty()
            && MemberChain::new(f, call.in_arena(f.allocator())).closes_in_its_last_call(f)
    })
}

/// The span of the [chain that closes in its last call](last_call_chain) and
/// breaks before that call wherever it breaks inside it, as one of more than
/// one call does unless it breaks only between two calls, or only a body in
/// that call breaks. Its closing brackets then line up with its calls' lines,
/// and so with an operator on a line of its own that indents once.
pub fn lined_up_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    chain_behind_operators(expression, f, &|call| {
        let chain = MemberChain::new(f, call.in_arena(f.allocator()));
        chain.closes_in_its_last_call(f)
            && !chain.is_one_call_chain(f)
            && !chain.breaks_between_two_calls(f)
    })
}

/// The span of the chain, which `expression` is or a prefix operator or a
/// cast with no comment before its operand applies to, also as [the value of
/// an assignment](value_with_closing_brackets) or in [parentheses that hug
/// it](AstNode::hugged_expression), where `matches` holds for its last call.
fn chain_behind_operators<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
    matches: &dyn Fn(AstNode<'_, 'a, MethodCall<'a>>) -> bool,
) -> Option<Span> {
    if let Some(unary) = expression.as_unary() {
        return chain_behind_operators(&unary.operand(), f, matches);
    }
    if let Some(parenthesized) = expression.as_parenthesized() {
        return chain_behind_operators(&parenthesized.hugged_expression(f)?, f, matches);
    }
    if let Some(cast) = expression.as_cast() {
        return (!has_comment_before_cast_operand(&cast, f))
            .then(|| chain_behind_operators(&cast.operand(), f, matches))
            .flatten();
    }
    if let Some(assignment) = expression.as_assignment() {
        return chain_behind_operators(&value_with_closing_brackets(&assignment, f)?, f, matches);
    }
    let call = expression.as_method_call().filter(|call| call.member().is_some())?;
    let span = call.span;
    matches(call).then_some(span)
}

/// Writes `formatted`, the code of `operand`, a cast's operand, with its
/// closing brackets moved in as `moved_in` says. A [chain that can break before
/// a call](chain_that_moves_in) moves them in where it formats.
pub fn write_moved_in_cast_operand<'a>(
    operand: &AstNode<'_, 'a, Expression<'a>>,
    formatted: &impl Format<'a, JavaFormatContext<'a>>,
    moved_in: MovedInOperand,
    f: &mut JavaFormatter<'_, 'a>,
) {
    if let Some(span) = chain_that_moves_in(operand, f) {
        let moved_in = MovedInOperand { span, ..moved_in };
        let previous = f.context_mut().moved_in_operand.replace(moved_in);
        formatted.fmt(f);
        f.context_mut().moved_in_operand = previous;
    } else {
        moved_in.write(formatted, f);
    }
}

/// What moves in to line up with a broken chain's lines after its head.
#[derive(Clone, Copy)]
pub(super) enum MovedIn {
    /// The head, with every line after its first.
    Head,
    /// The closing brackets that end the assignment that the head holds in
    /// parentheses, where they start their line.
    Assignment,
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
        let arguments = if let Some(last) = self.tail[0].start.checked_sub(1) {
            let MemberChainSegment::Method(call, _) = self.segments[last] else { return None };
            call.args()
        } else if let Some(array) = self.head.as_array_creation() {
            let init = array.init.as_ref()?;
            return can_group_array_argument(init.span, init.elements.is_empty(), f)
                .then_some(MovedIn::Brackets(init.span));
        } else if let Some(arguments) = self.head_arguments(f) {
            arguments
        } else {
            let holds_assignment = outermost_assignment(self.head.inner()).is_some();
            let moved_in = if holds_assignment { MovedIn::Assignment } else { MovedIn::Head };
            return closes_on_own_line(&self.head, f).then_some(moved_in);
        };
        if !can_break_before_closing_parenthesis(&arguments, f) {
            None
        } else if groups_first_argument(&arguments, f) {
            Some(MovedIn::Brackets(arguments.parent().span()))
        } else {
            Some(MovedIn::Head)
        }
    }

    /// Writes `head`, the code of the chain's head, with the closing brackets
    /// that end an assignment it holds moved in where `moved_in` says so.
    pub(super) fn write_head(
        &self,
        head: &impl Format<'a, JavaFormatContext<'a>>,
        moved_in: Option<MovedIn>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        if !matches!(moved_in, Some(MovedIn::Assignment)) {
            head.fmt(f);
            return;
        }
        let indent = OperatorIndent::INDENT;
        let indent = if self.dart() { indent.nested() } else { indent };
        let moved_in = MovedInOperand::new(self.head.span(), indent);
        write_moved_in_operand(&self.head, head, moved_in, f);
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

    /// Whether a chain of one call ends with closing brackets that start
    /// their line whenever it breaks: it breaks before the call only where
    /// nothing else fits, and its head and the call's arguments break, if at
    /// all, only inside closing brackets that then start their line.
    fn closes_on_own_line(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        let separated = self.separates_members(f);
        if self.calls().nth(1).is_some()
            || (self.layout.can_break(separated)
                && (separated || !self.layout.breaks_before_one_call()))
        {
            return false;
        }
        let head = self.head_object(f);
        let head_breaks = !is_name(head.inner());
        // A head that holds an assignment can break after its operator instead.
        if head_breaks
            && (outermost_assignment(head.inner()).is_some() || !closes_on_own_line(&head, f))
        {
            return false;
        }
        let args = self.root().args();
        if args.is_empty() { head_breaks } else { arguments_close_on_own_line(&args, f) }
    }

    /// Whether the chain is one of one call that can break before it.
    fn is_one_call_chain(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        !self.separates_members(f) && self.layout.breaks_before_one_call()
    }

    /// Whether the chain is one of two calls that can break between them.
    fn breaks_between_two_calls(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        !self.separates_members(f) && self.layout.breaks_between_two_calls()
    }

    /// Whether the head is a name, or fields after one, which hold no brackets.
    pub(super) fn head_is_name(&self) -> bool {
        is_name(self.head.inner())
    }

    /// The head without the field accesses after its object.
    fn head_object(&self, f: &JavaFormatter<'_, 'a>) -> AstNode<'p, 'a, Expression<'a>> {
        let mut head = self.head;
        while let Some(access) = head.as_field_access() {
            head = access.in_arena(f.allocator()).target();
        }
        head
    }

    /// Whether the chain ends with closing brackets that start their line
    /// where it breaks inside them: as [`Self::closes_on_own_line`] tells, or
    /// those that end the head of a chain of two calls, where the second call
    /// stays after them, or [those of its last call](Self::closes_in_its_last_call).
    fn can_close_on_own_line(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        self.closes_on_own_line(f)
            || self.closes_before_second_call(f)
            || self.closes_in_its_last_call(f)
    }

    /// Whether the chain is one of two calls that breaks between them, whose
    /// head ends with closing brackets that keep the second call on their
    /// line where they break.
    fn closes_before_second_call(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        self.breaks_between_two_calls(f) && matches!(self.moved_in(f), Some(MovedIn::Head))
    }

    /// Whether the chain breaks before its calls, and its last call's
    /// arguments close on their own line where they break. In a chain of two
    /// calls, brackets that end its head break before those.
    pub(super) fn closes_in_its_last_call(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        self.layout.can_break(self.separates_members(f))
            && (!self.breaks_between_two_calls(f) || self.moved_in(f).is_none())
            && arguments_close_on_own_line(&self.root().args(), f)
    }
}

/// Whether `expression` ends with closing brackets that start their line
/// whenever it breaks, so the code after them can follow them: those of a
/// call, class instance creation, array initializer, or access to an element
/// of a [named](is_name) array, with nothing before them that breaks instead,
/// parentheses that break inside, close a conditional, or hug an expression
/// that ends so, or a text block's closing `"""` that starts its line, also
/// behind a prefix operator, a cast with no comment before its operand, or [an
/// assignment](value_with_closing_brackets). A cast can break after its `)`
/// instead, and an assignment after its operator, so behind one they start
/// their line only where the group that [its operand or its value
/// takes](closing_brackets_owner) breaks.
pub fn closes_on_own_line<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    if let Some(call) = expression.as_method_call() {
        if call.member().is_none() {
            arguments_close_on_own_line(&call.args(), f)
        } else {
            has_brackets(call.inner())
                && MemberChain::new(f, call.in_arena(f.allocator())).closes_on_own_line(f)
        }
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
    } else if let Some(creation) = expression.as_array_creation() {
        creation.init.as_ref().is_some_and(|init| {
            let (start, end) = (creation.span.start, init.span.start);
            can_group_array_argument(init.span, init.elements.is_empty(), f)
                && !f.comments().has_any_comment_in_range(start, end)
        })
    } else if let Some(access) = expression.as_array_access() {
        let bracket_end = f.comments().position_after_character(access.array.span().end, b'[');
        is_name_on_one_line(&access.array())
            && !f.comments().has_any_comment_in_range(access.span.start, bracket_end)
    } else if let Some(unary) = expression.as_unary() {
        closes_behind_prefix_operator(unary.span.start, &unary.operand(), f)
    } else if let Some(cast) = expression.as_cast() {
        !has_comment_before_cast_operand(&cast, f) && closes_on_own_line(&cast.operand(), f)
    } else if let Some(assignment) = expression.as_assignment() {
        value_with_closing_brackets(&assignment, f)
            .is_some_and(|value| closes_on_own_line(&value, f))
    } else if let Expression::StringLiteral(literal) = expression.inner() {
        literal.is_text_block() && closing_delimiter_starts_line(literal, f)
    } else {
        expression.as_parenthesized().is_some_and(|expression| expression.closes_on_own_line(f))
    }
}

/// Whether a prefix operator ends with `operand`'s closing brackets, with no
/// comment from `start` to the operand.
fn closes_behind_prefix_operator<'a>(
    start: u32,
    operand: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    !f.comments().has_any_comment_in_range(start, operand.span().start)
        && closes_on_own_line(operand, f)
}

/// Whether a comment comes between the types of `cast` and its operand. One
/// inside the parentheses before the types stays there.
fn has_comment_before_cast_operand(cast: &CastExpression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    let types_end = cast.additional_bounds.last().map_or(cast.ty.span(), GetSpan::span).end;
    f.comments().has_any_comment_in_range(types_end, cast.operand.span().start)
}

/// The value of `assignment` where it can start on the operator's line, with no
/// comment before it, and its closing brackets start their line wherever it
/// breaks there. Another assignment can break after its own operator instead,
/// and a chain can break inside a [call that follows the
/// brackets](call_follows_closing_brackets).
fn value_with_closing_brackets<'a, 'b>(
    assignment: &'b AstNode<'_, 'a, AssignmentExpression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    let (start, end) = (assignment.target.span().end, assignment.value.span().start);
    let starts_there = !f.comments().has_any_comment_in_range(start, end)
        && !breaks_before_text_block(&assignment.value, f)
        && outermost_assignment(&assignment.value).is_none();
    let value = starts_there.then(|| assignment.value())?;
    (!call_follows_closing_brackets(&value, f)).then_some(value)
}

/// The span of the code that takes the group of the closing brackets that
/// end `expression`, as only it knows which of its breaks leave them on a
/// line of their own: a method chain, also in parentheses or behind a prefix
/// operator, a chain behind a cast that breaks inside its head, [of two
/// calls](two_call_chain) or [of one](one_call_after_brackets), or [its last
/// call](last_call_chain), a chain that ends an assignment, or else the
/// innermost cast or assignment before them, which groups its operand or its
/// value with it.
pub fn closing_brackets_owner<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    match expression.inner() {
        Expression::MethodCall(call) => call.member().is_some().then_some(call.span),
        Expression::Unary(_) => closing_brackets_owner(&expression.as_unary()?.operand(), f),
        Expression::Parenthesized(_) => {
            closing_brackets_owner(&expression.as_parenthesized()?.hugged_expression(f)?, f)
        }
        Expression::Cast(_) => two_call_chain(expression, f)
            .or_else(|| one_call_after_brackets(expression, f))
            .or_else(|| last_call_chain(expression, f))
            .or_else(|| innermost_cast_or_assignment(expression.inner()).map(GetSpan::span)),
        Expression::Assignment(assignment) => {
            closing_brackets_owner(&expression.as_assignment()?.value(), f)
                .or(Some(assignment.span))
        }
        _ => None,
    }
}

/// `expression` and each operand inside it that ends where it does: what
/// parentheses hold, or a prefix operator, a cast, or an assignment applies to.
pub(super) fn operands_before_brackets<'e, 'a>(
    expression: &'e Expression<'a>,
) -> impl Iterator<Item = &'e Expression<'a>> {
    successors(Some(expression), |expression| match expression {
        Expression::Unary(unary) => Some(&unary.operand),
        Expression::Parenthesized(parenthesized) => Some(&parenthesized.expression),
        Expression::Cast(cast) => Some(&cast.operand),
        Expression::Assignment(assignment) => Some(&assignment.value),
        _ => None,
    })
}

/// The innermost cast or assignment that `expression` is, or that parentheses
/// hold, or a prefix operator or another cast or assignment applies to.
pub fn innermost_cast_or_assignment<'e, 'a>(
    expression: &'e Expression<'a>,
) -> Option<&'e Expression<'a>> {
    operands_before_brackets(expression)
        .filter(|expression| matches!(expression, Expression::Cast(_) | Expression::Assignment(_)))
        .last()
}

/// The span of the outermost assignment that `expression` is, or that
/// parentheses hold, or a prefix operator or a cast applies to.
pub fn outermost_assignment(expression: &Expression<'_>) -> Option<Span> {
    operands_before_brackets(expression)
        .find(|expression| matches!(expression, Expression::Assignment(_)))
        .map(GetSpan::span)
}

/// Whether `expression` ends with closing brackets that start their line
/// where it breaks inside them: as [`closes_on_own_line`] tells, or as a
/// [chain of two calls](two_call_chain) whose head ends with them, where the
/// second call stays after them, or as a [chain that breaks before its
/// calls](last_call_chain) too, where its last call's arguments break.
pub fn can_close_on_own_line<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    match expression.as_method_call() {
        Some(call) if call.member().is_some() => {
            has_brackets(call.inner())
                && MemberChain::new(f, call.in_arena(f.allocator())).can_close_on_own_line(f)
        }
        _ => {
            closes_on_own_line(expression, f)
                || two_call_chain(expression, f).is_some()
                || last_call_chain(expression, f).is_some()
        }
    }
}

/// Whether the chain that `call` ends holds brackets that can start its last
/// line: the call's arguments, or a call, class instance creation, or
/// parentheses before it. Names before an empty argument list hold none, which
/// tells so without building the chain.
fn has_brackets(call: &MethodCall<'_>) -> bool {
    !call.args.is_empty() || call.target().is_some_and(|target| !is_name(target))
}

/// Whether `expression` is a name, or fields after one, which hold no
/// brackets: an identifier, `this`, a qualified `this`, or a class literal.
fn is_name(mut expression: &Expression<'_>) -> bool {
    while let Expression::FieldAccess(access) = expression {
        expression = &access.target;
    }
    matches!(
        expression,
        Expression::Identifier(_)
            | Expression::This(_)
            | Expression::QualifiedThis(_)
            | Expression::ClassLiteral(_)
    )
}

/// Whether `expression` is a [name](is_name) that the line does not break
/// before a field of.
fn is_name_on_one_line(expression: &AstNode<'_, '_, Expression<'_>>) -> bool {
    is_name(expression.inner())
        && match expression.inner() {
            Expression::FieldAccess(access) => matches!(
                MemberLayout::new(Some(&access.target), expression.parent(), false),
                MemberLayout::NoBreak
            ),
            _ => true,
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
        && arguments_grouped_layout(args, 0..args.len(), f)
            .is_some_and(GroupedCallArgumentLayout::is_grouped_first)
}
