//! Every dialog of the main window has a row in an overlay table of the UI harness, which walks
//! the rows with Tab.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SlintTree, SourceText, slint_heirs};

use super::ui_trees;

/// The names of `mounts` that no table holds as a string literal.
fn unwalked_dialogs(mounts: &BTreeSet<String>, tables: &[SourceText]) -> Vec<String> {
    let named: BTreeSet<String> = tables
        .iter()
        .flat_map(SourceText::literals)
        .map(|literal| literal.text)
        .collect();
    mounts
        .iter()
        .filter(|name| !named.contains(*name))
        .cloned()
        .collect()
}

/// The kinds of the elements mounted directly under the root component of `tree`.
fn mounted(tree: &SlintTree) -> Vec<String> {
    let root = tree
        .blocks()
        .iter()
        .position(|block| block.component.is_some());
    tree.blocks()
        .iter()
        .filter(|block| root.is_some() && block.parent == root)
        .map(|block| block.kind.clone())
        .collect()
}

#[test]
fn every_dialog_is_in_an_overlay_table() {
    let sample = SourceText::new(
        "tests/a.rs",
        r#"flag_overlay!("One", "OneDialog", M, get, set, &["Close"]); // "TwoDialog""#,
    )
    .expect("a Rust sample");
    let tables = [sample];
    let names = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    };
    assert_eq!(unwalked_dialogs(&names(&["OneDialog"]), &tables), [] as [String; 0]);
    assert_eq!(
        unwalked_dialogs(&names(&["OneDialog", "TwoDialog"]), &tables),
        ["TwoDialog"]
    );
    assert_eq!(unwalked_dialogs(&names(&[]), &tables), [] as [String; 0]);
    assert_eq!(unwalked_dialogs(&names(&["OneDialog"]), &[]), ["OneDialog"]);

    let dialogs = slint_heirs(&ui_trees(), "ModalScope");
    let mounts: BTreeSet<String> = ["global_dialogs.slint", "window_dialogs.slint"]
        .iter()
        .flat_map(|file| {
            mounted(&folded_tree(&source(&format!(
                "ui/components/app/{file}"
            ))))
        })
        .filter(|name| dialogs.contains(name))
        .collect();
    for wanted in ["ExportDialog", "WelcomeDialog", "NewDesignDialog"] {
        assert!(mounts.contains(wanted), "{wanted}: {mounts:?}");
    }
    let tables = [
        source("tests/ui_harness/scenarios/dialogs/overlays.rs"),
        source("tests/ui_harness/scenarios/dialogs/job_overlays.rs"),
    ];
    assert_eq!(unwalked_dialogs(&mounts, &tables), [] as [String; 0]);
}
