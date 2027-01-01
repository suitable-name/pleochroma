//! The rules test of `pleochroma-solid`: the source tree (`src`, this folder, the README and
//! the manifest) is held to the workspace rules (no lint attributes, file length, spelling,
//! wording, encoding) and every `.rs` file must be reached by a module declaration.

use std::path::Path;

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[pleochroma_rules::RealNames {
        under: "src/live_update/tests.rs",
        words: &["P-38", "P-42"],
        reason: "the names of the facets of a sample design",
    }],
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
    pleochroma_rules::assert_crate_clean(Path::new(env!("CARGO_MANIFEST_DIR")), &[]);
}

/// Every `.rs` file under `dir`, as the text of the file.
fn sources_under(dir: &Path, found: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("the source folder can be read")
        .map(|entry| entry.expect("a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources_under(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("a source file");
            found.push((path.display().to_string(), text));
        }
    }
}

/// The small helpers the raster and the diagram share have one implementation each:
/// `narrow` (the `f64` to `f32` cast of a world coordinate), `row_span`, `screen_bounds` and
/// the inverse-depth plane fit. The diagram re-exports or imports them. Fails when a second
/// definition of one of them returns anywhere in the crate.
#[test]
fn the_shared_raster_helpers_are_defined_once() {
    let mut files = Vec::new();
    sources_under(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(
        files.len() > 100,
        "the walk found only {} files",
        files.len()
    );
    for helper in [
        "narrow",
        "row_span",
        "screen_bounds",
        "fit_inverse_depth_plane",
    ] {
        let needle = format!("fn {helper}(");
        let defined: Vec<&str> = files
            .iter()
            .filter(|(_, text)| {
                text.lines().any(|line| {
                    let line = line.trim_start();
                    !line.starts_with("//") && line.contains(&needle)
                })
            })
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(defined.len(), 1, "{helper} is defined in {defined:?}");
    }
}

