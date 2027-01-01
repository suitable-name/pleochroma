//! The landing of a re-fit, the end of a turn by hand and when a turn goes on.

use super::*;
use crate::rough_planner::axis::stone::{FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, NO_FIT_NOTE};
use pleochroma_cut_core::rough_plan::saved::fixtures::{
    QUARTER_TURN, exact_fit_layout_in, plain_block, sample_layout,
};

const FIRST: StoneKey = StoneKey {
    result: 0,
    stone: 0,
};

/// The stone `index` of the sample layout and what a re-fit of it gives.
fn refit_of(index: usize) -> (PlacedStone, PlacedStone) {
    let before = sample_layout().stones[index];
    let fitted = PlacedStone {
        entry_id: 40,
        carat: 9.0,
        volume_mm3: 12.0,
        ..before
    };
    (before, fitted)
}

const fn answer(stone: PlacedStone) -> Refitted {
    Refitted {
        stone,
        rough_volume_mm3: Some(240.0),
    }
}

/// A history with a lock and a Reason on stone 2 and a box pose on stone 0, and the note of the
/// running job of `key`.
fn state(key: StoneKey) -> (ModelHistory, StoneNotes) {
    let mut history = ModelHistory::default();
    assert!(history.edit_overrides(|overrides| {
        overrides.set_stone_choice(
            0,
            2,
            StoneChoice {
                locked: true,
                reason: "keep".into(),
                ..StoneChoice::default()
            },
        );
        overrides.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 2,
                ..StoneChoice::default()
            },
        );
    }));
    let mut notes = StoneNotes::default();
    notes.start(key, FITTING_AGAIN_NOTE);
    (history, notes)
}

fn assert_untouched(history: &ModelHistory, before: &ModelHistory) {
    assert_eq!(history.edits, before.edits);
    assert_eq!(history.overrides, before.overrides);
    assert_eq!(history.can_undo(), before.can_undo());
}

#[test]
fn a_refit_lands_on_its_stone_or_says_why_not() {
    let layout = sample_layout();
    let (before, fitted) = refit_of(0);

    let (mut history, mut notes) = state(FIRST);
    let landed = land_refit(
        &mut history,
        &mut notes,
        Some(&layout),
        FIRST,
        &before,
        Ok(answer(fitted)),
    );
    assert_eq!(landed, Landed::Applied);
    let changed = &history.edits[&0];
    assert_eq!(
        changed.stones[0],
        PlacedStone {
            entry_id: 1,
            ..fitted
        }
    );
    assert!((changed.total_volume_mm3 - 25.0).abs() < 1e-9);
    assert!((changed.yield_fraction - 25.0 / 240.0).abs() < 1e-12);
    assert_eq!(
        history
            .overrides
            .stone_choice(0, 0)
            .map_or(0, |choice| choice.pose),
        0
    );
    assert_eq!(
        history
            .overrides
            .stone_choice(0, 2)
            .map(|choice| (choice.locked, choice.reason.as_str())),
        Some((true, "keep"))
    );
    assert_ne!(
        notes.of(FIRST).map(|note| note.text.as_str()),
        Some(FITTED_AGAIN_NOTE),
        "the caller tells it"
    );
    assert!(history.undo_step());
    assert!(history.edits.is_empty(), "one step");

    let (mut history, mut notes) = state(FIRST);
    let (untouched, _) = state(FIRST);
    let landed = land_refit(
        &mut history,
        &mut notes,
        None,
        FIRST,
        &before,
        Ok(answer(fitted)),
    );
    assert_eq!(landed, Landed::ListGone);
    assert_untouched(&history, &untouched);

    let mut other = layout.clone();
    other.stones[0].carat += 1.0;
    let past = StoneKey {
        result: 0,
        stone: 7,
    };
    let rows = [
        (&layout, FIRST, Err(NO_FIT_NOTE.to_string()), NO_FIT_NOTE, 3),
        (&other, FIRST, Ok(answer(fitted)), STONE_CHANGED_NOTE, 2),
        (&layout, past, Ok(answer(fitted)), STONE_CHANGED_NOTE, 2),
    ];
    for (shown, key, given, text, level) in rows {
        let (mut history, mut notes) = state(key);
        let (untouched, _) = state(key);
        let landed = land_refit(&mut history, &mut notes, Some(shown), key, &before, given);
        assert_eq!(landed, Landed::Noted, "{text}");
        let note = notes.of(key).expect("a note");
        assert_eq!(
            (note.text.as_str(), note.level, note.working),
            (text, level, false)
        );
        assert_untouched(&history, &untouched);
    }
}

/// A re-fit that finds the stone just as it stands is no undo step, also as the first one of
/// its layout. Fails when Undo would take back a step that changed nothing on screen.
#[test]
fn a_refit_that_changes_nothing_is_no_step() {
    let mut layout = sample_layout();
    let before = layout.stones[0];
    // The totals of the layout as an answer writes them.
    assert!(replace_stone(&mut layout, 0, before, Some(240.0)));
    let mut history = ModelHistory::default();
    let mut notes = StoneNotes::default();
    for round in 0..2 {
        let landed = land_refit(
            &mut history,
            &mut notes,
            Some(&layout),
            FIRST,
            &before,
            Ok(answer(before)),
        );
        assert_eq!(landed, Landed::Applied, "round {round}");
        assert!(history.edits.is_empty(), "round {round}");
        assert!(!history.can_undo(), "round {round}");
    }

    // The pose chosen for the stone is dropped all the same, and that is a step.
    let (mut history, mut notes) = state(FIRST);
    let landed = land_refit(
        &mut history,
        &mut notes,
        Some(&layout),
        FIRST,
        &before,
        Ok(answer(before)),
    );
    assert_eq!(landed, Landed::Applied);
    let pose = |history: &ModelHistory| {
        let choice = history.overrides.stone_choice(0, 0);
        choice.map_or(0, |choice| choice.pose)
    };
    assert_eq!(pose(&history), 0);
    assert!(history.undo_step());
    assert_eq!(pose(&history), 2);
}

#[test]
fn the_answers_of_two_stones_both_land() {
    let second = StoneKey {
        result: 0,
        stone: 1,
    };
    let (mut history, mut notes) = state(FIRST);
    notes.start(second, FITTING_AGAIN_NOTE);
    let mut shown = sample_layout();
    for (key, index) in [(second, 1), (FIRST, 0)] {
        let (before, fitted) = refit_of(index);
        let landed = land_refit(
            &mut history,
            &mut notes,
            Some(&shown),
            key,
            &before,
            Ok(answer(fitted)),
        );
        assert_eq!(landed, Landed::Applied);
        shown = history.edits[&0].clone();
    }
    for stone in &shown.stones[..2] {
        assert!((stone.volume_mm3 - 12.0).abs() < 1e-9);
    }
    assert!(history.undo_step());
    assert!(history.undo_step());
    assert!(history.edits.is_empty(), "two steps");
}

/// One turn: the list, the selection, the choices and whether it goes on.
struct Turn {
    same_list: bool,
    selected: i32,
    choice: Option<(u32, StoneChoice)>,
    goes_on: bool,
}

#[test]
fn a_turn_ends_with_its_layout_its_list_or_a_lock() {
    let key = StoneKey {
        result: 1,
        stone: 0,
    };
    let lock = StoneChoice {
        locked: true,
        ..StoneChoice::default()
    };
    let reason = StoneChoice {
        reason: "why".into(),
        ..StoneChoice::default()
    };
    let turn = |same_list, selected, choice, goes_on| Turn {
        same_list,
        selected,
        choice,
        goes_on,
    };
    for (row, case) in [
        turn(true, 1, None, true),
        turn(true, 1, Some((0, reason)), true),
        turn(true, 0, None, false),
        turn(true, -1, None, false),
        turn(false, 1, None, false),
        turn(true, 1, Some((0, lock.clone())), false),
        turn(true, 1, Some((1, lock)), true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut overrides = PlanSettingsOverrides::default();
        if let Some((stone, choice)) = case.choice {
            overrides.set_stone_choice(key.result, stone, choice);
        }
        assert_eq!(
            turn_goes_on(case.same_list, case.selected, key, &overrides),
            case.goes_on,
            "row {row}"
        );
    }
}

#[test]
fn a_turn_is_one_step_and_no_turn_is_none() {
    let committed = exact_fit_layout_in(&plain_block());
    let mut history = ModelHistory::default();
    let chosen = StoneChoice {
        pose: 1,
        reason: "why".into(),
        ..StoneChoice::default()
    };
    assert!(history.edit_overrides(|overrides| overrides.set_stone_choice(0, 0, chosen.clone())));
    assert!(!commit_turn(&mut history, &committed, &committed, FIRST));
    assert!(history.edits.is_empty());
    assert_eq!(history.overrides.stone_choice(0, 0), Some(&chosen));

    let mut turned = committed.clone();
    turned.stones[0].pose.axes = QUARTER_TURN;
    assert!(commit_turn(&mut history, &committed, &turned, FIRST));
    assert_eq!(history.edits[&0], turned);
    let choice = history.overrides.stone_choice(0, 0).expect("a choice");
    assert_eq!(
        (choice.pose, choice.free_pose, choice.reason.as_str()),
        (0, Some(turned.stones[0].pose), "why")
    );

    let held = history.edits[&0].clone();
    assert!(!commit_turn(&mut history, &held, &turned, FIRST));
    let past = StoneKey {
        result: 0,
        stone: 3,
    };
    assert!(!commit_turn(&mut history, &committed, &turned, past));
    let mut empty = committed.clone();
    empty.stones.clear();
    assert!(!commit_turn(&mut history, &committed, &empty, FIRST));

    assert!(history.undo_step());
    assert!(history.edits.is_empty(), "one step");
    assert_eq!(history.overrides.stone_choice(0, 0), Some(&chosen));
}
