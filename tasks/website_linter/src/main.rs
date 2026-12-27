// Adapted from https://github.com/oxc-project/oxc/blob/030136bb4907d5bcd39b84e64caf0bc5d1098b66/tasks/website_linter/src/main.rs

#![expect(clippy::print_stderr)]

use std::process::ExitCode;

use pico_args::Arguments;

mod cli;
mod json_schema;
mod rules;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Arguments::from_env();
    let task: fn() = match args.subcommand()?.as_deref() {
        Some("cli") => cli::print_cli,
        Some("schema-json") => || {
            let root = project_root::get_project_root().expect("project root");
            json_schema::write_schema_json(&root.join("robusta.schema.json"));
        },
        Some("schema-markdown") => json_schema::print_schema_markdown,
        Some("rules") => return rules::print_rules(args),
        _ => return Err("usage: website_linter <cli|schema-json|schema-markdown|rules>".into()),
    };
    if !args.finish().is_empty() {
        return Err("unexpected arguments".into());
    }
    task();
    Ok(())
}
