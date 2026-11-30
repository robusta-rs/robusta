// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_parser/src/lexer/byte_handlers.rs

use crate::TokenKind;

/// `TokenKind` of a token which is always exactly the single byte `byte`, if there is one.
/// These tokens are completed before the dispatch to the other scanners.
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
