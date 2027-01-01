//! The notes of the export dialog are plain sentences, and the comments of its output section
//! name what exists.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::flat;

const SAMPLES: &str = "ui/components/export_dialog/samples_and_presets.slint";
const OUTPUT: &str = "ui/components/export_dialog/output_location.slint";

/// The texts that hold a double dash or a run of four or more capital letters.
fn note_problems(texts: &[String]) -> Vec<String> {
    texts
        .iter()
        .filter(|text| {
            let shouting = text
                .split(|ch: char| !ch.is_uppercase())
                .any(|run| run.chars().count() >= 4);
            shouting || text.contains(" -- ")
        })
        .cloned()
        .collect()
}

#[test]
fn the_notes_of_the_export_dialog_are_plain_sentences() {
    let texts: Vec<String> = [SAMPLES, OUTPUT]
        .iter()
        .flat_map(|path| source(path).literals())
        .map(|literal| literal.text)
        .collect();
    assert_eq!(note_problems(&texts), Vec::<String>::new());
    for note in [
        "Each ticked lighting makes one more picture beside the current view, so the export \
         takes longer with every tick.",
        "{preset} is the name of the saved lighting. It stays empty for the picture of the \
         current view.",
    ] {
        assert!(texts.iter().any(|text| text == note), "{note}");
    }
    let samples = ["an ADDITIONAL file", "a -- b", "HDR", "a - b"].map(str::to_string);
    assert_eq!(
        note_problems(&samples),
        ["an ADDITIONAL file", "a -- b"].map(str::to_string)
    );
}

#[test]
fn the_comments_of_the_output_section_name_what_exists() {
    for path in [SAMPLES, OUTPUT] {
        let comments: Vec<String> = source(path)
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let text = flat(&comments.join(" "));
        for gone in ["export_directory", "Lighting & Environment"] {
            assert!(!text.contains(gone), "{path}: {gone}");
        }
    }
    assert!(
        source("ui/models/export.slint")
            .code()
            .contains("property <string> directory")
    );
}
