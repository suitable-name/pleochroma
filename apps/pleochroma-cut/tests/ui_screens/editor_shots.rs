//! The shots of the editor: Solid and Diagram views, the Retarget for Material dialog, the gear
//! change (the Confirm Index Remap dialog and the before/after composition) and the Optimize tab.

use crate::{
    frame::{Pane, ScreenRect, card_rect, find_inherits, heading, rect_of},
    kit::{DOCK_SCROLL, Sc, click_last, inspector_crop, inspector_shot},
    nav::{CROWN_TIER, FVS, OPT_DESIGN, STUDIO},
    support::{app::pump, reach},
    window_shots::settle_comparison,
};
use pleochroma_cut::{
    CompareModel, EditorModel, ManipulateModel, OptimizeModel, RetargetModel, SolidPreviewModel,
    SolverState, TrialsModel, TuneModel, VariantsModel, gui::PreviewStatus, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    screens_gate::exact_name,
    shot_rules::{best_candidate_shown, optimize_tab_shown, trials_measured},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, screenshot::Shot};

/// Inspector height of the Edit-view shots, in logical pixels (the app default is 340 px). It
/// shows table rows and the top of the tier form together at the shots' window height.
const SHOT_INSPECTOR_HEIGHT: f32 = 250.0;
/// The gear the `SplitChecker` is changed to.
const NEW_TEETH: i32 = 64;
/// The material the Retarget shots move the design to.
const RETARGET_TARGET: &str = "Sapphire";
/// Space around and between the parts of the composed shot, in physical pixels.
const GAP: u32 = 48;

/// `cad.png`: the Design place's Tiers tab in Solid shading with a crown tier selected.
///
/// # Errors
///
/// The design does not open, or has no crown tier.
pub fn cad(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    sc.set_inspector_tab(0);
    sc.ui()
        .global::<EditorModel>()
        .set_inspector_height(SHOT_INSPECTOR_HEIGHT);
    pump(300);
    sc.select_tier(CROWN_TIER)?;
    sc.settle_picture()?;
    let ui = sc.ui();
    let manipulate = ui.global::<ManipulateModel>();
    reach(
        "the handles of the selected tier",
        Duration::from_secs(30),
        || manipulate.get_handles_visible(),
    )
    .map_err(|error| format!("{error}: {}", harness_support::handles_hidden_reason(&ui)))?;
    sc.snap_main()
}

/// `cad_solved_diagram.png`: the Diagram view with the same tier selected.
///
/// # Errors
///
/// As [`cad`].
pub fn cad_solved_diagram(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_inspector_tab(0);
    sc.ui()
        .global::<EditorModel>()
        .set_inspector_height(SHOT_INSPECTOR_HEIGHT);
    pump(300);
    sc.select_tier(CROWN_TIER)?;
    sc.set_view_mode(3)?;
    sc.snap_main()
}

/// `diagram_view.png`: the Diagram view with all panels and the Tier tab.
///
/// # Errors
///
/// The design does not open.
pub fn diagram_view(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(3)?;
    sc.set_inspector_tab(0);
    sc.snap_main()
}

/// `diagram_view_detail.png`: the Diagram view with the Crown panel enlarged.
///
/// # Errors
///
/// The design does not open.
pub fn diagram_view_detail(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(3)?;
    sc.set_inspector_tab(0);
    let ui = sc.ui();
    let solid = ui.global::<SolidPreviewModel>();
    reach("the diagram", Duration::from_secs(30), || {
        solid.get_has_diagram()
    })?;
    // Opening the editor can deliver more than one three-panel picture; a late one would
    // pass for the enlarged panel below, so the picture must settle first.
    sc.settle_picture()?;
    let three_panels = solid.get_diagram_image();
    solid.set_diagram_enlarged_panel(0);
    // The enlarged panel is a replan of the diagram (what the pill's `changed` handler
    // asks for); asked for explicitly too, then wait for the new picture.
    solid.invoke_diagram_enlarged_panel_changed();
    if !Sc::wait(30, || solid.get_diagram_image() != three_panels) {
        return Err("the enlarged Crown panel never arrived".to_owned());
    }
    sc.snap_main()
}

/// Opens the Retarget for Material dialog on the Sapphire proposal in Shift mode.
fn open_retarget(sc: &Sc<'_, '_>) -> Result<(), String> {
    sc.open_in_editor(OPT_DESIGN)?;
    let ui = sc.ui();
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    if !Sc::wait(30, || retarget.get_is_open()) {
        return Err("the Retarget dialog did not open".to_owned());
    }
    let options: Vec<String> = retarget
        .get_material_options()
        .iter()
        .map(String::from)
        .collect();
    let index = exact_name("material", &options, RETARGET_TARGET)?;
    retarget.set_mode_index(0);
    retarget.set_target_material_index(i32::try_from(index).unwrap_or(0));
    // What the combo's `selected` handler does for a user: a picked material drops the
    // custom n_D the dialog seeded from the design's own override.
    retarget.set_target_ri_override_text("".into());
    retarget.invoke_proposal_changed();
    pump(800);
    let compare = ui.global::<CompareModel>();
    // Validity 3 ("not valid") and 4 ("could not be checked") mean a refused design. The pane
    // opens only when a proposal remains, so a verdict without a pane ends the wait here and
    // its text is reported.
    let opened = Sc::wait(60, || {
        compare.get_is_open()
            || (!retarget.get_is_busy() && matches!(retarget.get_validity_state(), 3 | 4))
    });
    if !opened {
        return Err("the comparison pane of the Retarget dialog did not open".to_owned());
    }
    if !compare.get_is_open() {
        pump(300);
        if !compare.get_is_open() {
            return Err(format!(
                "the Retarget check refused the design and no comparison pane opened: {}",
                retarget.get_validity_text()
            ));
        }
    }
    pump(500);
    Ok(())
}

/// Waits until the Retarget check has ended and the embedded pane has drawn and measured.
fn settle_pane(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let retarget = ui.global::<RetargetModel>();
    reach(
        "the Retarget check",
        Duration::from_secs(180),
        || !retarget.get_is_busy() && retarget.get_validity_state() != 1,
    )?;
    settle_comparison(sc)
}

/// One Retarget dialog shot with the layout pill and the renderer pill pressed.
fn retarget_shot(sc: &Sc<'_, '_>, layout: &str, renderer: &str) -> Result<Shot, String> {
    open_retarget(sc)?;
    for label in [layout, renderer] {
        if !click_last(&sc.view(), label) {
            return Err(format!("the Retarget dialog has no {label:?} button"));
        }
        pump(400);
    }
    settle_pane(sc)?;
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "RetargetDialog")?.crop(&shot))
}

/// `retarget_dialog.png`: Side by Side, Path-Traced.
///
/// # Errors
///
/// The design does not open or the dialog is not as expected.
pub fn retarget_dialog(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    retarget_shot(sc, "Side by Side", "Path-Traced")
}

/// `retarget_dialog_1.png`: Overlay, Solid.
///
/// # Errors
///
/// As [`retarget_dialog`].
pub fn retarget_dialog_1(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    retarget_shot(sc, "Overlay", "Solid")
}

/// Asks for the gear change to 64 teeth and waits for the Confirm Index Remap dialog.
fn request_gear_change(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let _ = editor.invoke_gear_apply(NEW_TEETH.to_string().into());
    if !Sc::wait(30, || editor.get_gear_remap_open()) {
        return Err("the gear change did not open the Confirm Index Remap dialog".to_owned());
    }
    pump(600);
    Ok(())
}

/// `retarget_gear_2.png`: the Confirm Index Remap dialog for 96 -> 64 teeth.
///
/// # Errors
///
/// The design does not open or the dialog does not appear.
pub fn retarget_gear_2(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(STUDIO)?;
    request_gear_change(sc)?;
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "GearRemapDialog")?.crop(&shot))
}

/// The viewport and the tier table of the Design place as two pictures.
fn merge_part(sc: &Sc<'_, '_>) -> Result<(Shot, Shot), String> {
    let shot = sc.snap_main()?;
    let view = sc.view();
    let top = rect_of(&view, "SolidViewportView")?;
    let table = rect_of(&view, "EditorTierTable")?;
    Ok((top.crop(&shot), table.crop(&shot)))
}

/// Puts the before and after parts side by side, the viewport over the tier table.
fn compose(before: &(Shot, Shot), after: &(Shot, Shot)) -> Shot {
    let parts = [&before.0, &before.1, &after.0, &after.1];
    let column = parts.iter().map(|part| part.width()).max().unwrap_or(1);
    let top = before.0.height().max(after.0.height());
    let table = before.1.height().max(after.1.height());
    let mut out = Shot::blank(
        GAP * 3 + column * 2,
        GAP * 3 + top + table,
        before.0.scale(),
    );
    // The site's figure background (#111111); `Shot::blank` alone would be transparent.
    out.fill(slint::Rgba8Pixel::new(0x11, 0x11, 0x11, 0xff));
    for (index, pair) in [before, after].into_iter().enumerate() {
        let left = GAP + u32::try_from(index).unwrap_or(0) * (column + GAP);
        out.paste(&pair.0, left + (column - pair.0.width()) / 2, GAP);
        out.paste(&pair.1, left + (column - pair.1.width()) / 2, GAP * 2 + top);
    }
    out
}

/// `retarget_merge.png`: the gear change 96 -> 64 before (left) and after (right).
///
/// # Errors
///
/// The design does not open, the change is not applied or the parts are not on screen.
pub fn retarget_merge(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(STUDIO)?;
    sc.set_view_mode(0)?;
    let before = merge_part(sc)?;
    request_gear_change(sc)?;
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    editor.invoke_gear_remap_confirm();
    if !Sc::wait(30, || !editor.get_gear_remap_open()) {
        return Err("the Confirm Index Remap dialog did not close".to_owned());
    }
    pump(500);
    sc.solved("the gear change")?;
    sc.set_view_mode(0)?;
    let after = merge_part(sc)?;
    Ok(compose(&before, &after))
}

/// Opens the Optimize tab of the Design place's inspector.
fn open_optimize_tab(sc: &Sc<'_, '_>, design: &str) -> Result<(), String> {
    sc.open_in_editor(design)?;
    sc.set_inspector_tab(2);
    pump(500);
    Ok(())
}

/// `optimizer_1.png`: the Optimize tab as it opens: the tiles under AIM FOR and the Optimize
/// button.
///
/// # Errors
///
/// The design does not open, or the picture would not show the tab as it opens.
pub fn optimizer_1(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let ui = sc.ui();
    let model = ui.global::<OptimizeModel>();
    let before = model.get_preset_index();
    open_optimize_tab(sc, FVS)?;
    sc.expand_inspector();
    let view = sc.view();
    let tiles = view
        .try_find("Optimize Objective")
        .map(|element| Rect::of(&element));
    let button = find_inherits(&view, "EditorInspector")
        .and_then(|inspector| {
            inspector
                .query_descendants()
                .find_all()
                .into_iter()
                .find(|element| {
                    element.accessible_role() == Some(AccessibleRole::Button)
                        && element
                            .accessible_label()
                            .is_some_and(|label| label == "Optimize")
                })
        })
        .map(|element| Rect::of(&element));
    let dock = Pane::by_id(&ui, "MainWindow", DOCK_SCROLL)?.rect();
    optimize_tab_shown([before, model.get_preset_index()], tiles, button, dock)?;
    inspector_shot(sc)
}

/// Whether an Optimize status line reports a failed run.
fn optimize_failed(status: &str) -> bool {
    status.to_lowercase().contains("optimize failed")
}

/// Runs Optimize on the open design (16 starts, 5 candidates) and waits for the result.
///
/// # Errors
///
/// Optimize is not available, reports a problem or does not finish.
pub fn run_optimize(sc: &Sc<'_, '_>) -> Result<(), String> {
    open_optimize_tab(sc, OPT_DESIGN)?;
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    model.set_starts_text("16".into());
    model.set_candidates(5);
    model.invoke_settings_edited();
    pump(300);
    if !Sc::wait(60, || editor.get_optimize_available()) {
        return Err(format!(
            "Optimize is not available: {}",
            editor.get_optimize_hint()
        ));
    }
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    pump(500);
    // A refusal ("Optimize failed: ...") ends the run without candidates; report it at once
    // instead of waiting out the whole budget.
    let done = Sc::wait(1200, || {
        !editor.get_optimize_running()
            && (model.get_has_results() || optimize_failed(editor.get_optimize_status().as_str()))
    });
    let status = editor.get_optimize_status();
    if done && !model.get_has_results() {
        return Err(format!("Optimize refused the design: {status}"));
    }
    if !done {
        return Err(format!(
            "Optimize did not deliver candidates within 20 minutes: {}",
            editor.get_optimize_status()
        ));
    }
    pump(800);
    Ok(())
}

/// Picks the best candidate of the last run.
pub fn pick_best_candidate(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    ui.global::<OptimizeModel>().invoke_select_candidate(0);
    pump(1000);
}

/// `optimizer_2.png`: the Optimize tab after a run, the best candidate picked.
///
/// # Errors
///
/// Optimize does not deliver.
pub fn optimizer_2(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    run_optimize(sc)?;
    pick_best_candidate(sc);
    sc.expand_inspector();
    // The candidate list is below the run settings: bring its heading to the top of the dock.
    let ui = sc.ui();
    let dock = Pane::by_id(&ui, "MainWindow", DOCK_SCROLL)?;
    dock.bring_to_top("the RESULTS heading", heading("RESULTS"))?;
    let shot = sc.snap_aside()?;
    let row = sc
        .view()
        .elements()
        .into_iter()
        .find(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with("Candidate 1, score"))
        })
        .map(|element| Rect::of(&element));
    let crop = inspector_crop(sc)?;
    let selected = ui.global::<OptimizeModel>().get_selected_candidate();
    best_candidate_shown(selected, row, crop)?;
    Ok(crop.crop(&shot))
}

/// `optimizer_tune.png`: the Optimize tab's Tune view with the pavilion main picked: the tiers in
/// tuning order and, in the Advanced interface, the mini sweep with its marks, the nudges, Pair
/// With, Accept, Revert This Tier and Next Tier.
///
/// # Errors
///
/// The design does not open or the inspector is not on screen.
pub fn optimizer_tune(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_optimize_tab(sc, FVS)?;
    let ui = sc.ui();
    let model = ui.global::<TuneModel>();
    model.set_active(true);
    model.invoke_mode_changed();
    pump(800);
    // The mini sweep draws in the background (the Simple interface has none): wait for its chart.
    if model.get_chosen() {
        sc.until_done("the mini sweep", || {
            let state = model.get_sweep_state();
            (state >= 2, format!("sweep state {state}"))
        })?;
    }
    pump(500);
    sc.expand_inspector();
    inspector_shot(sc)
}

/// `history_trials.png`: the History tab's Trials view with two kept trials, a small angle change
/// between them, and the first one selected.
///
/// # Errors
///
/// The design does not open, has no pavilion tier, or a trial is not kept.
pub fn history_trials(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_inspector_tab(4);
    let ui = sc.ui();
    ui.global::<VariantsModel>().set_view(2);
    let trials = ui.global::<TrialsModel>();
    let editor = ui.global::<EditorModel>();

    trials.invoke_keep_trial();
    sc.until_done("the measured figures of the first trial", || {
        let (_, measured, mark) = trial_progress(&trials, 1);
        (measured, mark)
    })?;
    let first = trials
        .get_rows()
        .row_data(0)
        .ok_or("the first trial disappeared")?
        .number;

    change_trial_angle(sc, &editor)?;
    sc.set_inspector_tab(4);
    trials.invoke_keep_trial();
    sc.until_done("the measured figures of both trials", || {
        let (_, measured, mark) = trial_progress(&trials, 2);
        (measured, mark)
    })?;
    let (kept, _, _) = trial_progress(&trials, 2);
    if !matches!(kept.as_slice(), [left, right] if *left > 0 && left < right && kept.contains(&first)) {
        return Err(format!("expected two distinct kept trials including {first}, got {kept:?}"));
    }

    trials.invoke_select(first);
    sc.expand_inspector();
    let owner = format!("Trial {first}");
    sc.until_done("the selected trial preview and both measured rows", || {
        let (numbers, measured, mark) = trial_progress(&trials, 2);
        let selected = trials.get_selected();
        let preview = harness_support::harness_stone_status(&ui);
        let shown = preview.as_ref().is_some_and(|(who, status)| {
            who == &owner && *status == PreviewStatus::Shown
        });
        (
            numbers == kept && measured && selected == first && shown,
            format!("{mark}; trials {numbers:?}; selected {selected}; preview {preview:?}"),
        )
    })?;
    inspector_shot(sc)
}

fn trial_progress(trials: &TrialsModel<'_>, expected: usize) -> (Vec<i32>, bool, String) {
    let (mut numbers, rows): (Vec<_>, Vec<_>) = trials
        .get_rows()
        .iter()
        .map(|row| {
            let cells = row.cells.iter().take(3).map(|cell| cell.text.to_string()).collect();
            (row.number, (row.has_metrics, cells))
        })
        .unzip();
    numbers.sort_unstable();
    let (ready, mark) = trials_measured(expected, &rows);
    (numbers, ready, mark)
}

fn change_trial_angle(sc: &Sc<'_, '_>, editor: &EditorModel<'_>) -> Result<(), String> {
    let position = editor
        .get_tiers()
        .iter()
        .position(|tier| tier.name.starts_with('P'))
        .ok_or("the design has no pavilion tier")?;
    let angle = || harness_support::editor_tiers()
        .and_then(|(_, tiers)| tiers.get(position).map(|tier| tier.angle_deg));
    let before = angle().ok_or("the live pavilion angle is missing")?;
    let (epoch, generation) = harness_support::design_revision().ok_or("the design has no revision")?;
    sc.nudge_tier(i32::try_from(position).map_err(|why| why.to_string())?, 0.5);
    sc.until_done("the edited design's solve before the second trial", || {
        let revision = harness_support::design_revision();
        let changed = revision.is_some_and(|(open, current)| open == epoch && current > generation);
        let current = angle();
        let adjusted = current.is_some_and(|value| (value.abs() - before.abs() - 0.5).abs() < 1e-6);
        let solved = !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
            && harness_support::solved_masts_match_design();
        (
            changed && adjusted && solved,
            format!("revision {revision:?}; angle {current:?}; solved {solved}"),
        )
    })
}

/// `retarget_dialog_ray.png`: Side by Side, Ray-Traced.
///
/// # Errors
///
/// As [`retarget_dialog`].
pub fn retarget_dialog_ray(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    retarget_shot(sc, "Side by Side", "Ray-Traced")
}
