use crate::ast_nodes::impls::ast_nodes::format_child_trailing_comments;
use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::FormatTrailingComments;
use crate::print::binary_like_expression::format_operator_and_break;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{FormatWrite, comments_move_name, format_header_condition};
use crate::utils::assignment_like::{
    AssignmentLikeLayout, layouts_line_break, set_operands_layout, starts_next_line_after_comments,
};
use crate::utils::braced_body::{format_attached_braced_body, format_head_body};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::keyword_end;
use crate::utils::statement_body::{
    FormatStatementBody, comments_staying_before_attached_opener, format_unbraced_body,
};
use robusta_ast::{
    CaseLabel, CasePatternLabel, Pattern, Statement, SwitchCase, SwitchExpression, SwitchRule,
    SwitchRuleBody, SwitchStatement, match_expression,
};
use robusta_formatter_core::{GroupMode, format_args, write};
use robusta_span::{GetSpan, Span};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, SwitchStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_switch(f, self.as_ast_nodes());
    }
}
impl<'a> FormatWrite<'a> for AstNode<'_, 'a, SwitchExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_switch(f, self.as_ast_nodes());
    }
}

fn format_switch<'a>(f: &mut JavaFormatter<'_, 'a>, switch: AstNodes<'_, 'a>) {
    let (span, selector, cases) = match switch {
        AstNodes::SwitchStatement(node) => (node.span, node.selector(), node.cases()),
        AstNodes::SwitchExpression(node) => (node.span, node.selector(), node.cases()),
        _ => unreachable!("a switch header belongs to its switch"),
    };
    "switch".fmt(f);
    space().fmt(f);
    if matches!(switch, AstNodes::SwitchExpression(_)) {
        // As the code after an operator, the switch keeps its header on its
        // first line, as a lambda keeps its parameters.
        let header = format_with(|f| {
            format_header_condition(f, span.start, &selector);
        });
        group(&header).first_operand().fmt(f);
    } else {
        format_header_condition(f, span.start, &selector);
    }
    let selector_end = f.comments().position_after_character(selector.span().end, b')');
    format_attached_braced_body(f, selector_end, cases.is_empty(), span, |f| {
        f.join_nodes_with_hardline().entries(cases.iter());
    });
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, SwitchCase<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let lone_block = matches!(node.statements[..], [Statement::Block(_)]);
        format_label(self.as_ast_nodes(), lone_block.then_some(b':'), f);
        ":".fmt(f);
        if node.statements.is_empty() {
            return;
        }

        // A lone block hugs the label. With more statements it cannot, so the
        // case visibly continues past the block's `}`.
        let statements = self.statements();
        if lone_block {
            FormatStatementBody::new(&statements.get(0).expect("one statement")).fmt(f);
            return;
        }

        // The case has no braces, so it owns the break that puts its first
        // statement on its own line; a braced body gets that from its frame.
        write!(
            f,
            [indent(&format_once(|f| {
                hard_line_break().fmt(f);
                f.join_nodes_with_hardline().entries(statements.iter());
            }))]
        );
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, SwitchRule<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let before_block = matches!(node.body, SwitchRuleBody::Block(_));
        let label_end = format_label(self.as_ast_nodes(), before_block.then_some(b'-'), f);
        // Like the body, the `->` continues the label's last line.
        let arrow = format_once(|f| {
            group(&indent(&format_args!(soft_line_break_or_space(), "->"))).fmt(f);
        });
        indent_from_line(&arrow).with_levels(0).fmt(f);
        let body = self.body();
        match &node.body {
            SwitchRuleBody::Block(_) => {
                format_head_body(&body.as_block().expect("block variant"), f);
            }
            SwitchRuleBody::Throw(_) => format_arrow_body(&node.body, label_end, f, |f| {
                format_unbraced_body(body.span().end, f, |f| body.fmt(f));
            }),
            // The `;` belongs to the rule (JLS 14.11.1).
            it @ match_expression!(SwitchRuleBody) => {
                let content = format_with(|f| {
                    format_arrow_body(&node.body, label_end, f, |f| body.fmt(f));
                });
                let end = it.to_expression().span().end;
                FormatContentWithSemicolon::new(&content, end, node.span.end)
                    .moving_documentation_comments()
                    .with_postfix_comments(it.to_expression(), f)
                    .fmt(f);
            }
        }
    }
}

/// Print the label of a rule or case, or `default` when it has none, which
/// takes the comments after it as a label would, and return where it ends.
/// Before a block, the comments before the `:` or `->` that stay there follow
/// the label. Those that would end its line move after the block's `{` with
/// the comments after the separator, as [`format_head_body`] places them.
fn format_label<'a>(
    item: AstNodes<'_, 'a>,
    block_separator: Option<u8>,
    f: &mut JavaFormatter<'_, 'a>,
) -> u32 {
    let (label, following_start) = match item {
        AstNodes::SwitchRule(rule) => (rule.label(), rule.body.span().start),
        AstNodes::SwitchCase(case) => (
            case.label(),
            case.statements.first().map_or(case.following_span_start(), |it| it.span().start),
        ),
        _ => unreachable!("a switch label belongs to a rule or case"),
    };
    let end =
        label.map_or_else(|| keyword_end(f, item.span().start, "default"), |it| it.span().end);
    match (label, block_separator) {
        (Some(label), None) => label.fmt(f),
        (Some(label), Some(_)) => format_content_without_comments_after(&label, end, f),
        (None, None) => {
            "default".fmt(f);
            let keyword = Span::new(item.span().start, end);
            format_child_trailing_comments(&item, keyword, following_start, f);
        }
        (None, Some(_)) => "default".fmt(f),
    }
    if let Some(separator) = block_separator {
        let comments = f.comments().comments_before_character(end, separator);
        let staying = comments_staying_before_attached_opener(comments);
        FormatTrailingComments::Comments(&comments[..staying]).fmt(f);
    }
    end
}

/// Format a switch rule's `body` after `->`, an expression or a `throw`
/// statement, by the first of the layouts of an assignment's right side that
/// fits, unless it [starts the next line](starts_next_line_after_comments) or
/// a line comment the label printed after `label_end` ends the `->` line.
/// The body continues the label's last line as a wrapped line, wherever the
/// label breaks.
fn format_arrow_body<'ast>(
    body: &SwitchRuleBody<'ast>,
    label_end: u32,
    f: &mut JavaFormatter<'_, 'ast>,
    render: impl FnOnce(&mut JavaFormatter<'_, 'ast>),
) {
    let expression = match body {
        it @ match_expression!(SwitchRuleBody) => Some(it.to_expression()),
        _ => None,
    };
    let render = format_once(render);
    let leading = f.comments().comments_before(body.span().start);
    let ends_arrow_line = f.comments().printed_line_comment_after(label_end).is_some();
    let content = format_once(|f| {
        if ends_arrow_line {
            // Ungrouped, as after an assignment's operator, the break follows
            // the enclosing group, expanded by the line comment.
            soft_line_indent_or_space(&render).fmt(f);
            return;
        }
        if starts_next_line_after_comments(leading, expression, f) {
            group(&soft_line_indent_or_space(&render)).fmt(f);
            return;
        }
        let group_id = f.state().group_id("switch_rule_body");
        if let Some(expression) = expression {
            let layout = AssignmentLikeLayout::FirstThatFits(group_id);
            set_operands_layout(expression, layout, f);
        }
        write!(
            f,
            [
                layouts_line_break(group_id, false, GroupMode::Flat),
                indent_if_group_breaks(&render, group_id)
            ]
        );
    });
    indent_from_line(&content).with_levels(0).fmt(f);
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CaseLabel<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        write!(f, ["case", space()]);
        let constants = self.constants();
        let mut constants_iter = constants.iter();
        let first_start = node.constants[0].span().start;
        format_label_entries(f, first_start, false, node.constants.len(), |f, index| {
            let constant = constants_iter.next().expect("case constant");
            if index + 1 < constants.len() || node.has_default {
                write!(f, [constant, ",", line_suffix_boundary()]);
            } else {
                constant.fmt(f);
            }
            if index + 1 == constants.len() && node.has_default {
                write!(f, [space(), "default"]);
            }
        });
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CasePatternLabel<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write!(f, ["case", space()]);
        let count = self.patterns.len();
        let guard = self.guard();
        // The guard follows the patterns as a binary operand follows the
        // operator, so a line comment before `when` breaks the line there.
        // Where a record pattern breaks, the entry or guard after it takes a
        // line of its own, which its `)` moves in to line up with.
        let first_moves_in = matches!(self.patterns.first(), Some(Pattern::RecordPattern(_)))
            && (count > 1 || guard.is_some());
        group(&format_once(|f| {
            let first_start = self.patterns[0].span().start;
            format_label_entries(f, first_start, first_moves_in, count, |f, index| {
                self.patterns().get(index).expect("pattern").fmt(f);
                if index + 1 < count {
                    ",".fmt(f);
                }
            });
            if let Some(guard) = &guard {
                let when = format_once(|f| {
                    format_operator_and_break("when", guard.span(), f);
                    guard.fmt(f);
                });
                wrapped_indent(true, &when).fmt(f);
            }
        }))
        .fmt(f);
    }
}

/// The constants or patterns of a label from `first_start`, each printed with
/// the separator after it by `render`. The first stays on the `case` line,
/// unless a comment before it moves it, and where they do not fit there, each
/// later one starts a line too. An entry that starts a line is indented twice
/// past the `case` line, so it does not line up with the body below. A break
/// inside an entry indents from the entry's line, except that the lines after
/// the first entry's first move in with it where `first_moves_in` is set, as
/// the closing brackets before an operator line do.
fn format_label_entries<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    first_start: u32,
    first_moves_in: bool,
    count: usize,
    mut render: impl FnMut(&mut JavaFormatter<'_, 'ast>, usize),
) {
    let first_moves = comments_move_name(f.comments().comments_before(first_start));
    group(&format_once(|f| {
        for index in 0..count {
            let entry = format_once(|f| {
                if index > 0 {
                    soft_line_break_or_space().fmt(f);
                }
                render(f, index);
            });
            if index == 0 && !first_moves && !first_moves_in {
                entry.fmt(f);
            } else {
                wrapped_indent(true, &entry).fmt(f);
            }
        }
    }))
    .fmt(f);
}
