//! The rules test of `pleochroma-dispatch`: the source tree (`src`, `benches`, this folder, the
//! README and the manifest) is held to the workspace rules (no lint attributes, file length,
//! spelling, wording, encoding) and every `.rs` file must be reached by a module declaration.
//! The crate's own code also spawns no bare thread: every lane thread goes through a named
//! `thread::Builder`, so `thread::spawn` in `src` is a breach.

use std::path::Path;

use pleochroma_rules::{Scan, assert_clean};

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[],
    stays: &[],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

#[test]
fn source_tree_follows_the_rules() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR"))).forbid_thread_spawn_in("src");
    assert_clean(&scan, &[]);
}
