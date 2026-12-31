use robusta_language_server::CodeActionParams;
use robusta_linter::FixKind;
use tower_lsp_server::gen_lsp_types::{CodeAction, CodeActionKind, TextEdit, WorkspaceEdit};

use crate::lsp::error_with_position::{FixedContent, LinterCodeAction};

pub const CODE_ACTION_KIND_SOURCE_FIX_ALL_ROBUSTA: CodeActionKind =
    CodeActionKind::new("source.fixAll.robusta");

/// A custom code action kind for unsafe fix-all operations.
/// This is intentionally outside the `source.fixAll.*` hierarchy because the LSP spec
/// restricts `source.fixAll` to safe fixes only.
pub const CODE_ACTION_KIND_SOURCE_FIX_ALL_UNSAFE_ROBUSTA: CodeActionKind =
    CodeActionKind::new("source.fixAllUnsafe.robusta");

/// Whether `kind` is `source.fixAll.robusta` or one of the kinds above it, such as `source`.
pub fn includes_fix_all(kind: &CodeActionKind) -> bool {
    CODE_ACTION_KIND_SOURCE_FIX_ALL_ROBUSTA
        .as_str()
        .strip_prefix(kind.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn fix_content_to_code_action(
    fixed_content: &FixedContent,
    params: &CodeActionParams,
) -> CodeAction {
    CodeAction {
        title: fixed_content.message.clone(),
        kind: Some(CodeActionKind::QuickFix),
        // An editor applies a preferred fix without asking.
        is_preferred: Some(fixed_content.kind == FixKind::SAFE_FIX),
        edit: Some(params.document.workspace_edit(
            vec![TextEdit::new(fixed_content.range, fixed_content.code.to_string())],
            params.versioned_edits,
        )),
        ..CodeAction::default()
    }
}

pub fn apply_fix_code_actions<'a>(
    action: &'a LinterCodeAction,
    params: &'a CodeActionParams,
) -> impl Iterator<Item = CodeAction> + 'a {
    action.fixed_content.iter().map(|fixed| fix_content_to_code_action(fixed, params))
}

/// The action that applies `edit`, the fixes of the whole file up to `fix_kind`.
pub fn apply_all_fix_code_action(edit: WorkspaceEdit, fix_kind: FixKind) -> CodeAction {
    let (title, kind) = if fix_kind.is_unsafe() {
        (
            "Fix all fixable Robusta problems (unsafe)",
            CODE_ACTION_KIND_SOURCE_FIX_ALL_UNSAFE_ROBUSTA,
        )
    } else {
        ("Fix all safe fixable Robusta problems", CODE_ACTION_KIND_SOURCE_FIX_ALL_ROBUSTA)
    };
    CodeAction {
        title: title.to_string(),
        kind: Some(kind),
        is_preferred: Some(!fix_kind.is_unsafe()),
        edit: Some(edit),
        ..CodeAction::default()
    }
}
