<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_language_server/README.md -->

# robusta_language_server

This crate provides an [LSP](https://microsoft.github.io/language-server-protocol/) Server which is used inside an editor or IDE. `robusta lsp` runs it over the standard streams.

## Server Capabilities

- [Text Document Synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_synchronization): `FULL`
- Workspace
  - [Workspace Folders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspaceFoldersServerCapabilities): `true`
  - File Operations: `false`
- [Workspace commands](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_executeCommand)
  - `robusta.fixAll`, requires `{ uri: URL }` as command argument. Does safe fixes in the `uri` file. Only when your client supports `workspace/applyEdit`.
- [Code Actions Provider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#codeActionKind):
  - `quickfix`
  - `source.fixAll.robusta`, applies every safe fix in the file. `source.fixAll` does the same.
  - `source.fixAllUnsafe.robusta`, applies every fix in the file, safe or unsafe. Only used when the `CodeActionContext#only` contains `source.fixAllUnsafe.robusta`.
- [Diagnostic Provider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_pullDiagnostics)
  - Only when your client supports it and [Diagnostics Refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#diagnostic_refresh)
- [DocumentFormattingProvider](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_formatting)

## Workspace Options

These options can be passed with [initialize](#initialize), [workspace/didChangeConfiguration](#workspacedidchangeconfiguration) and [workspace/configuration](#workspaceconfiguration). Each workspace folder has its own. A missing or invalid option has its default. A file outside every workspace folder has the default options.

| Option Key            | Value(s)                                    | Default    | Description                                                                                                                                                      |
| --------------------- | ------------------------------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `configPath`          | `<string>` \| `null`                        | `null`     | Path to a Robusta configuration file, relative to the workspace folder. Passing a string will disable nested configuration. An empty string is treated as `null` |
| `disableNestedConfig` | `false` \| `true`                           | `false`    | Disables nested configuration, so that the workspace folder's main configuration is used for every file.                                                         |
| `fixKind`             | [fixKind values](#fixkind-values)           | `"unsafe"` | The fixes that the server offers, in every code action and command. It does not affect the action that silences a finding.                                       |
| `format.enable`       | `true` \| `false`                           | `true`     | Formats files. With `false` the server only lints.                                                                                                               |
| `lint.enable`         | `true` \| `false`                           | `true`     | Lints files. With `false` the server only formats.                                                                                                               |
| `rulesCustomization`  | `Map<string, RuleCustomization>`            | `<empty>`  | Changes how the editor shows and fixes the findings of a rule. The map key is the rule name, example: `unused-import`. It turns on no rule that is off.          |
| `unusedSuppressions`  | `"allow"` \| `"warn"` \| `"deny"` \| `null` | `null`     | Defines how suppression comments that silence no finding should be reported. When `null`, the configuration's `lint.options.report-unused-suppressions` is used. |
| Diagnostic Push Mode  |                                             |            |                                                                                                                                                                  |
| `run`                 | `"onSave"` \| `"onType"`                    | `"onType"` | Should the server lint the files when the user is typing or saving. Only applies to push mode clients; pull mode clients request diagnostics themselves.         |

### `fixKind` values:

- `"none"`
- `"safe"`
- `"unsafe"` (default), safe and unsafe fixes

### `RuleCustomization` struct:

```ts
interface RuleCustomization {
  // overriding the rule severity, when "off", the rule will not output diagnostics or fixes.
  // an error that the baseline allows is shown as information, unless this is "off".
  severity?: "off" | "hint" | "info" | "warn" | "error";

  // allows to disable the autofix for a specific rule, even when the rule has a fix and the workspace `fixKind` allows it.
  // the code action `quickfix` will still be available, but `source.fixAll.robusta`, `source.fixAllUnsafe.robusta` and
  // `robusta.fixAll` will ignore the rule.
  autofix?: boolean;
}
```

## Diagnostics Modes

Depending on the client, the server will push diagnostics, or will wait for a pull request from the client.
The server will prefer pull diagnostics when the client supports it and is also supporting [workspace/diagnostic/refresh](#workspacediagnosticrefresh).

## Supported LSP Specifications from Server

### [initialize](https://microsoft.github.io/language-server-protocol/specification#initialize)

Returns the [Server Capabilities](#server-capabilities).\
The client can pass the workspace options like following:

```json
{
  "initializationOptions": [
    {
      "workspaceUri": "file://workspace-directory",
      "options": {
        "configPath": null,
        "disableNestedConfig": false,
        "fixKind": "unsafe",
        "format.enable": true,
        "lint.enable": true,
        "rulesCustomization": {},
        "run": "onType",
        "unusedSuppressions": null
      }
    }
  ]
}
```

### [initialized](https://microsoft.github.io/language-server-protocol/specification#initialized)

When the client did not pass the workspace options in [initialize](#initialize), the server will request them for every workspace folder with [workspace/configuration](#workspaceconfiguration).
The server will tell the client with [client/registerCapability](#clientregistercapability) to watch the files that decide what it reports:

- `robusta.yaml`, or the file that `configPath` names
- `.editorconfig`
- `.gitignore` and `.git/info/exclude`
- `robusta-suppressions.json`

### [shutdown](https://microsoft.github.io/language-server-protocol/specification#shutdown)

When the server is using [Push Mode](#diagnostics-modes), it will reset the diagnostics that it sent, with one or more [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notifications to the client.

### Workspace

#### [workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specification#workspace_didChangeConfiguration)

The client can pass the workspace options like following:

```json
{
  "settings": [
    {
      "workspaceUri": "file://workspace-directory",
      "options": {
        "configPath": null,
        "disableNestedConfig": false,
        "fixKind": "unsafe",
        "format.enable": true,
        "lint.enable": true,
        "rulesCustomization": {},
        "run": "onType",
        "unusedSuppressions": null
      }
    }
  ]
}
```

When the client does not pass workspace options, the server will request them with [workspace/configuration](#workspaceconfiguration).
A workspace folder that is not in the list keeps its options.
When `configPath` or `disableNestedConfig` changed, the server will tell the client with [client/unregisterCapability](#clientunregistercapability) and [client/registerCapability](#clientregistercapability) to watch other files.

When the options of a workspace folder changed and the server is using [Push Mode](#diagnostics-modes),
the server will revalidate the diagnostics for the open files of that folder and send one or more [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notifications to the client.
When the server is using [Pull Mode](#diagnostics-modes),
the server will tell the client to revalidate all diagnostics with [`workspace/diagnostic/refresh`](#workspacediagnosticrefresh).

#### [workspace/didChangeWatchedFiles](https://microsoft.github.io/language-server-protocol/specification#workspace_didChangeWatchedFiles)

The server expects this notification when one of the [watched files](#initialized) is changed, added or deleted.
For each workspace folder that the change affects, it will read those files again.
When the server is using [Push Mode](#diagnostics-modes),
the server will revalidate the diagnostics for the open files of those folders and send one or more [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notifications to the client.
When the server is using [Pull Mode](#diagnostics-modes),
the server will tell the client to revalidate all diagnostics with [`workspace/diagnostic/refresh`](#workspacediagnosticrefresh).

#### [workspace/didChangeWorkspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_didChangeWorkspaceFolders)

The server expects this notification when adding or removing workspace folders.
The server will request the options of the added folders with [workspace/configuration](#workspaceconfiguration), if the client supports it.
The server will tell the client with [client/registerCapability](#clientregistercapability) to watch the files of the added folders, and with [client/unregisterCapability](#clientunregistercapability) to stop watching those of the removed ones.
When the server is using [Push Mode](#diagnostics-modes),
the server will revalidate the diagnostics for all open files and send one or more [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notifications to the client.
When the server is using [Pull Mode](#diagnostics-modes),
the server will tell the client to revalidate all diagnostics with [`workspace/diagnostic/refresh`](#workspacediagnosticrefresh).

#### [workspace/executeCommand](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_executeCommand)

Executes a [Command](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_executeCommand) if it exists. See [Server Capabilities](#server-capabilities)

### TextDocument

#### [textDocument/didOpen](https://microsoft.github.io/language-server-protocol/specification#textDocument_didOpen)

The server will cache the internal content of the text document.
When the server is using [Push Mode](#diagnostics-modes), the server will validate the text document and send a [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notification to the client.
For the first open file of a directory outside every workspace folder, the server will also tell the client with [client/registerCapability](#clientregistercapability) to watch the files of that directory.

#### [textDocument/didSave](https://microsoft.github.io/language-server-protocol/specification#textDocument_didSave)

When the server is using [Push Mode](#diagnostics-modes) and option `run` is set to `onSave`,
the server will validate the text document and send a [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notification to the client.

#### [textDocument/didChange](https://microsoft.github.io/language-server-protocol/specification#textDocument_didChange)

The server will cache the internal content of the text document.
When the server is using [Push Mode](#diagnostics-modes) and option `run` is set to `onType`,
the server will validate the text document and send a [textDocument/publishDiagnostics](#textdocumentpublishdiagnostics) notification to the client.

#### [textDocument/didClose](https://microsoft.github.io/language-server-protocol/specification#textDocument_didClose)

It will remove the cached content. For the last open file of a directory outside every workspace folder, it will also reset the diagnostics of that directory and stop watching its files.

#### [textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specification#textDocument_codeAction)

Returns a list of [CodeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_codeAction)

#### [textDocument/diagnostic](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_diagnostic)

Should only be used when the server is using the [Pull Mode](#diagnostics-modes) for diagnostics.
The server will lint the file and report the diagnostics back to the client.

#### [textDocument/formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_formatting)

Returns a list of [TextEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textEdit)

## Optional LSP Specifications from Client

### Client

#### [client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#client_registerCapability)

The server will send this request to watch for specific files. The method `workspace/didChangeWatchedFiles` will be used with custom `registerOptions`.
It will only be sent when the `ClientCapabilities` has `workspace.didChangeWatchedFiles.dynamicRegistration` set to true.

#### [client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#client_unregisterCapability)

The server will send this request to stop watching for specific files. The `id` will match from [client/registerCapability](#clientregistercapability).

### TextDocument

#### [textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_publishDiagnostics)

When the server is using [Push Mode](#diagnostics-modes) it will lint the file [onOpen](#textdocumentdidopen) and [onChange](#textdocumentdidchange) or [onSave](#textdocumentdidsave)
(depending on the options the client passed).

### Window

#### [window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#window_showMessage)

The server will send this notification when a configuration file or the baseline has an error, or when it fails to read a file.

### Workspace

#### [workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_applyEdit)

The server will send this request to apply the edit of a [workspace command](#workspaceexecutecommand).

#### [workspace/diagnostic/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#diagnostic_refresh)

When the server is using the [Pull Mode](#diagnostics-modes) it will request the client sometimes to re-pull the diagnostics.
This will happen when changing watched files, workspace folders or their options.

#### [workspace/configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#workspace_configuration)

The server will request the options of workspace folders, with the section `robusta_language_server`. The server expects the received items to match the order of the requested items.
Only will be requested when the `ClientCapabilities` has `workspace.configuration` set to true.

The client can return a response like:

```json
[
  {
    "configPath": null,
    "disableNestedConfig": false,
    "fixKind": "unsafe",
    "format.enable": true,
    "lint.enable": true,
    "rulesCustomization": {},
    "run": "onType",
    "unusedSuppressions": null
  }
]
```
