//! Facts about the Material Reference and the material editor's texts.

use std::path::Path;

use pleochroma_rules::SourceText;

/// The string literals of the Slint file `file`, relative to this crate.
fn literals_of(file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file))
        .unwrap_or_else(|error| panic!("{file}: {error}"));
    SourceText::new(file, &text)
        .unwrap_or_else(|| panic!("{file}: not a source file"))
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect()
}

#[test]
fn the_texts_say_that_zero_is_no_biaxial_difference() {
    let limit = "It must be above 0 and at most the birefringence.";
    for (file, count) in [
        (
            "ui/components/material_editor/crystal_classification.slint",
            2,
        ),
        ("../pleochroma-web/ui/editor/material_editor.slint", 1),
    ] {
        let literals = literals_of(file);
        let stated = literals.iter().filter(|text| text.contains(limit)).count();
        assert_eq!(stated, count, "{file}");
        assert!(
            !literals
                .iter()
                .any(|text| text.contains("0 up to the birefringence")),
            "{file}"
        );
    }
}
