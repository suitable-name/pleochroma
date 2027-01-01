//! A dialog has one place for its keys: the `ModalScope` that is its root.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat, slint_heirs};

/// Key scopes inside a dialog that handle Escape and are right to do so: the file, the id of
/// the scope (its kind when it has none) and the reason.
const ALLOWED_KEY_SCOPES: &[(&str, &str, &str)] = &[];

/// A sample dialog: its base, its body, the allowed rows and what is expected to be reported.
type Case<'a> = (
    &'a str,
    String,
    &'a [(&'a str, &'a str, &'a str)],
    &'a [&'a str],
);

/// The key scopes below the root of a dialog of `tree` that handle Escape, each as its file and
/// id. A scope in a popup is not counted: the popup has a keyboard of its own.
fn second_key_scopes(path: &str, tree: &SlintTree, modals: &BTreeSet<String>) -> Vec<String> {
    let blocks = tree.blocks();
    let handles_escape = |scope: usize| {
        (0..blocks.len()).any(|id| {
            blocks[id].parent == Some(scope)
                && blocks[id].handler
                && blocks[id].name == "key-pressed"
                && tree.text(id).contains("Key.Escape")
        })
    };
    let dialogs = (0..blocks.len()).filter(|&id| {
        blocks[id]
            .component
            .as_ref()
            .is_some_and(|name| modals.contains(name))
    });
    dialogs
        .flat_map(|dialog| tree.descendants(dialog))
        .filter(|&id| blocks[id].kind == "FocusScope" && handles_escape(id))
        .filter(|&id| {
            tree.ancestors(id)
                .into_iter()
                .all(|above| blocks[above].kind != "PopupWindow")
        })
        .map(|id| {
            let block = &blocks[id];
            let name = if block.name.is_empty() {
                &block.kind
            } else {
                &block.name
            };
            format!("{path}: {name}")
        })
        .collect()
}

/// The scopes of `found` that no row of `allowed` names, and the rows that name none of them.
fn unlisted(found: &[String], allowed: &[(&str, &str, &str)]) -> Vec<String> {
    let listed: Vec<_> = allowed
        .iter()
        .map(|&(file, id, reason)| (format!("{file}: {id}"), reason))
        .collect();
    let extra = found
        .iter()
        .filter(|scope| listed.iter().all(|(row, _)| row != *scope))
        .cloned();
    let stale = listed
        .iter()
        .filter(|(row, _)| !found.contains(row))
        .map(|(row, reason)| format!("{row}: the row names no key scope ({reason})"));
    extra.chain(stale).collect()
}

#[test]
fn a_dialog_has_one_place_for_its_keys() {
    let escape = "key_scope := FocusScope { key-pressed(event) => { \
                  if event.text == Key.Escape { return accept; } reject } }";
    let space = "key_scope := FocusScope { key-pressed(event) => { \
                 if event.text == Key.Space { return accept; } reject } }";
    let row = [("sample.slint", "key-scope", "A sample.")];
    let cases: [Case<'_>; 6] = [
        (
            "ModalScope",
            escape.to_owned(),
            &[],
            &["sample.slint: key-scope"],
        ),
        ("ModalScope", format!("PopupWindow {{ {escape} }}"), &[], &[]),
        ("ModalScope", space.to_owned(), &[], &[]),
        ("Rectangle", escape.to_owned(), &[], &[]),
        ("ModalScope", escape.to_owned(), &row, &[]),
        (
            "ModalScope",
            space.to_owned(),
            &row,
            &["sample.slint: key-scope: the row names no key scope (A sample.)"],
        ),
    ];
    for (base, body, allowed, expected) in cases {
        let text = format!("component Sample inherits {base} {{ {body} }}");
        let sample = folded_tree(&SourceText::new("sample.slint", &text).expect("Slint sample"));
        let modals = slint_heirs(std::slice::from_ref(&sample), "ModalScope");
        let found = second_key_scopes("sample.slint", &sample, &modals);
        assert_eq!(unlisted(&found, allowed), expected, "{text}");
    }

    let files: Vec<_> = sources("ui", "slint")
        .into_iter()
        .map(|file| (file.path().to_owned(), folded_tree(&file)))
        .collect();
    let trees: Vec<_> = sources("ui", "slint")
        .iter()
        .chain(&sources("../../crates/pleochroma-ui-kit/ui", "slint"))
        .map(folded_tree)
        .collect();
    let modals = slint_heirs(&trees, "ModalScope");
    let found: Vec<_> = files
        .iter()
        .flat_map(|(path, tree)| second_key_scopes(path, tree, &modals))
        .collect();
    let problems = unlisted(&found, ALLOWED_KEY_SCOPES);
    assert!(problems.is_empty(), "{problems:?}");
}

/// The dialogs that must be mounted by the overlay itself.
const OWN_MOUNTS: [&str; 3] = [
    "NewDesignDialog",
    "MetadataEditorDialog",
    "MaterialEditorDialog",
];

/// Which of `OWN_MOUNTS` are no conditional child of the root of `file`, and the comments that
/// still tell of keys handled outside a dialog.
fn mount_faults(file: &SourceText) -> Vec<String> {
    let tree = folded_tree(file);
    let blocks = tree.blocks();
    let root = blocks.iter().position(|block| block.component.is_some());
    let direct = |dialog: &str| {
        (0..blocks.len()).any(|id| {
            blocks[id].kind == dialog && blocks[id].parent == root && tree.condition(id).is_some()
        })
    };
    let mut faults: Vec<_> = OWN_MOUNTS
        .into_iter()
        .filter(|&dialog| root.is_none() || !direct(dialog))
        .map(|dialog| format!("{dialog}: not mounted by the root"))
        .collect();
    let comments: Vec<_> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    faults.extend(
        ["have no key handling of", "Enter is wired inside"]
            .into_iter()
            .filter(|&phrase| comments.contains(phrase))
            .map(|phrase| format!("a comment says \"{phrase}\"")),
    );
    faults
}

#[test]
fn the_overlay_wraps_no_dialog_of_its_own() {
    assert_eq!(
        mount_faults(&source("ui/components/app/global_dialogs.slint")),
        [] as [String; 0]
    );

    let direct = "component Overlay {\n\
                  if A.a: NewDesignDialog {}\n\
                  if A.b: MetadataEditorDialog {}\n\
                  if A.c: MaterialEditorDialog {}\n\
                  }";
    let wrapped = "component Overlay {\n\
                   // These dialogs have no key handling\n\
                   // of their own.\n\
                   if A.a: FocusScope { NewDesignDialog {} }\n\
                   if A.b: MetadataEditorDialog {}\n\
                   if A.c: MaterialEditorDialog {}\n\
                   }";
    let sample = |text| SourceText::new("sample.slint", text).expect("Slint sample");
    assert_eq!(mount_faults(&sample(direct)), [] as [String; 0]);
    assert_eq!(
        mount_faults(&sample(wrapped)),
        [
            "NewDesignDialog: not mounted by the root",
            "a comment says \"have no key handling of\"",
        ]
    );
}
