// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_parser/src/js/grammar.rs

//! Cover grammar for assignment: an expression that covers the variable an assignment or
//! `++`/`--` changes.

use crate::*;

pub trait CoverGrammar<'a, T>: Sized {
    fn cover(value: T, p: &mut Parser<'a>) -> Self;
}

impl<'a> CoverGrammar<'a, Expression<'a>> for AssignmentTarget<'a> {
    fn cover(expression: Expression<'a>, p: &mut Parser<'a>) -> Self {
        match expression {
            Expression::Identifier(name) => Self::Identifier(name),
            Expression::FieldAccess(access) => Self::FieldAccess(access),
            Expression::ArrayAccess(access) => Self::ArrayAccess(access),
            Expression::Parenthesized(parenthesized) if is_variable(&parenthesized.expression) => {
                Self::Parenthesized(parenthesized)
            }
            expression => p.fatal_error(diagnostics::invalid_assignment(expression.span())),
        }
    }
}

/// Whether an assignment or `++`/`--` can change `expression`: a name, a field, or an array
/// element, which parentheses may enclose (JLS §15.26.1, §15.8.5).
fn is_variable(expression: &Expression<'_>) -> bool {
    matches!(
        expression.without_parentheses(),
        Expression::Identifier(_) | Expression::FieldAccess(_) | Expression::ArrayAccess(_)
    )
}
