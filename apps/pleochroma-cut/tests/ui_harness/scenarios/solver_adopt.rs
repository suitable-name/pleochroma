//! Scenarios: Adopt when only the preview frame can complete the edit, and the solves an Adopt
//! launches.
//!
//! The design is a template with one meet tier pinned to a depth off its meet, its meet kept as
//! the imported one, written to a design file and opened. The expected depths come from
//! `Design::solve` of a copy with the meet restored.

use super::{
    Scenario, existing_install,
    meet_pick::prepare_tier,
    editor::solved_template, solver_robustness::solved_fields,
};
use crate::support::{Ctx, app::pump};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut::{EditorModel, MainWindow, SolverState, harness_support};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, Model};
use std::{fs, path::Path, time::Duration};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "adopt_completed_by_the_preview_frame_alone_starts_no_solve",
        seed: existing_install,
        run: adopt_completed_by_the_preview_frame_alone_starts_no_solve,
    }]
}

/// The design to open, the tier that has a meet to adopt, and what Adopt must produce.
struct Fixture {
    pinned: Design,
    tier: usize,
    adopted: Design,
    masts: Vec<SolvedTier>,
}

/// Pins the first meet tier of `base` 3 % short of its meet, and states the result of adopting it.
fn fixture(base: &Design) -> Option<Fixture> {
    let solved = base.solve().ok()?;
    let tier = base
        .tiers
        .iter()
        .position(|tier| !matches!(tier.constraint, MeetConstraint::ScaleReference(_)))?;
    let mut pinned = base.clone();
    for other in &mut pinned.tiers {
        other.imported_meet = None;
    }
    let meet = pinned.tiers[tier].constraint.clone();
    pinned.tiers[tier].imported_meet = Some(meet.clone());
    pinned.tiers[tier].constraint = MeetConstraint::ScaleReference(solved[tier].mast * 0.97);
    let mut adopted = pinned.clone();
    adopted.tiers[tier].constraint = meet;
    let masts = adopted.solve().ok()?;
    Some(Fixture {
        pinned,
        tier,
        adopted,
        masts,
    })
}

/// Opens the design file at `path`, discarding the open design's edits, and waits until its solve
/// is on screen.
fn open_design(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) -> bool {
    let editor = ui.global::<EditorModel>();
    let before = harness_support::design_revision().map(|(epoch, _)| epoch);
    harness_support::queue_picker_path(path.to_path_buf());
    editor.invoke_open_native();
    pump(200);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for("the pinned design opens", Duration::from_secs(30), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != before
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
            && harness_support::solved_masts_match_design()
    })
}

/// Every row as `(name, angle, indices)`.
fn row_identities(editor: &EditorModel<'_>) -> Vec<(String, String, String)> {
    let tiers = editor.get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .map(|row| {
            (
                row.name.to_string(),
                row.angle_full.to_string(),
                row.indices_full.to_string(),
            )
        })
        .collect()
}

/// Expects the live design and every row's depth to be the adopted ones.
fn expect_adopted(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>, wanted: &Fixture, step: &str) {
    let live = harness_support::editor_design();
    ctx.expect(
        live.as_ref().is_some_and(|live| {
            live.tiers.len() == wanted.adopted.tiers.len()
                && live.tier_ids == wanted.pinned.tier_ids
                && live.tiers.iter().zip(&wanted.adopted.tiers).all(|(a, b)| {
                    a.constraint == b.constraint
                        && a.angle_deg == b.angle_deg
                        && a.indices == b.indices
                        && a.name == b.name
                })
        }),
        "adopted-design",
        format!("{step}: the design is not the adopted one"),
    );
    let tiers = editor.get_tiers();
    for (i, solved) in wanted.masts.iter().enumerate() {
        let shown = tiers.row_data(i).map(|row| row.mast.to_string());
        ctx.expect(
            shown
                .as_deref()
                .and_then(|text| text.parse::<f64>().ok())
                .is_some_and(|mast| (mast - solved.mast).abs() < 2e-4),
            "adopted-depths",
            format!(
                "{step}: row {i} shows {shown:?}, expected {:.4}",
                solved.mast
            ),
        );
    }
}

/// With the auto-solve policy ineligible, a one-row Adopt is
/// completed by the preview frame alone. No solve is launched (fails when the Adopt notice asks
/// for one of its own), and every row and solved field is the one a dedicated Solve shows (fails
/// when the fallback keeps a value from before the edit, or leaves it blank). With the policy as
/// it is, Adopt All launches exactly one solve and none for its notice.
fn adopt_completed_by_the_preview_frame_alone_starts_no_solve(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // The template pins every depth; one tier has to meet for Adopt to have something to do.
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    ctx.wait_for(
        "the meet tier's depth is cached",
        Duration::from_secs(30),
        || !editor.get_solve_running() && harness_support::solved_masts_match_design(),
    );
    let Some(wanted) = harness_support::editor_design().as_ref().and_then(fixture) else {
        ctx.expect(false, "fixture", "the template has no meet tier to pin");
        return;
    };
    let path = ctx.scratch_file("adoptable.psdd");
    let written = design_to_string(&wanted.pinned, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| fs::write(&path, text).map_err(|error| error.to_string()));
    if !ctx.expect(
        written.is_ok(),
        "fixture-file",
        format!("the design file was not written: {written:?}"),
    ) || !open_design(ctx, &ui, &path)
    {
        return;
    }
    editor.set_auto_solve_budget_ms(60_000);
    let identities = row_identities(&editor);
    if !preview_only_adopt(ctx, &ui, &wanted) {
        return;
    }
    ctx.expect(
        row_identities(&editor) == identities,
        "rows-kept",
        "Adopt changed a row's name, angle or indices",
    );
    let fallback = solved_fields(&editor);
    let landed = harness_support::solve_generation();
    editor.invoke_solve();
    ctx.wait_for("the dedicated Solve lands", Duration::from_secs(30), || {
        harness_support::solve_generation() > landed
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
    });
    ctx.expect(
        solved_fields(&editor) == fallback,
        "fallback-fields",
        format!(
            "the preview frame showed {fallback:?}, a dedicated Solve {:?}",
            solved_fields(&editor)
        ),
    );
    if open_design(ctx, &ui, &path) {
        adopt_all_solves_once(ctx, &ui, &wanted);
    }
    ctx.check_health("Adopt completions");
}

/// Reads the Adopt message after `mark` that holds `part`. It is a warning when a meet lands
/// away from its pinned depth, so it must not be left for the health check.
fn read_notice(ctx: &mut Ctx<'_>, mark: usize, part: &str) {
    let logged = harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.text.contains(part));
    if let Some(logged) = logged {
        ctx.expect_message(mark, &logged.kind, &logged.text);
    }
}

/// Adopt on one row with the policy held ineligible.
fn preview_only_adopt(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &Fixture) -> bool {
    let editor = ui.global::<EditorModel>();
    let Ok(row) = i32::try_from(wanted.tier) else {
        return false;
    };
    let hold = harness_support::hold_auto_solve_off();
    let mark = harness_support::message_mark();
    let entries = harness_support::solve_entries();
    editor.invoke_adopt_meet(row);
    let landed = ctx.wait_for(
        "the preview frame completes",
        Duration::from_secs(30),
        || {
            Some(harness_support::preview_job_generation()) == harness_support::editor_generation()
                && editor.get_solve_state() == SolverState::Solved
                && harness_support::messages_since(mark)
                    .iter()
                    .any(|message| message.text.contains("pinned depth"))
        },
    );
    pump(400);
    ctx.expect(
        harness_support::solve_entries() == entries,
        "no-solve-launched",
        format!(
            "solves before {entries:?}, after {:?}",
            harness_support::solve_entries()
        ),
    );
    expect_adopted(ctx, &editor, wanted, "preview only");
    read_notice(ctx, mark, "pinned depth");
    drop(hold);
    landed
}

/// Adopt All under the ordinary policy.
fn adopt_all_solves_once(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &Fixture) {
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    let entries = harness_support::solve_entries();
    editor.invoke_adopt_all();
    ctx.wait_for("Adopt All is solved", Duration::from_secs(30), || {
        !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
            && harness_support::messages_since(mark)
                .iter()
                .any(|message| message.text.contains("Adopted 1 imported meet"))
    });
    pump(400);
    let after = harness_support::solve_entries();
    ctx.expect(
        after.background == entries.background + 1
            && after.write_time == entries.write_time,
        "one-solve",
        format!("solves before {entries:?}, after {after:?}"),
    );
    expect_adopted(ctx, &editor, wanted, "Adopt All");
    read_notice(ctx, mark, "Adopted 1 imported meet");
}
