//! Scenarios: each side of a comparison shows its own solve.
//!
//! - Compare to Baseline and Edit as Text's "Saved File on Disk" show the saved design's depths on
//!   the saved side and the edited design's on the other;
//! - a Deep Solve report held back while the tiers are reordered cannot be pinned; a current one
//!   pins exactly the tier and depth it shows.
//!
//! The expected depths come from `Design::solve` of copies of the two designs, never from the
//! editor's cache.

use super::{
    Scenario,
    design_helpers::{allow_deep_solve, wait_until_solved},
    existing_install,
    files::save_as,
    editor::solved_template, meet_pick::prepare_tier,
};
use crate::support::{Ctx, app::pump};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut::{
    EditorModel, MainWindow, RawTextModel, RetargetModel, harness_effects::DeepSolveEnd,
    harness_support,
};
use pleochroma_cut_core::Design;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "comparisons_show_the_saved_and_the_edited_depths",
            seed: existing_install,
            run: comparisons_show_the_saved_and_the_edited_depths,
        },
        Scenario {
            name: "pin_after_a_reorder_is_refused_then_pins_the_shown_depth",
            seed: existing_install,
            run: pin_after_a_reorder_is_refused_then_pins_the_shown_depth,
        },
        Scenario {
            name: "a_cancelled_second_run_gives_the_first_result_back",
            seed: existing_install,
            run: a_cancelled_second_run_gives_the_first_result_back,
        },
        Scenario {
            name: "a_finished_deep_solve_is_told_on_the_strip",
            seed: existing_install,
            run: a_finished_deep_solve_is_told_on_the_strip,
        },
    ]
}

/// A refused run: the strip shows its verdict, and after an edit no longer.
fn a_finished_deep_solve_is_told_on_the_strip(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !allow_deep_solve(ctx, &ui, "Crown Main", "Girdle, Upper Girdle") {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_solve();
    if !wait_until_solved(ctx) {
        return;
    }
    editor.invoke_deep_solve();
    if !ctx.wait_for("the verdict lands", Duration::from_secs(120), || {
        !editor.get_deep_solve_running() && editor.get_deep_solve_end_is_current()
    }) {
        return;
    }
    pump(200);
    let verdict = editor.get_deep_solve_status().to_string();
    ctx.expect(
        editor.get_deep_solve_status_is_problem(),
        "run-refused",
        format!("a Vol/W³ of 1.30 was not refused: {verdict}"),
    );
    let shows = |ctx: &Ctx<'_>| ctx.app.main_view().labels().contains(&verdict);
    let told = shows(&*ctx);
    ctx.expect(told, "verdict-on-the-strip", "the strip does not show the verdict");

    let dump = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, 1.0);
    ctx.wait_for("the edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump
    });
    pump(200);
    let still_told = shows(&*ctx);
    ctx.expect(
        !still_told,
        "verdict-leaves-with-the-edit",
        "the strip still shows the verdict after an edit",
    );
    ctx.check_health("Deep Solve verdict on the strip");
}

/// A second Deep Solve is cancelled: the table of the first run is empty while it goes and back
/// after the Cancel, not marked stale, and Pin writes its depth.
fn a_cancelled_second_run_gives_the_first_result_back(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !allow_deep_solve(ctx, &ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return;
    }
    let editor = ui.global::<EditorModel>();
    if !wait_until_solved(ctx) {
        return;
    }
    let Some((_, plain)) = solved_live(ctx) else {
        return;
    };
    let verified = plain[0].mast * 1.05;
    let fault = harness_support::set_next_deep_solve_mast(0, verified);
    editor.invoke_deep_solve();
    if !ctx.wait_for("the first report lands", Duration::from_secs(120), || {
        !editor.get_deep_solve_running() && deep_row(&editor, "#1").is_some()
    }) {
        return;
    }
    let noted = deep_row(&editor, "#1");
    let expected = (format!("{:.4}", plain[0].mast), format!("{verified:.4}"));
    if !ctx.expect(
        fault.reached()
            && noted.as_ref() == Some(&expected)
            && editor.get_deep_solve_end_is_current()
            && harness_support::last_deep_solve_end() == Some(DeepSolveEnd::Finished),
        "first-report-current",
        format!("row #1 shows {noted:?}, expected {expected:?}"),
    ) {
        return;
    }
    drop(fault);

    let gate = harness_support::DEEP_SOLVE_WORKERS.block();
    editor.invoke_deep_solve();
    if !ctx.wait_for("the second run is held", Duration::from_secs(30), || {
        gate.waiting() == 1
    }) {
        return;
    }
    ctx.expect(
        editor.get_deep_solve_tier_rows().row_count() == 0,
        "rows-while-running",
        "the table of the older run stayed while a run goes",
    );
    editor.invoke_deep_solve_cancel();
    gate.release();
    pump(200);
    ctx.expect(
        deep_row(&editor, "#1") == noted && !editor.get_deep_solve_stale(),
        "first-result-back",
        format!("row #1 shows {:?}, noted {noted:?}", deep_row(&editor, "#1")),
    );
    editor.invoke_pin_verified_mast("#1".into());
    pump(200);
    let constraint = harness_support::editor_design().map(|design| design.tiers[0].constraint.clone());
    ctx.expect(
        constraint == Some(MeetConstraint::ScaleReference(verified)),
        "pinned-after-cancel",
        format!("tier 1 holds {constraint:?}"),
    );
    ctx.check_health("cancelled second Deep Solve");
}

/// The live design and its own solve, as a fresh computation.
fn solved_live(ctx: &mut Ctx<'_>) -> Option<(Design, Vec<SolvedTier>)> {
    let design = harness_support::editor_design();
    let solved = design.as_ref().and_then(|design| design.solve().ok());
    ctx.expect(
        solved.is_some(),
        "independent-solve",
        "the live design could not be solved independently",
    );
    design.zip(solved)
}

/// The `(angle, depth)` magnitudes of the `.asc` tier records among the comparison rows of
/// `kind` (1: only in the box, 2: only in the other text).
fn tier_records(raw: &RawTextModel<'_>, kind: i32) -> Vec<(f64, f64)> {
    let rows = raw.get_diff_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .filter(|row| row.kind == kind)
        .filter_map(|row| {
            let mut words = row.text.split_whitespace();
            if words.next() != Some("a") {
                return None;
            }
            let angle: f64 = words.next()?.parse().ok()?;
            let mast: f64 = words.next()?.parse().ok()?;
            Some((angle.abs(), mast.abs()))
        })
        .collect()
}

/// Whether `records` hold the tier at `angle` with depth `mast`.
fn holds(records: &[(f64, f64)], angle: f64, mast: f64) -> bool {
    records
        .iter()
        .any(|&(a, m)| (a - angle.abs()).abs() < 1e-6 && (m - mast.abs()).abs() < 1e-6)
}

/// After an edit that keeps the tier count and moves depths, both
/// comparisons show each side's own depths. Fails when the saved or Baseline side is answered
/// with the edited design's solve (the mast column then reads no difference, and the saved file's
/// records carry the edited depths).
fn comparisons_show_the_saved_and_the_edited_depths(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    // The template pins every depth; one meet tier makes an angle edit move a depth.
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    if save_as(ctx, "compare_sides.psdd").is_none() {
        return;
    }
    let editor = ui.global::<EditorModel>();
    if !wait_until_solved(ctx) {
        return;
    }
    let Some((saved, saved_masts)) = solved_live(ctx) else {
        return;
    };
    editor.invoke_snapshot_design();
    pump(200);
    let dump = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, 1.0);
    ctx.wait_for("the edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump
    });
    if !wait_until_solved(ctx) {
        return;
    }
    let Some((edited, edited_masts)) = solved_live(ctx) else {
        return;
    };
    let moved: Vec<usize> = (0..saved.tiers.len().min(edited.tiers.len()))
        .filter(|&i| (edited_masts[i].mast - saved_masts[i].mast).abs() > 1e-3)
        .collect();
    if !ctx.expect(
        saved.tiers.len() == edited.tiers.len() && !moved.is_empty(),
        "fixture-discriminates",
        "the edit moved no depth, so the two sides cannot be told apart",
    ) {
        return;
    }
    baseline_column(ctx, &ui, &moved, &saved_masts, &edited_masts);
    saved_file_records(
        ctx,
        &ui,
        &moved,
        (&saved, &saved_masts),
        (&edited, &edited_masts),
    );
    ctx.check_health("comparisons after an edit");
}

/// The Baseline comparison's mast column, tier by tier.
fn baseline_column(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    moved: &[usize],
    saved: &[SolvedTier],
    edited: &[SolvedTier],
) {
    let retarget = ui.global::<RetargetModel>();
    ui.global::<EditorModel>().invoke_compare_to_snapshot();
    ctx.wait_for("the comparison opens", Duration::from_secs(30), || {
        retarget.get_compare_open()
    });
    let rows = retarget.get_compare_rows();
    for &tier in moved {
        let shown = (0..rows.row_count())
            .filter_map(|i| rows.row_data(i))
            .find(|row| {
                usize::try_from(row.tier_index) == Ok(tier) && !row.place.starts_with("Concave")
            })
            .map(|row| row.mast_change.to_string());
        let expected = format!("{:+.4}", edited[tier].mast - saved[tier].mast);
        ctx.expect(
            shown.as_deref() == Some(expected.as_str()),
            "baseline-mast-column",
            format!("tier {tier}: column {shown:?}, expected {expected}"),
        );
    }
    retarget.invoke_compare_close();
}

/// Edit as Text against the saved file: the depths of the records on each side.
fn saved_file_records(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    moved: &[usize],
    saved: (&Design, &[SolvedTier]),
    edited: (&Design, &[SolvedTier]),
) {
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    if !ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    ) {
        return;
    }
    raw.invoke_compare(0);
    ctx.wait_for(
        "the saved file is compared",
        Duration::from_secs(30),
        || raw.get_compare_open() && !raw.get_compare_busy() && raw.get_diff_rows().row_count() > 0,
    );
    let in_box = tier_records(&raw, 1);
    let in_file = tier_records(&raw, 2);
    for &tier in moved {
        let (saved_angle, saved_mast) = (saved.0.tiers[tier].angle_deg, saved.1[tier].mast);
        let (angle, mast) = (edited.0.tiers[tier].angle_deg, edited.1[tier].mast);
        ctx.expect(
            holds(&in_file, saved_angle, saved_mast) && holds(&in_box, angle, mast),
            "saved-file-depths",
            format!(
                "tier {tier}: saved ({saved_angle}, {saved_mast}) in {in_file:?}, \
                 edited ({angle}, {mast}) in {in_box:?}"
            ),
        );
    }
    raw.invoke_close();
}

/// The Deep Solve table's row for `number`, as `(before, after)` texts.
fn deep_row(editor: &EditorModel<'_>, number: &str) -> Option<(String, String)> {
    let rows = editor.get_deep_solve_tier_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| row.tier_number.as_str() == number)
        .map(|row| (row.before_mast.to_string(), row.after_mast.to_string()))
}

/// A Deep Solve report is held while two tiers swap places, then
/// delivered. It shows the pair it was computed for, and Pin refuses it and changes nothing (fails
/// when Pin no longer checks the report's design generation). A new run's row shows the pair of
/// the reordered design, and Pin writes exactly that depth to that tier and nothing else.
fn pin_after_a_reorder_is_refused_then_pins_the_shown_depth(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // A crown tier, so that swapping rows 2 and 3 below leaves the meet's neighbors before it.
    if !allow_deep_solve(ctx, &ui, "Crown Main", "Girdle, Upper Girdle") {
        return;
    }
    let Some((_, plain)) = solved_live(ctx) else {
        return;
    };
    let verified = plain[0].mast * 1.05;
    let landing = harness_support::DEEP_SOLVE_LANDINGS.hold_next();
    let _fault = harness_support::set_next_deep_solve_mast(0, verified);
    editor.invoke_deep_solve();
    if !ctx.wait_for("the report waits", Duration::from_secs(120), || {
        landing.parked() == 1
    }) {
        return;
    }
    let dump = harness_support::editor_design_dump();
    editor.invoke_move_tier(1, 1);
    ctx.wait_for("the reorder applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump() != dump
    });
    let reordered = harness_support::editor_design_dump();
    let revision = harness_support::design_revision();
    landing.release();
    ctx.wait_for("the held report lands", Duration::from_secs(30), || {
        landing.kept() == [true]
    });
    let shown = deep_row(&editor, "#1");
    let expected = (format!("{:.4}", plain[0].mast), format!("{verified:.4}"));
    ctx.expect(
        shown.as_ref() == Some(&expected) && editor.get_deep_solve_stale(),
        "held-report-shown",
        format!("row #1 shows {shown:?}, expected {expected:?} marked stale"),
    );
    let mark = harness_support::message_mark();
    editor.invoke_pin_verified_mast("#1".into());
    pump(200);
    ctx.expect(
        harness_support::editor_design_dump() == reordered
            && harness_support::design_revision() == revision,
        "stale-pin-refused",
        "the refused pin changed the design",
    );
    ctx.expect_message(
        mark,
        "warning",
        "The design or verification targets changed. Run Deep Solve again.",
    );
    pin_a_current_report(ctx, &ui);
}

/// The control of the scenario above: a run on the design as it is now can be pinned.
fn pin_a_current_report(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    if !wait_until_solved(ctx) {
        return;
    }
    let Some((design, plain)) = solved_live(ctx) else {
        return;
    };
    let verified = plain[0].mast * 1.05;
    let _fault = harness_support::set_next_deep_solve_mast(0, verified);
    editor.invoke_deep_solve();
    ctx.wait_for("the new report lands", Duration::from_secs(120), || {
        !editor.get_deep_solve_running() && deep_row(&editor, "#1").is_some()
    });
    let noted = harness_support::last_deep_solve_end();
    ctx.expect(
        noted == Some(DeepSolveEnd::Finished),
        "noted-end",
        format!("the noted end of the run is {noted:?}"),
    );
    let shown = deep_row(&editor, "#1");
    let expected = (format!("{:.4}", plain[0].mast), format!("{verified:.4}"));
    ctx.expect(
        shown.as_ref() == Some(&expected),
        "current-report-shown",
        format!("row #1 shows {shown:?}, expected {expected:?}"),
    );
    let revision = harness_support::design_revision();
    editor.invoke_pin_verified_mast("#1".into());
    pump(200);
    let Some(pinned) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "the editor has no live design");
        return;
    };
    ctx.expect(
        pinned.tiers[0].constraint == MeetConstraint::ScaleReference(verified),
        "pinned-depth",
        format!("tier 1 holds {:?}", pinned.tiers[0].constraint),
    );
    ctx.expect(
        pinned.tiers[1..] == design.tiers[1..] && pinned.tier_ids == design.tier_ids,
        "other-tiers-untouched",
        "the pin changed another tier or the order",
    );
    ctx.expect(
        harness_support::design_revision() == revision.map(|(epoch, edit)| (epoch, edit + 1)),
        "one-history-step",
        "the pin did not make exactly one edit",
    );
    ctx.expect(
        !editor.get_deep_solve_stale(),
        "pin-keeps-the-rows",
        "the rows of the run read as out of date after its own pin",
    );
    ctx.check_health("Deep Solve pin");
}
