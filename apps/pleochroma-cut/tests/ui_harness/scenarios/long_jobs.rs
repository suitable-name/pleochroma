//! Long runs, started from the Inspector or a batch dialog: every ending is said where the run
//! was started.

mod baseline_strip;
mod endings;
mod optimize_endings;
mod replace;
mod trial_scores;

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, solved_template, template_design},
    existing_install,
    files::save_as,
    design_helpers::{TALL_INSPECTOR, open_tier_form, wait_for_tilt_fixture, wait_until_solved},
};
use crate::support::app::wait_until;
use pleochroma_cut::{
    ActivityModel, BatchModel, LibraryModel, MainWindow, RetargetModel, SolidPreviewModel, TuneModel,
};
use slint::Model as _;
use crate::support::{Ctx, SettingsSeed, app::pump};
use pleochroma_cut::{
    CommandModel, EditorModel, OptimizeModel, RiBatchModel, ViewportModel,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::time::Duration;

/// The journeys of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = endings::scenarios();
    all.extend(replace::scenarios());
    all.extend(vec![
        Scenario {
            name: "every_ending_of_optimize_is_said_on_the_tab",
            seed: existing_install,
            run: optimize_endings::optimize_endings,
        },
        Scenario {
            name: "a_grey_optimize_button_names_what_is_running_in_the_app",
            seed: existing_install,
            run: a_grey_optimize_button_names_what_is_running_in_the_app,
        },
        Scenario {
            name: "a_cancel_on_the_strip_is_answered_at_once",
            seed: existing_install,
            run: a_cancel_on_the_strip_is_answered_at_once,
        },
        Scenario {
            name: "a_second_cancel_of_optimize_changes_nothing",
            seed: existing_install,
            run: a_second_cancel_of_optimize_changes_nothing,
        },
        Scenario {
            name: "remote_only_without_a_coordinator_is_refused_before_a_design_is_read",
            seed: remote_only_without_a_coordinator,
            run: remote_only_without_a_coordinator_is_refused_before_a_design_is_read,
        },
        Scenario {
            name: "tilt_batch_of_remote_only_without_a_coordinator_is_refused",
            seed: remote_only_without_a_coordinator,
            run: tilt_batch_of_remote_only_without_a_coordinator_is_refused,
        },
        Scenario {
            name: "design_paths_names_itself_over_the_picture",
            seed: existing_install,
            run: design_paths_names_itself_over_the_picture,
        },
        Scenario {
            name: "the_picture_is_traced_again_after_a_comparison_and_after_a_hold",
            seed: existing_install,
            run: the_picture_is_traced_again_after_a_comparison_and_after_a_hold,
        },
        Scenario {
            name: "library_batches_exclude_each_other",
            seed: existing_install,
            run: library_batches_exclude_each_other,
        },
        Scenario {
            name: "tilt_batch_and_the_other_runs_refuse_each_other",
            seed: existing_install,
            run: tilt_batch_and_the_other_runs_refuse_each_other,
        },
        Scenario {
            name: "trials_run_and_optimize_refuse_each_other",
            seed: existing_install,
            run: trial_scores::a_run_of_the_trials_view_and_an_optimize_refuse_each_other,
        },
        Scenario {
            name: "tune_sweep_waits_and_names_the_run",
            seed: existing_install,
            run: the_small_sweep_waits_and_names_the_run,
        },
        Scenario {
            name: "baseline_strip_waits_for_the_tune_sweep",
            seed: existing_install,
            run: baseline_strip::the_strip_does_not_score_beside_a_redrawn_sweep,
        },
        Scenario {
            name: "trials_cancel_on_the_chip_ends_a_rescore",
            seed: existing_install,
            run: trial_scores::cancel_on_the_chip_ends_a_rescore,
        },
        Scenario {
            name: "tune_sweep_names_no_sweep_as_its_own_blocker",
            seed: existing_install,
            run: the_small_sweep_never_waits_in_its_own_name,
        },
    ]);
    all
}

const BY_OPTIMIZE: &str = "Optimize is running. Wait for it to finish or cancel it first.";

fn the_small_sweep_waits_and_names_the_run(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    pump(1000);
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    tune.invoke_mode_changed();
    let said = wait_until(Duration::from_secs(10), || tune.get_sweep_note() == BY_OPTIMIZE);
    ctx.expect(
        said && tune.get_sweep_state() == 0,
        "sweep-waits",
        format!(
            "state {}, note {:?}",
            tune.get_sweep_state(),
            tune.get_sweep_note()
        ),
    );
    drop(held);
    let drawn = wait_until(Duration::from_secs(60), || tune.get_sweep_state() >= 2);
    ctx.expect(
        drawn && tune.get_sweep_note().is_empty(),
        "sweep-after",
        format!(
            "state {}, note {:?}",
            tune.get_sweep_state(),
            tune.get_sweep_note()
        ),
    );
    ctx.check_health("the small sweep waits");
}

fn the_small_sweep_never_waits_in_its_own_name(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    pump(1000);
    let held = harness_support::hold_long_job(&ui, LongJob::TuneSweep);
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(1000);
    ctx.expect(
        tune.get_sweep_note().is_empty() && tune.get_sweep_state() == 0,
        "sweep-own-ticket",
        format!(
            "state {}, note {:?}",
            tune.get_sweep_state(),
            tune.get_sweep_note()
        ),
    );
    drop(held);
    let drawn = wait_until(Duration::from_secs(60), || tune.get_sweep_state() >= 2);
    ctx.expect(drawn, "sweep-own-ticket-after", "the sweep was not drawn");
    ctx.check_health("the small sweep waits for its own ticket");
}

/// An open design in the Path-Traced view.
fn path_traced_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let preview = ui.global::<SolidPreviewModel>();
    preview.set_view_mode(1);
    preview.invoke_view_mode_changed(1);
    pump(300);
    Some(ui)
}

fn expect_pill(ctx: &mut Ctx<'_>, text: &str) {
    let shown = !ctx.app.main_view().by_label(text).is_empty();
    ctx.expect(shown, "pill-names-the-run", format!("the pill does not read {text:?}"));
}

/// The pill over the picture names Design Paths while it holds the picture.
fn design_paths_names_itself_over_the_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = path_traced_design(ctx) else {
        return;
    };
    let held = harness_support::hold_long_job(&ui, LongJob::DesignPaths);
    pump(100);
    expect_pill(ctx, "Paused while Design Paths runs");
    drop(held);
    pump(100);
    expect_pill(ctx, "Live");
}

fn expect_traced(ctx: &mut Ctx<'_>, traced: bool, when: &str) {
    pump(300);
    let is = harness_support::live_view_traced();
    ctx.expect(
        is == Some(traced),
        "picture-traced",
        format!("{when}: traced is {is:?}, not {traced}"),
    );
}

/// The callers of the visibility rule: Retarget, a run's hold and the place.
fn the_picture_is_traced_again_after_a_comparison_and_after_a_hold(ctx: &mut Ctx<'_>) {
    let Some(ui) = path_traced_design(ctx) else {
        return;
    };
    expect_traced(ctx, true, "at the start");

    ui.global::<RetargetModel>().invoke_open();
    expect_traced(ctx, false, "Retarget is open");
    ui.global::<RetargetModel>().invoke_close();
    expect_traced(ctx, true, "Retarget is closed");

    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    expect_traced(ctx, false, "Optimize holds the picture");
    drop(held);
    expect_traced(ctx, true, "Optimize has ended");

    ui.set_active_tab(1);
    ui.invoke_active_tab_changed();
    expect_traced(ctx, false, "Cutting Instructions");
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    expect_traced(ctx, true, "back in Design");
}

/// Menu, palette and the RI range dialog keep the three library batches apart.
fn library_batches_exclude_each_other(ctx: &mut Ctx<'_>) {
    const COMMANDS: [&str; 4] = [
        "tools.regenerate_previews",
        "tools.regenerate_tilt",
        "library.compute_ri_ranges",
        "tools.regenerate_both",
    ];
    if !ctx.relaunch_with_library(&crate::support::fixtures::template_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let commands = ui.global::<CommandModel>();
    for job in [
        LongJob::PreviewBatch,
        LongJob::TiltBatch,
        LongJob::RiRangeBatch,
    ] {
        let held = harness_support::hold_long_job(&ui, job);
        pump(100);
        let expected = format!("{}.", job.wait_reason());
        for id in COMMANDS {
            let said = commands.invoke_why_not(id.into());
            ctx.expect(
                said.as_str() == expected,
                "library-batches-exclude",
                format!("{id} while {job:?} runs: {said:?}"),
            );
        }
        drop(held);
        pump(100);
    }
    the_ri_range_dialog_refuses_beside_a_preview_batch(ctx, &ui);
}

/// Neither way into an RI range batch is open while a preview batch runs.
fn the_ri_range_dialog_refuses_beside_a_preview_batch(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RiBatchModel>();

    let held = harness_support::hold_long_job(ui, LongJob::PreviewBatch);
    let mark = harness_support::message_mark();
    model.invoke_open_batch();
    expect_ri_preview_refusal(ctx, mark);
    ctx.expect(
        !model.get_visible() && !model.get_confirming(),
        "ri-dialog-stays-closed",
        format!(
            "visible {}, confirming {}",
            model.get_visible(),
            model.get_confirming()
        ),
    );
    drop(held);
    if !ctx.wait_for("the first Preview Batch hold ends", Duration::from_secs(30), || {
        harness_support::running_jobs().is_empty()
    }) {
        return;
    }

    model.invoke_open_batch();
    let counts = || (model.get_design_count(), model.get_missing_count());
    let confirmation = || {
        (
            model.get_visible(),
            model.get_confirming(),
            model.get_running(),
        )
    };
    let confirmed_state = (true, true, false);
    let counted = wait_until(Duration::from_secs(30), || {
        let (total, missing) = counts();
        (total >= 0 && missing >= 0) || !model.get_confirming()
    });
    let before = counts();
    let summary_before = model.get_summary();
    // Both imported templates start without a stored RI range.
    if !ctx.expect(
        counted && before == (2, 2) && summary_before.is_empty()
            && confirmation() == confirmed_state,
        "ri-confirmation-ready",
        format!(
            "counts {before:?}, summary {summary_before:?}, visible/confirming/running {:?}",
            confirmation()
        ),
    ) {
        return;
    }

    let held = harness_support::hold_long_job(ui, LongJob::PreviewBatch);
    let mark = harness_support::message_mark();
    model.invoke_start();
    expect_ri_preview_refusal(ctx, mark);
    let after = counts();
    let summary_after = model.get_summary();
    let jobs = harness_support::running_jobs();
    ctx.expect(
        after == before && summary_after == summary_before
            && confirmation() == confirmed_state && jobs == [LongJob::PreviewBatch.id()],
        "ri-start-refused",
        format!(
            "counts {before:?} to {after:?}, summary {summary_before:?} to {summary_after:?}, visible/confirming/running {:?}, jobs {jobs:?}",
            confirmation()
        ),
    );
    drop(held);
    model.invoke_cancel();
}

fn expect_ri_preview_refusal(ctx: &mut Ctx<'_>, mark: usize) {
    let refusal = LongJob::PreviewBatch.refusal();
    let messages = harness_support::messages_since(mark);
    if ctx.expect(
        messages.len() == 1
            && messages[0].window == "MainWindow"
            && messages[0].kind == "info"
            && messages[0].text == refusal,
        "ri-preview-refusal",
        format!("expected one Main Window info message {refusal:?}, got {messages:?}"),
    ) {
        ctx.expect_message(mark, "info", &refusal);
    }
}

/// Tilt Batch is a run on the design like the others: refused beside one, refusing one, on the
/// strip, with the picture held, and never restarted by a second press.
fn tilt_batch_and_the_other_runs_refuse_each_other(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if save_as(ctx, "tilt_busy.psdd").is_none()
        || !wait_for_tilt_fixture(ctx, &ui, Duration::from_secs(30))
    {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let batch = ui.global::<BatchModel>();
    let viewport = ui.global::<ViewportModel>();
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    let mark = harness_support::message_mark();
    editor.invoke_compute_tilt_curves_for_open_design();
    ctx.expect_message(mark, "info", BY_OPTIMIZE);
    ctx.expect(
        !batch.get_tilt_visible(),
        "tilt-refused",
        "the tilt dialog opened beside Optimize",
    );
    drop(held);
    if !wait_for_tilt_fixture(ctx, &ui, Duration::from_secs(30)) {
        return;
    }

    let landing = harness_support::TILT_LANDINGS.hold_next();
    editor.invoke_compute_tilt_curves_for_open_design();
    let request = landing.request();
    let jobs = harness_support::running_jobs();
    if !ctx.expect(
        request.is_some()
            && jobs == [LongJob::TiltCurves.id()]
            && batch.get_tilt_visible()
            && batch.get_tilt_single()
            && !batch.get_tilt_done(),
        "tilt-on-the-strip",
        format!("request {request:?}, running jobs {jobs:?}, heading {:?}", batch.get_tilt_heading()),
    ) {
        return;
    }
    let reason = viewport.get_render_hold_reason();
    ctx.expect(
        reason == "Paused while the Tilt Batch runs",
        "tilt-holds-the-picture",
        format!("the hold reason reads {reason:?}"),
    );
    let refusal = LongJob::TiltCurves.refusal();
    let presses: [&dyn Fn(); 2] = [&|| start_optimize(&editor), &|| {
        editor.invoke_compute_tilt_curves_for_open_design();
    }];
    for press in presses {
        let mark = harness_support::message_mark();
        press();
        ctx.expect_message(mark, "info", &refusal);
        let jobs = harness_support::running_jobs();
        ctx.expect(
            jobs == [LongJob::TiltCurves.id()] && !batch.get_tilt_done(),
            "tilt-refusal-keeps-the-run",
            format!("running jobs {jobs:?}, summary {:?}", batch.get_tilt_summary()),
        );
    }
    let mut released = false;
    if ctx.wait_for("the one held tilt result lands", Duration::from_secs(300), || {
        if !released && landing.parked() == 1 {
            landing.release();
            released = true;
        }
        released && batch.get_tilt_done() && harness_support::running_jobs().is_empty()
    }) {
        let summary = batch.get_tilt_summary();
        ctx.expect(
            landing.kept() == [true]
                && batch.get_tilt_visible()
                && batch.get_tilt_single()
                && batch.get_tilt_heading() == "Tilt Curves: Finished"
                && summary.starts_with("Saved the tilt curves of this design")
                && viewport.get_render_hold_reason().is_empty(),
            "tilt-run-finished",
            format!("kept {:?}, summary {summary:?}, hold {:?}", landing.kept(), viewport.get_render_hold_reason()),
        );
    }
    ctx.check_health("tilt batch and the other runs");
}

/// An install that computes on the remote only and has no coordinator set up.
fn remote_only_without_a_coordinator() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nlive_compute_target = \"RemoteOnly\"\n\n\
         [settings.update_check]\nenabled = false\n"
            .to_owned(),
    )
}

/// The RI range batch says why it computed nothing, and leaves no job running.
fn remote_only_without_a_coordinator_is_refused_before_a_design_is_read(ctx: &mut Ctx<'_>) {
    const BOUND: Duration = Duration::from_secs(60);
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RiBatchModel>();
    model.invoke_open_batch();
    if !ctx.wait_for("the designs are counted", BOUND, || {
        model.get_confirming() && model.get_design_count() >= 0
    }) {
        return;
    }
    model.invoke_start();
    if !ctx.wait_for("the refused batch ends", BOUND, || model.get_done()) {
        return;
    }
    let summary = model.get_summary();
    ctx.expect(
        summary.starts_with("No RI ranges were computed: Live Compute is Remote Only"),
        "remote-only-refused",
        format!("the summary is {summary:?}"),
    );
    ctx.wait_for("no job is left running", BOUND, || {
        harness_support::running_jobs().is_empty()
    });
}

/// The tilt dialog says why nothing was computed, and no job is left running.
fn tilt_batch_of_remote_only_without_a_coordinator_is_refused(ctx: &mut Ctx<'_>) {
    const BOUND: Duration = Duration::from_secs(60);
    let ui = ctx.app.ui().clone_strong();
    ui.global::<LibraryModel>()
        .invoke_compute_tilt_curves_for_entry(1);
    let model = ui.global::<BatchModel>();
    if !ctx.wait_for("the refused batch ends", BOUND, || model.get_tilt_done()) {
        return;
    }
    let summary = model.get_tilt_summary();
    ctx.expect(
        summary.starts_with("No tilt curves were computed: Live Compute is Remote Only"),
        "remote-only-refused",
        format!("the summary is {summary:?}"),
    );
    ctx.wait_for("no job is left running", BOUND, || {
        harness_support::running_jobs().is_empty()
    });
}

/// Presses Optimize with the weights the tab holds.
fn start_optimize(editor: &EditorModel<'_>) {
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
}

/// Fails unless a button labelled "Optimize" says a description `wanted` accepts.
fn expect_optimize_says(ctx: &mut Ctx<'_>, when: &str, wanted: &dyn Fn(&str) -> bool) {
    pump(300);
    let said: Vec<String> = ctx
        .app
        .main_view()
        .by_label("Optimize")
        .into_iter()
        .filter_map(|element| element.accessible_description())
        .map(|text| text.to_string())
        .collect();
    ctx.expect(
        said.iter().any(|text| wanted(text)),
        "optimize-says-why",
        format!("{when}: {said:?}"),
    );
}

/// The button gives the reason of its command while it is off, and what a run may vary while
/// it is on.
fn a_grey_optimize_button_names_what_is_running_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.app.set_size(1440, 3200);
    editor.set_inspector_tab(2);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(TALL_INSPECTOR);

    let held = harness_support::hold_long_job(&ui, LongJob::DeepSolve);
    expect_optimize_says(ctx, "Deep Solve runs", &|text| {
        text == "Wait for Deep Solve to finish."
    });
    drop(held);
    pump(300);
    let hint = editor.get_optimize_hint();
    expect_optimize_says(ctx, "nothing runs", &|text| text == hint.as_str());

    editor.set_optimize_only_selected(true);
    ui.global::<OptimizeModel>().invoke_settings_edited();
    expect_optimize_says(ctx, "only selected, none picked", &|text| {
        text.starts_with("Only Selected Tiers is ticked")
    });
    ctx.check_health("a grey Optimize button");
}

/// The id, label and cross of the Optimize chip, while it is up.
fn optimize_chip(ui: &MainWindow) -> Option<(i32, String, bool)> {
    ui.global::<ActivityModel>()
        .get_activities()
        .iter()
        .find(|item| item.label.contains("Optimize"))
        .map(|item| (item.id, item.label.to_string(), item.cancellable))
}

/// Starts Optimize on a template and cancels it on the strip; `None` when it could not start.
fn cancel_on_the_strip(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    let _ = harness_support::take_optimize_landings();
    start_optimize(&ui.global::<EditorModel>());
    pump(50);
    let Some((id, _, _)) = optimize_chip(&ui) else {
        ctx.expect(false, "optimize-chip", "Optimize put no chip on the strip");
        return None;
    };
    ui.global::<ActivityModel>().invoke_cancel(id);
    Some(ui)
}

/// Whether the window says, on tab and strip, that Optimize is stopping.
fn says_stopping(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_optimize_cancelling()
        && editor.get_optimize_status().starts_with("Cancelling.")
        && optimize_chip(ui)
            .is_some_and(|(_, label, cross)| label.starts_with("Cancelling Optimize...") && !cross)
}

/// The run ends, the latch and the chip go with it, and it landed once.
fn wait_for_the_end(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the cancelled run ends", Duration::from_mins(20), || {
        !editor.get_optimize_running()
    });
    pump(100);
    let landings = harness_support::take_optimize_landings().len();
    ctx.expect(
        !editor.get_optimize_cancelling() && optimize_chip(ui).is_none() && landings == 1,
        "cancelled-run-is-over",
        format!("landings: {landings}, chip: {:?}", optimize_chip(ui)),
    );
}

fn a_cancel_on_the_strip_is_answered_at_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = cancel_on_the_strip(ctx) else {
        return;
    };
    ctx.expect(
        says_stopping(&ui),
        "stopping-at-once",
        format!("chip: {:?}", optimize_chip(&ui)),
    );
    wait_for_the_end(ctx, &ui);
}

fn a_second_cancel_of_optimize_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = cancel_on_the_strip(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let before = (editor.get_optimize_status(), optimize_chip(&ui));
    editor.invoke_optimize_cancel();
    let after = (editor.get_optimize_status(), optimize_chip(&ui));
    ctx.expect(
        before == after,
        "second-cancel-changes-nothing",
        format!("{before:?} -> {after:?}"),
    );
    wait_for_the_end(ctx, &ui);
}
