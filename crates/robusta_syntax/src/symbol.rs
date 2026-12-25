use oxc_index::define_nonmax_u32_index_type;
use robusta_ast_macros::ast;

use crate::reference::ReferenceKind;

define_nonmax_u32_index_type! {
    /// Stable index of one declared symbol in a compilation unit's symbol table.
    #[ast]
    #[content_eq(skip)]
    pub struct SymbolId;
}

/// The declaration classes needed by file-local lint rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// A single-type import (JLS 7.5.1).
    TypeImport,
    /// A single-static import (JLS 7.5.3).
    StaticImport,
    Type,
    TypeParameter,
    Method,
    Field,
    RecordComponent,
    EnumConstant,
    Parameter,
    LocalVariable,
    EnhancedForVariable,
    Resource,
    CatchParameter,
    PatternVariable,
}

impl SymbolKind {
    #[inline]
    pub const fn is_local_variable(self) -> bool {
        matches!(
            self,
            Self::LocalVariable
                | Self::EnhancedForVariable
                | Self::Resource
                | Self::PatternVariable
        )
    }

    /// Whether a declaration of this kind may not share its name with an
    /// earlier one of `other` in scope: both are local variables or
    /// parameters, both are fields, both declare or singly import a class or
    /// interface (JLS 6.4, 7.5.1, 8.3), or both are type parameters.
    #[inline]
    pub const fn conflicts_with(self, other: Self) -> bool {
        (self.is_local_or_parameter() && other.is_local_or_parameter())
            || (self.is_field() && other.is_field())
            || (self.is_type_name() && other.is_type_name())
            || matches!((self, other), (Self::TypeParameter, Self::TypeParameter))
    }

    /// A local variable, or a method, constructor, lambda, or exception
    /// parameter.
    #[inline]
    pub const fn is_local_or_parameter(self) -> bool {
        self.is_local_variable() || matches!(self, Self::Parameter | Self::CatchParameter)
    }

    /// A field, including an enum constant or a record component's field.
    #[inline]
    const fn is_field(self) -> bool {
        matches!(self, Self::Field | Self::RecordComponent | Self::EnumConstant)
    }

    /// A class or interface, or a single-type import of one.
    #[inline]
    const fn is_type_name(self) -> bool {
        matches!(self, Self::Type | Self::TypeImport)
    }

    #[inline]
    pub const fn is_variable(self) -> bool {
        matches!(
            self,
            Self::Field
                | Self::RecordComponent
                | Self::EnumConstant
                | Self::Parameter
                | Self::LocalVariable
                | Self::EnhancedForVariable
                | Self::Resource
                | Self::CatchParameter
                | Self::PatternVariable
        )
    }

    #[inline]
    pub const fn is_import(self) -> bool {
        matches!(self, Self::TypeImport | Self::StaticImport)
    }

    /// Whether a reference of kind `reference` can name a symbol of this kind.
    #[inline]
    pub const fn can_be_referenced_by(self, reference: ReferenceKind) -> bool {
        match reference {
            ReferenceKind::Type => matches!(
                self,
                Self::Type | Self::TypeParameter | Self::TypeImport | Self::StaticImport
            ),
            ReferenceKind::Method => {
                matches!(self, Self::Method | Self::StaticImport)
            }
            ReferenceKind::Read | ReferenceKind::Write | ReferenceKind::ReadWrite => {
                self.is_variable()
                    || matches!(
                        self,
                        Self::Type | Self::TypeParameter | Self::TypeImport | Self::StaticImport
                    )
            }
        }
    }
}
