//! Shared configuration infrastructure for Robusta command-line tools.

mod discovery;
pub mod gitignore;
mod glob_set;
mod ignore_patterns;
mod null;
mod repository_rules;
mod scalar;
mod walk;

pub use discovery::{CONFIG_FILE_NAME, discover_config_path, find_config};
pub use glob_set::GlobSet;
pub use ignore_patterns::IgnorePatterns;
pub use null::deserialize_null_as_default;
pub use repository_rules::RepositoryRules;
pub use scalar::deserialize_scalar;
pub use walk::walk_rules;
