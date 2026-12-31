// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/lib.rs

//! Recursive-descent parser for Java 27 syntax.
//!
//! Consumes [`robusta_lexer`] tokens into an arena-allocated [`robusta_ast`] tree.
//! Syntax errors recover at declaration, member, statement, and selected-list
//! boundaries. Reject results with diagnostics before formatting or linting.
//!
//! # Examples
//!
//! <https://github.com/robusta-rs/robusta/blob/main/crates/robusta_parser/examples/parser.rs>
//!
//! ```rust,ignore
#![doc = include_str!("../examples/parser.rs")]
//! ```
//!
//! # Visitor
//!
//! <https://github.com/robusta-rs/robusta/blob/main/crates/robusta_parser/examples/visitor.rs>

use robusta_allocator::{Allocator, Box, Dummy, GetAllocator, Vec};
use robusta_ast::{
    Annotation, AnnotationArgument, AnnotationInterfaceBody, AnnotationInterfaceDeclaration,
    AnnotationInterfaceElementDeclaration, AnnotationInterfaceMember, ArrayDimension,
    ArrayInitializer, ArrayTypeDimension, AssignmentTarget, BindingIdentifier, Block, Callee,
    CatchClause, CatchParameter, CatchType, ClassBody, ClassDeclaration, ClassMember, ClassType,
    Comment, CompactCompilationUnit, CompactConstructorDeclaration, CompilationUnit,
    CompilationUnitContent, ComponentPattern, ConstructorDeclaration, ConstructorInvocation,
    ConstructorInvocationKind, ElementValue, ElementValueArrayInitializer, ElementValuePair,
    EnumBody, EnumConstant, EnumDeclaration, Expression, FieldDeclaration, ForInit,
    FormalParameter, FormalParameters, IdentifierName, IdentifierReference, ImportDeclaration,
    ImportItem, ImportKind, InitializerBlock, InstanceofRhs, InterfaceBody, InterfaceDeclaration,
    InterfaceMember, KeywordModifier, LabelIdentifier, LambdaBody, LocalTypeDeclaration,
    LocalVariableDeclaration, MethodDeclaration, MethodReferenceTarget, MethodResult, Modifier,
    ModifierKind, ModuleDeclaration, ModuleDirective, Name, PackageDeclaration,
    PackageDirectiveKind, Pattern, PrimitiveTypeKind, ReceiverParameter, RecordComponent,
    RecordDeclaration, RecordHeader, RecordPattern, Resource, Statement, StatementExpressionList,
    SwitchItem, SwitchLabel, SwitchRuleBody, Type, TypeArgument, TypeArguments, TypeDeclaration,
    TypeName, TypeParameter, TypeParameters, TypePattern, VariableDeclarator, VariableInitializer,
    VariableType, WildcardBound, WildcardBoundKind,
    builder::{AstBuild, AstBuilder, GetAstBuilder},
};
use robusta_diagnostics::RobustaDiagnostic;
use robusta_lexer::{Token, TokenKind};
use robusta_span::{GetSpan, Span};
use robusta_syntax::{
    operator::{AssignOp, BinaryOp, UnaryOp, UpdateOp},
    precedence::{GetPrecedence, Precedence},
};

mod ast_builder;
mod context;
mod cursor;
mod error_handler;
mod list;
mod modifiers;
mod source;

mod java;

mod diagnostics;

use ast_builder::ParserAstBuilder;
use context::{Context, StatementContext};
use diagnostics::ParserDiagnostic;
use error_handler::FatalError;
use modifiers::{ACCESS_KINDS, ModifierKinds, Modifiers, VARIABLE_KINDS};
pub use source::Source;
use source::ValidSource;

/// Return value of [`Source::parse`], consisting of AST, errors and comments.
///
/// ## Errors
///
/// The parser is able to recover from some syntax errors and continue parsing.
/// When this happens:
///
/// 1. [`diagnostics`] will be non-empty
/// 2. [`unit`] will contain what could be parsed
/// 3. [`fatal_error`] will be `false`
///
/// When the parser cannot recover, [`unit`] will be empty and [`fatal_error`]
/// will be `true`.
///
/// [`unit`]: ParserReturn::unit
/// [`diagnostics`]: ParserReturn::diagnostics
/// [`fatal_error`]: ParserReturn::fatal_error
#[non_exhaustive]
pub struct ParserReturn<'a> {
    /// The parsed AST, owning comments in source order.
    ///
    /// Will be empty, with span `0..0`, if the parser encountered a fatal error.
    pub unit: CompilationUnit<'a>,

    /// Lexical and syntax errors, in source order.
    pub diagnostics: std::vec::Vec<RobustaDiagnostic>,

    /// Whether the parser could not recover from an error.
    ///
    /// If `false`, [`diagnostics`](ParserReturn::diagnostics) may still contain
    /// errors. If `true`, it contains at least one.
    pub fatal_error: bool,
}

impl<'a> Source<'a> {
    /// Parse this [`Source`] into an arena-allocated unit owning its comments.
    ///
    /// Returns an empty unit on an unrecoverable error, such as a source which is
    /// not valid UTF-8 or exceeds [`robusta_lexer::MAX_LEN`]. Recoverable errors are
    /// stored inside [`ParserReturn::diagnostics`]. Reject results with diagnostics
    /// before formatting or linting.
    ///
    /// # Example
    ///
    /// ```
    /// use robusta_allocator::Allocator;
    /// use robusta_ast::CompilationUnitContent;
    /// use robusta_parser::Source;
    ///
    /// let allocator = Allocator::default();
    /// let ret = Source::from_str("class Example {}", &allocator).parse();
    /// assert!(ret.diagnostics.is_empty());
    /// let CompilationUnitContent::Ordinary(unit) = &ret.unit.content else {
    ///     panic!("expected an ordinary compilation unit");
    /// };
    /// assert_eq!(unit.types.len(), 1);
    /// ```
    pub fn parse(self) -> ParserReturn<'a> {
        let allocator = self.allocator();
        match ValidSource::new(self) {
            Ok(source) => Parser::new(&source).parse(),
            Err(error) => ParserReturn {
                unit: empty_unit(allocator, "", &[]),
                diagnostics: vec![error.into_diagnostic()],
                fatal_error: true,
            },
        }
    }
}

/// Build an empty fatal unit retaining the source text and lexed comments.
fn empty_unit<'a>(
    allocator: &'a Allocator,
    source: &'a str,
    comments: &[Comment],
) -> CompilationUnit<'a> {
    let mut unit = CompilationUnit::dummy(allocator);
    unit.source_text = source;
    unit.comments = Vec::from_iter_in(comments.iter().copied(), &allocator);
    // The unit keeps `NodeId::ROOT`. Its form takes the first ID the parser
    // assigns, keeping the two distinct.
    unit.content.set_node_id(ParserAstBuilder::new(allocator).node_id());
    unit
}

struct Parser<'a> {
    ast: ParserAstBuilder<'a>,
    source: &'a str,
    tokens: std::vec::Vec<Token>,
    /// Decoded names use the arena. Ordinary names borrow `source`.
    identifier_names: rustc_hash::FxHashMap<u32, &'a str>,
    /// Lexed comments for the compilation unit.
    comments: std::vec::Vec<Comment>,
    idx: usize,
    errors: std::vec::Vec<ParserDiagnostic<'a>>,
    lexical_error_spans: std::vec::Vec<Span>,
    recovery_enabled: bool,
    ctx: Context,
    fatal_error: Option<FatalError<'a>>,
}

struct OrdinaryOrCompactUnit<'a> {
    compact: Option<CompactCompilationUnit<'a>>,
    types: Vec<'a, TypeDeclaration<'a>>,
}

impl<'a> Parser<'a> {
    fn new(source: &ValidSource<'a>) -> Self {
        let allocator = source.allocator();
        let source = source.source_text();
        let lexed = robusta_lexer::tokenize(source);
        let lexical_error_spans =
            lexed.errors.iter().map(RobustaDiagnostic::primary_span).collect();
        Self {
            ast: ParserAstBuilder::new(allocator),
            source,
            tokens: lexed.tokens,
            identifier_names: lexed
                .identifier_names
                .into_iter()
                .map(|(start, name)| (start, allocator.alloc_str(&name)))
                .collect(),
            comments: lexed.comments,
            idx: 0,
            errors: lexed.errors.into_iter().map(ParserDiagnostic::eager).collect(),
            lexical_error_spans,
            recovery_enabled: true,
            ctx: Context::empty(),
            fatal_error: None,
        }
    }

    fn parse(mut self) -> ParserReturn<'a> {
        let mut unit = self.compilation_unit();
        let mut has_fatal_error = false;
        if let Some(fatal_error) = self.fatal_error.take() {
            has_fatal_error = true;
            self.errors.truncate(fatal_error.errors_len);
            self.record_error(fatal_error.error);
            unit = empty_unit(self.allocator(), self.source, &self.comments);
        }
        // Recording an error at a merge conflict makes the conflict the fatal error.
        if let Some(conflict) = self.fatal_error.take() {
            // Parsing stopped here, so drop the lexer's errors past it.
            let stop = conflict.error.primary_span().start;
            self.errors.retain(|error| error.primary_span().start < stop);
            self.errors.push(conflict.error);
        }
        let mut diagnostics = self
            .errors
            .into_iter()
            .map(ParserDiagnostic::into_diagnostic)
            .collect::<std::vec::Vec<_>>();
        diagnostics.sort_by_key(|error| {
            let span = error.primary_span();
            (span.start, span.end)
        });
        ParserReturn { unit, diagnostics, fatal_error: has_fatal_error }
    }

    fn compilation_unit(&mut self) -> CompilationUnit<'a> {
        // Leading annotations may belong to `package` (JLS §7.4.1).
        let package = if self.kind() == TokenKind::Package
            || (self.kind() == TokenKind::At && self.kind_after_annotations() == TokenKind::Package)
        {
            let package = self.package_declaration();
            if self.has_fatal_error() {
                self.recover_body_item(false);
                None
            } else {
                Some(package)
            }
        } else {
            None
        };

        let imports = self.collect_list(|parser| {
            while parser.kind() == TokenKind::Import {
                let import = parser.import_declaration();
                if !parser.has_fatal_error() {
                    return Some(ImportItem::Import(import));
                }
                parser.recover_body_item(false);
            }
            if !parser.at_semicolons_before_import_or_module(package.is_none()) {
                return None;
            }
            let semi = parser.eat(TokenKind::Semicolon)?;
            Some(ImportItem::new_empty_statement(semi.span, parser))
        });

        let content = if package.is_none() && self.at_module_declaration() {
            // Modular units contain only imports and a module (JLS §7.3/§7.7).
            let module = self.module_declaration();
            if self.kind() != TokenKind::Eof {
                self.set_fatal_error(diagnostics::expected_end_after_module(self.cur().span));
            }
            let span =
                imports.first().map_or(module.span, |import| import.span().cover(module.span));
            CompilationUnitContent::new_modular_compilation_unit(span, imports, module, self)
        } else if package.is_none() && !self.has_fatal_error() {
            // The trial parses would take an error that already ended parsing.
            let unit = self.ordinary_or_compact_compilation_unit();
            match unit.compact {
                Some(mut compact) => {
                    compact.span = imports
                        .first()
                        .map_or(compact.span, |import| import.span().cover(compact.span));
                    compact.imports = imports;
                    CompilationUnitContent::Compact(compact)
                }
                None => self.ordinary_content(None, imports, unit.types),
            }
        } else {
            let types = self.ordinary_type_declarations();
            self.ordinary_content(package, imports, types)
        };

        // Cannot overflow `u32`: `ValidSource::new` rejects sources longer than `MAX_LEN`.
        #[expect(clippy::cast_possible_truncation)]
        let end = self.source.len() as u32;
        let comments = Vec::from_iter_in(self.comments.iter().copied(), self);
        CompilationUnit::new(
            Span::new(0, end),
            self.source,
            comments,
            content,
            // The default builder assigns ID zero (`NodeId::ROOT`) to the unit.
            // `ParserAstBuilder` starts at one, keeping every child ID distinct.
            &AstBuilder::new(self.allocator()),
        )
    }

    /// Build ordinary content with a span excluding surrounding trivia.
    fn ordinary_content(
        &self,
        package: Option<PackageDeclaration<'a>>,
        imports: Vec<'a, ImportItem<'a>>,
        types: Vec<'a, TypeDeclaration<'a>>,
    ) -> CompilationUnitContent<'a> {
        let start = package
            .as_ref()
            .map(|package| package.span)
            .or_else(|| imports.first().map(GetSpan::span))
            .or_else(|| types.first().map(GetSpan::span));
        let span = start.map_or_else(
            || Span::empty(0),
            |start| {
                let end = types
                    .last()
                    .map(GetSpan::span)
                    .or_else(|| imports.last().map(GetSpan::span))
                    .or_else(|| package.as_ref().map(|package| package.span))
                    .unwrap_or(start);
                start.cover(end)
            },
        );
        CompilationUnitContent::new_ordinary_compilation_unit(span, package, imports, types, self)
    }

    fn ordinary_or_compact_compilation_unit(&mut self) -> OrdinaryOrCompactUnit<'a> {
        let unit_start = self.idx;
        let errors_pos = self.errors.len();
        self.recovery_enabled = false;
        let starts_like_ordinary =
            self.kind() == TokenKind::Semicolon || self.at_type_declaration_start_with_modifiers();
        let types = self.ordinary_type_declarations();
        let Some(ordinary_error) = self.fatal_error.take() else {
            self.recovery_enabled = true;
            return OrdinaryOrCompactUnit { compact: None, types };
        };
        self.idx = unit_start;
        self.errors.truncate(errors_pos);
        let compact = self.compact_compilation_unit();
        self.recovery_enabled = true;
        let Some(compact_error) = self.fatal_error.take() else {
            return OrdinaryOrCompactUnit { compact: Some(compact), types: Vec::new_in(self) };
        };
        self.idx = unit_start;
        self.errors.truncate(errors_pos);
        // Prefer the parse that reached farther. Break ties by the source start.
        if ordinary_error.idx > compact_error.idx
            || (ordinary_error.idx == compact_error.idx && starts_like_ordinary)
        {
            let types = self.ordinary_type_declarations();
            OrdinaryOrCompactUnit { compact: None, types }
        } else {
            let compact = self.compact_compilation_unit();
            OrdinaryOrCompactUnit { compact: Some(compact), types: Vec::new_in(self) }
        }
    }

    fn ordinary_type_declarations(&mut self) -> Vec<'a, TypeDeclaration<'a>> {
        self.collect_list(|parser| {
            loop {
                // A lone `;` is an empty declaration (JLS §7.6).
                if let Some(semi) = parser.eat(TokenKind::Semicolon) {
                    return Some(TypeDeclaration::new_empty_statement(semi.span, parser));
                }
                if parser.kind() == TokenKind::Eof {
                    return None;
                }
                let ty = parser.type_declaration();
                if !parser.has_fatal_error() {
                    return Some(ty);
                }
                parser.recover_top_level_declaration();
            }
        })
    }

    #[inline]
    fn alloc<T>(&self, value: T) -> Box<'a, T> {
        Box::new_in(value, self)
    }
}

impl<'a> GetAllocator<'a> for Parser<'a> {
    #[inline]
    fn allocator(&self) -> &'a Allocator {
        self.ast.allocator()
    }
}

impl<'a> GetAstBuilder<'a> for Parser<'a> {
    type Builder = ParserAstBuilder<'a>;

    #[inline]
    fn builder(&self) -> &ParserAstBuilder<'a> {
        &self.ast
    }
}

#[cfg(test)]
mod tests;
