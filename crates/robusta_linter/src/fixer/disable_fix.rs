use robusta_ast::AstKind;
use robusta_semantic::Semantic;
use robusta_span::Span;
use robusta_syntax::{
    identifier::is_horizontal_whitespace, line_terminator::contains_line_terminator,
};

use super::{Fix, FixKind};
use crate::{LintDiagnostic, disable_directives::Suppressions, utils::line_start};

/// Add to each diagnostic a fix that silences it with a comment above its line.
pub fn add_ignore_fixes(
    semantic: &Semantic<'_>,
    suppressions: &Suppressions<'_, '_>,
    diagnostics: &mut [LintDiagnostic],
) {
    // Skip the walk over every node in a file without findings.
    if diagnostics.is_empty() {
        return;
    }
    let source_text = semantic.source_text();
    let text_blocks = semantic.nodes().iter().filter_map(|node| match node.kind() {
        AstKind::StringLiteral(literal) if literal.is_text_block() => Some(literal.span),
        _ => None,
    });
    let comments = semantic.comments().iter().map(|comment| comment.span);
    let multiline_tokens = comments
        .chain(text_blocks)
        .filter(|span| contains_line_terminator(span.source_text(source_text)))
        .collect::<Vec<_>>();
    for diagnostic in diagnostics {
        let Some(rule_name) = diagnostic.diagnostic.code.as_deref() else { continue };
        let line_start = line_start(source_text, diagnostic.span.start);
        // A comment inserted inside a text block or another comment is not read as one.
        if multiline_tokens.iter().any(|span| span.start < line_start && line_start < span.end) {
            continue;
        }
        diagnostic.ignore_fix =
            Some(disable_for_this_line(rule_name, line_start, source_text, suppressions));
    }
}

fn disable_for_this_line(
    rule_name: &str,
    line_start: u32,
    source_text: &str,
    suppressions: &Suppressions<'_, '_>,
) -> Fix {
    // Reuse an existing disable-next-line comment when present by appending the rule.
    let fix = if let Some(existing_comment) = suppressions.next_line_comment(line_start) {
        Fix::new(format!(", {rule_name}"), Span::empty(existing_comment.rules.end))
    } else {
        // Preserve leading indentation from the target line.
        let line = &source_text[line_start as usize..];
        let indentation =
            &line[..line.bytes().take_while(|&byte| is_horizontal_whitespace(byte)).count()];
        Fix::new(
            format!("{indentation}// robusta-disable-next-line {rule_name}\n"),
            Span::empty(line_start),
        )
    };
    fix.with_kind(FixKind::IGNORE_FIX)
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_diagnostics::Severity;
    use robusta_semantic::SemanticBuilder;

    use crate::{
        FixKind, LintDiagnostic, LintOptions, Linter, RuleConfiguration, apply_fixes,
        rules::{RuleEnum, UppercaseLongSuffix},
    };

    fn lint(source: &str) -> Vec<LintDiagnostic> {
        let allocator = Allocator::new();
        let parsed = robusta_parser::Source::from_str(source, &allocator).parse();
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let semantic = SemanticBuilder::new().build(&parsed.unit).semantic;
        let rule = RuleEnum::UppercaseLongSuffix(UppercaseLongSuffix);
        Linter::new([RuleConfiguration::new(rule, Severity::Warning)]).lint_with_options(
            &semantic,
            LintOptions { with_ignore_fixes: true, ..LintOptions::default() },
        )
    }

    /// Silences the only finding of `source`, or returns `None` where that is not offered.
    fn silence(source: &str) -> Option<String> {
        let mut diagnostics = lint(source);
        assert_eq!(diagnostics.len(), 1, "{source}");
        diagnostics[0].fix = Some(diagnostics[0].ignore_fix.take()?);
        let silenced = apply_fixes(source, &diagnostics, FixKind::IGNORE_FIX).unwrap().code;
        assert!(lint(&silenced).is_empty(), "{silenced}");
        Some(silenced.into_owned())
    }

    #[test]
    fn comment_is_added_above_the_line() {
        for (source, silenced) in [
            (
                "class A {\n\tlong a = 1l;\n}\n",
                "class A {\n\t// robusta-disable-next-line uppercase-long-suffix\n\tlong a = 1l;\n}\n",
            ),
            (
                "class A { long a = 1l; }",
                "// robusta-disable-next-line uppercase-long-suffix\nclass A { long a = 1l; }",
            ),
            // The line of the finding, not that of its statement.
            (
                "class A {\n  long a =\n    1l;\n}\n",
                "class A {\n  long a =\n    // robusta-disable-next-line uppercase-long-suffix\n    1l;\n}\n",
            ),
            // Not read as a suppression, since it shares its line.
            (
                "class A { // robusta-disable-next-line modifier-order\n  long a = 1l;\n}\n",
                "class A { // robusta-disable-next-line modifier-order\n  // robusta-disable-next-line uppercase-long-suffix\n  long a = 1l;\n}\n",
            ),
            (
                "class A {\n  long a = 1l; // robusta-disable-line modifier-order\n}\n",
                "class A {\n  // robusta-disable-next-line uppercase-long-suffix\n  long a = 1l; // robusta-disable-line modifier-order\n}\n",
            ),
        ] {
            assert_eq!(silence(source).as_deref(), Some(silenced));
        }
    }

    #[test]
    fn rule_is_added_to_the_comment_above_the_line() {
        for (comment, extended) in [
            (
                "// robusta-disable-next-line modifier-order",
                "// robusta-disable-next-line modifier-order, uppercase-long-suffix",
            ),
            (
                "// robusta-disable-next-line modifier-order -- reason",
                "// robusta-disable-next-line modifier-order, uppercase-long-suffix -- reason",
            ),
            (
                "/* robusta-disable-next-line\n     modifier-order */",
                "/* robusta-disable-next-line\n     modifier-order, uppercase-long-suffix */",
            ),
        ] {
            let source = |comment| format!("class A {{\n  {comment}\n  long a = 1l;\n}}\n");
            assert_eq!(silence(&source(comment)), Some(source(extended)));
        }
    }

    #[test]
    fn no_comment_is_added_inside_a_text_block_or_a_comment() {
        for source in [
            "class A {\n  String a = \"\"\"\n    text\n    \"\"\".formatted(1l);\n}\n",
            "class A {\n  /* comment\n   */ long a = 1l;\n}\n",
        ] {
            assert_eq!(silence(source), None);
        }
        // The text block starts on the line of the finding.
        let source = "class A {\n  String a = a(1l, \"\"\"\n    text\n    \"\"\");\n}\n";
        assert!(silence(source).is_some());
    }
}
