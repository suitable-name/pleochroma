//! The names of the color spaces stand in one file of the workspace crates.

use std::path::Path;

use pleochroma_rules::{SourceText, production_files};

/// Every string literal of the shipped Rust files of `member`, each with its file.
fn shipped_literals(member: &str) -> Vec<(String, String)> {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(member);
    let files = production_files(&base, &[]).expect("the member has a readable crate root");
    let mut found = Vec::new();
    for file in files {
        let source = file
            .text()
            .and_then(|text| SourceText::new(&file.path, text))
            .expect("a UTF-8 Rust file");
        for literal in source.without_test_items(&[]).literals() {
            found.push((file.path.clone(), literal.text));
        }
    }
    assert!(!found.is_empty(), "{member} has no string literal");
    found
}

/// The files of `member` with a literal that is exactly the name of Display P3.
fn files_naming_display_p3(member: &str) -> Vec<String> {
    shipped_literals(member)
        .into_iter()
        .filter(|(_, text)| text == "Display P3")
        .map(|(file, _)| file)
        .collect()
}

#[test]
fn the_names_of_the_color_spaces_stand_in_one_file() {
    assert_eq!(
        files_naming_display_p3("crates/pleochroma"),
        ["src/color/space.rs"]
    );
    for member in [
        "crates/pleochroma-render-jobs",
        "crates/pleochroma-web-core",
        "apps/pleochroma-web",
    ] {
        assert_eq!(
            files_naming_display_p3(member),
            [] as [String; 0],
            "{member}"
        );
    }
    for member in ["apps/pleochroma-worker", "crates/pleochroma"] {
        let spaced: Vec<(String, String)> = shipped_literals(member)
            .into_iter()
            .filter(|(_, text)| text.contains("Rec. 2020"))
            .collect();
        assert_eq!(spaced, [] as [(String, String); 0], "{member}");
    }
}
