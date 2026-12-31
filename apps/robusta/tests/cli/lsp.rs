use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde_json::{Value, json};

use crate::support::*;

const UNUSED_IMPORT: &str = "import java.util.List;\n\nclass Example {}\n";
const DENY: &str = "lint:\n  rules:\n    unused-import: deny\n";
const ALLOW: &str = "lint:\n  rules:\n    unused-import: allow\n";

/// An editor that talks to `robusta lsp`.
struct Client {
    server: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Client {
    /// Start a server and initialize it with `workspace_folders`, for an editor that is sent
    /// diagnostics.
    fn new(workspace_folders: &[&Path]) -> Self {
        Self::with_capabilities(workspace_folders, &json!({}))
    }

    fn with_capabilities(workspace_folders: &[&Path], capabilities: &Value) -> Self {
        Self::initialize(workspace_folders, capabilities, &Value::Null)
    }

    /// Start a server for the workspace folders `one` and `two` of `project`, with `options` set
    /// for the first.
    fn with_options(project: &TempProject, options: &Value) -> Self {
        let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder));
        let capabilities = json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } });
        let options = json!([{ "workspaceUri": file_uri(&one), "options": options }]);
        Self::initialize(&[&one, &two], &capabilities, &options)
    }

    fn initialize(workspace_folders: &[&Path], capabilities: &Value, options: &Value) -> Self {
        let mut server = robusta_command()
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("failed to run robusta");
        let stdin = server.stdin.take().expect("stdin should be piped");
        let stdout = BufReader::new(server.stdout.take().expect("stdout should be piped"));
        let mut client = Self { server, stdin, stdout };

        let folders = workspace_folders
            .iter()
            .map(|folder| json!({ "uri": file_uri(folder), "name": "folder" }))
            .collect::<Vec<_>>();
        client.send(&json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": null,
                "capabilities": capabilities,
                "workspaceFolders": folders,
                "initializationOptions": options,
            },
        }));
        assert_eq!(client.receive()["result"]["serverInfo"]["name"], "robusta");
        client.send(&json!({ "method": "initialized", "params": {} }));
        client
    }

    fn send(&mut self, message: &Value) {
        let mut message = message.clone();
        message["jsonrpc"] = "2.0".into();
        let message = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{message}", message.len())
            .expect("write a message");
    }

    fn receive(&mut self) -> Value {
        let mut header = String::new();
        self.stdout.read_line(&mut header).expect("read a header");
        let length = header.trim_end().strip_prefix("Content-Length: ").expect("a length header");
        let mut message = vec![0; "\r\n".len() + length.parse::<usize>().expect("a length")];
        self.stdout.read_exact(&mut message).expect("read a message");
        serde_json::from_slice(&message).expect("a message is JSON")
    }

    /// Open `file` as `text`, which need not be on disk, and return its diagnostics.
    fn open(&mut self, file: &Path, text: &str) -> Vec<Value> {
        self.send_open(file, text);
        self.receive_diagnostics(file)
    }

    fn send_open(&mut self, file: &Path, text: &str) {
        self.send_open_uri(&file_uri(file), "java", text);
    }

    fn send_open_uri(&mut self, uri: &str, language_id: &str, text: &str) {
        self.send(&json!({
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": uri, "languageId": language_id, "version": 1, "text": text,
            } },
        }));
    }

    fn change(&mut self, file: &Path, text: &str) -> Vec<Value> {
        self.send_change(file, text);
        self.receive_diagnostics(file)
    }

    fn send_change(&mut self, file: &Path, text: &str) {
        self.send(&json!({
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": file_uri(file), "version": 2 },
                "contentChanges": [{ "text": text }],
            },
        }));
    }

    fn send_save(&mut self, file: &Path) {
        self.send(&json!({
            "method": "textDocument/didSave",
            "params": { "textDocument": { "uri": file_uri(file) } },
        }));
    }

    fn receive_diagnostics(&mut self, file: &Path) -> Vec<Value> {
        let mut message = self.receive();
        assert_eq!(message["method"], "textDocument/publishDiagnostics", "{message}");
        assert_eq!(message["params"]["uri"], file_uri(file));
        serde_json::from_value(message["params"]["diagnostics"].take()).expect("diagnostics")
    }

    /// Request the diagnostics of `file`.
    fn pull(&mut self, file: &Path) -> Vec<Value> {
        self.send(&json!({
            "id": 4,
            "method": "textDocument/diagnostic",
            "params": { "textDocument": { "uri": file_uri(file) } },
        }));
        let mut response = self.receive();
        assert_eq!(response["id"], 4, "{response}");
        serde_json::from_value(response["result"]["items"].take()).expect("diagnostics")
    }

    /// Receive the error that the server shows.
    fn receive_error(&mut self) -> String {
        let message = self.receive();
        assert_eq!(message["method"], "window/showMessage", "{message}");
        assert_eq!(message["params"]["type"], 1);
        message["params"]["message"].as_str().expect("a message").to_owned()
    }

    /// Request the action of `kind`, and return the edits that it makes in version 1 of `file`.
    fn fix_all(&mut self, file: &Path, kind: &str) -> Value {
        let mut actions = self.code_actions(file, kind);
        Self::take_edits(file, &mut actions[0]["edit"])
    }

    /// Request the actions of `kind` in the first line of `file`.
    fn code_actions(&mut self, file: &Path, kind: &str) -> Value {
        self.send(&json!({
            "id": 5,
            "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": file_uri(file) },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 1, "character": 0 },
                },
                "context": { "diagnostics": [], "only": [kind] },
            },
        }));
        let mut response = self.receive();
        assert_eq!(response["id"], 5, "{response}");
        response["result"].take()
    }

    /// The titles of those actions.
    fn action_titles(&mut self, file: &Path, kind: &str) -> Vec<String> {
        let actions = self.code_actions(file, kind);
        let titles = actions.as_array().into_iter().flatten().map(|action| &action["title"]);
        titles.map(|title| title.as_str().expect("a title").to_owned()).collect()
    }

    /// Execute `robusta.fixAll`, and return the edits that the server asks for in version 1 of
    /// `file`.
    fn execute_fix_all(&mut self, file: &Path) -> Value {
        self.send(&json!({
            "id": 6,
            "method": "workspace/executeCommand",
            "params": { "command": "robusta.fixAll", "arguments": [{ "uri": file_uri(file) }] },
        }));
        let mut request = self.receive();
        assert_eq!(request["method"], "workspace/applyEdit", "{request}");
        self.send(&json!({ "id": request["id"], "result": { "applied": true } }));
        let response = self.receive();
        assert_eq!(response, json!({ "jsonrpc": "2.0", "id": 6, "result": null }));
        Self::take_edits(file, &mut request["params"]["edit"])
    }

    fn take_edits(file: &Path, edit: &mut Value) -> Value {
        let change = &mut edit["documentChanges"][0];
        assert_eq!(change["textDocument"], json!({ "uri": file_uri(file), "version": 1 }));
        change["edits"].take()
    }

    /// Request the edits that format `file`.
    fn format(&mut self, file: &Path) -> Value {
        self.format_uri(&file_uri(file))
    }

    fn format_uri(&mut self, uri: &str) -> Value {
        self.send(&json!({
            "id": 3,
            "method": "textDocument/formatting",
            "params": {
                "textDocument": { "uri": uri },
                "options": { "tabSize": 8, "insertSpaces": false },
            },
        }));
        let mut response = self.receive();
        assert_eq!(response["id"], 3, "{response}");
        response["result"].take()
    }

    /// Shut the server down and check that it exits while its input is still open.
    fn exit(mut self) {
        self.send(&json!({ "id": 2, "method": "shutdown" }));
        while self.receive()["id"] != 2 {}
        self.send(&json!({ "method": "exit" }));
        let status = self.server.wait().expect("wait for robusta");
        assert_eq!(status.code(), Some(0));
    }
}

/// The URI of a path in a temp directory, which has no character to encode.
fn file_uri(path: &Path) -> String {
    let path = presentation_path(path);
    let root = if cfg!(windows) { "/" } else { "" };
    format!("file://{root}{path}")
}

#[test]
fn diagnostics_follow_the_text_in_the_editor() {
    let temp = TempJava::new("class Example {}\n");
    let mut client = Client::new(&[&temp.dir]);

    let diagnostics = client.open(&temp.file, UNUSED_IMPORT);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["code"], "unused-import");
    assert_eq!(
        diagnostics[0]["range"],
        json!({ "start": { "line": 0, "character": 17 }, "end": { "line": 0, "character": 21 } })
    );

    assert_eq!(client.change(&temp.file, "class Example {}\n"), [] as [Value; 0]);
    client.exit();
}

#[test]
fn each_file_uses_the_configuration_of_its_workspace_folder() {
    let project = TempProject::new();
    project.write("off/robusta.yaml", "lint:\n  rules:\n    unused-import: allow\n");
    project.write("error/robusta.yaml", "lint:\n  rules:\n    unused-import: deny\n");
    let [off, error] = ["off", "error"].map(|folder| project.dir.join(folder));
    let mut client = Client::new(&[&off, &error]);

    let mut severities = |file: &str| {
        let diagnostics = client.open(&project.dir.join(file), UNUSED_IMPORT);
        diagnostics.into_iter().map(|diagnostic| diagnostic["severity"].clone()).collect()
    };
    assert_eq!(severities("off/Example.java"), [] as [Value; 0]);
    assert_eq!(severities("error/Example.java"), [json!(1)]);
    // Outside both folders, the file's own directory has no configuration.
    let outside: Vec<Value> = severities("outside/Example.java");
    assert_eq!(outside, [json!(2)]);
    client.exit();
}

#[test]
fn each_file_uses_the_baseline_of_its_workspace_folder() {
    let project = TempProject::new();
    for (folder, count) in [("one", 1), ("two", 2), ("outside", 1)] {
        project
            .write(&format!("{folder}/robusta.yaml"), "lint:\n  rules:\n    unused-import: deny\n");
        project.write(
            &format!("{folder}/robusta-suppressions.json"),
            &json!({ "Example.java": { "unused-import": { "count": count } } }).to_string(),
        );
    }
    let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder));
    let mut client = Client::new(&[&one, &two]);

    let severities = |diagnostics: Vec<Value>| {
        diagnostics.iter().map(|diagnostic| diagnostic["severity"].clone()).collect::<Vec<_>>()
    };
    let two_unused = format!("import java.util.Map;\n{UNUSED_IMPORT}");
    for (folder, opened, changed) in [
        ("one", vec![3], vec![1, 1]),
        // The allowance for two errors is obsolete while only one remains.
        ("two", vec![1, 3], vec![3, 3]),
        ("outside", vec![3], vec![1, 1]),
    ] {
        let file = project.dir.join(folder).join("Example.java");
        assert_eq!(severities(client.open(&file, UNUSED_IMPORT)), opened, "{folder}");
        assert_eq!(severities(client.change(&file, &two_unused)), changed, "{folder}");
    }
    client.exit();
}

#[test]
fn a_document_that_was_never_saved_is_formatted_as_a_java_file_of_the_first_folder() {
    let project = TempProject::new();
    project.write("folder/robusta.yaml", "format:\n  indent-width: 3\n");
    // Git ignores every file of the folder but those in `src`.
    project.write("folder/.gitignore", "/*\n!/src/\n");
    project.write("ignored/robusta.yaml", "ignore-patterns: [\"*.java\"]\n");
    let [folder, ignored] = ["folder", "ignored"].map(|folder| project.dir.join(folder));

    for (folders, language_id, indent) in [
        (vec![folder.as_path(), ignored.as_path()], "java", Some("   ")),
        (vec![&folder], "kotlin", None),
        (vec![&ignored, &folder], "java", None),
        (vec![], "java", Some("  ")),
    ] {
        let mut client = Client::with_capabilities(&folders, &pull_capabilities());
        let uri = "untitled:Untitled-1";
        client.send_open_uri(uri, language_id, "class   A { int a; }\n");
        let edits = client.format_uri(uri);
        let new_text = indent.map(|indent| format!("A {{\n{indent}int a;\n"));
        assert_eq!(edits[0]["newText"], json!(new_text), "{folders:?} {language_id}");
        client.exit();
    }
}

#[test]
fn formatting_follows_the_text_in_the_editor() {
    let project = TempProject::new();
    project.write("folder/robusta.yaml", "format:\n  indent-width: 3\n");
    project.write("outside/robusta.yaml", "format:\n  indent-width: 5\n");
    let mut client = Client::new(&[&project.dir.join("folder")]);

    for (file, indent) in [("folder/A.java", "   "), ("outside/A.java", "     ")] {
        let file = project.dir.join(file);
        client.open(&file, "class A {}\n");
        assert_eq!(client.format(&file), Value::Null);

        client.change(&file, "import java.util.List;\n\nclass A   { List<String> a; }\n");
        assert_eq!(
            client.format(&file),
            json!([{
                "range": {
                    "start": { "line": 2, "character": 8 },
                    "end": { "line": 2, "character": 28 },
                },
                "newText": format!("{{\n{indent}List<String> a;\n"),
            }])
        );
    }
    client.exit();
}

#[test]
fn fix_all_makes_the_edit_of_a_fix_run() {
    let project = TempProject::new();
    project.write("robusta.yaml", "lint:\n  rules:\n    unused-local-variable: warn\n");
    let file = project.dir.join("A.java");
    let capabilities = json!({ "workspace": {
        "applyEdit": true, "workspaceEdit": { "documentChanges": true },
    } });
    let mut client = Client::with_capabilities(&[&project.dir], &capabilities);
    // Removing `b` leaves `a` unread, and removing `a` leaves `List` unused.
    let text = "import java.util.List;\nimport java.util.Map;\n\nclass A {\n    void f() {\n        \
                List<String> a = null;\n        List<String> b = a;\n    }\n}\n";
    client.open(&file, text);

    for (kind, args) in [
        ("source.fixAll.robusta", &["lint", "--fix"][..]),
        ("source.fixAllUnsafe.robusta", &["lint", "--fix", "--unsafe-fixes"]),
    ] {
        project.write("A.java", text);
        robusta_in_dir(args, &project.dir);
        let edits = client.fix_all(&file, kind);
        assert_eq!(apply_edit(text, &edits), std::fs::read_to_string(&file).unwrap(), "{kind}");
    }
    let edits = client.execute_fix_all(&file);
    assert_eq!(edits, client.fix_all(&file, "source.fixAll.robusta"));
    client.exit();
}

/// Apply the only edit of `edits` to an ASCII text.
fn apply_edit(text: &str, edits: &Value) -> String {
    let [edit] = edits.as_array().expect("edits").as_slice() else { panic!("{edits}") };
    let offset = |position: &Value| {
        let [line, character] = ["line", "character"]
            .map(|key| usize::try_from(position[key].as_u64().expect("a number")).unwrap());
        text.split_inclusive('\n').take(line).map(str::len).sum::<usize>() + character
    };
    let [start, end] = ["start", "end"].map(|key| offset(&edit["range"][key]));
    format!("{}{}{}", &text[..start], edit["newText"].as_str().expect("a text"), &text[end..])
}

/// The capabilities of an editor that requests diagnostics.
fn pull_capabilities() -> Value {
    json!({
        "textDocument": { "diagnostic": {} },
        "workspace": { "diagnostics": { "refreshSupport": true } },
    })
}

/// The configuration's error is shown once, whichever way the editor gets diagnostics.
#[test]
fn an_invalid_configuration_leaves_only_syntax_errors() {
    let pull = pull_capabilities();
    for (config, governed, other) in [
        ("folder/robusta.yaml", "folder/A.java", None),
        ("robusta.yaml", "folder/A.java", None),
        ("folder/nested/robusta.yaml", "folder/nested/A.java", Some("folder/A.java")),
    ] {
        for (capabilities, pulls) in [(&json!({}), false), (&pull, true)] {
            let project = TempProject::new();
            project.write(config, "nonsense: 1\n");
            let folder = project.dir.join("folder");
            std::fs::create_dir_all(&folder).expect("create the workspace folder");
            let mut client = Client::with_capabilities(&[&folder], capabilities);
            let error = client.receive_error();
            assert!(error.contains("unknown field `nonsense`"), "{error}");

            let mut codes = |file: &str, text: &str| {
                let file = project.dir.join(file);
                let diagnostics = if pulls {
                    client.send_open(&file, text);
                    client.pull(&file)
                } else {
                    client.open(&file, text)
                };
                diagnostics.into_iter().map(|diagnostic| diagnostic["code"].clone()).collect()
            };
            let syntax_errors: Vec<Value> = codes(governed, "class A { int; }");
            assert_eq!(syntax_errors, [Value::Null], "{config}, {pulls}");
            assert_eq!(codes(governed, UNUSED_IMPORT), [] as [Value; 0], "{config}, {pulls}");
            if let Some(other) = other {
                assert_eq!(codes(other, UNUSED_IMPORT), ["unused-import"], "{config}, {pulls}");
            }
            assert_eq!(client.format(&project.dir.join(governed)), Value::Null);
            client.exit();
        }
    }
}

/// The directory of a file outside every folder is not searched, since it can be a home directory.
#[test]
fn a_file_outside_every_folder_has_no_nested_configuration() {
    let project = TempProject::new();
    project.write("folder/robusta.yaml", "");
    project.write("outside/nested/robusta.yaml", "nonsense: 1\n");
    let mut client = Client::new(&[&project.dir.join("folder")]);

    let diagnostics = client.open(&project.dir.join("outside/Example.java"), UNUSED_IMPORT);
    assert_eq!(diagnostics.len(), 1);
    client.exit();
}

/// The code and severity of each diagnostic.
fn codes(diagnostics: &[Value]) -> Vec<(&str, u64)> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let code = diagnostic["code"].as_str().unwrap_or("none");
            (code, diagnostic["severity"].as_u64().expect("a severity"))
        })
        .collect()
}

/// Each test sets an option in the workspace folder `one` and leaves it alone in `two`.
mod options {
    use super::*;

    /// The first import has a safe fix, the second an unsafe one.
    const TWO_FIXES: &str =
        "import java.util.List; import /* comment */ java.util.Map;\n\nclass Example {}\n";

    /// Has an unused import too.
    const UNFORMATTED: &str = "import java.util.List;\n\nclass Example   {}\n";

    /// A project with `files` in both workspace folders, `one` and `two`.
    fn two_folders(files: &[(&str, &str)]) -> TempProject {
        let project = TempProject::new();
        for folder in ["one", "two"] {
            std::fs::create_dir_all(project.dir.join(folder)).expect("create the folder");
            for (file, content) in files {
                project.write(&format!("{folder}/{file}"), content);
            }
        }
        project
    }

    #[test]
    fn config_path_governs_every_file() {
        let project = two_folders(&[
            ("robusta.yaml", ALLOW),
            ("nested/robusta.yaml", ALLOW),
            ("config/editor.yaml", DENY),
        ]);
        let mut client =
            Client::with_options(&project, &json!({ "configPath": "config/editor.yaml" }));
        for (file, expected) in [
            ("one/Example.java", &[("unused-import", 1)][..]),
            ("one/nested/Example.java", &[("unused-import", 1)]),
            ("two/Example.java", &[]),
            ("two/nested/Example.java", &[]),
        ] {
            let diagnostics = client.open(&project.dir.join(file), UNUSED_IMPORT);
            assert_eq!(codes(&diagnostics), expected, "{file}");
        }
        client.exit();
    }

    #[test]
    fn a_missing_config_path_leaves_only_syntax_errors() {
        let project = two_folders(&[("nested/robusta.yaml", DENY)]);
        let mut client = Client::with_options(&project, &json!({ "configPath": "missing.yaml" }));
        let error = client.receive_error();
        assert!(error.contains("missing.yaml"), "{error}");
        for (folder, expected) in [("one", &[][..]), ("two", &[("unused-import", 1)])] {
            let file = project.dir.join(folder).join("nested/Example.java");
            assert_eq!(codes(&client.open(&file, UNUSED_IMPORT)), expected, "{folder}");
            assert_eq!(codes(&client.change(&file, "class A { int; }")), [("none", 1)], "{folder}");
        }
        client.exit();
    }

    #[test]
    fn disable_nested_config() {
        let project = two_folders(&[("robusta.yaml", DENY), ("nested/robusta.yaml", ALLOW)]);
        let mut client = Client::with_options(&project, &json!({ "disableNestedConfig": true }));
        for (folder, expected) in [("one", &[("unused-import", 1)][..]), ("two", &[])] {
            let file = project.dir.join(folder).join("nested/Example.java");
            assert_eq!(codes(&client.open(&file, UNUSED_IMPORT)), expected, "{folder}");
        }
        client.exit();
    }

    #[test]
    fn fix_kind() {
        let fix = "Fix unused-import problem";
        let unsafe_fix = "Fix unused-import problem (unsafe)";
        let silence = "Disable unused-import for this line";
        let all = ["source.fixAll.robusta", "source.fixAllUnsafe.robusta"];
        for (fix_kind, quick_fixes, fix_all) in [
            ("none", &[silence, silence][..], [0, 0]),
            ("safe", &[fix, silence, silence], [1, 0]),
            ("unsafe", &[fix, silence, unsafe_fix, silence], [1, 1]),
        ] {
            let project = two_folders(&[]);
            let mut client = Client::with_options(&project, &json!({ "fixKind": fix_kind }));
            for (folder, quick_fixes, fix_all) in [
                ("one", quick_fixes, fix_all),
                ("two", &[fix, silence, unsafe_fix, silence][..], [1, 1]),
            ] {
                let file = project.dir.join(folder).join("Example.java");
                assert_eq!(client.open(&file, TWO_FIXES).len(), 2);
                let titles = client.action_titles(&file, "quickfix");
                assert_eq!(titles, quick_fixes, "{fix_kind} {folder}");
                let counts = all.map(|kind| client.action_titles(&file, kind).len());
                assert_eq!(counts, fix_all, "{fix_kind} {folder}");
            }
            client.exit();
        }
    }

    #[test]
    fn format_enable() {
        let project = two_folders(&[]);
        let mut client = Client::with_options(&project, &json!({ "format.enable": false }));
        for (folder, formats) in [("one", false), ("two", true)] {
            let file = project.dir.join(folder).join("Example.java");
            assert_eq!(codes(&client.open(&file, UNFORMATTED)), [("unused-import", 2)]);
            assert_eq!(client.format(&file).is_array(), formats, "{folder}");
        }
        client.exit();
    }

    #[test]
    fn lint_enable() {
        // Without the linter, its baseline is of no interest.
        let project = two_folders(&[]);
        project.write("one/robusta-suppressions.json", "nonsense");
        let mut client = Client::with_options(&project, &json!({ "lint.enable": false }));
        for (folder, expected) in [("one", &[][..]), ("two", &[("unused-import", 2)])] {
            let file = project.dir.join(folder).join("Example.java");
            assert_eq!(codes(&client.open(&file, UNFORMATTED)), expected, "{folder}");
            assert!(client.format(&file).is_array(), "{folder}");
            for kind in ["quickfix", "source.fixAll.robusta"] {
                let lints = !client.action_titles(&file, kind).is_empty();
                assert_eq!(lints, !expected.is_empty(), "{folder} {kind}");
            }
        }
        client.exit();
    }

    #[test]
    fn rules_customization_severity() {
        for (severity, shown) in [
            ("off", None),
            ("hint", Some(4)),
            ("info", Some(3)),
            ("warn", Some(2)),
            ("error", Some(1)),
        ] {
            let project = two_folders(&[
                ("robusta.yaml", DENY),
                ("off/robusta.yaml", ALLOW),
                // The error in `Hidden.java` is allowed.
                (
                    "robusta-suppressions.json",
                    r#"{ "Hidden.java": { "unused-import": { "count": 1 } } }"#,
                ),
            ]);
            let options = json!({ "rulesCustomization": {
                "unused-import": { "severity": severity },
            } });
            let mut client = Client::with_options(&project, &options);
            for (folder, shown, hidden) in
                [("one", shown, shown.map(|_| 3)), ("two", Some(1), Some(3))]
            {
                for (file, expected) in [
                    ("Example.java", shown),
                    ("Hidden.java", hidden),
                    // The configuration turns the rule off.
                    ("off/Example.java", None),
                ] {
                    let file = project.dir.join(folder).join(file);
                    let diagnostics = client.open(&file, UNUSED_IMPORT);
                    let expected = expected.map(|severity| ("unused-import", severity));
                    assert_eq!(
                        codes(&diagnostics),
                        Vec::from_iter(expected),
                        "{severity} {file:?}"
                    );
                    let actions = client.action_titles(&file, "quickfix");
                    assert_eq!(actions.is_empty(), expected.is_none(), "{severity} {file:?}");
                }
                let file = project.dir.join(folder).join("Example.java");
                let actions = client.action_titles(&file, "source.fixAll.robusta");
                assert_eq!(actions.is_empty(), shown.is_none(), "{severity} {folder}");
            }
            client.exit();
        }
    }

    #[test]
    fn rules_customization_autofix() {
        let project = two_folders(&[]);
        let options = json!({ "rulesCustomization": { "unused-import": { "autofix": false } } });
        let mut client = Client::with_options(&project, &options);
        let text = "import java.util.List;;\n\nclass Example {}\n";
        for (folder, fixed) in [
            ("one", "import java.util.List;\n\nclass Example {}\n"),
            ("two", "\n\nclass Example {}\n"),
        ] {
            let file = project.dir.join(folder).join("Example.java");
            let diagnostics = client.open(&file, text);
            let expected = [("unused-import", 2), ("redundant-semicolons", 2)];
            assert_eq!(codes(&diagnostics), expected, "{folder}");
            // The finding still has its own fix.
            let titles = client.action_titles(&file, "quickfix");
            assert!(titles.contains(&"Fix unused-import problem".to_owned()), "{titles:?}");
            let edits = client.fix_all(&file, "source.fixAll.robusta");
            assert_eq!(apply_edit(text, &edits), fixed, "{folder}");
        }
        client.exit();
    }

    #[test]
    fn run_on_save() {
        let project = two_folders(&[]);
        let mut client = Client::with_options(&project, &json!({ "run": "onSave" }));
        let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder).join("Example.java"));
        for file in [&one, &two] {
            assert_eq!(client.open(file, "class Example {}\n"), [] as [Value; 0]);
        }
        client.send_change(&one, UNUSED_IMPORT);
        // The next message is the answer: no diagnostics follow the change, and the fix is made in
        // the text that the editor holds.
        let titles = client.action_titles(&one, "quickfix");
        assert_eq!(titles, ["Fix unused-import problem", "Disable unused-import for this line"]);
        let actions = client.code_actions(&one, "source.fixAll.robusta");
        let edits = &actions[0]["edit"]["documentChanges"][0];
        assert_eq!(edits["textDocument"]["version"], 2);
        assert_eq!(apply_edit(UNUSED_IMPORT, &edits["edits"]), "\nclass Example {}\n");
        client.send_save(&one);
        assert_eq!(codes(&client.receive_diagnostics(&one)), [("unused-import", 2)]);

        assert_eq!(codes(&client.change(&two, UNUSED_IMPORT)), [("unused-import", 2)]);
        // Nothing follows the save.
        client.send_save(&two);
        assert_eq!(client.action_titles(&two, "quickfix").len(), 2);
        client.exit();
    }

    #[test]
    fn unused_suppressions() {
        for (config, value, one, two) in [
            ("", "deny", Some(1), None),
            ("", "warn", Some(2), None),
            ("lint:\n  options:\n    report-unused-suppressions: deny\n", "allow", None, Some(1)),
        ] {
            let project = two_folders(&[("robusta.yaml", config)]);
            let mut client =
                Client::with_options(&project, &json!({ "unusedSuppressions": value }));
            for (folder, expected) in [("one", one), ("two", two)] {
                let file = project.dir.join(folder).join("Example.java");
                let text = "// robusta-disable-next-line unused-import\nclass Example {}\n";
                let diagnostics = client.open(&file, text);
                let severities = diagnostics.iter().map(|diagnostic| &diagnostic["severity"]);
                assert!(severities.eq(expected.map(Value::from).iter()), "{value} {folder}");
            }
            client.exit();
        }
    }

    #[test]
    fn a_change_takes_effect_in_the_open_files() {
        let project = two_folders(&[("robusta.yaml", DENY)]);
        let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder));
        let mut client = Client::initialize(
            &[&one, &two],
            &json!({ "workspace": { "configuration": true } }),
            &Value::Null,
        );
        let answer = |client: &mut Client, options: &Value| {
            let request = client.receive();
            assert_eq!(request["method"], "workspace/configuration", "{request}");
            client.send(&json!({ "id": request["id"], "result": [options, null] }));
        };
        answer(&mut client, &json!({ "run": "onSave" }));
        let [one, two] = [one, two].map(|folder| folder.join("Example.java"));
        for file in [&one, &two] {
            assert_eq!(codes(&client.open(file, UNUSED_IMPORT)), [("unused-import", 1)]);
        }

        for (options, expected) in [
            (
                json!({ "rulesCustomization": { "unused-import": { "severity": "hint" } } }),
                &[("unused-import", 4)][..],
            ),
            (json!({ "lint.enable": false }), &[]),
            (json!(null), &[("unused-import", 1)]),
        ] {
            client.send(&json!({
                "method": "workspace/didChangeConfiguration", "params": { "settings": null },
            }));
            answer(&mut client, &options);
            assert_eq!(codes(&client.receive_diagnostics(&one)), expected, "{options}");
        }
        // The other file has been left alone.
        assert_eq!(client.format(&two), Value::Null);
        client.exit();
    }
}

/// The editor announces files that changed on disk.
mod watched_files {
    use super::*;

    const TWO_UNUSED: &str = "import java.util.List;\nimport java.util.Map;\n\nclass Example {}\n";
    const DENIED: &[(&str, u64)] = &[("unused-import", 1), ("unused-import", 1)];
    const HIDDEN: &[(&str, u64)] = &[("unused-import", 3), ("unused-import", 3)];

    fn baseline(count: u64) -> String {
        json!({ "nested/Example.java": { "unused-import": { "count": count } } }).to_string()
    }

    /// Write `content` to `file`, or delete the file without it, and tell the server.
    fn change_file(client: &mut Client, project: &TempProject, file: &str, content: Option<&str>) {
        let path = project.dir.join(file);
        let kind = if let Some(content) = content {
            let kind = if path.exists() { 2 } else { 1 };
            project.write(file, content);
            kind
        } else {
            std::fs::remove_file(&path).expect("delete the file");
            3
        };
        client.send(&json!({
            "method": "workspace/didChangeWatchedFiles",
            "params": { "changes": [{ "uri": file_uri(&path), "type": kind }] },
        }));
    }

    /// Receive the diagnostics that `file` has after a change, and the error that the server shows
    /// with them if `shows_error`.
    fn receive_change(client: &mut Client, file: &Path, shows_error: bool) -> Vec<Value> {
        let mut diagnostics = None;
        let mut error = None;
        for _ in 0..=usize::from(shows_error) {
            let mut message = client.receive();
            match message["method"].as_str() {
                Some("textDocument/publishDiagnostics") => {
                    assert_eq!(message["params"]["uri"], file_uri(file));
                    diagnostics = Some(message["params"]["diagnostics"].take());
                }
                Some("workspace/diagnostic/refresh") => {
                    client.send(&json!({ "id": message["id"], "result": null }));
                }
                Some("window/showMessage") => error = Some(message),
                _ => panic!("{message}"),
            }
        }
        assert_eq!(error.is_some(), shows_error);
        match diagnostics {
            Some(diagnostics) => serde_json::from_value(diagnostics).expect("diagnostics"),
            None => client.pull(file),
        }
    }

    #[test]
    fn a_change_takes_effect_in_the_open_files() {
        for capabilities in [json!({}), pull_capabilities()] {
            let project = TempProject::new();
            for folder in ["one", "two"] {
                project.write(&format!("{folder}/robusta.yaml"), DENY);
                project.write(&format!("{folder}/nested/Other.java"), "");
            }
            let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder));
            let mut client = Client::with_capabilities(&[&one, &two], &capabilities);
            let [one, two] = [one, two].map(|folder| folder.join("nested/Example.java"));
            for file in [&one, &two] {
                client.send_open(file, TWO_UNUSED);
                let diagnostics = if capabilities["workspace"].is_null() {
                    client.receive_diagnostics(file)
                } else {
                    client.pull(file)
                };
                assert_eq!(codes(&diagnostics), DENIED);
            }

            for (file, content, expected) in [
                ("robusta.yaml", Some(ALLOW), &[][..]),
                ("robusta.yaml", Some(DENY), DENIED),
                ("robusta.yaml", None, &[("unused-import", 2), ("unused-import", 2)]),
                ("robusta.yaml", Some(DENY), DENIED),
                ("nested/robusta.yaml", Some(ALLOW), &[]),
                ("nested/robusta.yaml", None, DENIED),
                (".gitignore", Some("Example.java\n"), &[]),
                (".gitignore", Some("Other.java\n"), DENIED),
                (".git/info/exclude", Some("Example.java\n"), &[]),
                (".git/info/exclude", None, DENIED),
                ("robusta-suppressions.json", Some(&baseline(2)), HIDDEN),
                ("robusta-suppressions.json", Some(&baseline(1)), DENIED),
                ("robusta-suppressions.json", Some(&baseline(2)), HIDDEN),
                ("robusta-suppressions.json", None, DENIED),
            ] {
                change_file(&mut client, &project, &format!("one/{file}"), content);
                let diagnostics = receive_change(&mut client, &one, false);
                assert_eq!(codes(&diagnostics), expected, "{file} {content:?}");
            }
            for (file, corrected) in
                [("robusta.yaml", DENY), ("robusta-suppressions.json", &baseline(3))]
            {
                let file = format!("one/{file}");
                change_file(&mut client, &project, &file, Some("nonsense: 1\n"));
                assert_eq!(receive_change(&mut client, &one, true), [] as [Value; 0], "{file}");
                change_file(&mut client, &project, &file, Some(corrected));
                assert!(!receive_change(&mut client, &one, false).is_empty(), "{file}");
            }

            // The other folder has been left alone.
            assert_eq!(client.format(&two), Value::Null);
            client.exit();
        }
    }

    #[test]
    fn a_changed_editorconfig_formats_anew() {
        let project = TempProject::new();
        let file = project.write("nested/A.java", "");
        let mut client = Client::new(&[&project.dir]);
        client.open(&file, "class A {\n  int a;\n}\n");
        assert_eq!(client.format(&file), Value::Null);
        change_file(
            &mut client,
            &project,
            "nested/.editorconfig",
            Some("[*.java]\nindent_size = 3\n"),
        );
        client.receive_diagnostics(&file);
        assert!(client.format(&file).is_array());
        client.exit();
    }

    #[test]
    fn a_changed_config_path_affects_the_folders_that_name_it() {
        let project = TempProject::new();
        project.write("one/Other.java", "");
        project.write("two/Other.java", "");
        project.write("shared.yaml", DENY);
        let mut client = Client::with_options(&project, &json!({ "configPath": "../shared.yaml" }));
        let [one, two] = ["one", "two"].map(|folder| project.dir.join(folder).join("Example.java"));
        assert_eq!(codes(&client.open(&one, UNUSED_IMPORT)), [("unused-import", 1)]);
        assert_eq!(codes(&client.open(&two, UNUSED_IMPORT)), [("unused-import", 2)]);

        change_file(&mut client, &project, "shared.yaml", Some(ALLOW));
        assert_eq!(receive_change(&mut client, &one, false), [] as [Value; 0]);
        change_file(&mut client, &project, "shared.yaml", None);
        assert_eq!(receive_change(&mut client, &one, true), [] as [Value; 0]);
        change_file(&mut client, &project, "shared.yaml", Some(DENY));
        let diagnostics = receive_change(&mut client, &one, false);
        assert_eq!(codes(&diagnostics), [("unused-import", 1)]);
        client.format(&two);
        client.exit();
    }

    /// The files of a folder inside another one use its configuration, but not its baseline.
    #[test]
    fn a_change_above_a_workspace_folder() {
        let project = TempProject::new();
        project.write("outer/inner/Other.java", "");
        let [outer, inner] = ["outer", "outer/inner"].map(|folder| project.dir.join(folder));
        let mut client = Client::new(&[&outer, &inner]);
        let file = inner.join("Example.java");
        assert_eq!(codes(&client.open(&file, UNUSED_IMPORT)), [("unused-import", 2)]);

        change_file(&mut client, &project, "outer/robusta.yaml", Some(DENY));
        let diagnostics = receive_change(&mut client, &file, false);
        assert_eq!(codes(&diagnostics), [("unused-import", 1)]);
        change_file(&mut client, &project, "outer/robusta-suppressions.json", Some("{}"));
        client.format(&file);
        client.exit();
    }

    #[test]
    fn a_change_outside_every_folder() {
        let project = TempProject::new();
        project.write("folder/Other.java", "");
        project.write("outside/robusta.yaml", DENY);
        let mut client = Client::new(&[&project.dir.join("folder")]);
        let file = project.dir.join("outside/Example.java");
        assert_eq!(codes(&client.open(&file, UNUSED_IMPORT)), [("unused-import", 1)]);

        change_file(&mut client, &project, "outside/robusta.yaml", Some(ALLOW));
        assert_eq!(receive_change(&mut client, &file, false), [] as [Value; 0]);
        // Only the files directly in the directory belong to it.
        change_file(&mut client, &project, "outside/nested/robusta.yaml", Some(DENY));
        client.format(&file);
        client.exit();
    }
}
