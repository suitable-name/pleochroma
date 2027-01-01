//! The stone buttons and the turn by hand in a planner window.

use super::*;
use crate::{
    MainWindow,
    gui::rough_plan::{
        axis::rules::rule_edit,
        editing::{new_model, redo_shape, undo_shape},
        editor_link::{open_in_editor, tests::memory_db},
        host::{close_planner_window, host_for_test},
    },
};
use pleochroma_cut_core::rough_plan::saved::fixtures::exact_fit_layout_in;
use pleochroma_editor::rough_planner::axis::{
    rules::FIELD_CHOICE,
    state::FreeEdit,
    stone::{
        FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, GETTING_READY_NOTE, NO_FIT_NOTE, NO_JOB_NOTE,
        TURN_NOTE,
    },
};

const FIRST: StoneKey = StoneKey {
    result: 0,
    stone: 0,
};

/// A planner that shows `session` with its first result selected.
fn planner(session: Session) -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    *host.session.borrow_mut() = session;
    host.window
        .global::<RoughPlanModel>()
        .set_selected_result(0);
    (main, host)
}

/// `layouts` as the list with the number 1, planned for the plain block.
fn planned_list(layouts: &[RoughLayout]) -> Session {
    let mut session = shown(layouts);
    session.run.shown.plan_model = Some(plain_block());
    session.run.shown.plan_settings = Some(settings());
    session.run.generation = 1;
    session.run.publish_revision(false, 1);
    session
}

fn exact() -> RoughLayout {
    exact_fit_layout_in(&plain_block())
}

/// The text, level and state of the note of `key`, or `None`.
fn note(host: &Host, key: StoneKey) -> Option<(String, i32, bool)> {
    host.session
        .borrow()
        .axis
        .stone_notes
        .of(key)
        .map(|note| (note.text.clone(), note.level, note.working))
}

fn said(text: &str, level: i32, working: bool) -> (String, i32, bool) {
    (text.to_string(), level, working)
}

/// A planner whose stone was dragged and not yet released, with the turned layout.
fn dragged() -> (MainWindow, Rc<Host>, RoughLayout) {
    let mut session = shown(&[exact()]);
    session.run.publish_revision(true, 1);
    let results = session.run.revision.identity();
    session.axis.free = Some(FreeEdit {
        results,
        key: FIRST,
        kit: cube_kit(),
    });
    let (main, host) = planner(session);
    assert_eq!(turn(&host, DVec3::X, DVec3::Y, 30.0, 0.0), Some(0));
    let turned = host.session.borrow().run.shown.layouts[0].clone();
    (main, host, turned)
}

fn shown_layout(host: &Host) -> RoughLayout {
    host.session.borrow().run.shown.layouts[0].clone()
}

#[test]
fn a_drag_is_committed_before_the_history_changes() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host, turned) = dragged();
        undo_shape(&host);
        assert_eq!(shown_layout(&host), exact(), "undo");
        redo_shape(&host);
        assert_eq!(shown_layout(&host), turned, "redo");
        close_planner_window();

        let (_main, host, turned) = dragged();
        rule_edit(&host, -1, FIELD_CHOICE, "1");
        assert_eq!(host.session.borrow().history.edits[&0], turned);
        assert!(host.session.borrow().history.can_undo());
        close_planner_window();

        let (_main, host, turned) = dragged();
        open_in_editor(&host, 0, 0);
        assert_eq!(host.session.borrow().history.edits[&0], turned);
        assert!(host.session.borrow_mut().history.undo_step());
        assert!(host.session.borrow().history.edits.is_empty());
        close_planner_window();

        let (_main, host, turned) = dragged();
        new_model(&host);
        assert!(host.session.borrow().history.edits.is_empty());
        assert_eq!(shown_layout(&host), exact(), "new");
        undo_shape(&host);
        assert_eq!(shown_layout(&host), turned, "undo after new");
        close_planner_window();

        let (_main, host) = planner(shown(&[exact()]));
        undo_shape(&host);
        assert_eq!(shown_layout(&host), exact());
        assert!(host.session.borrow().history.edits.is_empty());
        close_planner_window();
    });
}

/// A re-fit of another stone that lands in the middle of a drag keeps the dragged stone as seen.
#[test]
fn a_refit_that_lands_during_a_drag_commits_the_drag_first() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let mut session = shown(&[exact(), sample_layout()]);
        session.run.publish_revision(true, 2);
        let results = session.run.revision.identity();
        session.axis.free = Some(FreeEdit {
            results,
            key: FIRST,
            kit: cube_kit(),
        });
        let (_main, host) = planner(session);
        assert_eq!(turn(&host, DVec3::X, DVec3::Y, 30.0, 0.0), Some(0));
        let turned = shown_layout(&host);
        let other = StoneKey {
            result: 1,
            stone: 0,
        };
        let before = sample_layout().stones[0];
        let fitted = PlacedStone {
            carat: 9.0,
            ..before
        };

        finish_refit(&host, results, other, &before, Ok(refitted(fitted)));

        assert_eq!(shown_layout(&host), turned);
        assert_eq!(host.session.borrow().history.edits[&0], turned);
        assert_eq!(host.session.borrow().history.edits[&1].stones[0].carat, 9.0);
        close_planner_window();
    });
}

#[test]
fn a_stone_that_is_worked_on_takes_only_a_reason() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let mut session = shown(&[sample_layout()]);
        session.axis.stone_notes.start(FIRST, FITTING_AGAIN_NOTE);
        let (_main, host) = planner(session);
        let working = Some(said(FITTING_AGAIN_NOTE, 0, true));
        let locked = |stone: u32| {
            host.session
                .borrow()
                .history
                .overrides
                .stone_choice(0, stone)
                .is_some_and(|choice| choice.locked)
        };
        let choices = || host.session.borrow().history.overrides.stones.clone();

        for (action, text) in [
            (ACTION_POSE, "1"),
            (ACTION_LOCK, ""),
            (ACTION_REFIT, ""),
            (ACTION_FREE, ""),
        ] {
            stone_action(&host, 0, action, text);
            assert!(choices().is_empty(), "{action}");
            assert!(!host.session.borrow().history.can_undo(), "{action}");
            assert_eq!(note(&host, FIRST), working, "{action}");
        }

        stone_action(&host, 0, ACTION_REASON, "avoids the crack");
        assert_eq!(
            choices().get(&(0, 0)).map(|choice| choice.reason.clone()),
            Some("avoids the crack".to_string())
        );
        assert!(host.session.borrow_mut().history.undo_step());
        assert!(!host.session.borrow().history.can_undo());

        stone_action(&host, 1, ACTION_LOCK, "");
        assert!(locked(1), "another stone is free");
        host.session.borrow_mut().axis.stone_notes.clear(FIRST);
        stone_action(&host, 0, ACTION_LOCK, "");
        assert!(locked(0));

        let before = choices();
        stone_action(&host, 9, ACTION_LOCK, "");
        stone_action(&host, -1, ACTION_LOCK, "");
        stone_action(&host, 0, 99, "");
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(-1);
        stone_action(&host, 0, ACTION_LOCK, "");
        assert_eq!(choices(), before);
        close_planner_window();
    });
}

#[test]
fn the_ends_of_a_stone_job_stand_at_the_stone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let axis_note_is_empty = |host: &Host| host.session.borrow().axis.note.is_none();

        for layout in [sample_layout(), exact()] {
            let exact_fit = layout.exact_fit;
            let (_main, host) = planner(shown(&[layout]));
            if exact_fit {
                toggle_free(&host, FIRST);
            } else {
                start_refit(&host, FIRST);
            }
            assert_eq!(note(&host, FIRST), Some(said(NO_JOB_NOTE, 3, false)));
            assert!(axis_note_is_empty(&host));
            close_planner_window();
        }

        let (_main, host) = planner(shown(&[sample_layout()]));
        toggle_free(&host, FIRST);
        assert_eq!(note(&host, FIRST), None, "no exact fit");
        close_planner_window();

        let (_main, host) = planner(planned_list(&[sample_layout()]));
        let before = sample_layout().stones[0];
        let fitted = PlacedStone {
            carat: 9.0,
            ..before
        };
        start_refit(&host, FIRST);
        assert_eq!(note(&host, FIRST), Some(said(FITTING_AGAIN_NOTE, 0, true)));
        finish_refit(&host, 1, FIRST, &before, Err(NO_FIT_NOTE.to_string()));
        assert_eq!(note(&host, FIRST), Some(said(NO_FIT_NOTE, 3, false)));
        finish_refit(&host, 1, FIRST, &before, Ok(refitted(fitted)));
        assert_eq!(note(&host, FIRST), Some(said(FITTED_AGAIN_NOTE, 1, false)));
        assert!(axis_note_is_empty(&host));
        close_planner_window();

        let (_main, host) = planner(planned_list(&[exact()]));
        toggle_free(&host, FIRST);
        assert_eq!(note(&host, FIRST), Some(said(GETTING_READY_NOTE, 0, true)));
        land_free(&host, 1, FIRST, Ok(cube_kit()));
        assert_eq!(note(&host, FIRST), Some(said(TURN_NOTE, 0, false)));
        assert!(is_turning(&host));
        toggle_free(&host, FIRST);
        assert_eq!(note(&host, FIRST), None);
        assert!(!is_turning(&host));
        land_free(&host, 1, FIRST, Err("No outline.".to_string()));
        assert_eq!(note(&host, FIRST), Some(said("No outline.", 3, false)));
        assert!(!is_turning(&host));
        assert!(axis_note_is_empty(&host));
        close_planner_window();
    });
}

#[test]
fn a_prepared_turn_starts_only_where_it_still_belongs() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let start = || {
            let mut session = planned_list(&[exact(), sample_layout()]);
            session.axis.stone_notes.start(FIRST, GETTING_READY_NOTE);
            planner(session)
        };
        let waiting = Some(said(GETTING_READY_NOTE, 0, true));

        let (_main, host) = start();
        land_free(&host, 1, FIRST, Ok(cube_kit()));
        assert!(is_turning(&host));
        assert_eq!(note(&host, FIRST), Some(said(TURN_NOTE, 0, false)));
        assert_eq!(host.window.global::<RoughPlanModel>().get_free_stone(), 0);
        close_planner_window();

        for answer in [Ok(cube_kit()), Err("No outline.".to_string())] {
            let (_main, host) = start();
            land_free(&host, 9, FIRST, answer);
            assert!(!is_turning(&host));
            assert_eq!(note(&host, FIRST), waiting);
            close_planner_window();
        }

        let (_main, host) = start();
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(1);
        land_free(&host, 1, FIRST, Ok(cube_kit()));
        assert!(!is_turning(&host));
        assert_eq!(note(&host, FIRST), None);
        close_planner_window();

        let (_main, host) = start();
        host.session.borrow_mut().history.overrides.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        land_free(&host, 1, FIRST, Ok(cube_kit()));
        assert!(!is_turning(&host));
        assert_eq!(note(&host, FIRST), None);
        close_planner_window();

        let (_main, host) = start();
        land_free(&host, 1, FIRST, Err("No outline.".to_string()));
        assert!(!is_turning(&host));
        assert_eq!(note(&host, FIRST), Some(said("No outline.", 3, false)));
        close_planner_window();
    });
}

/// A planner in which the first stone of the first of two exact fits is being turned.
fn turning() -> (MainWindow, Rc<Host>) {
    let (main, host) = planner(planned_list(&[exact(), exact()]));
    land_free(&host, 1, FIRST, Ok(cube_kit()));
    assert!(is_turning(&host));
    (main, host)
}

fn free_stone(host: &Host) -> i32 {
    host.window.global::<RoughPlanModel>().get_free_stone()
}

#[test]
fn a_turn_ends_only_for_its_own_reasons() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = turning();
        host.window
            .global::<RoughPlanModel>()
            .set_selected_group(0);
        host.session.borrow_mut().history.revision += 1;
        host.session.borrow_mut().run.edit_revision();
        push(&host);
        assert!(is_turning(&host));
        assert_eq!(free_stone(&host), 0);
        assert_eq!(turn(&host, DVec3::X, DVec3::Y, 30.0, 0.0), Some(0));
        finish_turn(&host);
        assert!(is_turning(&host));
        assert!(host.session.borrow_mut().history.undo_step());
        assert!(!host.session.borrow().history.can_undo());
        close_planner_window();

        let (_main, host) = turning();
        undo_shape(&host);
        push(&host);
        assert!(is_turning(&host));
        close_planner_window();

        let (_main, host) = turning();
        let other = StoneKey {
            result: 1,
            stone: 0,
        };
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(1);
        toggle_free(&host, other);
        assert_eq!(note(&host, FIRST), None);
        assert_eq!(note(&host, other), Some(said(GETTING_READY_NOTE, 0, true)));
        close_planner_window();

        let (_main, host) = turning();
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(1);
        push(&host);
        assert!(!is_turning(&host));
        assert_eq!(note(&host, FIRST), None);
        assert_eq!(free_stone(&host), -1);
        close_planner_window();

        a_lock_and_a_new_list_end_the_turn();

        let (_main, host) = planner(planned_list(&[exact()]));
        assert_eq!(turn(&host, DVec3::X, DVec3::Y, 30.0, 0.0), None);
        finish_turn(&host);
        assert!(!host.session.borrow().history.can_undo());
        close_planner_window();
    });
}

/// Call it on the window thread.
fn a_lock_and_a_new_list_end_the_turn() {
    let (_main, host) = turning();
    host.session.borrow_mut().history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            locked: true,
            ..StoneChoice::default()
        },
    );
    push(&host);
    assert!(!is_turning(&host));
    assert_eq!(note(&host, FIRST), None);
    close_planner_window();

    let (_main, host) = turning();
    {
        let mut session = host.session.borrow_mut();
        session.run.generation += 1;
        session.run.publish_revision(false, 2);
    }
    push(&host);
    assert!(!is_turning(&host));
    close_planner_window();
}
