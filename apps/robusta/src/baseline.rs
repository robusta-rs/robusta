use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::path::{Component, Path, PathBuf};

use robusta_diagnostics::{RobustaDiagnostic, Severity};
use robusta_linter::{
    LintDiagnostic,
    rules::{self, RuleEnum},
};
use rustc_hash::FxHashSet;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::walk::SelectedFile;

pub const FILE_NAME: &str = "robusta-suppressions.json";

/// What a run does with the baseline besides enforcing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Hide the findings each allowance covers and report the rest.
    Enforce,
    /// `--suppress-all`: record the errors that remain in each analyzed file.
    SuppressAll,
    /// `--prune-suppressions`: lower each settled allowance to the errors left.
    Prune,
}

/// Allowed error counts per file key, then per rule ID.
/// Counts do not distinguish old findings from new ones.
type Allowances = BTreeMap<String, BTreeMap<&'static str, usize>>;

/// The baseline one run reads.
pub struct Baseline {
    mode: Mode,
    /// The directory whose baseline this is, normalized like selected file paths.
    root: PathBuf,
    file_exists: bool,
    allowances: Allowances,
}

impl Baseline {
    /// Read and validate the baseline of `root`. `None` means nothing to enforce or write.
    ///
    /// # Errors
    ///
    /// Returns a message when the file cannot be read or is malformed.
    pub fn load(root: PathBuf, mode: Mode) -> Result<Option<Self>, String> {
        let contents = match std::fs::read(root.join(FILE_NAME)) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{FILE_NAME}: {error}")),
        };
        let file_exists = contents.is_some();
        let allowances = match &contents {
            Some(bytes) => parse(bytes).map_err(|error| format!("{FILE_NAME}: {error}"))?,
            None if mode == Mode::SuppressAll => Allowances::new(),
            None => return Ok(None),
        };
        Ok(Some(Self { mode, root, file_exists, allowances }))
    }

    /// Record the file's counts, and move the errors its allowances cover out of
    /// `diagnostics`.
    ///
    /// A file outside the root is left alone and records nothing.
    pub fn apply(
        &self,
        path: &Path,
        diagnostics: &mut Vec<LintDiagnostic>,
    ) -> Option<(FileRecord, Vec<LintDiagnostic>)> {
        let key = self.key(path)?;
        let allowed = self.allowances.get(&key);
        if allowed.is_none() && self.mode != Mode::SuppressAll {
            return None;
        }
        let found = count_errors(diagnostics);
        let allowance = |rule| allowed.and_then(|allowed| allowed.get(rule)).copied();
        let covered =
            |rule| self.mode == Mode::SuppressAll || found[rule] <= allowance(rule).unwrap_or(0);
        let hidden = diagnostics
            .extract_if(.., |diagnostic| baselined_rule(diagnostic).is_some_and(covered))
            .collect();
        let exceeded =
            found.keys().filter(|rule| allowance(rule).is_some() && !covered(rule)).count();
        let stale = allowed
            .into_iter()
            .flatten()
            .map(|(&rule, &allowed)| (rule, allowed, found.get(rule).copied().unwrap_or(0)))
            .filter(|(_, allowed, found)| found < allowed)
            .map(|(rule, allowed, found)| Stale { rule, allowed, found: Some(found) })
            .collect();
        Some((FileRecord { key, found, exceeded, stale }, hidden))
    }

    /// The rules that have an allowance for the file at `path`.
    pub fn allowed_rules(&self, path: &Path) -> Vec<&'static str> {
        self.allowance(path).map_or_default(|allowed| allowed.keys().copied().collect())
    }

    /// Whether an edit of the file at `path`, whose diagnostics were `before` and are `after`,
    /// leaves more or fewer errors than an allowance that they matched.
    pub fn is_broken_by(
        &self,
        path: &Path,
        before: &[LintDiagnostic],
        after: &[LintDiagnostic],
    ) -> bool {
        let Some(allowed) = self.allowance(path) else { return false };
        let [before, after] = [before, after].map(count_errors);
        allowed.iter().any(|(rule, allowed)| {
            before.get(rule) == Some(allowed) && after.get(rule) != Some(allowed)
        })
    }

    fn allowance(&self, path: &Path) -> Option<&BTreeMap<&'static str, usize>> {
        self.allowances.get(&self.key(path)?)
    }

    /// The deleted files the baseline still names, in path order, or none unless
    /// the run prunes, since no other mode checks their allowances. The
    /// `selected` files exist, so only the others are looked up on disk.
    pub fn deleted_files(&self, selected: &[SelectedFile]) -> Vec<(PathBuf, FileRecord)> {
        if self.mode != Mode::Prune {
            return Vec::new();
        }
        let selected: FxHashSet<_> = selected.iter().map(|file| file.path.as_path()).collect();
        let mut deleted: Vec<_> = self
            .allowances
            .iter()
            .map(|(key, allowed)| (self.root.join(key), key, allowed))
            .filter(|(path, ..)| !selected.contains(path.as_path()) && is_deleted(path))
            .map(|(path, key, allowed)| {
                let stale = allowed
                    .iter()
                    .map(|(&rule, &allowed)| Stale { rule, allowed, found: None })
                    .collect();
                (path, FileRecord { key: key.clone(), found: BTreeMap::new(), exceeded: 0, stale })
            })
            .collect();
        // Keys sort as text, which differs from path order around a `/`.
        deleted.sort_by(|(left, _), (right, _)| left.cmp(right));
        deleted
    }

    /// Find the contents to write, once every file has reported. An incomplete
    /// run writes nothing.
    pub fn settle(&self, records: Vec<FileRecord>, complete: bool) -> Settlement {
        let exceeded = records.iter().map(|record| record.exceeded).sum();
        if !complete || self.mode == Mode::Enforce {
            return Settlement { exceeded, update: None };
        }
        let mut next = self.allowances.clone();
        for FileRecord { key, found, .. } in records {
            let counts: BTreeMap<_, _> = if self.mode == Mode::Prune {
                let allowed = self.allowances[&key].iter();
                allowed
                    .filter_map(|(&rule, &allowed)| Some((rule, allowed.min(*found.get(rule)?))))
                    .collect()
            } else {
                found
            };
            if counts.is_empty() {
                next.remove(&key);
            } else {
                next.insert(key, counts);
            }
        }
        let changed = if self.file_exists { next != self.allowances } else { !next.is_empty() };
        Settlement { exceeded, update: changed.then_some(next) }
    }

    /// Replace the file with `allowances`.
    ///
    /// # Errors
    ///
    /// Returns a message when the file could not be written.
    pub fn write(&self, allowances: &Allowances) -> Result<&'static str, String> {
        std::fs::write(self.root.join(FILE_NAME), serialize(allowances))
            .map_err(|error| format!("failed to write {FILE_NAME}: {error}"))?;
        Ok(if self.file_exists { "updated" } else { "created" })
    }

    /// The path below the root with `/` separators, if a key can spell it.
    fn key(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.root).ok()?;
        let mut segments = Vec::new();
        for component in relative.components() {
            let Component::Normal(name) = component else { return None };
            segments.push(name.to_str().filter(|name| is_key_segment(name))?);
        }
        (!segments.is_empty()).then(|| segments.join("/"))
    }
}

/// Whether `path` is provably gone. A permission error is not proof.
fn is_deleted(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// What one analyzed or deleted file contributes to the run's verdict on the
/// baseline.
pub struct FileRecord {
    key: String,
    /// Error findings per rule after inline suppressions, before the baseline.
    found: BTreeMap<&'static str, usize>,
    /// Rules with an allowance this file exceeded.
    exceeded: usize,
    /// The file's obsolete allowances.
    stale: Vec<Stale>,
}

impl FileRecord {
    pub fn path(&self) -> &Path {
        Path::new(&self.key)
    }

    /// Whether the file no longer needs all of its allowances.
    pub fn is_obsolete(&self) -> bool {
        !self.stale.is_empty()
    }

    /// One error for each obsolete allowance.
    ///
    /// The errors have no label, so their messages name the path.
    pub fn diagnostics(&self) -> Vec<RobustaDiagnostic> {
        self.stale
            .iter()
            .map(|stale| {
                RobustaDiagnostic::error(stale.message(&self.key)).with_error_code(stale.rule)
            })
            .collect()
    }
}

/// The run's verdict on the baseline.
pub struct Settlement {
    /// File and rule pairs reported in full because they exceed an allowance.
    pub exceeded: usize,
    /// The allowances to write, when the run changed them.
    pub update: Option<Allowances>,
}

/// One allowance larger than the errors that remain.
struct Stale {
    rule: &'static str,
    allowed: usize,
    /// The errors that remain, or `None` when the file no longer exists.
    found: Option<usize>,
}

impl Stale {
    /// The message for the file `key` names.
    fn message(&self, key: &str) -> String {
        let Self { allowed, .. } = self;
        let errors = if *allowed == 1 { "error" } else { "errors" };
        let remaining = match self.found {
            None => "the file no longer exists".to_string(),
            Some(0) => "none remain".to_string(),
            Some(1) => "only 1 remains".to_string(),
            Some(found) => format!("only {found} remain"),
        };
        format!(
            "{key}: {FILE_NAME} allows {allowed} {errors}, but {remaining}; lower the allowance \
             with `--prune-suppressions`"
        )
    }
}

/// The errors of each rule that an allowance can govern.
fn count_errors(diagnostics: &[LintDiagnostic]) -> BTreeMap<&'static str, usize> {
    let mut found = BTreeMap::new();
    for rule in diagnostics.iter().filter_map(baselined_rule) {
        *found.entry(rule).or_default() += 1;
    }
    found
}

/// The rule whose allowance governs a finding: any rule's error, and no unused suppression.
fn baselined_rule(diagnostic: &LintDiagnostic) -> Option<&'static str> {
    let diagnostic = diagnostic.diagnostic();
    if diagnostic.severity != Severity::Error {
        return None;
    }
    rules::find_builtin_rule(diagnostic.code.as_deref()?).map(RuleEnum::name)
}

/// Whether `segment` can be one `/`-separated part of a key on this host.
///
/// `\` and `:` are part of a file name except on Windows, where they would
/// separate components or name a drive or stream.
fn is_key_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !(cfg!(windows) && segment.contains(['\\', ':']))
}

/// The serialized form of one allowance.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Count {
    count: usize,
}

/// A JSON object with unique keys. `serde_json` otherwise keeps the last duplicate.
struct UniqueMap<V>(BTreeMap<String, V>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for UniqueMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor<V>(PhantomData<V>);

        impl<'de, V: Deserialize<'de>> Visitor<'de> for UniqueVisitor<V> {
            type Value = UniqueMap<V>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, V>()? {
                    if entries.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate key `{key}`")));
                    }
                    entries.insert(key, value);
                }
                Ok(UniqueMap(entries))
            }
        }

        deserializer.deserialize_map(UniqueVisitor(PhantomData))
    }
}

fn parse(bytes: &[u8]) -> Result<Allowances, String> {
    let files: UniqueMap<UniqueMap<Count>> =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let mut allowances = Allowances::new();
    for (key, entries) in files.0 {
        if !key.split('/').all(is_key_segment) {
            return Err(format!(
                "`{key}` is not a relative path below the current directory with `/` separators"
            ));
        }
        if entries.0.is_empty() {
            return Err(format!("`{key}` lists no rules"));
        }
        let mut allowed = BTreeMap::new();
        for (rule, Count { count }) in entries.0 {
            let Some(rule) = rules::find_builtin_rule(&rule).map(RuleEnum::name) else {
                return Err(format!("`{key}`: `{rule}` is not a rule ID"));
            };
            if count == 0 {
                return Err(format!("`{key}`: the count for `{rule}` must be at least 1"));
            }
            allowed.insert(rule, count);
        }
        allowances.insert(key, allowed);
    }
    Ok(allowances)
}

fn serialize(allowances: &Allowances) -> String {
    let files: BTreeMap<_, BTreeMap<_, _>> = allowances
        .iter()
        .map(|(key, allowed)| {
            (key, allowed.iter().map(|(rule, &count)| (*rule, Count { count })).collect())
        })
        .collect();
    let mut contents =
        serde_json::to_string_pretty(&files).expect("string keys and integers always serialize");
    contents.push('\n');
    contents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_the_serialized_form_and_serialization_is_stable() {
        let text = "{\n  \"src/A.java\": {\n    \"modifier-order\": {\n      \"count\": 1\n    },\n    \"unused-import\": {\n      \"count\": 2\n    }\n  }\n}\n";
        let allowances = parse(text.as_bytes()).expect("well-formed baseline");
        assert_eq!(allowances["src/A.java"]["unused-import"], 2);
        assert_eq!(serialize(&allowances), text);
        assert_eq!(serialize(&Allowances::new()), "{}\n");
    }

    #[test]
    fn parse_rejects_malformed_baselines() {
        for (text, expected) in [
            ("[]", "invalid type"),
            ("{\"A.java\": {\"unused-import\": {\"count\": -1}}}", "invalid value"),
            ("{\"A.java\": {\"unused-import\": {\"count\": 1, \"extra\": 1}}}", "unknown field"),
            ("{\"A.java\": {\"unused-import\": {\"count\": 0}}}", "at least 1"),
            ("{\"A.java\": {}}", "lists no rules"),
            ("{\"A.java\": {\"no-such-rule\": {\"count\": 1}}}", "not a rule ID"),
            ("{\"A.java\": {\"unused-suppression\": {\"count\": 1}}}", "not a rule ID"),
            ("{\"A.java\": {\"unused-import\": {\"count\": 1}}, \"A.java\": {}}", "duplicate key"),
            (
                "{\"A.java\": {\"unused-import\": {\"count\": 1}, \"unused-import\": {\"count\": 2}}}",
                "duplicate key",
            ),
        ] {
            let error = parse(text.as_bytes()).expect_err(text);
            assert!(error.contains(expected), "{text}: {error}");
        }
        for key in ["", "/A.java", "../A.java", "src/../A.java", "./A.java", "src//A.java", "src/"]
        {
            let text = format!("{{\"{key}\": {{\"unused-import\": {{\"count\": 1}}}}}}");
            let error = parse(text.as_bytes()).expect_err(&text);
            assert!(error.contains("not a relative path"), "{key}: {error}");
        }
    }

    #[test]
    fn keys_follow_the_host_path_rules() {
        for key in ["Back\\Slash.java", "Colon:Name.java", "C:/A.java", "src\\..\\A.java"] {
            let allowances =
                Allowances::from([(key.to_string(), BTreeMap::from([("unused-import", 1)]))]);
            let text = serialize(&allowances);
            if cfg!(windows) {
                let error = parse(text.as_bytes()).expect_err(&text);
                assert!(error.contains("not a relative path"), "{key}: {error}");
            } else {
                assert_eq!(parse(text.as_bytes()).as_ref(), Ok(&allowances), "{key}");
            }
        }

        let root = PathBuf::from(if cfg!(windows) { "C:\\project" } else { "/project" });
        let baseline = Baseline {
            mode: Mode::Enforce,
            root: root.clone(),
            file_exists: true,
            allowances: Allowances::new(),
        };
        let expected = if cfg!(windows) { "Back/Slash.java" } else { "Back\\Slash.java" };
        assert_eq!(baseline.key(&root.join("Back\\Slash.java")).as_deref(), Some(expected));
    }
}
