//! The formatter suites' line-width score and widest-file ranking.

use std::{fmt::Write, path::PathBuf};

use robusta_formatter::{LineWidthReport, WideLineCause};
use robusta_tasks_common::normalize_path;

use crate::score;

/// What formatting one file measured without judging it.
pub struct Layout {
    pub path: PathBuf,
    /// Output lines wider than the configured budget, classified. Most are
    /// lines no layout could have shortened, and the external corpora are not
    /// committed, so the formatter's fixture suites judge this instead.
    pub line_width: LineWidthReport,
}

/// The formatter's line widths, reported but not judged.
pub fn write_layout(name: &str, layouts: &[Layout], out: &mut String) {
    let clean = layouts.iter().filter(|layout| layout.line_width.is_clean()).count();
    let wide: usize = layouts.iter().map(|layout| layout.line_width.wide_lines().len()).sum();
    let misses: usize = layouts.iter().map(|layout| layout.line_width.misses().count()).sum();
    let _ = writeln!(
        out,
        "Line Width     : {}, {misses} miss(es) in {wide} wide line(s)",
        score(clean, layouts.len())
    );
    write_widest(name, layouts, out);
}

/// The files with the most line-width misses, capped.
fn write_widest(name: &str, layouts: &[Layout], out: &mut String) {
    const LISTED: usize = 10;

    let mut worst: Vec<_> = layouts
        .iter()
        .filter_map(|layout| {
            let first = layout.line_width.misses().next()?;
            Some((layout.line_width.misses().count(), &layout.path, *first))
        })
        .collect();
    if worst.is_empty() {
        return;
    }
    worst.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(right.1)));

    let _ = writeln!(out, "\n{name} widest files:");
    for (misses, path, first) in worst.iter().take(LISTED) {
        let _ = writeln!(
            out,
            "  {misses:>4} miss(es)  {}:{} ({} columns)",
            normalize_path(path),
            first.line,
            first.width
        );
    }
    if worst.len() > LISTED {
        let _ = writeln!(out, "  … and {} more file(s)", worst.len() - LISTED);
    }

    let excused = [
        (WideLineCause::Declaration, "import or package declaration"),
        (WideLineCause::Comment, "comment text"),
        (WideLineCause::IndivisibleRun, "no break position inside the wide part"),
        (WideLineCause::KeptTogether, "only breaks the layout keeps closed"),
    ];
    let _ = writeln!(out, "  excused:");
    for (cause, label) in excused {
        let count: usize = layouts.iter().map(|layout| layout.line_width.count(cause)).sum();
        let _ = writeln!(out, "    {count:>6}  {label}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_layout_reports_no_widest_files() {
        let layouts =
            [Layout { path: PathBuf::from("A.java"), line_width: LineWidthReport::default() }];
        let mut out = String::new();

        write_layout("formatter_fixture", &layouts, &mut out);

        assert_eq!(out, "Line Width     : 1/1 (100.00%), 0 miss(es) in 0 wide line(s)\n");
    }
}
