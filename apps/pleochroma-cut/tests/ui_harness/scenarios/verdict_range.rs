//! Scenarios: verdict fixes, tilt curves and the RI range of a cutting sheet keep to the design
//! and the request they were started for.
//! Held worker answers order every step; nothing is timed.

mod export_wait;
pub(in crate::scenarios) mod fixture;
mod kept_solve;
mod repeat;
mod tilt_runs;

use super::{
    Scenario,
    editor::{set_pavilion_angle, solved_template, tier_count},
    existing_install,
    files::save_as,
};
use crate::support::{Ctx, app::pump};
use export_wait::{answer_by_button, answered_wait, cancelled_three_ways};
use pleochroma_cut::{
    EditorModel, MainWindow, RiChartModel, RiFieldModel, RiRangeModel, UndoRedoLabels,
    VerdictModel,
    harness_effects::judges::verdicts::{AfterAccept, IndependentRange, cell_shows},
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};

/// How long a worker (a solve, a verdict, a plan, a trace) may take.
const WORKER: Duration = Duration::from_secs(60);
/// `RiFieldModel.source_index` of the Pleochroma estimate.
const SOURCE_ESTIMATE: i32 = 2;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "verdict_fix_held_across_edits_changes_nothing",
            seed: existing_install,
            run: held_fixes_change_nothing,
        },
        Scenario {
            name: "cutting_sheet_traces_its_own_design_with_auto_solve_off",
            seed: existing_install,
            run: sheet_traces_its_own_design,
        },
        Scenario {
            name: "cutting_sheet_export_settles_once_on_every_exit",
            seed: existing_install,
            run: sheet_exports_settle_once,
        },
        Scenario {
            name: "the_estimate_shows_its_number_after_every_choice",
            seed: existing_install,
            run: estimate_follows_the_row,
        },
        Scenario {
            name: "tilt_curves_of_a_superseded_or_outdated_run_are_not_stored",
            seed: existing_install,
            run: tilt_runs::tilt_runs_report_once,
        },
        Scenario {
            name: "tilt_batch_of_an_edited_design_starts_nothing",
            seed: existing_install,
            run: tilt_runs::tilt_batch_of_an_edited_design_starts_nothing,
        },
    ];
    all.extend(kept_solve::scenarios());
    all.extend(repeat::scenarios());
    all
}

/// Opens a template design and waits for its solve and verdict.
fn open_template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    wait_for_verdict(ctx, &ui).then_some(ui)
}

/// Opens the compact authored cut through the same file picker as other native designs.
fn open_ri_square(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = fixture::open_square(ctx)?;
    if wait_for_verdict(ctx, &ui) {
        Some(ui)
    } else {
        ctx.expect(false, "ri-fixture-solve", fixture::stages(&ui));
        None
    }
}

/// Waits until no solve runs and the verdict on screen describes the design.
fn wait_for_verdict(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for("the verdict of the design lands", WORKER, || {
        !editor.get_solve_running() && verdict.get_level() >= 0 && !verdict.get_stale()
    })
}

/// The index of the reason whose Fix button reads `label`.
fn reason_with_fix(ui: &MainWindow, label: &str) -> Option<i32> {
    let reasons = ui.global::<VerdictModel>().get_reasons();
    (0..reasons.row_count())
        .find(|&i| {
            reasons
                .row_data(i)
                .is_some_and(|reason| reason.fix_label == label)
        })
        .and_then(|i| i32::try_from(i).ok())
}

/// The row of the first tier whose name holds `part`.
fn row_named(ui: &MainWindow, part: &str) -> Option<i32> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .find(|&i| {
            tiers
                .row_data(i)
                .is_some_and(|row| row.name.to_lowercase().contains(part))
        })
        .and_then(|i| i32::try_from(i).ok())
}

/// The whole design and what Undo would take back: unchanged by a refused fix.
fn design_and_history(ui: &MainWindow) -> (Option<String>, String) {
    (
        harness_support::editor_design_dump(),
        ui.global::<UndoRedoLabels>().get_undo_label().to_string(),
    )
}

/// A fix held at its question and again after planning, with the design
/// reordered or its material changed meanwhile, changes neither the design nor the history;
/// a verdict worker that finishes after a newer one is dropped; the current fix applies once.
/// Fails when the request is checked only before planning, or when an older verdict lands.
fn held_fixes_change_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let Some(table) = row_named(&ui, "table") else {
        ctx.expect(false, "table-row", "the template has no Table tier");
        return;
    };
    let editor = ui.global::<EditorModel>();

    // The verdict of the design without its table is held; Undo's verdict lands first.
    let verdicts = harness_support::VERDICT_LANDINGS.hold_next();
    editor.invoke_remove_tier(table);
    if !ctx.wait_for("the first verdict is held", WORKER, || {
        verdicts.parked() >= 1
    }) {
        return;
    }
    editor.invoke_undo();
    pump(100);
    if !wait_for_verdict(ctx, &ui) {
        return;
    }
    verdicts.release();
    ctx.wait_for("the held verdict arrives", WORKER, || {
        !verdicts.kept().is_empty()
    });
    ctx.expect(
        verdicts.kept().iter().all(|&kept| !kept)
            && reason_with_fix(&ui, "Add a Table").is_none(),
        "late-verdict-dropped",
        "the verdict of the older design replaced the newer one",
    );

    editor.invoke_remove_tier(table);
    pump(100);
    if !wait_for_verdict(ctx, &ui) {
        return;
    }
    if !hold_after_planning(ctx, &ui, "reorder", |ui| {
        ui.global::<EditorModel>().invoke_move_tier(0, 1);
        true
    }) || !hold_after_planning(ctx, &ui, "material change", |ui| {
        let before = harness_support::editor_design().and_then(|design| design.material.name);
        let picked = if before.as_deref() == Some("Sapphire") { "Ruby" } else { "Sapphire" };
        ui.global::<EditorModel>().invoke_apply_named_material(picked.into(), 0.0) == 0
            && harness_support::editor_design().is_some_and(|design| design.material.name.as_deref() == Some(picked))
    }) {
        return;
    }

    // The control: the current fix applies exactly once.
    let before = tier_count(&ui);
    let Some(reason) = reason_with_fix(&ui, "Add a Table") else {
        ctx.expect(false, "control-reason", "no Add a Table reason is left");
        return;
    };
    ui.global::<VerdictModel>().invoke_fix_reason(reason);
    if !ctx.wait_for("the current fix applies", WORKER, || {
        tier_count(&ui) == before + 1 && row_named(&ui, "table").is_some()
    }) || !wait_for_verdict(ctx, &ui) {
        return;
    }
    if ctx.expect(
        tier_count(&ui) == before + 1 && row_named(&ui, "table").is_some(),
        "one-fix-applies",
        format!("{before} tiers became {}", tier_count(&ui)),
    ) {
        hold_at_the_question(ctx, &ui);
    }
}

/// Holds the planned "Add a Table" fix, runs `change` and releases it.
fn hold_after_planning(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    name: &str,
    change: impl FnOnce(&MainWindow) -> bool,
) -> bool {
    let Some(reason) = reason_with_fix(ui, "Add a Table") else {
        return ctx.expect(false, "table-reason", "no Add a Table reason to press");
    };
    let plans = harness_support::VERDICT_FIX_PLANS.hold_next();
    ui.global::<VerdictModel>().invoke_fix_reason(reason);
    if !ctx.wait_for("the planned fix is held", WORKER, || plans.parked() == 1) {
        return false;
    }
    let original = harness_support::editor_design_dump();
    let revision = harness_support::design_revision();
    if !ctx.expect(change(ui), "held-plan-edit", format!("the {name} was refused"))
        || !ctx.wait_for("a real edit reaches the held fix's design", WORKER, || {
            harness_support::design_revision().zip(revision).is_some_and(|((epoch, generation), (old_epoch, old_generation))| {
                epoch == old_epoch && generation > old_generation
            }) && harness_support::editor_design_dump() != original
        }) || !wait_for_verdict(ctx, ui)
    {
        return false;
    }
    let before = design_and_history(ui);
    let mark = harness_support::message_mark();
    plans.release();
    if !ctx.wait_for("the held plan arrives", WORKER, || plans.kept().len() == 1) {
        return false;
    }
    let refused = ctx.expect(
        plans.kept() == [false] && design_and_history(ui) == before,
        "held-plan-refused",
        format!("the fix planned before the {name} was applied"),
    );
    let said = ctx.expect_message(
        mark, "info", "The design changed after the fix was chosen. Nothing was changed.",
    );
    refused && said
}

/// Holds a removal fix at its question, reorders the tiers and accepts.
fn hold_at_the_question(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    if set_pavilion_angle(ctx, ui, 85.0).is_none() {
        return;
    }
    pump(100);
    if !wait_for_verdict(ctx, ui) {
        return;
    }
    let Some(reason) = reason_with_fix(ui, "Remove") else {
        ctx.expect(false, "removal-reason", "no facets were cut away to remove");
        return;
    };
    let plans = harness_support::VERDICT_FIX_PLANS.hold_next();
    ui.global::<VerdictModel>().invoke_fix_reason(reason);
    pump(100);
    if !ctx.expect(
        editor.get_write_confirm_open(),
        "removal-asks",
        "the removal did not ask first",
    ) {
        return;
    }
    editor.invoke_move_tier(0, 1);
    pump(100);
    let before = design_and_history(ui);
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    // What Accept does is decided in this call: it is read before anything is pumped.
    let after = AfterAccept {
        plan_started: plans.request().is_some(),
        busy: ui.global::<VerdictModel>().get_busy(),
        design_changed: design_and_history(ui) != before,
    };
    let problem = after.problem();
    ctx.expect(
        problem.is_none(),
        "held-question-refused",
        problem.unwrap_or_default(),
    );
    ctx.expect_message(
        mark,
        "info",
        "The design changed after the fix was chosen. Nothing was changed.",
    );
}

/// Queues `name` for the picker, exports the cutting sheet and returns its "RI range" cell.
fn export_ri_cell(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> Option<String> {
    let path = ctx.scratch_file(name);
    let mark = harness_support::message_mark();
    harness_support::queue_picker_path(path.clone());
    ui.global::<EditorModel>().invoke_export_cutting_sheet();
    if !ctx.wait_for("the cutting sheet is written", WORKER, || path.exists()) {
        ctx.expect(false, "ri-sheet-stage", format!(
            "{name}: {}; messages {:?}",
            fixture::stages(ui), harness_support::messages_since(mark),
        ));
        return None;
    }
    pump(100);
    ri_cell(&path)
}

fn ri_cell(path: &Path) -> Option<String> {
    let html = fs::read_to_string(path).ok()?;
    let (_, after) = html.split_once("RI range</td><td>")?;
    after.split_once("</td>").map(|(cell, _)| cell.to_owned())
}

/// The RI range of the design file at `path`, computed here from its own solve.
fn independent_range(path: &Path) -> IndependentRange {
    let Some(design) = fs::read_to_string(path)
        .ok()
        .and_then(|text| pleochroma_cut_core::native::design_from_str(&text).ok())
        .map(|loaded| loaded.design)
    else {
        return IndependentRange::NotComputed;
    };
    let Ok(stone) = fixture::checked_stone(&design) else {
        return IndependentRange::NotComputed;
    };
    let Some(range) = pleochroma_editor::ri_range::compute(
        stone.finished(),
        design.effective_refractive_index_with(&[]),
        &AtomicBool::new(false),
    ) else {
        return IndependentRange::NotComputed;
    };
    range
        .statement()
        .map_or(IndependentRange::Unbounded, |statement| {
            IndependentRange::Text(pleochroma_editor::ri_range::range_text(&statement))
        })
}

/// With Auto-Solve off and the design just edited (no solve, so no trace of
/// the worker would ever come), the export traces the design it prints. Its range equals one
/// computed here from the saved file. Fails when the export only waits for the worker (no file
/// is written) or prints the range of the design before the edit.
fn sheet_traces_its_own_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_ri_square(ctx) else {
        return;
    };
    ui.global::<RiFieldModel>()
        .invoke_source_chosen(SOURCE_ESTIMATE);
    pump(100);
    let Some(first) = export_ri_cell(ctx, &ui, "solved.html") else {
        ctx.expect(
            false,
            "control-sheet",
            "the sheet of the solved design is missing",
        );
        return;
    };
    if !ctx.expect(
        first.contains("Pleochroma estimate"),
        "control-sheet-range",
        format!("the solved square's RI range cell reads {first:?}"),
    ) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    if set_pavilion_angle(ctx, &ui, 37.0).is_none() {
        return;
    }
    pump(100);
    let Some(edited) = export_ri_cell(ctx, &ui, "edited.html") else {
        ctx.expect(
            false,
            "unsolved-sheet",
            "with Auto-Solve off the export never got its RI range",
        );
        return;
    };
    ctx.expect(
        !ui.global::<RiFieldModel>().get_export_waiting(),
        "wait-closed",
        "the export still waits after writing its sheet",
    );
    let Some(saved) = save_as(ctx, "edited.psdd") else {
        return;
    };
    let expected = independent_range(&saved);
    if !ctx.expect(
        matches!(expected, IndependentRange::Text(_)),
        "independent-range",
        format!("the saved square must give a measured RI range, got {expected:?}"),
    ) {
        return;
    }
    ctx.expect(
        cell_shows(&edited, &expected),
        "sheet-range-is-its-own",
        format!("the sheet reads {edited:?}, the saved design traces {expected:?}"),
    );
    ctx.expect(
        first != edited,
        "control-ranges-differ",
        format!("the edit left the printed range at {first:?}, the check cannot tell them apart"),
    );
    export_during_the_debounce(ctx, &ui);
}

/// The same export with Auto-Solve on, started before the debounce of the edit has passed.
fn export_during_the_debounce(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    ui.global::<EditorModel>()
        .set_auto_solve_budget_ms(60_000);
    // No pump: the export has to start before the debounce of this edit has passed.
    if set_pavilion_angle(ctx, ui, 47.0).is_none() {
        return;
    }
    let Some(cell) = export_ri_cell(ctx, ui, "debounce.html") else {
        ctx.expect(
            false,
            "debounce-sheet",
            "the export during the debounce wrote nothing",
        );
        return;
    };
    let Some(saved) = save_as(ctx, "debounce.psdd") else {
        return;
    };
    let expected = independent_range(&saved);
    ctx.expect(
        matches!(expected, IndependentRange::Text(_)) && cell_shows(&cell, &expected),
        "debounce-range-is-its-own",
        format!("the sheet reads {cell:?}, the saved design traces {expected:?}"),
    );
}

/// Starts the export and holds its trace until the caller lets it land.
fn hold_sheet_trace(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<harness_support::DeliveryHold> {
    let hold = harness_support::SHEET_TRACES.hold_next();
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_export_cutting_sheet();
    if ctx.wait_for("the sheet's trace is held", WORKER, || hold.parked() == 1) {
        Some(hold)
    } else {
        ctx.expect(false, "ri-sheet-trace-stage", format!(
            "trace request {:?}, parked {}, {}; messages {:?}",
            hold.request(), hold.parked(), fixture::stages(ui), harness_support::messages_since(mark),
        ));
        None
    }
}

/// Releases the held trace and reports whether its answer found its request still waiting.
fn release_sheet_trace(ctx: &mut Ctx<'_>, hold: &harness_support::DeliveryHold) -> Vec<bool> {
    hold.release();
    ctx.wait_for("the held trace arrives", WORKER, || hold.kept().len() == 1);
    pump(100);
    hold.kept()
}

/// Cancel, a refused trace thread, a newer export and "Export Without
/// Range" each settle their request once: at most one sheet, the wait closed, a late trace
/// without effect. Fails when a late trace settles another or a settled request.
fn sheet_exports_settle_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_ri_square(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let field = ui.global::<RiFieldModel>();
    field.invoke_source_chosen(SOURCE_ESTIMATE);
    editor.set_auto_solve_budget_ms(0);
    if set_pavilion_angle(ctx, &ui, 46.0).is_none() {
        return;
    }
    pump(100);

    cancelled_three_ways(ctx, &ui);

    // The refused export asks no picker.
    let cancelled = ctx.scratch_file("refused.html");
    harness_support::queue_picker_path(cancelled.clone());
    let picker_before = harness_support::pending_picker_answers();
    let fault = harness_support::refuse_next_thread("sheet-ri-range");
    let mark = harness_support::message_mark();
    editor.invoke_export_cutting_sheet();
    let text = "The cutting sheet was not written: the RI range of this design could not be traced. \
                Export it again, or export without the range.";
    let said = ctx.wait_for("the refused trace is reported", WORKER, || {
        harness_support::message_after(mark, "warning", text)
            .is_some_and(|message| message.text == text && message.window == "MainWindow")
    });
    if said {
        ctx.expect_message(mark, "warning", text);
    }
    ctx.expect(
        said && fault.reached() && !field.get_export_waiting() && !cancelled.exists()
            && harness_support::pending_picker_answers() == picker_before,
        "refusal-settles-once",
        "a trace that did not start wrote a sheet or left the wait open",
    );
    harness_support::clear_picker_answers();

    let Some(trace) = hold_sheet_trace(ctx, &ui) else {
        return;
    };
    let newer = export_ri_cell(ctx, &ui, "newer.html");
    let late = release_sheet_trace(ctx, &trace);
    ctx.expect(
        newer.is_some_and(|cell| cell.contains("Pleochroma estimate"))
            && late == [false]
            && !field.get_export_waiting(),
        "replacement-settles-once",
        format!("the replaced export's trace: {late:?}"),
    );

    let skipped = answered_wait(ctx, &ui, "skipped.html", true, |ctx| {
        answer_by_button(ctx, "Export Without Range", "RiFieldModel.skip_export_wait")
    });
    if let Some(skipped) = skipped {
        ctx.expect(
            ri_cell(&skipped).is_some_and(|cell| !cell.contains("Pleochroma estimate")),
            "skip-settles-once",
            "Export Without Range wrote a sheet with the range, or none",
        );
    }
}

/// The preview of the estimate of a design that is not solved.
const PREVIEW_NOT_SOLVED: &str = "Pleochroma estimate (shown once the design is solved)";
/// The preview of the estimate while it is traced.
const PREVIEW_COMPUTING: &str = "Pleochroma estimate (computing...)";
/// What the RI chart says of a design that is not solved.
const CHART_NOT_SOLVED: &str =
    "The design is not solved yet. Its RI range is shown here once it is.";

/// Picks the estimate, picks Off and the estimate again; each time the preview has to show the
/// traced range.
fn pick_the_estimate_twice(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let field = ui.global::<RiFieldModel>();
    let shown = || field.get_preview().contains("(Pleochroma estimate; ");
    field.invoke_source_chosen(SOURCE_ESTIMATE);
    if !ctx.wait_for("the preview shows the estimate", WORKER, shown) {
        return false;
    }
    field.invoke_source_chosen(0);
    pump(100);
    field.invoke_source_chosen(SOURCE_ESTIMATE);
    ctx.wait_for("the preview shows the estimate again", WORKER, shown)
}

/// The wired window: solve, trace, preview and chart follow the "RI range" row and an edit that
/// is not solved.
fn estimate_follows_the_row(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_ri_square(ctx) else {
        return;
    };
    let mark = harness_support::message_mark();
    if !ctx.wait_for("the range is traced", WORKER, || {
        ui.global::<RiRangeModel>().get_chip_state() == 2
    }) || !pick_the_estimate_twice(ctx, &ui) {
        ctx.expect(false, "ri-estimate-stage", format!(
            "{}; messages {:?}", fixture::stages(&ui), harness_support::messages_since(mark),
        ));
        return;
    }
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    if !ctx.wait_for("the chart draws the range", WORKER, || chart.get_ready()) {
        ctx.expect(false, "ri-chart-stage", fixture::stages(&ui));
        return;
    }
    chart.set_open(false);
    estimate_follows_an_unsolved_edit(ctx, &ui);
}

/// With Auto-Solve off, an edit leaves the preview and the chart on "not solved" until Solve.
fn estimate_follows_an_unsolved_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let field = ui.global::<RiFieldModel>();
    let chart = ui.global::<RiChartModel>();
    editor.set_auto_solve_budget_ms(0);
    if set_pavilion_angle(ctx, ui, 47.0).is_none() {
        return;
    }
    pump(100);
    ctx.expect(
        field.get_preview() == PREVIEW_NOT_SOLVED,
        "preview-not-solved",
        format!("the preview reads {:?}", field.get_preview()),
    );
    chart.invoke_open_chart();
    pump(100);
    ctx.expect(
        chart.get_message() == CHART_NOT_SOLVED && !chart.get_computing(),
        "chart-not-solved",
        format!("the chart reads {:?}", chart.get_message()),
    );

    editor.invoke_solve();
    let preview_ready = ctx.wait_for("the preview follows the solve", WORKER, || {
        let preview = field.get_preview();
        preview != PREVIEW_NOT_SOLVED && preview != PREVIEW_COMPUTING
    });
    let chart_ready = ctx.wait_for("the chart follows the solve", WORKER, || {
        chart.get_ready()
            || chart
                .get_message()
                .starts_with("No RI range can be traced")
    });
    if !(preview_ready && chart_ready) {
        ctx.expect(false, "ri-edited-estimate-stage", fixture::stages(ui));
    }
    let preview = field.get_preview();
    ctx.expect(
        preview.contains("(Pleochroma estimate; ")
            || preview == "Pleochroma estimate (no range found)",
        "preview-follows-solve",
        format!("the preview reads {preview:?}"),
    );
    ctx.expect(
        chart.get_message() != CHART_NOT_SOLVED,
        "chart-follows-solve",
        "the chart still says the design is not solved",
    );
}

