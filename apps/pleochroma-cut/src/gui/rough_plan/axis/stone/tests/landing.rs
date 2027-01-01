//! What the answer of a re-fit does to the list it was started for.

use super::*;
use crate::{
    MessageModel,
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
        run::Screen,
    },
};
use pleochroma_editor::rough_planner::axis::stone::{
    FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, NO_FIT_NOTE, STONE_CHANGED_NOTE,
};

const FIRST: StoneKey = StoneKey {
    result: 0,
    stone: 0,
};

/// A session that shows one layout as the list with the number `identity`.
fn list(identity: u64) -> Session {
    let mut session = shown(&[sample_layout()]);
    session.run.generation = identity;
    session.run.publish_revision(false, 1);
    session
}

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

fn start(session: &mut Session, key: StoneKey) {
    session.axis.stone_notes.start(key, FITTING_AGAIN_NOTE);
}

/// The text, level and state of the note of `key`.
fn note(session: &Session, key: StoneKey) -> (String, i32, bool) {
    let note = session.axis.stone_notes.of(key).expect("a note");
    (note.text.clone(), note.level, note.working)
}

#[test]
fn a_refit_lands_whatever_else_the_cutter_did_meanwhile() {
    let mut session = list(1);
    let (before, fitted) = refit_of(0);
    start(&mut session, FIRST);

    session.history.revision += 1;
    session.run.edit_revision();
    let kept = StoneChoice {
        locked: true,
        reason: "keep".into(),
        ..StoneChoice::default()
    };
    assert!(session.history.edit_overrides(|overrides| {
        overrides.set_stone_choice(0, 2, kept.clone());
        overrides.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 2,
                ..StoneChoice::default()
            },
        );
    }));
    session.after_history();

    let landed = land_refit(&mut session, 1, FIRST, &before, Ok(refitted(fitted)));

    assert_eq!(landed, Landed::Applied);
    let expected = PlacedStone {
        entry_id: 1,
        ..fitted
    };
    assert_eq!(session.run.shown.layouts[0].stones[0], expected);
    assert_eq!(session.history.edits[&0], session.run.shown.layouts[0]);
    assert!(session.history.overrides.stone_choice(0, 0).is_none_or(|choice| choice.pose == 0));
    assert_eq!(session.history.overrides.stone_choice(0, 2), Some(&kept));
    assert_eq!(
        note(&session, FIRST),
        (FITTED_AGAIN_NOTE.to_string(), 1, false)
    );
    assert!(session.history.undo_step());
    assert!(session.history.edits.is_empty());
}

#[test]
fn two_refits_of_one_layout_land_in_any_order() {
    let mut session = list(1);
    let second = StoneKey {
        result: 0,
        stone: 1,
    };
    let (before_a, fitted_a) = refit_of(0);
    let (before_b, fitted_b) = refit_of(1);
    start(&mut session, FIRST);
    start(&mut session, second);

    let landed = land_refit(&mut session, 1, second, &before_b, Ok(refitted(fitted_b)));
    assert_eq!(landed, Landed::Applied);
    let landed = land_refit(&mut session, 1, FIRST, &before_a, Ok(refitted(fitted_a)));
    assert_eq!(landed, Landed::Applied);

    let stones = &session.run.shown.layouts[0].stones;
    assert_eq!((stones[0].carat, stones[1].carat), (9.0, 9.0));
    for key in [FIRST, second] {
        assert_eq!(
            note(&session, key),
            (FITTED_AGAIN_NOTE.to_string(), 1, false),
            "{key:?}"
        );
    }
    assert!(session.history.undo_step());
    assert!(session.history.undo_step());
    assert!(!session.history.can_undo());
}

/// Stone 0 goes from 10 to 12 cubic mm, so the layout then holds 12 + 8 + 5 = 25 of them.
#[test]
fn the_yield_after_a_refit_uses_the_volume_the_worker_measured() {
    let (before, fitted) = refit_of(0);
    let planned = sample_layout();
    for (rough_volume_mm3, expected) in [
        (Some(100.0), 0.25),
        (None, planned.yield_fraction * 25.0 / 23.0),
    ] {
        let mut session = list(1);
        session.run.shown.plan_model = None;
        start(&mut session, FIRST);
        let answer = Ok(Refitted {
            stone: fitted,
            rough_volume_mm3,
        });

        let landed = land_refit(&mut session, 1, FIRST, &before, answer);

        assert_eq!(landed, Landed::Applied);
        let found = session.run.shown.layouts[0].yield_fraction;
        assert!(
            (found - expected).abs() < 1e-12,
            "{found} for {rough_volume_mm3:?}"
        );
    }
}

#[test]
fn a_refit_of_a_stone_that_changed_says_so() {
    let (before, fitted) = refit_of(0);
    let seventh = StoneKey {
        result: 0,
        stone: 7,
    };
    for (key, changed, answer, text, level) in [
        (FIRST, false, Err(NO_FIT_NOTE.to_string()), NO_FIT_NOTE, 3),
        (FIRST, true, Ok(refitted(fitted)), STONE_CHANGED_NOTE, 2),
        (seventh, false, Ok(refitted(fitted)), STONE_CHANGED_NOTE, 2),
    ] {
        let mut session = list(1);
        start(&mut session, FIRST);
        if changed {
            session.run.shown.layouts[0].stones[0].carat = 7.0;
        }
        let layouts = session.run.shown.layouts.clone();

        let landed = land_refit(&mut session, 1, key, &before, answer);

        assert_eq!(landed, Landed::Noted, "{text}");
        assert_eq!(note(&session, key), (text.to_string(), level, false));
        assert!(!session.axis.stone_notes.is_working(key));
        assert_eq!(session.run.shown.layouts, layouts);
        assert!(session.history.edits.is_empty());
        assert!(!session.history.can_undo());
    }
    assert_eq!(
        STONE_CHANGED_NOTE,
        "The stone changed meanwhile, so the piece was not fitted again."
    );
}

#[test]
fn a_refit_for_replaced_layouts_is_told_and_changes_nothing() {
    let (before, fitted) = refit_of(0);

    let mut session = list(1);
    start(&mut session, FIRST);
    session.begin_result_run(Screen::default());
    let landed = land_refit(&mut session, 1, FIRST, &before, Ok(refitted(fitted)));
    assert_eq!(landed, Landed::ListGone);

    let mut next = sample_layout();
    next.stones[0].entry_id = 55;
    session.run.shown.base = vec![next.clone()];
    session.run.shown.layouts = vec![next.clone()];
    session.run.generation = 2;
    session.run.publish_revision(true, 1);
    session.history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 2,
            locked: true,
            reason: "B".into(),
            ..StoneChoice::default()
        },
    );
    let choices = session.history.overrides.stones.clone();
    let landed = land_refit(&mut session, 1, FIRST, &before, Ok(refitted(fitted)));
    assert_eq!(landed, Landed::ListGone);
    assert_eq!(session.run.shown.layouts, vec![next]);
    assert_eq!(session.history.overrides.stones, choices);
    assert!(session.history.edits.is_empty());

    let mut third = list(3);
    let past = StoneKey {
        result: 5,
        stone: 0,
    };
    let landed = land_refit(&mut third, 3, past, &before, Ok(refitted(fitted)));
    assert_eq!(landed, Landed::ListGone);
}

#[test]
fn the_window_hears_the_end_of_a_refit() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        ComponentHandle::show(&host.window).expect("the planner shows");
        *host.session.borrow_mut() = list(1);
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);
        let messages = host.window.global::<MessageModel>();
        let (before, fitted) = refit_of(0);

        finish_refit(&host, 1, FIRST, &before, Ok(refitted(fitted)));
        assert!(model.get_can_undo());
        assert_eq!(messages.get_text().as_str(), "");

        finish_refit(&host, 9, FIRST, &before, Ok(refitted(fitted)));
        assert_eq!(
            messages.get_text().as_str(),
            "The layouts were replaced meanwhile, so the piece was not fitted again."
        );
        assert_eq!(messages.get_kind().as_str(), "info");
        assert!(model.get_can_undo());
        close_planner_window();
    });
}
