use robusta_language_server::CodeActionParams;
use robusta_linter::FixKind;
use tower_lsp_server::gen_lsp_types::{CodeAction, CodeActionKind, TextEdit};

use crate::lsp::error_with_position::{FixedContent, LinterCodeAction};

fn fix_content_to_code_action(
    fixed_content: &FixedContent,
    params: &CodeActionParams,
) -> CodeAction {
    CodeAction {
        title: fixed_content.message.clone(),
        kind: Some(CodeActionKind::QuickFix),
        // An editor applies a preferred fix without asking.
        is_preferred: Some(fixed_content.kind == FixKind::SAFE_FIX),
        edit: Some(params.workspace_edit(vec![TextEdit::new(
            fixed_content.range,
            fixed_content.code.to_string(),
        )])),
        ..CodeAction::default()
    }
}

pub fn apply_fix_code_actions<'a>(
    action: &'a LinterCodeAction,
    params: &'a CodeActionParams,
) -> impl Iterator<Item = CodeAction> + 'a {
    action.fixed_content.iter().map(|fixed| fix_content_to_code_action(fixed, params))
}
