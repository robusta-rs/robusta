// Directory adapted from https://github.com/oxc-project/oxc/tree/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_macros/src

//! Macros for declaring lint rules.
use proc_macro::TokenStream;
use syn::parse_macro_input;

mod declare_robusta_lint;

/// Declares one lint rule: its doc-commented struct and its `RuleMeta` impl.
///
/// The hand-written half is only the `impl Rule` beneath it. The rule name is
/// the struct name in kebab case, and must match the rule's file name (with
/// `-` for `_`), which `cargo lintgen` reads the struct name from.
///
/// The optional `settings` names the settings type.
///
/// # Example
///
/// ```rust,ignore
/// declare_robusta_lint! {
///     /// Replaces the visually ambiguous lowercase `l` suffix on integer literals.
///     UppercaseLongSuffix {
///         summary: "Reports integer literals with the visually ambiguous lowercase `l` long suffix.",
///         category: Style,
///         fix: RuleFixMeta::Fixable(FixKind::SAFE_FIX),
///     }
/// }
/// ```
#[proc_macro]
pub fn declare_robusta_lint(input: TokenStream) -> TokenStream {
    let metadata = parse_macro_input!(input as declare_robusta_lint::LintRuleMeta);
    declare_robusta_lint::declare_robusta_lint(metadata)
}
