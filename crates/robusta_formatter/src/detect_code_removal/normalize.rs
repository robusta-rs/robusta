use std::{fmt::Write as _, ops::Range};

use robusta_lexer::TokenKind;

use super::TokenFingerprint;

/// Reduce a lexed token stream to the sequence formatting must preserve.
///
/// Imports sort first, since a trailing comma is recognized by what follows it.
pub(super) fn normalize_tokens(lexed: &[TokenFingerprint]) -> Vec<TokenFingerprint> {
    normalize_trailing_separators(&normalize_import_regions(lexed))
}

/// Drop a trailing comma, which the formatter may have inserted or omitted.
///
/// Only an enum constant list, an array initializer, and an annotation
/// element-value array allow one (JLS SE 25 §19 `EnumBody`, `ArrayInitializer`,
/// `ElementValueArrayInitializer`), so in parsed source a comma before `}` or
/// the enum body's `;` is always one of these.
fn normalize_trailing_separators(tokens: &[TokenFingerprint]) -> Vec<TokenFingerprint> {
    let mut normalized = Vec::with_capacity(tokens.len());
    for (idx, token) in tokens.iter().enumerate() {
        let is_trailing_separator = token.kind == TokenKind::Comma
            && matches!(
                tokens.get(idx + 1).map(|next| next.kind),
                Some(TokenKind::RBrace | TokenKind::Semicolon)
            );
        if !is_trailing_separator {
            normalized.push(token.clone());
        }
    }
    normalized
}

/// Sort each run of `import` statements, moving the `;`s that stand alone
/// before or between them after the last.
fn normalize_import_regions(tokens: &[TokenFingerprint]) -> Vec<TokenFingerprint> {
    let mut normalized = Vec::with_capacity(tokens.len());
    let mut idx = 0usize;
    while idx < tokens.len() {
        if !matches!(tokens[idx].kind, TokenKind::Import | TokenKind::Semicolon) {
            normalized.push(tokens[idx].clone());
            idx += 1;
            continue;
        }

        let mut imports: Vec<Range<usize>> = Vec::new();
        let mut semicolons: Vec<Range<usize>> = Vec::new();
        while idx < tokens.len() {
            let start = idx;
            let statements = match tokens[idx].kind {
                TokenKind::Import => &mut imports,
                TokenKind::Semicolon => &mut semicolons,
                _ => break,
            };
            while idx < tokens.len() && tokens[idx].kind != TokenKind::Semicolon {
                idx += 1;
            }
            if idx < tokens.len() {
                idx += 1;
            }
            statements.push(start..idx);
        }
        imports.sort_by_key(|import| import_token_key(&tokens[import.clone()]));

        for statement in imports.into_iter().chain(semicolons) {
            normalized.extend_from_slice(&tokens[statement]);
        }
    }
    normalized
}

fn import_token_key(tokens: &[TokenFingerprint]) -> (u8, String) {
    let is_static = tokens.get(1).is_some_and(|token| token.kind == TokenKind::Static);
    let is_module = !is_static
        && tokens.get(1).is_some_and(|token| token.kind == TokenKind::Module)
        && tokens.get(2).is_some_and(|token| token.kind.is_identifier());
    let name_start = if is_static || is_module { 2 } else { 1 };
    let block = if is_static {
        0
    } else if is_module {
        1
    } else {
        2
    };
    let mut imported = String::new();
    for token in
        tokens.iter().skip(name_start).take_while(|token| token.kind != TokenKind::Semicolon)
    {
        match token.kind {
            kind if kind.is_identifier() => {
                match &token.spelling {
                    Some(spelling) => imported.push_str(spelling),
                    // A contextual keyword or `_` has no spelling. Its kind
                    // keeps `com.open.A` and `com.to.A` apart.
                    None => {
                        let _ = write!(imported, "{:?}", token.kind);
                    }
                }
            }
            TokenKind::Dot => imported.push('.'),
            TokenKind::Star => imported.push('*'),
            _ => {}
        }
    }
    (block, imported)
}
