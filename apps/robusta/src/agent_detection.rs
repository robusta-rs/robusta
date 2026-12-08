// Adapted from https://github.com/oxc-project/oxc/blob/d7d644ecaadf63745038baf9d197604fcca51c17/apps/oxlint/src/agent_detection.rs

use std::env;

pub fn is_agent() -> bool {
    [
        "AI_AGENT",
        "CLAUDECODE",
        "CLAUDE_CODE",
        "REPL_ID",
        "GEMINI_CLI",
        "CODEX_SANDBOX",
        "CODEX_THREAD_ID",
        "COPILOT_CLI",
        "OPENCODE",
        "JUNIE_DATA",
        "JUNIE_SHIM_PATH",
        "CURSOR_AGENT",
    ]
    .iter()
    .any(|key| env::var_os(key).is_some_and(|value| !value.is_empty()))
        || env::var_os("PATH").is_some_and(|path| {
            let path = path.to_string_lossy();
            path.contains(".pi/agent") || path.contains(r".pi\agent")
        })
        || env_contains("EDITOR", "devin")
        || env_contains("TERM_PROGRAM", "kiro")
}

fn env_contains(key: &str, needle: &str) -> bool {
    env::var_os(key).is_some_and(|value| value.to_string_lossy().contains(needle))
}
