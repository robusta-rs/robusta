use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

/// The source is longer than the `u32` span domain admits.
#[cold]
pub fn source_too_long() -> RobustaDiagnostic {
    RobustaDiagnostic::error("source length exceeds 4 GiB limit").with_label(Span::empty(0))
}

/// A `/*` comment runs to end of input (JLS §3.7).
#[cold]
pub fn unterminated_block_comment(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("unterminated block comment").with_label(span)
}

/// A character that begins no Java token (JLS §3.5).
#[cold]
pub fn unexpected_character(character: char, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("unexpected character {character:?}")).with_label(span)
}

/// A `\u` escape that is not six well-formed characters (JLS §3.3).
#[cold]
pub fn invalid_unicode_escape(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("invalid Unicode escape").with_label(span)
}

/// A numeric form that admits digits was written with none (JLS §3.10.1,
/// §3.10.2). `subject` names the form: `"hexadecimal integer literal"`,
/// `"binary integer literal"`, `"hexadecimal floating-point literal"`,
/// `"floating-point exponent"`, or `"binary exponent"`.
#[cold]
pub fn missing_digits(subject: &'static str, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("{subject} must contain at least one digit")).with_label(span)
}

/// An underscore is not between two digits (JLS §3.10.1, §3.10.2).
#[cold]
pub fn invalid_numeric_separator(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("underscore must separate digits").with_label(span)
}

/// A hexadecimal floating-point literal omits its mandatory `p` exponent
/// (JLS §3.10.2).
#[cold]
pub fn hex_float_requires_exponent(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("hexadecimal floating-point literal requires a binary exponent")
        .with_label(span)
}

/// An `8` or `9` appears in a leading-zero octal literal (JLS §3.10.1).
#[cold]
pub fn invalid_octal_digit(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("invalid digit in octal integer literal").with_label(span)
}

/// A character literal reaches a line terminator or end of input before its
/// closing quote (JLS §3.10.4).
#[cold]
pub fn unterminated_character_literal(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("unterminated character literal").with_label(span)
}

/// `''` — a character literal with no content (JLS §3.10.4).
#[cold]
pub fn empty_character_literal(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("empty character literal").with_label(span)
}

/// A character literal holding more than one character (JLS §3.10.4).
#[cold]
pub fn multi_character_literal(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("character literal may only contain one character").with_label(span)
}

/// A backslash escape that no production accepts (JLS §3.10.7). `subject`
/// names the enclosing form: `"character literal"`, `"string literal"`, or
/// `"text block"`.
#[cold]
pub fn invalid_escape_sequence(subject: &'static str, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("invalid escape sequence in {subject}")).with_label(span)
}

/// A string literal reaches a line terminator or end of input before its
/// closing quote (JLS §3.10.5).
#[cold]
pub fn unterminated_string_literal(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("unterminated string literal").with_label(span)
}

/// A text block reaches end of input before its closing delimiter
/// (JLS §3.10.6).
#[cold]
pub fn unterminated_text_block(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("unterminated text block").with_label(span)
}
