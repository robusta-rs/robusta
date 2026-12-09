use std::{collections::BTreeMap, fmt::Write as _, fs, io, path::PathBuf};

use bpaf::Parser;
use robusta_cli::cli::{Command, check_command, format_command, lint_command, robusta};
use robusta_config::PRUNED_TRAVERSAL_DIRS;

const OUTPUT_DIR: &str = "jvm/common/src/main/generated/rs/robusta/plugin/common";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each generated class name with its source.
fn generate() -> [(&'static str, String); 2] {
    let value_options = value_options();
    [
        (
            "PrunedDirectories",
            contains_class("PrunedDirectories", PRUNED_TRAVERSAL_DIRS.iter().copied()),
        ),
        ("ValueOptions", contains_class("ValueOptions", value_options.iter().map(String::as_str))),
    ]
}

/// The source commands' options that take a value, as their reference lists
/// them, so the plugins can tell a source path from an option's value.
fn value_options() -> Vec<String> {
    let check = check_command().map(Command::Check);
    let format = format_command().map(Command::Format);
    let lint = lint_command().map(Command::Lint);
    let markdown = robusta(bpaf::construct!([check, format, lint])).render_markdown("robusta");
    let mut takes_value = BTreeMap::new();
    for item in markdown.lines().filter_map(|line| line.strip_prefix("- **`")) {
        let names = item.split_once("&mdash;").map_or(item, |(names, _)| names);
        let value = names.contains("**=_`");
        for name in names.split('`').map(str::trim).filter(|name| name.starts_with('-')) {
            let previous = takes_value.insert(name.to_owned(), value);
            assert!(previous.is_none_or(|previous| previous == value), "{name} changes arity");
        }
    }
    takes_value.into_iter().filter_map(|(name, value)| value.then_some(name)).collect()
}

fn contains_class<'a>(class: &str, names: impl Iterator<Item = &'a str>) -> String {
    let mut source = format!(
        "// Auto-generated code, DO NOT EDIT DIRECTLY!\n\
         // To regenerate: `just jvmgen`\n\n\
         package rs.robusta.plugin.common;\n\n\
         final class {class} {{\n    \
             private {class}() {{}}\n\n    \
             static boolean contains(String name) {{\n        \
                 switch (name) {{\n"
    );
    for name in names {
        writeln!(
            source,
            "            case {}:",
            serde_json::to_string(name).expect("serialize name")
        )
        .unwrap();
    }
    source.push_str(concat!(
        "                return true;\n",
        "            default:\n",
        "                return false;\n",
        "        }\n",
        "    }\n",
        "}\n",
    ));
    source
}

fn main() -> io::Result<()> {
    let directory = workspace_root().join(OUTPUT_DIR);
    fs::create_dir_all(&directory)?;
    for (class, source) in generate() {
        fs::write(directory.join(format!("{class}.java")), source)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use cow_utils::CowUtils;

    use super::{OUTPUT_DIR, generate, workspace_root};

    #[test]
    fn committed_policy_matches_generated_output() {
        for (class, source) in generate() {
            let path = workspace_root().join(OUTPUT_DIR).join(format!("{class}.java"));
            let committed = fs::read_to_string(path).expect("generated policy should be committed");
            assert_eq!(
                committed.cow_replace("\r\n", "\n"),
                source,
                "{class}.java is stale; run `just jvmgen`"
            );
        }
    }
}
