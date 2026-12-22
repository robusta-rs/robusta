use super::moved_in::{
    BracketsLayouts, ClosingBrackets, MovedInOperand, innermost_cast, one_call_after_brackets,
    one_call_chain, operand_that_keeps_its_operator, two_call_chain, write_moved_in_operand,
};
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::print::binary_like_expression::OperatorIndent;
use robusta_ast::Expression;
use robusta_formatter_core::{FormatElements, GroupId, best_fitting, write};
use robusta_span::GetSpan;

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
/// for them, keeps them flat where they fit. Where those brackets end the
/// head of a [chain of one call](one_call_after_brackets), the third layout
/// keeps `tail` after the call's own brackets where it fits, as after a
/// name, and the last two layouts come first with the call flat after the
/// broken brackets, so the call breaks only where it does not fit there.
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
    // A chain of one call whose call follows its head's closing brackets
    // takes their group as a chain of two calls does.
    let one_call = one_call_after_brackets(keeps_operator.as_ref().unwrap_or(operand), f);
    let moves_in_itself =
        innermost_cast(operand.inner()).is_some() || one_call_chain(operand, f).is_some();
    let breaks_by_layouts = keeps_operator.is_some() || chain.is_some() || one_call.is_some();
    let joined =
        (breaks_by_layouts || moves_in_itself).then(|| f.state().group_id("joined_layout"));
    let layouts = joined.filter(|_| breaks_by_layouts).map(|joined| {
        let flat = f.state().group_id("flat_brackets_layout");
        let flat_call = one_call.map(|_| f.state().group_id("flat_call_layout"));
        BracketsLayouts { joined, flat, flat_call }
    });
    let flat = layouts.map(|layouts| layouts.flat);
    let flat_call = layouts.and_then(|layouts| layouts.flat_call);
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
    // A chain takes the group of its closing brackets, with the layouts that
    // break them.
    let chain_brackets = chain.or(one_call.filter(|_| keeps_operator.is_none())).map(|chain| {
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
    // Writes the groups that tell the layouts apart, of which those in
    // `breaking` break. The others stay flat whatever else breaks, also
    // where the last layout prints without being measured.
    let layout = |breaking: [Option<GroupId>; 2]| {
        format_with(move |f| {
            for id in [joined, flat, flat_call].into_iter().flatten() {
                let empty = format_with(|_| {});
                let layout = group(&empty).with_group_id(Some(id));
                if breaking.contains(&Some(id)) {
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
    // Each of the last two layouts comes first with the call of a chain of
    // one call flat, where `flat_call` says so.
    let after_brackets = |flat_call: Option<GroupId>| {
        format_with(move |f| {
            // Brackets that break by `joined` break alone, so the operator
            // and the right side after them are measured flat, as they print.
            let code = group(&code).should_expand(flat.is_none());
            write!(f, [layout([joined, flat_call]), code.fits_last_line(true).first_operand()]);
            indent.write(&group(&tail), f);
        })
    };
    let moved_in = |flat_call: Option<GroupId>| {
        format_with(move |f| {
            // The brackets before the flat call break alone, as where the
            // code stays after them, and the call's line is measured.
            let code = group(&code).first_operand().fits_last_line(flat_call.is_some());
            if joined.is_some() {
                write!(f, [layout([None, flat_call]), code, own_lines]);
            } else {
                indent.write(&code, f);
                write!(f, [own_lines]);
            }
        })
    };
    let (after_brackets, moved_in, flat_call_after_brackets, flat_call_moved_in) =
        (after_brackets(None), moved_in(None), after_brackets(flat_call), moved_in(flat_call));
    if breaks {
        write!(f, [expand_parent()]);
        if flat_call.is_some() {
            write!(
                f,
                [best_fitting!(
                    flat_call_after_brackets,
                    flat_call_moved_in,
                    after_brackets,
                    moved_in
                )]
            );
        } else {
            write!(f, [best_fitting!(after_brackets, moved_in)]);
        }
        return;
    }
    let one_line = format_with(|f| {
        write!(f, [layout([None; 2]), code]);
        indent.write(&tail, f);
    });
    let code_line = format_with(|f| {
        write!(f, [layout([None; 2]), group(&code).first_operand(), own_lines]);
    });
    if flat.is_none() {
        write!(f, [best_fitting!(one_line, code_line, after_brackets, moved_in)]);
        return;
    }
    let flat_brackets = format_with(|f| {
        let code = group(&code).should_expand(true).first_operand();
        let code = code.fits_last_line(one_call.is_some());
        write!(f, [layout([flat, None]), code]);
        match after {
            CodeAfterBrackets::Conditional if one_call.is_none() => write!(f, [own_lines]),
            _ => indent.write(&group(&tail), f),
        }
    });
    if flat_call.is_some() {
        write!(
            f,
            [best_fitting!(
                one_line,
                code_line,
                flat_brackets,
                flat_call_after_brackets,
                flat_call_moved_in,
                after_brackets,
                moved_in
            )]
        );
    } else {
        write!(f, [best_fitting!(one_line, code_line, flat_brackets, after_brackets, moved_in)]);
    }
}
