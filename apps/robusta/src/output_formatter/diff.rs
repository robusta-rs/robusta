use std::path::Path;

use robusta_syntax::line_terminator::{is_line_terminator, split_lines_with_endings};
use similar::{ChangeTag, TextDiff};

use crate::parallel::Sink;

const ANSI_RED: &str = "\x1b[31m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_CYAN: &str = "\x1b[36m";
const ANSI_RESET: &str = "\x1b[0m";

/// Render a unified diff of a file's candidate source to `out` (stdout).
///
/// Lines are split by Robusta's own line-terminator policy, so `\n`, `\r`,
/// and `\r\n` all delimit a line and each line keeps the terminator it was
/// written with. Only the change detection and hunk grouping come from
/// `similar`: unchanged runs longer than twice the context are elided, so a
/// file with several distant changes prints several small hunks instead of
/// one hunk spanning everything between the first and last change.
pub fn print_unified_diff(
    out: &mut impl Sink,
    path: &Path,
    before: &str,
    after: &str,
    color: bool,
) {
    const CONTEXT_LINES: usize = 3;
    let before_lines = split_lines_with_endings(before).collect::<Vec<_>>();
    let after_lines = split_lines_with_endings(after).collect::<Vec<_>>();
    let diff =
        TextDiff::configure().newline_terminated(true).diff_slices(&before_lines, &after_lines);

    print_styled_line(out, &format!("--- {}", path.display()), ANSI_RED, color);
    print_styled_line(out, &format!("+++ {}", path.display()), ANSI_GREEN, color);
    for hunk in diff.grouped_ops(CONTEXT_LINES) {
        let (Some(first), Some(last)) = (hunk.first(), hunk.last()) else {
            continue;
        };
        let before_range = first.old_range().start..last.old_range().end;
        let after_range = first.new_range().start..last.new_range().end;
        print_styled_line(
            out,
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
            print_diff_line(out, marker, change.value(), style, color);
        }
    }
}

fn diff_range_start(start_index: usize, count: usize) -> usize {
    if count == 0 { start_index } else { start_index + 1 }
}

fn print_styled_line(out: &mut impl Sink, line: &str, style: &str, color: bool) {
    if color {
        out.stdout_line(&format!("{style}{line}{ANSI_RESET}"));
    } else {
        out.stdout_line(line);
    }
}

fn print_diff_line(
    out: &mut impl Sink,
    prefix: char,
    line: &str,
    style: Option<&str>,
    color: bool,
) {
    let ending_start = line.bytes().position(is_line_terminator).unwrap_or(line.len());
    let (content, ending) = line.split_at(ending_start);
    if color && let Some(style) = style {
        out.stdout(&format!("{style}{prefix}{content}{ANSI_RESET}{ending}"));
    } else {
        out.stdout(&format!("{prefix}{line}"));
    }
    if ending.is_empty() {
        out.stdout_line("");
        out.stdout_line("\\ No newline at end of file");
    }
}
