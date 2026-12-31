use std::{
    borrow::Cow,
    fmt::{self, Debug, Display},
};

use itertools::Itertools as _;
use rustc_hash::FxHashMap;

use crate::{BasicBlock, Instruction, InstructionKind, LabeledInstruction};

pub trait DisplayDot {
    fn display_dot(&self) -> String;
}

impl DisplayDot for BasicBlock {
    fn display_dot(&self) -> String {
        self.instructions().iter().map(DisplayDot::display_dot).join("\n")
    }
}

impl DisplayDot for Instruction {
    fn display_dot(&self) -> String {
        match self.kind {
            InstructionKind::Statement => "statement",
            InstructionKind::Unreachable => "unreachable",
            InstructionKind::Throw => "throw",
            InstructionKind::Condition => "condition",
            InstructionKind::Iteration => "iteration",
            InstructionKind::Break(LabeledInstruction::Labeled) => "break <label>",
            InstructionKind::Break(LabeledInstruction::Unlabeled) => "break",
            InstructionKind::Continue(LabeledInstruction::Labeled) => "continue <label>",
            InstructionKind::Continue(LabeledInstruction::Unlabeled) => "continue",
            InstructionKind::Yield => "yield",
            InstructionKind::Return => "return",
            InstructionKind::ImplicitReturn => "return <implicit>",
        }
        .to_string()
    }
}

#[derive(Clone)]
pub enum Attr<'a> {
    String(Cow<'a, str>),
    Identifier(Cow<'a, str>),
}

impl<'a> Attr<'a> {
    #[inline]
    #[must_use]
    pub fn ident<S>(identifier: S) -> Self
    where
        S: Into<Cow<'a, str>>,
    {
        Self::Identifier(identifier.into())
    }
}

impl Debug for Attr<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(s) => Debug::fmt(s, f),
            Self::Identifier(ident) => Display::fmt(ident, f), // Display instead of Debug
        }
    }
}

impl<'a> From<&'a str> for Attr<'a> {
    fn from(value: &'a str) -> Self {
        Self::String(Cow::Borrowed(value))
    }
}

impl From<String> for Attr<'static> {
    fn from(value: String) -> Self {
        Self::String(Cow::Owned(value))
    }
}

#[derive(Default)]
pub struct Attrs<'a>(FxHashMap<Cow<'a, str>, Attr<'a>>);

impl<'a, K, V> FromIterator<(K, V)> for Attrs<'a>
where
    K: Into<Cow<'static, str>>,
    V: Into<Attr<'a>>,
{
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        Self(iter.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    }
}

impl<'a, K, V> std::ops::AddAssign<(K, V)> for Attrs<'a>
where
    K: Into<Cow<'static, str>>,
    V: Into<Attr<'a>>,
{
    fn add_assign(&mut self, (key, value): (K, V)) {
        self.0.insert(key.into(), value.into());
    }
}

impl Debug for Attrs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (k, v)) in self.0.iter().enumerate() {
            if i == 0 {
                write!(f, "{k}={v:?}")?;
            } else {
                write!(f, ", {k}={v:?}")?;
            }
        }

        Ok(())
    }
}
