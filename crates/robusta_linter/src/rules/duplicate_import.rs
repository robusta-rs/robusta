use robusta_ast::{AstKind, ImportDeclaration, ImportItem, ImportKind};
use robusta_diagnostics::{LabeledSpan, RobustaDiagnostic};
use robusta_macros::declare_robusta_lint;
use robusta_semantic::AstNode;
use robusta_span::{ContentEq, Span};
use rustc_hash::{FxBuildHasher, FxHashMap};

use crate::utils::{delete_import, normalize_deletions};
use crate::{LintContext, Rule};

fn duplicate_import_diagnostic(
    name: &str,
    first: Span,
    repeats: impl Iterator<Item = Span>,
) -> RobustaDiagnostic {
    RobustaDiagnostic::warn(format!("`{name}` is imported more than once"))
        .with_labels(
            std::iter::once(first.primary_label("first imported here"))
                .chain(repeats.map(LabeledSpan::underline)),
        )
        .with_help("Remove the repeated imports.")
}

#[derive(Debug, Default, Clone)]
pub struct DuplicateImport;

declare_robusta_lint!(
    /// Reports an import repeated later in the file, on its first copy, and
    /// offers a fix that deletes the repeats, unsafe where one holds a comment.
    ///
    /// JLS §7.5 ignores a repeated import whatever the class path, so on-demand
    /// and module imports are reported too. Two imports from one package are
    /// not repeats, because Java cannot combine them into one.
    DuplicateImport,
    correctness,
    safe_fix_or_unsafe_fix,
    version = "0.1.0",
    short_description = "Reports imports repeated later in the file.",
);

const LINEAR_SEARCH_LIMIT: usize = 8;

impl Rule for DuplicateImport {
    fn run(&self, node: &AstNode<'_>, context: &LintContext<'_, '_>) {
        let AstKind::CompilationUnit(unit) = node.kind() else {
            return;
        };
        let imports = unit.import_items();
        if imports.len() <= 1 {
            return;
        }
        // Equal imports end in the same simple name, so a long list is searched
        // from the first import with that name. Hashing a short one costs more.
        let mut first_by_last_name = FxHashMap::with_capacity_and_hasher(
            if imports.len() > LINEAR_SEARCH_LIMIT { imports.len() } else { 0 },
            FxBuildHasher,
        );
        // Each repeat, after its first copy.
        let mut repeated = Vec::new();
        for (index, item) in imports.iter().enumerate() {
            let Some(import) = item.as_import() else {
                continue;
            };
            let last_name = import.name.last().name;
            let start = if imports.len() <= LINEAR_SEARCH_LIMIT {
                0
            } else {
                *first_by_last_name.entry(last_name).or_insert(index)
            };
            if let Some(first) = imports[start..index]
                .iter()
                .filter_map(ImportItem::as_import)
                .find(|first| first.name.last().name == last_name && first.content_eq(import))
            {
                repeated.push((first, import));
            }
        }
        repeated.sort_by_key(|(first, _)| first.span.start);
        for repeats in repeated.chunk_by(|(a, _), (b, _)| a.span == b.span) {
            let (first, _) = repeats[0];
            let diagnostic = duplicate_import_diagnostic(
                &display_name(first),
                first.span,
                repeats.iter().map(|(_, repeat)| repeat.span),
            );
            let mut fixes = repeats
                .iter()
                .map(|(_, repeat)| delete_import(context, repeat.span))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            // Repeats on one line delete the whitespace between them twice.
            normalize_deletions(context.source_text(), &mut fixes);
            context.diagnostic_with_fix(diagnostic, |_| fixes);
        }
    }
}

/// The import as Java writes it after `import`, with escapes decoded.
fn display_name(import: &ImportDeclaration<'_>) -> String {
    let name = import.name.dotted();
    match import.kind {
        ImportKind::SingleType => name,
        ImportKind::TypeOnDemand => format!("{name}.*"),
        ImportKind::SingleStatic => format!("static {name}"),
        ImportKind::StaticOnDemand => format!("static {name}.*"),
        ImportKind::SingleModule => format!("module {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::UnusedImport;
    use crate::tester::{Tester, lint_together};
    use crate::{LintDiagnostic, apply_safe_fixes};

    #[test]
    fn deletes_repeats_on_the_first_copy() {
        let report = Tester::new(DuplicateImport::NAME).fixes(
            "import java.util.List;\nimport java.util.List;\nimport java.util.function.*;\n\
             import java.util.function.*;\n\n\
             class Names {\n    List<String> all;\n    Predicate<String> filter;\n}\n",
            "import java.util.List;\nimport java.util.function.*;\n\n\
             class Names {\n    List<String> all;\n    Predicate<String> filter;\n}\n",
        );
        insta::assert_snapshot!(report, @r#"
        1:1: warning[duplicate-import]: `java.util.List` is imported more than once ("import java.util.List;")
        3:1: warning[duplicate-import]: `java.util.function.*` is imported more than once ("import java.util.function.*;")
        "#);
    }

    #[test]
    fn reports_each_import_kind_once() {
        for import in [
            "import module java.base;",
            "import static java.lang.Math.max;",
            "import static java.lang.Math.*;",
            "import java.util.List;",
            "import java.util.*;",
        ] {
            let source = format!("{import}\n{import}\n{import}\nclass A {{}}\n");
            let report = Tester::new(DuplicateImport::NAME)
                .fixes(&source, &format!("{import}\nclass A {{}}\n"));
            assert_eq!(report.lines().count(), 1, "{report}");
        }
    }

    #[test]
    fn treats_escaped_spellings_as_the_same_import() {
        Tester::new(DuplicateImport::NAME).fixes(
            "import java.util.List;\nimport java.util.L\\u0069st;\nclass A {}\n",
            "import java.util.List;\nclass A {}\n",
        );
    }

    #[test]
    fn accepts_different_imports() {
        Tester::new(DuplicateImport::NAME).passes(
            "import java.util.List;\nimport java.util.Map;\nimport java.util.*;\n\
             import static java.util.List.of;\nimport module java.base;\nclass A {}\n",
        );
    }

    #[test]
    fn reports_one_simple_name_from_each_package_apart() {
        let report = Tester::new(DuplicateImport::NAME).fixes(
            "import static b.B.max;\nimport static a.A.min;\nimport static b.B.min;\n\
             import static b.B.max;\nimport static b.B.min;\nimport static a.A.min;\nclass C {}\n",
            "import static b.B.max;\nimport static a.A.min;\nimport static b.B.min;\nclass C {}\n",
        );
        insta::assert_snapshot!(report, @r#"
        1:1: warning[duplicate-import]: `static b.B.max` is imported more than once ("import static b.B.max;")
        2:1: warning[duplicate-import]: `static a.A.min` is imported more than once ("import static a.A.min;")
        3:1: warning[duplicate-import]: `static b.B.min` is imported more than once ("import static b.B.min;")
        "#);
    }

    #[test]
    fn finds_repeats_in_short_and_long_import_lists() {
        let tester = Tester::new(DuplicateImport::NAME);
        // Eight imports, then nine, then eight and an empty statement.
        for others in ["", "import java.util.Set;\n", ";\n"] {
            let unit = |repeats| {
                format!(
                    "import static b.B.max;\nimport static a.A.min;\nimport static b.B.min;\n\
                     import java.util.*;\n{others}{repeats}class C {{}}\n"
                )
            };
            let source = unit(
                "import static a.A.min;\nimport static b.B.max;\nimport static a.A.min;\n\
                 import static b.B.min;\n",
            );
            tester.fixes_to_fixpoint(FixKind::SAFE_FIX, &source, &unit(""));
            insta::allow_duplicates! {
                insta::assert_snapshot!(tester.reports(&source), @r#"
                1:1: warning[duplicate-import]: `static b.B.max` is imported more than once ("import static b.B.max;")
                2:1: warning[duplicate-import]: `static a.A.min` is imported more than once ("import static a.A.min;")
                3:1: warning[duplicate-import]: `static b.B.min` is imported more than once ("import static b.B.min;")
                "#);
            }
        }
    }

    #[test]
    fn keeps_one_name_imported_by_different_kinds_apart() {
        for source in [
            "import java.util.List;\nimport static java.util.List;\nclass A {}\n",
            "import java.util.*;\nimport static java.util.*;\nclass A {}\n",
            "import java.base;\nimport module java.base;\nclass A {}\n",
            "import java.util.Map;\nimport java.util.Map.*;\nclass A {}\n",
        ] {
            Tester::new(DuplicateImport::NAME).passes(source);
        }
    }

    #[test]
    fn deletes_only_a_repeat_that_shares_its_line() {
        let tester = Tester::new(DuplicateImport::NAME);
        tester.fixes(
            "import java.util.List;\nimport java.util.List; // keep\nclass A {}\n",
            "import java.util.List;\n// keep\nclass A {}\n",
        );
        tester.fixes(
            "import java.util.List;\n  import java.util.List;  import java.util.List;\nclass A {}\n",
            "import java.util.List;\nclass A {}\n",
        );
    }

    #[test]
    fn deleting_a_repeat_that_holds_a_comment_is_an_unsafe_fix() {
        Tester::new(DuplicateImport::NAME).fixes_only_unsafely(
            "import java.util.List;\nimport /* again */ java.util.List;\nclass A { List<String> all; }\n",
            "import java.util.List;\nclass A { List<String> all; }\n",
        );
    }

    #[test]
    fn reports_without_a_fix_when_a_repeat_follows_a_documentation_comment() {
        // Deleting the repeats would give the comment to the class.
        for repeats in ["", "import java.util.List;\n"] {
            Tester::new(DuplicateImport::NAME).reports_without_fix(&format!(
                "import java.util.List;\n/** @deprecated Old */\nimport java.util.List;\n\
                 {repeats}class A {{ List<String> all; }}\n"
            ));
        }
    }

    /// Lint `source` with this rule and `unused-import`.
    fn lint_with_unused_import(source: &str) -> Vec<LintDiagnostic> {
        lint_together(&[DuplicateImport::NAME, UnusedImport::NAME], source)
    }

    #[test]
    fn leaves_no_copy_of_an_unused_repeated_import_with_unused_import() {
        let source = "import java.util.List;\nimport java.util.Map;\nimport java.util.List;\n\
                      import java.util.Map;\nclass A { List<String> all; }\n";
        let diagnostics = lint_with_unused_import(source);
        let count = |rule| {
            diagnostics.iter().filter(|d| d.diagnostic().code.as_deref() == Some(rule)).count()
        };
        assert_eq!((count("duplicate-import"), count("unused-import")), (2, 2));
        let fixed = apply_safe_fixes(source, &diagnostics).unwrap();
        assert_eq!(fixed.code, "import java.util.List;\nclass A { List<String> all; }\n");
    }

    #[test]
    fn keeps_a_documentation_comment_off_the_class_with_unused_import() {
        // Each deletion alone would leave the comment before an import.
        let source = "import java.util.List;\n/** @deprecated Old */\nimport java.util.Map;\n\
                      import java.util.List;\nclass A { List<String> all; }\n";
        let fixed = apply_safe_fixes(source, &lint_with_unused_import(source)).unwrap();
        assert_eq!(
            fixed.code,
            "import java.util.List;\n/** @deprecated Old */\nimport java.util.Map;\n\
             class A { List<String> all; }\n"
        );
    }
}
