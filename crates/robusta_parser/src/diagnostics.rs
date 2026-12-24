use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

/// A syntax error, holding its arguments until [`Self::into_diagnostic`] builds the message.
///
/// One pointer wide, so that a grammar function returns its [`Result`] in registers.
#[derive(Debug, Clone)]
pub struct ParserDiagnostic {
    inner: Box<ParserDiagnosticInner>,
}

const _: () = assert!(size_of::<ParserDiagnostic>() == size_of::<usize>());

macro_rules! parser_diagnostics {
    (
        $(
            $name:ident($($parameter:ident : $ty:ty),* $(,)?)
                @ $primary:ident => $body:expr
        );* $(;)?
    ) => {
        #[derive(Debug, Clone)]
        #[expect(non_camel_case_types)]
        enum ParserDiagnosticInner {
            $(
                $name { $($parameter: $ty),* },
            )*
            /// A diagnostic materialized by an earlier pipeline stage.
            Eager(Box<RobustaDiagnostic>),
        }

        impl ParserDiagnostic {
            /// Materialize the diagnostic, allocating its strings and labels.
            #[cold]
            pub fn into_diagnostic(self) -> RobustaDiagnostic {
                match *self.inner {
                    $(
                        ParserDiagnosticInner::$name { $($parameter),* } => $body,
                    )*
                    ParserDiagnosticInner::Eager(diagnostic) => *diagnostic,
                }
            }

            /// Project the source span without allocating diagnostic strings.
            pub fn primary_span(&self) -> Span {
                match &*self.inner {
                    $(
                        ParserDiagnosticInner::$name { $primary, .. } => *$primary,
                    )*
                    ParserDiagnosticInner::Eager(diagnostic) => diagnostic.primary_span(),
                }
            }

            pub fn eager(diagnostic: RobustaDiagnostic) -> Self {
                Self { inner: Box::new(ParserDiagnosticInner::Eager(Box::new(diagnostic))) }
            }
        }

        $(
            #[cold]
            #[inline(never)]
            pub fn $name($($parameter: $ty),*) -> ParserDiagnostic {
                ParserDiagnostic { inner: Box::new(ParserDiagnosticInner::$name { $($parameter),* }) }
            }
        )*
    };
}

parser_diagnostics! {
    expected(what: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {what}"))
            .with_label(span.primary_label(format!("{what} expected here")))
    };

    expected_closing(what: &'static str, span: Span, opening_span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {what}")).with_labels([
            span.primary_label(format!("{what} expected here")),
            opening_span.label("Opened here"),
        ])
    };

    expected_conditional_alternative(span: Span, question_span: Span) @ span => {
        RobustaDiagnostic::error("expected `:` in the conditional expression").with_labels([
            span.primary_label("`:` in the conditional expression expected here"),
            question_span.label("Conditional starts here"),
        ])
    };

    expected_closing_or_separator(
        separator: &'static str,
        what: &'static str,
        span: Span,
        opening_span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!("expected {separator} or {what}")).with_labels([
            span.primary_label(format!("{separator} or {what} expected here")),
            opening_span.label("Opened here"),
        ])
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

    void_not_allowed(span: Span) @ span => {
        RobustaDiagnostic::error("`void` is only valid as a method return type").with_label(span)
    };

    multiple_variables_in_var(span: Span) @ span => {
        RobustaDiagnostic::error("`var` declarations must declare exactly one variable")
            .with_label(span)
            .with_help("Split the declaration or use an explicit type.")
    };

    missing_initializer_in_var(span: Span) @ span => {
        RobustaDiagnostic::error("`var` declarations need an initializer")
            .with_label(span)
            .with_help("Add an initializer or use an explicit type.")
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

    expected_method_arguments(span: Span) @ span => {
        RobustaDiagnostic::error("expected `(` after explicit method type arguments")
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

    var_varargs_parameter(span: Span) @ span => {
        RobustaDiagnostic::error("`var` lambda parameters cannot be varargs")
            .with_label(span)
            .with_help("Use an explicit element type for the varargs parameter.")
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

    expected_module(span: Span) @ span => {
        RobustaDiagnostic::error("expected `module`").with_label(span)
    };

    expected_provides_with(span: Span) @ span => {
        RobustaDiagnostic::error("expected `with` in a `provides` directive").with_label(span)
    };

    expected_module_directive(span: Span) @ span => {
        RobustaDiagnostic::error(
            "expected a module directive (`requires`, `exports`, `opens`, `uses`, or `provides`)",
        )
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

    var_not_allowed(span: Span) @ span => {
        RobustaDiagnostic::error("`var` is only valid as an inferred variable type")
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

    dimensions_after_underscore(span: Span) @ span => {
        RobustaDiagnostic::error("`_` cannot be followed by array dimensions").with_label(span)
    };

    var_array_element(span: Span) @ span => {
        RobustaDiagnostic::error("`var` is not allowed as an array element type")
            .with_label(span)
            .with_help("Use an explicit array type.")
    };

    expected_list_separator(span: Span) @ span => {
        RobustaDiagnostic::error("expected `,` between list items").with_label(span)
    };

    field_cannot_have_type_parameters(allowed_on: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(format!("type parameters are only allowed on {allowed_on}"))
            .with_label(span)
    };

    // Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_parser/src/diagnostics.rs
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

impl ParserDiagnostic {
    /// Whether both report the same message at the same place. Labels and help may differ.
    pub fn same_identity(&self, other: &Self) -> bool {
        self.primary_span() == other.primary_span()
            && self.clone().into_diagnostic().message == other.clone().into_diagnostic().message
    }
}

pub type Result<T> = std::result::Result<T, ParserDiagnostic>;
