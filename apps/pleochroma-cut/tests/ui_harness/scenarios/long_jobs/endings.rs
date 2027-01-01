//! Jobs that refuse each other through their own buttons, runs that end badly, and a library
//! batch that is put aside and brought back.

use super::{BY_OPTIMIZE, start_optimize};
use super::super::{
    Scenario,
    design_helpers::wait_for_tilt_fixture,
    dialogs,
    editor::{show_edit_tab, solved_template},
    existing_install,
};
use crate::{
    scenarios::stone_preview::wait_for_optimize,
    support::{Ctx, app::pump, driving, reach},
};
use pleochroma_cut::{
    ActivityModel, BatchModel, EditorModel, MainWindow, OptimizeModel, OptimizeRunState, RiBatchModel,
    SweepModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model as _};
use std::time::Duration;

/// The longest a run of this file may take to end.
const BOUND: Duration = Duration::from_secs(600);

const BY_SWEEP: &str = "The Angle Sweep is running. Wait for it to finish or cancel it first.";

/// The journeys of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "an_angle_sweep_is_refused_while_optimize_runs_and_the_other_way_round",
            seed: existing_install,
            run: an_angle_sweep_is_refused_while_optimize_runs_and_the_other_way_round,
        },
        Scenario {
            name: "a_worker_that_panics_leaves_nothing_running",
            seed: existing_install,
            run: a_worker_that_panics_leaves_nothing_running,
        },
        Scenario {
            name: "a_hidden_ri_batch_leaves_the_window_free",
            seed: existing_install,
            run: a_hidden_ri_batch_leaves_the_window_free,
        },
        Scenario {
            name: "a_hidden_batch_is_on_the_strip_and_comes_back",
            seed: existing_install,
            run: a_hidden_batch_is_on_the_strip_and_comes_back,
        },
    ]
}

fn expect_jobs(ctx: &mut Ctx<'_>, expected: &[&str], when: &str) -> bool {
    let jobs = harness_support::running_jobs();
    ctx.expect(
        jobs == expected,
        "running-jobs",
        format!("{when}: {jobs:?}, expected {expected:?}"),
    )
}

fn nothing_runs(ctx: &mut Ctx<'_>) -> bool {
    ctx.wait_for("no job is left running", BOUND, || {
        harness_support::running_jobs().is_empty()
    })
}

fn an_angle_sweep_is_refused_while_optimize_runs_and_the_other_way_round(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    if !prepare_two_angle_sweep(ctx, &sweep) || !wait_for_tilt_fixture(ctx, &ui, BOUND) {
        return;
    }

    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    expect_jobs(ctx, &[LongJob::Optimize.id()], "Optimize is held");
    let mark = harness_support::message_mark();
    sweep.invoke_run();
    ctx.expect_message(mark, "info", BY_OPTIMIZE);
    ctx.expect(
        !sweep.get_running(),
        "sweep-refused",
        "the sweep runs beside Optimize",
    );
    drop(held);

    let held = harness_support::hold_long_job(&ui, LongJob::AngleSweep);
    expect_jobs(ctx, &[LongJob::AngleSweep.id()], "Angle Sweep is held");
    let mark = harness_support::message_mark();
    start_optimize(&editor);
    ctx.expect_message(mark, "info", BY_SWEEP);
    ctx.expect(
        !editor.get_optimize_running(),
        "optimize-refused",
        "Optimize runs beside the sweep",
    );
    drop(held);
    pump(100);

    if !wait_for_tilt_fixture(ctx, &ui, BOUND) || !run_two_angle_sweep(ctx, &sweep) {
        return;
    }
    sweep.invoke_close_dialog();
    let optimize = ui.global::<OptimizeModel>();
    editor.set_optimize_seed_text("0".into());
    editor.set_optimize_budget_text("1".into());
    editor.set_optimize_polish_enabled(false);
    optimize.set_starts_text("1".into());
    optimize.set_candidates(1);
    start_optimize(&editor);
    if expect_jobs(ctx, &[LongJob::Optimize.id()], "Optimize started after the Sweep")
        && wait_for_optimize(ctx, &ui, "Optimize ends after the Sweep", BOUND)
    {
        ctx.expect(
            harness_support::running_jobs().is_empty()
                && matches!(
                    optimize.get_run_state(),
                    OptimizeRunState::Found | OptimizeRunState::NoGain | OptimizeRunState::Nothing
                ),
            "optimize-ended-after-sweep",
            format!("Optimize ended with status {:?}", editor.get_optimize_status()),
        );
    }
    ctx.check_health("the sweep and Optimize refuse each other");
}

fn prepare_two_angle_sweep(ctx: &mut Ctx<'_>, sweep: &SweepModel<'_>) -> bool {
    let tiers = sweep.get_tier_names();
    let Some(tier) = tiers
        .iter()
        .position(|entry| entry.ends_with("Pavilion Main (41.00\u{b0})"))
        .and_then(|index| i32::try_from(index).ok())
    else {
        let labels: Vec<_> = tiers.iter().collect();
        return ctx.expect(
            false,
            "sweep-form",
            format!("Angle Sweep did not list Pavilion Main at 41.00 degrees: {labels:?}"),
        );
    };
    sweep.set_tier_index(tier);
    sweep.invoke_tier_changed();
    sweep.set_from_text("39".into());
    sweep.set_to_text("40".into());
    sweep.set_step_text("1".into());
    sweep.set_tilt_average(false);
    sweep.invoke_form_changed();
    ctx.expect(
        sweep.get_dialog_open()
            && sweep.get_form_ok()
            && sweep.get_summary_text().starts_with("3 angles from 39.00 to 41.00 degrees."),
        "sweep-form",
        format!("Pavilion Main two trial angles plus baseline: {}", sweep.get_summary_text()),
    )
}

fn run_two_angle_sweep(ctx: &mut Ctx<'_>, sweep: &SweepModel<'_>) -> bool {
    sweep.invoke_run();
    if !expect_jobs(ctx, &[LongJob::AngleSweep.id()], "the two-angle sweep started") {
        return false;
    }
    if let Err(why) = reach("the two-angle sweep ends", BOUND, || !sweep.get_running()) {
        let detail = format!("{why}. Sweep status {:?}", sweep.get_status_text());
        sweep.invoke_cancel();
        return ctx.expect(false, "timeout", detail);
    }
    let rows = sweep.get_rows();
    let angles: Vec<_> = rows.iter().map(|row| (row.angle, row.is_current, row.is_valid)).collect();
    // The sweep also computes the current design as the comparison row.
    let expected = [
        ("39.00", false, true),
        ("40.00", false, true),
        ("41.00", true, true),
    ];
    ctx.expect(
        harness_support::running_jobs().is_empty()
            && sweep.get_has_results()
            && sweep.get_stale_text().is_empty()
            && sweep.get_result_title().as_str() == "Pavilion Main: 3 angles, 3 valid"
            && sweep.get_status_text().as_str() == "Done: 3 angles, 3 valid."
            && angles.iter().map(|(angle, current, valid)| (angle.as_str(), *current, *valid))
                .eq(expected),
        "sweep-ended-after-optimize",
        format!(
            "Pavilion Main rows {angles:?}, result {:?}, status {:?}",
            sweep.get_result_title(),
            sweep.get_status_text(),
        ),
    )
}

/// Nothing is left of a run: no job, no chip, no hold on the picture, no running flag.
fn expect_all_over(ctx: &mut Ctx<'_>, ui: &MainWindow, after: &str) {
    if !nothing_runs(ctx) {
        return;
    }
    pump(300);
    let chips = ui.global::<ActivityModel>().get_activities().row_count();
    let hold = ui.global::<ViewportModel>().get_render_hold_reason();
    let editor = ui.global::<EditorModel>();
    let running = editor.get_deep_solve_running() || editor.get_optimize_running();
    ctx.expect(
        chips == 0 && hold.is_empty() && !running,
        "nothing-left-running",
        format!("{after}: chips {chips}, hold {hold:?}, flag {running}"),
    );
}

/// Deep Solve can be pressed, runs, and is ended again.
fn expect_startable(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.invoke_deep_solve();
    ctx.expect(
        editor.get_deep_solve_running(),
        "deep-solve-again",
        format!("the status reads {:?}", editor.get_deep_solve_status()),
    );
    editor.invoke_deep_solve_cancel();
    nothing_runs(ctx);
}

fn a_worker_that_panics_leaves_nothing_running(ctx: &mut Ctx<'_>) {
    const PANIC: &str = "Optimize stopped unexpectedly: injected Optimize worker panic.";
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !wait_for_tilt_fixture(ctx, &ui, BOUND) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let fault = harness_support::panic_next_optimize();
    let mark = harness_support::message_mark();
    start_optimize(&editor);
    expect_all_over(ctx, &ui, "a worker panic");
    let status = editor.get_optimize_status();
    ctx.expect(
        fault.reached() && status.as_str() == PANIC,
        "worker-panicked",
        format!("the fault was reached: {}; the status reads {status:?}", fault.reached()),
    );
    let problems: Vec<_> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| matches!(message.kind.as_str(), "error" | "warning"))
        .collect();
    if ctx.expect(
        matches!(problems.as_slice(), [problem] if problem.window == "MainWindow"
            && problem.kind == "error" && problem.text == PANIC),
        "worker-panic-said-once",
        format!("wanted {PANIC:?} once, received {problems:?}"),
    ) {
        ctx.expect_message(mark, "error", PANIC);
    }
    drop(fault);

    // Deep Solve starts only with printed proportions, which a template does not have.
    editor.invoke_commit_printed_proportion("vol-w3".into(), "1.30".into());
    pump(500);
    ctx.wait_for("the solve ends", BOUND, || !editor.get_solve_running());

    // Each Deep Solve starts a solve service of its own, so this refuses its thread.
    let refusal = harness_support::refuse_next_thread("editor-solve");
    editor.invoke_deep_solve();
    expect_all_over(ctx, &ui, "a refused thread");
    drop(refusal);
    expect_startable(ctx, &ui);
    ctx.check_health("a run that ends badly");
}

/// Whether the strip carries the button of a hidden batch named `label`.
fn chip_shown(ctx: &Ctx<'_>, label: &str) -> bool {
    pump(200);
    ctx.app.main_view().has(label)
}

/// Presses `label` and judges the press by `seen`; a missing button is a finding of `check`.
fn press_and_see(ctx: &mut Ctx<'_>, label: &str, check: &str, seen: impl FnOnce() -> bool) {
    match driving::press(ctx.app, Control::named(label)) {
        Ok(credit) => {
            pump(300);
            credit.judge(seen());
        }
        Err(why) => {
            ctx.expect(false, check, why);
        }
    }
}

/// Hide and Escape put a running RI batch aside: the design can be edited, and the strip brings
/// the dialog back.
fn a_hidden_ri_batch_leaves_the_window_free(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<RiBatchModel>();
    let held = harness_support::hold_long_job(&ui, LongJob::RiRangeBatch);
    model.set_design_index(3);
    model.set_design_total(10);
    for way in ["Hide", "Escape"] {
        model.set_visible(true);
        pump(300);
        if way == "Hide" {
            press_and_see(ctx, "Hide", "ri-batch-hidden", || !model.get_visible());
        } else {
            ctx.press("Escape");
            pump(300);
        }
        let edited = dialogs::nudge_first_tier(&ui);
        let shown = chip_shown(ctx, "RI ranges: 3 of 10");
        ctx.expect(
            !model.get_visible() && edited && shown,
            "ri-batch-hidden",
            format!("{way}: visible {}, edited {edited}, chip {shown}", model.get_visible()),
        );
        press_and_see(ctx, "RI ranges: 3 of 10", "ri-batch-shown", || {
            model.get_visible()
        });
        ctx.expect(
            model.get_visible(),
            "ri-batch-shown",
            "the chip did not bring the dialog back",
        );
    }
    drop(held);
    model.set_visible(false);
    ctx.check_health("a hidden RI batch");
}

fn a_hidden_batch_is_on_the_strip_and_comes_back(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let batch = ui.global::<BatchModel>();
    let held = harness_support::hold_long_job(&ui, LongJob::PreviewBatch);
    batch.set_preview_design_index(3);
    batch.set_preview_design_total(10);
    batch.set_preview_visible(true);
    pump(300);

    press_and_see(ctx, "Hide", "batch-hidden", || !batch.get_preview_visible());
    let shown = chip_shown(ctx, "Previews: 3 of 10");
    ctx.expect(
        !batch.get_preview_visible() && shown,
        "batch-hidden",
        "Hide did not put the batch on the strip",
    );
    press_and_see(ctx, "Previews: 3 of 10", "batch-shown", || {
        batch.get_preview_visible()
    });
    ctx.expect(
        batch.get_preview_visible(),
        "batch-shown",
        "the chip did not bring the dialog back",
    );

    ctx.press("Escape");
    pump(300);
    ctx.expect(
        !batch.get_preview_visible(),
        "batch-escape",
        "Escape did not hide the running batch",
    );

    batch.set_preview_heading("Preview Images: Finished".into());
    batch.set_preview_summary("Made 2 previews.".into());
    batch.set_preview_done(true);
    drop(held);
    let shown = chip_shown(ctx, "Preview Images: Finished");
    ctx.expect(shown, "batch-finished", "the chip does not show the heading");
    press_and_see(ctx, "Preview Images: Finished", "batch-summary", || {
        batch.get_preview_visible()
    });
    let summary = chip_shown(ctx, "Made 2 previews.");
    ctx.expect(
        batch.get_preview_visible() && summary,
        "batch-summary",
        "the dialog does not show the summary",
    );
    ctx.check_health("a hidden batch");
}
