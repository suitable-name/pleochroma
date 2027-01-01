//! What the dialogs say about this computer's share of a final picture.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

/// Whether `text` says that this computer has no part in a final picture.
fn denies_the_help_of_this_computer(text: &str) -> bool {
    ["does not help", "do not help"]
        .iter()
        .any(|said| text.contains(said))
}

/// By default this computer does trace a share of a final picture.
#[test]
fn no_dialog_says_that_this_computer_does_not_help() {
    for hit in [
        "text: \"This computer does not help trace.\";",
        "text: \"Your own CPU and GPU do not help.\";",
    ] {
        let sample = SourceText::new("sample.slint", hit).expect("a Slint sample");
        assert!(
            denies_the_help_of_this_computer(&sample.code_and_strings()),
            "{hit}"
        );
    }
    let found: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| denies_the_help_of_this_computer(&file.code_and_strings()))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, [] as [String; 0]);
}

#[test]
fn the_coordinator_texts_use_no_two_hyphens() {
    let files = [
        source("ui/components/remote_worker_dialog.slint"),
        source("ui/components/remote_worker_dialog/pairing_link.slint"),
        source("ui/components/settings_dialog/live_compute_picker.slint"),
        source("src/gui/remote/worker_callbacks.rs").without_test_items(&[]),
    ];
    let dashed: Vec<_> = files
        .iter()
        .flat_map(|file| {
            file.literals()
                .into_iter()
                .filter(|literal| crate::components::typed_dash(&literal.text))
                .map(|literal| (file.path().to_owned(), literal.line, literal.text))
        })
        .collect();
    assert!(dashed.is_empty(), "{dashed:?}");
    assert!(!crate::components::typed_dash("started with --render can"));
}
