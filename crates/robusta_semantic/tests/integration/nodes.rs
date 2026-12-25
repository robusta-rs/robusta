use robusta_allocator::Allocator;
use robusta_ast::{AstKind, ClassMember, TypeDeclaration};
use robusta_ast_visit::Visit;
use robusta_semantic::{NodeId, ReferenceId, ScopeId, SemanticBuilder, SymbolId, SymbolKind};
use robusta_span::{GetSpan, Span};

use crate::util::{build, parse_unit, symbol};

#[test]
fn analysis_replaces_parser_ids_with_the_dense_table_index() {
    for source in [
        "package a; import java.util.List; class C { int f; void m() { return; } }",
        "import java.util.List; int f; void main() { return; }",
        "import java.util.List; open module m { requires transitive java.base; }",
    ] {
        let allocator = Allocator::new();
        let unit = parse_unit(&allocator, source);
        let parsed_form_id = unit.content.node_id();
        unit.set_node_id(NodeId::new(9));

        let semantic = SemanticBuilder::new().build(unit).semantic;
        let nodes = semantic.nodes();
        assert!(nodes.len() > 2, "{source}");
        for (id, node) in nodes.iter_enumerated() {
            assert_eq!(node.id(), id, "{source}: {}", node.kind().debug_name());
        }
        assert_eq!(unit.node_id(), NodeId::ROOT, "{source}");
        assert_ne!(parsed_form_id, NodeId::new(1), "{source}: the parser builds the form last");
        assert_eq!(unit.content.node_id(), NodeId::new(1), "{source}");
        assert_eq!(nodes.parent_id(unit.content.node_id()), NodeId::ROOT, "{source}");
        assert!(
            nodes.iter_enumerated().skip(1).all(|(id, _)| nodes.parent_id(id) < id),
            "{source}: a parent comes before its children"
        );
    }
}

#[test]
fn a_choice_reads_the_id_of_the_node_it_holds() {
    let source = "class C { void m() { return; } }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let unit = semantic.nodes().compilation_unit();

    let TypeDeclaration::Class(class) = &unit.types()[0] else {
        panic!("expected a class");
    };
    let ClassMember::Method(method) = &class.body.members[0] else {
        panic!("expected a method");
    };
    let statement = &method.body.as_ref().unwrap().statements[0];
    assert!(matches!(semantic.nodes().kind(statement.node_id()), AstKind::ReturnStatement(_)));
    assert!(matches!(
        semantic.nodes().kind(class.body.members[0].node_id()),
        AstKind::MethodDeclaration(_)
    ));
    assert!(matches!(
        semantic.nodes().kind(unit.types()[0].node_id()),
        AstKind::ClassDeclaration(_)
    ));

    statement.set_node_id(NodeId::new(0));
    assert_eq!(statement.node_id(), NodeId::new(0));
}

// Adapted from https://github.com/oxc-project/oxc/blob/7d2275e795c0353e3c5e7084155f17b2e4da067b/crates/oxc_semantic/tests/integration/node_ids.rs
#[test]
fn a_stored_node_keeps_its_identity() {
    let source = "class C { void m() { return; } }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let TypeDeclaration::Class(class) = &nodes.compilation_unit().types()[0] else {
        panic!("expected a class");
    };
    let ClassMember::Method(method) = &class.body.members[0] else {
        panic!("expected a method");
    };
    let body = method.body.as_ref().unwrap();
    let id = body.node_id();

    let node = nodes.get_node(id);
    assert_eq!(node.id(), id);
    assert_eq!(node.kind().span(), body.span);
    assert_eq!(node.scope_id(), method.scope_id());
    assert_eq!(nodes.parent_id(id), method.node_id());
    let AstKind::Block(stored) = node.kind() else { panic!("expected a block") };
    assert!(std::ptr::eq(stored, body));
}

#[test]
fn long_binary_chains_keep_preorder_and_parent_links() {
    let source = format!("class A {{ int n = 0{}; }}", " + 1".repeat(20_000));
    let allocator = Allocator::new();
    let semantic = build(&allocator, &source);
    let nodes = semantic.nodes();
    let binaries = nodes
        .iter_enumerated()
        .filter(|(_, node)| matches!(node.kind(), AstKind::BinaryExpression(_)))
        .collect::<Vec<_>>();
    assert_eq!(binaries.len(), 20_000);
    for pair in binaries.windows(2) {
        assert_eq!(nodes.parent_id(pair[1].0), pair[0].0);
    }
    let literals = nodes
        .iter_enumerated()
        .filter_map(|(id, node)| matches!(node.kind(), AstKind::IntLiteral(_)).then_some(id))
        .collect::<Vec<_>>();
    assert_eq!(literals.len(), 20_001);
    assert_eq!(nodes.parent_id(literals[0]), binaries[19_999].0);
    for (&literal, (parent, _)) in literals[1..].iter().zip(binaries.iter().rev()) {
        assert_eq!(nodes.parent_id(literal), *parent);
    }
}

#[test]
fn long_receiver_chains_keep_preorder_and_parent_links() {
    for (tail, repeat, links) in [
        (".f()", 20_000, 2),
        (".field", 20_000, 1),
        ("[0]", 20_000, 1),
        (".new A()", 20_000, 1),
        ("::f", 20_000, 1),
        (" instanceof A", 20_000, 1),
        (".f()[0].field.new A()::f", 4_000, 6),
    ] {
        let source = format!("class A {{ Object n = f(){}; }}", tail.repeat(repeat));
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let nodes = semantic.nodes();
        let chains = nodes
            .iter_enumerated()
            .filter(|(_, node)| {
                matches!(
                    node.kind(),
                    AstKind::FieldAccess(_)
                        | AstKind::MethodCall(_)
                        | AstKind::MethodMember(_)
                        | AstKind::QualifiedClassInstanceCreation(_)
                        | AstKind::ArrayAccess(_)
                        | AstKind::InstanceofExpression(_)
                        | AstKind::MethodReference(_)
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(chains.len(), repeat * links + 1, "{tail}");
        for pair in chains.windows(2) {
            assert_eq!(nodes.parent_id(pair[1].0), pair[0].0, "{tail}");
        }
    }
}

#[test]
fn long_dotted_names_keep_preorder_and_parent_links() {
    let dots = ".a".repeat(20_000);
    for (source, kind) in [
        (format!("package a{dots};"), "QualifiedName"),
        (format!("import a{dots};"), "QualifiedName"),
        (format!("@a{dots} class A {{}}"), "QualifiedTypeName"),
        (format!("class A {{ a{dots} f; }}"), "QualifiedClassType"),
        (format!("class A {{ Object f = a{dots}; }}"), "FieldAccess"),
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let nodes = semantic.nodes();
        let chain = nodes
            .iter_enumerated()
            .filter(|(_, node)| node.kind().debug_name() == kind)
            .collect::<Vec<_>>();
        assert_eq!(chain.len(), 20_000, "{kind}");
        for pair in chain.windows(2) {
            assert_eq!(nodes.parent_id(pair[1].0), pair[0].0, "{kind}");
        }
    }
}

#[test]
fn semantic_ids_leave_a_niche_for_option() {
    for (id_size, option_size) in [
        (std::mem::size_of::<NodeId>(), std::mem::size_of::<Option<NodeId>>()),
        (std::mem::size_of::<ScopeId>(), std::mem::size_of::<Option<ScopeId>>()),
        (std::mem::size_of::<SymbolId>(), std::mem::size_of::<Option<SymbolId>>()),
        (std::mem::size_of::<ReferenceId>(), std::mem::size_of::<Option<ReferenceId>>()),
    ] {
        assert_eq!(id_size, std::mem::size_of::<u32>());
        assert_eq!(option_size, id_size);
    }
}

#[test]
fn flattens_concrete_nodes_with_parent_links() {
    let allocator = Allocator::new();
    let source = "class Outer { void run() { if (ready) { call(10l, value -> value + 1); } ; } }";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let traversal: Vec<_> = nodes
        .iter_enumerated()
        .map(|(id, node)| (node.kind().debug_name(), nodes.parent_id(id).index()))
        .collect();
    assert_eq!(
        traversal,
        [
            ("CompilationUnit", 0),
            // The unit's form is its own node (JLS §19), so every top-level
            // declaration hangs off the ordinary unit rather than the root.
            ("OrdinaryCompilationUnit", 0),
            ("ClassDeclaration", 1),
            ("BindingIdentifier", 2),
            ("ClassBody", 2),
            ("MethodDeclaration", 4),
            ("VoidType", 5),
            ("BindingIdentifier", 5),
            ("FormalParameters", 5),
            ("Block", 5),
            ("IfStatement", 9),
            ("IdentifierReference", 10),
            ("Block", 10),
            ("ExpressionStatement", 12),
            ("MethodCall", 13),
            ("IdentifierReference", 14),
            ("IntLiteral", 14),
            ("LambdaExpression", 14),
            ("FormalParameters", 17),
            ("FormalParameter", 18),
            ("BindingIdentifier", 19),
            ("BinaryExpression", 17),
            ("IdentifierReference", 21),
            ("IntLiteral", 21),
            ("EmptyStatement", 9),
        ]
    );

    assert!(!nodes.is_empty());
    assert!(matches!(nodes.kind(NodeId::ROOT), AstKind::CompilationUnit(_)));
    assert_eq!(nodes.parent_id(NodeId::ROOT), NodeId::ROOT);

    let (lambda_id, _) = nodes
        .iter_enumerated()
        .find(|(_, node)| matches!(node.kind(), AstKind::LambdaExpression(_)))
        .expect("expected the lambda");
    let ancestor_kinds: Vec<_> = nodes.ancestor_kinds(lambda_id).collect();
    assert!(matches!(ancestor_kinds[0], AstKind::MethodCall(_)));
    assert!(matches!(ancestor_kinds.last(), Some(AstKind::CompilationUnit(_))));
}

#[test]
fn default_is_a_rule_or_case_without_a_label() {
    let allocator = Allocator::new();
    let source = "class A { void f(int x) { switch (x) { default -> g(); } \
        switch (x) { case 1: default: h(); } } }";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let children = nodes
        .iter_enumerated()
        .map(|(id, node)| (node.kind().debug_name(), nodes.parent_kind(id).debug_name()))
        .filter(|(_, parent)| matches!(*parent, "SwitchRule" | "SwitchCase"))
        .collect::<Vec<_>>();
    assert_eq!(
        children,
        [
            ("MethodCall", "SwitchRule"),
            ("CaseLabel", "SwitchCase"),
            ("ExpressionStatement", "SwitchCase"),
        ]
    );
}

#[test]
fn switch_cases_are_children_of_their_switch_in_source_order() {
    let allocator = Allocator::new();
    let source = "class A { int f(int x) { switch (x) { case 1 -> g(); default -> h(); } \
        switch (x) { case 1: int y; default: } \
        int z = switch (x) { case 1 -> 1; default -> 2; }; \
        return switch (x) { case 1: yield 1; default: yield 2; }; } }";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let cases = nodes
        .iter_enumerated()
        .filter(|(_, node)| matches!(node.kind(), AstKind::SwitchRule(_) | AstKind::SwitchCase(_)))
        .map(|(id, node)| {
            (node.kind().span().source_text(source), nodes.parent_kind(id).debug_name())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        cases,
        [
            ("case 1 -> g();", "SwitchStatement"),
            ("default -> h();", "SwitchStatement"),
            ("case 1: int y;", "SwitchStatement"),
            ("default:", "SwitchStatement"),
            ("case 1 -> 1;", "SwitchExpression"),
            ("default -> 2;", "SwitchExpression"),
            ("case 1: yield 1;", "SwitchExpression"),
            ("default: yield 2;", "SwitchExpression"),
        ]
    );

    let scoping = semantic.scoping();
    let (_, local) = symbol(scoping, SymbolKind::LocalVariable, "y");
    let owner = scoping.scope(local.scope_id()).owner_node_id();
    assert!(matches!(nodes.kind(owner), AstKind::SwitchStatement(_)));
}

#[test]
fn annotation_arguments_are_children_of_their_annotation_in_source_order() {
    let allocator = Allocator::new();
    let source = "@A(x = 1, y = @B({2, @C(3)})) @D(4) @E() @F class G {}";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let arguments = nodes
        .iter_enumerated()
        .filter(|(id, node)| {
            matches!(nodes.parent_kind(*id), AstKind::Annotation(_))
                && !matches!(
                    node.kind(),
                    AstKind::IdentifierReference(_) | AstKind::QualifiedTypeName(_)
                )
        })
        .map(|(id, node)| {
            let AstKind::Annotation(annotation) = nodes.parent_kind(id) else { unreachable!() };
            (annotation.name.span().source_text(source), node.kind().span().source_text(source))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        arguments,
        [("A", "x = 1"), ("A", "y = @B({2, @C(3)})"), ("B", "{2, @C(3)}"), ("C", "3"), ("D", "4"),]
    );
}

#[test]
fn for_expression_lists_are_children_of_their_for_in_source_order() {
    let allocator = Allocator::new();
    let source = "class A { void f(int i, int j) { for (i = 0, j = 1; i < j; i++, j--) g(); \
        for (int k = 0; ; j++) break; for (i = 0; ; ) break; for (;;) break; } }";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let lists = nodes
        .iter_enumerated()
        .filter(|(_, node)| matches!(node.kind(), AstKind::StatementExpressionList(_)))
        .map(|(id, node)| {
            (node.kind().span().source_text(source), nodes.parent_kind(id).debug_name())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        lists,
        [
            ("i = 0, j = 1", "ForStatement"),
            ("i++, j--", "ForStatement"),
            ("j++", "ForStatement"),
            ("i = 0", "ForStatement"),
        ]
    );

    let expressions = nodes
        .iter_enumerated()
        .filter(|(id, _)| matches!(nodes.parent_kind(*id), AstKind::StatementExpressionList(_)))
        .map(|(_, node)| node.kind().span().source_text(source))
        .collect::<Vec<_>>();
    assert_eq!(expressions, ["i = 0", "j = 1", "i++", "j--", "j++", "i = 0"]);

    let (first_for, _) = nodes
        .iter_enumerated()
        .find(|(_, node)| matches!(node.kind(), AstKind::ForStatement(_)))
        .expect("the first for");
    let children = nodes
        .iter_enumerated()
        .filter(|(id, _)| *id != NodeId::ROOT && nodes.parent_id(*id) == first_for)
        .map(|(_, node)| node.kind().debug_name())
        .collect::<Vec<_>>();
    assert_eq!(
        children,
        [
            "StatementExpressionList",
            "BinaryExpression",
            "StatementExpressionList",
            "ExpressionStatement"
        ]
    );
}

#[test]
fn analysis_records_the_nodes_the_generated_walk_visits() {
    #[derive(Default)]
    struct Walked(Vec<&'static str>);

    impl Visit<'_> for Walked {
        fn enter_node(&mut self, kind: AstKind<'_>) {
            self.0.push(kind.debug_name());
        }
    }

    let allocator = Allocator::new();
    let source = r"
        import a.B;
        @A class C<@A T extends D> extends E implements F permits G {
            @A <U> int[] m(C this, @A int p[], @A int @A ... q)[] throws H {
                @A int a[] = { 1 };
                for (@A int i[] : a) {}
                try (@A var r = s) {} catch (@A J | K e) {}
                if (o instanceof @A L l) {}
                Runnable f = (@A int x[], @A int @A ... y) -> {};
            }
        }
        @A interface I<T> extends J permits K {}
        @A enum N implements O { @A P(1) {} }
        @A record R<T>(@A int c, @A int @A ... d) implements S { @A R {} }
        @A @interface V { @A int[] w()[] default {}; }
    ";
    let semantic = build(&allocator, source);

    let mut walked = Walked::default();
    walked.visit_compilation_unit(semantic.nodes().compilation_unit());
    let recorded = semantic.nodes().iter().map(|node| node.kind().debug_name()).collect::<Vec<_>>();
    assert_eq!(recorded, walked.0);
}

#[test]
fn named_type_declarations_expose_one_common_ast_view() {
    let allocator = Allocator::new();
    let source = "class C {} interface I {} enum E {} record R() {} @interface A {}";
    let semantic = build(&allocator, source);

    let declarations: Vec<_> =
        semantic.nodes().iter().filter_map(|node| node.kind().as_type_declaration_kind()).collect();
    assert_eq!(
        declarations.iter().map(|declaration| declaration.name().name).collect::<Vec<_>>(),
        ["C", "I", "E", "R", "A"]
    );
    assert!(declarations.into_iter().all(|declaration| declaration.modifiers().is_empty()));
}

#[test]
fn flattened_nodes_follow_source_order() {
    // Families whose fields cannot be in source order: `ArrayType` dimensions
    // follow its element type, `ConstructorInvocation` type arguments its qualifier.
    for source in [
        "class C { char @Nullable [] grid; String @A [] @B [] table; }",
        "@interface A { int value() @A []; }",
        "class C { C(Outer outer) { outer.<String>super(1); } }",
        "class C { C() { <String>this(1); } C(int n) {} }",
        "class C { void run() { new Outer().new Inner<String>(1) {}; } }",
        "class C<T extends @A Object> { <U> U pick(java.util.List<? extends @A U> in) { \
             return in.get(0).<U>cast(); } }",
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let nodes = semantic.nodes();

        let mut previous = None::<(AstKind<'_>, Span)>;
        for node in nodes.iter() {
            let span = node.kind().span();
            if let Some((previous_kind, previous_span)) = previous {
                assert!(
                    span.start >= previous_span.start,
                    "{source}: {:?} at {}..{} is visited after {:?} at {}..{}",
                    node.kind(),
                    span.start,
                    span.end,
                    previous_kind,
                    previous_span.start,
                    previous_span.end
                );
            }
            previous = Some((node.kind(), span));
        }
    }
}
