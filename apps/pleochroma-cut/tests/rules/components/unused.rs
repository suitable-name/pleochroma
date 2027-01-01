//! No file, component or option of the screen is left without a user.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText};

use super::{CHIP, imported_path};

/// What stays without a user, with the reason.
const EXCUSED: &[(&str, &str)] = &[
    ("ui/app.slint", "the file the build starts with"),
    ("MainWindow", "the program creates it"),
];

/// The files nobody imports and the exported components nobody names, one line each; an excused
/// part that has a user by now is a line too.
fn unused_parts(files: &[SourceText], excused: &[(&str, &str)]) -> Vec<String> {
    let mut imported = BTreeSet::new();
    let mut declared = Vec::new();
    let mut named = BTreeSet::new();
    for file in files {
        for literal in file.literals().into_iter().filter(|literal| literal.import) {
            if literal.text == "@tier-delegate" {
                imported.insert("ui/components/editor_tier_table/delegate.slint".to_owned());
            } else if !literal.text.starts_with('@') {
                imported.insert(imported_path(file.path(), &literal.text));
            }
        }
        let code = file.code();
        let words = code
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '-'))
            .filter(|word| !word.is_empty());
        let mut before = ["", ""];
        for word in words {
            if before == ["export", "component"] {
                declared.push((file.path(), word.to_owned()));
            } else {
                named.insert(word.to_owned());
            }
            before = [before[1], word];
        }
    }

    let is_excused = |part: &str| excused.iter().any(|&(name, _)| name == part);
    let mut found: Vec<String> = files
        .iter()
        .map(SourceText::path)
        .filter(|&path| !imported.contains(path) && !is_excused(path))
        .map(|path| format!("{path}: no importer"))
        .collect();
    found.extend(
        declared
            .iter()
            .filter(|(_, name)| !named.contains(name) && !is_excused(name))
            .map(|(path, name)| format!("{path}: {name} has no user")),
    );
    found.extend(
        excused
            .iter()
            .filter(|&&(name, _)| imported.contains(name) || named.contains(name))
            .map(|&(name, _)| format!("{name}: has a user, delete its row")),
    );
    found
}

/// The `in property` of `component`, declared in `declared`, that has a default and that no
/// element of that kind in `all` binds.
fn unset_options(declared: &SlintTree, component: &str, all: &[SlintTree]) -> Vec<String> {
    let root = declared
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(component))
        .unwrap_or_else(|| panic!("{component} is not declared"));
    let lines: Vec<String> = declared
        .text(root)
        .lines()
        .map(|line| line.trim_start().replace('_', "-"))
        .collect();
    let mut bound = BTreeSet::new();
    for tree in all {
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_none() && block.kind == component {
                bound.extend(tree.bindings(id).into_iter().map(|binding| binding.name));
            }
        }
    }
    declared
        .bindings(root)
        .into_iter()
        .map(|binding| binding.name)
        .filter(|name| {
            let mark = format!("> {name}:");
            lines
                .iter()
                .any(|line| line.starts_with("in property <") && line.contains(&mark))
        })
        .filter(|name| !bound.contains(name))
        .collect()
}

#[test]
fn every_file_and_component_of_the_ui_has_a_user() {
    let samples: Vec<_> = [
        (
            "ui/main.slint",
            r#"import { Used } from "used.slint";
import { X } from "parts/own.slint";
import { Y } from "parts/comment.slint";
import { Z } from "@kit/lonely.slint";
import { TierDelegate } from "@tier-delegate";
// Ghost
component Main { Used { } TierDelegate { } }"#,
        ),
        ("ui/used.slint", "export component Used { }"),
        ("ui/components/editor_tier_table/delegate.slint", "export component TierDelegate { }"),
        ("ui/lonely.slint", "component Lonely { }"),
        (
            "ui/parts/own.slint",
            "export component Own { }\ncomponent Twice inherits Own { }",
        ),
        ("ui/parts/comment.slint", "export component Ghost { }"),
    ]
    .into_iter()
    .map(|(path, text)| SourceText::new(path, text).expect("a supported source extension"))
    .collect();
    let excused = [("ui/main.slint", "the start"), ("Used", "excused in vain")];
    assert_eq!(
        unused_parts(&samples, &excused),
        [
            "ui/lonely.slint: no importer",
            "ui/parts/comment.slint: Ghost has no user",
            "Used: has a user, delete its row",
        ]
    );

    let problems = unused_parts(&sources("ui", "slint"), EXCUSED);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_option_of_a_shared_part_is_set_somewhere() {
    let tree = |text: &str| {
        SlintTree::new(&SourceText::new("sample.slint", text).expect("a Slint sample"))
    };
    let declared = tree(
        r"export component Part inherits Rectangle {
    in property <bool> sometimes: false;
    in property <bool> never: false;
    in property <bool> required;
    in property <bool> both_ways: false;
}",
    );
    let uses = tree(
        r"component Host {
    Part { sometimes: true; }
    second := Part { both_ways <=> root.on; }
}",
    );
    assert_eq!(unset_options(&declared, "Part", &[uses]), ["never"]);

    let all: Vec<SlintTree> = sources("ui", "slint").iter().map(SlintTree::new).collect();
    let mut unset = Vec::new();
    for (path, component) in [
        (CHIP, "MaterialChip"),
        (CHIP, "PreviewBadge"),
        ("ui/components/icon_button.slint", "IconButton"),
    ] {
        let declared = SlintTree::new(&source(path));
        for name in unset_options(&declared, component, &all) {
            unset.push(format!("{component}: {name}"));
        }
    }
    assert!(unset.is_empty(), "{}", unset.join("\n"));
}
