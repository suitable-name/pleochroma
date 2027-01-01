//! Only its two answers end the color conflict question.

use pleochroma_cut_test_support::app_source::{folded_tree, source};

use super::bound;

/// The mount switches the dismissal off and handles no cancel.
#[test]
fn the_conflict_question_is_mounted_without_a_dismissal() {
    let mounts = folded_tree(&source("ui/components/app/window_dialogs.slint"));
    let blocks = mounts.blocks();
    let question = (0..blocks.len())
        .find(|&id| {
            blocks[id].kind == "ConfirmActionDialog"
                && mounts
                    .condition(id)
                    .is_some_and(|condition| condition.contains("color-conflict-name"))
        })
        .expect("the conflict question is mounted");
    assert_eq!(
        bound(&mounts, question, "dismissable").as_deref(),
        Some("false")
    );
    assert!(!blocks.iter().any(|block| {
        block.parent == Some(question) && block.handler && block.name == "cancel"
    }));
}
