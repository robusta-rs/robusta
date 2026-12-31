// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/context.rs

use bitflags::bitflags;

use crate::Parser;

bitflags! {
    /// What encloses the code being parsed, where that decides how to read it or what it allows.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Context: u8 {
        /// In a `case` label, where `->` is a rule arrow (JLS §14.11.1).
        /// [`Parser::expression`] clears this for nested expressions.
        const CaseLabel = 1 << 0;

        /// In a switch expression, where `yield` starts a statement (JLS §14.21).
        /// Code that has one is too new to name a type or call a method `yield`.
        const Yield = 1 << 1;

        /// In the body of a method, constructor, or lambda, where `return` is allowed (JLS §14.17).
        const Return = 1 << 2;

        /// Where `yield` is allowed (JLS §14.21). Unlike [`Self::Yield`], this is not set in the
        /// body of a lambda or class member inside the switch expression.
        const SwitchExpression = 1 << 3;
    }
}

impl Context {
    #[inline]
    pub(crate) fn has_case_label(self) -> bool {
        self.contains(Self::CaseLabel)
    }

    #[inline]
    pub(crate) fn has_yield(self) -> bool {
        self.contains(Self::Yield)
    }

    #[inline]
    pub(crate) fn has_return(self) -> bool {
        self.contains(Self::Return)
    }

    #[inline]
    pub(crate) fn has_switch_expression(self) -> bool {
        self.contains(Self::SwitchExpression)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum StatementContext {
    /// Direct child of a block, a constructor body, or a `switch` group.
    StatementList,
    /// Body of a control-flow or labeled statement.
    Embedded,
}

impl Parser<'_> {
    #[expect(clippy::inline_always)]
    #[inline(always)] // inline because this is always on a hot path
    pub(crate) fn context_add<F, T>(&mut self, add_flags: Context, cb: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        let ctx = self.ctx;
        self.ctx = ctx.union(add_flags);
        let result = cb(self);
        self.ctx = ctx;
        result
    }

    #[expect(clippy::inline_always)]
    #[inline(always)] // inline because this is always on a hot path
    pub(crate) fn context_remove<F, T>(&mut self, remove_flags: Context, cb: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        let ctx = self.ctx;
        self.ctx = ctx.difference(remove_flags);
        let result = cb(self);
        self.ctx = ctx;
        result
    }

    #[expect(clippy::inline_always)]
    #[inline(always)] // inline because this is always on a hot path
    pub(crate) fn context<F, T>(&mut self, add_flags: Context, remove_flags: Context, cb: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        let ctx = self.ctx;
        self.ctx = ctx.difference(remove_flags).union(add_flags);
        let result = cb(self);
        self.ctx = ctx;
        result
    }
}
