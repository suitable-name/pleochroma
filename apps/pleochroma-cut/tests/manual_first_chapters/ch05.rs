//! The facts of chapter 5, compared with the screen and the constants.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::verdict::{
    FixAction, QUICK_ADD_TABLE_TOLERANCE_PERCENT, TARGET_TABLE_PERCENT,
};
use pleochroma_rules::SlintTree;
use pleochroma_solid::mesh_cache::{degenerate_sentence, unbounded_sentence};

use crate::{assert_absent, block_texts, value_of};

/// The word of the running button, its Cancel and the menu item are named as they are drawn.
#[test]
fn a_running_solve_is_cancelled_with_the_buttons_on_screen() {
    let bar = "ui/components/editor_command_bar/edit_groups.slint";
    let word = value_of(bar, "SolveState", "word");
    assert!(word.contains("\"Solving...\""), "{word}");
    let texts = block_texts(bar, &["Text"], "text");
    assert!(texts.iter().any(|text| text == "Cancel"), "{texts:?}");
    let menu = block_texts(bar, &["BarMenuItem", "KitMenuItem"], "text");
    assert!(menu.iter().any(|text| text == "Cancel Solve"), "{menu:?}");

    let cancel = Page::topic("05-solving#cancel-solve");
    for stated in ["\"Solving...\"", "**Cancel**", "**Cancel Solve**"] {
        assert!(cancel.contains(stated), "{stated}");
    }
    let toolbar = Page::topic("03-loading-and-tier-list#the-editors-toolbar");
    assert!(toolbar.contains("**Cancel Solve**"), "{toolbar}");
    assert_absent(
        &["03-loading-and-tier-list", "05-solving"],
        &["Abandon", "16 tiers"],
    );
    let solving = Page::topic("05-solving#what-solve-does");
    for stated in [
        "A solve that can take longer than a moment runs in the background rather than freezing the editor",
        "On a small design all this is over before you notice it.",
    ] {
        assert!(solving.contains(stated), "{stated}");
    }
}

/// The status table quotes the sentences the program prints, and no technical word is left.
#[test]
fn the_status_messages_of_the_manual_are_the_programs_sentences() {
    let section = Page::topic("05-solving#reading-the-status-strip-after-solve");
    let sentences = [
        degenerate_sentence(3),
        unbounded_sentence(&["tier 3 (P1)".to_owned()]),
        unbounded_sentence(&["tier 2 (Star)".to_owned(), "tier 4 (Groove)".to_owned()]),
    ];
    for sentence in &sentences {
        let quoted = format!("\"{sentence}\"");
        assert!(section.contains(&quoted), "{quoted}");
    }
    for stated in [
        "Every message of this table except \"Closed solid\" is a problem and is shown in red",
        "planes that enclose no stone, or a stone that does not close",
    ] {
        assert!(section.contains(stated), "{stated}");
    }
    let worked = Page::topic("07-new-design-worked-example");
    for sentence in &sentences[..2] {
        assert!(worked.contains(sentence.as_str()), "{sentence}");
    }
    assert_absent(
        &[
            "05-solving",
            "07-new-design-worked-example",
            "13-solid-inspection-view",
        ],
        &["Degenerate", "Unbounded"],
    );
}

/// The second column of the table of fixes holds the labels of the buttons.
#[test]
fn the_table_of_fixes_uses_the_buttons_own_labels() {
    let section = Page::topic("05-solving#the-reasons-show-and-fix");
    for fix in [
        FixAction::SnapToTeeth { tier: 0 },
        FixAction::RemoveVanished { tier: 0 },
        FixAction::MoveAfter { tier: 0, after: 1 },
        FixAction::SteepenPavilion { tier: 0 },
        FixAction::AddTable,
        FixAction::SnapToMeets,
    ] {
        let cell = format!("| **{}** |", fix.label());
        assert!(section.contains(&cell), "{cell}");
    }
}

/// The figures of Add a Table and the condition of the question of a snap are the program's.
#[test]
fn the_manual_says_when_a_table_and_a_snap_are_special() {
    let low = TARGET_TABLE_PERCENT - QUICK_ADD_TABLE_TOLERANCE_PERCENT;
    let high = TARGET_TABLE_PERCENT + QUICK_ADD_TABLE_TOLERANCE_PERCENT;
    let section = Page::topic("05-solving#the-reasons-show-and-fix");
    for stated in [
        format!("a table of {low:.0} to {high:.0} % of the stone's width"),
        format!("comes nearest {TARGET_TABLE_PERCENT:.0} %"),
        "It asks first when positions merge, when facets would be cut away or when a tier would lose its meet point; otherwise it is applied at once.".to_owned(),
    ] {
        assert!(section.contains(&stated), "{stated}");
    }
    assert!(
        !section.contains("using the quick-add height when that keeps every crown facet"),
        "{section}"
    );
}

/// The first message of the status table is what the strip shows, and the state word is named
/// only where it is drawn.
#[test]
fn the_solved_strip_is_quoted_without_the_volume() {
    let table = Page::open("docs/manual/05-solving.md").table("Reading the Status Strip After Solve");
    assert_eq!(table[1][0], "\"Closed solid\"");
    assert!(
        table[1][1].contains("The tooltip and the **Details** list add the volume"),
        "{}",
        table[1][1]
    );

    let path = "ui/components/editor_status_strip.slint";
    let strip = value_of(path, "EditorStatusStrip", "strip-text");
    assert!(strip.contains("\"Closed solid\""), "{strip}");
    let tree = SlintTree::new(&source(path));
    let found: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| {
            tree.blocks()[id].kind == "Text"
                && tree.bindings(id).iter().any(|binding| {
                    binding.name == "text" && binding.value == "root.solver_state_label"
                })
        })
        .collect();
    let [drawn] = found[..] else {
        panic!("one text draws the state word, found {found:?}");
    };
    let condition = tree.condition(drawn).unwrap_or_default();
    assert!(
        condition.contains("root.solver_state_label != \"Solved\""),
        "{condition}"
    );

    let label = Page::topic("05-solving#the-status-strips-small-state-label");
    for stated in [
        "a check when the design is solved",
        "**Stale**",
        "**Solving**",
        "**Failed**",
    ] {
        assert!(label.contains(stated), "{stated}");
    }
    assert!(!label.contains("**Solved**"), "{label}");
}
