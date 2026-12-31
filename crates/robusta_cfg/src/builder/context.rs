use super::ControlFlowGraphBuilder;
use crate::{BlockNodeId, EdgeType};

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct CtxFlags: u8 {
        /// Anything above a `FUNCTION` is unreachable.
        const FUNCTION = 1;
        const BREAK = 1 << 1;
        const CONTINUE = 1 << 2;
        const YIELD = 1 << 3;
    }
}

#[derive(Debug)]
pub(super) struct Ctx<'a> {
    flags: CtxFlags,
    label: Option<&'a str>,
    entries: Vec<(CtxFlags, BlockNodeId)>,
    break_jmp: Option<BlockNodeId>,
    continue_jmp: Option<BlockNodeId>,
    yield_jmp: Option<BlockNodeId>,
}

impl<'a> Ctx<'a> {
    fn new(label: Option<&'a str>, flags: CtxFlags) -> Self {
        Self {
            flags,
            label,
            entries: Vec::new(),
            break_jmp: None,
            continue_jmp: None,
            yield_jmp: None,
        }
    }
}

pub struct QueryCtx<'a, 'c>(&'c mut ControlFlowGraphBuilder<'a>, /* label */ Option<&'a str>);

impl<'a, 'c> QueryCtx<'a, 'c> {
    /// Marks the break jump position in the current context.
    #[must_use]
    pub fn mark_break(self, jmp_pos: BlockNodeId) -> Self {
        self.0.in_context(self.1, CtxFlags::BREAK, |ctx| {
            debug_assert!(ctx.break_jmp.is_none());
            ctx.break_jmp = Some(jmp_pos);
        });
        self
    }

    /// Marks the continue jump position in the current context.
    #[must_use]
    pub fn mark_continue(self, jmp_pos: BlockNodeId) -> Self {
        self.0.in_context(self.1, CtxFlags::CONTINUE, |ctx| {
            debug_assert!(ctx.continue_jmp.is_none());
            ctx.continue_jmp = Some(jmp_pos);
        });
        self
    }

    /// Marks the yield jump position in the current context.
    #[must_use]
    pub fn mark_yield(self, jmp_pos: BlockNodeId) -> Self {
        self.0.in_context(self.1, CtxFlags::YIELD, |ctx| {
            debug_assert!(ctx.yield_jmp.is_none());
            ctx.yield_jmp = Some(jmp_pos);
        });
        self
    }

    /// Creates an entry in the current context for a jump of the kind `flag`.
    pub(super) fn enter(self, flag: CtxFlags, bb: BlockNodeId) {
        self.0.in_context(self.1, flag, |ctx| ctx.entries.push((flag, bb)));
    }

    /// Creates a new `Ctx` with the given `CtxFlags` and returns a `RefCtxCursor` to it.
    #[inline]
    #[expect(clippy::wrong_self_convention, clippy::new_ret_no_self)]
    fn new(self, flags: CtxFlags) -> RefCtxCursor<'a, 'c> {
        RefCtxCursor(self.0.ctx_stack.push_mut(Ctx::new(self.1, flags)))
    }

    /// Creates a new `Ctx` with empty `CtxFlags` and returns a `RefCtxCursor` to it.
    pub fn default(self) -> RefCtxCursor<'a, 'c> {
        self.new(CtxFlags::empty())
    }

    /// Creates a new `Ctx` with `CtxFlags::FUNCTION` set as its flags and returns a `RefCtxCursor` to it.
    pub fn new_function(self) -> RefCtxCursor<'a, 'c> {
        self.new(CtxFlags::FUNCTION)
    }

    /// Resolves the current context and adds the required edges to the graph.
    pub fn resolve(mut self) {
        let Some(ctx) = self.0.ctx_stack.pop() else { return };
        self.resolve_ctx(ctx);
    }

    /// Resolves the current context only if the expectations are satisfied.
    ///
    /// # Panics if there is no ctx on the stack or `expectation` isn't satisfied.
    pub fn resolve_expect(mut self, expectation: CtxFlags) {
        let ctx = self.0.ctx_stack.pop().expect("expected a `ctx` on the stack for resolution");
        assert!(ctx.flags.difference(expectation).is_empty());
        self.resolve_ctx(ctx);
    }

    /// Resolves the current context and would mark the possible upper label
    /// continue jump point the same as the resolved context.
    pub fn resolve_with_upper_label(mut self) {
        let Some(ctx) = self.0.ctx_stack.pop() else { return };

        let continue_jmp = ctx.continue_jmp;

        self.resolve_ctx(ctx);

        if let Some(label_ctx) = self.0.ctx_stack.last_mut().filter(|it| it.label.is_some()) {
            label_ctx.continue_jmp = continue_jmp;
        }
    }

    /// Resolves the current context and adds the required edges to the graph.
    fn resolve_ctx(&mut self, ctx: Ctx<'a>) {
        for (flag, entry) in ctx.entries {
            let jmp = match flag {
                CtxFlags::BREAK => ctx.break_jmp,
                CtxFlags::CONTINUE => ctx.continue_jmp,
                _ => ctx.yield_jmp,
            };
            if let Some(jmp) = jmp {
                self.0.add_edge(entry, jmp, EdgeType::Jump);
            }
        }
    }
}

pub struct RefCtxCursor<'a, 'c>(&'c mut Ctx<'a>);

impl RefCtxCursor<'_, '_> {
    /// Allow break entries in this context.
    pub fn allow_break(self) -> Self {
        self.0.flags.insert(CtxFlags::BREAK);
        self
    }

    /// Allow continue entries in this context.
    pub fn allow_continue(self) -> Self {
        self.0.flags.insert(CtxFlags::CONTINUE);
        self
    }

    /// Allow yield entries in this context.
    pub fn allow_yield(self) -> Self {
        self.0.flags.insert(CtxFlags::YIELD);
        self
    }
}

impl<'a> ControlFlowGraphBuilder<'a> {
    /// Query a control flow context.
    pub fn ctx<'c>(&'c mut self, label: Option<&'a str>) -> QueryCtx<'a, 'c> {
        QueryCtx(self, label)
    }

    fn in_context(&mut self, label: Option<&str>, flag: CtxFlags, f: impl FnOnce(&mut Ctx<'a>)) {
        let ctx = self
            .ctx_stack
            .iter_mut()
            .rev()
            // anything up the function is unreachable
            .take_while(|it| !it.flags.intersects(CtxFlags::FUNCTION))
            .find(|it| it.label == label && it.flags.contains(flag));

        if let Some(ctx) = ctx {
            f(ctx);
        }
    }
}
