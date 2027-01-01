//! The panel width and the inspector height the cutter chose have one writer each: the drag of
//! its split.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText};

/// The names no code of the app has: the clamps that wrote over a chosen size, and the fold.
const RETIRED: [&str; 4] = [
    "reclamp_dock_width",
    "reclamp_inspector_height",
    "fold_design_when_short",
    "settings_collapsed",
];

/// How often `folded` (a `.slint` file as `SourceText::folded()` gives it) writes the property `name`.
fn model_writes(folded: &str, name: &str) -> usize {
    let part = |ch: char| ch.is_alphanumeric() || ch == '-' || ch == '_';
    folded
        .match_indices(name)
        .filter(|&(at, _)| {
            let (before, after) = (&folded[..at], &folded[at + name.len()..]);
            if before.ends_with(part) || after.starts_with(part) {
                return false;
            }
            let next = after.trim_start();
            ["+=", "-=", "*=", "/=", "<=>"]
                .iter()
                .any(|operator| next.starts_with(operator))
                || (next.starts_with('=') && !next.starts_with("=="))
                || before.trim_end().ends_with("<=>")
        })
        .count()
}

/// The retired names that stand in `code`, each written with `-` for `_` when `dashed`.
fn retired_in(code: &str, dashed: bool) -> Vec<&'static str> {
    RETIRED
        .into_iter()
        .filter(|word| {
            if dashed {
                code.replace('_', "-").contains(&word.replace('_', "-"))
            } else {
                code.contains(word)
            }
        })
        .collect()
}

#[test]
fn the_two_chosen_sizes_have_one_writer_each() {
    for (sample, count) in [
        ("EditorModel.dock-width = clamp(a, b, c);", 1),
        ("EditorModel.dock-width -= d;", 1),
        ("EditorModel.dock-width+=d;", 1),
        ("width <=> EditorModel.dock-width;", 1),
        ("EditorModel.dock-width <=> root.w;", 1),
        ("if EditorModel.dock-width == 600px { }", 0),
        ("all: EditorModel.dock-width >= 990px;", 0),
        ("width: EditorModel.dock-width;", 0),
        ("EditorModel.dock-width-max = 3px;", 0),
        ("OtherEditorModel.dock-width = 3px;", 0),
        ("a = 1; EditorModel.dock-width = 2px; EditorModel.dock-width = 3px;", 2),
    ] {
        assert_eq!(model_writes(sample, "EditorModel.dock-width"), count, "{sample}");
    }
    let rust = |text: &str| {
        let file = SourceText::new("a.rs", text).expect("a Rust sample");
        retired_in(&file.code(), false)
    };
    assert_eq!(rust("editor.set_settings_collapsed(false);"), ["settings_collapsed"]);
    assert_eq!(rust(r#"let key = "editor_settings_collapsed";"#), [] as [&str; 0]);

    let ui = sources("ui", "slint");
    for (property, path) in [
        ("EditorModel.dock-width", "ui/components/app/tab_3d_content.slint"),
        ("EditorModel.inspector-height", "ui/components/editor_view.slint"),
    ] {
        let writers: Vec<_> = ui
            .iter()
            .map(|file| (file.path().to_owned(), model_writes(&file.folded(), property)))
            .filter(|(_, count)| *count > 0)
            .collect();
        assert_eq!(writers, [(path.to_owned(), 1)], "{property}");

        let tree = SlintTree::new(&source(path));
        let drags: Vec<_> = tree
            .blocks()
            .iter()
            .enumerate()
            .filter(|(_, block)| block.handler && block.name == "resized")
            .map(|(id, _)| model_writes(&tree.text(id).replace('_', "-"), property))
            .collect();
        assert_eq!(drags, [1], "{property}: the write is inside the drag");
    }

    let mut holders = Vec::new();
    for file in &ui {
        for word in retired_in(&file.code(), true) {
            holders.push(format!("{}: {word}", file.path()));
        }
    }
    for dir in ["src", "tests"] {
        for file in sources(dir, "rs") {
            for word in retired_in(&file.code(), false) {
                holders.push(format!("{}: {word}", file.path()));
            }
        }
    }
    assert!(holders.is_empty(), "{holders:?}");
}
