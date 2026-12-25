// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/byte_handlers.rs
#![expect(non_snake_case, reason = "Handler names line up in the table")]

use crate::{Lexer, TokenKind};

impl Lexer<'_> {
    /// Read the token or the trivia which starts with `byte`, the byte at the current position.
    // `#[inline(always)]` to ensure is inlined into `next_token_after_trivia`
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub(super) fn handle_byte(&mut self, byte: u8) -> TokenKind {
        if let Some(kind) = single_byte_token(byte) {
            self.pos += 1;
            return kind;
        }
        BYTE_HANDLERS[byte as usize](self)
    }
}

/// `TokenKind` of a token which is always exactly the single byte `byte`, if there is one.
/// These tokens are completed without an indirect call to a byte handler.
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn single_byte_token(byte: u8) -> Option<TokenKind> {
    let kind = SINGLE_BYTE_TOKENS[byte as usize];
    if kind == TokenKind::Eof { None } else { Some(kind) }
}

/// `:` and `>` are not included because `::` and `>=` are lexed as one token.
static SINGLE_BYTE_TOKENS: [TokenKind; 256] = {
    let mut table = [TokenKind::Eof; 256];
    table[b'{' as usize] = TokenKind::LBrace;
    table[b'}' as usize] = TokenKind::RBrace;
    table[b'(' as usize] = TokenKind::LParen;
    table[b')' as usize] = TokenKind::RParen;
    table[b'[' as usize] = TokenKind::LBracket;
    table[b']' as usize] = TokenKind::RBracket;
    table[b';' as usize] = TokenKind::Semicolon;
    table[b',' as usize] = TokenKind::Comma;
    table[b'?' as usize] = TokenKind::Question;
    table[b'@' as usize] = TokenKind::At;
    table[b'~' as usize] = TokenKind::Tilde;
    table
};

/// Byte handlers read the token or the trivia at the current position.
/// They return `TokenKind::Skip` for trivia.
type ByteHandler = fn(&mut Lexer<'_>) -> TokenKind;

/// Macro to create a lookup table mapping any incoming byte to a handler function defined below.
#[rustfmt::skip]
macro_rules! byte_handlers {
    () => {
        [
        //  0    1    2    3    4    5    6    7    8    9    A    B    C    D    E    F    //
            ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, SPS, LIN, ERR, SPS, LIN, ERR, ERR, // 0
            ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, SUB, ERR, ERR, ERR, ERR, ERR, // 1
            SPS, EXL, QOD, ERR, IDT, PRC, AMP, QOS, UER, UER, ATR, PLS, UER, MIN, PRD, SLH, // 2
            ZER, DIG, DIG, DIG, DIG, DIG, DIG, DIG, DIG, DIG, COL, UER, LSS, EQL, GTR, UER, // 3
            UER, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, // 4
            IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, IDT, UER, ERR, UER, CRT, KWD, // 5
            ERR, KWD, KWD, KWD, KWD, KWD, KWD, KWD, IDT, KWD, IDT, IDT, KWD, KWD, KWD, KWD, // 6
            KWD, IDT, KWD, KWD, KWD, KWD, KWD, KWD, IDT, KWD, IDT, UER, PIP, UER, UER, ERR, // 7
            UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, // 8
            UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, // 9
            UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, // A
            UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, // B
            UER, UER, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, // C
            UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, // D
            UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, UNI, // E
            UNI, UNI, UNI, UNI, UNI, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, UER, // F
        ]
    };
}

static BYTE_HANDLERS: [ByteHandler; 256] = byte_handlers!();

/// Token handlers take the position of the first byte of a token, and finish that token.
///
/// `Lexer::next_token` calls one only where at least `TOKEN_HANDLER_MIN_BYTES` bytes remain
/// from that position, and no whitespace or comments have been seen since the previous token,
/// other than a single space.
type TokenHandler = fn(&mut Lexer<'_>, usize);

/// Token handlers, each named after the byte handler for the same byte.
pub mod token_handlers {
    use crate::{Lexer, TokenKind, numeric::ends_decimal_integer};

    /// Defined in this module so that the names in `byte_handlers!` refer to the token handlers.
    pub static TOKEN_HANDLERS: [super::TokenHandler; 256] = byte_handlers!();

    /// Define token handlers which call the byte handler of the same name, then finish the token.
    ///
    /// * `fresh` is for byte handlers which only ever produce a token.
    /// * `general` is for all other byte handlers.
    macro_rules! token_handlers {
        (fresh: $($name:ident),+ $(,)?) => {
            $(
                fn $name(lexer: &mut Lexer<'_>, pos: usize) {
                    lexer.pos = pos;
                    let kind = super::$name(lexer);
                    lexer.finish_fresh_token(kind, pos);
                }
            )+
        };
        (general: $($name:ident),+ $(,)?) => {
            $(
                fn $name(lexer: &mut Lexer<'_>, pos: usize) {
                    lexer.general_token_handler(pos, super::$name);
                }
            )+
        };
    }

    token_handlers!(fresh: AMP, ATR, COL, CRT, EQL, EXL, GTR, LSS, MIN, PIP, PLS, PRC);

    token_handlers!(general: ERR, QOS, SLH, SPS, SUB, UER, UNI);

    // `A..=Z`, `h`, `j`, `k`, `q`, `x`, `z`, `$`: no keyword starts with these bytes.
    fn IDT(lexer: &mut Lexer<'_>, pos: usize) {
        lexer.identifier_token::<false>(pos);
    }

    // All first letters which can begin a keyword, and `_`.
    fn KWD(lexer: &mut Lexer<'_>, pos: usize) {
        lexer.identifier_token::<true>(pos);
    }

    // `\r` `\n`
    fn LIN(lexer: &mut Lexer<'_>, pos: usize) {
        lexer.line_break_token(pos);
    }

    // `"`
    fn QOD(lexer: &mut Lexer<'_>, pos: usize) {
        let Some(end) = lexer.plain_string_literal_end(pos) else {
            return lexer.token_from_byte_handler(pos, super::QOD);
        };
        lexer.pos = end;
        lexer.finish_fresh_token(TokenKind::StringLiteral, pos);
    }

    // `.`
    //
    // Almost always a member access, where what follows is an identifier.
    fn PRD(lexer: &mut Lexer<'_>, pos: usize) {
        // `.` or a digit means `...` or a number. `/` also takes this branch, which is harmless.
        if lexer.src[pos + 1].wrapping_sub(b'.') <= b'9' - b'.' {
            return lexer.token_from_byte_handler(pos, super::PRD);
        }
        lexer.pos = pos + 1;
        lexer.finish_fresh_token(TokenKind::Dot, pos);
    }

    // `0`
    //
    // A lone `0` is the most common number which starts with it.
    fn ZER(lexer: &mut Lexer<'_>, pos: usize) {
        if !ends_decimal_integer(lexer.src[pos + 1]) {
            return lexer.token_from_byte_handler(pos, super::ZER);
        }
        lexer.pos = pos + 1;
        lexer.finish_fresh_token(TokenKind::IntLiteral, pos);
    }

    // `1` to `9`
    //
    // Most numbers are integers of a few digits.
    fn DIG(lexer: &mut Lexer<'_>, pos: usize) {
        let mut end = pos + 1;
        while lexer.src.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        // Decimal points, exponents, separators, suffixes, and the end of the source
        if !lexer.src.get(end).is_some_and(|&byte| ends_decimal_integer(byte)) {
            return lexer.token_from_byte_handler(pos, super::DIG);
        }
        lexer.pos = end;
        lexer.finish_fresh_token(TokenKind::IntLiteral, pos);
    }
}

impl Lexer<'_> {
    /// Call a byte handler for the first byte of a token, and finish the token it produces.
    /// If it skips trivia instead, continue until a token is found.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn general_token_handler(&mut self, pos: usize, byte_handler: ByteHandler) {
        // The caller may have skipped a space without updating the current position
        self.pos = pos;
        self.token_start = pos;
        let kind = byte_handler(self);
        if kind == TokenKind::Skip {
            return self.next_token_after_trivia();
        }
        self.push_token(kind);
    }

    /// Same as `general_token_handler`, but not inlined.
    ///
    /// For token handlers which finish most tokens themselves. They tail call this for the rest,
    /// so the tokens they do finish do not pay for the stack frame which calling a byte handler
    /// requires.
    #[inline(never)]
    fn token_from_byte_handler(&mut self, pos: usize, byte_handler: ByteHandler) {
        self.general_token_handler(pos, byte_handler);
    }
}

// Characters which cannot start a token
fn ERR(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.unexpected_character()
}

// <SPACE> <TAB> <FF>
fn SPS(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.whitespace_handler()
}

// '\r' '\n'
fn LIN(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.line_break_handler();

    // Read the next token here to avoid restarting the caller's token loop.
    lexer.token_start = lexer.pos;
    match lexer.peek() {
        Some(byte) => lexer.handle_byte(byte),
        None => TokenKind::Skip,
    }
}

// <SUB>
fn SUB(lexer: &mut Lexer<'_>) -> TokenKind {
    // JLS §3.5 ignores SUB only at the end of the escaped input stream.
    if lexer.pos + 1 < lexer.src.len() {
        return lexer.unexpected_character();
    }
    lexer.pos += 1;
    TokenKind::Skip
}

// !
fn EXL(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::BangEq } else { TokenKind::Bang }
}

// "
fn QOD(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.read_string_literal()
}

// '
fn QOS(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.read_char_literal()
}

// `A..=Z`, `h`, `j`, `k`, `q`, `x`, `z`, `$`: no keyword starts with these bytes.
fn IDT(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.identifier_name_handler::<false>()
}

// All first letters which can begin a keyword, and `_`.
fn KWD(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.identifier_name_handler::<true>()
}

// %
fn PRC(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::PercentEq } else { TokenKind::Percent }
}

// &
fn AMP(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'&') {
        TokenKind::AmpAmp
    } else if lexer.next_ascii_byte_eq(b'=') {
        TokenKind::AmpEq
    } else {
        TokenKind::Amp
    }
}

// *
fn ATR(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::StarEq } else { TokenKind::Star }
}

// +
fn PLS(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'+') {
        TokenKind::PlusPlus
    } else if lexer.next_ascii_byte_eq(b'=') {
        TokenKind::PlusEq
    } else {
        TokenKind::Plus
    }
}

// -
fn MIN(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'-') {
        TokenKind::MinusMinus
    } else if lexer.next_ascii_byte_eq(b'>') {
        TokenKind::Arrow
    } else if lexer.next_ascii_byte_eq(b'=') {
        TokenKind::MinusEq
    } else {
        TokenKind::Minus
    }
}

// .
fn PRD(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.read_dot()
}

// /
fn SLH(lexer: &mut Lexer<'_>) -> TokenKind {
    match lexer.peek2() {
        Some(b'/') => lexer.skip_single_line_comment(),
        Some(b'*') => lexer.skip_multi_line_comment(),
        _ => {
            lexer.pos += 1;
            if lexer.next_ascii_byte_eq(b'=') { TokenKind::SlashEq } else { TokenKind::Slash }
        }
    }
}

// 0
fn ZER(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.read_zero()
}

// 1 to 9
fn DIG(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.decimal_literal()
}

// :
fn COL(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b':') { TokenKind::ColonColon } else { TokenKind::Colon }
}

// <
fn LSS(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'<') {
        if lexer.next_ascii_byte_eq(b'=') { TokenKind::LtLtEq } else { TokenKind::LtLt }
    } else if lexer.next_ascii_byte_eq(b'=') {
        TokenKind::LtEq
    } else {
        TokenKind::Lt
    }
}

// =
fn EQL(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::EqEq } else { TokenKind::Assign }
}

// >
fn GTR(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    // Each `>` in `List<List<T>>` closes its own type argument list (JLS §3.5)
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::GtEq } else { TokenKind::Gt }
}

// ^
fn CRT(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'=') { TokenKind::CaretEq } else { TokenKind::Caret }
}

// |
fn PIP(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.pos += 1;
    if lexer.next_ascii_byte_eq(b'|') {
        TokenKind::PipePipe
    } else if lexer.next_ascii_byte_eq(b'=') {
        TokenKind::PipeEq
    } else {
        TokenKind::Pipe
    }
}

// Non-ASCII characters
fn UNI(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.unicode_char_handler()
}

// Single-byte tokens dispatched via `SINGLE_BYTE_TOKENS`, and bytes which do not start a UTF-8
// character. A handler is only called with the first byte of a character.
fn UER(_lexer: &mut Lexer<'_>) -> TokenKind {
    unreachable!();
}
