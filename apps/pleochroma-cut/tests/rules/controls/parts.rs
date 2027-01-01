//! A part of the screen is written once, and its switches are used.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText};

use crate::hits;

/// The blocks that are a caption written out by hand: a `Tooltip` beside exactly one other
/// child, a `Text` whose text is a literal.
fn hand_captions(tree: &SlintTree) -> Vec<usize> {
    let blocks = tree.blocks();
    (0..blocks.len())
        .filter(|&id| {
            let (tips, others): (Vec<usize>, Vec<usize>) = (0..blocks.len())
                .filter(|&child| blocks[child].parent == Some(id))
                .partition(|&child| blocks[child].kind == "Tooltip");
            tips.len() == 1
                && others.len() == 1
                && blocks[others[0]].kind == "Text"
                && tree
                    .bindings(others[0])
                    .iter()
                    .any(|binding| binding.name == "text" && binding.value.starts_with('"'))
        })
        .collect()
}

fn slint_sample(text: &str) -> SourceText {
    SourceText::new("sample.slint", text).unwrap_or_else(|| panic!("read the sample"))
}

/// Fails when a part of the toolbar or a caption of the export dialog is written a second time.
#[test]
fn the_toolbar_parts_and_captions_exist_once() {
    let trees: Vec<SlintTree> = sources("ui", "slint").iter().map(SlintTree::new).collect();
    for (name, expected) in [
        ("ToolToggle", 1),
        ("ToolDivider", 1),
        ("Div", 0),
        ("SectionCaption", 0),
    ] {
        let found = trees
            .iter()
            .flat_map(SlintTree::blocks)
            .filter(|block| block.component.as_deref() == Some(name))
            .count();
        assert_eq!(found, expected, "{name}");
    }

    let mut dialog = sources("ui/components/export_dialog", "slint");
    dialog.push(source("ui/components/export_dialog.slint"));
    for file in &dialog {
        let tree = SlintTree::new(file);
        let lines: Vec<usize> = hand_captions(&tree)
            .into_iter()
            .map(|id| tree.blocks()[id].line)
            .collect();
        assert!(lines.is_empty(), "{}: {lines:?}", file.path());
    }

    for (text, expected) in [
        (
            r#"Rectangle {
                height: label.preferred-height;
                Tooltip { TooltipText { text: @markdown("The folder."); } }
                label := Text { text: "Output Location"; }
            }"#,
            1,
        ),
        (r#"FieldCaption { text: "Output Location"; hint: "..."; }"#, 0),
        (
            r#"Rectangle {
                CheckBox { text: "Path Cache"; }
                Tooltip { TooltipText { text: @markdown("A box."); } }
            }"#,
            0,
        ),
    ] {
        let tree = SlintTree::new(&slint_sample(text));
        assert_eq!(hand_captions(&tree).len(), expected, "{text}");
    }
}

/// The line about the path cache is red for an error and green otherwise, and one function
/// writes it.
#[test]
fn the_path_cache_line_has_the_color_of_its_kind() {
    let tree = SlintTree::new(&source("ui/components/preferences_dialog.slint"));
    let line = (0..tree.blocks().len())
        .find(|&id| {
            tree.bindings(id).iter().any(|binding| {
                binding.name == "text" && binding.value == "PreferencesModel.path_cache_status"
            })
        })
        .expect("the path cache status line");
    let value = |name: &str| {
        tree.bindings(line)
            .into_iter()
            .find(|binding| binding.name == name)
            .map_or_else(String::new, |binding| binding.value)
    };
    let color = value("color");
    for part in ["path_cache_status_is_error", "Theme.danger", "Theme.success"] {
        assert!(color.contains(part), "{color}");
    }
    assert_eq!(value("wrap"), "word-wrap");

    let writers: Vec<_> = production_sources()
        .iter()
        .flat_map(|file| hits("path-cache-status", file, &["set_path_cache_status("]))
        .collect();
    assert_eq!(writers.len(), 1, "{writers:?}");
    assert_eq!(writers[0].path, "src/gui/preferences/path_cache.rs");
}

/// The `in` properties of `component`, declared in `source`, that no mount among `trees` binds.
fn dead_switches(component: &str, source: &SourceText, trees: &[SlintTree]) -> Vec<String> {
    let declaring = SlintTree::new(source);
    let body = declaring
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(component))
        .map_or("", |id| declaring.text(id));
    let mut bound = Vec::new();
    for tree in trees {
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.kind == component {
                bound.extend(tree.bindings(id).into_iter().map(|binding| binding.name));
            }
        }
    }
    body.split("in property <")
        .skip(1)
        .filter_map(|rest| rest.split_once('>'))
        .map(|(_, after)| {
            after
                .trim_start()
                .chars()
                .take_while(|&ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
                .collect::<String>()
                .replace('_', "-")
        })
        .filter(|name| !bound.contains(name))
        .collect()
}

/// Fails when a switch of one of the two controls is set by none of its mounts.
#[test]
fn the_two_controls_have_no_dead_switch() {
    let trees: Vec<SlintTree> = sources("ui", "slint").iter().map(SlintTree::new).collect();
    for (component, path) in [
        (
            "PathCacheControls",
            "ui/components/export_dialog/path_cache.slint",
        ),
        (
            "RenderColorControl",
            "ui/components/gem_viewport/render_color_picker.slint",
        ),
    ] {
        let dead = dead_switches(component, &source(path), &trees);
        assert!(dead.is_empty(), "{component}: {dead:?}");
    }

    let declared = slint_sample(
        "component Sample inherits Rectangle { in property <bool> a; in property <bool> b: true; }",
    );
    for (mount, expected) in [
        ("Rectangle { Sample { a: true; } }", &["b"][..]),
        ("Rectangle { Sample { a: true; b: false; } }", &[]),
    ] {
        let tree = SlintTree::new(&slint_sample(mount));
        let dead = dead_switches("Sample", &declared, std::slice::from_ref(&tree));
        assert_eq!(dead, expected, "{mount}");
    }
}
