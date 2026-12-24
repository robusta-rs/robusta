//! Shared configuration infrastructure for Robusta command-line tools.

mod discovery;
mod gitignore;
mod glob_set;
mod global_ignore;
mod ignore_patterns;
mod null;
mod repository_rules;
mod scalar;
mod utils;
mod walk;

pub use discovery::{CONFIG_FILE_NAME, discover_ancestor_file, discover_config_path};
pub use glob_set::GlobSet;
pub use global_ignore::IgnoreMatcher;
pub use ignore_patterns::IgnorePatterns;
pub use null::deserialize_null_as_default;
pub use scalar::deserialize_scalar;
pub use utils::normalize_path;
pub use walk::{PRUNED_TRAVERSAL_DIRS, WalkRoot, collect_java_files, is_java_path};
