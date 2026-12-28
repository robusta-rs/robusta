use super::moved_in::operands_before_brackets;
use crate::formatter::prelude::*;
use robusta_ast::Expression;
use robusta_formatter_core::{GroupId, GroupMode, write};

/// The groups that tell the code after an operand's closing brackets whether
/// a cast before them breaks.
#[derive(Clone, Copy)]
pub struct CastBreaks {
    /// The group that breaks where the line breaks after a cast's `)`, whose
    /// operand's lines then indent once already.
    pub line: GroupId,
    /// The group that breaks where a cast breaks, there or inside its types.
    pub any: GroupId,
}

/// The groups of one of those casts.
#[derive(Clone, Copy)]
pub struct CastGroups {
    /// The group that breaks where the cast's types do.
    types: GroupId,
    /// The group that breaks where the line after its `)` does.
    line: GroupId,
    /// Whether these were decided before the code of the cast is written.
    decided: bool,
    /// The groups that the cast breaks where it breaks.
    breaks: CastBreaks,
}

/// Decides how each cast before the closing brackets that end `expression`
/// breaks, and hands the decision to the cast. A cast breaks only where the
/// line up to the first break after it does not fit, whatever follows. As this
/// comes before the code around the cast chooses among layouts, each layout is
/// measured with the cast broken as it prints. A cast in the value of an
/// assignment, which can break after its operator first, decides where it prints.
pub fn write_cast_breaks<'a>(
    expression: &Expression<'a>,
    f: &mut JavaFormatter<'_, 'a>,
) -> Option<CastBreaks> {
    operands_before_brackets(expression)
        .find(|expression| matches!(expression, Expression::Cast(_)))?;
    let empty = format_with(|_| {});
    let breaks =
        CastBreaks { line: f.state().group_id("cast_line"), any: f.state().group_id("cast_break") };
    let mut decided = true;
    for operand in operands_before_brackets(expression) {
        if matches!(operand, Expression::Assignment(_)) {
            decided = false;
        }
        let Expression::Cast(cast) = operand else { continue };
        let types = f.state().group_id("cast_types");
        let line = f.state().group_id("cast_operand");
        if decided {
            // The types break only where the break after the `)` does not help.
            write!(
                f,
                [
                    group(&empty).last_resort().with_group_id(Some(types)),
                    group(&empty).measure_flat().with_group_id(Some(line)),
                ]
            );
        }
        let groups = CastGroups { types, line, decided, breaks };
        f.context_mut().set_cast_groups(cast.span, groups);
    }
    for id in [breaks.line, breaks.any] {
        write!(f, [group(&empty).last_resort().with_group_id(Some(id))]);
    }
    Some(breaks)
}

impl CastGroups {
    /// Writes the `types` of the cast, which hold no forced line break.
    pub fn write_types<'a>(
        self,
        types: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        self.write_group(self.types, GroupMode::LastResort, types, &[self.breaks.any], f);
    }

    /// Writes the `line` after the `)` of the cast. Returns the group that
    /// breaks where it does.
    pub fn write_line<'a>(
        self,
        line: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> GroupId {
        let breaks = [self.breaks.line, self.breaks.any];
        self.write_group(self.line, GroupMode::MeasureFlat, line, &breaks, f);
        self.line
    }

    /// Writes `content` in the group `id`, in `mode` where the group was not
    /// decided. Decided to break, it is broken, with the line after it measured
    /// too, and otherwise it breaks only where nothing else fits. Breaks the
    /// groups `breaks` where it breaks.
    fn write_group<'a>(
        self,
        id: GroupId,
        mode: GroupMode,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        breaks: &[GroupId],
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        if self.decided {
            let Some(content) = f.intern(content) else { return };
            let content = format_with(|f| f.write_element(content.clone()));
            let broken = group(&content).expand_alone().fits_last_line(true);
            let flat = group(&content).last_resort().with_group_id(Some(id));
            // The second can break the group, so the first comes before it.
            write!(
                f,
                [
                    if_group_breaks(&broken).with_group_id(Some(id)),
                    if_group_fits_on_line(&flat).with_group_id(Some(id)),
                ]
            );
        } else {
            write!(f, [group(content).with_mode(mode).with_group_id(Some(id))]);
        }
        let empty = format_with(|_| {});
        let breaks = format_with(|f| {
            for id in breaks {
                write!(f, [group(&empty).expand_alone().with_group_id(Some(*id))]);
            }
        });
        write!(f, [if_group_breaks(&breaks).with_group_id(Some(id))]);
    }
}
