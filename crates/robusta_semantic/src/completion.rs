use robusta_ast::{
    DoStatement, Expression, LabeledStatement, Statement, SwitchItem, SwitchLabel, SwitchRuleBody,
    SwitchStatement, match_expression,
};

use crate::constant_evaluation::{
    NameContext, NameValue, Unresolved, constant_boolean, is_constant,
};

/// Whether `statement` can complete normally (JLS 14.22), or `None` where
/// declarations outside the file decide or javac departs from that rule.
pub fn can_complete_normally<'a>(
    statement: &Statement<'a>,
    names: &impl NameContext<'a>,
) -> Option<bool> {
    let completes = |possible| Completion { names, possible }.can_complete_normally(statement);
    if completes(false) {
        Some(true)
    } else if completes(true) {
        None
    } else {
        Some(false)
    }
}

/// Whether a block holding `statements` is known to complete normally (JLS 14.22).
pub fn block_can_complete_normally(statements: &[Statement<'_>]) -> bool {
    Completion { names: &Unresolved, possible: false }.block_can_complete_normally(statements)
}

/// Whether `statement` holds a `break` whose target is the statement around it
/// (JLS 14.15): one without a label, or one to `label` where that is given.
pub fn has_break(statement: &Statement<'_>, label: Option<&str>) -> bool {
    let target = match &label {
        Some(label) => JumpTarget::labeled_break(std::slice::from_ref(label)),
        None => JumpTarget::BREAK,
    };
    Completion { names: &Unresolved, possible: false }.has_jump(statement, target)
}

/// Decides whether statements can complete normally (JLS 14.22), settling
/// each fact the file leaves open, and each departure of javac from that
/// rule, as `possible` says.
struct Completion<'n, N> {
    names: &'n N,
    /// Whether an open fact lets a statement complete normally, which asks
    /// whether it may rather than whether it is known to.
    possible: bool,
}

impl<'a, N: NameContext<'a>> Completion<'_, N> {
    fn can_complete_normally(&self, statement: &Statement<'a>) -> bool {
        match statement {
            Statement::Block(block) => self.block_can_complete_normally(&block.statements),
            Statement::If(statement) => statement.else_branch.as_ref().is_none_or(|else_branch| {
                self.can_complete_normally(&statement.then_branch)
                    || self.can_complete_normally(else_branch)
            }),
            Statement::Switch(statement) => self.switch_can_complete_normally(statement),
            Statement::While(statement) => {
                !self.may_be_constant_true(&statement.condition)
                    || self.has_jump(&statement.body, JumpTarget::EXITING_BREAK)
            }
            Statement::Do(statement) => self.do_can_complete_normally(statement, &[]),
            Statement::For(statement) => {
                statement
                    .condition
                    .as_ref()
                    .is_some_and(|condition| !self.may_be_constant_true(condition))
                    || self.has_jump(&statement.body, JumpTarget::EXITING_BREAK)
            }
            Statement::Labeled(statement) => self.labeled_can_complete_normally(statement),
            Statement::Try(statement) => {
                (self.block_can_complete_normally(&statement.block.statements)
                    || statement
                        .catches
                        .iter()
                        .any(|catch| self.block_can_complete_normally(&catch.block.statements)))
                    && statement
                        .finally_block
                        .as_ref()
                        .is_none_or(|block| self.block_can_complete_normally(&block.statements))
            }
            Statement::Synchronized(statement) => {
                self.block_can_complete_normally(&statement.body.statements)
            }
            Statement::Break(_)
            | Statement::Continue(_)
            | Statement::Throw(_)
            | Statement::Return(_)
            | Statement::Yield(_) => false,
            Statement::Empty(_)
            | Statement::Class(_)
            | Statement::Interface(_)
            | Statement::Enum(_)
            | Statement::Record(_)
            | Statement::ConstructorInvocation(_)
            | Statement::LocalVariable(_)
            | Statement::Expression(_)
            | Statement::EnhancedFor(_)
            | Statement::Assert(_) => true,
        }
    }

    fn block_can_complete_normally(&self, statements: &[Statement<'a>]) -> bool {
        statements.last().is_none_or(|statement| self.can_complete_normally(statement))
    }

    /// `L1: L2: do …` gives the `do` statement both labels.
    fn labeled_can_complete_normally(&self, statement: &LabeledStatement<'a>) -> bool {
        let mut labels = vec![statement.label.name];
        let mut inner = &statement.statement;
        while let Statement::Labeled(next) = inner {
            labels.push(next.label.name);
            inner = &next.statement;
        }
        let inner_completes = match inner {
            Statement::Do(inner) => self.do_can_complete_normally(inner, &labels),
            inner => self.can_complete_normally(inner),
        };
        inner_completes
            || self.has_jump(
                &statement.statement,
                JumpTarget { exits: true, ..JumpTarget::labeled_break(&labels) },
            )
    }

    fn do_can_complete_normally(&self, statement: &DoStatement<'a>, labels: &[&str]) -> bool {
        let continues = JumpTarget { is_continue: true, unlabeled: true, labels, exits: true };
        (!self.may_be_constant_true(&statement.condition)
            && (self.can_complete_normally(&statement.body)
                || self.has_jump(&statement.body, continues)))
            || self.has_jump(&statement.body, JumpTarget::EXITING_BREAK)
    }

    fn switch_can_complete_normally(&self, statement: &SwitchStatement<'a>) -> bool {
        let breaks =
            |statement: &Statement<'a>| self.has_jump(statement, JumpTarget::EXITING_BREAK);
        let cases = &statement.cases;
        cases.last().is_none_or(|case| match case {
            SwitchItem::Rule(_) => false,
            SwitchItem::Case(case) => self.block_can_complete_normally(&case.statements),
        }) || cases.iter().any(|case| match case {
            SwitchItem::Rule(rule) => match &rule.body {
                match_expression!(SwitchRuleBody) => true,
                SwitchRuleBody::Block(block) => {
                    self.block_can_complete_normally(&block.statements)
                        || block.statements.iter().any(breaks)
                }
                SwitchRuleBody::Throw(_) => false,
            },
            SwitchItem::Case(case) => case.statements.iter().any(breaks),
        }) || self.may_match_no_label(cases.iter().map(|case| match case {
            SwitchItem::Rule(rule) => rule.label.as_ref(),
            SwitchItem::Case(case) => case.label.as_ref(),
        }))
    }

    /// A `switch` statement that is neither enhanced nor has a `default` label
    /// may match none (JLS 14.11.2). Without the selector's type, only a
    /// constant expression among the case constants shows it is not enhanced.
    /// A name may be an enum constant unless it refers to a constant variable.
    fn may_match_no_label<'s>(
        &self,
        labels: impl Iterator<Item = Option<&'s SwitchLabel<'a>>>,
    ) -> bool
    where
        'a: 's,
    {
        let mut not_enhanced = self.possible;
        for label in labels {
            let Some(SwitchLabel::Case(case)) = label else {
                return false;
            };
            if case.has_default {
                return false;
            }
            for constant in &case.constants {
                match constant {
                    Expression::NullLiteral(_) => return false,
                    Expression::Identifier(name) => {
                        not_enhanced |=
                            matches!(self.names.name_value(name), NameValue::Initialized { .. });
                    }
                    // A dotted name stays open.
                    it if it.is_dotted_name() => {}
                    _ => not_enhanced = true,
                }
            }
        }
        not_enhanced
    }

    /// Whether `expression` may be a constant expression with value `true` (JLS 15.29).
    fn may_be_constant_true(&self, expression: &Expression<'a>) -> bool {
        constant_boolean(expression, self.names, u32::MAX).unwrap_or_else(|| {
            is_constant(expression, self.names, u32::MAX).unwrap_or(!self.possible)
        })
    }

    fn has_jump(&self, statement: &Statement<'a>, target: JumpTarget<'_>) -> bool {
        let in_block = |statements: &[Statement<'a>], target| {
            statements.iter().any(|statement| self.has_jump(statement, target))
        };
        match statement {
            Statement::Break(statement) => {
                target.reaches(false, statement.label.as_ref().map(|label| label.name))
            }
            Statement::Continue(statement) => {
                target.reaches(true, statement.label.as_ref().map(|label| label.name))
            }
            Statement::Block(block) => in_block(&block.statements, target),
            Statement::If(statement) => {
                self.has_jump(&statement.then_branch, target)
                    || statement
                        .else_branch
                        .as_ref()
                        .is_some_and(|branch| self.has_jump(branch, target))
            }
            Statement::Labeled(statement) => self.has_jump(&statement.statement, target),
            Statement::Synchronized(statement) => in_block(&statement.body.statements, target),
            Statement::Try(statement) => {
                // An abrupt `finally` block stops a jump out of the `try` block.
                // JLS 14.22 lets a jump out of a `catch` block exit, but javac
                // stops that one too, so it only may exit.
                let finally_completes = statement
                    .finally_block
                    .as_ref()
                    .is_none_or(|block| self.block_can_complete_normally(&block.statements));
                let exits = finally_completes || !target.exits;
                (exits && in_block(&statement.block.statements, target))
                    || ((exits || self.possible)
                        && statement
                            .catches
                            .iter()
                            .any(|catch| in_block(&catch.block.statements, target)))
                    || statement
                        .finally_block
                        .as_ref()
                        .is_some_and(|block| in_block(&block.statements, target))
            }
            Statement::Switch(statement) => {
                let target = target.nested(false);
                statement.cases.iter().any(|case| match case {
                    SwitchItem::Rule(rule) => match &rule.body {
                        SwitchRuleBody::Block(block) => in_block(&block.statements, target),
                        _ => false,
                    },
                    SwitchItem::Case(case) => in_block(&case.statements, target),
                })
            }
            Statement::While(statement) => self.has_jump(&statement.body, target.nested(true)),
            Statement::Do(statement) => self.has_jump(&statement.body, target.nested(true)),
            Statement::For(statement) => self.has_jump(&statement.body, target.nested(true)),
            Statement::EnhancedFor(statement) => {
                self.has_jump(&statement.body, target.nested(true))
            }
            _ => false,
        }
    }
}

/// The `break` or `continue` statements that reach one statement (JLS 14.15–14.16).
#[derive(Clone, Copy)]
struct JumpTarget<'l> {
    is_continue: bool,
    /// Whether a jump without a label still reaches the target.
    unlabeled: bool,
    labels: &'l [&'l str],
    /// Count only a jump that exits the target (JLS 14.22).
    exits: bool,
}

impl<'l> JumpTarget<'l> {
    const BREAK: Self = Self { is_continue: false, unlabeled: true, labels: &[], exits: false };
    const EXITING_BREAK: Self = Self { exits: true, ..Self::BREAK };

    const fn labeled_break(labels: &'l [&'l str]) -> Self {
        Self { unlabeled: false, labels, ..Self::BREAK }
    }

    fn reaches(self, is_continue: bool, label: Option<&str>) -> bool {
        self.is_continue == is_continue
            && label.map_or(self.unlabeled, |label| self.labels.contains(&label))
    }

    /// Inside a nested loop, or a `switch` for `break`, an unlabeled jump stops there.
    fn nested(self, is_loop: bool) -> Self {
        Self { unlabeled: self.unlabeled && !is_loop && self.is_continue, ..self }
    }
}
