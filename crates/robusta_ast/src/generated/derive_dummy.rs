// Auto-generated code, DO NOT EDIT DIRECTLY!
// To edit this generated file you have to edit `tasks/ast_tools/src/derives/dummy.rs`.

use robusta_allocator::{Allocator, Dummy};

use crate::ast::java::declarations::*;
use crate::ast::java::expressions::*;
use crate::ast::java::names::*;
use crate::ast::java::statements::*;
use crate::ast::java::types::*;
use crate::ast::literal::*;

impl<'a> Dummy<'a> for CompilationUnit<'a> {
    /// Create a dummy [`CompilationUnit`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            source_text: Dummy::dummy(allocator),
            comments: Dummy::dummy(allocator),
            content: Dummy::dummy(allocator),
            scope_id: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for CompilationUnitContent<'a> {
    /// Create a dummy [`CompilationUnitContent`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Ordinary(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for OrdinaryCompilationUnit<'a> {
    /// Create a dummy [`OrdinaryCompilationUnit`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            package: Dummy::dummy(allocator),
            imports: Dummy::dummy(allocator),
            types: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for CompactCompilationUnit<'a> {
    /// Create a dummy [`CompactCompilationUnit`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            imports: Dummy::dummy(allocator),
            members: Dummy::dummy(allocator),
            scope_id: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for ModuleDeclaration<'a> {
    /// Create a dummy [`ModuleDeclaration`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            annotations: Dummy::dummy(allocator),
            is_open: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
            directives: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for ModuleDirective<'a> {
    /// Create a dummy [`ModuleDirective`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Requires(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for RequiresDirective<'a> {
    /// Create a dummy [`RequiresDirective`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            modifiers: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for TypeDeclaration<'a> {
    /// Create a dummy [`TypeDeclaration`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Empty(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for LocalTypeDeclaration<'a> {
    /// Create a dummy [`LocalTypeDeclaration`].
    ///
    /// Has cost of making 1 allocation (168 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Enum(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for EnumDeclaration<'a> {
    /// Create a dummy [`EnumDeclaration`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            modifiers: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
            interfaces: Dummy::dummy(allocator),
            body: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for EnumBody<'a> {
    /// Create a dummy [`EnumBody`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            constants: Dummy::dummy(allocator),
            has_body_semicolon: Dummy::dummy(allocator),
            members: Dummy::dummy(allocator),
            scope_id: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for RecordComponent<'a> {
    /// Create a dummy [`RecordComponent`].
    ///
    /// Has cost of making 1 allocation (40 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            modifiers: Dummy::dummy(allocator),
            ty: Dummy::dummy(allocator),
            varargs: Dummy::dummy(allocator),
            varargs_annotations: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for ClassMember<'a> {
    /// Create a dummy [`ClassMember`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Empty(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for InterfaceMember<'a> {
    /// Create a dummy [`InterfaceMember`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Empty(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for FormalParameters<'a> {
    /// Create a dummy [`FormalParameters`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            receiver: Dummy::dummy(allocator),
            items: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for FormalParameter<'a> {
    /// Create a dummy [`FormalParameter`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            modifiers: Dummy::dummy(allocator),
            ty: Dummy::dummy(allocator),
            varargs: Dummy::dummy(allocator),
            varargs_annotations: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
            dims: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for Statement<'a> {
    /// Create a dummy [`Statement`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Empty(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for EmptyStatement {
    /// Create a dummy [`EmptyStatement`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self { node_id: Dummy::dummy(allocator), span: Dummy::dummy(allocator) }
    }
}

impl<'a> Dummy<'a> for SwitchLabel<'a> {
    /// Create a dummy [`SwitchLabel`].
    ///
    /// Has cost of making 1 allocation (40 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Case(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for CaseLabel<'a> {
    /// Create a dummy [`CaseLabel`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            constants: Dummy::dummy(allocator),
            has_default: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for Resource<'a> {
    /// Create a dummy [`Resource`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Identifier(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for Expression<'a> {
    /// Create a dummy [`Expression`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::NullLiteral(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for Pattern<'a> {
    /// Create a dummy [`Pattern`].
    ///
    /// Has cost of making 2 allocations (96 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::RecordPattern(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for RecordPattern<'a> {
    /// Create a dummy [`RecordPattern`].
    ///
    /// Has cost of making 1 allocation (40 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            ty: Dummy::dummy(allocator),
            components: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for AssignmentTarget<'a> {
    /// Create a dummy [`AssignmentTarget`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Identifier(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for VariableType<'a> {
    /// Create a dummy [`VariableType`].
    ///
    /// Has cost of making 1 allocation (12 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Var(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for VarType {
    /// Create a dummy [`VarType`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self { node_id: Dummy::dummy(allocator), span: Dummy::dummy(allocator) }
    }
}

impl<'a> Dummy<'a> for Type<'a> {
    /// Create a dummy [`Type`].
    ///
    /// Has cost of making 1 allocation (40 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Primitive(Dummy::dummy(allocator))
    }
}

impl<'a> Dummy<'a> for PrimitiveType<'a> {
    /// Create a dummy [`PrimitiveType`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            annotations: Dummy::dummy(allocator),
            kind: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for PrimitiveTypeKind {
    /// Create a dummy [`PrimitiveTypeKind`].
    ///
    /// Does not allocate any data into arena.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn dummy(_allocator: &'a Allocator) -> Self {
        Self::Boolean
    }
}

impl<'a> Dummy<'a> for NullLiteral {
    /// Create a dummy [`NullLiteral`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self { node_id: Dummy::dummy(allocator), span: Dummy::dummy(allocator) }
    }
}

impl<'a> Dummy<'a> for IdentifierName<'a> {
    /// Create a dummy [`IdentifierName`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for IdentifierReference<'a> {
    /// Create a dummy [`IdentifierReference`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
            reference_id: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for BindingIdentifier<'a> {
    /// Create a dummy [`BindingIdentifier`].
    ///
    /// Does not allocate any data into arena.
    fn dummy(allocator: &'a Allocator) -> Self {
        Self {
            node_id: Dummy::dummy(allocator),
            span: Dummy::dummy(allocator),
            name: Dummy::dummy(allocator),
            symbol_id: Dummy::dummy(allocator),
        }
    }
}

impl<'a> Dummy<'a> for Name<'a> {
    /// Create a dummy [`Name`].
    ///
    /// Has cost of making 1 allocation (32 bytes).
    fn dummy(allocator: &'a Allocator) -> Self {
        Self::Identifier(Dummy::dummy(allocator))
    }
}
