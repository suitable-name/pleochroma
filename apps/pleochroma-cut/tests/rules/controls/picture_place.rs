//! Rules of the Design place: the lesson targets come from one table, and the picture mounts
//! its start cards once, below its own toolbar.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::SlintTree;

use super::binding;

const PICTURE: &str = "ui/components/solid_viewport.slint";
const PLACE: &str = "ui/components/app/tab_3d_content.slint";

/// The blocks of `tree` whose element is a `kind`.
fn blocks_of<'a>(tree: &'a SlintTree, kind: &'a str) -> impl Iterator<Item = usize> + 'a {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(move |(_, block)| block.kind == kind)
        .map(|(id, _)| id)
}

/// The pane and the tab of a lesson target come from the one table of the editor crate.
#[test]
fn no_pane_rule_names_a_lesson_target() {
    let named: Vec<String> = ["ui/components/app/window_state.slint", PLACE]
        .into_iter()
        .flat_map(|path| {
            source(path)
                .literals()
                .into_iter()
                .map(|literal| literal.text)
                .filter(|text| {
                    !text.is_empty()
                        && pleochroma_editor::guide::HIGHLIGHT_TARGETS.contains(&text.as_str())
                })
                .map(move |text| format!("{path}: {text}"))
        })
        .collect();
    assert_eq!(named, [] as [String; 0]);
}

/// The cards take the toolbar's height from the toolbar, so no copy of its rule is left.
#[test]
fn the_picture_mounts_the_start_cards_once() {
    let picture = SlintTree::new(&source(PICTURE));
    let mounts: Vec<usize> = blocks_of(&picture, "EditorViewportOverlay").collect();
    assert_eq!(mounts.len(), 1);
    assert_eq!(
        binding(&picture, mounts[0], "toolbar-height").as_deref(),
        Some("toolbar.top_height")
    );
    for id in picture.ancestors(mounts[0]) {
        assert_ne!(picture.blocks()[id].kind, "FocusScope");
    }

    let place = SlintTree::new(&source(PLACE));
    assert_eq!(blocks_of(&place, "EditorViewportOverlay").count(), 0);
    let views: Vec<usize> = blocks_of(&place, "SolidViewportView").collect();
    assert_eq!(views.len(), 2);
    for id in views {
        assert!(
            place.text(id).contains("open_recent(path) =>"),
            "line {}",
            place.blocks()[id].line
        );
    }

    let overlay = source("ui/components/app/viewport_overlay.slint").code();
    for copy in ["136px", "92px", "600px"] {
        assert!(!overlay.contains(copy), "{copy}");
    }
    assert!(source(PICTURE).text().lines().count() <= 800);
}
