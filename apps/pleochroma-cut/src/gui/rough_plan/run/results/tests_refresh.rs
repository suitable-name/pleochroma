//! What a refresh of the shown rows may touch, and what a new list ends.

use super::{
    design_data::tests::library_with_curves,
    tests::{empty_rendered, shown},
    *,
};
use crate::gui::{
    rough_colour::store::PoseChoices,
    rough_plan::{
        axis::rows_need_refresh,
        run::RowsBasis,
        saved::fixtures::{exact_fit_layout_in, plain_block, sample_layout, settings},
        session::Session,
    },
};
use pleochroma_cut_core::rough_plan::{
    job::append_locked, orientation::StoneChoice, saved::fixtures::sample_stones,
};
use pleochroma_editor::rough_planner::history::ModelHistory;
use slint::Model as _;

/// The "Optics" line of every design of `row`, by entry id.
fn optics_of(row: &ResultRow) -> Vec<(i32, String)> {
    let mut lines: Vec<(i32, String)> = row
        .groups
        .iter()
        .map(|group| {
            let line = group
                .metrics
                .iter()
                .find(|(label, _)| label == "Optics")
                .map(|(_, value)| value.clone())
                .expect("every group has an Optics line");
            (group.entry_id, line)
        })
        .collect();
    lines.sort();
    lines
}

/// A refresh formats from what the list already has: it reads no design and formats only the
/// layout whose stone was turned.
#[test]
fn a_refresh_reads_no_design_and_formats_one_row() {
    let plan = ShownPlan {
        layouts: vec![
            exact_fit_layout_in(&plain_block()),
            sample_layout(),
            sample_layout(),
        ],
        plan_model: Some(plain_block()),
        plan_settings: Some(settings()),
        ..ShownPlan::default()
    };
    let first = render_result(&library_with_curves(), &plan, None, None).expect("formats");

    let mut history = ModelHistory::default();
    history.overrides.set_stone_choice(
        1,
        0,
        StoneChoice {
            pose: 1,
            ..StoneChoice::default()
        },
    );
    let poses = PoseSnapshot {
        planner: history.overrides.clone(),
        wizard: PoseChoices::new(),
    };
    let turned_plan = ShownPlan {
        data: Some(Arc::clone(&first.data)),
        rows: Arc::new(first.rows.clone()),
        basis: RowsBasis::of(&history, &PoseChoices::new()),
        ..plan
    };
    let empty = Mutex::new(Database::new(Some(":memory:")).expect("opens"));
    let again = render_result(
        &empty,
        &turned_plan,
        Some(&poses),
        Some(&RowsBasis::default()),
    )
    .expect("formats");

    assert!(Arc::ptr_eq(&first.data, &again.data));
    assert_eq!(again.rows[0], first.rows[0]);
    assert_eq!(again.rows[2], first.rows[2]);
    assert_eq!(optics_of(&again.rows[1]), optics_of(&first.rows[1]));
    assert!(
        optics_of(&again.rows[1])
            .iter()
            .all(|(_, line)| line != "not generated yet")
    );

    // Control: without the data of the list the empty library has no curves.
    let without = ShownPlan {
        data: None,
        ..turned_plan
    };
    let read = render_result(&empty, &without, None, None).expect("formats");
    assert!(
        optics_of(&read.rows[1])
            .iter()
            .all(|(_, line)| line == "not generated yet")
    );
}

/// The poses of a color wizard that turned stone 0.
fn turned() -> PoseChoices {
    PoseChoices::from([((0, 0), 2)])
}

/// Asks for the rows of `session` worked out with the wizard's poses `wizard`, as
/// `show_layouts` does; returns the request's generation.
fn ask(session: &mut Session, wizard: &PoseChoices) -> u64 {
    let generation = begin_request(&mut session.run);
    let basis = RowsBasis::of(&session.history, wizard);
    session.run.note_asked(Asked::Refresh(basis));
    generation
}

/// The list of `session`, formatted again with the basis `basis`.
fn refreshed(session: &Session, basis: RowsBasis) -> ShownLayouts {
    ShownLayouts {
        plan: ShownPlan {
            basis,
            ..session.run.shown.clone()
        },
        poses: None,
        rows_were: None,
        kind: ListKind::Refreshed,
    }
}

/// A session that shows one planned layout with a star, whose rows were worked out with the color
/// wizard's poses `wizard`.
fn showing(wizard: &PoseChoices) -> Session {
    let mut session = Session::default();
    let basis = RowsBasis::of(&session.history, wizard);
    session.run.shown = ShownPlan {
        layouts: vec![sample_layout()],
        base: vec![sample_layout()],
        plan_model: Some(plain_block()),
        material_name: "Quartz".to_owned(),
        basis,
        ..ShownPlan::default()
    };
    session.run.keep = vec![true];
    session.run.publish_revision(false, 1);
    session
}

/// A run that set the list aside leaves nothing that could be refreshed, although the wizard's
/// poses are gone from the window.
#[test]
fn nothing_is_refreshed_while_a_run_holds_the_results_aside() {
    let turned = PoseChoices::from([((0, 0), 2)]);
    let mut session = showing(&turned);
    assert!(!rows_need_refresh(&session, &turned));
    assert!(rows_need_refresh(&session, &PoseChoices::new()));
    session.begin_result_run(Screen::default());
    assert!(!rows_need_refresh(&session, &PoseChoices::new()));
    let _ = session.run.restore_replaced().expect("kept");
    assert!(!rows_need_refresh(&session, &turned));
}

/// Rows formatted again are no new list: what a run set aside, the question, the star and the
/// revision stay.
#[test]
fn a_refresh_never_drops_the_results_a_run_set_aside() {
    let mut session = showing(&PoseChoices::new());
    session.begin_result_run(Screen {
        selected_result: 3,
        ..Screen::default()
    });
    session.run.pending = Some(Box::new(|_| {}));
    let revision = session.run.revision;
    let list = shown(vec![sample_layout()], true);

    let outcome = apply_push_outcome(
        &mut session,
        list,
        PushAction::Publish,
        &Ok(empty_rendered()),
    );

    assert!(matches!(outcome, Pushed::Publish(None)));
    assert!(session.run.pending.is_some());
    assert_eq!(session.run.revision, revision);
    assert_eq!(
        session
            .run
            .restore_replaced()
            .map(|screen| screen.selected_result),
        Some(3)
    );
    assert_eq!(session.run.shown.material_name, "Quartz");
    assert_eq!(session.run.keep, [true]);
}

/// A published refresh writes the basis of its request and leaves the question, the star and
/// the revision.
#[test]
fn a_refresh_leaves_the_question_and_the_stars_alone() {
    let mut session = showing(&PoseChoices::new());
    session.run.pending = Some(Box::new(|_| {}));
    let revision = session.run.revision;
    let wanted = RowsBasis::of(&session.history, &turned());
    let generation = ask(&mut session, &turned());
    let list = refreshed(&session, wanted.clone());
    assert!(session.run.shown.basis != wanted);

    let action = push_action(session.run.generation, generation, true);
    let _ = apply_push_outcome(&mut session, list, action, &Ok(empty_rendered()));

    assert!(session.run.shown.basis == wanted);
    assert!(session.run.pending.is_some());
    assert_eq!(session.run.keep, [true]);
    assert_eq!(session.run.revision, revision);
    assert!(session.run.asked_now().is_none());
    assert!(!rows_need_refresh(&session, &turned()));
}

/// What was asked for counts only while it is on its way.
#[test]
fn a_refresh_that_did_not_land_is_asked_for_again() {
    let other = PoseChoices::from([((0, 0), 3)]);

    let mut session = showing(&PoseChoices::new());
    assert!(rows_need_refresh(&session, &turned()), "not asked for");

    let _ = ask(&mut session, &turned());
    assert!(!rows_need_refresh(&session, &turned()), "on its way");
    assert!(rows_need_refresh(&session, &other), "something else");

    session.begin_result_run(Screen::default());
    let _ = session.run.restore_replaced().expect("kept");
    assert!(rows_need_refresh(&session, &turned()), "after a cancel");

    let mut session = showing(&PoseChoices::new());
    let _ = ask(&mut session, &turned());
    let basis = RowsBasis::of(&session.history, &turned());
    let list = refreshed(&session, basis);
    let failed: Result<Rendered, String> = Err("The layouts could not be shown.".to_owned());
    let outcome = apply_push_outcome(&mut session, list, PushAction::Fail, &failed);
    assert!(matches!(outcome, Pushed::Keep));
    assert!(rows_need_refresh(&session, &turned()), "after a failure");

    let mut session = showing(&PoseChoices::new());
    let _ = ask(&mut session, &turned());
    let basis = RowsBasis::of(&session.history, &turned());
    let list = refreshed(&session, basis);
    let _ = begin_request(&mut session.run);
    let _ = apply_push_outcome(
        &mut session,
        list,
        PushAction::Superseded,
        &Ok(empty_rendered()),
    );
    assert!(session.run.asked_now().is_none(), "a newer request");
}

/// While the rows of a plan being opened are on their way nothing is refreshed.
#[test]
fn a_refresh_does_not_overtake_a_plan_being_opened() {
    let mut session = showing(&PoseChoices::new());
    let _ = begin_request(&mut session.run);
    session.run.note_asked(Asked::Opening {
        seq: session.saved.open_seq,
    });
    assert!(!rows_need_refresh(&session, &turned()));

    session.retire_open();
    assert!(rows_need_refresh(&session, &turned()));
}

/// `publish_refresh` writes texts into the rows and touches nothing else of the list.
#[test]
fn refreshed_rows_change_nothing_else_in_the_window() {
    use crate::{
        RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = ShownPlan {
                layouts: vec![sample_layout(); 2],
                material_name: "Quartz".to_owned(),
                ..ShownPlan::default()
            };
            session.run.keep = vec![true, false];
        }
        host.result_rows.set_vec(vec![
            RoughPlanResult {
                rank: 1,
                keep: true,
                ..Default::default()
            },
            RoughPlanResult {
                rank: 2,
                ..Default::default()
            },
        ]);
        model.set_selected_result(1);
        model.set_selected_group(0);
        model.set_expanded_index(1);
        model.set_keep_count(1);
        model.set_summary("2 layouts from 5 designs -- 1.2 s".into());
        model.set_loaded_banner("Saved plan".into());
        model.set_confirm_replace_open(true);

        let list = shown(vec![sample_layout(); 2], true);
        let rendered = render_result(&host.db, &list.plan, None, None).expect("the rows format");
        publish_refresh(&host, rendered);

        for (index, keep) in [(0, true), (1, false)] {
            let row = host.result_rows.row_data(index).expect("the row");
            assert_eq!(row.total_ct, "0.40 ct", "row {index}");
            assert_eq!(row.keep, keep, "row {index}");
        }
        assert_eq!(model.get_selected_result(), 1);
        assert_eq!(model.get_selected_group(), 0);
        assert_eq!(model.get_expanded_index(), 1);
        assert_eq!(model.get_keep_count(), 1);
        assert_eq!(model.get_summary(), "2 layouts from 5 designs -- 1.2 s");
        assert_eq!(model.get_loaded_banner(), "Saved plan");
        assert!(model.get_confirm_replace_open());
        close_planner_window();
    });
}

/// The count, the stars and the unsaved mark come from the state, and a list shown again
/// brings them back.
#[test]
fn the_window_says_what_the_shown_list_says() {
    use crate::{
        RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let look = || {
            (
                model.get_skipped_count(),
                model.get_keep_count(),
                model.get_results_unsaved(),
            )
        };
        {
            let mut session = host.session.borrow_mut();
            session.run.shown = ShownPlan {
                layouts: vec![sample_layout(); 2],
                skipped: 12,
                ..ShownPlan::default()
            };
            session.run.keep = vec![true, false];
            session.run.results_unsaved = true;
            session.run.shown.source = ResultsSource::Loaded {
                plan_id: 4,
                name: "Aqua".to_owned(),
                created_at: 1_790_726_400,
            };
        }
        push_list_facts(&host);
        assert_eq!(look(), (12, 1, true));

        let screen = Screen {
            rows: vec![RoughPlanResult {
                rank: 1,
                ..Default::default()
            }],
            selected_result: 0,
            selected_group: -1,
            expanded_index: 1,
        };
        host.session.borrow_mut().begin_result_run(screen);
        push_list_facts(&host);
        assert_eq!(look(), (0, 0, false));

        let screen = host.session.borrow_mut().run.restore_replaced().expect("kept");
        show_again(&host, screen);
        assert_eq!(look(), (12, 1, true));
        assert_eq!(host.result_rows.row_count(), 1);
        assert_eq!(model.get_selected_result(), 0);
        assert_eq!(model.get_expanded_index(), 1);
        let banner = host.session.borrow().run.banner();
        assert!(banner.starts_with("Saved plan \"Aqua\""), "{banner}");
        assert_eq!(model.get_loaded_banner(), banner.as_str());
        close_planner_window();
    });
}

/// The window says whether the time limit ended the list and which limit Plan Again with More
/// Time would use.
#[test]
fn the_window_names_the_limit_the_button_uses() {
    use crate::{
        RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        for (stopped_at, expected) in [
            (Some(120), (true, 240)),
            (Some(86_400), (true, 0)),
            (None, (false, 0)),
        ] {
            host.session.borrow_mut().run.shown.stopped_at_limit = stopped_at;
            push_list_facts(&host);
            assert_eq!(
                (model.get_stopped_at_limit(), model.get_more_time_secs()),
                expected,
                "{stopped_at:?}"
            );
        }
        close_planner_window();
    });
}

/// The line of the plan survives a refresh, in the state and in the window.
#[test]
fn turning_a_stone_keeps_the_summary_of_the_plan() {
    use crate::{
        RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let line = "10 layouts from 2,431 designs -- 3.2 s; 4 designs could not be measured";
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let look = || {
            let summary = host.session.borrow().run.shown.summary.clone();
            (summary, model.get_summary().to_string())
        };
        let expected = (line.to_owned(), line.to_owned());
        let list = ShownPlan {
            layouts: vec![sample_layout()],
            summary: line.to_owned(),
            ..ShownPlan::default()
        };
        store_new_list(&mut host.session.borrow_mut(), list);
        push_list_facts(&host);
        assert_eq!(look(), expected);

        let list = {
            let session = host.session.borrow();
            let mut list = refreshed(&session, session.run.shown.basis.clone());
            list.plan.summary.clear();
            list
        };
        let _ = apply_push_outcome(
            &mut host.session.borrow_mut(),
            list,
            PushAction::Publish,
            &Ok(empty_rendered()),
        );
        publish_refresh(&host, empty_rendered());
        assert_eq!(look(), expected);

        push_list_facts(&host);
        assert_eq!(look(), expected);
        close_planner_window();
    });
}

/// A new list drops the set-aside results and the question, clears the stars, and treats a fresh
/// and an opened list by their source.
#[test]
fn a_new_list_ends_what_a_run_set_aside() {
    let opened = ResultsSource::Loaded {
        plan_id: 3,
        name: "Aqua".to_owned(),
        created_at: 5,
    };
    for source in [ResultsSource::Planned, opened] {
        let fresh = source == ResultsSource::Planned;
        let mut session = showing(&PoseChoices::new());
        session.begin_result_run(Screen::default());
        session.run.pending = Some(Box::new(|_| {}));
        session.kept_reasons = vec!["crack".to_owned()];
        let opening = session.saved.open_seq;
        let mut with_lock = sample_layout();
        append_locked(&mut with_lock, &[sample_stones()[0]], None);
        if !fresh {
            session.history.overrides.set_stone_choice(
                0,
                1,
                StoneChoice {
                    pose: 2,
                    ..StoneChoice::default()
                },
            );
        }
        let list = ShownPlan {
            layouts: vec![with_lock],
            source,
            ..ShownPlan::default()
        };

        store_new_list(&mut session, list);

        assert!(session.run.replaced.is_none());
        assert!(session.run.pending.is_none());
        assert_eq!(session.run.keep, [false]);
        assert_eq!(session.saved.open_seq, opening + 1);
        if fresh {
            let choice = session
                .history
                .overrides
                .stone_choice(0, 3)
                .expect("the locked stone");
            assert!(choice.locked);
            assert_eq!(choice.reason, "crack");
            assert_eq!(session.kept_reasons, [] as [String; 0]);
            assert!(session.run.results_unsaved);
        } else {
            let choices: Vec<_> = session.history.overrides.stones.keys().copied().collect();
            assert_eq!(choices, [(0, 1)]);
            assert_eq!(
                session
                    .history
                    .overrides
                    .stone_choice(0, 1)
                    .map(|choice| choice.pose),
                Some(2)
            );
            assert_eq!(session.kept_reasons.len(), 1);
            assert!(!session.run.results_unsaved);
        }
    }
}
