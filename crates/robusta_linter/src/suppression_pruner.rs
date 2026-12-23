use std::{ptr, slice};

use robusta_ast::{Annotation, CommentKind, ElementValue};
use robusta_semantic::Semantic;
use robusta_span::{GetSpan, Span};
use robusta_syntax::unicode_escape::skip_whitespace;

use crate::disable_directives::{CommentRemoval, RuleComment, Suppression, SuppressionOrigin};
use crate::utils::{deletes_comment, normalize_deletions, removal_span};
use crate::{Fix, FixKind};

/// One removal edit per unused suppression, in input order.
///
/// `None` marks a suppression too ambiguous to rewrite, or one whose removal
/// would change which declaration a documentation comment documents.
/// Suppressions in one annotation or comment, and deletions that empty one
/// line, share an edit. An edit is safe unless it deletes a comment other than
/// the suppression comments it removes.
pub fn removal_edits(semantic: &Semantic<'_>, unused: &[&Suppression<'_>]) -> Vec<Option<Fix>> {
    let source = semantic.source_text();
    let mut edits = unused
        .iter()
        .map(|suppression| match suppression.origin {
            SuppressionOrigin::Annotation(annotation) => {
                let directives = unused
                    .iter()
                    .filter(|other| {
                        matches!(other.origin, SuppressionOrigin::Annotation(other)
                            if ptr::eq(other, annotation))
                    })
                    .map(|other| other.directive)
                    .collect::<Vec<_>>();
                prune_annotation(semantic, annotation, &directives)
            }
            SuppressionOrigin::Comment(comment) => {
                let directives = unused
                    .iter()
                    .filter(|other| {
                        matches!(other.origin, SuppressionOrigin::Comment(other)
                            if other.span == comment.span)
                    })
                    .map(|other| other.directive)
                    .collect::<Vec<_>>();
                prune_comment(source, comment, &directives)
            }
        })
        .collect::<Vec<_>>();

    let mut normalized = edits.iter().flatten().cloned().collect::<Vec<_>>();
    normalize_deletions(source, &mut normalized);
    for edit in edits.iter_mut().flatten().filter(|edit| edit.content.is_empty()) {
        if let Some(merged) = normalized.iter().find(|merged| {
            merged.content.is_empty()
                && merged.span.start <= edit.span.start
                && edit.span.end <= merged.span.end
        }) {
            edit.clone_from(merged);
        }
    }
    let removed = unused
        .iter()
        .filter_map(|suppression| match suppression.origin {
            SuppressionOrigin::Comment(comment) => Some(comment.span),
            SuppressionOrigin::Annotation(_) => None,
        })
        .collect::<Vec<_>>();
    for edit in edits.iter_mut().flatten() {
        let deletes = deletes_comment(semantic.comments(), source, slice::from_ref(edit), &removed);
        edit.kind = if deletes { FixKind::UNSAFE_FIX } else { FixKind::SAFE_FIX };
    }
    edits
}

fn prune_comment(source: &str, comment: RuleComment<'_>, directives: &[Span]) -> Option<Fix> {
    let retained = comment
        .rule_names(source)
        .into_iter()
        .map(|(name, _)| name)
        // A name listed twice is one suppression.
        .filter(|name| !directives.iter().any(|directive| directive.source_text(source) == *name))
        .collect::<Vec<_>>();
    if !retained.is_empty() {
        return Some(Fix::new(retained.join(", "), comment.rules));
    }
    comment.removal.map(comment_removal)
}

/// Deletes a suppression comment, or rewrites it to the explanation it keeps.
fn comment_removal(removal: CommentRemoval<'_>) -> Fix {
    let explanation = removal.explanation;
    if explanation.is_empty() {
        return Fix::delete(removal.span);
    }
    let comment = match removal.kind {
        CommentKind::Line => format!("// {explanation}"),
        CommentKind::SingleLineBlock | CommentKind::MultiLineBlock => {
            format!("/* {explanation} */")
        }
    };
    Fix::new(comment, removal.span)
}

fn prune_annotation(
    semantic: &Semantic<'_>,
    annotation: &Annotation<'_>,
    directives: &[Span],
) -> Option<Fix> {
    let source = semantic.source_text();
    let value = annotation.value()?;
    let deletable =
        annotation.args.as_ref()?.len() == 1 && !precedes_documentation(semantic, annotation.span);

    match value {
        ElementValue::Array(array) => {
            let mut retained = Vec::new();
            let mut matched = 0usize;
            for value in &array.values {
                if directives.iter().any(|directive| same_span(value.span(), *directive)) {
                    matched += 1;
                } else {
                    retained.push(value.span());
                }
            }
            if matched != directives.len() {
                return None;
            }
            if retained.is_empty() {
                return deletable.then(|| Fix::delete(removal_span(source, annotation.span)));
            }
            let replacement = format!(
                "{{{}}}",
                retained.iter().map(|span| span.source_text(source)).collect::<Vec<_>>().join(", ")
            );
            Some(Fix::new(replacement, array.span))
        }
        _ => {
            if directives.len() == 1 && same_span(value.span(), directives[0]) && deletable {
                Some(Fix::delete(removal_span(source, annotation.span)))
            } else {
                None
            }
        }
    }
}

/// Whether a documentation comment directly follows `annotation`, past
/// whitespace, escaped or not, and other comments.
///
/// Deleting the annotation can make the comment's token start the declaration,
/// and javac then gives the comment to the declaration.
fn precedes_documentation(semantic: &Semantic<'_>, annotation: Span) -> bool {
    let source = semantic.source_text();
    let comments = semantic.comments();
    let mut end = annotation.end;
    for comment in &comments[comments.partition_point(|comment| comment.span.start < end)..] {
        if skip_whitespace(source, end, |byte| byte.is_ascii_whitespace()) != comment.span.start {
            return false;
        }
        if comment.is_documentation() {
            return true;
        }
        end = comment.span.end;
    }
    false
}

fn same_span(left: Span, right: Span) -> bool {
    left.start == right.start && left.end == right.end
}
