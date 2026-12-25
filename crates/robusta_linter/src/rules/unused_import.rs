use robusta_ast::{AstKind, ImportDeclaration, ImportKind};
use robusta_diagnostics::RobustaDiagnostic;
use robusta_macros::declare_robusta_lint;
use robusta_semantic::{AstNode, ReferenceKind, Symbol};
use robusta_span::{ContentEq, Span};

use crate::utils::delete_import;
use crate::{LintContext, Rule};

fn unused_import_diagnostic(name: &str, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::warn(format!("imported name `{name}` is never used"))
        .with_help("Remove the unused import.")
        .with_label(span)
}

#[derive(Debug, Default, Clone)]
pub struct UnusedImport;

declare_robusta_lint!(
    /// Reports a single type or single static import whose imported simple name
    /// is referenced nowhere in the compilation unit and offers a deletion,
    /// unsafe where the import holds a comment.
    ///
    /// A name used only in Javadoc, the documentation comment of a declaration
    /// (`{@link C}`, `@see`, `@throws`, …), counts as used, so its import is
    /// neither reported nor removed. On-demand and module imports need
    /// class-path or module-graph resolution to decide, so this file-local rule
    /// deliberately leaves them alone.
    UnusedImport,
    correctness,
    safe_fix_or_unsafe_fix,
    short_description = "Reports single imports whose imported name is never referenced.",
);

impl Rule for UnusedImport {
    fn run(&self, node: &AstNode<'_>, context: &mut LintContext<'_, '_, '_>) {
        let AstKind::ImportDeclaration(import) = node.kind() else {
            return;
        };
        // On-demand and module imports depend on class-path/module resolution.
        if !matches!(import.kind, ImportKind::SingleType | ImportKind::SingleStatic) {
            return;
        }

        let Some(symbol_id) = import.local.as_ref().and_then(|local| local.symbol_id.get()) else {
            return;
        };
        let scoping = context.scoping();
        let symbol = scoping.symbol(symbol_id);
        if scoping.symbol_is_referenced(symbol_id)
            || shares_import_reference(context, import, symbol)
        {
            return;
        }
        let (name, name_span) = (symbol.name(), symbol.name_span());
        // Until Java 10, the `var` of a local variable could name the import.
        if name == "var"
            && context.nodes().iter().any(|node| matches!(node.kind(), AstKind::VarType(_)))
        {
            return;
        }

        // A Javadoc reference is a real use; deleting the import would break the
        // documentation reference, so the deletion would not be meaning-preserving.
        if context.javadocs().mentions(name) {
            return;
        }

        let fix = delete_import(context, import.span);
        context.diagnostic_with_fix(unused_import_diagnostic(name, name_span), |_| fix);
    }
}

fn shares_import_reference(
    context: &LintContext<'_, '_, '_>,
    import: &ImportDeclaration<'_>,
    symbol: &Symbol<'_>,
) -> bool {
    let scoping = context.scoping();
    let mut imports = scoping.symbols_for_name(symbol.scope_id(), symbol.ident()).filter_map(
        |(symbol_id, symbol)| match context.nodes().kind(symbol.declaration_node_id()) {
            AstKind::ImportDeclaration(other) => Some((symbol_id, other)),
            _ => None,
        },
    );
    // A repeat of a used import is a `duplicate-import` finding. Static imports
    // can supply overloads, fields, or types (JLS §7.5.3), so without a class
    // path, retain every distinct import that could supply a use.
    imports.any(|(symbol_id, other)| {
        if import.content_eq(other) {
            scoping.symbol_is_referenced(symbol_id)
        } else {
            scoping.references_for_symbol(symbol_id).any(|reference| {
                import.kind == ImportKind::SingleStatic || reference.kind() != ReferenceKind::Method
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::Tester;

    #[test]
    fn escaped_imports_and_uses_share_the_same_name() {
        for source in [
            r"import java.ut\u0069l.L\u0069st; class A { List field; }",
            r"import java.util.List; class A { L\u0069st field; }",
            r"import static java.lang.Math.m\u0061x; class A { int f() { return max(1, 2); } }",
        ] {
            Tester::new(UnusedImport::NAME).passes(source);
        }
    }

    #[test]
    fn keeps_an_import_that_var_may_name() {
        let tester = Tester::new(UnusedImport::NAME);
        tester.passes("import p.var; class A { void f() { var a = null; } }");
        tester.fixes("import p.var;\nclass A { int var; }\n", "class A { int var; }\n");
    }

    #[test]
    fn keeps_an_import_that_the_type_of_a_local_variable_named_yield_uses() {
        Tester::new(UnusedImport::NAME)
            .passes("import p.yield; class A { void f() { yield a = null; } }");
    }

    #[test]
    fn reports_unused_type_and_static_imports() {
        let report = Tester::new(UnusedImport::NAME).reports(
            "import java.util.List; import static java.util.Collections.emptyList; class A {}",
        );
        insta::assert_snapshot!(report, @r#"
        1:18: warning[unused-import]: imported name `List` is never used ("List")
        1:60: warning[unused-import]: imported name `emptyList` is never used ("emptyList")
        "#);
    }

    #[test]
    fn deletes_an_unused_single_type_import() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;
import java.util.Map;

class Names {
    List<String> all;
}
",
            "import java.util.List;

class Names {
    List<String> all;
}
",
        );
    }

    #[test]
    fn accepts_referenced_imports_and_conservative_import_forms() {
        Tester::new(UnusedImport::NAME).passes(
            "import java.util.List; import static java.util.Collections.emptyList; \
             import java.time.*; import static java.lang.Math.*; \
             class A { List<String> values = emptyList(); }",
        );
    }

    #[test]
    fn keeps_static_imports_that_share_a_used_name() {
        for (first, second) in [("ByteBuffer", "CharBuffer"), ("CharBuffer", "ByteBuffer")] {
            let source = format!(
                "import static java.nio.{first}.wrap;\n\
                 import static java.nio.{second}.wrap;\n\
                 class A {{ int f() {{ return wrap(new byte[] {{1}}).get() \
                 + wrap(new char[] {{'a'}}).get(); }} }}\n"
            );
            Tester::new(UnusedImport::NAME).passes(&source);
        }
    }

    #[test]
    fn keeps_type_and_static_imports_in_their_possible_namespaces() {
        for imports in [
            "import java.util.List;\nimport static example.Names.List;\n",
            "import static example.Names.List;\nimport java.util.List;\n",
        ] {
            for body in [
                "class A { List<String> values; Object f() { return List(); } }\n",
                "class A { List<String> values; }\n",
            ] {
                Tester::new(UnusedImport::NAME).passes(&format!("{imports}{body}"));
            }
            Tester::new(UnusedImport::NAME).fixes(
                &format!("{imports}class A {{ Object f() {{ return List(); }} }}\n"),
                "import static example.Names.List;\nclass A { Object f() { return List(); } }\n",
            );
        }
    }

    #[test]
    fn removes_shared_static_names_without_an_import_use() {
        for body in [
            "class A {}\n",
            "class A { int wrap; int f() { return wrap; } }\n",
            "class A { void wrap() {} void f() { wrap(); } }\n",
            "class A { Object f() { return java.nio.ByteBuffer.wrap(new byte[] {}); } }\n",
        ] {
            let source = format!(
                "import static java.nio.ByteBuffer.wrap;\n\
                 import static java.nio.CharBuffer.wrap;\n{body}"
            );
            let tester = Tester::new(UnusedImport::NAME);
            assert_eq!(tester.reports(&source).matches("is never used").count(), 2);
            tester.fixes(&source, body);
        }
    }

    #[test]
    fn leaves_repeats_of_used_imports_to_duplicate_import() {
        let body = "class A { Object f() { return wrap(new byte[] {}); } }\n";
        for second in ["", "import static java.nio.CharBuffer.wrap;\n"] {
            Tester::new(UnusedImport::NAME).passes(&format!(
                "import static java.nio.ByteBuffer.wrap;\n{second}\
                 import static java.nio.ByteBuffer.wrap;\n{body}"
            ));
        }
        Tester::new(UnusedImport::NAME)
            .passes("import java.util.List;\nimport java.util.List;\nclass A { List<?> l; }\n");
    }

    #[test]
    fn reports_every_copy_of_an_unused_repeated_import() {
        Tester::new(UnusedImport::NAME)
            .fixes("import java.util.Map;\nimport java.util.Map;\nclass A {}\n", "class A {}\n");
    }

    #[test]
    fn receiver_parameter_types_and_annotations_count_as_import_uses() {
        Tester::new(UnusedImport::NAME).passes(
            "import example.Owner; import example.Receiver; \
             class A { class Inner { Inner(@Receiver Owner Owner.this) {} } }",
        );
    }

    #[test]
    fn uses_before_a_local_type_of_the_same_name_count_as_import_uses() {
        Tester::new(UnusedImport::NAME).passes(
            "import java.util.ArrayList;\n\
             class A { void m() { ArrayList<String> a = new ArrayList<>(); class ArrayList {} } }\n",
        );
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.ArrayList;\nclass A { void m() { class ArrayList {} new ArrayList(); } }\n",
            "class A { void m() { class ArrayList {} new ArrayList(); } }\n",
        );
    }

    #[test]
    fn header_uses_beside_a_member_type_of_the_same_name_count_as_import_uses() {
        for source in [
            "import java.util.List;\nabstract class A implements List<String> { class List {} }\n",
            "import java.io.Serializable;\ninterface A extends Serializable { class Serializable {} }\n",
            "import java.io.Serializable;\nrecord A() implements Serializable { class Serializable {} }\n",
            "import java.io.Serializable;\nenum A implements Serializable { X; class Serializable {} }\n",
        ] {
            Tester::new(UnusedImport::NAME).passes(source);
        }
        // A record's members are in scope in its header.
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\nrecord A(List value) { class List {} }\n",
            "record A(List value) { class List {} }\n",
        );
    }

    #[test]
    fn a_pattern_variable_out_of_scope_does_not_hide_an_import_use() {
        Tester::new(UnusedImport::NAME).passes(
            "import static p.Q.s; class G { void f(Object o, boolean c) { \
             if (!(o instanceof String s)) { while (c) {} } System.out.println(s); } }",
        );
    }

    #[test]
    fn a_pattern_variable_that_may_be_in_scope_does_not_hide_an_import_use() {
        // Whether the `switch` can complete normally depends on whether
        // `Integer.MAX_VALUE` is a constant, which the file does not show.
        Tester::new(UnusedImport::NAME).passes(
            "import static java.io.File.separator; class A { String f(Object o, int n) { \
             if (!(o instanceof String separator)) \
             switch (n) { case Integer.MAX_VALUE -> throw new AssertionError(); } \
             return separator; } }",
        );
    }

    #[test]
    fn type_parameters_do_not_count_as_import_uses() {
        let report =
            Tester::new(UnusedImport::NAME).reports("import example.T; class A<T> { T value; }");
        assert!(report.contains("imported name `T` is never used"));
    }

    #[test]
    fn honors_line_suppressions() {
        Tester::new(UnusedImport::NAME)
            .passes("import java.util.List; // robusta-disable-line\nclass A {}");
    }

    #[test]
    fn reports_imports_beside_comments_that_suppress_nothing() {
        for source in [
            "// robusta-disable unused-import\nimport java.util.List;\nimport java.util.Map;\n\
             // robusta-enable unused-import\nclass A {}",
            "import java.util.List; // robusta-disable-next-line unused-import\n\
             import java.util.Map;\nclass A {}",
            "/* robusta-disable-next-line */ import java.util.List;\nimport java.util.Map;\n\
             class A {}",
        ] {
            let report = Tester::new(UnusedImport::NAME).reports(source);
            for name in ["List", "Map"] {
                assert!(
                    report.contains(&format!("imported name `{name}` is never used")),
                    "{report}"
                );
            }
        }
    }

    // --- Javadoc references keep the import ------------------------------

    #[test]
    fn javadoc_reference_keeps_the_import() {
        for source in [
            "import java.util.List;\n/** A {@link List} of things. */\nclass A {}",
            "import java.util.List;\n/** A List in prose. */\nclass A {}",
            "import java.util.List;\n/** @see List */\nclass A {}",
            "import java.io.IOException;\n/** @throws IOException on failure */\nclass A {}",
        ] {
            Tester::new(UnusedImport::NAME).passes(source);
        }
    }

    #[test]
    fn javadoc_preserves_written_and_cooked_ignorable_import_names() {
        for spelling in ["Li\u{200c}st", r"Li\u200Cst"] {
            for reference in [spelling, "List", "Li\u{200c}st", "Lis\u{200c}t"] {
                let source = format!(
                    "import java.util.{spelling};\n/** {{@link {reference}}} */\nclass A {{}}"
                );
                Tester::new(UnusedImport::NAME).passes(&source);
            }
        }
    }

    #[test]
    fn javadoc_reads_a_supplementary_ignorable_character_as_part_of_the_name() {
        for spelling in ["Li\u{e0001}st", r"Li\uDB40\uDC01st"] {
            for reference in ["Li\u{e0001}st", r"Li\uDB40\uDC01st", "Li\u{200c}\u{e0001}st"] {
                Tester::new(UnusedImport::NAME).passes(&format!(
                    "import java.util.{spelling};\n/** {{@link {reference}}} */\nclass A {{}}"
                ));
            }
            for reference in ["List", "Li\u{1d173}st"] {
                let documentation = format!("/** {{@link {reference}}} */\nclass A {{}}\n");
                Tester::new(UnusedImport::NAME).fixes(
                    &format!("import java.util.{spelling};\n{documentation}"),
                    &documentation,
                );
            }
        }
    }

    #[test]
    fn escaped_javadoc_reference_keeps_the_import() {
        for documentation in [
            r"/** {@link M\u0061p} */",
            r"/** {@link M\uuu0061p} */",
            r"/** @see M\u0061p */",
            r"/// [M\u0061p]",
            r"/// @see M\u0061p",
            r"\u002f** {@link Map} */",
            r"/** {@link Map} *\u002f",
            r"\u002f// [Map]",
            "/// See\n\\u002f// [Map]",
        ] {
            Tester::new(UnusedImport::NAME)
                .passes(&format!("import java.util.Map;\n{documentation}\nclass A {{}}"));
        }
    }

    #[test]
    fn escaped_javadoc_text_naming_another_name_is_not_a_use() {
        // `Maps` is another name, and `\\u` begins no escape.
        for documentation in
            [r"/** {@link M\u0061ps} */", r"/** {@link \\u004dap} */", r"\u002f** {@link Maps} */"]
        {
            Tester::new(UnusedImport::NAME).fixes(
                &format!("import java.util.Map;\n{documentation}\nclass A {{}}\n"),
                &format!("{documentation}\nclass A {{}}\n"),
            );
        }
    }

    #[test]
    fn markdown_javadoc_reference_keeps_the_import() {
        for source in [
            "import java.util.List;\n/// A [List] of things.\nclass A {}",
            "import java.util.List;\n/// A document split across lines.\n/// @see List\nclass A {}",
            "import java.io.IOException;\n/// @throws IOException on failure\nclass A {}",
            "import java.util.List;\n//// A [List] of things.\nclass A {}",
        ] {
            Tester::new(UnusedImport::NAME).passes(source);
        }
    }

    #[test]
    fn javadoc_after_code_keeps_the_import() {
        for source in [
            "import java.util.Map;\nclass A { int x; /** See {@link Map}. */ int y; }",
            "import java.util.Map;\nclass A { int x; /// See [Map].\n/// More.\nint y; }",
        ] {
            Tester::new(UnusedImport::NAME).passes(source);
        }
    }

    #[test]
    fn documentation_comment_that_documents_no_declaration_is_not_a_use() {
        for source in [
            "import java.util.Map;\nclass A { int f() { /** See {@link Map}. */ return 0; } }\n",
            "import java.util.Map;\nclass A { int f() { /// See [Map].\nreturn 0; } }\n",
            "import java.util.Map;\nclass A { /// See [Map].\n}\n",
            "import java.util.Map;\n/** See {@link Map}. */\n/** Documentation. */\nclass A {}\n",
            "import java.util.Map;\n/// See [Map].\n\n/// Documentation.\nclass A {}\n",
        ] {
            let fixed = source.strip_prefix("import java.util.Map;\n").expect("import");
            Tester::new(UnusedImport::NAME).fixes(source, fixed);
        }
    }

    #[test]
    fn separate_javadocs_keep_multiple_imports() {
        Tester::new(UnusedImport::NAME).passes(
            "import java.util.List;\nimport java.util.Map;\n\
             /** A List value. */\nclass A {}\n/** @see Map */\nclass B {}",
        );
    }

    #[test]
    fn javadoc_substring_does_not_count_as_a_use() {
        // `Lists` must not mask an unused `List` import.
        let report = Tester::new(UnusedImport::NAME)
            .reports("import java.util.List;\n/** See Lists elsewhere. */\nclass A {}");
        assert!(report.contains("imported name `List` is never used"));
    }

    #[test]
    fn non_javadoc_block_comment_does_not_count_as_a_use() {
        // A plain `/* ... */` comment is not a documentation comment.
        let report = Tester::new(UnusedImport::NAME)
            .reports("import java.util.List;\n/* uses List */\nclass A {}");
        assert!(report.contains("imported name `List` is never used"));
    }

    #[test]
    fn line_comment_does_not_count_as_a_use() {
        let report = Tester::new(UnusedImport::NAME)
            .reports("import java.util.List;\n// uses List\nclass A {}");
        assert!(report.contains("imported name `List` is never used"));
    }

    // --- Safe deletion --------------------------------------------------

    #[test]
    fn safe_deletes_a_single_unused_import_line() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\nimport java.util.Map;\nclass A { Map<?, ?> m; }\n",
            "import java.util.Map;\nclass A { Map<?, ?> m; }\n",
        );
    }

    #[test]
    fn safe_deletes_an_unused_static_import_line() {
        Tester::new(UnusedImport::NAME)
            .fixes("import static java.util.Collections.emptyList;\nclass A {}\n", "class A {}\n");
    }

    #[test]
    fn safe_deletes_multiple_unused_imports_independently() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\nimport java.util.Map;\nimport java.util.Set;\n\
             class A { Map<?, ?> m; }\n",
            "import java.util.Map;\nclass A { Map<?, ?> m; }\n",
        );
    }

    #[test]
    fn safe_preserves_indentation_of_surrounding_lines() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\n    import java.util.Map;\nclass A { Map<?, ?> m; }\n",
            "    import java.util.Map;\nclass A { Map<?, ?> m; }\n",
        );
    }

    /// A form feed is Java horizontal whitespace (JLS §3.6), so it indents an
    /// import exactly as a space or tab does and must not cost the import its
    /// fix.
    #[test]
    fn safe_deletes_an_import_indented_with_a_form_feed() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\n\u{000c}import java.util.Map;\nclass A { List<String> l; }\n",
            "import java.util.List;\nclass A { List<String> l; }\n",
        );
    }

    #[test]
    fn safe_preserves_crlf_line_endings() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\r\nimport java.util.Map;\r\nclass A { Map<?, ?> m; }\r\n",
            "import java.util.Map;\r\nclass A { Map<?, ?> m; }\r\n",
        );
    }

    #[test]
    fn safe_deletes_a_final_import_without_a_trailing_newline() {
        Tester::new(UnusedImport::NAME).fixes("import java.util.List;", "");
    }

    #[test]
    fn deletes_only_an_import_that_shares_its_line() {
        let tester = Tester::new(UnusedImport::NAME);
        tester.fixes(
            "import java.util.List; import java.util.Map; class A { Map m; }",
            "import java.util.Map; class A { Map m; }",
        );
        tester.fixes(
            "import java.util.Map; import java.util.List; class A { Map m; }",
            "import java.util.Map; class A { Map m; }",
        );
        tester.fixes("import java.util.List; // keep\nclass A {}\n", "// keep\nclass A {}\n");
    }

    #[test]
    fn deletes_the_lines_of_an_import_written_across_them() {
        Tester::new(UnusedImport::NAME).fixes(
            "import java.util.List;\r\n  import java.util\r\n    .Map;\r\nclass A { List<?> l; }",
            "import java.util.List;\r\nclass A { List<?> l; }",
        );
    }

    // --- A deletion that would delete or move a comment -----------------

    #[test]
    fn deleting_an_import_that_holds_a_comment_is_an_unsafe_fix() {
        Tester::new(UnusedImport::NAME)
            .fixes_only_unsafely("import /* keep */ java.util.List;\nclass A {}\n", "class A {}\n");
    }

    #[test]
    fn import_after_a_documentation_comment_reports_without_a_fix() {
        // Deleting it would give the comment to the next declaration.
        let tester = Tester::new(UnusedImport::NAME);
        tester.reports_without_fix("/** @deprecated Old */\nimport java.util.Map;\nclass A {}\n");
        tester.reports_without_fix("/// Old.\n// Note.\nimport java.util.Map;\nclass A {}\n");
        tester.reports_without_fix("/**/\nimport java.util.Map;\nclass A {}\n");
        tester.reports_without_fix("/\\u002a*/\nimport java.util.Map;\nclass A {}\n");
        tester.fixes_only(
            FixKind::SAFE_FIX,
            "import java.util.List;\n/** @deprecated Old */\nimport java.util.Map;\n\
             import java.util.Set;\nclass A {}\n",
            "/** @deprecated Old */\nimport java.util.Map;\nclass A {}\n",
        );
        tester.fixes(
            "/* Note. */\nimport java.util.Map;\n/** Documentation. */\nclass A {}\n",
            "/* Note. */\n/** Documentation. */\nclass A {}\n",
        );
    }

    #[test]
    fn on_demand_and_module_imports_are_left_alone() {
        Tester::new(UnusedImport::NAME).passes(
            "import java.util.*;\nimport static java.lang.Math.*;\nimport module java.base;\n\
             class A {}\n",
        );
    }

    #[test]
    fn safe_fix_is_not_applied_below_the_safe_tier() {
        // Nothing lower than safe exists, but the deletion must never be gated up.
        Tester::new(UnusedImport::NAME).fixes_to_fixpoint(
            FixKind::SAFE_FIX,
            "import java.util.List;\nimport java.util.Map;\nclass A { Map<?, ?> m; }\n",
            "import java.util.Map;\nclass A { Map<?, ?> m; }\n",
        );
    }
}
