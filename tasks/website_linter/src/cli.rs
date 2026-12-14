use robusta_cli::cli::command;
use website_common::generate_cli_docs;

#[expect(clippy::print_stdout)]
pub fn print_cli() {
    println!("{}", generate_cli());
}

/// Render every `robusta` command as website-ready markdown.
fn generate_cli() -> String {
    generate_cli_docs(&command().render_markdown("robusta"))
}

#[cfg(test)]
mod tests {
    use super::generate_cli;

    #[test]
    fn cli_reference_matches_the_snapshot() {
        let reference = generate_cli();
        insta::with_settings!({ prepend_module_to_snapshot => false }, {
            insta::assert_snapshot!(reference);
        });
    }
}
