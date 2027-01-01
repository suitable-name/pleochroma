//! The rules test of `pleochroma-worker-console`: the launcher is a package of its own so that
//! the workspace lints, clippy and `cargo test` cover it, and the shared checker holds
//! its sources, tests and manifest to the workspace hard rules.

use std::path::Path;

use pleochroma_rules::{Scan, assert_clean};

/// The whole package follows the general rules: no lint attribute, file length, spelling,
/// wording, encoding, every `.rs` file reached by a module declaration.
#[test]
fn the_launcher_follows_the_general_rules() {
    assert_clean(&Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR"))), &[]);
}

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

/// The launcher calls the system through `windows-sys`, never through a hand-written
/// `extern` block with a `#[link]`: a wrong hand-typed signature is undefined behaviour that no
/// compiler check sees.
#[test]
fn the_launcher_declares_no_system_functions_by_hand() {
    let marker = concat!("#[", "link(");
    for file in ["src/main.rs", "src/windows.rs", "src/tests.rs"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let text = std::fs::read_to_string(&path).expect("a source file of the package");
        assert!(
            !text.contains(marker),
            "{file} declares a system function by hand"
        );
    }
}

/// The manifest names the binary the workflows copy to `pleochroma-worker.com`, is not
/// published as a crate, and takes the system bindings only on Windows.
#[test]
fn the_manifest_keeps_the_binary_name_and_the_windows_only_bindings() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("the manifest");
    assert!(manifest.contains("name = \"pleochroma-worker-console\""));
    assert!(manifest.contains("publish = false"));
    let (before, after) = manifest
        .split_once("[target.'cfg(windows)'.dependencies]")
        .expect("the Windows-only dependency table");
    assert!(
        !before.contains("windows-sys"),
        "windows-sys outside its table"
    );
    assert!(after.contains("windows-sys = { workspace = true, features = ["));
}
