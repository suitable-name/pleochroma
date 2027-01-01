//! Rows of the actions on the open design: solving, the checks, Optimize, the sweeps, the text
//! comparison, the retarget dialog, a typical zoning and the tilt video.

use super::{
    super::{
        Piece, Scenario,
        editor::{Card, show_edit_tab, template_design, template_design_waiting_for},
        existing_install,
        files::save_as,
        followups::queue_video,
        stone_preview::{configure_one_candidate, has_one_current_optimize_candidate, wait_for_optimize},
    },
    CAUSE, Row, STEP_BOUND, expect_exact_message, read_messages, run_row, run_row_within, step_pieces,
    toast_says,
};
use super::super::design_helpers::{allow_deep_solve, wait_until_checked};
use readers::{reason_with_fix, solve_state_seen, target_place};
use sweeps::{copied_csv, dismissed_save, fill_short_sweep, folder_in_the_way, heard, refused_then_run};
use trials::a_refused_trial_or_tune_thread_fails_only_its_step;
use crate::support::{
    Ctx,
    app::pump,
    reach,
};
use pleochroma_cut::{
    EditorModel, JobEditModel, MainWindow, OptimizeModel, PathBuilderModel, RawTextModel, RenderJobsModel,
    gui::harness_optimize_candidate_identity,
    RetargetModel, RiChartModel, RiFieldModel, SweepModel, TiltModel, TiltVideoExportModel,
    SettingsModel, SolverState, VerdictModel, ViewportModel, Zoning,
    harness_effects::judges::retries, harness_support,
};
use pleochroma_editor::{optimize_view::PATTERN_ROWS_NOTE, sweep::csv_saved_text};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};
use std::{cell::Cell, fs, time::Duration};

mod preview;
mod readers;
mod sweeps;
mod trials;
mod tune;

/// How long a solve, a sweep or a search is waited for.
const WORK_BOUND: Duration = Duration::from_secs(300);

/// The scenarios of this file.
pub(super) fn pieces() -> Vec<Piece> {
    let mut all = step_pieces(
        "a_refused_design_thread_fails_only_its_action",
        design_template,
        &[
            ("preview_plan", preview::preview_plan),
            ("text_compare", text_compare),
            ("product_shot", product_shot),
            ("baseline_compare", baseline_compare),
            ("sweep_exports", sweep_exports),
            ("merge_probe", merge_probe),
            ("optimize", optimize),
            ("pattern_of_candidate", pattern_of_candidate),
            ("deep_solve", deep_solve),
            ("after_an_edit", after_an_edit),
            ("planned_fix", planned_fix),
            ("typical_zoning", typical_zoning),
            ("tilt_video", tilt_video),
            ("job_curves", job_curves),
        ],
    );
    let others = [
        Scenario {
            name: "a_refused_first_solve_is_told_and_the_next_one_works",
            seed: existing_install,
            run: a_refused_first_solve_is_told_and_the_next_one_works,
        },
        Scenario {
            name: "a_refused_trial_or_tune_thread_fails_only_its_step",
            seed: existing_install,
            run: a_refused_trial_or_tune_thread_fails_only_its_step,
        },
        Scenario {
            name: "a_refused_retarget_thread_fails_only_its_step",
            seed: existing_install,
            run: a_refused_retarget_thread_fails_only_its_step,
        },
        Scenario {
            name: "a_refused_range_trace_ends_its_waiters",
            seed: existing_install,
            run: a_refused_range_trace_ends_its_waiters,
        },
    ];
    all.extend(others.into_iter().map(Piece::from));
    all
}

/// [`run_row_within`] that records the toast and `saw` when the row fails.
fn run_seen(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    row: &Row<'_>,
    bound: Duration,
    saw: &dyn Fn() -> String,
) -> bool {
    let done = run_row_within(ctx, row, bound);
    if !done {
        ctx.expect(
            false,
            "refused-thread-saw",
            format!(
                "{}: toast visible {}, {:?}; {}",
                row.thread,
                ui.get_toast_visible(),
                ui.get_toast_message(),
                saw()
            ),
        );
    }
    done
}

/// A settled template design saved to `file_name`.
fn saved_design(ctx: &mut Ctx<'_>, file_name: &str) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, &format!("{file_name}.{DESIGN_EXTENSION}"))?;
    let ui = ctx.app.ui().clone_strong();
    wait_until_checked(ctx).then_some(ui)
}

/// What every action on the design starts from.
fn design_template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    saved_design(ctx, "refused-design")
}

fn text_compare(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<RawTextModel>();
    model.invoke_open();
    pump(300);
    let row = Row {
        thread: "text-compare-read",
        start: &|| model.invoke_compare(0),
        told: &|| toast_says(ui, "The saved file could not be read"),
        free: &|| !model.get_compare_busy() && !model.get_compare_open(),
        again: &|| model.get_compare_open() && !model.get_compare_busy(),
    };
    let done = run_row(ctx, &row);
    model.invoke_close();
    pump(200);
    done
}

/// Product Shot measures the stone on a worker of its own.
fn product_shot(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let settings = ui.global::<SettingsModel>();
    let tilt = settings.get_stone_tilt_deg().to_bits();
    let row = Row {
        thread: "product-shot",
        start: &|| settings.invoke_stone_product_shot(true),
        told: &|| {
            toast_says(ui, "Product Shot could not measure the stone")
                && ui.get_toast_type() == "error"
        },
        free: &|| settings.get_stone_tilt_deg().to_bits() == tilt,
        again: &|| settings.get_stone_tilt_deg() > 60.0,
    };
    let done = run_row(ctx, &row);
    settings.invoke_stone_pose_reset();
    pump(200);
    done
}

/// Compare to Baseline: the design saved here holds a Baseline since it was created.
fn baseline_compare(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<RetargetModel>();
    let row = Row {
        thread: "baseline-compare",
        start: &|| editor.invoke_compare_to_snapshot(),
        told: &|| toast_says(ui, "The comparison with the Baseline could not be worked out"),
        free: &|| !model.get_compare_open(),
        again: &|| model.get_compare_open(),
    };
    let done = run_row(ctx, &row);
    model.invoke_compare_close();
    pump(200);
    done
}

fn sweep_exports(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let sweep = ui.global::<SweepModel>();
    for (file, two_dimensional) in [("sweep-one.csv", false), ("sweep-two.csv", true)] {
        if !ctx.expect(
            fill_short_sweep(ui, two_dimensional),
            "short-sweep",
            format!("no sweep form for {file}"),
        ) || !refused_then_run(ctx, ui, two_dimensional)
        {
            return false;
        }
        let target = ctx.scratch_file(file);
        if !ctx.expect(
            !target.exists() && harness_support::pending_picker_answers() == 0,
            "sweep-csv-setup",
            format!("{file} or a picker answer already existed before the first save"),
        ) {
            return false;
        }
        let save = || {
            if two_dimensional {
                sweep.invoke_save_csv_2d();
            } else {
                sweep.invoke_save_csv();
            }
        };
        let mark = harness_support::message_mark();
        let saved = csv_saved_text(&target.display().to_string());
        let row = Row {
            thread: "sweep-csv",
            start: &|| {
                harness_support::queue_picker_path(target.clone());
                save();
            },
            told: &|| toast_says(ui, "The sweep could not be saved"),
            free: &|| !target.exists() && harness_support::pending_picker_answers() == 0,
            again: &|| {
                target.is_file() && harness_support::pending_picker_answers() == 0
                    && heard(mark, "success", &saved)
            },
        };
        if !run_row(ctx, &row) || !expect_exact_message(ctx, mark, "success", &saved) {
            return false;
        }
        let Some(bytes) = copied_csv(ctx, &sweep, two_dimensional, &target, file) else {
            return false;
        };
        if !dismissed_save(ctx, file, &target, &bytes, &save) || !folder_in_the_way(ctx, file, &save) {
            return false;
        }
        if !ctx.expect(
            fs::read(&target).is_ok_and(|contents| contents == bytes),
            "sweep-csv-folder",
            format!("the folder refusal changed {file}"),
        ) {
            return false;
        }
    }
    true
}

fn merge_probe(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let builder = ui.global::<PathBuilderModel>();
    let row = Row {
        thread: "manual-paths-probe",
        start: &|| builder.invoke_builder_probe(0),
        told: &|| toast_says(ui, "The tier's merge partners could not be looked up"),
        free: &|| builder.get_builder_probe_tier() == -1,
        again: &|| builder.get_builder_probe_tier() == 0,
    };
    run_row(ctx, &row)
}

/// The whole message of a refused Optimize thread.
const OPTIMIZE_REFUSED: &str = "Optimize cannot start: the worker thread could not be created \
                                (refused by the UI harness).";

fn optimize(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    configure_one_candidate(ui);
    let editor = ui.global::<EditorModel>();
    let start = || {
        editor.invoke_optimize(
            editor.get_optimize_weight_windowing(),
            editor.get_optimize_weight_extinction(),
            editor.get_optimize_weight_tilt_brilliance(),
            editor.get_optimize_weight_yield(),
            editor.get_optimize_weight_tone(),
        );
    };
    let search = ui.global::<OptimizeModel>();
    for thread in ["optimize-progress", "optimize-search"] {
        let row = Row {
            thread,
            start: &start,
            told: &|| ui.get_toast_visible() && ui.get_toast_message() == OPTIMIZE_REFUSED,
            free: &|| !editor.get_optimize_running(),
            again: &|| {
                retries::search_moved(
                    search.get_progress(),
                    search.get_candidate_rows().row_count(),
                )
            },
        };
        let recovered = run_seen(ctx, ui, &row, STEP_BOUND, &|| {
            format!(
                "Optimize state {:?}, progress {:.1}%, {} rows, status {:?}",
                search.get_run_state(), search.get_progress() * 100.0,
                search.get_candidate_rows().row_count(), editor.get_optimize_status(),
            )
        });
        editor.invoke_optimize_cancel();
        let phase = format!("the cancelled Optimize retry after {thread} ends");
        if !wait_for_optimize(ctx, ui, &phase, WORK_BOUND) || !recovered {
            return false;
        }
    }
    true
}

/// The pattern figures a finished Optimize run measures for its pick: refused, the next pick
/// of the candidate asks again and the pattern rows land.
fn pattern_of_candidate(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let optimize = ui.global::<OptimizeModel>();
    configure_one_candidate(ui);
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("optimize-pattern");
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    // The measurement starts when the run lands with a candidate, in the same turn.
    let started = editor.get_optimize_running();
    if !wait_for_optimize(ctx, ui, "the search for the pattern refusal lands", WORK_BOUND) {
        return false;
    }
    let found = ctx.expect(
        started && has_one_current_optimize_candidate(ui) && optimize.get_selected_candidate() == 0,
        "optimize-gave-candidates",
        format!(
            "status: {:?}, selected {}",
            editor.get_optimize_status(),
            optimize.get_selected_candidate(),
        ),
    );
    let told = ctx.expect(
        toast_says(ui, "The pattern of the candidate could not be measured"),
        "refused-thread-told",
        format!(
            "the refused optimize-pattern is not told; the toast says {:?}",
            ui.get_toast_message(),
        ),
    );
    let reached = ctx.expect(
        fault.reached(),
        "refused-thread-reached",
        "nothing started the thread optimize-pattern",
    );
    if !found || !told || !reached {
        return false;
    }
    read_messages(ctx, mark, |text| text.contains(CAUSE));
    let before = editor.get_optimize_result_rows().row_count();
    let candidate = harness_optimize_candidate_identity(0);
    optimize.invoke_select_candidate(0);
    if !ctx.wait_for("the next pick measures the pattern", WORK_BOUND, || {
        editor.get_optimize_result_rows().row_count() > before
            && optimize.get_result_note().starts_with(PATTERN_ROWS_NOTE)
    }) {
        return ctx.expect(
            false,
            "pattern-retry-state",
            format!("selected {}, rows {before} -> {}, note {:?}",
                optimize.get_selected_candidate(), editor.get_optimize_result_rows().row_count(),
                optimize.get_result_note()),
        );
    }
    ctx.expect(
        optimize.get_selected_candidate() == 0 && !optimize.get_results_stale()
            && candidate.is_some() && harness_optimize_candidate_identity(0) == candidate,
        "pattern-retry-for-the-same-candidate",
        "the pattern rows need to belong to the same current candidate",
    )
}

/// A queued tilt video whose curves the job editor measures again for other axes.
fn job_curves(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(id) = queue_video(ui) else {
        return ctx.expect(false, "video-job", "no tilt video job could be queued");
    };
    let model = ui.global::<JobEditModel>();
    ui.global::<RenderJobsModel>().invoke_edit_job(id);
    if !ctx.wait_for("the job editor opens", WORK_BOUND, || {
        model.get_open() && !model.get_measuring_curves()
    }) {
        return false;
    }
    // Each start chooses another material, neither the job's own, so no curves ever serve.
    let own = usize::try_from(model.get_material_index()).unwrap_or(0);
    let others: Vec<_> = model
        .get_materials()
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != own)
        .map(|(_, name)| name)
        .take(2)
        .collect();
    if !ctx.expect(others.len() == 2, "two-materials", "no two other materials") {
        return false;
    }
    let tries = Cell::new(0_usize);
    let mark = harness_support::message_mark();
    let row = Row {
        thread: "job-curves",
        start: &|| {
            let at = tries.replace(tries.get() + 1).min(1);
            model.set_overlay_brilliance(true);
            model.invoke_material_chosen(others[at].clone());
        },
        told: &|| {
            let message = model.get_message();
            retries::is_refusal(&message, "The curves could not be measured")
        },
        // The dialog says it, and only the dialog: no message besides.
        free: &|| {
            // A dialog without its curves cannot save.
            !model.get_measuring_curves()
                && !model.get_can_save()
                && !harness_support::messages_since(mark)
                    .iter()
                    .any(|message| message.text.contains("The curves could not be measured"))
        },
        again: &|| !model.get_measuring_curves() && model.get_can_save(),
    };
    let done = run_seen(ctx, ui, &row, STEP_BOUND, &|| {
        format!(
            "editor open {}, measuring {}, can save {}, starts {}, message {:?}",
            model.get_open(),
            model.get_measuring_curves(),
            model.get_can_save(),
            tries.get(),
            model.get_message()
        )
    });
    model.invoke_cancel();
    done
}

fn deep_solve(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !allow_deep_solve(ctx, ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return false;
    }
    let editor = ui.global::<EditorModel>();
    // The worker waits at the gate, and a refused start never gets there.
    let hold = harness_support::DEEP_SOLVE_WORKERS.block();
    let row = Row {
        thread: "editor-solve",
        start: &|| editor.invoke_deep_solve(),
        told: &|| {
            let status = editor.get_deep_solve_status();
            retries::holds_refusal(&status, "The deep solve could not start")
        },
        free: &|| !editor.get_deep_solve_running(),
        again: &|| hold.waiting() == 1,
    };
    let done = run_row(ctx, &row);
    editor.invoke_deep_solve_cancel();
    hold.release();
    done && ctx.wait_for("the cancelled Deep Solve ends", WORK_BOUND, || {
        !editor.get_deep_solve_running()
    })
}

/// The checks, started by an edit of the tiers.
fn after_an_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    // The first start is an edit. The next one is Solve without an edit, which asks for the
    // refused checks again.
    let started = Cell::new(false);
    let edit_then_solve = || {
        if started.replace(true) {
            editor.invoke_solve();
        } else {
            editor.invoke_duplicate_tier(0);
        }
    };
    let checks = Row {
        thread: "design-checks",
        start: &edit_then_solve,
        told: &|| toast_says(ui, "The design could not be checked"),
        free: &|| !verdict.get_busy(),
        again: &|| !verdict.get_stale() && !verdict.get_busy() && !editor.get_solve_running(),
    };
    run_seen(ctx, ui, &checks, STEP_BOUND, &|| solve_state_seen(ui))
}

/// The worker of the background solve is started by the first solve: a refusal is told, and
/// the next Solve starts it.
fn a_refused_first_solve_is_told_and_the_next_one_works(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("solve-background");
    let sentence = format!("The design could not be solved: {CAUSE} (refused by the UI harness).");
    if !template_design_waiting_for(ctx, Card::First, |app| {
        let editor = app.ui().global::<EditorModel>();
        reach("the first solver refuses the installed design", WORK_BOUND, || {
            fault.reached()
                && !editor.get_solve_running()
                && editor.get_solve_state() == SolverState::Failed
                && editor.get_status_text().as_str() == sentence
        })?;
        let geometry = harness_support::solved_masts_generation();
        if geometry.is_some() {
            return Err(format!("the refused first solve published geometry {geometry:?}"));
        }
        Ok(())
    }) || !expect_exact_message(ctx, mark, "error", &sentence) {
        return;
    }
    drop(fault);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let before = harness_support::solve_generation();
    editor.invoke_solve();
    ctx.wait_for("the next Solve installs the current geometry", WORK_BOUND, || {
        !editor.get_solve_running()
            && viewport.get_shows_editor_design()
            && harness_support::solved_masts_match_design()
            && retries::solved_since(
                before,
                harness_support::solve_generation(),
                editor.get_solve_state(),
            )
    });
    ctx.check_health("refused first solve");
}

fn planned_fix(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let table = (0..tiers.row_count())
        .find(|&i| {
            tiers
                .row_data(i)
                .is_some_and(|row| row.name.to_lowercase().contains("table"))
        })
        .and_then(|i| i32::try_from(i).ok());
    let Some(table) = table else {
        return ctx.expect(false, "table-row", "the template has no Table tier");
    };
    editor.invoke_remove_tier(table);
    if !wait_until_checked(ctx) {
        return false;
    }
    let Some(reason) = reason_with_fix(ui, "Add a Table") else {
        return ctx.expect(false, "table-reason", "no Add a Table reason to press");
    };
    let verdict = ui.global::<VerdictModel>();
    let before = editor.get_tiers().row_count();
    let row = Row {
        thread: "design-fix-plan",
        start: &|| verdict.invoke_fix_reason(reason),
        told: &|| toast_says(ui, "The fix could not be planned"),
        free: &|| !verdict.get_busy(),
        again: &|| editor.get_tiers().row_count() == before + 1,
    };
    run_seen(ctx, ui, &row, STEP_BOUND, &|| {
        format!(
            "reason {reason} of {}, {before} tiers before; {}",
            verdict.get_reasons().row_count(),
            solve_state_seen(ui)
        )
    }) && wait_until_checked(ctx)
}

fn typical_zoning(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let code = editor.invoke_apply_named_material("Sapphire".into(), 0.0);
    if !ctx.expect(code == 0, "sapphire", "the design did not take Sapphire") || !wait_until_checked(ctx) {
        return false;
    }
    let zoning = ui.global::<Zoning>();
    zoning.invoke_refresh_stone_pattern();
    pump(300);
    let row = Row {
        thread: "typical-zoning",
        start: &|| zoning.invoke_apply_typical_pattern(0),
        told: &|| toast_says(ui, "The zoning could not be applied"),
        free: &|| !zoning.get_typical_pattern_busy(),
        again: &|| editor.get_design_material_is_zoned(),
    };
    run_seen(ctx, ui, &row, STEP_BOUND, &|| {
        format!(
            "zoning busy {}, zoned {}",
            zoning.get_typical_pattern_busy(),
            editor.get_design_material_is_zoned()
        )
    }) && wait_until_checked(ctx)
}

fn tilt_video(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let folder = ctx.scratch_file("refused-video");
    if !ctx.expect(
        fs::create_dir_all(&folder).is_ok(),
        "video-folder",
        "the folder of the video could not be made",
    ) {
        return false;
    }
    let model = ui.global::<TiltVideoExportModel>();
    model.set_start_angle_deg(-90);
    model.set_end_angle_deg(90);
    model.set_step_text("5".into());
    // The export is refused before any thread until the tilt curves of the design are measured.
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !ctx.wait_for("the tilt curves are measured", WORK_BOUND, || {
        tilt.get_graph_brilliance_extra_axes().row_count() > 0
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
    }) {
        return false;
    }
    let row = Row {
        thread: "tilt-video-export",
        start: &|| {
            harness_support::clear_picker_answers();
            harness_support::queue_picker_path(folder.clone());
            model.invoke_start_video_export(0);
        },
        told: &|| {
            let status = model.get_status_message();
            retries::is_refusal(&status, "The video export could not start")
        },
        free: &|| !model.get_is_exporting(),
        // The start sets the progress to zero, and only traced samples move it. The first of
        // them can take long.
        again: &|| !model.get_has_error() && model.get_progress() > 0.0,
    };
    let done = run_seen(ctx, ui, &row, WORK_BOUND, &|| {
        format!(
            "exporting {}, error {}, status {:?}",
            model.get_is_exporting(),
            model.get_has_error(),
            model.get_status_message()
        )
    });
    model.invoke_cancel_video_export();
    harness_support::clear_picker_answers();
    let ended = ctx.wait_for("the cancelled video export ends", WORK_BOUND, || {
        !model.get_is_exporting()
    });
    // Closed again: the next step opens the dialog itself.
    tilt.set_dialog_open(false);
    pump(200);
    done && ended
}

/// A refused trace thread of the RI range says so in the preview and the chart, without a
/// message of its own, and the next change traces again.
fn a_refused_range_trace_ends_its_waiters(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx, "refused-range") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let field = ui.global::<RiFieldModel>();
    let chart = ui.global::<RiChartModel>();
    let shown = || field.get_preview().contains("(Pleochroma estimate; ");
    field.invoke_source_chosen(2);
    if !ctx.wait_for("the preview shows the estimate", WORK_BOUND, shown) {
        return;
    }
    let fault = harness_support::refuse_next_thread("ri-range");
    editor.invoke_nudge_angle(0, 0.5);
    if !wait_until_checked(ctx)
        || !ctx.wait_for("the refused trace ends the preview's wait", WORK_BOUND, || {
            field.get_preview() == "Pleochroma estimate (unavailable)"
        })
    {
        return;
    }
    ctx.expect(
        fault.reached(),
        "refusal-taken",
        "the trace thread was not started through the shared helper",
    );
    chart.invoke_open_chart();
    pump(200);
    ctx.expect(
        chart.get_message() == "No RI range could be traced for this design."
            && !chart.get_computing(),
        "chart-told",
        format!("the chart reads {:?}", chart.get_message()),
    );
    chart.set_open(false);
    editor.invoke_nudge_angle(0, 0.5);
    ctx.wait_for("the next change traces the range", WORK_BOUND, shown);
}

/// The check, the estimate probe and the search of the Retarget dialog.
fn a_refused_retarget_thread_fails_only_its_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx, "refused-retarget") else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    pump(100);
    ctx.wait_for("the dialog's first check ends", WORK_BOUND, || {
        model.get_validity_state() != 1
    });
    let (Some(first), Some(other)) = (target_place(&ui, "Sapphire"), target_place(&ui, "Spinel"))
    else {
        ctx.expect(false, "two-targets", "Sapphire or Spinel is not offered");
        return;
    };
    let pick = |place: i32| {
        model.set_target_material_index(place);
        model.set_target_ri_override_text("".into());
        model.invoke_proposal_changed();
    };
    model.set_mode_index(0);
    let check = Row {
        thread: "retarget-check",
        start: &|| pick(first),
        told: &|| toast_says(&ui, "The retarget could not be checked"),
        free: &|| model.get_validity_state() != 1,
        again: &|| retries::retarget_judged(model.get_validity_state()),
    };
    if !run_row(ctx, &check) {
        return;
    }
    model.set_mode_index(1);
    let turn = Cell::new(false);
    let warm_ups = Cell::new(0);
    let probe = Row {
        thread: "retarget-probe",
        start: &|| {
            turn.set(!turn.get());
            warm_ups.set(harness_support::probe_warm_ups());
            pick(if turn.get() { other } else { first });
        },
        told: &|| toast_says(&ui, "The search could not be timed"),
        free: &harness_support::probes_idle,
        again: &|| {
            harness_support::probe_warm_ups() > warm_ups.get() && harness_support::probes_idle()
        },
    };
    if !run_row(ctx, &probe) {
        return;
    }
    model.set_effort_index(0);
    let search = Row {
        thread: "retarget-search",
        start: &|| model.invoke_search(),
        told: &|| toast_says(&ui, "The search could not start"),
        free: &|| !model.get_is_busy(),
        // A refused start takes the flag back in the same call, so the flag means a started
        // thread.
        again: &|| model.get_is_busy(),
    };
    if run_row(ctx, &search) {
        model.invoke_cancel_optimize();
        model.invoke_close();
        ctx.check_health("refused retarget threads");
    }
}
