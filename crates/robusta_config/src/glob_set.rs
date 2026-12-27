// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_config/src/glob_set.rs

use std::path::is_separator;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

/// Glob patterns relative to the directory containing `robusta.yaml`. `*` does
/// not cross `/`, `**` does, and a pattern without `/` matches a name at any depth.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, JsonSchema)]
pub struct GlobSet(Vec<String>);

impl<'de> Deserialize<'de> for GlobSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_new(Vec::<String>::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl GlobSet {
    /// # Errors
    ///
    /// Returns the message for the first pattern that is not a valid glob.
    pub fn try_new(patterns: Vec<String>) -> Result<Self, String> {
        for pattern in &patterns {
            fast_glob::validate(pattern)
                .map_err(|err| format!("invalid glob pattern {pattern:?}: {err}"))?;
        }
        Ok(Self(patterns))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn is_match(&self, path: &str) -> bool {
        self.0.iter().any(|pattern| matches_pattern(pattern, path))
    }
}

/// Match `path` against a pattern as the user wrote it.
fn matches_pattern(pattern: &str, path: &str) -> bool {
    if pattern.contains('/') {
        return fast_glob::glob_match(pattern.strip_prefix("./").unwrap_or(pattern), path);
    }
    // A leading `!` negates a glob with a `/` but is an ordinary character in a name.
    let glob = pattern.trim_start_matches('!');
    let marks = &pattern[..pattern.len() - glob.len()];
    let name = path.rsplit(is_separator).next().unwrap_or(path);
    name.strip_prefix(marks).is_some_and(|name| fast_glob::glob_match(glob, name))
}

#[cfg(test)]
mod tests {
    use super::GlobSet;

    fn glob_set(patterns: &[&str]) -> GlobSet {
        GlobSet::try_new(patterns.iter().map(ToString::to_string).collect()).unwrap()
    }

    #[test]
    fn matches_relative_paths() {
        let names = glob_set(&["*.java"]);
        assert!(names.is_match("Foo.java"));
        assert!(names.is_match("src/main/Foo.java"));
        assert!(!names.is_match("Foo.kt"));
        #[cfg(windows)]
        assert!(names.is_match(r"src\main\Foo.java"));

        let exclamation_mark = glob_set(&["!Foo.java"]);
        assert!(exclamation_mark.is_match("src/!Foo.java"));
        assert!(!exclamation_mark.is_match("src/Bar.java"));

        let top_level = glob_set(&["src/*.java"]);
        assert!(top_level.is_match("src/Foo.java"));
        assert!(!top_level.is_match("src/main/Foo.java"));

        let nested = glob_set(&["src/**/*.java"]);
        assert!(nested.is_match("src/Foo.java"));
        assert!(nested.is_match("src/main/Foo.java"));

        let dot_slash = glob_set(&["./Foo.java"]);
        assert!(dot_slash.is_match("Foo.java"));
        assert!(!dot_slash.is_match("src/Foo.java"));
    }

    #[test]
    fn serializes_patterns_as_written() {
        let globs = glob_set(&["./Foo.java", "Bar.java"]);
        assert_eq!(
            serde_json::to_value(&globs).unwrap(),
            serde_json::json!(["./Foo.java", "Bar.java"])
        );
    }

    #[test]
    fn rejects_invalid_patterns() {
        let err = GlobSet::try_new(vec!["*.java".into(), "src/**/*.{java,kt".into()]).unwrap_err();
        assert!(err.starts_with("invalid glob pattern \"src/**/*.{java,kt\": "), "{err}");
    }
}
