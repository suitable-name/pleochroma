//! Tests of the results push: which render changes the shown results and which one keeps them.

use super::{
    design_data::{Previews, decode_fronts, decoded_with},
    *,
};
use crate::gui::{
    batch::batch_queue::local_lane_count,
    rough_colour::{
        preview::{PlanColorRead, PoseOption, PreviewInputs, StoredColor},
        store::PoseChoices,
        test_store::watermelon,
    },
    rough_plan::{
        axis::{PoseSignature, rows_need_refresh},
        plan_color::PlanColor,
        run::RowsBasis,
        saved::fixtures::sample_layout,
        session::Session,
    },
};
use pleochroma_cut_core::rough_plan::{CutOrder, CutPlan, orientation::PlanSettingsOverrides};
use pleochroma_editor::rough_planner::{
    base::blank_model,
    history::{LayoutEdits, ModelHistory},
};
use slint::{Model as _, Rgba8Pixel, SharedPixelBuffer};

/// The list an opening builds for a plan with one stone turned by the wizard, and one read of
/// that plan's color.
fn turned_plan() -> (Session, PlanColorRead) {
    let poses = PoseChoices::from([((0, 0), 1)]);
    let mut session = Session::default();
    store_new_list(
        &mut session,
        ShownPlan {
            layouts: vec![sample_layout()],
            base: vec![sample_layout()],
            basis: RowsBasis {
                edits: LayoutEdits::default(),
                poses: PoseSignature::of(&PlanSettingsOverrides::default(), &poses),
            },
            color: PlanColor::opened_with(poses.clone(), PoseOption::BestColour),
            ..ShownPlan::default()
        },
    );
    let inputs = Arc::new(PreviewInputs {
        plan_id: 1,
        rough_zoned: watermelon(),
    });
    let read = PlanColorRead {
        poses,
        option: PoseOption::BestColour,
        color: StoredColor::Ready(inputs),
    };
    (session, read)
}

#[test]
fn an_opened_plan_with_turned_stones_comes_to_rest() {
    let (mut session, read) = turned_plan();
    let poses = read.poses.clone();
    let mut renders = 0;
    for round in 1..=10 {
        session.run.shown.color.begin_read();
        assert_eq!(session.run.shown.color.poses(), &poses, "round {round}");
        if rows_need_refresh(&session, session.run.shown.color.poses()) {
            renders += 1;
            let shown = session.run.shown.clone();
            store_refresh(&mut session, shown);
        }
        let changed = session.run.shown.color.take(read.clone());
        assert_eq!(changed, round == 1, "round {round}");
        assert_eq!(session.run.shown.color.poses(), &poses, "round {round}");
    }
    assert_eq!(renders, 0);
}

#[test]
fn a_refresh_and_a_cancelled_run_keep_the_color() {
    let (mut session, read) = turned_plan();
    let poses = read.poses.clone();
    session.run.shown.color.begin_read();
    session.run.shown.color.take(read);
    let held = session.run.shown.color.clone();
    assert!(held.inputs().is_some());

    let refreshed = ShownPlan {
        layouts: vec![sample_layout(); 2],
        color: PlanColor::default(),
        ..session.run.shown.clone()
    };
    store_refresh(&mut session, refreshed);
    assert_eq!(session.run.shown.color, held);
    assert_eq!(session.run.shown.color.poses(), &poses);

    let empty = |session: &Session| {
        let color = &session.run.shown.color;
        assert!(color.inputs().is_none());
        assert!(color.poses().is_empty());
        assert_eq!(color.color(), &StoredColor::Absent);
    };
    session.begin_result_run(Screen::default());
    empty(&session);
    assert!(session.run.restore_replaced().is_some());
    assert_eq!(session.run.shown.color, held);
    store_new_list(
        &mut session,
        ShownPlan {
            layouts: vec![sample_layout()],
            ..ShownPlan::default()
        },
    );
    empty(&session);
}

/// Rows formatted before a delete do not bring the plan's name back.
#[test]
fn a_refresh_that_lands_late_keeps_the_plan_detached() {
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.shown.source = ResultsSource::Loaded {
        plan_id: 4,
        name: "Aqua".to_owned(),
        created_at: 1,
    };
    let refreshed = session.run.shown.clone();
    session.run.detach_from_plan();
    store_refresh(&mut session, refreshed);
    assert_eq!(session.run.shown.source, ResultsSource::Detached);
    assert!(session.run.results_unsaved);
}

#[test]
fn rough_plan_fronts_are_identical_with_a_refused_helper() {
    use crate::harness_support::refuse_next_thread;
    use std::io::Cursor;

    let png = || {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("test preview PNG");
        bytes.into_inner()
    };
    let fronts = [(1, png()), (2, b"broken".to_vec()), (3, png())];
    let snapshot = |decoded: Previews| {
        decoded
            .into_iter()
            .map(|(id, pixels)| (id, pixels.width(), pixels.height(), pixels.as_bytes().to_vec()))
            .collect::<Vec<_>>()
    };
    let normal = snapshot(decode_fronts(&fronts));
    assert_eq!(normal, [(1, 2, 2, vec![0; 16]), (3, 2, 2, vec![0; 16])]);
    let fault = refuse_next_thread("rough-plan-fronts");
    assert_eq!(snapshot(decode_fronts(&fronts)), normal);
    let _ = fault.withdraw();

    assert!(decode_fronts(&[]).is_empty());
    let fault = refuse_next_thread("rough-plan-fronts");
    assert!(decode_fronts(&[]).is_empty());
    assert!(!fault.reached());
    assert!(fault.withdraw());
}

/// A decoder that keeps every front but the one of byte 3.
fn all_but_three(bytes: &[u8]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    (bytes[0] != 3).then(|| SharedPixelBuffer::new(1, 1))
}

/// A decoder that breaks down at the front of byte 5.
fn breaks_at_five(bytes: &[u8]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    assert!(bytes[0] != 5, "the decoder broke down");
    all_but_three(bytes)
}

/// A refused helper costs time, a broken file its picture, a decoder that breaks down the
/// pictures of this list, and never the rows.
#[test]
fn a_picture_that_cannot_be_decoded_costs_only_itself() {
    use crate::harness_support::refuse_next_thread;

    let fronts: Vec<(i64, Vec<u8>)> = (0..8)
        .map(|id| (id, vec![u8::try_from(id).expect("small")]))
        .collect();
    let ids = |decoded: Previews| decoded.keys().copied().collect::<Vec<_>>();
    let all_but = [0, 1, 2, 4, 5, 6, 7];
    assert_eq!(ids(decoded_with(&fronts, all_but_three)), all_but);

    let fault = refuse_next_thread("rough-plan-fronts");
    assert_eq!(ids(decoded_with(&fronts, all_but_three)), all_but);
    assert_eq!(fault.reached(), local_lane_count() > 1);
    let _ = fault.withdraw();

    assert!(decoded_with(&fronts, breaks_at_five).is_empty());
    assert!(decoded_with(&[], all_but_three).is_empty());
    assert!(decode_fronts(&[(1, vec![0, 1, 2])]).is_empty());
}

/// A refresh draws only the pictures that changed, so the rows keep the ones they have.
#[test]
fn a_refresh_keeps_the_pictures_of_the_rows() {
    use slint::{Image, VecModel};

    let row = |rank: i32| RoughPlanResult {
        rank,
        ..RoughPlanResult::default()
    };
    let mut first = row(1);
    first.thumbnail = Image::from_rgba8(SharedPixelBuffer::new(2, 2));
    first.has_thumbnail = true;
    let shown = Rc::new(VecModel::from(vec![first, row(2)]));
    refresh_rows(&shown, vec![row(1), row(2), row(3)]);
    assert_eq!(shown.row_count(), 3);
    let rows: Vec<RoughPlanResult> = shown.iter().collect();
    assert!(rows[0].has_thumbnail);
    assert_eq!(rows[0].thumbnail.size().width, 2);
    assert!(!rows[1].has_thumbnail && !rows[2].has_thumbnail);

    refresh_rows(&shown, vec![row(1)]);
    assert_eq!(shown.row_count(), 1);
    let only = shown.row_data(0).expect("a row");
    assert!(only.has_thumbnail);
    assert_eq!(only.thumbnail.size().width, 2);
}

#[test]
fn a_new_render_ends_the_running_job() {
    let mut session = Session::default();
    let ticket = session.view.pose_jobs.begin(1, 7).expect("free");
    let before = session.run.generation;
    let now = begin_rows(&mut session);
    assert!(!ticket.asked.still_wanted());
    assert!(!session.view.pose_jobs.is_busy());
    assert_eq!(now, before + 1);
    assert_eq!(session.run.generation, now);
    assert_eq!(begin_rows(&mut session), before + 2, "no job to end");
}

#[test]
fn only_the_newest_request_shows_anything() {
    // The session is at generation 7 when the render of request `generation` ends.
    assert_eq!(push_action(7, 7, true), PushAction::Publish);
    assert_eq!(push_action(7, 7, false), PushAction::Fail);
    // A later request (another plan or a saved plan opened) bumped the generation,
    // so neither the rows nor the error of the older one is shown.
    assert_eq!(push_action(8, 7, true), PushAction::Superseded);
    assert_eq!(push_action(8, 7, false), PushAction::Superseded);
    assert_eq!(push_action(0, 1, true), PushAction::Superseded);
}

/// A failed refresh of the shown layouts keeps the rows on screen; only a planned list that
/// failed restores or clears.
#[test]
fn a_failed_refresh_keeps_the_prior_result_set() {
    assert_eq!(fail_step(&ListKind::Refreshed), FailStep::Keep);
    assert_eq!(fail_step(&ListKind::Planned), FailStep::RestoreOrClear);
}

#[test]
fn a_row_that_cannot_be_formatted_keeps_its_headline_figures_and_its_number() {
    // 1.234 ct reads "1.23 ct" at two decimals; a yield of 0.4567 reads "45.7 %".
    let layout = RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: Vec::new(),
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 1.234,
        total_volume_mm3: 10.0,
        yield_fraction: 0.4567,
        exact_fit: false,
    };
    let row = fallback_row(3, &layout);
    assert_eq!(row.rank, 3);
    assert_eq!(row.total_ct, "1.23 ct");
    assert_eq!(row.yield_pct, "45.7 %");
    assert_eq!(row.stone_count, 0);
    assert!(
        row.groups.is_empty(),
        "a row that cannot be formatted has no groups"
    );
    assert_eq!(row.cut_plan, "This layout could not be formatted.");
}

#[test]
fn every_end_of_a_run_leaves_the_running_state_the_same_way() {
    use crate::{
        RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{Host, close_planner_window, host_for_test},
            run::{RunAnswer, RunEnd, apply_outcome, end_run},
        },
    };
    use pleochroma_editor::rough_planner::inputs::MaterialChoice;

    /// One way a run ends and the progress it leaves.
    struct Ending {
        what: &'static str,
        end: fn(&Rc<Host>),
        progress: f32,
    }

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let ends = [
            Ending {
                what: "cancelled",
                end: |host| apply_outcome(host, RunAnswer::Cancelled),
                progress: 0.0,
            },
            Ending {
                what: "failed",
                end: |host| apply_outcome(host, RunAnswer::Failed("broken".to_owned())),
                progress: 0.0,
            },
            Ending {
                what: "finished",
                end: |host| end_run(host, RunEnd::Finished),
                progress: 1.0,
            },
        ];
        for (number, Ending { what, end, progress }) in ends.into_iter().enumerate() {
            let list = vec![MaterialChoice {
                name: format!("Waiting {number}"),
                specific_gravity: 3.0,
            }];
            model.set_running(true);
            model.set_stage("Planning...".into());
            model.set_best_so_far_text("x".into());
            model.set_progress_fraction(0.5);
            let shown = host
                .session
                .borrow_mut()
                .materials_arrived(true, list.clone());
            assert_eq!(shown, None, "{what}");

            end(&host);

            assert!(!model.get_running(), "{what}");
            assert_eq!(model.get_stage(), "", "{what}");
            assert_eq!(model.get_best_so_far_text(), "", "{what}");
            assert!(
                (model.get_progress_fraction() - progress).abs() < f32::EPSILON,
                "{what}"
            );
            assert_eq!(host.session.borrow().choices, list, "{what}");
            assert_eq!(model.get_materials().row_count(), 1, "{what}");
        }
        close_planner_window();
    });
}

/// A request's rows as a refresh (or a fresh render) hands them to [`show_layouts`].
pub(super) fn shown(layouts: Vec<RoughLayout>, refreshed: bool) -> ShownLayouts {
    ShownLayouts {
        plan: ShownPlan {
            layouts,
            material_name: "Quartz".to_string(),
            ..ShownPlan::default()
        },
        poses: None,
        rows_were: None,
        kind: if refreshed {
            ListKind::Refreshed
        } else {
            ListKind::Planned
        },
    }
}

/// The formatted rows of a request that had nothing to format.
pub(super) fn empty_rendered() -> Rendered {
    Rendered {
        rows: Vec::new(),
        data: Arc::default(),
    }
}

/// A render whose request a newer one superseded changes nothing,
/// with rows or with an error: the newer rows, keep ticks and generation survive.
#[test]
fn a_superseded_render_leaves_the_newer_rows_and_keep_ticks_alone() {
    let prior = sample_layout();
    let mut newer = sample_layout();
    newer.total_carat += 1.0;
    let mut session = Session::default();
    session.run.shown.layouts = vec![prior.clone(), newer.clone()];
    session.run.keep = vec![true, false];
    let older = begin_request(&mut session.run);
    let newest = begin_request(&mut session.run);
    assert_eq!(session.run.generation, newest);

    for rendered in [
        Ok(empty_rendered()),
        Err("Could not format the layouts.".to_string()),
    ] {
        let action = push_action(session.run.generation, older, rendered.is_ok());
        assert_eq!(action, PushAction::Superseded);
        let outcome = apply_push_outcome(
            &mut session,
            shown(vec![newer.clone()], true),
            action,
            &rendered,
        );
        assert!(matches!(outcome, Pushed::Superseded));
        assert_eq!(session.run.shown.layouts, vec![prior.clone(), newer.clone()]);
        assert_eq!(session.run.keep, vec![true, false]);
        assert_eq!(session.run.generation, newest);
    }
}

/// A refresh of the shown results that failed to format keeps the
/// prior rows and their keep ticks on screen; the published action never runs.
#[test]
fn a_failed_refresh_keeps_the_prior_rows_and_keep_ticks() {
    let prior = sample_layout();
    let mut session = Session::default();
    session.run.shown.layouts = vec![prior.clone()];
    session.run.keep = vec![true];
    let generation = begin_request(&mut session.run);
    let failed: Result<Rendered, String> = Err("Could not format the layouts.".to_string());
    let action = push_action(session.run.generation, generation, failed.is_ok());
    assert_eq!(action, PushAction::Fail);
    let outcome = apply_push_outcome(
        &mut session,
        shown(vec![sample_layout(), sample_layout()], true),
        action,
        &failed,
    );
    assert!(matches!(outcome, Pushed::Keep));
    assert_eq!(session.run.shown.layouts, vec![prior]);
    assert_eq!(session.run.keep, vec![true]);
    assert_eq!(session.run.generation, generation);
}

/// The newest render stores its rows in the run state, starts the
/// keep ticks clear and marks a fresh plan unsaved.
#[test]
fn a_published_render_stores_its_rows_and_clears_the_keep_ticks() {
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.keep = vec![true];
    let generation = begin_request(&mut session.run);
    let first = sample_layout();
    let mut second = sample_layout();
    second.total_carat += 2.0;
    let rendered = Ok(empty_rendered());
    let action = push_action(session.run.generation, generation, rendered.is_ok());
    assert_eq!(action, PushAction::Publish);
    let outcome = apply_push_outcome(
        &mut session,
        shown(vec![first.clone(), second.clone()], false),
        action,
        &rendered,
    );
    assert!(matches!(outcome, Pushed::Publish(None)));
    assert_eq!(session.run.shown.layouts, vec![first, second]);
    assert_eq!(session.run.keep, vec![false, false]);
    assert!(session.run.results_unsaved);
}

/// A failed fresh run puts back the results it set aside, and only
/// with nothing set aside clears the run state and moves the generation on.
#[test]
fn a_failed_fresh_run_restores_the_set_aside_results_or_clears_with_nothing_set_aside() {
    let prior = sample_layout();
    let mut session = Session::default();
    session.run.shown.layouts = vec![prior.clone()];
    session.run.shown.material_name = "Quartz".to_string();
    session.run.keep = vec![true];
    session.run.begin_run(Screen::default());
    let generation = begin_request(&mut session.run);
    let failed: Result<Rendered, String> = Err("Could not format the layouts.".to_string());
    let action = push_action(session.run.generation, generation, failed.is_ok());
    assert_eq!(action, PushAction::Fail);
    let outcome = apply_push_outcome(
        &mut session,
        shown(vec![sample_layout()], false),
        action,
        &failed,
    );
    assert!(matches!(outcome, Pushed::Restore(_)));
    assert_eq!(session.run.shown.layouts, vec![prior]);
    assert_eq!(session.run.keep, vec![true]);
    assert_eq!(session.run.shown.material_name, "Quartz");

    let mut empty = Session::default();
    empty.run.shown.material_name = "Beryl".to_string();
    empty.run.keep = vec![true];
    let generation = begin_request(&mut empty.run);
    let action = push_action(empty.run.generation, generation, failed.is_ok());
    let outcome = apply_push_outcome(
        &mut empty,
        shown(vec![sample_layout()], false),
        action,
        &failed,
    );
    assert!(matches!(outcome, Pushed::Clear));
    assert_eq!(empty.run.shown.layouts, [] as [RoughLayout; 0]);
    assert_eq!(empty.run.keep, [] as [bool; 0]);
    assert_eq!(empty.run.shown.material_name, "");
    assert_eq!(empty.run.generation, generation + 1);
}

/// Two refreshes end backwards, then the older requests fail (an
/// injected error and a caught panicking render): the newest rows, the keep ticks from the
/// start and the run state survive.
#[test]
fn two_refreshes_backwards_survive_a_failed_and_a_panicking_older_request() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let mut layout_b = sample_layout();
    layout_b.total_carat += 2.0;
    let mut session = Session::default();
    // The layouts are the history's: a refresh brings none.
    session.run.shown.layouts = vec![layout_b.clone(); 3];
    session.run.keep = vec![true, false, true];
    session.run.publish_revision(false, 1);
    session.run.edit_revision();

    // The oldest request is in flight when A and B are requested.
    let generation_oldest = begin_request(&mut session.run);
    let generation_a = begin_request(&mut session.run);
    let generation_b = begin_request(&mut session.run);

    // B, the newest, ends first: its rows format on the production path and publish.
    let state_b = shown(vec![layout_b.clone(); 3], true);
    let rendered_b = render_result(&db, &state_b.plan, None, None);
    assert_eq!(
        rendered_b.as_ref().map(|rendered| rendered.rows.len()).ok(),
        Some(3),
        "the rows format"
    );
    let action_b = push_action(session.run.generation, generation_b, rendered_b.is_ok());
    assert_eq!(action_b, PushAction::Publish);
    let outcome_b = apply_push_outcome(&mut session, state_b, action_b, &rendered_b);
    assert!(matches!(outcome_b, Pushed::Publish(None)));
    assert_eq!(session.run.shown.layouts, vec![layout_b.clone(); 3]);
    assert_eq!(session.run.keep, vec![true, false, true]);
    let revision_b = session.run.revision;
    let source_b = session.run.shown.source.clone();

    // A ends next with an injected error; it was superseded by B.
    let failed: Result<Rendered, String> = Err("injected refresh failure".to_string());
    let action_a = push_action(session.run.generation, generation_a, failed.is_ok());
    assert_eq!(action_a, PushAction::Superseded);
    let outcome_a = apply_push_outcome(
        &mut session,
        shown(vec![sample_layout(); 2], true),
        action_a,
        &failed,
    );
    assert!(matches!(outcome_a, Pushed::Superseded));
    assert_eq!(session.run.shown.layouts, vec![layout_b.clone(); 3]);
    assert_eq!(session.run.keep, vec![true, false, true]);
    assert_eq!(session.run.generation, generation_b);
    assert_eq!(session.run.revision, revision_b);
    assert_eq!(session.run.shown.source, source_b);
    assert!(session.run.results_unsaved);
    assert!(session.run.replaced.is_none());

    // The oldest request's render panics; the caught panic is its render error and changes
    // nothing either.
    let state_oldest = shown(vec![sample_layout()], true);
    let panicked = caught_render(|| -> Rendered { panic!("injected render panic") });
    assert_eq!(
        panicked.as_ref().err().map(String::as_str),
        Some("Could not format the layouts.")
    );
    let action_oldest = push_action(session.run.generation, generation_oldest, panicked.is_ok());
    assert_eq!(action_oldest, PushAction::Superseded);
    let outcome_oldest = apply_push_outcome(&mut session, state_oldest, action_oldest, &panicked);
    assert!(matches!(outcome_oldest, Pushed::Superseded));
    assert_eq!(session.run.shown.layouts, vec![layout_b; 3]);
    assert_eq!(session.run.keep, vec![true, false, true]);
    assert_eq!(session.run.generation, generation_b);
    assert_eq!(session.run.revision, revision_b);
    assert_eq!(session.run.shown.source, source_b);
    assert!(session.run.results_unsaved);
    assert!(session.run.replaced.is_none());
}

/// Rows that land bring texts and what they were worked out with, and no layout: the one under a
/// drag stays.
#[test]
fn a_refresh_never_replaces_a_layout() {
    let mut history = ModelHistory::default();
    history.edits.insert(0, sample_layout());
    let basis = RowsBasis::of(&history, &PoseChoices::new());
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.keep = vec![true];
    let generation = begin_request(&mut session.run);
    let mut state = shown(vec![sample_layout()], true);
    state.plan.basis = basis.clone();
    session.run.shown.layouts[0].stones[0].carat = 7.0;
    let data = Arc::new(ListData::default());
    session.run.shown.data = Some(Arc::clone(&data));

    let rendered = Ok(empty_rendered());
    let action = push_action(session.run.generation, generation, rendered.is_ok());
    let outcome = apply_push_outcome(&mut session, state, action, &rendered);

    assert!(matches!(outcome, Pushed::Publish(None)));
    assert_eq!(session.run.shown.layouts[0].stones[0].carat, 7.0);
    assert!(session.run.shown.basis == basis);
    assert_eq!(session.run.keep, vec![true]);
    assert!(
        session
            .run
            .shown
            .data
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, &data)),
        "a refresh leaves the data of the list"
    );
}

/// New drops the edits, so the rows made with them no longer count as current.
#[test]
fn rows_are_asked_for_again_after_a_new_rough() {
    let mut session = Session::default();
    let mut edited = sample_layout();
    edited.stones[0].carat = 9.0;
    session.run.shown.base = vec![sample_layout()];
    session.history.edit_stones(|_, edits| {
        edits.insert(0, edited.clone());
    });
    session.run.shown.layouts = vec![edited];
    session.run.shown.basis = RowsBasis::of(&session.history, &PoseChoices::new());
    session.after_history();

    session
        .history
        .replace_model_with(blank_model(), PlanSettingsOverrides::default(), None);
    session.after_history();
    session.reset_model_view();

    assert_eq!(session.run.shown.layouts[0], session.run.shown.base[0]);
    assert_eq!(session.run.shown.basis.edits.len(), 1);
    assert!(rows_need_refresh(&session, &PoseChoices::new()));
    assert!(session.bad_fields.is_empty() && session.face_azimuths.is_empty());
}

#[test]
fn only_the_wanted_rows_are_formatted() {
    let layouts = vec![sample_layout(); 3];
    let all: Vec<ResultRow> = layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| fallback_row(index + 1, layout))
        .collect();
    let run = |kept: &[ResultRow], changed: Option<&BTreeSet<usize>>| {
        let mut calls = Vec::new();
        let rows = rows_for(&layouts, kept, changed, |index, layout| {
            calls.push(index);
            let mut row = fallback_row(index + 1, layout);
            row.saw_text = "new".to_owned();
            row
        });
        assert_eq!(
            rows.iter().map(|row| row.rank).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        let new: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.saw_text == "new")
            .map(|(index, _)| index)
            .collect();
        assert_eq!(new, calls);
        calls
    };
    assert_eq!(run(&all, Some(&BTreeSet::from([1]))), [1]);
    assert_eq!(run(&all, None), [0, 1, 2]);
    assert_eq!(run(&all[..2], Some(&BTreeSet::new())), [2]);
    assert_eq!(run(&all, Some(&BTreeSet::from([7]))), [] as [usize; 0]);
}
