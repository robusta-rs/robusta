// Adapted from https://github.com/oxc-project/oxc/blob/9cd28b36ba1930f3ee042e5caa18c0a8fd57c635/apps/oxlint/src/mode/debug_files.rs
use crate::command::{ConfigOptions, FileListing};
use crate::core::config::SelectionFeatures;
use crate::output::Output;
use crate::parallel;
use crate::result::CliRunResult;
use crate::utils::working_directory;
use crate::walk::SelectionScope;

pub fn run_debug_files(
    out: &mut Output,
    listing: &FileListing,
    options: &ConfigOptions,
) -> CliRunResult {
    parallel::init_rayon(None);
    let files = working_directory()
        .and_then(|cwd| {
            SelectionScope::load(
                cwd,
                options,
                &listing.ignore_options,
                SelectionFeatures::LIST,
                &[],
            )
        })
        .map_err(|message| out.stderr_line(&message))
        .and_then(|mut scope| scope.select_files(out, &listing.paths));
    let Ok(files) = files else {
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
