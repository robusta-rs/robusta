use robusta_diagnostics::{RobustaDiagnostic, labeled_span, primary_labeled_span};
use robusta_span::Span;

macro_rules! parser_diagnostics {
    (
        $(
            $name:ident($($parameter:ident : $ty:ty),* $(,)?)
                @ $primary:ident => $body:expr
        );* $(;)?
    ) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[expect(non_camel_case_types)]
        pub enum ParserDiagnostic {
            $(
                $name { $($parameter: $ty),* },
            )*
            /// A diagnostic materialized by an earlier pipeline stage.
            Eager(Box<RobustaDiagnostic>),
        }

        impl ParserDiagnostic {
            /// Materialize the diagnostic at parse exit.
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
            pub fn $name($($parameter: $ty),*) -> ParserDiagnostic {
                ParserDiagnostic::$name { $($parameter),* }
            }
        )*
    };
}

parser_diagnostics! {
    expected(what: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {what}"), span)
            .with_label(primary_labeled_span(span, format!("{what} expected here")))
    };

    expected_closing(what: &'static str, span: Span, opening_span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {what}"), span).with_labels([
            primary_labeled_span(span, format!("{what} expected here")),
            labeled_span(opening_span, "Opened here"),
        ])
    };

    expected_conditional_alternative(span: Span, question_span: Span) @ span => {
        RobustaDiagnostic::error(format!("expected {CONDITIONAL_ALTERNATIVE}"), span).with_labels([
            primary_labeled_span(span, format!("{CONDITIONAL_ALTERNATIVE} expected here")),
            labeled_span(question_span, "Conditional starts here"),
        ])
    };

    expected_closing_or_separator(
        separator: &'static str,
        what: &'static str,
        span: Span,
        opening_span: Span,
    ) @ span => {
        RobustaDiagnostic::error(format!("expected {separator} or {what}"), span).with_labels([
            primary_labeled_span(span, format!("{separator} or {what} expected here")),
            labeled_span(opening_span, "Opened here"),
        ])
    };

    message(message: &'static str, span: Span) @ span => {
        RobustaDiagnostic::error(message, span)
    };

    message_with_help(message: &'static str, span: Span, help: &'static str) @ span => {
        RobustaDiagnostic::error(message, span).with_help(help)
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
        let mut diagnostic = RobustaDiagnostic::error(MERGE_CONFLICT_MARKER, start_span)
            .with_label(primary_labeled_span(
                start_span,
                format!(
                    "between this marker and `{next_marker}` is the code that we're merging into"
                ),
            ))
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
            diagnostic = diagnostic.and_label(labeled_span(
                base,
                "between this marker and `=======` is the base code \
                 (what the two refs diverged from)",
            ));
        }

        if let Some(middle) = middle_span {
            diagnostic = diagnostic.and_label(labeled_span(
                middle,
                "between this marker and `>>>>>>>` is the incoming code",
            ));
        } else {
            // Incomplete conflict - missing middle or end markers
            diagnostic = diagnostic.with_help(
                "This conflict marker appears to be incomplete \
                 (missing `=======` or `>>>>>>>`).\n\
                 Check if the conflict markers were accidentally modified or partially deleted.",
            );
        }

        if let Some(end) = end_span {
            diagnostic =
                diagnostic.and_label(labeled_span(end, "this marker concludes the conflict region"));
        }

        diagnostic
    };
}

const CONDITIONAL_ALTERNATIVE: &str = "`:` in the conditional expression";

const MERGE_CONFLICT_MARKER: &str = "encountered a Git conflict marker";

impl ParserDiagnostic {
    /// Compare messages and spans without allocation. Ignore help and labels.
    pub fn same_identity(&self, other: &Self) -> bool {
        if self.primary_span() != other.primary_span() {
            return false;
        }
        match (self.identity_message(), other.identity_message()) {
            (Some(message), _) => other.has_message(message),
            (_, Some(message)) => self.has_message(message),
            (None, None) => match (self, other) {
                (
                    Self::expected_closing_or_separator { separator, what, .. },
                    Self::expected_closing_or_separator {
                        separator: other_separator,
                        what: other_what,
                        ..
                    },
                ) => separator == other_separator && what == other_what,
                _ => match (self.expected_what(), other.expected_what()) {
                    (Some(left), Some(right)) => left == right,
                    _ => false,
                },
            },
        }
    }

    fn expected_what(&self) -> Option<&'static str> {
        match self {
            Self::expected { what, .. } | Self::expected_closing { what, .. } => Some(what),
            Self::expected_conditional_alternative { .. } => Some(CONDITIONAL_ALTERNATIVE),
            _ => None,
        }
    }

    fn identity_message(&self) -> Option<&str> {
        match self {
            Self::message { message, .. } | Self::message_with_help { message, .. } => {
                Some(message)
            }
            Self::merge_conflict_marker { .. } => Some(MERGE_CONFLICT_MARKER),
            Self::Eager(diagnostic) => Some(&diagnostic.message),
            Self::expected { .. }
            | Self::expected_closing { .. }
            | Self::expected_conditional_alternative { .. }
            | Self::expected_closing_or_separator { .. } => None,
        }
    }

    fn has_message(&self, message: &str) -> bool {
        match self {
            Self::expected { .. }
            | Self::expected_closing { .. }
            | Self::expected_conditional_alternative { .. } => {
                message.strip_prefix("expected ") == self.expected_what()
            }
            Self::expected_closing_or_separator { separator, what, .. } => {
                message
                    .strip_prefix("expected ")
                    .and_then(|message| message.strip_prefix(*separator))
                    .and_then(|message| message.strip_prefix(" or "))
                    == Some(*what)
            }
            Self::message { message: own, .. } | Self::message_with_help { message: own, .. } => {
                message == *own
            }
            Self::merge_conflict_marker { .. } => message == MERGE_CONFLICT_MARKER,
            Self::Eager(diagnostic) => message == diagnostic.message,
        }
    }
}

pub type Result<T> = std::result::Result<T, ParserDiagnostic>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_diagnostics_expose_identity_and_span_before_materialization() {
        let span = Span::new(3, 5);
        let first = expected("`;`", span);
        let duplicate = expected("`;`", span);
        let different = expected("`)`", span);

        assert_eq!(first.primary_span(), span);
        assert_eq!(first, duplicate);
        assert_ne!(first, different);
        assert!(first.same_identity(&message("expected `;`", span)));
        assert!(!first.same_identity(&message("expected `;`", Span::new(4, 6))));
        assert_eq!(first.into_diagnostic().message, "expected `;`");

        let list = expected_closing_or_separator("`,`", "`)`", span, Span::new(0, 1));
        assert!(list.same_identity(&list.clone()));
        assert!(list.same_identity(&message("expected `,` or `)`", span)));
        assert!(!list.same_identity(&different));
        assert_eq!(list.into_diagnostic().message, "expected `,` or `)`");

        let conditional = expected_conditional_alternative(span, Span::new(0, 1));
        assert!(conditional.same_identity(&conditional.clone()));
        assert!(
            conditional.same_identity(&message("expected `:` in the conditional expression", span))
        );
        assert!(!conditional.same_identity(&different));
        assert_eq!(
            conditional.into_diagnostic().message,
            "expected `:` in the conditional expression"
        );
    }
}
