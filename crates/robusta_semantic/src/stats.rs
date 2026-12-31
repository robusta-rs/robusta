// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/src/stats.rs

/// Statistics about data held in [`Semantic`].
///
/// Comprises number of AST nodes, scopes, symbols, and references.
///
/// These counts are used to pre-allocate capacity in `AstNodes` and `Scoping`
/// to store info for all these items.
///
/// [`Semantic`]: super::Semantic
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Number of AST nodes.
    pub nodes: usize,
    /// Number of lexical scopes.
    pub scopes: usize,
    /// Number of semantic symbols.
    pub symbols: usize,
    /// Number of identifier references.
    pub references: usize,
}

impl Stats {
    /// Estimate [`Stats`] from the length of the source, without visiting the AST.
    pub fn estimate(source_len: usize) -> Self {
        // Fitted to the speed of semantic analysis on Trino's main module and Commons Lang.
        // A tighter estimate is slower on Trino, and a looser one is no faster.
        Self {
            nodes: source_len / 6 + 8,
            scopes: source_len / 128 + 4,
            symbols: source_len / 90 + 4,
            references: source_len / 28 + 4,
        }
    }
}
