//! Scenarios: late and superseded work in Optimize, Deep Solve and Retarget.
//!
//! - an Optimize run abandoned by a replaced design lands while Deep Solve runs on the new one;
//! - rapid candidate picks leave the last pick selected;
//! - a Retarget check whose edit validation fails releases `Checking` and denies Apply;
//! - an Optimize worker that panics ends its run with a visible message;
//! - pattern figures measured for the old refractive index never label the new result.
//!
//! The seams: the gates `harness_support::OPTIMIZE_LANDINGS` and `PATTERN_LANDINGS` hold a
//! finished run's landing (`parked()`, `kept()` and `release()` are asked of the
//! `DeliveryHold` that `hold_next()` returns); the one-time faults `panic_next_optimize` and
//! `fail_next_prevalidation`; and `latest_pattern_run` / `pattern_base_solves`.

mod candidate_picks;
mod dialog_keys;
mod preview_box;
mod search_chip;

use super::{
    Scenario,
    design_helpers::allow_deep_solve,
    editor::{Card, expect_template_replacement, solved_template},
    existing_install,
    retarget_refusals::{TARGET, pick_target, save_material, wait_for_verdict},
    stone_preview::{
        configure_one_candidate, has_one_current_optimize_candidate, wait_for_optimize,
        wait_for_optimize_report,
    },
};
use crate::support::{
    Ctx,
    app::{pump, settle},
};
use pleochroma::color::metrics::PATHS_TILT_RATING_DEFAULT_DEG;
use pleochroma_cut::{
    EditorModel, MainWindow, OptimizeModel, RetargetModel,
    harness_effects::judges::retarget_check::{CheckSeen, CheckStep, check_problem},
    harness_support,
};
use pleochroma_cut_core::{
    AlignedMasts, Design,
    explore::sense::{SensedStone, measure_stone_observed},
};
use pleochroma_editor::{
    material_lookup::design_stone_material,
    optimize_view::{PATTERN_ROWS_NOTE, pattern_result_rows},
    solve_policy::design_to_gpu_planes_from_solved,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "abandoned_optimize_landing_leaves_a_deep_solve_alone",
            seed: existing_install,
            run: abandoned_optimize_landing_leaves_a_deep_solve_alone,
        },
        Scenario {
            name: "rapid_candidate_picks_keep_the_last_pick",
            seed: existing_install,
            run: candidate_picks::rapid_candidate_picks_keep_the_last_pick,
        },
        Scenario {
            name: "applying_the_second_candidate_says_so",
            seed: existing_install,
            run: candidate_picks::applying_the_second_candidate_says_so,
        },
        Scenario {
            name: "pattern_figures_of_the_old_index_never_label_the_new_result",
            seed: existing_install,
            run: pattern_figures_of_the_old_index_never_label_the_new_result,
        },
        Scenario {
            name: "optimize_worker_panic_ends_the_run_with_its_message",
            seed: existing_install,
            run: optimize_worker_panic_ends_the_run_with_its_message,
        },
        Scenario {
            name: "the_optimize_badge_follows_the_list",
            seed: existing_install,
            run: the_optimize_badge_follows_the_list,
        },
        Scenario {
            name: "failed_retarget_validation_releases_checking_and_denies_apply",
            seed: existing_install,
            run: failed_retarget_validation_releases_checking_and_denies_apply,
        },
    ];
    all.extend(dialog_keys::scenarios());
    all.extend(preview_box::scenarios());
    all.extend(search_chip::scenarios());
    all
}

/// Starts Optimize with the panel's own weights.
fn start_optimize(editor: &EditorModel<'_>) {
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
}

/// The badge of the status strip and the stale line of the tab follow the list: set by a run
/// that lands for an edited design, kept by further edits, and gone with the list.
fn the_optimize_badge_follows_the_list(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return;
    }
    let badges = || (editor.get_optimize_stale(), optimize.get_results_stale());
    configure_one_candidate(&ui);
    let hold = harness_support::OPTIMIZE_LANDINGS.hold_next();
    start_optimize(&editor);
    if !wait_for_optimize_report(
        ctx, &ui, &hold, "the report before the edit waits", Duration::from_mins(20),
    ) {
        return;
    }
    editor.invoke_nudge_angle(0, 0.5);
    pump(100);
    hold.release();
    if !wait_for_optimize(ctx, &ui, "the stale report lands", Duration::from_secs(60)) {
        return;
    }
    pump(100);
    if !ctx.expect(
        hold.kept() == [true] && optimize.get_has_results()
            && optimize.get_candidate_rows().row_count() == 1 && !editor.get_optimize_can_apply()
            && badges() == (true, true),
        "outdated-at-landing",
        format!(
            "kept {:?}, rows {}, Apply {}, strip and tab {:?}",
            hold.kept(), optimize.get_candidate_rows().row_count(), editor.get_optimize_can_apply(), badges(),
        ),
    ) {
        return;
    }
    editor.invoke_nudge_angle(0, 0.5);
    pump(100);
    ctx.expect(
        badges() == (true, true),
        "outdated-after-another-edit",
        format!("strip and tab: {:?}", badges()),
    );
    start_optimize(&editor);
    let started = editor.get_optimize_running();
    editor.invoke_optimize_cancel();
    if !wait_for_optimize(ctx, &ui, "the cancelled run ends", Duration::from_mins(20)) {
        return;
    }
    pump(100);
    ctx.expect(
        started && !optimize.get_has_results() && optimize.get_candidate_rows().row_count() == 0
            && badges() == (false, false),
        "no-list-no-badge",
        format!("strip and tab: {:?}", badges()),
    );
    ctx.check_health("Optimize badges");
}

/// Starts a Deep Solve whose worker is held. A template states no printed proportions, which
/// Deep Solve works towards, and fixes every depth, so both are changed first.
fn start_held_deep_solve(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<harness_support::GateHold> {
    if !allow_deep_solve(ctx, ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return None;
    }
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::DEEP_SOLVE_WORKERS.block();
    editor.invoke_deep_solve();
    ctx.expect(
        editor.get_deep_solve_running(),
        "deep-solve-started",
        "Deep Solve did not start",
    )
    .then_some(gate)
}

/// Optimize A starts, the design is replaced (A is abandoned), Deep Solve B starts on the
/// new design, and A's report is held back until B runs; then A lands. A's landing must change
/// neither B's running flag, nor its status, nor the render hold; B ends on its own with a
/// report.
///
/// The landing is held by `harness_support::OPTIMIZE_LANDINGS`, so the order is fixed, not
/// timed. Fails when the abandoned run clears the live analysis results on arrival: the landing
/// probe's before and after then differ.
fn abandoned_optimize_landing_leaves_a_deep_solve_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return;
    }
    let _ = harness_support::take_optimize_landings();
    let landing = harness_support::OPTIMIZE_LANDINGS.hold_next();
    start_optimize(&editor);
    if !ctx.expect(
        editor.get_optimize_running(),
        "optimize-started",
        "Optimize did not start on the template",
    ) {
        return;
    }
    // The replacement abandons run A.
    if !expect_template_replacement(ctx, Card::First, "second-template") {
        return;
    }
    let jobs = harness_support::running_jobs();
    ctx.expect(
        jobs.is_empty(),
        "replacement-ends-jobs",
        format!("jobs still run right after the replacement: {jobs:?}"),
    );
    ctx.expect(
        !editor.get_optimize_running(),
        "replacement-clears-optimize",
        "the replaced design left the Optimize running flag on",
    );
    // A's report is in, and waits at the door of its landing.
    if !ctx.wait_for(
        "the abandoned Optimize run reaches its landing",
        Duration::from_mins(20),
        || landing.parked() == 1,
    ) {
        return;
    }
    // B's worker is held until A has landed, so B runs at A's landing.
    let Some(worker) = start_held_deep_solve(ctx, &ui) else {
        return;
    };
    // Release A's landing while B runs, and read both sides around it.
    landing.release();
    if !ctx.wait_for(
        "the abandoned Optimize run lands",
        Duration::from_secs(60),
        || landing.kept().len() == 1,
    ) {
        return;
    }
    let landings = harness_support::take_optimize_landings();
    ctx.expect(
        landings.len() == 1,
        "one-landing",
        format!(
            "{} Optimize landings were recorded, expected 1",
            landings.len()
        ),
    );
    if let Some((before, after)) = landings.first() {
        ctx.expect(
            before.deep_solve_running,
            "deep-solve-ran-at-landing",
            "Deep Solve B was no longer running when A landed; the order was not the one under test",
        );
        ctx.expect(
            before == after,
            "landing-leaves-deep-solve-alone",
            format!("A's landing changed B's running flag, status or render hold: {before:?} -> {after:?}"),
        );
    }
    drop(worker);
    ctx.wait_for(
        "Deep Solve B ends on its own",
        Duration::from_secs(120),
        || !editor.get_deep_solve_running(),
    );
    ctx.expect(
        !editor.get_deep_solve_status().is_empty(),
        "deep-solve-reports",
        "Deep Solve ended without any status",
    );
    ctx.check_health("abandoned Optimize landing during Deep Solve");
}

/// Everything the Optimize tab shows about its run, and what a render or an edit would move.
#[derive(Debug, PartialEq, Eq)]
struct Shown {
    /// Label, before and after of every result row.
    rows: Vec<[String; 3]>,
    /// Every cell of the candidate list.
    candidates: Vec<String>,
    selected: i32,
    can_apply: bool,
    revision: Option<(u64, u64)>,
    render: usize,
}

fn shown(ui: &MainWindow) -> Shown {
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    Shown {
        rows: editor
            .get_optimize_result_rows()
            .iter()
            .map(|row| [row.label.into(), row.before.into(), row.after.into()])
            .collect(),
        candidates: optimize
            .get_candidate_rows()
            .iter()
            .map(|row| {
                format!(
                    "{}|{}|{}|{}|{}|{}",
                    row.rank,
                    row.score,
                    row.windowing,
                    row.brilliance,
                    row.extinction,
                    row.yield_loss
                )
            })
            .collect(),
        selected: optimize.get_selected_candidate(),
        can_apply: editor.get_optimize_can_apply(),
        revision: harness_support::design_revision(),
        render: harness_support::render_generation(),
    }
}

/// The label and starting figure of every pattern row of `design`, measured here from the
/// engine itself, apart from the pattern jobs.
fn measured_start_rows(design: &Design) -> Option<Vec<(String, String)>> {
    let solved = design.solve().ok()?;
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let material = design_stone_material(design, &[])
        .ok()?
        .rated(design, &planes);
    let masts = AlignedMasts::try_new(design, &solved).ok()?;
    let planes = design.planes_from_aligned(&masts);
    let stone = SensedStone::of(design, masts.as_slice(), &planes);
    let measured = measure_stone_observed(
        stone.finished(),
        &material,
        PATHS_TILT_RATING_DEFAULT_DEG,
        None,
        &|| false,
    )
    .ok()?;
    let contrast = measured.table_up.aset.map(|aset| aset.contrast);
    Some(
        pattern_result_rows(
            Some((&measured.pattern, &measured.pattern)),
            contrast.map(|contrast| (contrast, contrast)),
        )
        .into_iter()
        .map(|line| (line.label, line.before))
        .collect(),
    )
}

/// Starts a real search whose opening stone and selected candidate both need pattern figures.
fn optimize_for_pattern(ctx: &mut Ctx<'_>, ui: &MainWindow, phase: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    configure_one_candidate(ui);
    start_optimize(&editor);
    let started = editor.get_optimize_running();
    wait_for_optimize(ctx, ui, phase, Duration::from_mins(20)) && ctx.expect(
        started && has_one_current_optimize_candidate(ui) && optimize.get_selected_candidate() == 0,
        "optimize-found-a-current-candidate",
        format!("{phase}: status {:?}, selected {}", editor.get_optimize_status(), optimize.get_selected_candidate()),
    )
}

/// A run's pattern figures are held, only the refractive index is
/// changed and the run is made again; then the old figures land. The new result keeps its
/// labels, pending state and render, was solved once, and shows what the engine measures at
/// the new index. Fails when `keep_outcome` accepts another run's answer, or when the new run
/// reuses the old measurement or measures nothing.
fn pattern_figures_of_the_old_index_never_label_the_new_result(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return;
    }
    let Some(old_design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "no live design");
        return;
    };
    let hold = harness_support::PATTERN_LANDINGS.hold_next();
    if !optimize_for_pattern(ctx, &ui, "the original-index search ends") {
        return;
    }
    let old_run = harness_support::latest_pattern_run();
    // The starting stone and the first candidate are both measured and wait at the door.
    let arrived = ctx.wait_for("the old figures arrive", Duration::from_secs(600), || {
        hold.parked() >= 2
    });
    let held = ctx.expect(
        old_run.is_some() && hold.request() == old_run && hold.parked() == 2,
        "old-pattern-run-is-held",
        format!(
            "old run {old_run:?}, held {:?}, parked {}",
            hold.request(),
            hold.parked(),
        ),
    );
    if !arrived || !held {
        return;
    }
    let _ = editor.invoke_commit_ri_override("2.2".into());
    pump(300);
    if !ctx.wait_for(
        "the edited design is solved",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    ) || !ctx.expect(
        optimize.get_results_stale() && !editor.get_optimize_can_apply(),
        "old-result-is-stale",
        "the old result stayed applicable after an index change",
    ) {
        return;
    }
    if !optimize_for_pattern(ctx, &ui, "the new-index search ends") {
        return;
    }
    let Some(new_run) = harness_support::latest_pattern_run().filter(|run| Some(*run) != old_run)
    else {
        ctx.expect(false, "pattern-run", "the new run started no pattern jobs");
        return;
    };
    if !ctx.wait_for("the new figures land", Duration::from_secs(600), || {
        optimize.get_result_note().starts_with(PATTERN_ROWS_NOTE)
    }) {
        return;
    }
    settle(1000);
    let before = shown(&ui);
    hold.release();
    if !ctx.wait_for("the old figures land", Duration::from_secs(10), || hold.kept().len() >= 2) {
        return;
    }
    let after = shown(&ui);
    ctx.expect(
        hold.kept() == [false, false],
        "old-figures-are-dropped",
        format!("kept: {:?}", hold.kept()),
    );
    ctx.expect(
        before == after,
        "old-figures-change-nothing",
        format!("{before:?} -> {after:?}"),
    );
    let solves = harness_support::pattern_base_solves(new_run);
    ctx.expect(
        solves == 1,
        "one-base-solve-for-the-new-run",
        format!("{solves} base solves"),
    );
    expect_rows_of_the_current_index(ctx, &old_design, &after);
    ctx.check_health("old pattern figures after an index change");
}

/// The pattern rows on show are those of the live design, not those of `old_design`.
fn expect_rows_of_the_current_index(ctx: &mut Ctx<'_>, old_design: &Design, seen: &Shown) {
    let old = measured_start_rows(old_design);
    let new = harness_support::editor_design().and_then(|design| measured_start_rows(&design));
    let (Some(old), Some(new)) = (old, new) else {
        ctx.expect(false, "measurement", "the template could not be measured");
        return;
    };
    let tail: Vec<(String, String)> = seen
        .rows
        .iter()
        .skip(seen.rows.len().saturating_sub(new.len()))
        .map(|row| (row[0].clone(), row[1].clone()))
        .collect();
    ctx.expect(
        !new.is_empty() && old != new && tail == new,
        "rows-of-the-current-index",
        format!("shown {tail:?}, new index {new:?}, old index {old:?}"),
    );
}

/// The Optimize worker panics. The run must end with its message: running off, the status a
/// problem, nothing to apply, and the next run starts normally.
fn optimize_worker_panic_ends_the_run_with_its_message(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "Optimize is not available on the template",
    ) {
        return;
    }
    let fault = harness_support::panic_next_optimize();
    let mark = harness_support::message_mark();
    start_optimize(&editor);
    ctx.wait_for("the panicked run ends", Duration::from_secs(60), || {
        !editor.get_optimize_running()
    });
    ctx.expect(
        fault.reached(),
        "panic-was-injected",
        "the run ended before it reached the injected panic",
    );
    ctx.expect(
        editor
            .get_optimize_status()
            .contains("stopped unexpectedly"),
        "panic-message",
        format!(
            "status after a worker panic: {:?}",
            editor.get_optimize_status()
        ),
    );
    ctx.expect(
        editor.get_optimize_status_is_problem() && !editor.get_optimize_can_apply(),
        "panic-is-a-problem-nothing-to-apply",
        "a worker panic left no problem status or something to apply",
    );
    ctx.expect(
        ui.global::<OptimizeModel>().get_progress() == 0.0,
        "panic-clears-progress",
        "the progress readout stayed on after a worker panic",
    );
    // The panic is its own error message: read here and dismissed.
    ctx.expect_message(mark, "error", "Optimize stopped unexpectedly");
    // The fault was consumed: the next run starts.
    start_optimize(&editor);
    ctx.expect(
        editor.get_optimize_running(),
        "next-run-starts",
        "Optimize did not start after a worker panic",
    );
    let cancel_mark = harness_support::message_mark();
    editor.invoke_optimize_cancel();
    ctx.wait_for("the second run ends", Duration::from_mins(20), || {
        !editor.get_optimize_running()
    });
    // Cancelling a run that has not finished its baseline yet is a cancel: a status that says
    // so and no error toast ("Optimize failed: Meet-preserving search was cancelled..").
    ctx.expect(
        !editor.get_optimize_status_is_problem(),
        "cancel-is-not-a-problem",
        format!(
            "status after cancelling the next run: {:?}",
            editor.get_optimize_status()
        ),
    );
    let said = harness_support::messages_since(cancel_mark);
    ctx.expect(
        !said.iter().any(|message| message.kind == "error"),
        "cancel-shows-no-error",
        format!("messages after cancelling the next run: {said:?}"),
    );
    ctx.check_health("Optimize worker panic");
}

/// What is wrong with the verdict the dialog shows after `step`; `None` when it is the wanted
/// one.
fn verdict_problem(
    step: CheckStep,
    model: &RetargetModel<'_>,
    fault_reached: bool,
) -> Option<String> {
    let text = model.get_validity_text();
    check_problem(
        step,
        &CheckSeen {
            state: model.get_validity_state(),
            text: &text,
            fault_reached,
        },
    )
}

/// Presses Apply on a check that failed: nothing changes, the dialog stays and the refusal
/// begins with the verdict line.
fn expect_apply_denied(ctx: &mut Ctx<'_>, model: &RetargetModel<'_>) {
    let before = harness_support::design_revision();
    let verdict = model.get_validity_text();
    let mark = harness_support::message_mark();
    model.invoke_apply();
    pump(100);
    ctx.expect(
        harness_support::design_revision() == before && model.get_is_open(),
        "refused-apply-leaves-history",
        "Apply after a failed validation changed the design or closed the dialog",
    );
    ctx.expect_message(mark, "error", &verdict);
}

/// A Retarget check of a valid target fails its edit validation on the worker. The dialog
/// says so, Apply stays denied, and a new check works.
///
/// Fails when the validation runs outside the worker's guard: the dialog then stays on
/// `Checking...`, or the UI thread solves the edit again to find out.
fn failed_retarget_validation_releases_checking_and_denies_apply(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "no live design");
        return;
    };
    let base = design.effective_refractive_index_with(&[]);
    save_material(ctx, &ui, TARGET, base + 0.08);
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    if !pick_target(ctx, &ui, TARGET) {
        return;
    }
    if let Some(problem) = verdict_problem(CheckStep::Control, &model, false) {
        ctx.expect(false, "control-valid", problem);
        return;
    }
    let fault = harness_support::fail_next_prevalidation();
    model.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    if let Some(problem) = verdict_problem(CheckStep::AfterFault, &model, fault.reached()) {
        ctx.expect(false, "failed-validation", problem);
    }
    expect_apply_denied(ctx, &model);
    // A new check works: the fault was consumed.
    model.invoke_proposal_changed();
    wait_for_verdict(ctx, &ui);
    if let Some(problem) = verdict_problem(CheckStep::Next, &model, fault.reached()) {
        ctx.expect(false, "next-check-valid", problem);
    }
    model.invoke_close();
    ctx.check_health("failed Retarget validation");
}
