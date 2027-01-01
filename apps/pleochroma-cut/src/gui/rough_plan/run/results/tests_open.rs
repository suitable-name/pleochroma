//! What publishing a new list leaves in the session, above all the list of an opened plan.

use super::{tests::empty_rendered, *};
use crate::gui::{
    rough_colour::store::PoseChoices,
    rough_plan::{
        axis::rows_need_refresh,
        run::RowsBasis,
        saved::{
            fixtures::{plain_block, sample_layout, sample_layout_in},
            open::opened_for_test,
        },
        session::Session,
    },
};
use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel, orientation::StoneChoice};

/// The 30 x 20 x 15 mm block of results A.
fn rough_a() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 30.0,
            y_mm: 20.0,
            z_mm: 15.0,
        },
        Vec::new(),
    )
}

/// A session that shows the fixture layout on `rough_a()` as a planned list; `pose` other than 0
/// is the box pose of stone 0, with the rows already shown for it.
fn showing_a(pose: u8) -> Session {
    let layout = sample_layout_in(&rough_a());
    let mut session = Session::default();
    session.history.replace_model(rough_a());
    session.after_history();
    let list = ShownPlan {
        layouts: vec![layout.clone()],
        base: vec![layout],
        plan_model: Some(rough_a()),
        ..ShownPlan::default()
    };
    store_new_list(&mut session, list);
    if pose != 0 {
        session.history.edit_overrides(|rules| {
            rules.set_stone_choice(
                0,
                0,
                StoneChoice {
                    pose,
                    ..StoneChoice::default()
                },
            );
        });
        session.after_history();
        session.run.shown.basis = RowsBasis::of(&session.history, &PoseChoices::new());
    }
    session
}

/// The pose of stone 0 of layout 0, if a choice is stored for it.
fn first_pose(session: &Session) -> Option<u8> {
    session
        .history
        .overrides
        .stones
        .get(&(0, 0))
        .map(|choice| choice.pose)
}

/// Lands the rows of `list` as the newest request.
fn publish_list(session: &mut Session, list: ShownLayouts) -> (PushAction, Pushed) {
    let generation = begin_request(&mut session.run);
    let rendered = Ok(empty_rendered());
    let action = push_action(session.run.generation, generation, rendered.is_ok());
    let outcome = apply_push_outcome(session, list, action, &rendered);
    (action, outcome)
}

/// A new list is stored with everything it belongs to, and asks for no rows.
#[test]
fn a_new_list_is_stored_with_everything_it_belongs_to_and_asks_for_no_rows() {
    for (pose_a, pose_b) in [(2, 0), (0, 2), (0, 0)] {
        let mut session = showing_a(pose_a);
        assert!(!rows_need_refresh(&session, &PoseChoices::new()));
        let (id, list) = opened_for_test(session.saved.open_seq, pose_b);
        let layouts_b = list.plan.layouts.clone();
        assert_eq!(list.plan.base, list.plan.layouts);
        assert!(list.plan.plan_overrides.stones.is_empty());
        assert!(matches!(
            &list.kind,
            ListKind::Opened(install) if install.seq == session.saved.open_seq
        ));

        let (action, outcome) = publish_list(&mut session, list);

        assert_eq!(action, PushAction::Publish);
        assert!(matches!(outcome, Pushed::Publish(Some(_))));
        assert!(!rows_need_refresh(&session, &PoseChoices::new()));
        assert_eq!(session.run.shown.layouts, layouts_b);
        assert_eq!(layouts_b, vec![sample_layout()]);
        assert_eq!(session.history.model, plain_block());
        assert_eq!(session.run.shown.plan_model, Some(plain_block()));
        assert_eq!(session.saved.source_model(), Some(&plain_block()));
        assert!(matches!(
            &session.run.shown.source,
            ResultsSource::Loaded { plan_id, .. } if *plan_id == id
        ));
        assert_eq!(session.saved.loaded_plan_id(), Some(id));
        assert!(!session.run.results_unsaved, "A pose {pose_a}");
        assert_eq!(first_pose(&session), (pose_b != 0).then_some(pose_b));
    }

    // A planned list brings no rough.
    let mut session = showing_a(2);
    let list = ShownLayouts {
        plan: ShownPlan {
            layouts: vec![sample_layout()],
            base: vec![sample_layout()],
            plan_model: Some(plain_block()),
            ..ShownPlan::default()
        },
        poses: None,
        rows_were: None,
        kind: ListKind::Planned,
    };

    let (action, outcome) = publish_list(&mut session, list);

    assert_eq!(action, PushAction::Publish);
    assert!(matches!(outcome, Pushed::Publish(None)));
    assert!(!rows_need_refresh(&session, &PoseChoices::new()));
    assert_eq!(session.run.shown.layouts, vec![sample_layout()]);
    assert!(session.history.overrides.stones.is_empty());
    assert_eq!(session.history.model, rough_a());
    assert!(session.run.results_unsaved);
}

/// When the rows of an opening or a refresh do not come, `push` leaves the list on screen,
/// says why, and lets the next try begin.
#[test]
fn a_refused_row_thread_leaves_the_list_and_says_why() {
    use crate::{
        RoughPlanModel, RoughPlanResult,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{Host, close_planner_window, host_for_test},
        },
    };
    use slint::{ComponentHandle as _, Model as _};

    /// Asks for the rows of `list` and lands `why` for them; `stale` retires an opening first.
    fn refused(host: &Rc<Host>, list: ShownLayouts, why: &str, stale: bool) {
        let generation = {
            let mut session = host.session.borrow_mut();
            let generation = begin_request(&mut session.run);
            let asked = match &list.kind {
                ListKind::Opened(open) => Asked::Opening { seq: open.seq },
                _ => Asked::Refresh(list.plan.basis.clone()),
            };
            session.run.note_asked(asked);
            if stale {
                session.retire_open();
            }
            generation
        };
        push(host, list, Err(why.to_owned()), generation);
    }

    pleochroma_cut_ui_units::on_ui_thread(|| {
        const WHY: &str =
            "The layouts could not be shown: the worker thread could not be created (refused).";
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = ShownPlan {
                layouts: vec![sample_layout()],
                base: vec![sample_layout()],
                summary: "A".to_owned(),
                ..ShownPlan::default()
            };
            session.run.keep = vec![true];
        }
        host.result_rows.set_vec(vec![RoughPlanResult {
            rank: 1,
            ..Default::default()
        }]);
        let rough = host.session.borrow().history.model.clone();

        for (row, error) in [(1, WHY), (2, WHY), (3, "")] {
            model.set_error_text("".into());
            let seq = host.session.borrow().saved.open_seq;
            let list = if row == 2 {
                ShownLayouts {
                    plan: host.session.borrow().run.shown.clone(),
                    poses: None,
                    rows_were: None,
                    kind: ListKind::Refreshed,
                }
            } else {
                opened_for_test(seq, 0).1
            };
            refused(&host, list, WHY, row == 3);

            assert_eq!(model.get_error_text(), error, "row {row}");
            let session = host.session.borrow();
            assert_eq!(session.run.shown.summary, "A", "row {row}");
            assert_eq!(session.run.keep, [true], "row {row}");
            assert_eq!(host.result_rows.row_count(), 1, "row {row}");
            assert_eq!(session.history.model, rough, "row {row}");
            if row < 3 {
                assert!(session.run.asked_now().is_none(), "row {row}");
            }
            assert_eq!(model.get_loaded_banner(), "", "row {row}");
        }
        close_planner_window();
    });
}

/// The state of the session that an opening which did not publish must have left alone.
fn assert_nothing_installed(session: &Session) {
    assert_eq!(session.history.model, rough_a());
    assert_eq!(session.run.shown.layouts, vec![sample_layout_in(&rough_a())]);
    assert_eq!(session.run.shown.source, ResultsSource::Planned);
    assert_eq!(session.saved.loaded_plan_id(), None);
    assert!(session.saved.source_model().is_none());
    assert_eq!(first_pose(session), Some(2));
}

/// Only a published opening changes the session.
#[test]
fn an_opening_that_fails_or_is_superseded_installs_nothing() {
    let mut session = showing_a(2);
    let (_, list) = opened_for_test(session.saved.open_seq, 0);
    let generation = begin_request(&mut session.run);
    let rendered: Result<Rendered, String> = Err("Could not format the layouts.".to_string());
    let action = push_action(session.run.generation, generation, rendered.is_ok());
    let outcome = apply_push_outcome(&mut session, list, action, &rendered);
    assert_eq!(action, PushAction::Fail);
    assert!(matches!(outcome, Pushed::Keep));
    assert_nothing_installed(&session);

    let mut session = showing_a(2);
    let (_, list) = opened_for_test(session.saved.open_seq, 0);
    let older = begin_request(&mut session.run);
    let newest = begin_request(&mut session.run);
    let rendered = Ok(empty_rendered());
    let action = push_action(session.run.generation, older, rendered.is_ok());
    let outcome = apply_push_outcome(&mut session, list, action, &rendered);
    assert_eq!(action, PushAction::Superseded);
    assert!(matches!(outcome, Pushed::Superseded));
    assert_eq!(session.run.generation, newest);
    assert_nothing_installed(&session);
}

/// The count of skipped designs belongs to the list: a saved plan published over a list with
/// skipped designs has none.
#[test]
fn an_opened_plan_has_no_skipped_designs_of_an_earlier_run() {
    let mut session = showing_a(0);
    session.run.shown.skipped = 12;
    session.begin_result_run(Screen::default());
    let _ = session.run.restore_replaced().expect("kept");
    assert_eq!(session.run.shown.skipped, 12, "control");

    let (_, list) = opened_for_test(session.saved.open_seq, 0);
    assert_eq!(list.plan.skipped, 0);
    let _ = publish_list(&mut session, list);
    assert_eq!(session.run.shown.skipped, 0);
    session.begin_result_run(Screen::default());
    assert_eq!(session.run.shown.skipped, 0);
    let _ = session.run.restore_replaced().expect("kept");
    assert_eq!(session.run.shown.skipped, 0);
}
