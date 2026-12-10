// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/print/array_expression.rs

use robusta_allocator::Vec;
use robusta_ast::ArrayInitializer;

use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::separated::{format_empty_brackets, format_opening_bracket};
use crate::print::FormatWrite;
use crate::print::array_element_list::{ArrayElementList, can_concisely_print_array_list};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayInitializer<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let elements = self.elements();
        let fill = can_concisely_print_array_list(
            self.span,
            elements.iter().map(|element| element.as_expression()),
            f,
        );
        FormatArrayInitializer::new(&elements, fill).fmt(f);
    }
}

pub struct FormatArrayInitializer<'a, 'b, T> {
    elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
    fill: bool,
}

impl<'a, 'b, T> FormatArrayInitializer<'a, 'b, T> {
    pub fn new(elements: &'b AstNode<'b, 'a, Vec<'a, T>>, fill: bool) -> Self {
        Self { elements, fill }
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
            let elements = ArrayElementList::new(self.elements, group_id, self.fill);
            group(&format_once(|f| {
                open.fmt(f);
                indent(&elements).fmt(f);
                soft_line_break().fmt(f);
            }))
            .with_group_id(Some(group_id))
            .fmt(f);
            "}".fmt(f);
        });
        // Where it ends a broken method chain's head, it moves in with its
        // lines to line up with the chain's lines after it.
        match f.context().moved_in_brackets(span) {
            Some(dart) => wrapped_indent(dart, &initializer).fmt(f),
            None => initializer.fmt(f),
        }
    }
}
