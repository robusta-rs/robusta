use robusta_ast::Comment;
use robusta_diagnostics::RobustaDiagnostic;
use rustc_hash::FxHashMap;

use crate::Token;

#[derive(Debug)]
pub struct LexResult {
    /// The significant tokens, always terminated by [`TokenKind::Eof`](crate::TokenKind::Eof).
    pub tokens: Vec<Token>,
    /// Identifier binding names changed by escape translation or ignorable removal.
    /// Keyed by the original token start.
    /// Ordinary identifiers borrow source text and need no entry here.
    pub identifier_names: FxHashMap<u32, String>,
    /// The trivia side-table, in source order.
    pub comments: Vec<Comment>,
    /// Non-fatal lexical errors (unterminated string/comment, stray character).
    pub errors: Vec<RobustaDiagnostic>,
}
