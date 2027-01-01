//! Only the cutter's own controls report a change of the layout, and the width of the Tiers tab
//! has one writer.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, flat};

/// Every report of a layout change in the file: the handler or function it stands in, and the
/// part it names.
fn layout_reports(tree: &SlintTree) -> Vec<(String, String)> {
    const CALL: &str = "EditorModel.layout_edited(LayoutPart.";
    let mut found = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.component.is_some() || !block.kind.is_empty() || block.name.is_empty() {
            continue;
        }
        let text = tree.text(id);
        for (at, _) in text.match_indices(CALL) {
            let part = text[at + CALL.len()..].split(')').next().unwrap_or_default();
            found.push((block.name.clone(), part.to_owned()));
        }
    }
    found
}

#[test]
fn only_the_cutters_controls_report_a_layout_change() {
    let mut reports = Vec::new();
    let (mut calls, mut picks) = (0, 0);
    for file in sources("ui", "slint") {
        let path = file.path().to_owned();
        calls += file.code().matches("EditorModel.layout_edited(").count();
        let tree = SlintTree::new(&file);
        if path.ends_with("editor_inspector/tab_pills.slint") {
            picks = tree
                .blocks()
                .iter()
                .enumerate()
                .filter(|(_, block)| block.handler && block.name == "clicked")
                .map(|(id, _)| tree.text(id).matches("root.pick(").count())
                .sum();
        }
        for (place, part) in layout_reports(&tree) {
            reports.push((path.clone(), place, part));
        }
    }
    reports.sort();
    let expected = [
        ("ui/components/app/tab_3d_content.slint", "resized", "dock-width"),
        ("ui/components/editor_inspector.slint", "toggled", "inspector-fold"),
        ("ui/components/editor_inspector/tab_pills.slint", "pick", "inspector-fold"),
        ("ui/components/editor_tier_table.slint", "toggled", "tier-table-fold"),
        ("ui/components/editor_view.slint", "resized", "inspector-height"),
    ]
    .map(|(path, place, part)| (path.to_owned(), place.to_owned(), part.to_owned()));
    assert_eq!(reports, expected);
    assert_eq!(calls, reports.len(), "a report outside a handler or function");
    assert_eq!(picks, 4, "each tab pill opens its tab through `pick`");
    let model = source("ui/models/editor.slint");
    assert!(!model.code().contains("layout_changed"));
}

/// A drag against the limit of a split changes nothing, so it must not count as a choice of the
/// cutter.
#[test]
fn a_drag_reports_only_a_size_that_changed() {
    let handle = flat(&source("ui/components/split_handle.slint").code());
    assert!(handle.contains("if next != root.size { root.resized(next); }"), "{handle}");
    for (path, part) in [
        ("ui/components/app/tab_3d_content.slint", "dock-width"),
        ("ui/components/editor_view.slint", "inspector-height"),
    ] {
        let code = flat(&source(path).code());
        let (_, handler) = code
            .split_once("resized(s) => {")
            .unwrap_or_else(|| panic!("{path}: the handle's size is not taken"));
        let inside = handler.split('}').next().unwrap_or_default();
        let report = format!("EditorModel.layout_edited(LayoutPart.{part})");
        assert!(inside.contains(&report), "{path}: {inside}");
    }
}

/// How often `code` assigns the chosen width of the Tiers tab.
fn width_writes(code: &str) -> usize {
    let code = flat(&code.replace('_', "-"));
    let count = |form: &str| code.matches(form).count();
    let plain = count("EditorModel.dock-width =") - count("EditorModel.dock-width ==");
    plain
        + count("EditorModel.dock-width +=")
        + count("EditorModel.dock-width -=")
        + count("EditorModel.dock-width <=>")
        + count("<=> EditorModel.dock-width")
}

/// The chosen width has one writer, the drag of the panel's bar, and the file that mounts the
/// bar does none of the width's arithmetic.
#[test]
fn the_width_of_the_tiers_tab_is_written_by_the_drag_alone() {
    for (sample, count) in [
        ("EditorModel.dock_width = s;", 1),
        ("EditorModel.dock-width -= d;", 1),
        ("width <=> EditorModel.dock-width;", 1),
        ("if EditorModel.dock_width == 600px { }", 0),
        ("width: EditorModel.dock_width;", 0),
    ] {
        assert_eq!(width_writes(sample), count, "{sample}");
    }
    let path = "ui/components/app/tab_3d_content.slint";
    let writes: usize = sources("ui", "slint")
        .iter()
        .map(|file| width_writes(&file.code()))
        .sum();
    assert_eq!(writes, 1);

    let file = source(path);
    let tree = SlintTree::new(&file);
    let inside: Vec<usize> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.handler && block.name == "resized")
        .filter(|(_, block)| {
            block.parent.is_some_and(|id| {
                let bar = &tree.blocks()[id];
                bar.kind == "SplitHandle" && bar.name == "editor-split-handle"
            })
        })
        .map(|(id, _)| width_writes(tree.text(id)))
        .collect();
    assert_eq!(inside, [1], "the write stands in the bar's `resized`");

    let code = file.code();
    assert!(!code.contains("380px"), "{path} does the width's arithmetic");
    assert!(!code.contains("reclamp"), "{path} writes over the chosen width");
}
