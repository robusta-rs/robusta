// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/print/array_expression.rs

use robusta_allocator::Vec;
use robusta_ast::ArrayInitializer;
use robusta_formatter_core::{GroupId, best_fitting, format_args, write};

use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::separated::{format_empty_brackets, format_opening_bracket};
use crate::print::FormatWrite;
use crate::print::array_element_list::{
    ArrayElementList, ArrayLayout, can_concisely_print_array_list, write_filled,
};
use crate::utils::list_rows::{
    RowEntry, expression_kind, list_row_width, write_filled_row, write_rows,
};
use crate::utils::member_chain::write_moved_in_brackets;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayInitializer<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let elements = self.elements();
        let numbers = can_concisely_print_array_list(
            self.span,
            elements.iter().map(|element| element.as_expression()),
            f,
        );
        // An element that is not an expression is a nested array initializer.
        let rows = list_row_width(
            &self.elements,
            |element| element.as_expression().map(expression_kind),
            f,
        );
        FormatArrayInitializer::new(&elements, numbers, rows).fmt(f);
    }
}

pub struct FormatArrayInitializer<'a, 'b, T> {
    elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
    /// Whether the elements are number literals, which fill their lines.
    numbers: bool,
    /// How many elements each row holds, where the source's rows stay.
    rows: Option<usize>,
}

impl<'a, 'b, T> FormatArrayInitializer<'a, 'b, T> {
    pub fn new(
        elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
        numbers: bool,
        rows: Option<usize>,
    ) -> Self {
        Self { elements, numbers, rows }
    }
}

impl<'a, 'b, T: AstNodeListElement> Format<'a, JavaFormatContext<'a>>
    for FormatArrayInitializer<'a, 'b, T>
where
    AstNode<'b, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let span = self.elements.parent().span();
        let initializer = format_once(|f| {
            let Some(first) = self.elements.first() else {
                format_empty_brackets(f, "{", "}", span);
                return;
            };
            let open = format_opening_bracket("{", first.span().start);
            let group_id = f.state().group_id("array");
            let layout = match self.rows {
                Some(width) if self.numbers => {
                    write_number_rows(self.elements, width, &open, group_id, f);
                    return;
                }
                Some(width) => ArrayLayout::Rows(width),
                None if self.numbers => ArrayLayout::Fill,
                None => ArrayLayout::OnePerLine,
            };
            let elements = ArrayElementList::new(self.elements, group_id, layout);
            group(&format_once(|f| {
                open.fmt(f);
                indent(&elements).fmt(f);
                soft_line_break().fmt(f);
            }))
            .with_group_id(Some(group_id))
            .fmt(f);
            "}".fmt(f);
        });
        write_moved_in_brackets(span, &initializer, f);
    }
}

/// Number literal `elements` in the source's rows of `width`, each row on its
/// own line where every row fits, and otherwise as many to a line as fit.
fn write_number_rows<'a, 'b, T: AstNodeListElement>(
    elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
    width: usize,
    open: &impl Format<'a, JavaFormatContext<'a>>,
    group_id: GroupId,
    f: &mut JavaFormatter<'_, 'a>,
) where
    AstNode<'b, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    // Each layout writes the same elements, so each is formatted once.
    let open = f.intern(open);
    let entries = RowEntry::format_all(elements, width, elements.parent().span().end, f);
    // Filled, a line comment after a row breaks the list, as it does after
    // any element.
    let element = |f: &mut JavaFormatter<'_, 'a>, index: usize| {
        let entry = &entries[index];
        entry.write(f);
        if entry.line_comment_after {
            expand_parent().fmt(f);
        }
    };
    let open = format_with(|f| {
        if let Some(open) = &open {
            f.write_element(open.clone());
        }
    });

    let rows = format_with(|f| {
        let rows = format_with(|f| {
            write_rows(f, width, &entries, |f, _, row| write_filled_row(f, row, true));
        });
        group(&format_args!(open, block_indent(&rows), "}")).fits_all_lines(true).fmt(f);
    });
    let filled = format_with(|f| {
        let comma = token(",");
        let trailing_comma = if_group_breaks(&comma).with_group_id(Some(group_id));
        let filled = format_with(|f| {
            soft_line_break().fmt(f);
            write_filled(
                f,
                entries.len(),
                |_, index| entries[index].blank_before,
                element,
                &trailing_comma,
            );
        });
        group(&format_args!(open, indent(&filled), soft_line_break()))
            .with_group_id(Some(group_id))
            .fmt(f);
        "}".fmt(f);
    });
    // Kept in rows, the list never fits on one line.
    write!(f, [expand_parent(), best_fitting!(rows, filled)]);
}
