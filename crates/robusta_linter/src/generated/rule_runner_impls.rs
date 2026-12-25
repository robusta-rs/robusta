// Auto-generated code, DO NOT EDIT DIRECTLY!
// To regenerate: `cargo lintgen`

use robusta_ast::AstType;
use robusta_semantic::AstTypesBitset;

use crate::rule::RuleRunner;

impl RuleRunner for crate::rules::broken_null_check::BrokenNullCheck {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::BinaryExpression]));
}

impl RuleRunner for crate::rules::duplicate_import::DuplicateImport {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::CompilationUnit]));
}

impl RuleRunner for crate::rules::modifier_order::ModifierOrder {
    const NODE_TYPES: Option<&AstTypesBitset> = Some(&AstTypesBitset::from_types(&[
        AstType::AnnotationInterfaceDeclaration,
        AstType::AnnotationInterfaceElementDeclaration,
        AstType::CatchParameter,
        AstType::ClassDeclaration,
        AstType::CompactConstructorDeclaration,
        AstType::ConstructorDeclaration,
        AstType::EnumConstant,
        AstType::EnumDeclaration,
        AstType::FieldDeclaration,
        AstType::FormalParameter,
        AstType::InterfaceDeclaration,
        AstType::LocalVariableDeclaration,
        AstType::MethodDeclaration,
        AstType::RecordComponent,
        AstType::RecordDeclaration,
    ]));
}

impl RuleRunner for crate::rules::prefer_expression_lambda::PreferExpressionLambda {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::LambdaExpression]));
}

impl RuleRunner
    for crate::rules::redundant_lambda_parameter_parentheses::RedundantLambdaParameterParentheses
{
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::LambdaExpression]));
}

impl RuleRunner for crate::rules::redundant_return::RedundantReturn {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::ReturnStatement]));
}

impl RuleRunner for crate::rules::redundant_semicolons::RedundantSemicolons {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::EmptyStatement]));
}

impl RuleRunner for crate::rules::redundant_super_call::RedundantSuperCall {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::ConstructorDeclaration]));
}

impl RuleRunner for crate::rules::unused_import::UnusedImport {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::ImportDeclaration]));
}

impl RuleRunner for crate::rules::unused_local_variable::UnusedLocalVariable {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::VariableDeclarator]));
}

impl RuleRunner for crate::rules::uppercase_long_suffix::UppercaseLongSuffix {
    const NODE_TYPES: Option<&AstTypesBitset> =
        Some(&AstTypesBitset::from_types(&[AstType::IntLiteral]));
}
