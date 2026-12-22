use super::{MemberChain, MemberChainSegment};
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::print::binary_like_expression::{OperatorIndent, operand_before_small_operator};
use crate::print::call_like_expression::arguments::{
    arguments_grouped_layout, can_group_array_argument,
};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use crate::print::text_block::closing_delimiter_starts_line;
use robusta_allocator::Vec;
use robusta_ast::{CastExpression, Expression, MethodCall};
use robusta_formatter_core::{FormatElements, GroupId, best_fitting, write};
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

/// The group that breaks where closing brackets start the last line of the
/// code it holds, which the code after them reads to follow them.
#[derive(Clone, Copy)]
pub struct ClosingBrackets {
    pub group: GroupId,
    /// The layouts of the code after the brackets that decide whether they
    /// break, where it chooses among layouts.
    pub layouts: Option<BracketsLayouts>,
}

/// The groups that tell closing brackets which layout of the code after
/// them prints, each broken only in its own layout. In the other layouts
/// the brackets break where they do not fit.
#[derive(Clone, Copy)]
pub struct BracketsLayouts {
    /// The layout that keeps the code after the brackets on their line. It
    /// is measured with them broken, so it prints them broken.
    pub joined: GroupId,
    /// The layout that breaks the code after the brackets as it breaks
    /// without them. It is measured with them flat, so it is chosen only
    /// where they fit flat.
    pub flat: GroupId,
}

impl BracketsLayouts {
    /// Writes `joined`, `flat`, or `other`, as the layout that prints is the
    /// joined one, the flat one, or another.
    pub fn write<'a>(
        self,
        joined: &impl Format<'a, JavaFormatContext<'a>>,
        flat: &impl Format<'a, JavaFormatContext<'a>>,
        other: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let not_joined = format_with(|f| {
            write!(
                f,
                [
                    if_group_breaks(flat).with_group_id(Some(self.flat)),
                    if_group_fits_on_line(other).with_group_id(Some(self.flat)),
                ]
            );
        });
        write!(
            f,
            [
                if_group_breaks(joined).with_group_id(Some(self.joined)),
                if_group_fits_on_line(&not_joined).with_group_id(Some(self.joined)),
            ]
        );
    }
}

impl ClosingBrackets {
    /// The brackets of the group `id`, whatever the layout.
    pub const fn new(group: GroupId) -> Self {
        Self { group, layouts: None }
    }

    /// Writes `content` in the brackets' group, which is a
    /// [first operand](robusta_formatter_core::builders::Group::first_operand)
    /// where `first_operand` says so.
    pub fn write<'a>(
        self,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        first_operand: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let Some(layouts) = self.layouts else {
            self.group(content, first_operand).fmt(f);
            return;
        };
        let content = f.intern(content);
        let content = format_with(|f| {
            if let Some(content) = &content {
                f.write_element(content.clone());
            }
        });
        // Broken, the group does not break the groups around it, which
        // print it only in the joined layout.
        let joined = self.group(&content, first_operand).expand_alone();
        let flat = self.group(&content, first_operand).measure_flat();
        let other = self.group(&content, first_operand);
        layouts.write(&joined, &flat, &other, f);
    }

    fn group<'c, 'a>(
        self,
        content: &'c impl Format<'a, JavaFormatContext<'a>>,
        first_operand: bool,
    ) -> robusta_formatter_core::builders::Group<'c, 'a, JavaFormatContext<'a>> {
        let group = group(content).with_group_id(Some(self.group));
        if first_operand { group.first_operand() } else { group }
    }
}

/// Writes `content` in the group of `brackets`, where there is one, for the
/// code after a chain or cast whose closing brackets start its last line
/// where that group breaks.
pub fn write_closing_brackets_group<'a>(
    content: &impl Format<'a, JavaFormatContext<'a>>,
    brackets: Option<ClosingBrackets>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match brackets {
        Some(brackets) => brackets.write(content, false, f),
        None => content.fmt(f),
    }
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
    /// The group that breaks in the layout that keeps the code after the
    /// brackets on their line, where they do not move in.
    pub joined: Option<GroupId>,
    /// The layouts that decide whether the brackets break, where the code
    /// after them chooses among layouts.
    pub layouts: Option<BracketsLayouts>,
}

impl MovedInOperand {
    /// Writes `content`, which ends with the brackets, with its lines after
    /// the first moved in.
    pub fn write<'a>(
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
        let moved_in = format_with(|f| self.indent.write(&content, f));
        write!(
            f,
            [
                if_group_breaks(&content).with_group_id(Some(joined)),
                if_group_fits_on_line(&moved_in).with_group_id(Some(joined)),
            ]
        );
    }
}

/// Writes `formatted`, the code of `node`, with the closing brackets of the
/// operand that `moved_in` names moved in: `node` itself, or an operand
/// inside it, or the head of a chain of two calls, which moves in where it
/// formats. Behind a cast they move in where the cast formats its operand,
/// and from a [chain of one call](one_call_chain) or of two calls behind a
/// prefix operator where the chain formats.
pub fn write_moved_in_operand<'a>(
    node: &AstNode<'_, 'a, Expression<'a>>,
    formatted: &impl Format<'a, JavaFormatContext<'a>>,
    mut moved_in: MovedInOperand,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let owner = (node.span() == moved_in.span)
        .then(|| {
            innermost_cast(node.inner())
                .or_else(|| one_call_chain(node, f))
                .or_else(|| two_call_chain(node, f))
        })
        .flatten();
    if let Some(owner) = owner {
        moved_in.span = owner;
    }
    if owner.is_none() && node.span() == moved_in.span && closes_on_own_line(node, f) {
        moved_in.write(formatted, f);
    } else {
        let previous = f.context_mut().moved_in_operand.replace(moved_in);
        formatted.fmt(f);
        f.context_mut().moved_in_operand = previous;
    }
}

/// The code after closing brackets that [`write_after_brackets_where_it_fits`]
/// places.
#[derive(Clone, Copy)]
pub enum CodeAfterBrackets {
    /// A conditional's `? consequent : alternate`, one indent past its test,
    /// whose operators take their own lines wherever the test breaks.
    Conditional,
    /// A binary operator and its right side, in a group of their own, which
    /// indent as far as the operator lines do.
    Operator(OperatorIndent),
}

impl CodeAfterBrackets {
    const fn indent(self) -> OperatorIndent {
        match self {
            Self::Conditional => OperatorIndent::INDENT,
            Self::Operator(indent) => indent,
        }
    }
}

/// Writes `code`, the code of `operand`, and `tail`, the code after it with
/// a line before each of its operators, which `after` describes, by the
/// first of these layouts that fits: all on one line; `code` on one line and
/// each operator on a line of its own; `code` broken after the closing
/// brackets that end its first operand, which stay flat, with `tail` broken
/// as it breaks without them; `tail` on the line of the closing brackets
/// that end the broken code; or each operator on a line of its own, with
/// those brackets moved in to line up with them.
///
/// A group that breaks only in the layout with `tail` after the brackets
/// tells the code that moves them in which layout prints. A cast moves in
/// only its operand: where the line breaks after its `)`, its operand's
/// lines indent past it already. A [chain of one call](one_call_chain) moves
/// in where it formats, as its call on a line of its own lines up with the
/// operators already. Brackets before an operator that stays after them,
/// and those that end the head of a chain of two calls, which chooses where
/// it breaks, also [break by those groups](BracketsLayouts), as only that
/// layout is measured with them broken; the third layout, which exists only
/// for them, keeps them flat where they fit.
pub fn write_after_brackets_where_it_fits<'a>(
    operand: &AstNode<'_, 'a, Expression<'a>>,
    code: &impl Format<'a, JavaFormatContext<'a>>,
    tail: &impl Format<'a, JavaFormatContext<'a>>,
    after: CodeAfterBrackets,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let indent = after.indent();
    let keeps_operator = operand_that_keeps_its_operator(operand, f);
    let chain = two_call_chain(operand, f);
    let moves_in_itself =
        innermost_cast(operand.inner()).is_some() || one_call_chain(operand, f).is_some();
    let breaks_by_layouts = keeps_operator.is_some() || chain.is_some();
    let joined =
        (breaks_by_layouts || moves_in_itself).then(|| f.state().group_id("joined_layout"));
    let layouts = joined.filter(|_| breaks_by_layouts).map(|joined| {
        let flat = f.state().group_id("flat_brackets_layout");
        BracketsLayouts { joined, flat }
    });
    let flat = layouts.map(|layouts| layouts.flat);
    // A cast moves in the brackets of a chain behind it.
    let chain_moves_in = chain.filter(|_| !moves_in_itself);
    let moved_in = joined.map(|joined| MovedInOperand {
        span: keeps_operator
            .as_ref()
            .map_or(chain_moves_in.unwrap_or(operand.span()), GetSpan::span),
        indent,
        joined: Some(joined),
        layouts,
    });
    // A chain of two calls takes the group of its closing brackets, with
    // the layouts that break them.
    let chain_brackets = chain.map(|chain| {
        let group = f.state().group_id("operand_brackets");
        (chain, ClosingBrackets { group, layouts })
    });
    let code = format_with(|f| {
        let enclosing = f.context_mut().replace_closing_brackets_group(chain_brackets);
        match moved_in {
            Some(moved_in) => write_moved_in_operand(operand, code, moved_in, f),
            None => code.fmt(f),
        }
        f.context_mut().replace_closing_brackets_group(enclosing);
    });
    let Some(code) = f.intern(&code) else { return };
    let Some(tail) = f.intern(tail) else { return };
    let breaks = code.will_break();
    let code = format_with(|f| f.write_element(code.clone()));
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
    let own_lines = group(&tail).should_expand(true);
    let own_lines = format_with(|f| indent.write(&own_lines, f));
    let after_brackets = format_with(|f| {
        // Brackets that break by `joined` break alone, so the operator and
        // the right side after them are measured flat, as they print.
        let code = group(&code).should_expand(flat.is_none()).fits_last_line(true).first_operand();
        write!(f, [layout(joined), code]);
        indent.write(&group(&tail), f);
    });
    let moved_in = format_with(|f| {
        let code = group(&code).first_operand();
        if joined.is_some() {
            write!(f, [layout(None), code, own_lines]);
        } else {
            indent.write(&code, f);
            write!(f, [own_lines]);
        }
    });
    if breaks {
        write!(f, [expand_parent(), best_fitting!(after_brackets, moved_in)]);
        return;
    }
    let one_line = format_with(|f| {
        write!(f, [layout(None), code]);
        indent.write(&tail, f);
    });
    let code_line = format_with(|f| {
        write!(f, [layout(None), group(&code).first_operand(), own_lines]);
    });
    if flat.is_none() {
        write!(f, [best_fitting!(one_line, code_line, after_brackets, moved_in)]);
        return;
    }
    let flat_brackets = format_with(|f| {
        let code = group(&code).should_expand(true).first_operand();
        write!(f, [layout(flat), code]);
        match after {
            CodeAfterBrackets::Conditional => write!(f, [own_lines]),
            CodeAfterBrackets::Operator(_) => indent.write(&group(&tail), f),
        }
    });
    write!(f, [best_fitting!(one_line, code_line, flat_brackets, after_brackets, moved_in)]);
}

/// The span of the chain of one call that can break before it, which
/// `expression` is or a prefix operator applies to. It moves its closing
/// brackets in itself, only where the call stays on the line of its head.
pub fn one_call_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    if let Some(unary) = expression.as_unary() {
        return one_call_chain(&unary.operand(), f);
    }
    let call = expression.as_method_call().filter(|call| call.member().is_some())?;
    MemberChain::new(f, call.in_arena(f.allocator())).is_one_call_chain(f).then_some(call.span)
}

/// Whether a call follows the closing brackets that end the head of the
/// chain that `expression` is, or a prefix operator applies to, and stays on
/// their line where they break: a [chain of two calls](two_call_chain), also
/// behind a cast, or a [chain of one call](one_call_chain) whose head is not
/// a name.
pub fn call_follows_closing_brackets<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    if let Some(unary) = expression.as_unary() {
        return call_follows_closing_brackets(&unary.operand(), f);
    }
    if expression.as_cast().is_some() {
        return two_call_chain(expression, f).is_some();
    }
    let Some(call) = expression.as_method_call().filter(|call| call.member().is_some()) else {
        return false;
    };
    if !has_brackets(call.inner()) {
        return false;
    }
    let chain = MemberChain::new(f, call.in_arena(f.allocator()));
    chain.closes_before_second_call(f) || (chain.is_one_call_chain(f) && !chain.head_is_name(f))
}

/// The [operand before a small operator](operand_before_small_operator)
/// whose closing brackets keep that operator on their line where they break.
/// They start that line whenever the operand breaks, or end the head of a
/// [chain of two calls](two_call_chain), which breaks inside them where the
/// operator stays. Another chain that can break between its calls instead
/// does not tell.
pub fn operand_that_keeps_its_operator<'a, 'b>(
    expression: &AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<AstNode<'b, 'a, Expression<'a>>> {
    operand_before_small_operator(expression, f)
        .filter(|left| closes_on_own_line(left, f) || two_call_chain(left, f).is_some())
}

/// The span of the chain of two calls, which `expression` is or a prefix
/// operator or a cast with no comment before its operand applies to, whose
/// head ends with closing brackets that keep the second call on their line
/// where they break. It chooses whether they break, so it takes their group.
pub fn two_call_chain<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    if let Some(unary) = expression.as_unary() {
        return two_call_chain(&unary.operand(), f);
    }
    if let Some(cast) = expression.as_cast() {
        return (!has_comment_before_cast_operand(&cast, f))
            .then(|| two_call_chain(&cast.operand(), f))
            .flatten();
    }
    let call = expression.as_method_call().filter(|call| call.member().is_some())?;
    (has_brackets(call.inner())
        && MemberChain::new(f, call.in_arena(f.allocator())).closes_before_second_call(f))
    .then_some(call.span)
}

/// Writes `operand`, a cast's operand after the group `line` that breaks
/// after the cast's `)`, with its lines after the first indented. Where
/// `line` stays flat, they move in as `moved_in` says.
pub fn write_moved_in_cast_operand<'a>(
    operand: &impl Format<'a, JavaFormatContext<'a>>,
    line: GroupId,
    moved_in: MovedInOperand,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let Some(operand) = f.intern(operand) else { return };
    let operand = format_with(|f| f.write_element(operand.clone()));
    let moved_in = format_with(|f| moved_in.write(&operand, f));
    write!(
        f,
        [
            if_group_breaks(&indent(&operand)).with_group_id(Some(line)),
            if_group_fits_on_line(&moved_in).with_group_id(Some(line))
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
        if head_breaks && !closes_on_own_line(&head, f) {
            return false;
        }
        let args = self.root().args();
        if args.is_empty() { head_breaks } else { arguments_close_on_own_line(&args, f) }
    }

    /// Whether the chain is one of one call that can break before it.
    fn is_one_call_chain(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        !self.separates_members(f) && self.layout.breaks_before_one_call()
    }

    /// Whether the head is a name, or fields after one, which hold no brackets.
    pub(super) fn head_is_name(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        is_name(self.head_object(f).inner())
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
        !self.separates_members(f)
            && self.layout.breaks_between_two_calls()
            && matches!(self.moved_in(f), Some(MovedIn::Head))
    }

    /// Whether the chain breaks before its calls, not only between two of
    /// them, and its last call's arguments close on their own line where
    /// they break.
    fn closes_in_its_last_call(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        let separated = self.separates_members(f);
        self.layout.can_break(separated)
            && (separated || !self.layout.breaks_between_two_calls())
            && arguments_close_on_own_line(&self.root().args(), f)
    }
}

/// Whether `expression` ends with closing brackets that start their line
/// whenever it breaks, so the code after them can follow them: those of a
/// call or class instance creation, with nothing before them that breaks
/// instead, parentheses that break inside or close a conditional, or a text
/// block's closing `"""` that starts its line, also behind a prefix operator
/// or a cast with no comment before its operand.
/// A cast can break after its `)` instead, so behind one they start their
/// line only where the group that [its operand takes](closing_brackets_owner)
/// breaks.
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
    } else if let Some(unary) = expression.as_unary() {
        closes_behind_prefix_operator(unary.span.start, &unary.operand(), f)
    } else if let Some(cast) = expression.as_cast() {
        !has_comment_before_cast_operand(&cast, f) && closes_on_own_line(&cast.operand(), f)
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
    f.comments().all_comments_in_range(start, operand.span().start).next().is_none()
        && closes_on_own_line(operand, f)
}

/// Whether a comment comes between the types of `cast` and its operand. One
/// inside the parentheses before the types stays there.
fn has_comment_before_cast_operand(cast: &CastExpression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    let types_end = cast.additional_bounds.last().map_or(cast.ty.span(), GetSpan::span).end;
    f.comments().all_comments_in_range(types_end, cast.operand.span().start).next().is_some()
}

/// The span of the code that takes the group of the closing brackets that
/// end `expression`, as only it knows which of its breaks leave them on a
/// line of their own: a method chain, also behind a prefix operator, a
/// [chain of two calls](two_call_chain) behind a cast, or else the innermost
/// cast before them, which groups its operand with it.
pub fn closing_brackets_owner<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    match expression.inner() {
        Expression::MethodCall(call) => call.member().is_some().then_some(call.span),
        Expression::Unary(_) => closing_brackets_owner(&expression.as_unary()?.operand(), f),
        Expression::Cast(_) => {
            two_call_chain(expression, f).or_else(|| innermost_cast(expression.inner()))
        }
        _ => None,
    }
}

/// The span of the innermost cast that `expression` is, or that a prefix
/// operator or another cast applies to.
pub fn innermost_cast(expression: &Expression<'_>) -> Option<Span> {
    match expression {
        Expression::Unary(unary) => innermost_cast(&unary.operand),
        Expression::Cast(cast) => innermost_cast(&cast.operand).or(Some(cast.span)),
        _ => None,
    }
}

/// Whether `expression` ends with closing brackets that start their line
/// where it breaks inside them: as [`closes_on_own_line`] tells, or as a
/// [chain of two calls](two_call_chain) whose head ends with them, where the
/// second call stays after them, or as a chain that breaks before its calls
/// too, where its last call's arguments break.
pub fn can_close_on_own_line<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    match expression.as_method_call() {
        Some(call) if call.member().is_some() => {
            has_brackets(call.inner())
                && MemberChain::new(f, call.in_arena(f.allocator())).can_close_on_own_line(f)
        }
        _ => closes_on_own_line(expression, f) || two_call_chain(expression, f).is_some(),
    }
}

/// Whether `expression` is a chain that breaks before its calls, not only
/// between two of them, whose last call's arguments close on their own line
/// where they break.
pub fn closes_in_its_last_call<'a>(
    expression: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    // Without arguments, the last call ends with no brackets to break.
    let call = expression.as_method_call().filter(|call| call.member().is_some());
    call.filter(|call| !call.args.is_empty()).is_some_and(|call| {
        MemberChain::new(f, call.in_arena(f.allocator())).closes_in_its_last_call(f)
    })
}

/// Whether the chain that `call` ends holds brackets that can start its last
/// line: the call's arguments, or a call, class instance creation, or
/// parentheses before it. Names before an empty argument list hold none, which
/// tells so without building the chain.
fn has_brackets(call: &MethodCall<'_>) -> bool {
    if !call.args.is_empty() {
        return true;
    }
    let mut target = call.target();
    while let Some(Expression::FieldAccess(access)) = target {
        target = Some(&access.target);
    }
    target.is_some_and(|head| !is_name(head))
}

/// Whether `expression` is a name, which holds no brackets: an identifier,
/// `this`, a qualified `this`, or a class literal.
fn is_name(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::Identifier(_)
            | Expression::This(_)
            | Expression::QualifiedThis(_)
            | Expression::ClassLiteral(_)
    )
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
