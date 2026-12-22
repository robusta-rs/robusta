use robusta_allocator::Vec;
use robusta_ast::Expression;
use robusta_formatter_core::{FormatElement, FormatElements, GroupId, LabelId, Tag, write};
use robusta_span::{GetSpan, Span};

use crate::JavaLabels;
use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::print::may_break;

/// What the arguments of a direct call need of the code around the call.
#[derive(Clone, Copy)]
pub enum DirectCall {
    /// The call follows an operator, which this group breaks after.
    AfterOperator(GroupId),
    /// The call is the only argument of another call, on whose line it starts
    /// where it breaks inside its own arguments alone.
    OnlyArgument,
    /// The call is the body of a lambda that is the only argument of another
    /// call, on whose line it starts where these groups are flat.
    LambdaBody(LambdaGroups),
}

/// The groups that place a lambda that is a grouped last argument.
#[derive(Clone, Copy)]
pub struct LambdaGroups {
    /// The group that breaks before the arguments, which starts the lambda on
    /// a line of its own.
    pub argument: GroupId,
    /// The group that breaks after the lambda's `->`.
    pub body: GroupId,
}

impl LambdaGroups {
    /// Writes `beside` where the lambda and its body both start on the line of
    /// the call that the lambda is an argument of, and `elsewhere` otherwise.
    pub fn write<'a>(
        self,
        beside: &impl Format<'a, JavaFormatContext<'a>>,
        elsewhere: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let on_call_line = format_with(|f| {
            write!(
                f,
                [
                    if_group_fits_on_line(beside).with_group_id(Some(self.body)),
                    if_group_breaks(elsewhere).with_group_id(Some(self.body)),
                ]
            );
        });
        write!(
            f,
            [
                if_group_fits_on_line(&on_call_line).with_group_id(Some(self.argument)),
                if_group_breaks(elsewhere).with_group_id(Some(self.argument)),
            ]
        );
    }
}

/// The arguments of `code` where it is a direct call: a method call that has no
/// receiver or is the only call of its chain, or a class instance creation
/// without a class body.
pub fn direct_call_arguments<'e, 'a>(code: &'e Expression<'a>) -> Option<&'e [Expression<'a>]> {
    match code {
        Expression::MethodCall(call) => {
            let mut receiver = call.member().map(|member| &member.target);
            loop {
                receiver = match receiver {
                    Some(Expression::FieldAccess(access)) => Some(&access.target),
                    Some(Expression::ArrayAccess(access)) => Some(&access.array),
                    Some(Expression::MethodCall(_)) => return None,
                    _ => return Some(&call.args),
                };
            }
        }
        Expression::ClassInstanceCreation(creation) if creation.body.is_none() => {
            Some(&creation.args)
        }
        Expression::QualifiedClassInstanceCreation(creation) if creation.body.is_none() => {
            Some(&creation.args)
        }
        _ => None,
    }
}

/// Checks if `args` hold only a direct call, with arguments to break between,
/// and their own call is not nested in another one.
pub fn can_group_only_call<'a>(args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>) -> bool {
    let [argument] = &args[..] else { return false };
    direct_call_arguments(argument).is_some_and(|arguments| !arguments.is_empty())
        && !is_nested_only_call(args.parent())
}

/// Whether `call` is another call's only argument. Of calls nested so, only the
/// outer two share a line, and a chain of two or more calls ends the nesting.
pub fn is_nested_only_call(call: &AstNodes<'_, '_>) -> bool {
    let arguments = match call.parent() {
        AstNodes::MethodCall(outer) => &outer.args,
        AstNodes::ClassInstanceCreation(outer) => &outer.args,
        AstNodes::QualifiedClassInstanceCreation(outer) => &outer.args,
        AstNodes::ConstructorInvocation(outer) => &outer.args,
        AstNodes::EnumConstant(outer) => match &outer.args {
            Some(arguments) => arguments,
            None => return false,
        },
        _ => return false,
    };
    let [only] = &arguments[..] else { return false };
    let is_chain =
        matches!(only, Expression::MethodCall(_)) && direct_call_arguments(only).is_none();
    only.span() == call.span() && !is_chain
}

/// Writes `content`, code before the arguments of the direct call at `call`.
/// An only argument, or a lambda's body in one, starts on the outer call's line
/// only where it stays flat.
pub fn format_before_arguments<'a>(
    call: Span,
    content: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match f.context().direct_call(call) {
        Some(DirectCall::OnlyArgument) => group(content).measure_flat().fmt(f),
        Some(DirectCall::LambdaBody(groups)) => {
            let Some(content) = f.intern(content) else { return };
            let can_break = may_break(std::slice::from_ref(&content));
            let content = format_with(|f| f.write_element(content.clone()));
            if can_break {
                groups.write(&group(&content).measure_flat(), &content, f);
            } else {
                content.fmt(f);
            }
        }
        _ => content.fmt(f),
    }
}

/// Whether `elements`, a direct call that is an only argument or the body of a
/// lambda that is one, break before the call's arguments.
pub fn breaks_before_arguments(elements: &[FormatElement<'_>]) -> bool {
    fn walk(elements: &[FormatElement<'_>]) -> Option<bool> {
        elements.iter().find_map(|element| match element {
            FormatElement::Tag(Tag::StartLabelled(label))
                if *label == LabelId::of(JavaLabels::OnlyCallArguments) =>
            {
                Some(false)
            }
            FormatElement::Interned(interned) => walk(interned),
            element => element.will_break().then_some(true),
        })
    }
    walk(elements) == Some(true)
}
