// Directory adapted from https://github.com/oxc-project/oxc/tree/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_macros/src

//! Macros for declaring lint rules.
use proc_macro::TokenStream;
use syn::parse_macro_input;

mod declare_robusta_lint;

/// Macro used to declare a Robusta lint rule
///
/// Every lint declaration consists of 6 parts:
///
/// 1. The documentation
/// 2. The lint's struct
/// 3. The lint's category
/// 4. What kind of auto-fixes the lint supports, if any
/// 5. The version of Robusta that first has the lint, or `"next"` until it is released
/// 6. A short description, which editors and reports show
///
/// And optionally, a 7th part for the type that holds the rule's settings, if it has any.
///
/// The rule name is the struct name in kebab case, and must match the rule's file name (with
/// `-` for `_`), which `cargo lintgen` reads the struct name from.
///
/// ## Documentation
/// Lint rule documentation added here will be used to build documentation pages
/// for [our website](https://robusta.rs). Please make sure they are clear and
/// concise. Remember, end users will depend on it to understand the purpose of
/// the lint and how to use it!
///
/// ## Category
/// One of `correctness`, `suspicious`, `pedantic`, and `style`: the first that fits every finding.
///
/// ## Auto-fixes
///
/// Lints that support auto-fixes **must** specify what kind of auto-fixes they
/// support:
/// - `none`: no auto-fixes are available (default)
/// - `fix`: safe, automatic fixes are available
/// - `unsafe_fix`: automatic fixes are available, but may not be safe
/// - `safe_fix_or_unsafe_fix`: some automatic fixes are safe, and others may not be
///
/// With `conditional_` before it, such as `conditional_fix`, a kind is available in some cases
/// only.
///
/// # Example
///
/// ```rust,ignore
/// use robusta_macros::declare_robusta_lint;
///
/// #[derive(Debug, Default, Clone)]
/// pub struct UnusedLocalVariable(Box<UnusedLocalVariableConfig>);
///
/// #[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
/// #[serde(rename_all = "kebab-case", default)]
/// pub struct UnusedLocalVariableConfig {
///     /// Explanation for the config goes here.
///     ignore_pattern: Option<Regex>,
/// }
///
/// declare_robusta_lint!(
///     /// Reports never-read locals and removes their declarations and writes.
///     UnusedLocalVariable,
///     correctness,
///     safe_fix_or_unsafe_fix,
///     config = UnusedLocalVariableConfig,
///     version = "next",
///     short_description = "Reports local variables whose value is never read.",
/// );
/// ```
#[proc_macro]
pub fn declare_robusta_lint(input: TokenStream) -> TokenStream {
    let metadata = parse_macro_input!(input as declare_robusta_lint::LintRuleMeta);
    declare_robusta_lint::declare_robusta_lint(metadata)
}
