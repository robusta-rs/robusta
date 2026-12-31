use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde_json::{Value, json};

use crate::support::*;

const UNUSED_IMPORT: &str = "import java.util.List;\n\nclass Example {}\n";

/// An editor that talks to `robusta lsp`.
struct Client {
    server: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Client {
    /// Start a server and initialize it with `workspace_folders`.
    fn new(workspace_folders: &[&Path]) -> Self {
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
            "params": { "processId": null, "capabilities": {}, "workspaceFolders": folders },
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
        self.send(&json!({
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": file_uri(file), "languageId": "java", "version": 1, "text": text,
            } },
        }));
        self.receive_diagnostics(file)
    }

    fn change(&mut self, file: &Path, text: &str) -> Vec<Value> {
        self.send(&json!({
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": file_uri(file), "version": 2 },
                "contentChanges": [{ "text": text }],
            },
        }));
        self.receive_diagnostics(file)
    }

    fn receive_diagnostics(&mut self, file: &Path) -> Vec<Value> {
        let mut message = self.receive();
        assert_eq!(message["method"], "textDocument/publishDiagnostics", "{message}");
        assert_eq!(message["params"]["uri"], file_uri(file));
        serde_json::from_value(message["params"]["diagnostics"].take()).expect("diagnostics")
    }

    /// Request the edits that format `file`.
    fn format(&mut self, file: &Path) -> Value {
        self.send(&json!({
            "id": 3,
            "method": "textDocument/formatting",
            "params": {
                "textDocument": { "uri": file_uri(file) },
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
