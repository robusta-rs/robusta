use robusta_ast::{
    BreakStatement, ClassBody, ContinueStatement, DoStatement, EnhancedForStatement, Expression,
    ForStatement, LabeledStatement, LambdaExpression, LocalTypeDeclaration, Statement, SwitchItem,
    SwitchLabel, SwitchRuleBody, SwitchStatement, TryStatement, WhileStatement, match_expression,
};
use robusta_ast_visit::{Visit, walk};

use crate::constant_evaluation::{
    NameContext, NameValue, Unresolved, constant_boolean, is_constant,
};

/// Whether `statement` can complete normally (JLS 14.22), or `None` where
/// declarations outside the file decide or javac departs from that rule.
pub fn can_complete_normally<'a>(
    statement: &'a Statement<'a>,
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
pub fn block_can_complete_normally<'a>(statements: &'a [Statement<'a>]) -> bool {
    Completion { names: &Unresolved, possible: false }.block_can_complete_normally(statements)
}

/// Whether `statement` holds a `break` whose target is the statement around it
/// (JLS 14.15): one without a label, or one to `label` where that is given.
pub fn has_break<'a>(statement: &'a Statement<'a>, label: Option<&str>) -> bool {
    let target = match &label {
        Some(label) => JumpTarget::labeled_break(std::slice::from_ref(label)),
        None => JumpTarget::BREAK,
    };
    Completion { names: &Unresolved, possible: false }.has_jump(statement, target)
}

/// Whether javac 17 may find a `break` out of the loop with `body`: one whose
/// target is anything but a loop or a labeled statement in `body`. Even one
/// that only leaves a `switch` statement in `body` counts, as does the end of a
/// `switch` rule, where javac puts a `break`.
pub fn has_break_in_javac_17<'a>(body: &'a Statement<'a>) -> bool {
    Completion { names: &Unresolved, possible: true }.has_jump(body, JumpTarget::JAVAC_17_BREAK)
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
    fn can_complete_normally(&self, statement: &'a Statement<'a>) -> bool {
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

    fn block_can_complete_normally(&self, statements: &'a [Statement<'a>]) -> bool {
        statements.last().is_none_or(|statement| self.can_complete_normally(statement))
    }

    /// `L1: L2: do …` gives the `do` statement both labels.
    fn labeled_can_complete_normally(&self, statement: &'a LabeledStatement<'a>) -> bool {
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

    fn do_can_complete_normally(&self, statement: &'a DoStatement<'a>, labels: &[&str]) -> bool {
        let continues = JumpTarget { is_continue: true, labels, ..JumpTarget::EXITING_BREAK };
        (!self.may_be_constant_true(&statement.condition)
            && (self.can_complete_normally(&statement.body)
                || self.has_jump(&statement.body, continues)))
            || self.has_jump(&statement.body, JumpTarget::EXITING_BREAK)
    }

    fn switch_can_complete_normally(&self, statement: &'a SwitchStatement<'a>) -> bool {
        let cases = &statement.cases;
        cases.last().is_none_or(|case| match case {
            SwitchItem::Rule(_) => false,
            SwitchItem::Case(case) => self.block_can_complete_normally(&case.statements),
        }) || self.any_rule_can_complete_normally(cases)
            || self.finds_jump(JumpTarget::EXITING_BREAK, |finder| {
                finder.visit_switch_items(cases);
            })
            || self.may_match_no_label(cases.iter().map(|case| match case {
                SwitchItem::Rule(rule) => rule.label.as_ref(),
                SwitchItem::Case(case) => case.label.as_ref(),
            }))
    }

    fn any_rule_can_complete_normally(&self, cases: &'a [SwitchItem<'a>]) -> bool {
        cases.iter().any(|case| match case {
            SwitchItem::Rule(rule) => match &rule.body {
                match_expression!(SwitchRuleBody) => true,
                SwitchRuleBody::Block(block) => self.block_can_complete_normally(&block.statements),
                SwitchRuleBody::Throw(_) => false,
            },
            SwitchItem::Case(_) => false,
        })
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

    fn has_jump(&self, statement: &'a Statement<'a>, target: JumpTarget<'_>) -> bool {
        self.finds_jump(target, |finder| finder.visit_statement(statement))
    }

    fn finds_jump<'c, 'l>(
        &'c self,
        target: JumpTarget<'l>,
        visit: impl FnOnce(&mut JumpFinder<'a, 'c, 'l, Self>),
    ) -> bool {
        let mut finder = JumpFinder { completion: self, target, labels: Vec::new(), found: false };
        visit(&mut finder);
        finder.found
    }
}

/// Finds a jump to `target` in the code it visits.
struct JumpFinder<'a, 'c, 'l, C> {
    completion: &'c C,
    target: JumpTarget<'l>,
    /// The labels of the visited statements around the current one.
    labels: Vec<&'a str>,
    found: bool,
}

impl<'a, N: NameContext<'a>> JumpFinder<'a, '_, '_, Completion<'_, N>> {
    fn visit_nested(&mut self, is_loop: bool, visit: impl FnOnce(&mut Self)) {
        let target = self.target;
        self.target = target.nested(is_loop);
        visit(self);
        self.target = target;
    }
}

impl<'a, N: NameContext<'a>> Visit<'a> for JumpFinder<'a, '_, '_, Completion<'_, N>> {
    fn visit_statement(&mut self, statement: &'a Statement<'a>) {
        if !self.found {
            walk::walk_statement(self, statement);
        }
    }

    /// The only jump that leaves an expression is a `break` without a label,
    /// which javac lets leave a switch expression for a `switch` statement.
    /// One out of a `switch` statement can also be inside an expression.
    fn visit_expression(&mut self, expression: &'a Expression<'a>) {
        if !self.found
            && (self.target.switches || self.target.unlabeled && !self.target.is_continue)
        {
            walk::walk_expression(self, expression);
        }
    }

    fn visit_labeled_statement(&mut self, statement: &'a LabeledStatement<'a>) {
        self.labels.push(statement.label.name);
        self.visit_statement(&statement.statement);
        self.labels.pop();
    }

    fn visit_break_statement(&mut self, statement: &'a BreakStatement<'a>) {
        let label = statement.label.as_ref().map(|label| label.name);
        self.found |= self.target.reaches(false, label)
            || self.target.switches && label.is_some_and(|label| !self.labels.contains(&label));
    }

    fn visit_continue_statement(&mut self, statement: &'a ContinueStatement<'a>) {
        self.found |= self.target.reaches(true, statement.label.as_ref().map(|label| label.name));
    }

    fn visit_try_statement(&mut self, statement: &'a TryStatement<'a>) {
        // An abrupt `finally` block stops a jump out of the `try` block.
        // JLS 14.22 lets a jump out of a `catch` block exit, but javac
        // stops that one too, so it only may exit.
        let finally_completes = statement
            .finally_block
            .as_ref()
            .is_none_or(|block| self.completion.block_can_complete_normally(&block.statements));
        let exits = finally_completes || !self.target.exits;
        if exits {
            self.visit_resources(&statement.resources);
            self.visit_block(&statement.block);
        }
        if exits || self.completion.possible {
            self.visit_catch_clauses(&statement.catches);
        }
        if let Some(block) = &statement.finally_block {
            self.visit_block(block);
        }
    }

    fn visit_switch_statement(&mut self, statement: &'a SwitchStatement<'a>) {
        self.found |= self.target.switches
            && self.completion.any_rule_can_complete_normally(&statement.cases);
        self.visit_expression(&statement.selector);
        self.visit_nested(false, |finder| finder.visit_switch_items(&statement.cases));
    }

    /// javac does not look for jumps in a guard.
    fn visit_switch_label(&mut self, _label: &'a SwitchLabel<'a>) {}

    fn visit_while_statement(&mut self, statement: &'a WhileStatement<'a>) {
        self.visit_expression(&statement.condition);
        self.visit_nested(true, |finder| finder.visit_statement(&statement.body));
    }

    fn visit_do_statement(&mut self, statement: &'a DoStatement<'a>) {
        self.visit_nested(true, |finder| finder.visit_statement(&statement.body));
        self.visit_expression(&statement.condition);
    }

    fn visit_for_statement(&mut self, statement: &'a ForStatement<'a>) {
        if let Some(init) = &statement.init {
            self.visit_for_init(init);
        }
        if let Some(condition) = &statement.condition {
            self.visit_expression(condition);
        }
        self.visit_nested(true, |finder| {
            if let Some(update) = &statement.update {
                finder.visit_statement_expression_list(update);
            }
            finder.visit_statement(&statement.body);
        });
    }

    fn visit_enhanced_for_statement(&mut self, statement: &'a EnhancedForStatement<'a>) {
        self.visit_expression(&statement.iterable);
        self.visit_nested(true, |finder| finder.visit_statement(&statement.body));
    }

    // No jump leaves a class or a lambda body, but one can leave a `switch`
    // statement in it.
    fn visit_local_type_declaration(&mut self, declaration: &'a LocalTypeDeclaration<'a>) {
        if self.target.switches {
            walk::walk_local_type_declaration(self, declaration);
        }
    }

    fn visit_class_body(&mut self, body: &'a ClassBody<'a>) {
        if self.target.switches {
            walk::walk_class_body(self, body);
        }
    }

    fn visit_lambda_expression(&mut self, lambda: &'a LambdaExpression<'a>) {
        if self.target.switches {
            walk::walk_lambda_expression(self, lambda);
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
    /// Count what [`has_break_in_javac_17`] does: also a jump out of a `switch`
    /// statement in the visited code, and one to any label outside that code.
    switches: bool,
}

impl<'l> JumpTarget<'l> {
    const BREAK: Self =
        Self { is_continue: false, unlabeled: true, labels: &[], exits: false, switches: false };
    const EXITING_BREAK: Self = Self { exits: true, ..Self::BREAK };
    const JAVAC_17_BREAK: Self = Self { switches: true, ..Self::BREAK };

    const fn labeled_break(labels: &'l [&'l str]) -> Self {
        Self { unlabeled: false, labels, ..Self::BREAK }
    }

    fn reaches(self, is_continue: bool, label: Option<&str>) -> bool {
        self.is_continue == is_continue
            && label.map_or(self.unlabeled, |label| self.labels.contains(&label))
    }

    /// Inside a nested loop, or a `switch` for `break`, an unlabeled jump stops there.
    fn nested(self, is_loop: bool) -> Self {
        let unlabeled = !is_loop && (self.switches || self.unlabeled && self.is_continue);
        Self { unlabeled, ..self }
    }
}
