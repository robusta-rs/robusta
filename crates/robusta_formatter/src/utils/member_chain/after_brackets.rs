use super::cast_breaks::write_cast_breaks;
use super::closing_brackets::{BracketsLayouts, ClosingBrackets};
use super::moved_in::{
    MovedInOperand, call_follows_closing_brackets, closing_brackets_owner,
    innermost_cast_or_assignment, one_call_after_brackets, one_call_chain,
    operand_that_keeps_its_operator, outermost_assignment, two_call_chain, write_moved_in,
    write_moved_in_operand,
};
use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::utils::operator_indent::OperatorIndent;
use robusta_allocator::Vec;
use robusta_ast::Expression;
use robusta_formatter_core::{
    BestFittingElement, FormatElement, FormatElements, GroupId, best_fitting, write,
};
use robusta_span::GetSpan;

/// The code after closing brackets that [`write_after_brackets_where_it_fits`]
/// places.
#[derive(Clone, Copy)]
pub enum CodeAfterBrackets {
    /// A conditional's `? consequent : alternate`, one indent past its test,
    /// whose operators take their own lines wherever the test breaks.
    Conditional,
    /// A binary operator and its right side, in a group of their own, which
    /// indent as far as the operator lines do. The code `around` takes its
    /// own line after them in every layout, so brackets that keep the operator
    /// on their line move in as far as it indents.
    Operator { indent: OperatorIndent, around: OperatorIndent },
}

impl CodeAfterBrackets {
    const fn indent(self) -> OperatorIndent {
        match self {
            Self::Conditional => OperatorIndent::INDENT,
            Self::Operator { indent, .. } => indent,
        }
    }

    const fn around(self) -> OperatorIndent {
        match self {
            Self::Conditional => OperatorIndent::NONE,
            Self::Operator { around, .. } => around,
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
/// tells the code that moves them in which layout prints. A cast before the
/// brackets [breaks as it does before any layout](write_cast_breaks), so the
/// layouts are measured after its break, and it moves in only its operand:
/// where the line breaks after its `)`, its operand's lines indent past it
/// already. A [chain of one call](one_call_chain) moves in where it formats,
/// as its call on a line of its own lines up with the operators already.
/// Brackets before an operator that stays after them, and those that end the
/// head of a chain of two calls, which chooses where it breaks, also [break by
/// those groups](BracketsLayouts), as only that layout is measured with them
/// broken; the third layout, which exists only for them, keeps them flat where
/// they fit. Where those brackets end the head of a chain of
/// [one](one_call_after_brackets) or [two calls](two_call_chain), the third
/// layout keeps `tail` after the last call's own brackets where it fits, as
/// after a name, and the last two layouts come first with that call flat after
/// the broken brackets, so it breaks only where it does not fit there. A chain
/// of two calls breaks between them before that, where each then fits on one
/// line. Where the operator that stays after those brackets follows a call on
/// their line, the last layout keeps it there only where it fits, and
/// otherwise puts it on a line of its own, with the brackets moved in to line
/// up with it. The layout that does so with that call flat comes before any
/// that breaks the call, where the call and the operator each fit on their
/// line.
///
/// An assignment before the brackets breaks after its operator where its
/// value then fits, so its brackets break by none of those groups. The layout
/// with `tail` after them comes first with the value on the operator's line,
/// and where they stay flat instead, `tail` takes lines of its own.
pub fn write_after_brackets_where_it_fits<'a>(
    operand: &AstNode<'_, 'a, Expression<'a>>,
    code: &impl Format<'a, JavaFormatContext<'a>>,
    tail: &impl Format<'a, JavaFormatContext<'a>>,
    after: CodeAfterBrackets,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let indent = after.indent();
    let keeps_operator = operand_that_keeps_its_operator(operand, f);
    let before_brackets = keeps_operator.as_ref().unwrap_or(operand);
    // An assignment chooses whether the line breaks after its operator before
    // its value breaks, so no layout breaks the value's brackets for it.
    let is_assignment = outermost_assignment(before_brackets.inner()).is_some();
    let two_calls = two_call_chain(before_brackets, f);
    // A chain of one call whose call follows its head's closing brackets
    // takes their group as a chain of two calls does.
    let one_call = one_call_after_brackets(before_brackets, f);
    let cast_breaks = write_cast_breaks(before_brackets.inner(), f);
    let moves_in_itself = innermost_cast_or_assignment(operand.inner()).is_some()
        || one_call_chain(operand, f).is_some();
    let chain = two_calls.or(one_call);
    let breaks_by_layouts = keeps_operator.is_some() || chain.is_some();
    let joined =
        (breaks_by_layouts || moves_in_itself).then(|| f.state().group_id("joined_layout"));
    let own_line =
        keeps_operator.as_ref().is_some_and(|operand| call_follows_closing_brackets(operand, f));
    let layouts = joined.filter(|_| breaks_by_layouts).map(|joined| {
        let flat = f.state().group_id("flat_brackets_layout");
        let flat_call = chain.map(|_| f.state().group_id("flat_call_layout"));
        let joined_operator = own_line.then(|| f.state().group_id("joined_operator_layout"));
        let own_line = own_line.then(|| f.state().group_id("own_line_operator_layout"));
        BracketsLayouts { joined, flat, flat_call, joined_operator, own_line }
    });
    // The layouts that the brackets break by.
    let brackets_layouts = layouts.filter(|_| !is_assignment);
    let flat = brackets_layouts.map(|layouts| layouts.flat);
    let flat_call = layouts.and_then(|layouts| layouts.flat_call);
    let joined_operator = layouts.and_then(|layouts| layouts.joined_operator);
    let own_line = layouts.and_then(|layouts| layouts.own_line);
    let joined_value = is_assignment.then(|| f.state().group_id("joined_value_layout"));
    // A cast moves in the brackets of a chain behind it.
    let chain_moves_in = two_calls.filter(|_| !moves_in_itself);
    let moved_in = joined.map(|joined| MovedInOperand {
        span: keeps_operator
            .as_ref()
            .map_or(chain_moves_in.unwrap_or(operand.span()), GetSpan::span),
        indent,
        around: after.around(),
        where_it_fits: false,
        joined: Some(joined),
        layouts,
        cast_breaks,
        assignment_line: None,
        joined_value,
    });
    // A chain or an assignment takes the group of its closing brackets, with
    // the layouts that break them. An operator after the chain shares it.
    let owner = if is_assignment { closing_brackets_owner(before_brackets, f) } else { chain };
    let chain_brackets = owner.map(|chain| {
        let group = f.state().group_id("operand_brackets");
        (chain, ClosingBrackets { group, layouts: brackets_layouts })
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
    let tail_breaks = tail.will_break();
    let code = format_with(|f| f.write_element(code.clone()));
    let tail = format_with(|f| f.write_element(tail.clone()));
    // Writes the groups that tell the layouts apart, of which those in
    // `breaking` break. The others stay flat whatever else breaks, also
    // where the last layout prints without being measured.
    let layout = |breaking: [Option<GroupId>; 2]| {
        format_with(move |f| {
            let flat = layouts.map(|layouts| layouts.flat);
            let layouts = [joined, flat, flat_call, joined_operator, own_line, joined_value];
            for id in layouts.into_iter().flatten() {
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
    // Each of the last two layouts comes first with the last call of a chain
    // flat, where `flat_call` says so, and the last one ends with the operator
    // after the call on a line of its own, where `own_line` says so.
    let after_brackets = |breaking: Option<GroupId>| {
        format_with(move |f| {
            // Brackets that break by `joined` break alone, so the operator
            // and the right side after them are measured flat, as they print.
            let code = group(&code).should_expand(flat.is_none());
            write!(f, [layout([joined, breaking]), code.fits_last_line(true).first_operand()]);
            let after_brackets = format_with(|f| indent.write(&group(&tail), f));
            // An assignment that breaks after its operator can leave its
            // brackets flat, with no line of their own for `tail` to follow.
            let own_line = group(&after_brackets).should_expand(true);
            let own_line: &dyn Format<'a, JavaFormatContext<'a>> = match after {
                CodeAfterBrackets::Conditional => &own_lines,
                CodeAfterBrackets::Operator { .. } => &own_line,
            };
            match chain_brackets.filter(|_| is_assignment) {
                Some((_, brackets)) => {
                    write_after_brackets(brackets.group, None, &after_brackets, &own_line, f);
                }
                None => after_brackets.fmt(f),
            }
        })
    };
    let moved_in = |breaking: Option<GroupId>, measured: bool| {
        format_with(move |f| {
            // The brackets before the flat call, or before an operator that
            // stays after a call where it fits, break alone, as where the code
            // stays after them, and the line of the call or the operator is
            // measured.
            let code = group(&code).first_operand().fits_last_line(measured);
            if joined.is_some() {
                write!(f, [layout([None, breaking]), code, own_lines]);
            } else {
                indent.write(&code, f);
                write!(f, [own_lines]);
            }
        })
    };
    let (after_brackets, flat_call_after_brackets, joined_value_after_brackets) =
        (after_brackets(None), after_brackets(flat_call), after_brackets(joined_value));
    let flat_call_moved_in = moved_in(flat_call, true);
    // The operator's line starts inside the code, so each line of the code is
    // measured, except those inside the brackets before the call.
    let flat_call_own_line = format_with(|f| {
        let code = group(&code).first_operand().fits_all_lines(true).fits_last_line(true);
        write!(f, [layout([flat_call, own_line]), code, own_lines]);
    });
    let (joined_operator, own_line_operator) =
        (moved_in(joined_operator, joined_operator.is_some()), moved_in(own_line, false));
    // The layout with the operator on its own line comes only after every
    // other, so the last layout chooses between the two itself.
    let moved_in = format_with(|f| {
        if own_line.is_some() {
            write!(f, [best_fitting!(joined_operator, own_line_operator)]);
        } else {
            write!(f, [joined_operator]);
        }
    });
    let one_line = format_with(|f| {
        write!(f, [layout([None; 2]), code]);
        let tail = format_with(|f| indent.write(&tail, f));
        match (after, cast_breaks) {
            // A test that breaks in a cast breaks before the `?` too.
            (CodeAfterBrackets::Conditional, Some(breaks)) => {
                write!(
                    f,
                    [
                        if_group_breaks(&own_lines).with_group_id(Some(breaks.any)),
                        if_group_fits_on_line(&tail).with_group_id(Some(breaks.any)),
                    ]
                );
            }
            _ => tail.fmt(f),
        }
    });
    let code_line = format_with(|f| {
        write!(f, [layout([None; 2]), group(&code).first_operand(), own_lines]);
    });
    // Writes a layout that keeps the brackets flat, with a conditional on the
    // line of the code only where a chain's last call breaks and it follows the
    // call's brackets.
    let flat_brackets = |breaking: Option<GroupId>, last_call: Option<GroupId>| {
        format_with(move |f| {
            let code = group(&code).should_expand(true).first_operand();
            let code = code.fits_last_line(chain.is_some());
            write!(f, [layout([breaking, None]), code]);
            let joined = format_with(|f| indent.write(&group(&tail), f));
            match (after, last_call) {
                (CodeAfterBrackets::Conditional, Some(brackets)) => {
                    write_after_brackets(brackets, None, &joined, &own_lines, f);
                }
                (CodeAfterBrackets::Conditional, None) => own_lines.fmt(f),
                // Without a chain, no later layout keeps the brackets flat, so
                // the operator is measured here, on the line it lands on.
                (CodeAfterBrackets::Operator { .. }, _) => {
                    group(&joined).should_expand(chain.is_none()).fmt(f);
                }
            }
        })
    };
    // A chain of two calls breaks between them only where each fits on a line.
    let between_calls = flat_brackets(None, None);
    let flat_brackets = flat_brackets(flat, chain_brackets.map(|(_, brackets)| brackets.group));
    let layouts: [(bool, &dyn Format<'a, JavaFormatContext<'a>>); 10] = [
        // A comment that breaks the tail puts its operators on their own lines.
        (!breaks && !tail_breaks, &one_line),
        (!breaks, &code_line),
        (!breaks && two_calls.is_some(), &between_calls),
        (!breaks && flat.is_some(), &flat_brackets),
        (flat_call.is_some(), &flat_call_after_brackets),
        (flat_call.is_some(), &flat_call_moved_in),
        (flat_call.is_some() && own_line.is_some(), &flat_call_own_line),
        (joined_value.is_some(), &joined_value_after_brackets),
        (true, &after_brackets),
        (true, &moved_in),
    ];
    let mut variants = Vec::with_capacity_in(layouts.len(), f);
    for (_, layout) in layouts.into_iter().filter(|(applies, _)| *applies) {
        variants.push(best_fitting_variant(f, |f| layout.fmt(f)));
    }
    if breaks || tail_breaks {
        write!(f, [expand_parent()]);
    }
    // SAFETY: The last two layouts always apply, and best fitting requires
    // only the most flat and the most expanded variant.
    unsafe {
        f.write_element(FormatElement::BestFitting(BestFittingElement::from_vec_unchecked(
            variants,
        )));
    }
}

impl ClosingBrackets {
    /// Writes a chain of `head`, which ends with the brackets, and its last
    /// `call` as each of the [layouts](Self::layouts) of the code after it is
    /// measured, and otherwise as `other`. In those that keep the call flat,
    /// the brackets break alone, and the call after them breaks only where it
    /// does not fit on its line, never to make room for that code. Otherwise
    /// they break where that code stays after them, and stay flat where they
    /// are measured flat, with the call after them breaking as after a name.
    pub(super) fn write_chain<'a>(
        self,
        head: &impl Format<'a, JavaFormatContext<'a>>,
        call: &impl Format<'a, JavaFormatContext<'a>>,
        other: &impl Format<'a, JavaFormatContext<'a>>,
        moved_in: Option<MovedInOperand>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let Some(layouts) = self.layouts else {
            other.fmt(f);
            return;
        };
        let broken = |calls: &dyn Format<'a, JavaFormatContext<'a>>,
                      f: &mut JavaFormatter<'_, 'a>| {
            // The line of the call is measured also where the code after it
            // starts a line of its own.
            let calls = group(&calls).with_group_id(Some(self.group)).expand_alone();
            write_moved_in(&calls.fits_last_line(true), moved_in, f);
        };
        let flat_call = format_with(|f| write!(f, [head, group(call).measure_flat()]));
        let flat_call = format_with(|f| broken(&flat_call, f));
        let joined = format_with(|f| write!(f, [head, call]));
        let joined = format_with(|f| broken(&joined, f));
        let flat = format_with(|f| write!(f, [group(head).measure_flat(), call]));
        let flat = format_with(|f| Self::new(self.group).write(&flat, false, f));
        let flat = format_with(|f| write_moved_in(&flat, moved_in, f));
        let chain = format_with(|f| layouts.write(&joined, &flat, other, f));
        match layouts.flat_call {
            Some(id) => write!(
                f,
                [
                    if_group_breaks(&flat_call).with_group_id(Some(id)),
                    if_group_fits_on_line(&chain).with_group_id(Some(id)),
                ]
            ),
            None => chain.fmt(f),
        }
    }
}

/// `joined` where the `brackets` group breaks and the `operator_line` group,
/// if any, stays flat, and otherwise `own_line`.
pub fn write_after_brackets<'a>(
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
