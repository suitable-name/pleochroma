//! The Angle Sweep controller: how the dialog follows the design, what a running job does to
//! it and what Save CSV asks for.

use super::{
    Controller, controller,
    follow::{self, DialogStep, dialog_step},
    harness::{publish_sweep, publish_sweep_2d},
    setup_sweep_callbacks,
};
use crate::{
    EditorModel, MainWindow, SweepModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::PolledJob,
        editor::{callbacks::test_window::TestWindow, state::EditorState},
        long_jobs::{self, JobSpec},
        pickers::set_test_pick_answer,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, History, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession,
    long_jobs::LongJob,
    retarget::plan::tier_display_name,
    sweep::{
        Checked2d, DESIGN_MOVED_ON, Fields, RowMetrics, Sweep2dCell, Sweep2dOutcome, SweepOutcome,
        SweepRange, SweepRow, TIER_GONE, check_2d, default_fields_2d, plan_sweep_2d, sweep_csv,
        sweep2d_csv,
    },
};
use slint::{ComponentHandle, Model};
use std::{
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

mod frame;
mod runs;
mod status;

const CLOSED: &str = "The Angle Sweep was closed, because another design was opened.";
const CROWN_MAIN: usize = 2;
const PAVILION_MAIN: usize = 5;

/// Holds the job of a One Tier sweep, as Run does, for a sweep the test starts itself.
fn hold_sweep(window: &TestWindow, controller: &Controller) {
    let job = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::AngleSweep));
    controller.dialog.borrow_mut().ticket = Some(job);
}

/// [`hold_sweep`] for a Two Tiers sweep.
fn hold_sweep_2d(window: &TestWindow, controller: &Controller) {
    let job = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::AngleSweep));
    controller.two.borrow_mut().ticket = Some(job);
}

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    design
}

fn another_document() -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(
        round_brilliant(),
        History::new(),
    ))
}

/// Figures that differ only in the brilliance.
const fn metrics(brilliance_pct: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: None,
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: None,
        aset: None,
    }
}

/// A pavilion sweep: 40 (not valid), 41 (the design's own) and 42 degrees, stored negative.
pub(super) fn three_rows() -> Vec<SweepRow> {
    let row = |angle_deg: f64, is_current: bool, figures: Option<RowMetrics>| SweepRow {
        angle_deg,
        is_current,
        metrics: figures,
        notes: Vec::new(),
    };
    vec![
        row(-40.0, false, None),
        row(-41.0, true, Some(metrics(80.0))),
        row(-42.0, false, Some(metrics(78.0))),
    ]
}

/// A finished Pavilion Main sweep of `rows`.
pub(super) fn outcome_of_rows(rows: Vec<SweepRow>) -> SweepOutcome {
    SweepOutcome {
        tier: PAVILION_MAIN,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: rows.len(),
        cancelled: false,
        tilt_average: false,
        rows,
    }
}

/// A Crown Main by Pavilion Main grid around the design's own pair.
fn pair_outcome(design: &Design) -> Sweep2dOutcome {
    let range = |from_deg: f64, to_deg: f64| SweepRange {
        from_deg,
        to_deg,
        step_deg: 1.0,
    };
    let plan = plan_sweep_2d(
        design,
        CROWN_MAIN,
        &range(33.5, 35.5),
        PAVILION_MAIN,
        &range(40.0, 42.0),
    )
    .expect("a grid");
    let mut cells = Vec::new();
    for (row, &angle_b) in plan.angles_b.iter().enumerate() {
        for (col, &angle_a) in plan.angles_a.iter().enumerate() {
            cells.push(Sweep2dCell {
                col,
                row,
                angle_a,
                angle_b,
                metrics: Some(metrics(50.0)),
                notes: Vec::new(),
                is_current: (col, row) == (plan.current_col, plan.current_row),
            });
        }
    }
    Sweep2dOutcome {
        requested: cells.len(),
        cancelled: false,
        tilt_average: false,
        plan,
        cells,
    }
}

/// A window with the round brilliant, the sweep's callbacks wired and its controller.
fn sweep_on() -> (TestWindow, Rc<Controller>) {
    let window = TestWindow::on(round_brilliant());
    setup_sweep_callbacks(
        &window.ui,
        &window.state,
        &window.render_ctx,
        &window.preview_state,
        &window.solid_last_solved,
    );
    (window, controller().expect("registered"))
}

/// What `design_moved` tells the dialog after an edit.
fn moved(window: &TestWindow) {
    let now = window.state.borrow().current_design_id();
    follow::design_moved(&window.ui, &now);
}

fn entry_named(ui: &MainWindow, name: &str) -> i32 {
    let at = ui
        .global::<SweepModel>()
        .get_tier_names()
        .iter()
        .position(|entry| entry.contains(name))
        .expect("a listed tier");
    i32::try_from(at).expect("a small list")
}

fn label_at(ui: &MainWindow, entry: i32) -> String {
    ui.global::<SweepModel>()
        .get_tier_names()
        .row_data(usize::try_from(entry).expect("an entry"))
        .expect("a label")
        .to_string()
}

fn angle_of(window: &TestWindow, tier: usize) -> f64 {
    window.state.borrow().design.tiers[tier].angle_deg
}

fn position_of(window: &TestWindow, name: &str) -> usize {
    let st = window.state.borrow();
    (0..st.design.tiers.len())
        .find(|&at| tier_display_name(&st.design, at) == name)
        .expect("the tier")
}

fn fields(ui: &MainWindow) -> [String; 3] {
    let model = ui.global::<SweepModel>();
    [
        model.get_from_text().to_string(),
        model.get_to_text().to_string(),
        model.get_step_text().to_string(),
    ]
}

/// Polls until `done` says so, or fails after two minutes.
fn poll_until(mut poll: impl FnMut(), done: impl Fn() -> bool) {
    let give_up = Instant::now() + Duration::from_secs(120);
    while !done() {
        assert!(Instant::now() < give_up, "the job did not end");
        thread::sleep(Duration::from_millis(10));
        poll();
    }
}

#[test]
fn the_dialog_closes_only_for_another_design() {
    let mut st = another_document();
    let opened = st.current_design_id();
    st.nudge_angles(&[1], 0.5).expect("nudged");
    let edited = st.current_design_id();
    st.replace_wholesale(another_document());
    let replaced = st.current_design_id();
    let rows = [
        (false, Some(&opened), &opened, 5, DialogStep::Nothing),
        (true, Some(&opened), &opened, 5, DialogStep::Follow),
        (true, Some(&opened), &edited, 5, DialogStep::Follow),
        (true, Some(&opened), &edited, 0, DialogStep::NothingToSweep),
        (true, Some(&opened), &replaced, 5, DialogStep::OtherDesign),
        (true, None, &opened, 5, DialogStep::OtherDesign),
    ];
    for (open, opened_on, now, tiers, expected) in rows {
        assert_eq!(dialog_step(open, opened_on, now, tiers), expected);
    }
}

#[test]
fn the_form_stays_on_its_tier_through_undo() {
    on_ui_thread(|| {
        let (window, _controller) = sweep_on();
        let ui = &window.ui;
        window
            .state
            .borrow_mut()
            .try_apply(Edit::MoveTier { from: 0, to: 7 })
            .expect("moved");
        let model = ui.global::<SweepModel>();
        model.invoke_open_dialog();
        model.set_tier_index(entry_named(ui, "Pavilion Main"));
        model.set_from_text("39".into());
        model.set_to_text("40".into());
        model.set_step_text("1".into());
        model.invoke_form_changed();
        window.state.borrow_mut().undo().expect("undo");
        moved(&window);
        let label = label_at(ui, model.get_tier_index());
        let number = position_of(&window, "Pavilion Main") + 1;
        assert!(label.contains("Pavilion Main"), "{label}");
        assert!(label.starts_with(&format!("{number}.")), "{label}");
        assert_eq!(fields(ui), ["39", "40", "1"]);
        assert!(model.get_form_ok());

        ui.global::<EditorModel>()
            .set_selected_tier_index(i32::try_from(CROWN_MAIN).expect("small"));
        window
            .state
            .borrow_mut()
            .try_apply(Edit::RemoveTier {
                index: PAVILION_MAIN,
            })
            .expect("removed");
        moved(&window);
        assert!(label_at(ui, model.get_tier_index()).contains("Crown Main"));
        assert_eq!(fields(ui), ["29.5", "39.5", "0.5"]);
        assert_eq!(model.get_notice_text().as_str(), TIER_GONE);

        window.state.borrow_mut().undo().expect("undo");
        moved(&window);
        assert_eq!(model.get_notice_text().as_str(), "");
        assert!(label_at(ui, model.get_tier_index()).contains("Crown Main"));
    });
}

/// Puts a long Two Tiers tilt sweep on the form, which asks before it runs.
fn ask_about_a_tilt_sweep(ui: &MainWindow) {
    let model = ui.global::<SweepModel>();
    model.invoke_run_2d();
    assert_ne!(model.get_confirm_tilt_text().as_str(), "");
}

#[test]
fn both_tiers_of_a_pair_follow_and_the_question_goes() {
    on_ui_thread(|| {
        let (window, controller) = sweep_on();
        let ui = &window.ui;
        ui.global::<EditorModel>()
            .set_selected_tier_index(i32::try_from(CROWN_MAIN).expect("small"));
        let model = ui.global::<SweepModel>();
        model.invoke_open_dialog();
        model.set_mode(1);
        model.invoke_mode_changed();
        model.set_from_text("32.5".into());
        model.set_to_text("36.5".into());
        model.set_step_text("0.25".into());
        model.set_tilt_average(true);
        model.invoke_form_changed_2d();
        ask_about_a_tilt_sweep(ui);
        window
            .state
            .borrow_mut()
            .nudge_angles(&[1], 0.5)
            .expect("nudged");
        moved(&window);
        assert_eq!(model.get_confirm_tilt_text().as_str(), "");
        assert!(controller.two.borrow().pending.is_none());

        ask_about_a_tilt_sweep(ui);
        model.invoke_confirm_tilt(false);
        assert!(controller.two.borrow().run.is_none());
        // No question is waiting now: a yes starts nothing.
        model.invoke_confirm_tilt(true);
        assert!(controller.two.borrow().run.is_none());
        controller.two.borrow_mut().tilt_confirmed = false;

        // A yes on the design the question was asked about runs the waiting sweep.
        ask_about_a_tilt_sweep(ui);
        model.invoke_confirm_tilt(true);
        assert!(controller.two.borrow().run.is_some());
        controller.two.borrow_mut().run = None;
        controller.two.borrow_mut().tilt_confirmed = false;

        ask_about_a_tilt_sweep(ui);
        window
            .state
            .borrow_mut()
            .nudge_angles(&[CROWN_MAIN], 0.5)
            .expect("nudged");
        model.invoke_confirm_tilt(true);
        let expected = {
            let st = window.state.borrow();
            let across = Fields {
                from: "32.5".to_owned(),
                to: "36.5".to_owned(),
                step: "0.25".to_owned(),
            };
            let down = Fields {
                from: model.get_from_b_text().to_string(),
                to: model.get_to_b_text().to_string(),
                step: model.get_step_b_text().to_string(),
            };
            let checked = check_2d(
                &st.design,
                (CROWN_MAIN, &across),
                (PAVILION_MAIN, &down),
                true,
                controller.workers,
            );
            let Checked2d::Ready { plan, .. } = checked else {
                panic!("the form runs");
            };
            plan.len()
        };
        let now = window.state.borrow().current_design_id();
        assert_eq!(
            controller.two.borrow().run.as_ref().map(PolledJob::total),
            Some(expected)
        );
        assert!(
            controller
                .two
                .borrow()
                .basis
                .as_ref()
                .is_some_and(|basis| basis.describes(&now))
        );
        controller.two.borrow_mut().run = None;

        model.set_mode(0);
        model.invoke_mode_changed();
        window
            .state
            .borrow_mut()
            .try_apply(Edit::RemoveTier {
                index: PAVILION_MAIN,
            })
            .expect("removed");
        moved(&window);
        assert!(controller.two.borrow().saved.is_none());
        model.set_mode(1);
        model.invoke_mode_changed();
        let crown = default_fields_2d(angle_of(&window, CROWN_MAIN));
        assert_eq!(fields(ui), [crown.from, crown.to, crown.step]);
    });
}

#[test]
fn old_results_say_so_and_are_usable_after_undo() {
    on_ui_thread(|| {
        let (window, _controller) = sweep_on();
        let ui = &window.ui;
        let model = ui.global::<SweepModel>();
        model.invoke_open_dialog();
        assert!(publish_sweep(outcome_of_rows(three_rows())));
        model.invoke_select_row(2);
        assert_eq!(model.get_stale_text().as_str(), "");
        assert!(model.get_selected_usable());

        window
            .state
            .borrow_mut()
            .nudge_angles(&[CROWN_MAIN], 0.5)
            .expect("nudged");
        moved(&window);
        assert_eq!(model.get_stale_text().as_str(), DESIGN_MOVED_ON);
        assert!(!model.get_selected_usable());
        model.invoke_use_selected();
        assert!((angle_of(&window, PAVILION_MAIN) + 41.0).abs() < 1e-9);
        assert_eq!(window.message().0, DESIGN_MOVED_ON);

        window.state.borrow_mut().undo().expect("undo");
        moved(&window);
        assert_eq!(model.get_stale_text().as_str(), "");
        assert!(model.get_selected_usable());
        model.invoke_use_selected();
        assert!((angle_of(&window, PAVILION_MAIN) + 42.0).abs() < 1e-9);
        moved(&window);
        assert_eq!(model.get_stale_text().as_str(), "");
        window.state.borrow_mut().undo().expect("one step");
        assert!((angle_of(&window, PAVILION_MAIN) + 41.0).abs() < 1e-9);
        moved(&window);

        let outcome = pair_outcome(&window.state.borrow().design);
        model.set_mode(1);
        model.invoke_mode_changed();
        assert!(publish_sweep_2d(outcome));
        model.invoke_heat_pointer(0.01, 0.01, 1);
        assert_eq!(model.get_stale_text_2d().as_str(), "");
        assert!(model.get_cells_usable());
        window
            .state
            .borrow_mut()
            .nudge_angles(&[1], 0.5)
            .expect("nudged");
        moved(&window);
        assert_eq!(model.get_stale_text_2d().as_str(), DESIGN_MOVED_ON);
        assert!(!model.get_cells_usable());
        let pair = || {
            (
                angle_of(&window, CROWN_MAIN),
                angle_of(&window, PAVILION_MAIN),
            )
        };
        let held = pair();
        model.invoke_use_cells();
        assert_eq!(pair(), held, "old cells edit nothing");
        assert_eq!(window.message().0, DESIGN_MOVED_ON);
        let before = fields(ui);
        model.invoke_refine();
        assert_eq!(fields(ui), before);
        assert_eq!(window.message().0, DESIGN_MOVED_ON);
        window.state.borrow_mut().undo().expect("undo");
        moved(&window);
        assert_eq!(model.get_stale_text_2d().as_str(), "");
        assert!(model.get_cells_usable());
        model.invoke_use_cells();
        assert_ne!(pair(), held, "current cells are used");
        moved(&window);
        assert_eq!(model.get_stale_text_2d().as_str(), "");
        model.invoke_refine();
        assert_ne!(fields(ui), before);
        model.invoke_close_dialog();
    });
}

#[test]
fn a_run_reads_the_shared_list_of_materials() {
    on_ui_thread(|| {
        let (_window, controller) = sweep_on();
        let mut custom = GemMaterial::all_materials()
            .into_iter()
            .next()
            .expect("a material");
        custom.name = "MyGarnet".into();
        RenderContext::lock(&controller.render_ctx).custom_materials = Arc::new(vec![custom]);
        for tilt_average in [true, false] {
            let (materials, options) = controller.reads(tilt_average);
            assert!(Arc::ptr_eq(
                &materials,
                &RenderContext::lock(&controller.render_ctx).custom_materials
            ));
            assert_eq!(options.tilt_average, tilt_average);
            assert_eq!(options.workers, controller.workers);
        }
    });
}

#[test]
fn both_modes_ask_with_their_own_file_name() {
    on_ui_thread(|| {
        let (window, controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        model.invoke_open_dialog();
        let dir = tempfile::tempdir().expect("a folder");
        let target = dir.path().join("asked.csv");
        set_test_pick_answer(Some(target));
        // A picked file is written on a thread, so a refused start shows that one was asked for.
        let write = crate::harness_support::refuse_next_thread("sweep-csv");
        model.invoke_save_csv();
        model.invoke_save_csv_2d();
        assert!(!write.reached(), "nothing is asked without results");

        let outcome = outcome_of_rows(three_rows());
        assert!(publish_sweep(outcome.clone()));
        assert_eq!(controller.csv_text(), Some(sweep_csv(&outcome)));
        model.invoke_save_csv();
        assert!(write.reached(), "with rows the file is asked for and written");
        let pairs = pair_outcome(&window.state.borrow().design);
        model.set_mode(1);
        model.invoke_mode_changed();
        assert!(publish_sweep_2d(pairs));
        let shown = controller.two.borrow().outcome.as_ref().map(sweep2d_csv);
        assert!(shown.is_some());
        assert_eq!(controller.csv_text_2d(), shown);

        assert_eq!(controller.design_title(), "");
        window.state.borrow_mut().design.meta.headers = vec!["Oval".to_owned()];
        assert_eq!(controller.design_title(), "Oval");
    });
}
