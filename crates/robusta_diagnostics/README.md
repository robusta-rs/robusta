<!-- Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/README.md -->

# Robusta Diagnostics

Error reporting and diagnostic utilities for Java tooling.

## Overview

This crate provides comprehensive error handling and diagnostic reporting capabilities for Java tooling.

## Key Features

- **Rich diagnostics**: Detailed error messages with source context
- **Source highlighting**: Labeled source ranges underlined in the quoted source, in color on a terminal
- **Multiple error support**: Collect and report multiple errors at once
- **Built-in renderers**: Graphical terminal and machine-readable JSON output
- **Severity levels**: Support for errors, warnings, and informational messages

## Architecture

### Diagnostic Components

- **Message**: Primary error/warning description
- **Labels**: Highlight specific source locations
- **Help text**: Suggestions for fixing the issue
- **Source context**: Display relevant source code sections

### Error Flow

1. **Creation**: Tools create `RobustaDiagnostic` instances for problems
2. **Collection**: `DiagnosticService` counts each file's diagnostics and filters them for `--quiet` and `--silent`
3. **Formatting**: Rich terminal output with colors and context
4. **Reporting**: Display to users on the command line's standard output or standard error

The diagnostic system ensures consistent, high-quality error reporting across all Robusta tools.
