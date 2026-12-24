// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/tasks/ast_tools/src/generators/formatter/format.rs

use std::io;

use proc_macro2::TokenStream;
use quote::quote;

use crate::{
    generators::{Generator, define_generator},
    output::Output,
    schema::{Def, Schema, StructOrEnum},
};

use super::{
    FORMATTER_GENERATED_PATH, ast_nodes::has_span, check_choice_payloads, enum_pattern, payload,
};

/// Generator for the formatter's `Format` implementations.
pub struct FormatterFormatGenerator;

define_generator!(FormatterFormatGenerator);

impl Generator for FormatterFormatGenerator {
    fn generate(&self, schema: &Schema) -> io::Result<Vec<Output>> {
        check_choice_payloads(schema)?;
        let path = format!("{FORMATTER_GENERATED_PATH}/format.rs");
        Ok(vec![Output { path, tokens: generate(schema) }])
    }
}

/// Nodes whose `fmt` prints no leading or trailing comments, because their own
/// printer or their parent's places them.
const AST_NODE_WITHOUT_PRINTING_COMMENTS_LIST: &[&str] = &[
    // The root has no parent to bound its comments, and prints those left at the end of the file.
    "CompilationUnit",
    // Comments before a unit go to its first declaration, and the root prints those after it.
    "OrdinaryCompilationUnit",
    "CompactCompilationUnit",
    "ModularCompilationUnit",
    // Their printers print the comments before `(`, and the declaration or lambda that holds them
    // places those after `)`, such as the comments before `->`.
    "FormalParameters",
    "RecordHeader",
    // The declaration, enum constant, or class instance creation that holds a body prints the
    // comments before its `{`, some of which move after it.
    "ClassBody",
    "InterfaceBody",
    "EnumBody",
    "AnnotationInterfaceBody",
    // The `try` statement prints `catch` with the comments before it,
    // and the next clause or the statement prints those after it.
    "CatchClause",
    // Its printer prints the parentheses, keeping the comments before the `)` inside them.
    "CatchParameter",
];

pub(super) fn generate(schema: &Schema) -> TokenStream {
    let impls = schema.visited().map(|item| {
        let ty = item.ty(schema);
        let body = generate_fmt_body(item, schema);
        quote! {
            impl<'a> Format<'a, JavaFormatContext<'a>> for AstNode<'_, 'a, #ty> {
                fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
                    #body
                }
            }
        }
    });

    quote! {
        use robusta_ast::*;
        use robusta_formatter_core::Format;
        use robusta_span::GetSpan;
        use crate::{
            ast_nodes::AstNode,
            formatter::{JavaFormatContext, JavaFormatter, JavaFormatterExt as _},
            print::FormatWrite,
        };

        #(#impls)*
    }
}

fn generate_fmt_body(item: StructOrEnum<'_>, schema: &Schema) -> TokenStream {
    if let StructOrEnum::Enum(enum_def) = item {
        let match_arms = enum_def.all_variants(schema).map(|variant| {
            let pattern = enum_pattern(enum_def, variant);
            let (ty, inner) = payload(variant, schema);
            let ty = ty.ty(schema);
            quote! {
                #pattern => {
                    AstNode::<#ty> {
                        inner: #inner,
                        parent: self.parent,
                        following_span_start: self.following_span_start,
                    }
                    .fmt(f);
                },
            }
        });
        return quote!( match self.inner { #(#match_arms)* } );
    }

    if !has_span(item) || AST_NODE_WITHOUT_PRINTING_COMMENTS_LIST.contains(&item.name()) {
        return quote!( self.write(f); );
    }
    // Most nodes have no comment near them: skip all of the comment handling below.
    quote! {
        if f.comments().is_quiet(self.span(), || self.enclosing_span(), self.following_span_start) {
            self.write(f);
            return;
        }
        self.format_leading_comments(f);
        self.write(f);
        self.format_trailing_comments(f);
    }
}
