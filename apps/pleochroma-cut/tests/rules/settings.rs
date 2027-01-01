//! Rules for the source of the settings: the saved lightings and their tests.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat};

use crate::hits;

#[test]
fn no_text_speaks_of_two_presets_of_one_name() {
    let shipped = production_sources();
    let sentence = concat!("More than one preset ", "is named");
    let spoken: Vec<&str> = shipped
        .iter()
        .filter(|file| file.literals().iter().any(|literal| literal.text.contains(sentence)))
        .map(SourceText::path)
        .collect();
    assert!(spoken.is_empty(), "{spoken:?}");

    let mut made: Vec<String> = shipped
        .iter()
        .flat_map(|file| hits("lighting_identity", file, &["new_identity("]))
        .map(|hit| hit.path)
        .collect();
    made.sort();
    assert_eq!(
        made,
        [
            "src/settings/model/settings_file.rs",
            "src/settings/preset_identity.rs",
        ]
    );
}

/// A save keeps the keys the program does not know, so no text may claim the opposite.
#[test]
fn nothing_says_that_an_unknown_key_is_dropped() {
    let claim = concat!("dropped on the ", "next save");
    let mut found = Vec::new();
    for file in sources("src/settings", "rs") {
        // The comment lines are joined, so that a sentence broken over two lines is seen.
        let comments: Vec<String> = file.comments().into_iter().map(|c| c.text).collect();
        let commented = flat(&comments.join(" ")).contains(claim);
        let written = file
            .literals()
            .iter()
            .any(|literal| flat(&literal.text).contains(claim));
        if commented || written {
            found.push(file.path().to_owned());
        }
    }
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn the_settings_file_has_no_functions_for_tests() {
    let forms = [
        "fn rename_preset(",
        "fn delete_preset(",
        "fn set_preset_export_usable(",
    ];
    let found: Vec<(String, usize)> = sources("src/settings", "rs")
        .iter()
        .flat_map(|file| hits("lighting_copy", file, &forms))
        .map(|hit| (hit.path, hit.line))
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let code = source("src/settings/model/settings_file.rs").code();
    assert_eq!(code.matches("#[cfg(test)]").count(), 1);
    let after = code.split("#[cfg(test)]").nth(1).unwrap_or_default();
    assert!(after.trim_start().starts_with("pub(in crate::settings) mod tests"));
}

#[test]
fn the_stored_view_is_written_and_never_shown() {
    let found: Vec<_> = production_sources()
        .iter()
        .filter(|file| !file.path().starts_with("src/settings/"))
        .flat_map(|file| hits("stored_view", file, &[".solid_view_mode"]))
        .collect();
    let mut paths: Vec<&str> = found.iter().map(|hit| hit.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(
        paths,
        [
            "src/gui/main_window/callbacks.rs",
            "src/gui/render/design_lighting/job_view.rs",
        ]
    );
    for hit in &found {
        assert!(!hit.text.contains("set_view_mode("), "{}: {}", hit.path, hit.text);
    }
}

#[test]
fn a_lighting_is_written_out_in_one_place() {
    for path in [
        "src/settings/model/tests.rs",
        "src/settings/model/tests/stored_choices.rs",
        "src/settings/store/tests.rs",
        "src/settings/store/tests/round_trip.rs",
    ] {
        let found: Vec<usize> = hits("lighting_literal", &source(path), &["settings_identity: None,"])
            .into_iter()
            .map(|hit| hit.line)
            .collect();
        assert!(found.is_empty(), "{path}: {found:?}");
    }
}
