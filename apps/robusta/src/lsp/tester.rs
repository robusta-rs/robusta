use std::{fmt::Write, path::Path};

use cow_utils::CowUtils;
use robusta_language_server::{DiagnosticResult, TextDocument, Tool, uri_utils::file_path_to_uri};
use tower_lsp_server::gen_lsp_types::{Code, Diagnostic, TextEdit, Uri};

use crate::lsp::server_tool::{ServerTool, ServerToolBuilder};

/// Given a path relative to the crate root directory, return its URI.
fn get_uri(relative_path: &str) -> Uri {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative_path);
    file_path_to_uri(path).expect("failed to convert file path to URL")
}

fn get_snapshot_safe_uri(uri: &Uri) -> String {
    uri.to_string().cow_replace(&get_uri("").to_string(), "file://<variable>/").into_owned()
}

fn get_snapshot_from_diagnostic(diagnostic: &Diagnostic) -> String {
    let code = match &diagnostic.code {
        Some(Code::Int(code)) => code.to_string(),
        Some(Code::String(code)) => code.clone(),
        None => "None".to_string(),
    };
    let code_description_href = diagnostic
        .code_description
        .as_ref()
        .map_or_else(|| "None".to_string(), |description| description.href.to_string());
    let related_information = match &diagnostic.related_information {
        Some(infos) => infos
            .iter()
            .enumerate()
            .map(|(i, info)| {
                let location = get_snapshot_safe_uri(&info.location.uri);
                format!(
                    "related_information[{i}].message: {:?}
related_information[{i}].location.uri: {location:?}
related_information[{i}].location.range: {:?}",
                    info.message, info.location.range
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        None => "related_information: None".to_string(),
    };

    format!(
        r"
code: {code:?}
code_description.href: {code_description_href:?}
message: {:?}
range: {:?}
{related_information}
severity: {:?}
source: {:?}
tags: {:?}",
        diagnostic.message,
        diagnostic.range,
        diagnostic.severity,
        diagnostic.source,
        diagnostic.tags
    )
}

fn get_snapshot_from_diagnostic_result(result: &DiagnosticResult) -> String {
    match result {
        Err(err) => format!("Error running diagnostics: {err}"),
        Ok(Some(diagnostics)) if !diagnostics.is_empty() => {
            diagnostics.iter().map(get_snapshot_from_diagnostic).collect::<Vec<_>>().join("\n")
        }
        Ok(_) => "No diagnostics / Files are ignored".to_string(),
    }
}

fn get_snapshot_from_format_result(result: &Result<Vec<TextEdit>, String>) -> String {
    match result {
        Err(err) => format!("Error formatting: {err}"),
        Ok(edits) if edits.is_empty() => "No edits".to_string(),
        Ok(edits) => edits
            .iter()
            .map(|edit| format!("range: {:?}\nnew_text:\n{}", edit.range, edit.new_text))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Testing struct for the [server's tool][ServerTool].
pub struct Tester<'t> {
    relative_root_dir: &'t str,
}

impl<'t> Tester<'t> {
    pub fn new(relative_root_dir: &'t str) -> Self {
        Self { relative_root_dir }
    }

    pub fn create_tool(&self) -> ServerTool {
        let (tool, client_messages) = ServerToolBuilder::build(&get_uri(self.relative_root_dir));
        assert_eq!(client_messages, []);
        tool
    }

    pub fn get_root_uri(&self) -> Uri {
        get_uri(self.relative_root_dir)
    }

    pub fn get_file_uri(&self, relative_file_path: &str) -> Uri {
        get_uri(&format!("{}/{relative_file_path}", self.relative_root_dir))
    }

    /// Given a file path relative to the root directory, run the linter
    /// and return the resulting diagnostics in a custom snapshot format.
    pub fn test_and_snapshot_single_file(&self, relative_file_path: &str) {
        self.test_and_snapshot_multiple_file(&[relative_file_path]);
    }

    pub fn test_and_snapshot_multiple_file(&self, relative_file_paths: &[&str]) {
        self.snapshot(relative_file_paths, "Linted", |tool, document| {
            get_snapshot_from_diagnostic_result(&tool.run_diagnostic(document))
        });
    }

    /// Given file paths relative to the root directory, format the files
    /// and snapshot the resulting edits.
    pub fn test_and_snapshot_format(&self, relative_file_paths: &[&str]) {
        self.snapshot(relative_file_paths, "Formatted", |tool, document| {
            get_snapshot_from_format_result(&tool.run_format(document))
        });
    }

    fn snapshot(
        &self,
        relative_file_paths: &[&str],
        action: &str,
        run: impl Fn(&ServerTool, TextDocument) -> String,
    ) {
        let tool = self.create_tool();
        let mut snapshot_result = String::new();
        for relative_file_path in relative_file_paths {
            let uri = self.get_file_uri(relative_file_path);
            let _ = write!(
                snapshot_result,
                "########## \n{action} file: {}/{relative_file_path}\n----------\n{}\n",
                self.relative_root_dir,
                run(&tool, TextDocument::new(&uri, None))
            );
        }

        let mut settings = insta::Settings::clone_current();
        settings.set_prepend_module_to_snapshot(false);
        settings.set_omit_expression(true);
        settings.set_snapshot_suffix(relative_file_paths.join("_"));
        settings.bind(|| {
            let snapshot_name = self.relative_root_dir.cow_replace('/', "_").into_owned();
            insta::assert_snapshot!(snapshot_name, snapshot_result);
        });
    }
}
