use robusta_allocator::Allocator;
use robusta_ast::AstKind;
use robusta_semantic::{NodeId, SemanticBuilder, Symbol, SymbolKind};

use crate::util::{build, parse_unit};

#[test]
fn flattens_modular_and_compact_compilation_units() {
    let allocator = Allocator::new();
    let sources = [
        "@Deprecated open module app.core {\
             requires transitive java.base;\
             exports app.api to app.client;\
             opens app.internal;\
             uses app.Service;\
             provides app.Service with app.ServiceImpl;\
         }",
        "import module java.base; void main() { IO.println(1); } class Helper {}",
    ];

    for source in sources {
        let semantic = build(&allocator, source);
        let nodes = semantic.nodes();

        assert_eq!(nodes.parent_id(NodeId::ROOT), NodeId::ROOT);
        assert!(
            nodes.iter_enumerated().skip(1).all(|(id, _)| nodes.parent_id(id).index() < id.index())
        );

        if source.starts_with('@') {
            let module_id = nodes
                .iter_enumerated()
                .find_map(|(id, node)| {
                    matches!(node.kind(), AstKind::ModuleDeclaration(_)).then_some(id)
                })
                .expect("module declaration");
            assert!(nodes.iter().any(|node| matches!(node.kind(), AstKind::RequiresDirective(_))));
            let package_directives: Vec<_> = nodes
                .iter_enumerated()
                .filter_map(|(id, node)| {
                    matches!(node.kind(), AstKind::PackageDirective(_)).then_some(id)
                })
                .collect();
            assert_eq!(package_directives.len(), 2);
            assert!(
                package_directives.iter().all(|&id| nodes.parent_id(id) == module_id),
                "exports and opens must collapse to sibling PackageDirective nodes"
            );
            assert!(nodes.iter().any(|node| matches!(node.kind(), AstKind::ProvidesDirective(_))));
        } else {
            assert!(
                nodes.iter().any(|node| matches!(node.kind(), AstKind::CompactCompilationUnit(_)))
            );
        }
    }
}

#[test]
fn only_a_single_type_or_static_import_binds() {
    let source = "package p.q; import a.*; import static a.B.*; import a.List; \
        import a.List; import static a.B.max; class C {}";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let imports = semantic
        .scoping()
        .symbols()
        .iter()
        .filter(|symbol| matches!(symbol.kind(), SymbolKind::Import(_)))
        .map(Symbol::name)
        .collect::<Vec<_>>();
    assert_eq!(imports, ["List", "List", "max"]);
    assert!(semantic.scoping().symbols().iter().all(|symbol| symbol.name() != "q"));
}

#[test]
fn the_root_accessor_hands_back_the_units_own_declarations() {
    let allocator = Allocator::new();
    let source = "package p; import java.util.List; class A {} class B {}";
    let parsed = parse_unit(&allocator, source);
    let semantic = SemanticBuilder::new().build(parsed).semantic;

    let unit = semantic.nodes().compilation_unit();
    assert!(std::ptr::eq(unit, parsed));
    assert!(unit.package().is_some_and(|package| package.name.dotted() == "p"));
    assert_eq!(unit.imports().len(), 1);
    assert_eq!(unit.types().len(), 2);
}

#[test]
fn the_unusual_unit_shapes_still_carry_their_imports_on_the_root() {
    // A modular or compact unit's imports belong to the unit itself (JLS §7.3).
    for source in [
        "import java.util.List; module m { requires java.base; }",
        "import java.util.List; void main() {}",
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let nodes = semantic.nodes();

        let unit = nodes.compilation_unit();
        assert!(unit.package().is_none());
        assert_eq!(unit.imports().len(), 1);
    }
}
