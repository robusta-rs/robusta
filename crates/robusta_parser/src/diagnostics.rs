// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/diagnostics.rs

use robusta_ast::ModifierKind;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_lexer::TokenKind;
use robusta_span::Span;

use crate::modifiers::ModifierKinds;

trait DiagnosticExt {
    fn with_allowed_modifier_help(self, allowed: ModifierKinds) -> Self;
}

impl DiagnosticExt for RobustaDiagnostic {
    fn with_allowed_modifier_help(self, allowed: ModifierKinds) -> Self {
        match allowed.count() {
            0 => self.with_help("No modifiers are allowed here."),
            1 => self.with_help(format!("Only {allowed} modifier is allowed here.")),
            _ => self.with_help(format!("Allowed modifiers are: {allowed}")),
        }
    }
}

macro_rules! parser_diagnostics {
    (
        $(
            $name:ident($($parameter:ident : $ty:ty),* $(,)?)
                @ $primary:ident => $body:expr
        );* $(;)?
    ) => {
        #[derive(Debug, Clone)]
        #[expect(non_camel_case_types)]
        pub enum ParserDiagnostic<'a> {
            $(
                $name { $($parameter: $ty),* },
            )*
            /// A diagnostic materialized by an earlier pipeline stage.
            Eager(Box<RobustaDiagnostic>),
        }

        impl<'a> ParserDiagnostic<'a> {
            /// Materialize the diagnostic, allocating its strings and labels.
            #[cold]
            pub fn into_diagnostic(self) -> RobustaDiagnostic {
                match self {
                    $(
                        Self::$name { $($parameter),* } => $body,
                    )*
                    Self::Eager(diagnostic) => *diagnostic,
                }
            }

            /// Project the source span without allocating diagnostic strings.
            pub fn primary_span(&self) -> Span {
                match self {
                    $(
                        Self::$name { $primary, .. } => *$primary,
                    )*
                    Self::Eager(diagnostic) => diagnostic.primary_span(),
                }
            }

            pub fn eager(diagnostic: RobustaDiagnostic) -> Self {
                Self::Eager(Box::new(diagnostic))
            }
        }

        $(
            #[inline]
            pub fn $name<'a>($($parameter: $ty),*) -> ParserDiagnostic<'a> {
                ParserDiagnostic::$name { $($parameter),* }
            }
        )*
    };
}

parser_diagnostics! {
    overlong_source(span: Span) @ span => {
        RobustaDiagnostic::error("source length exceeds 4 GiB limit").with_label(span)
    };

    file_appears_to_be_binary(span: Span) @ span => {
        RobustaDiagnostic::error("file appears to be binary").with_label(span)
    };

    expected(what: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {what}"))
            .with_label(span.primary_label(format!("{what} expected here")))
    };

    identifier_reserved_word(what: &'static str, reserved: TokenKind, span: Span) @ span => {
        let reserved = reserved.to_str();
        RobustaDiagnostic::error(format!(
            "expected {what}, but `{reserved}` is a reserved word that cannot be used here"
        ))
        .with_label(span)
    };

    expected_token(expected: TokenKind, found: TokenKind, span: Span) @ span => {
        let expected = expected.to_str();
        let found = found.to_str();
        RobustaDiagnostic::error(format!("expected `{expected}` but found `{found}`"))
            .with_label(span.primary_label(format!("`{expected}` expected")))
    };

    expected_closing(
        expected_closing: TokenKind,
        found: TokenKind,
        span: Span,
        opening_span: Span,
    ) @ span => {
        let expected_closing = expected_closing.to_str();
        let found = found.to_str();
        RobustaDiagnostic::error(format!("expected `{expected_closing}` but found `{found}`"))
            .with_labels([
                span.primary_label(format!("`{expected_closing}` expected")),
                opening_span.label("Opened here"),
            ])
    };

    expected_closing_or_separator(
        expected_closing: TokenKind,
        expected_separator: TokenKind,
        found: TokenKind,
        span: Span,
        opening_span: Span,
    ) @ span => {
        let expected_closing = expected_closing.to_str();
        let expected_separator = expected_separator.to_str();
        let found = found.to_str();
        RobustaDiagnostic::error(format!(
            "expected `{expected_separator}` or `{expected_closing}` but found `{found}`"
        ))
        .with_labels([
            span.primary_label(format!("`{expected_separator}` or `{expected_closing}` expected")),
            opening_span.label("Opened here"),
        ])
    };

    expected_enum_constants_end(found: TokenKind, span: Span, opening_span: Span) @ span => {
        let found = found.to_str();
        RobustaDiagnostic::error(format!("expected `,`, `;`, or `}}` but found `{found}`"))
            .with_labels([
                span.primary_label("`,`, `;`, or `}` expected"),
                opening_span.label("Opened here"),
            ])
    };

    expected_conditional_alternative(
        found: TokenKind,
        span: Span,
        question_span: Span,
    ) @ span => {
        let found = found.to_str();
        RobustaDiagnostic::error(format!("expected `:` but found `{found}`")).with_labels([
            span.primary_label("`:` expected"),
            question_span.label("Conditional starts here"),
        ])
    };

    expected_method_body(span: Span) @ span => {
        RobustaDiagnostic::error("expected a method body or `;`").with_label(span)
    };

    compact_source_without_method(span: Span) @ span => {
        RobustaDiagnostic::error(
            "expected at least one method declaration in a compact source file",
        )
        .with_label(span)
    };

    compact_source_initializer(span: Span) @ span => {
        RobustaDiagnostic::error("initializer blocks are not valid in compact source files")
            .with_label(span)
    };

    compact_source_constructor(span: Span) @ span => {
        RobustaDiagnostic::error("constructors are not valid in compact source files")
            .with_label(span)
    };

    expected_type_declaration(span: Span) @ span => {
        RobustaDiagnostic::error(
            "expected a class, interface, enum, record, or annotation interface declaration",
        )
        .with_label(span)
    };

    varargs_component_last(span: Span) @ span => {
        RobustaDiagnostic::error("a varargs record component must be the final component")
            .with_label(span)
            .with_help("Move the varargs component to the end of the record header.")
    };

    interface_initializer(span: Span) @ span => {
        RobustaDiagnostic::error("expected an interface member declaration").with_label(span)
    };

    interface_constructor(span: Span) @ span => {
        RobustaDiagnostic::error("constructors are not valid interface members").with_label(span)
    };

    expected_local_type_declaration(span: Span) @ span => {
        RobustaDiagnostic::error("expected a local class, enum, record, or interface declaration")
            .with_label(span)
    };

    variable_declaration_single_statement(span: Span) @ span => {
        RobustaDiagnostic::error(
            "a variable declaration cannot appear in a single-statement context",
        )
        .with_label(span)
        .with_help("Wrap this declaration in a block.")
    };

    declaration_single_statement(span: Span) @ span => {
        RobustaDiagnostic::error("a declaration cannot appear in a single-statement context")
            .with_label(span)
            .with_help("Wrap this declaration in a block.")
    };

    class_declaration(span: Span) @ span => {
        RobustaDiagnostic::error("invalid class declaration").with_label(span).with_help(
            "Classes can only be declared at the top level, as a member, or inside a block.",
        )
    };

    extends_clause_already_seen(span: Span) @ span => {
        RobustaDiagnostic::error("`extends` clause already seen").with_label(span)
    };

    clause_must_precede(
        clause: TokenKind,
        other_clause: TokenKind,
        span: Span,
        other_span: Span,
    ) @ span => {
        let clause = clause.to_str();
        let other_clause = other_clause.to_str();
        RobustaDiagnostic::error(format!(
            "`{clause}` clause must precede `{other_clause}` clause"
        ))
        .with_labels([
            other_span.label(format!("`{other_clause}` clause found here")),
            span.primary_label(format!("`{clause}` clause found here")),
        ])
        .with_help(format!("Move the `{clause}` clause before the `{other_clause}` clause."))
    };

    classes_can_only_extend_single_class(span: Span) @ span => {
        RobustaDiagnostic::error("classes can only extend a single class")
            .with_label(span)
            .with_help("Remove the extra superclass or use interfaces for multiple inheritance.")
    };

    clause_already_seen(clause: TokenKind, span: Span, seen_span: Span) @ span => {
        let clause = clause.to_str();
        RobustaDiagnostic::error(format!("`{clause}` clause already seen"))
            .with_labels([span, seen_span])
            .with_help(format!("Merge the two `{clause}` clauses into one with a `,`."))
    };

    interface_implements(span: Span) @ span => {
        RobustaDiagnostic::error("an interface declaration cannot have an `implements` clause")
            .with_label(span)
    };

    void_not_allowed(span: Span) @ span => {
        RobustaDiagnostic::error("`void` is only valid as a method return type").with_label(span)
    };

    array_initializer_in_var(span: Span) @ span => {
        RobustaDiagnostic::error("`var` declarations need an expression initializer")
            .with_label(span)
            .with_help("Use an expression initializer or an explicit array type.")
    };

    expected_pattern(span: Span) @ span => {
        RobustaDiagnostic::error("expected a pattern").with_label(span)
    };

    primitive_cast_bounds(span: Span) @ span => {
        RobustaDiagnostic::error("a cast to a primitive type cannot have additional bounds")
            .with_label(span)
    };

    expected_expression(span: Span) @ span => {
        RobustaDiagnostic::error("expected an expression").with_label(span)
    };

    incomplete_qualified_super(span: Span) @ span => {
        RobustaDiagnostic::error(
            "expected a member access or method reference after qualified `super`",
        )
        .with_label(span)
    };

    array_creation_type_arguments(span: Span) @ span => {
        RobustaDiagnostic::error("an array creation cannot use explicit constructor type arguments")
            .with_label(span)
    };

    primitive_creation_without_dimension(span: Span) @ span => {
        RobustaDiagnostic::error("a primitive array creation needs an array dimension")
            .with_label(span)
    };

    array_creation_diamond(span: Span) @ span => {
        RobustaDiagnostic::error("an array creation cannot use the diamond `<>`").with_label(span)
    };

    qualified_array_creation(span: Span) @ span => {
        RobustaDiagnostic::error("a qualified `new` creates an inner class, not an array")
            .with_label(span)
    };

    sized_dimension_after_empty(span: Span) @ span => {
        RobustaDiagnostic::error("a sized array dimension cannot follow an empty one")
            .with_label(span)
    };

    invalid_assignment(span: Span) @ span => {
        RobustaDiagnostic::error("this expression cannot be assigned to").with_label(span)
    };

    lambda_varargs_parameter_last(span: Span) @ span => {
        RobustaDiagnostic::error("a varargs parameter must be the final lambda parameter")
            .with_label(span)
            .with_help("Move the varargs parameter to the end of the parameter list.")
    };

    mixed_lambda_parameters(span: Span) @ span => {
        RobustaDiagnostic::error("lambda parameters must either all declare types or all omit them")
            .with_label(span)
            .with_help("Declare a type for every parameter or omit every parameter type.")
    };

    receiver_parameter_first(span: Span) @ span => {
        RobustaDiagnostic::error("a receiver parameter must be the first parameter")
            .with_label(span)
            .with_help("Move the receiver parameter to the start of the parameter list.")
    };

    varargs_parameter_last(span: Span) @ span => {
        RobustaDiagnostic::error("a varargs parameter must be the final parameter")
            .with_label(span)
            .with_help("Move the varargs parameter to the end of the parameter list.")
    };

    expected_module_directive(span: Span) @ span => {
        RobustaDiagnostic::error(
            "expected a module directive (`requires`, `exports`, `opens`, `uses`, or `provides`)",
        )
        .with_label(span)
    };

    multiple_declarations_in_for_loop_head(span: Span) @ span => {
        RobustaDiagnostic::error("only a single variable is allowed in an enhanced `for` statement")
            .with_label(span)
    };

    second_constructor_invocation(span: Span) @ span => {
        RobustaDiagnostic::error("only one constructor invocation is allowed")
            .with_label(span)
            .with_help("Remove the additional constructor invocation.")
    };

    expected_qualified_super(span: Span) @ span => {
        RobustaDiagnostic::error("expected `.super` in the constructor invocation").with_label(span)
    };

    not_a_statement_expression(span: Span) @ span => {
        RobustaDiagnostic::error("this expression cannot be used as a statement").with_label(span)
    };

    return_statement_in_switch_expression(span: Span) @ span => {
        RobustaDiagnostic::error("a `return` statement cannot be used inside a switch expression")
            .with_label(span)
    };

    return_statement_in_initializer_or_compact_constructor(span: Span) @ span => {
        RobustaDiagnostic::error(
            "a `return` statement cannot be used inside an initializer or a compact constructor",
        )
        .with_label(span)
    };

    yield_statement(span: Span) @ span => {
        RobustaDiagnostic::error("a `yield` statement is only allowed in a switch expression")
            .with_label(span)
    };

    expected_switch_label_end(span: Span) @ span => {
        RobustaDiagnostic::error("expected `:` or `->` after a switch label").with_label(span)
    };

    expected_switch_clause(span: Span) @ span => {
        RobustaDiagnostic::error("expected `case` or `default` in a `switch` block")
            .with_label(span)
    };

    default_only_with_null(span: Span) @ span => {
        RobustaDiagnostic::error("`default` may only be combined with `null` in a switch label")
            .with_label(span)
    };

    switch_multiple_default(first_default: Span, other_default: Span) @ other_default => {
        RobustaDiagnostic::error("a `default` label cannot appear more than once in a `switch`")
            .with_labels([
                other_default.primary_label("Another `default` label cannot appear here"),
                first_default.label("First `default` label is here"),
            ])
    };

    expected_case_pattern(span: Span) @ span => {
        RobustaDiagnostic::error("expected a pattern after `,` in the switch label")
            .with_label(span)
    };

    expected_catch_finally(span: Span) @ span => {
        RobustaDiagnostic::error("expected `catch` or `finally` after the `try` block")
            .with_label(span)
    };

    invalid_resource(span: Span) @ span => {
        RobustaDiagnostic::error("a resource variable access must be a name or field access")
            .with_label(span)
    };

    expected_primitive_type(span: Span) @ span => {
        RobustaDiagnostic::error("expected a primitive type").with_label(span)
    };

    empty_type_argument_list(span: Span) @ span => {
        RobustaDiagnostic::error("expected a type argument").with_label(span)
    };

    empty_type_parameter_list(span: Span) @ span => {
        RobustaDiagnostic::error("expected a type parameter").with_label(span)
    };

    expected_end_after_module(span: Span) @ span => {
        RobustaDiagnostic::error("expected end of file after the module declaration")
            .with_label(span)
    };

    field_cannot_have_type_parameters(allowed_on: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(format!("type parameters are only allowed on {allowed_on}"))
            .with_label(span)
    };

    access_modifier_already_seen(span: Span) @ span => {
        RobustaDiagnostic::error("access modifier already seen")
            .with_label(span)
            .with_help("Remove the duplicate modifier.")
    };

    modifier_already_seen(modifier: ModifierKind, span: Span) @ span => {
        RobustaDiagnostic::error(format!("`{}` modifier already seen", modifier.as_str()))
            .with_label(span)
            .with_help("Remove the duplicate modifier.")
    };

    modifier_cannot_be_used_with_other_modifier(
        modifier: ModifierKind,
        other_modifier: ModifierKind,
        span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!(
            "`{}` modifier cannot be used with `{}` modifier",
            modifier.as_str(),
            other_modifier.as_str()
        ))
        .with_label(span)
    };

    modifier_cannot_be_used_here(
        modifier: ModifierKind,
        allowed: ModifierKinds,
        span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!("`{}` modifier cannot be used here", modifier.as_str()))
            .with_label(span)
            .with_allowed_modifier_help(allowed)
    };

    cannot_appear_on_a_parameter(
        modifier: ModifierKind,
        allowed: ModifierKinds,
        span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!(
            "`{}` modifier cannot appear on a parameter",
            modifier.as_str()
        ))
        .with_label(span)
        .with_allowed_modifier_help(allowed)
    };

    method_cannot_have_implementation(
        name: &'a str,
        modifier: ModifierKind,
        span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!(
            "method `{name}` cannot have an implementation because it is marked `{}`",
            modifier.as_str()
        ))
        .with_label(span)
    };

    interface_method_cannot_have_implementation(name: &'a str, span: Span) @ span => {
        RobustaDiagnostic::error(format!(
            "interface method `{name}` cannot have an implementation"
        ))
        .with_label(span)
        .with_help("Remove the body, or mark the method `default`, `static` or `private`.")
    };

    // Adapted from https://github.com/rust-lang/rust/blob/f516a2cf64d7968acca0ca006efd395506af700e/compiler/rustc_parse/src/parser/diagnostics.rs
    merge_conflict_marker(
        start_span: Span,
        base_span: Option<Span>,
        middle_span: Option<Span>,
        end_span: Option<Span>,
    ) @ start_span => {
        let next_marker = if base_span.is_some() { "|||||||" } else { "=======" };
        let mut diagnostic = RobustaDiagnostic::error("encountered a Git conflict marker")
            .and_label(start_span.primary_label(format!(
                "between this marker and `{next_marker}` is the code that we're merging into"
            )))
            .with_help(
                "Conflict markers indicate that a merge was started but could not be completed \
                 due to merge conflicts.\n\
                 To resolve a conflict, keep only the code you want and then delete the lines \
                 containing conflict markers.\n\
                 If you're having merge conflicts after pulling new code, the top section is the \
                 code you already had and the bottom section is the remote code.\n\
                 If you're in the middle of a rebase, the top section is the code being rebased \
                 onto and the bottom section is the code coming from the current commit being \
                 rebased.\n\
                 If you have nested conflicts, resolve the outermost conflict first.",
            );

        if let Some(base) = base_span {
            diagnostic = diagnostic.and_label(base.label(
                "between this marker and `=======` is the base code \
                 (what the two refs diverged from)",
            ));
        }

        if let Some(middle) = middle_span {
            diagnostic = diagnostic
                .and_label(middle.label("between this marker and `>>>>>>>` is the incoming code"));
        } else {
            // Incomplete conflict - missing middle or end markers
            diagnostic = diagnostic.with_help(
                "This conflict marker appears to be incomplete \
                 (missing `=======` or `>>>>>>>`).\n\
                 Check if the conflict markers were accidentally modified or partially deleted.",
            );
        }

        if let Some(end) = end_span {
            diagnostic = diagnostic.and_label(end.label("this marker concludes the conflict region"));
        }

        diagnostic
    };
}

impl ParserDiagnostic<'_> {
    /// Whether both report the same message at the same place. Labels and help may differ.
    pub fn same_identity(&self, other: &Self) -> bool {
        self.primary_span() == other.primary_span()
            && self.clone().into_diagnostic().message == other.clone().into_diagnostic().message
    }
}
