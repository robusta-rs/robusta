use std::fmt::Write as _;
use std::path::Path;

use robusta_syntax::line_terminator::{is_line_terminator, split_lines_with_endings};
use similar::{ChangeTag, TextDiff};

const ANSI_RED: &str = "\x1b[31m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_CYAN: &str = "\x1b[36m";
const ANSI_RESET: &str = "\x1b[0m";

/// Render the unified diff from `before` to `after`.
///
/// Lines end at `\n`, `\r`, or `\r\n`, and each keeps its terminator.
pub fn unified_diff(path: &Path, before: &str, after: &str, color: bool) -> String {
    const CONTEXT_LINES: usize = 3;
    let before_lines = split_lines_with_endings(before).collect::<Vec<_>>();
    let after_lines = split_lines_with_endings(after).collect::<Vec<_>>();
    let diff =
        TextDiff::configure().newline_terminated(true).diff_slices(&before_lines, &after_lines);

    let mut out = String::new();
    push_styled_line(&mut out, &format!("--- {}", path.display()), ANSI_RED, color);
    push_styled_line(&mut out, &format!("+++ {}", path.display()), ANSI_GREEN, color);
    for hunk in diff.grouped_ops(CONTEXT_LINES) {
        let (Some(first), Some(last)) = (hunk.first(), hunk.last()) else {
            continue;
        };
        let before_range = first.old_range().start..last.old_range().end;
        let after_range = first.new_range().start..last.new_range().end;
        push_styled_line(
            &mut out,
            &format!(
                "@@ -{},{} +{},{} @@",
                diff_range_start(before_range.start, before_range.len()),
                before_range.len(),
                diff_range_start(after_range.start, after_range.len()),
                after_range.len()
            ),
            ANSI_CYAN,
            color,
        );
        for change in hunk.iter().flat_map(|op| diff.iter_changes(op)) {
            let (marker, style) = match change.tag() {
                ChangeTag::Equal => (' ', None),
                ChangeTag::Delete => ('-', Some(ANSI_RED)),
                ChangeTag::Insert => ('+', Some(ANSI_GREEN)),
            };
            push_diff_line(&mut out, marker, change.value(), style, color);
        }
    }
    out
}

fn diff_range_start(start_index: usize, count: usize) -> usize {
    if count == 0 { start_index } else { start_index + 1 }
}

fn push_styled_line(out: &mut String, line: &str, style: &str, color: bool) {
    if color {
        let _ = writeln!(out, "{style}{line}{ANSI_RESET}");
    } else {
        let _ = writeln!(out, "{line}");
    }
}

fn push_diff_line(out: &mut String, prefix: char, line: &str, style: Option<&str>, color: bool) {
    let ending_start = line.bytes().position(is_line_terminator).unwrap_or(line.len());
    let (content, ending) = line.split_at(ending_start);
    if color && let Some(style) = style {
        let _ = write!(out, "{style}{prefix}{content}{ANSI_RESET}{ending}");
    } else {
        let _ = write!(out, "{prefix}{line}");
    }
    if ending.is_empty() {
        out.push_str("\n\\ No newline at end of file\n");
    }
}
