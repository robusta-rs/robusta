// Adapted from https://github.com/oxc-project/oxc/blob/9cd28b36ba1930f3ee042e5caa18c0a8fd57c635/apps/oxlint/src/mode/debug_files.rs
use crate::command::{ConfigOptions, FileListing};
use crate::core::config::SelectionFeatures;
use crate::output::Output;
use crate::result::CliRunResult;
use crate::{parallel, walk};

pub fn run_debug_files(
    out: &mut Output,
    listing: &FileListing,
    options: &ConfigOptions,
) -> CliRunResult {
    parallel::init_rayon(None);
    let Ok(ignore_matcher) = walk::ignore_matcher(out, &listing.ignore_options) else {
        return CliRunResult::FileSelectionFailed;
    };
    let Ok(walk::Selection { files, .. }) = walk::selected_files(
        out,
        &listing.paths,
        options,
        &ignore_matcher,
        true,
        SelectionFeatures::LIST,
        &[],
    ) else {
        return CliRunResult::FileSelectionFailed;
    };

    let mut output = String::new();
    for file in files {
        output.push_str(&file.display_path.to_string_lossy());
        output.push('\n');
    }

    if !output.is_empty() {
        out.stdout(&output);
    }

    CliRunResult::FilesListed
}
