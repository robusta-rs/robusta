use crate::formatter::prelude::*;
use robusta_formatter_core::{GroupId, write};

/// How far the operators of a chain indent past its first operand's line,
/// and the closing brackets that end that operand with them.
#[derive(Clone, Copy)]
pub struct OperatorIndent {
    /// Indents that always apply.
    levels: u8,
    /// The group that breaks after an assignment's operator or a `->`. While
    /// it stays flat, the chain starts on the operator's line and its
    /// operators indent once more.
    operator_line: Option<GroupId>,
}

impl OperatorIndent {
    /// No indent, as the parent indents the chain.
    pub const NONE: Self = Self { levels: 0, operator_line: None };
    /// One indent, so closing brackets that start a line keep the operator after them.
    pub const INDENT: Self = Self { levels: 1, operator_line: None };

    /// One indent while the group `id` stays flat, and none once it breaks.
    pub const fn on_operator_line(id: GroupId) -> Self {
        Self { levels: 0, operator_line: Some(id) }
    }

    /// The indent of the operators of an operand of these operators, one past them.
    pub const fn nested(self) -> Self {
        Self { levels: self.levels + 1, ..self }
    }

    /// Whether the operators can indent.
    pub fn indents(self) -> bool {
        self.levels > 0 || self.operator_line.is_some()
    }

    /// The indent of the operators past the lines of their first operand that
    /// indent once, as a chain's calls do.
    pub const fn past_indented_lines(self) -> Self {
        match self.levels {
            0 => Self::NONE,
            levels => Self { levels: levels - 1, ..self },
        }
    }

    /// The group that must stay flat for the operators to indent.
    pub fn operator_line(self) -> Option<GroupId> {
        if self.levels == 0 { self.operator_line } else { None }
    }

    /// Writes `content` with its lines after the first indented this far.
    pub fn write<'a>(
        self,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        if self.levels > 0 {
            let outer = Self { levels: self.levels - 1, ..self };
            indent(&format_with(|f| outer.write(content, f))).fmt(f);
            return;
        }
        let Some(id) = self.operator_line else {
            content.fmt(f);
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
}
