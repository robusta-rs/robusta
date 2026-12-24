// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/context.rs

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum StatementContext {
    /// Direct child of a block, a constructor body, or a `switch` group.
    StatementList,
    /// Body of a control-flow or labeled statement.
    Embedded,
}
