use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::separated::{
    format_delimited_frame, format_empty_brackets, format_list_entry, format_opening_bracket,
};
use crate::print::FormatWrite;
use crate::print::array_dimension::type_wraps_line;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{format_on_wrapped_line, write_comments_before_opener};
use robusta_ast::{MatchAllPattern, RecordPattern, TypePattern};
use robusta_formatter_core::format_args;
use robusta_span::GetSpan;
use robusta_span::Span;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, TypePattern<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        self.declaration().fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, RecordPattern<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_content_without_comments_after(&self.ty(), self.ty.span().end, f);
        let ty_end = self.ty.span().end;
        let components = format_once(|f| {
            write_comments_before_opener(ty_end, b'(', f);
            let Some(first) = self.components.first() else {
                let open_end = f.comments().position_after_character(ty_end, b'(');
                format_empty_brackets(f, "(", ")", Span::new(open_end, self.span.end));
                return;
            };
            let open = format_opening_bracket("(", first.span().start);
            format_delimited_frame(f, open, ")", None, |f| {
                f.join_with(&format_args!(",", soft_line_break_or_space()))
                    .entries(self.components().iter().map(format_list_entry));
            });
        });
        format_on_wrapped_line(type_wraps_line(f, &self.ty), &components, f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, MatchAllPattern> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "_".fmt(f);
    }
}
