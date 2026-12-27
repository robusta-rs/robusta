use std::ops::Range;

use robusta_ast::{AstKind, Comment, CompilationUnit, FormalParameter, TypeParameters};
use robusta_ast_visit::Visit;
use robusta_javadoc::{Javadoc, JavadocBuilder};
use robusta_span::GetSpan;

use super::DeclaredParameters;

/// The declarations that a file's Javadoc documents.
#[derive(Debug, Default)]
pub struct JavadocDeclarations<'a> {
    /// The comments that document a declaration, in source order as the visit is.
    attached: Vec<Javadoc<'a>>,
    /// The documented declarations that take `@param` tags, in source order.
    parameters: Vec<ParameterList>,
    names: Vec<&'a str>,
}

/// A declaration's `@param` subjects in [`JavadocDeclarations::names`].
#[derive(Debug)]
struct ParameterList {
    start: u32,
    names: Range<usize>,
    type_parameters: usize,
}

impl<'a> JavadocDeclarations<'a> {
    /// Collect the declarations, or none when the file has no documentation
    /// comment.
    pub fn collect(unit: &'a CompilationUnit<'a>) -> Self {
        if !unit.comments.iter().any(Comment::is_documentation) {
            return Self::default();
        }
        let mut collector = DeclarationCollector {
            builder: JavadocBuilder::new(unit.source_text, &unit.comments),
            declarations: Self::default(),
        };
        collector.visit_compilation_unit(unit);
        Self { attached: collector.builder.build(), ..collector.declarations }
    }

    /// Whether `document` documents a declaration. Part of a `///` run does not.
    pub(crate) fn is_attached(&self, document: Javadoc<'_>) -> bool {
        let span = document.span();
        self.attached
            .binary_search_by_key(&span.start, |attached| attached.span().start)
            .is_ok_and(|index| self.attached[index].span() == span)
    }

    /// The type parameters and parameters of the declaration `document`
    /// documents, if it takes `@param` tags.
    pub(crate) fn parameters(&self, document: Javadoc<'_>) -> Option<DeclaredParameters<'_>> {
        let start = document.attached_to();
        let index = self.parameters.binary_search_by_key(&start, |list| list.start).ok()?;
        let list = &self.parameters[index];
        let (type_parameters, parameters) =
            self.names[list.names.clone()].split_at(list.type_parameters);
        Some(DeclaredParameters { type_parameters, parameters })
    }

    fn push_parameters(
        &mut self,
        start: u32,
        type_parameters: Option<&'a TypeParameters<'a>>,
        parameters: impl Iterator<Item = &'a str>,
    ) {
        let type_parameters = type_parameters.map_or(&[][..], |list| &list.params);
        let first = self.names.len();
        self.names.extend(type_parameters.iter().map(|parameter| parameter.name.name));
        self.names.extend(parameters);
        let names = first..self.names.len();
        self.parameters.push(ParameterList {
            start,
            names,
            type_parameters: type_parameters.len(),
        });
    }
}

struct DeclarationCollector<'a> {
    builder: JavadocBuilder<'a>,
    declarations: JavadocDeclarations<'a>,
}

impl<'a> Visit<'a> for DeclarationCollector<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        if !self.builder.retrieve_attached_javadoc(kind) {
            return;
        }
        let declarations = &mut self.declarations;
        let start = kind.span().start;
        let names = |parameters: &'a [FormalParameter<'a>]| {
            parameters.iter().map(|parameter| parameter.name.name)
        };
        match kind {
            AstKind::MethodDeclaration(method) => {
                declarations.push_parameters(
                    start,
                    method.type_params.as_deref(),
                    names(&method.params.items),
                );
            }
            AstKind::ConstructorDeclaration(constructor) => declarations.push_parameters(
                start,
                constructor.type_params.as_deref(),
                names(&constructor.params.items),
            ),
            AstKind::ClassDeclaration(class) => {
                declarations.push_parameters(
                    start,
                    class.type_params.as_deref(),
                    std::iter::empty(),
                );
            }
            AstKind::InterfaceDeclaration(interface) => {
                declarations.push_parameters(
                    start,
                    interface.type_params.as_deref(),
                    std::iter::empty(),
                );
            }
            AstKind::RecordDeclaration(record) => declarations.push_parameters(
                start,
                record.type_params.as_deref(),
                record.header.components.iter().map(|component| component.name.name),
            ),
            _ => {}
        }
    }
}
