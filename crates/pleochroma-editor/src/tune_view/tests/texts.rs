//! The texts of the Tune view: the desktop's words, the timers and the empty design.

use crate::tune_view::{
    order::{tier_infos, tuning_order},
    text::{
        CHART_NOT_READY, EDITOR_BUSY, NO_BASELINE, NO_BASELINE_TIER, NO_CHANGE, NO_STONE,
        NO_TUNABLE_TIER, OPEN_DESIGN, PAIR_HEADING, SETTLE_MS, TICK_MS, TIER_AT_BASELINE,
        TIER_AT_BEST, TIER_GONE, accepted_text, back_text, now_text,
    },
};
use pleochroma_cut_core::{Design, PreformSpec, ScheduleMeta};

#[test]
fn the_accepted_text_is_the_desktop_toast() {
    assert_eq!(
        accepted_text("Pavilion Main"),
        "Pavilion Main accepted and kept as a trial."
    );
}

#[test]
fn the_tune_texts_and_timers_are_the_desktop_words() {
    assert_eq!(TICK_MS, 250);
    assert_eq!(SETTLE_MS, 500);
    assert_eq!(PAIR_HEADING, "Pair With...");
    assert_eq!(OPEN_DESIGN, "Open a design to tune it.");
    assert_eq!(
        NO_TUNABLE_TIER,
        "No tier of this design has an angle that can be tuned."
    );
    assert_eq!(EDITOR_BUSY, "The editor is busy. Try again in a moment.");
    assert_eq!(
        CHART_NOT_READY,
        "The chart is out of date or still being drawn. Wait for it, then try again."
    );
    assert_eq!(NO_CHANGE, "No change.");
    assert_eq!(NO_BASELINE, "There is no Baseline to go back to.");
    assert_eq!(NO_BASELINE_TIER, "The Baseline has no such tier.");
    assert_eq!(
        TIER_AT_BASELINE,
        "The tier already has the Baseline's angle."
    );
    assert_eq!(TIER_AT_BEST, "The tier is at the best angle of this chart.");
    assert_eq!(NO_STONE, "That angle does not give a stone.");
    assert_eq!(
        now_text("Pavilion Main", -40.75),
        "Pavilion Main is now 40.75\u{b0}. Undo (Ctrl+Z) puts it back."
    );
    assert_eq!(
        back_text("Pavilion Main", -40.0),
        "Pavilion Main is back to 40.00\u{b0}. Undo (Ctrl+Z) puts it forward again."
    );
}

#[test]
fn the_tune_sentences_are_fixed() {
    assert_eq!(
        TIER_GONE,
        "This tier cannot be tuned any more: it was removed, or its angle follows a relation now."
    );
}

#[test]
fn an_empty_design_lists_no_tiers_and_the_status_sentence_covers_it() {
    let empty = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    assert!(
        tier_infos(&empty).is_empty(),
        "a tierless design lists no tiers"
    );
    assert!(
        tuning_order(&tier_infos(&empty)).is_empty(),
        "a tierless design has no tuning order"
    );
    assert_eq!(
        NO_TUNABLE_TIER,
        "No tier of this design has an angle that can be tuned."
    );
}
