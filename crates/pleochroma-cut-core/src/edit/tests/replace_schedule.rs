//! `Edit::ReplaceSchedule`: swapping the whole tier list in one step, its exact undo and
//! redo, and what it refuses.

use super::fixtures::{groove, three_tier_design, tier};
use crate::edit::{Edit, EditError, EditRefusal, History, ScheduleState};
use pleochroma::geometry::meet_solver::MeetConstraint;

#[test]
fn replacing_the_schedule_then_undo_and_redo_is_exact() {
    let mut design = three_tier_design();
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    // Drop P2 (and its note), add Z1, and change the gear.
    state.tiers.remove(1);
    let dropped = state.tier_ids.remove(1);
    state.tier_notes.clear();
    state.cheater_offsets_deg = [(1, 1.5)].into();
    state.tiers.push(tier(
        "Z1",
        10.0,
        MeetConstraint::ScaleReference(0.2),
        &[0.0],
    ));
    state
        .tier_ids
        .push(crate::design::TierId(state.next_tier_id));
    state.next_tier_id += 1;
    state.meta.gear_teeth = 80;
    let after_state = state.clone();
    let mut history = History::new();

    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state)))
        .expect("the state applies");
    let names: Vec<&str> = design.tiers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["P1", "C1", "Z1"]);
    assert_eq!(design.meta.gear_teeth, 80);
    assert_eq!(design.tier_note(1), None);
    assert_eq!(design.cheater_offset_deg(1), Some(1.5));
    assert!(!design.tier_ids.contains(&dropped));
    assert_eq!(ScheduleState::of(&design).tiers, after_state.tiers);

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert!(design.tier_ids_eq(&before));
    assert_eq!(design.tier_note(1), Some("check the meet"));

    assert!(history.redo(&mut design).unwrap());
    let names: Vec<&str> = design.tiers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["P1", "C1", "Z1"]);
    assert_eq!(design.meta.gear_teeth, 80);
}

#[test]
fn an_id_handed_out_by_the_replacement_is_never_handed_out_again_after_undo() {
    let mut design = three_tier_design();
    let mut state = ScheduleState::of(&design);
    state.tiers.push(tier(
        "Z1",
        10.0,
        MeetConstraint::ScaleReference(0.2),
        &[0.0],
    ));
    state
        .tier_ids
        .push(crate::design::TierId(state.next_tier_id));
    state.next_tier_id += 1;
    let counter_after = state.next_tier_id;
    let mut history = History::new();

    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state)))
        .unwrap();
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design.next_tier_id, counter_after,
        "undo must not rewind the id counter"
    );
}

/// A labelled replacement keeps its label through undo, redo and the description log, so the
/// step reads as the cutter's action rather than as the edit it is made of.
#[test]
fn a_labelled_replacement_keeps_its_words_through_undo_redo_and_the_log() {
    let mut design = three_tier_design();
    let mut state = ScheduleState::of(&design);
    state.tiers[0].angle_deg = -42.0;
    let replacement = Edit::ReplaceSchedule(Box::new(state));
    assert_eq!(
        replacement.describe(&design),
        "Edit instructions as text",
        "the edit's own words are the text editor's"
    );
    let mut history = History::new();
    assert_eq!(history.undo_label(), None, "no step, no words");

    history
        .apply_labeled(&mut design, replacement, "Open variant \"Steeper crown\"")
        .expect("the state applies");
    let words = "Open variant \"Steeper crown\"";
    assert_eq!(history.entries()[0].label, words);
    assert_eq!(history.description_log(), [words]);
    assert_eq!(
        history.undo_label(),
        Some(words),
        "the Undo hint says so too"
    );
    assert_eq!(history.redo_label(), None);

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        history.entries()[0].label,
        words,
        "undone, still the same step"
    );
    assert_eq!(history.undo_label(), None);
    assert_eq!(history.redo_label(), Some(words));

    assert!(history.redo(&mut design).unwrap());
    assert_eq!(history.entries()[0].label, words);
    assert_eq!(history.undo_label(), Some(words));
}

/// A step worded by `Edit::describe` leaves the hints to the caller, and a blank label is no
/// label.
#[test]
fn an_unlabelled_or_blank_labelled_replacement_is_worded_by_the_edit() {
    let mut design = three_tier_design();
    let mut history = History::new();
    let state = ScheduleState::of(&design);
    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state.clone())))
        .expect("applies");
    assert_eq!(history.entries()[0].label, "Edit instructions as text");
    assert_eq!(history.undo_label(), None);

    history
        .apply_labeled(&mut design, Edit::ReplaceSchedule(Box::new(state)), "   ")
        .expect("applies");
    assert_eq!(
        history.entries()[1].label,
        "Edit instructions as text",
        "a blank label falls back to the edit's words"
    );
    assert_eq!(history.undo_label(), None);
}

/// A refused edit leaves no step, labelled or not.
#[test]
fn a_refused_labelled_replacement_records_nothing() {
    let mut design = three_tier_design();
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    state.meta.gear_teeth = 0;
    let mut history = History::new();
    assert!(
        history
            .apply_labeled(
                &mut design,
                Edit::ReplaceSchedule(Box::new(state)),
                "Open it"
            )
            .is_err()
    );
    assert_eq!(design, before);
    assert_eq!(history.len_total(), 0);
    assert_eq!(history.description_log(), Vec::<String>::new());
}

#[test]
fn a_zero_gear_or_symmetry_is_refused_and_nothing_changes() {
    let mut design = three_tier_design();
    let before = design.clone();
    for (gear, symmetry) in [(0, 4), (96, 0)] {
        let mut state = ScheduleState::of(&design);
        state.meta.gear_teeth = gear;
        state.meta.symmetry_order = symmetry;
        let result = design.apply_edit(Edit::ReplaceSchedule(Box::new(state)));
        assert!(result.is_err(), "gear {gear}, symmetry {symmetry}");
    }
    assert_eq!(design, before);
}

#[test]
fn ids_that_do_not_fit_the_tiers_are_refused_and_nothing_changes() {
    let mut design = three_tier_design();
    let before = design.clone();

    let mut short = ScheduleState::of(&design);
    short.tier_ids.pop();
    assert!(
        design
            .apply_edit(Edit::ReplaceSchedule(Box::new(short)))
            .is_err()
    );

    let mut repeated = ScheduleState::of(&design);
    repeated.tier_ids[2] = repeated.tier_ids[0];
    assert!(
        design
            .apply_edit(Edit::ReplaceSchedule(Box::new(repeated)))
            .is_err()
    );

    let mut stray_note = ScheduleState::of(&design);
    stray_note.tier_notes.insert(7, "nobody".to_owned());
    assert_eq!(
        design.apply_edit(Edit::ReplaceSchedule(Box::new(stray_note))),
        Err(EditError::at(7, 3).because(EditRefusal::InconsistentSchedule))
    );

    let mut stray_target = ScheduleState::of(&design);
    stray_target.tier_targets.insert(
        crate::design::TierId(99),
        crate::design::TierTarget::DepthMm(3.0),
    );
    assert!(
        design
            .apply_edit(Edit::ReplaceSchedule(Box::new(stray_target)))
            .is_err()
    );
    assert_eq!(design, before);
}

/// A relation driven by a tier the state does not hold is refused; one that merely reads a
/// removed tier is a state a design can hold (`RemoveTier` leaves it), so it applies.
#[test]
fn a_relation_needs_its_driven_tier_but_may_read_a_removed_one() {
    let mut design = three_tier_design();
    let before = design.clone();
    let relation = design.parse_relation("P1 - 6").expect("the relation reads");
    let mut state = ScheduleState::of(&design);
    let driven = state.tier_ids[0];
    state.tier_relations.insert(driven, relation.clone());
    state.tiers.remove(0);
    state.tier_ids.remove(0);
    state.tier_notes.clear();
    state.cheater_offsets_deg.clear();
    assert!(
        design
            .apply_edit(Edit::ReplaceSchedule(Box::new(state)))
            .is_err(),
        "the driven tier is gone"
    );
    assert_eq!(design, before);

    let mut state = ScheduleState::of(&design);
    let driven = state.tier_ids[1];
    state.tier_relations.insert(driven, relation);
    state.tiers.remove(0);
    state.tier_ids.remove(0);
    state.tier_notes.clear();
    state.cheater_offsets_deg.clear();
    design
        .apply_edit(Edit::ReplaceSchedule(Box::new(state)))
        .expect("P2 may still read the removed P1");
}

/// A design that holds a relation reading a removed tier can have a replacement undone: the
/// state the undo restores is accepted although it has the dangling read.
#[test]
fn undoing_a_replacement_over_a_dangling_relation_applies() {
    let mut design = three_tier_design();
    let relation = design.parse_relation("P1 - 6").expect("the relation reads");
    let driven = design.tier_ids[2];
    design.tier_relations.insert(driven, relation);
    design
        .apply_edit(Edit::RemoveTier { index: 0 })
        .expect("the tier goes");
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    state.tier_relations.clear();
    let mut history = History::new();
    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state)))
        .expect("the state applies");
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
}

#[test]
fn a_tier_named_like_a_concave_tier_is_refused() {
    let mut design = three_tier_design();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(&[0.0, 24.0]),
        })
        .unwrap();
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    state.tiers[1].name = "Groove".to_owned();
    assert_eq!(
        design.apply_edit(Edit::ReplaceSchedule(Box::new(state))),
        Err(EditError::at(1, 3).because(EditRefusal::NameClash))
    );
    assert_eq!(design, before);
}

/// Ids share one counter with the concave tiers: a state whose tier holds an id at or above its
/// own counter would have that id handed out again by the next `AddTier`, and one a concave tier
/// holds would name two tiers.
#[test]
fn an_id_the_counter_would_hand_out_again_or_a_concave_tier_holds_is_refused() {
    let mut design = three_tier_design();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(&[0.0, 24.0]),
        })
        .unwrap();
    let before = design.clone();

    let mut at_the_counter = ScheduleState::of(&design);
    at_the_counter.tier_ids[0] = crate::design::TierId(at_the_counter.next_tier_id);
    assert_eq!(
        design.apply_edit(Edit::ReplaceSchedule(Box::new(at_the_counter))),
        Err(EditError::at(3, 3).because(EditRefusal::InconsistentSchedule))
    );

    let mut concave_id = ScheduleState::of(&design);
    concave_id.tier_ids[0] = design.concave_tier_ids[0];
    assert_eq!(
        design.apply_edit(Edit::ReplaceSchedule(Box::new(concave_id))),
        Err(EditError::at(3, 3).because(EditRefusal::InconsistentSchedule))
    );
    assert_eq!(design, before);
}

#[test]
fn the_history_label_reads_in_plain_words() {
    let design = three_tier_design();
    let edit = Edit::ReplaceSchedule(Box::new(ScheduleState::of(&design)));
    assert_eq!(edit.describe(&design), "Edit instructions as text");
}
