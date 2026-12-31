// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/tests/integration/cfg.rs
// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/tests/integration/util/mod.rs

#![cfg(target_pointer_width = "64")]

use std::fs;

use itertools::Itertools;
use robusta_allocator::Allocator;
use robusta_cfg::DisplayDot;
use robusta_semantic::{Semantic, dot::DebugDot};

use crate::util::build;

fn basic_blocks_printed(semantic: &Semantic<'_>) -> String {
    semantic
        .cfg()
        .basic_blocks
        .iter()
        .map(DisplayDot::display_dot)
        .enumerate()
        .map(|(i, it)| {
            format!("bb{i}: {{\n{}\n}}", it.lines().map(|x| format!("\t{}", x.trim())).join("\n"))
        })
        .join("\n\n")
}

#[test]
fn test_cfg_files() {
    insta::glob!("cfg_fixtures/*.java", |path| {
        let code = fs::read_to_string(path).unwrap();
        let name = path.file_stem().unwrap().to_str().unwrap();
        let allocator = Allocator::new();
        let semantic = build(&allocator, &code);
        let snapshot = format!(
            "{}\n\n{}",
            basic_blocks_printed(&semantic),
            semantic.cfg().debug_dot(semantic.nodes())
        );
        insta::with_settings!({ prepend_module_to_snapshot => false, snapshot_suffix => "" }, {
            insta::assert_snapshot!(name, snapshot);
        });
    });
}
