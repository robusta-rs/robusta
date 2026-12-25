use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::ir_transform::sort_imports::{
    FormattedImports, SortableImport, import_sort_key, sort_imports_chunk,
};
use crate::print::names::format_dotted_name;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{FormatWrite, nodeless_operand_start};
use robusta_allocator::Vec;
use robusta_ast::{ImportDeclaration, ImportItem, ImportKind};
use robusta_formatter_core::{FormatElement, LabelId, LineMode, write};
use robusta_span::{GetSpan, Span};
use std::iter::once;

use crate::JavaLabels;

impl<'a> Format<'a, JavaFormatContext<'a>> for AstNode<'_, 'a, Vec<'a, ImportItem<'a>>> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        if self.is_empty() {
            return;
        }
        // A `;` prints as one after the last import does.
        let semicolon_line = match self.parent() {
            AstNodes::CompactCompilationUnit(_) => LineMode::Empty,
            _ => LineMode::Hard,
        };
        let mut imports = FormattedImports {
            start: f.elements().len(),
            items: std::vec::Vec::with_capacity(self.len()),
            semicolon_line,
        };
        let preserve_order = f.context().is_snippet;
        let mut ends_with_semicolon = false;
        for (index, item) in self.iter().enumerate() {
            if preserve_order && index > 0 {
                hard_line_break().fmt(f);
            }
            let start = f.elements().len();
            item.fmt(f);
            let key = match item.inner() {
                ImportItem::Import(import) => {
                    Some(import_sort_key(f.options().import_order(), f.source_text(), import))
                }
                ImportItem::Empty(_) => None,
            };
            ends_with_semicolon = key.is_none() || (ends_with_semicolon && !preserve_order);
            imports.items.push(SortableImport { key, elements: start..f.elements().len() });
        }
        if !preserve_order {
            sort_imports_chunk(f, imports);
        }
        let declarations_follow = match self.parent() {
            AstNodes::OrdinaryCompilationUnit(unit) => !unit.types.is_empty(),
            AstNodes::CompactCompilationUnit(_) | AstNodes::ModularCompilationUnit(_) => true,
            _ => false,
        };
        if declarations_follow {
            let line = if ends_with_semicolon { semicolon_line } else { LineMode::Empty };
            f.write_element(FormatElement::Line(line));
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ImportDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let declaration = format_once(|f| {
            let name = self.name.span();
            let on_demand =
                matches!(self.kind, ImportKind::TypeOnDemand | ImportKind::StaticOnDemand);
            let content = format_with(|f| {
                "import".fmt(f);
                let modifier = match self.kind {
                    ImportKind::SingleStatic | ImportKind::StaticOnDemand => Some("static"),
                    ImportKind::SingleModule => Some("module"),
                    ImportKind::SingleType | ImportKind::TypeOnDemand => None,
                };
                if let Some(modifier) = modifier {
                    write!(f, [space(), modifier]);
                }
                space().fmt(f);
                if on_demand {
                    let star = Span::empty(nodeless_operand_start(name, f));
                    format_dotted_name(&self.name(), once((star, "*")), false, f, Format::fmt);
                } else {
                    self.name().fmt(f);
                }
            });
            let content_end = if on_demand {
                f.comments().position_after_character(name.end, b'*')
            } else {
                name.end
            };
            FormatContentWithSemicolon::new(&content, content_end, self.span.end)
                .leading_next_with_documentation_comments()
                .fmt(f);
        });
        labelled(LabelId::of(JavaLabels::ImportDeclaration), &declaration).fmt(f);
    }
}
