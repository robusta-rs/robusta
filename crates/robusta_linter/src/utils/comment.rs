use robusta_ast::Comment;
use robusta_span::Span;

use crate::Fix;

/// Whether a documentation comment attaches to the token that starts `span`,
/// as javac gives it to that token.
pub fn follows_documentation(comments: &[Comment], span: Span) -> bool {
    let before = &comments[..comments.partition_point(|comment| comment.span.start < span.start)];
    before
        .iter()
        .rev()
        .take_while(|comment| comment.attached_to == span.start)
        .any(Comment::is_documentation)
}

/// Whether one of `edits` deletes a comment other than those at `kept`: a
/// comment an edit covers whose text its replacement holds fewer times than
/// the edit covers it. A fix that does is unsafe, whatever kind it has
/// otherwise.
pub fn deletes_comment(comments: &[Comment], source: &str, edits: &[Fix], kept: &[Span]) -> bool {
    edits.iter().any(|edit| {
        let first = comments.partition_point(|comment| comment.span.start < edit.span.start);
        let covered = comments[first..]
            .iter()
            .take_while(|comment| comment.span.end <= edit.span.end)
            .filter(|comment| !kept.contains(&comment.span))
            .map(|comment| comment.span.source_text(source));
        covered.clone().any(|text| {
            covered.clone().filter(|other| *other == text).count()
                > edit.content.matches(text).count()
        })
    })
}
