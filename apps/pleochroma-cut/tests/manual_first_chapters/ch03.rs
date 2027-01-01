//! The facts of chapter 3, compared with the screen and the constants.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::help::markdown::BlockKind;
use pleochroma_rules::SlintTree;

use super::FIRST_CHAPTERS;
use crate::{block_texts, value_of};

/// The manual says that a greyed out Deep Solve tells why, and the button asks the command
/// table for both its state and that reason.
#[test]
fn a_greyed_out_deep_solve_says_why_as_the_manual_promises() {
    let bar = source("ui/components/editor_command_bar/edit_groups.slint");
    let code = bar.code();
    assert!(!code.contains("deep_hint"));
    assert!(!code.contains("busy_suffix"));

    let tree = SlintTree::new(&bar);
    let binding = |id: usize, name: &str| {
        tree.bindings(id)
            .into_iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value)
    };
    let buttons: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "BarButton")
        .filter(|&id| binding(id, "text").as_deref() == Some("\"Deep Solve\""))
        .collect();
    assert_eq!(buttons.len(), 1, "the Deep Solve button");
    assert_eq!(
        binding(buttons[0], "reason").as_deref(),
        Some("CommandModel.why_not(\"solve.deep\")")
    );
    assert_eq!(
        binding(buttons[0], "enabled").as_deref(),
        Some("CommandModel.can(\"solve.deep\")")
    );

    let section = Page::topic("03-loading-and-tier-list#the-editors-toolbar");
    for stated in [
        "**Deep Solve** (Advanced interface) is grayed out when there is nothing for it to \
         check or while another run is going; point at it to read which.",
        "the **Details** list of the status strip says why too (Chapter 5)",
    ] {
        assert!(section.contains(stated), "{stated}");
    }
}

/// A girdle is anchored by a scale value or by a thickness, and both chapters say so.
#[test]
fn the_manual_names_both_anchors_of_a_girdle() {
    let anchors = Page::topic("03-loading-and-tier-list#anchors-and-blocks");
    assert!(
        anchors.contains(
            "For the girdle that is a tier with a typed **Scale** value or with a **Girdle** \
             thickness."
        ),
        "{anchors}"
    );
    assert!(
        !anchors.contains("a tier of kind **Exact Scale Value**"),
        "{anchors}"
    );
    let status = Page::topic("05-solving#reading-the-status-strip-after-solve");
    assert!(
        status.contains(
            "Give a girdle tier a scale value or a girdle thickness, then Solve again."
        ),
        "{status}"
    );
}

/// The tier table points at Select mode, and a paragraph of the same section explains it.
///
/// Fails when the menu has no Select item, when the paragraph is gone, when the pointer says
/// "below" for a paragraph that stands before it, and when the old menu name comes back.
#[test]
fn select_mode_is_explained_where_the_table_points() {
    let items = block_texts(
        "ui/components/editor_tier_table/tier_table_toolbar.slint",
        &["TierMenuItem", "KitMenuItem"],
        "text",
    );
    assert!(items.iter().any(|item| item == "Select"), "{items:?}");

    let section = Page::topic("03-loading-and-tier-list#reading-the-tier-table");
    let explained = "**Select mode.** **Select** in the **...** menu above the table puts a box in \
                     place of every step number.";
    for stated in [
        explained,
        "In Select mode (below) the number gives way to a tick box",
        "Add Anchor (above) or Chapter 5",
    ] {
        assert!(section.contains(stated), "{stated}");
    }
    assert!(section.find("In Select mode (below)") < section.find(explained));
    for gone in ["Tier List Menu", "Add Anchor (below)"] {
        assert!(!section.contains(gone), "{gone}");
    }
}

/// The picture of the Diagram view stands in the section about selecting a tier, and nowhere
/// else in the first chapters.
///
/// Fails when the figure is removed, moved to another section or repeated.
#[test]
fn the_diagram_picture_stands_beside_the_selected_tier() {
    let places: Vec<(&str, &str)> = manual::chapters()
        .iter()
        .filter(|chapter| FIRST_CHAPTERS.contains(&chapter.stem))
        .flat_map(|chapter| {
            chapter
                .parsed
                .blocks
                .iter()
                .filter(|block| {
                    block.kind == BlockKind::Figure
                        && block.marker.ends_with("cad_solved_diagram.png")
                })
                .map(move |block| {
                    let section = &chapter.parsed.sections[block.section];
                    (chapter.stem, section.title.as_str())
                })
        })
        .collect();
    assert_eq!(places, [("03-loading-and-tier-list", "Selecting a Tier")]);
}

/// The command bar chooses its words by the room it has, from two limits of the panel width.
#[test]
fn the_widths_of_the_command_bar_are_those_of_the_program() {
    const BAR: &str = "ui/components/editor_command_bar.slint";
    let limit = |name: &str| {
        value_of(BAR, "EditorCommandBar", name)
            .split_once(">= ")
            .and_then(|(_, rest)| rest.split_once("px"))
            .map(|(number, _)| number.to_owned())
            .expect("a width")
    };
    let (all, some) = (limit("all-text"), limit("some-text"));
    assert_eq!((all.as_str(), some.as_str()), ("990", "840"));

    let section = Page::topic("03-loading-and-tier-list#the-editors-toolbar");
    for stated in [
        format!("every name from {all} px of panel width"),
        format!("from {some} px, and icons only below that"),
        "at the right end of the bar, beside **File**,".to_owned(),
    ] {
        assert!(section.contains(&stated), "{stated}");
    }
    for gone in ["right end of the hint line", "Below about 990 px"] {
        assert!(!section.contains(gone), "{gone}");
    }

    let bar = source(BAR);
    let code = bar.code();
    assert!(!code.contains("dock_width") && !code.contains("dock-width"));
    let groups = source("ui/components/editor_command_bar/edit_groups.slint").code();
    assert!(!code.contains("compact") && !groups.contains("compact"));
    for comment in bar.comments() {
        let text = &comment.text;
        assert!(
            !text.contains("all_text_dock") && !text.contains("some_text_dock"),
            "{text}"
        );
    }
}
