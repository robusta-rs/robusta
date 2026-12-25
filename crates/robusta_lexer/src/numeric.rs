// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/numeric.rs
use crate::{
    Lexer, TokenKind, diagnostics,
    search::{SafeByteMatchTable, safe_byte_match_table},
    span32,
};

/// Whether a byte which follows decimal digits means those digits are a whole integer literal.
///
/// That is the case for any ASCII byte other than a letter, a digit, `_`, `$` or `.`.
#[inline]
pub fn ends_decimal_integer(byte: u8) -> bool {
    static TABLE: SafeByteMatchTable = safe_byte_match_table!(
        |b| b.is_ascii() && !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.'))
    );
    TABLE.matches(byte)
}

impl Lexer<'_> {
    /// Numeric literals with a `0` prefix
    pub(super) fn read_zero(&mut self) -> TokenKind {
        match self.peek2() {
            Some(b'b' | b'B') => self.read_binary(),
            Some(b'x' | b'X') => self.read_hex(),
            _ => {
                let kind = self.decimal_literal();
                // `08` is a malformed octal literal, but `08.5` and `08f` are decimal
                if kind == TokenKind::IntLiteral {
                    self.check_octal_digits();
                }
                kind
            }
        }
    }

    fn read_binary(&mut self) -> TokenKind {
        self.pos += 2; // `0b`
        if !self.read_digits(|b| matches!(b, b'0' | b'1')) {
            self.missing_digits("binary integer literal");
        }
        self.integer_suffix()
    }

    fn read_hex(&mut self) -> TokenKind {
        self.pos += 2; // `0x`
        let mut has_digits = self.read_digits(|b| b.is_ascii_hexdigit());
        let has_point = self.next_ascii_byte_eq(b'.');
        if has_point {
            has_digits |= self.read_digits(|b| b.is_ascii_hexdigit());
        }

        let is_float = has_point || matches!(self.peek(), Some(b'p' | b'P'));
        if !has_digits {
            self.missing_digits(if is_float {
                "hexadecimal floating-point literal"
            } else {
                "hexadecimal integer literal"
            });
        }
        if !is_float {
            return self.integer_suffix();
        }
        if !self.optional_exponent(b'p', "binary exponent") {
            self.errors.push(diagnostics::hex_float_requires_exponent(self.unterminated_range()));
        }
        self.float_suffix()
    }

    /// Read a decimal literal from its first digit.
    pub(super) fn decimal_literal(&mut self) -> TokenKind {
        self.read_digits(|b| b.is_ascii_digit());
        if self.next_ascii_byte_eq(b'.') {
            return self.decimal_literal_after_decimal_point();
        }
        if self.optional_exponent(b'e', "floating-point exponent")
            || matches!(self.peek(), Some(b'f' | b'F' | b'd' | b'D'))
        {
            return self.float_suffix();
        }
        self.integer_suffix()
    }

    pub(super) fn decimal_literal_after_decimal_point(&mut self) -> TokenKind {
        self.read_digits(|b| b.is_ascii_digit());
        self.optional_exponent(b'e', "floating-point exponent");
        self.float_suffix()
    }

    /// Read an exponent if the next byte is `indicator` in either case.
    fn optional_exponent(&mut self, indicator: u8, subject: &'static str) -> bool {
        if !self.peek().is_some_and(|b| b.eq_ignore_ascii_case(&indicator)) {
            return false;
        }
        self.pos += 1;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        if !self.read_digits(|b| b.is_ascii_digit()) {
            self.missing_digits(subject);
        }
        true
    }

    /// Read digits and the underscores between them. Returns `false` if there is no digit.
    fn read_digits(&mut self, is_digit: impl Fn(u8) -> bool) -> bool {
        let mut has_digits = false;
        while let Some(b) = self.peek() {
            if is_digit(b) {
                self.pos += 1;
                has_digits = true;
            } else if b == b'_' {
                let start = self.pos;
                while self.next_ascii_byte_eq(b'_') {}
                if !has_digits || !self.peek().is_some_and(&is_digit) {
                    self.errors
                        .push(diagnostics::invalid_numeric_separator(span32(start, self.pos)));
                }
            } else {
                break;
            }
        }
        has_digits
    }

    fn check_octal_digits(&mut self) {
        let digits = &self.src[self.token_start..self.pos];
        if let Some(index) = digits.iter().position(|b| matches!(b, b'8' | b'9')) {
            let start = self.token_start + index;
            self.errors.push(diagnostics::invalid_octal_digit(span32(start, start + 1)));
        }
    }

    fn missing_digits(&mut self, subject: &'static str) {
        self.errors.push(diagnostics::missing_digits(subject, self.unterminated_range()));
    }

    fn integer_suffix(&mut self) -> TokenKind {
        if matches!(self.peek(), Some(b'l' | b'L')) {
            self.pos += 1;
        }
        TokenKind::IntLiteral
    }

    fn float_suffix(&mut self) -> TokenKind {
        if matches!(self.peek(), Some(b'f' | b'F' | b'd' | b'D')) {
            self.pos += 1;
        }
        TokenKind::FloatLiteral
    }
}
