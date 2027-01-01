//! Scenarios: "Use These Angles" edits the pair the shown cells were swept for, whatever the
//! tier combos show by then, and is off once the tiers were reordered while a refinement ran;
//! the dialog follows Undo and closes for another design.

use super::nudge_first_tier;
use crate::scenarios::editor::{Card, signed_angles, template_design};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
    fixtures::template_designs,
};
use pleochroma_cut::{
    EditorModel, MainWindow, SweepModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::sweep::DESIGN_MOVED_ON;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long one four-pair or refined sweep may take.
const SWEEP_WAIT: Duration = Duration::from_secs(180);
/// The default range of a tier reaches this many degrees either side of its angle.
const HALF_RANGE_DEG: f64 = 2.0;

/// The positions whose angle differs between `before` and `after`.
fn changed(before: &[f64], after: &[f64]) -> Vec<usize> {
    (0..before.len().min(after.len()))
        .filter(|&at| (before[at] - after[at]).abs() > 1e-9)
        .collect()
}

/// Clicks the quarters of the heat map until a usable pair is selected.
fn select_usable(sweep: &SweepModel<'_>) -> bool {
    [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8)]
        .into_iter()
        .any(|(x, y)| {
            sweep.invoke_heat_pointer(x, y, 1);
            pump(100);
            sweep.get_cells_usable()
        })
}

/// Waits for the running Two Tiers sweep to deliver its cells.
fn swept(sweep: &SweepModel<'_>) -> bool {
    wait_until(SWEEP_WAIT, || {
        sweep.get_has_results_2d() && !sweep.get_running()
    })
}

/// The middle of the default range that starts at the text of a "From" field.
fn range_middle(from: &str) -> Option<f64> {
    from.trim()
        .parse::<f64>()
        .ok()
        .map(|from| from + HALF_RANGE_DEG)
}

/// Opens the dialog in Two Tiers, narrows both ranges to two angles each and runs the sweep;
/// `false` when the narrowed form cannot run or the sweep does not finish.
fn run_small_sweep(ui: &MainWindow) -> bool {
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    // The dialog opens on the Pavilion Main and the Upper Girdle, both at 41 degrees, which the
    // checks below cannot tell apart: the down tier is the Crown Main.
    let Some(crown_main) = sweep
        .get_tier_names()
        .iter()
        .position(|entry| entry.contains("Crown Main"))
    else {
        return false;
    };
    sweep.set_tier_b_index(i32::try_from(crown_main).unwrap_or(0));
    sweep.invoke_tier_b_changed();
    pump(100);
    let (Some(across), Some(down)) = (
        range_middle(&sweep.get_from_text()),
        range_middle(&sweep.get_from_b_text()),
    ) else {
        return false;
    };
    for (from, set_to) in [
        (across - HALF_RANGE_DEG, true),
        (down - HALF_RANGE_DEG, false),
    ] {
        let to = format!("{:.2}", from + 1.0).into();
        if set_to {
            sweep.set_to_text(to);
            sweep.set_step_text("1".into());
        } else {
            sweep.set_to_b_text(to);
            sweep.set_step_b_text("1".into());
        }
    }
    sweep.invoke_form_changed_2d();
    pump(100);
    if !sweep.get_form_ok_2d() {
        return false;
    }
    sweep.invoke_run_2d();
    swept(&sweep)
}

/// The tier position the combo entry `choice` names: each entry starts with the tier's row
/// number (`3. Crown Main (34.50°)`).
fn tier_of_entry(sweep: &SweepModel<'_>, choice: i32) -> Option<usize> {
    let entry = sweep
        .get_tier_names()
        .row_data(usize::try_from(choice).ok()?)?;
    let number: usize = entry.split_once('.')?.0.parse().ok()?;
    number.checked_sub(1)
}

/// Waits for the new design's first solve, runs the four-pair sweep and checks that it gave a
/// usable pair of two tiers that can be told apart. Returns the angles before the sweep and the
/// two swept tiers; `None` ends the scenario.
fn run_captured_pair(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(Vec<f64>, [usize; 2])> {
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    let sweep = ui.global::<SweepModel>();
    let start = signed_angles();
    if !ctx.expect(
        run_small_sweep(ui),
        "sweep-captured-pair",
        "the four-pair sweep did not run",
    ) {
        return None;
    }
    let (Some(tier_a), Some(tier_b)) = (
        tier_of_entry(&sweep, sweep.get_tier_index()),
        tier_of_entry(&sweep, sweep.get_tier_b_index()),
    ) else {
        ctx.expect(
            false,
            "sweep-captured-pair",
            "the combos' entries name no tier",
        );
        return None;
    };
    ctx.expect(
        tier_a != tier_b
            && (start[tier_a].abs() - start[tier_b].abs()).abs() > HALF_RANGE_DEG + 1.0,
        "sweep-captured-pair",
        "the two swept angles are too close to tell the tiers apart",
    );
    if !ctx.expect(
        select_usable(&sweep),
        "sweep-captured-pair",
        "no usable pair in the four-pair sweep",
    ) {
        return None;
    }
    Some((start, [tier_a, tier_b]))
}

/// Refines, swaps the tier combos while it runs, and checks that Use then edits the swept `pair`
/// within the refined range. Returns the angles after the edit; `None` ends the scenario.
fn use_after_swapped_combos(
    ctx: &mut Ctx<'_>,
    sweep: &SweepModel<'_>,
    start: &[f64],
    pair: [usize; 2],
) -> Option<Vec<f64>> {
    // Refine, and swap the combos while it runs.
    let (combo_a, combo_b) = (sweep.get_tier_index(), sweep.get_tier_b_index());
    sweep.invoke_refine();
    let running = sweep.get_running();
    sweep.set_tier_index(combo_b);
    sweep.set_tier_b_index(combo_a);
    sweep.invoke_tier_a_changed();
    sweep.invoke_tier_b_changed();
    sweep.invoke_use_cells();
    ctx.expect(
        running && signed_angles() == start,
        "sweep-captured-pair",
        "Use changed the design while the refinement ran",
    );
    if !ctx.expect(
        swept(sweep) && select_usable(sweep),
        "sweep-captured-pair",
        "the refined sweep gave no usable pair",
    ) {
        return None;
    }
    sweep.invoke_use_cells();
    pump(300);
    let used = signed_angles();
    let mut wanted = pair;
    wanted.sort_unstable();
    let edited = changed(start, &used);
    ctx.expect(
        !edited.is_empty()
            && edited.iter().all(|at| wanted.contains(at))
            && wanted
                .iter()
                // Both ranges ran from 2 to 1 below the tier's angle, and the refined grid
                // reaches one coarse step (1) past them: an angle meant for the other tier
                // falls outside.
                .all(|&at| {
                    let change = used[at].abs() - start[at].abs();
                    (-(HALF_RANGE_DEG + 1.0) - 1e-6..=1e-6).contains(&change)
                }),
        "sweep-captured-pair",
        format!(
            "Use with swapped combos changed tiers {edited:?}; the swept pair is {wanted:?} \
             (angles {start:?} then {used:?})"
        ),
    );
    Some(used)
}

/// Refines again and moves `tier_a` while it runs: the cells that arrive are marked as old, Use
/// is off and changes nothing. `tiers` is the number of tiers. Closes the dialog and checks the
/// app's health.
fn refuse_after_reorder(ctx: &mut Ctx<'_>, ui: &MainWindow, tier_a: usize, tiers: usize) {
    let (editor, sweep) = (ui.global::<EditorModel>(), ui.global::<SweepModel>());
    // Refine again and reorder the tiers while it runs: Use is off and changes nothing.
    if !ctx.expect(
        select_usable(&sweep),
        "sweep-reordered",
        "no further usable pair to refine around",
    ) {
        return;
    }
    sweep.invoke_refine();
    let generation = harness_support::editor_generation();
    let direction = if tier_a + 1 < tiers { 1 } else { -1 };
    editor.invoke_move_tier(i32::try_from(tier_a).unwrap_or(0), direction);
    pump(100);
    let reordered = signed_angles();
    ctx.expect(
        harness_support::editor_generation() != generation,
        "sweep-reordered",
        "the tier did not move while the refinement ran",
    );
    if swept(&sweep) {
        sweep.invoke_heat_pointer(0.2, 0.2, 1);
        pump(100);
        ctx.expect(
            sweep.get_stale_text_2d().starts_with(DESIGN_MOVED_ON) && !sweep.get_cells_usable(),
            "sweep-reordered",
            format!(
                "the cells after a reorder are not marked old: {:?}",
                sweep.get_stale_text_2d()
            ),
        );
        let mark = harness_support::message_mark();
        sweep.invoke_use_cells();
        pump(300);
        expect_sweep_message(ctx, mark, "error", DESIGN_MOVED_ON);
        ctx.expect(
            signed_angles() == reordered,
            "sweep-reordered",
            "Use after a reorder edited the design",
        );
    } else {
        ctx.expect(
            false,
            "sweep-reordered",
            "the refinement did not finish",
        );
    }
    ctx.press("Escape");
    pump(200);
    ctx.check_health("Angle Sweep Use after swapped combos and a reorder");
}

/// The position of the tier called `name` in the live design.
fn position_of(name: &str) -> Option<usize> {
    let design = harness_support::editor_design()?;
    (0..design.tiers.len())
        .find(|&at| pleochroma_editor::retarget::plan::tier_display_name(&design, at) == name)
}

/// Moves the Pavilion Main, opens the dialog on it, undoes, runs and uses a row: the run and
/// the edit are still the Pavilion Main's. `false` ends the scenario.
fn use_after_undo(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let (editor, sweep) = (ui.global::<EditorModel>(), ui.global::<SweepModel>());
    let Some(position) = position_of("Pavilion Main") else {
        ctx.expect(false, "sweep-undo", "the template has no Pavilion Main");
        return false;
    };
    editor.invoke_move_tier(i32::try_from(position).unwrap_or(0), -1);
    pump(300);
    sweep.invoke_open_dialog();
    pump(300);
    let Some(entry) = sweep
        .get_tier_names()
        .iter()
        .position(|entry| entry.contains("Pavilion Main"))
    else {
        ctx.expect(false, "sweep-undo", "the dialog does not list the Pavilion Main");
        return false;
    };
    sweep.set_tier_index(i32::try_from(entry).unwrap_or(0));
    sweep.invoke_tier_changed();
    sweep.set_from_text("39".into());
    sweep.set_to_text("40".into());
    sweep.set_step_text("1".into());
    sweep.invoke_form_changed();
    editor.invoke_undo();
    pump(300);
    sweep.invoke_run();
    ctx.expect(
        wait_until(SWEEP_WAIT, || {
            sweep.get_has_results() && !sweep.get_running()
        }),
        "sweep-undo",
        "the sweep did not finish",
    );
    ctx.expect(
        sweep.get_result_title().contains("Pavilion Main"),
        "sweep-undo",
        format!("the sweep ran for {:?}", sweep.get_result_title()),
    );
    let before = signed_angles();
    let rows = i32::try_from(sweep.get_rows().row_count()).unwrap_or(0);
    let usable = (0..rows).any(|row| {
        sweep.invoke_select_row(row);
        sweep.get_selected_usable()
    });
    sweep.invoke_use_selected();
    pump(300);
    let now_at = position_of("Pavilion Main").into_iter().collect::<Vec<_>>();
    ctx.expect(
        usable && changed(&before, &signed_angles()) == now_at,
        "sweep-undo",
        format!("Use changed {:?}", changed(&before, &signed_angles())),
    )
}

/// Undo moves a tier back under an open dialog: the sweep still runs for the chosen tier, old
/// results say so until undone, and a new design closes the dialog.
pub(super) fn the_sweep_dialog_follows_undo(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (editor, sweep) = (ui.global::<EditorModel>(), ui.global::<SweepModel>());
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    if !use_after_undo(ctx, &ui) {
        return;
    }
    ctx.expect(
        nudge_first_tier(&ui),
        "sweep-undo",
        "the nudge did not change the design",
    );
    pump(300);
    ctx.expect(
        !sweep.get_stale_text().is_empty(),
        "sweep-undo",
        "old rows are not marked",
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        sweep.get_stale_text().is_empty(),
        "sweep-undo",
        "rows stay marked after Undo",
    );
    if let Err(why) = open_design_over_sweep(ctx, &ui) {
        ctx.expect(false, "sweep-undo-replacement", why);
    }
    ctx.check_health("Angle Sweep following Undo");
}

/// Verifies one exact message for this action before acknowledging it.
fn expect_sweep_message(ctx: &mut Ctx<'_>, mark: usize, kind: &str, text: &str) -> bool {
    if !ctx.wait_for("the sweep action is reported", Duration::from_secs(10), || {
        harness_support::messages_since(mark).iter().any(|message| message.text == text)
    }) {
        return false;
    }
    let messages = harness_support::messages_since(mark);
    let matching: Vec<_> = messages.iter().filter(|message| message.text == text).collect();
    ctx.expect(
        matches!(matching.as_slice(), [only] if only.kind == kind && only.window == "MainWindow"),
        "sweep-message",
        format!("Expected one {kind} in the main window saying {text:?}. Saw {messages:?}"),
    ) && ctx.expect_message(mark, kind, text)
}

fn open_design_over_sweep(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Result<(), String> {
    let designs = template_designs();
    let fixture = designs.get(1).ok_or("the second replacement template is absent")?;
    let file_name = "sweep-replacement.asc";
    let path = ctx.scratch_file(file_name);
    std::fs::write(&path, &fixture.asc).map_err(|why| why.to_string())?;
    let before = signed_angles();
    let editor = ui.global::<EditorModel>();
    let sweep = ui.global::<SweepModel>();
    if !editor.get_is_dirty() || !sweep.get_dialog_open() {
        return Err("Open must start with an unsaved design and the sweep still open".into());
    }
    let mark = harness_support::message_mark();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(path);
    // The sweep covers the command bar. Exercise the Open callback through its own
    // Unsaved Changes question, which is mounted above Sweep.
    editor.invoke_open_native();
    if !ctx.wait_for("Open asks about the unsaved design", Duration::from_secs(30), || {
        editor.get_unsaved_dialog_open()
    }) || !sweep.get_dialog_open() {
        return Err("the sweep did not stay open behind the Unsaved Changes question".into());
    }
    let discard = driving::press(
        ctx.app,
        Control::named("Discard").inside_component("ConfirmActionDialog"),
    )?;
    let replaced = ctx.wait_for("Discard opens the other design and closes the sweep", Duration::from_secs(30), || {
        !editor.get_unsaved_dialog_open() && !sweep.get_dialog_open()
            && editor.get_has_design() && !editor.get_is_dirty()
            && ui.get_loaded_design_name() == file_name && signed_angles() != before
    });
    discard.judge(replaced);
    if !replaced {
        return Err("opening the replacement did not close the sweep".into());
    }
    if expect_sweep_message(
        ctx, mark, "info", "The Angle Sweep was closed, because another design was opened.",
    ) {
        Ok(())
    } else {
        Err("the replacement did not report why the sweep closed".into())
    }
}

pub(super) fn dialogs_sweep_use_captured_pair(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some((start, pair)) = run_captured_pair(ctx, &ui) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some(used) = use_after_swapped_combos(ctx, &sweep, &start, pair) else {
        return;
    };
    refuse_after_reorder(ctx, &ui, pair[0], used.len());
}
