//! The shots of the editor chapters of the user manual: the Tier form, the concave tier form,
//! the History and Variants views, Cutting Mode, the Angle Sweep dialog. Each drives the real app through the model calls its
//! controls make.

use crate::{
    frame::{ScreenRect, card_rect},
    kit::{Sc, inspector_shot},
    nav::{CROWN_TIER, FVS},
    support::{app::pump, reach},
};
use pleochroma_cut::{CuttingModeModel, EditorModel, HistoryModel, SweepModel, VariantsModel};
use pleochroma_cut_test_support::shot_rules::{pictures_differ, side_nudges, variant_ready};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::screenshot::Shot;

/// How many tiers the History shot changes (each its own step).
const HISTORY_EDITS: usize = 3;
/// How long the angle sweep may take, in seconds.
const SWEEP_SECS: u64 = 300;

/// The inspector of the Design place's Tiers tab as a picture.
fn expanded_inspector_shot(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    sc.expand_inspector();
    inspector_shot(sc)
}

/// `tier_form.png`: the inspector's Tier tab with a crown tier selected.
///
/// # Errors
///
/// The design does not open, or has no crown tier.
pub fn tier_form(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    sc.set_inspector_tab(0);
    sc.select_tier(CROWN_TIER)?;
    pump(500);
    expanded_inspector_shot(sc)
}

/// `concave_tier_form.png`: the Tier tab on the blank form that "Concave Tier" opens.
///
/// # Errors
///
/// The design does not open.
pub fn concave_tier_form(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    let ui = sc.ui();
    ui.global::<EditorModel>().invoke_add_concave_tier();
    pump(800);
    expanded_inspector_shot(sc)
}

/// Nudges the angle of `HISTORY_EDITS` different crown or pavilion tiers, one after the other,
/// so the History tab lists one step for each (nudges of the same tier would merge into one).
fn make_history(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let positions: Vec<i32> = editor
        .get_tiers()
        .iter()
        .enumerate()
        .filter(|(_, tier)| tier.name.starts_with('C') || tier.name.starts_with('P'))
        .filter_map(|(position, _)| i32::try_from(position).ok())
        .take(HISTORY_EDITS)
        .collect();
    if positions.len() < HISTORY_EDITS {
        return Err("the design has too few crown and pavilion tiers for a history".to_owned());
    }
    let nudges: Vec<(i32, f32)> = positions.into_iter().map(|at| (at, 0.5)).collect();
    sc.nudge_tiers(&nudges)?;
    sc.ctx.app.clear_notice();
    Ok(())
}

/// `history_steps.png`: the History tab's Steps view after three angle changes.
///
/// # Errors
///
/// The design does not open or solve.
pub fn history_steps(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    make_history(sc)?;
    sc.set_inspector_tab(4);
    let ui = sc.ui();
    ui.global::<VariantsModel>().set_view(0);
    let history = ui.global::<HistoryModel>();
    reach(
        "a step of the History tab for each change",
        Duration::from_secs(30),
        || history.get_rows().row_count() > HISTORY_EDITS,
    )?;
    // Each row's picture is drawn in the background; `waiting` is "still being drawn".
    sc.until_done("the pictures of the History tab", || {
        let version = history.get_thumb_version();
        let rows = history.get_rows();
        let drawn = rows
            .iter()
            .filter(|row| !history.invoke_thumbnail(row.position, version).waiting)
            .count();
        (
            drawn == rows.row_count(),
            format!("{drawn} of {} drawn", rows.row_count()),
        )
    })?;
    pump(1500);
    expanded_inspector_shot(sc)
}

/// The name and the size of the angle of every row of the tier table.
fn tier_angles(sc: &Sc<'_, '_>) -> Result<Vec<(String, f32)>, String> {
    let ui = sc.ui();
    let tiers = ui.global::<EditorModel>().get_tiers();
    tiers
        .iter()
        .map(|tier| {
            let name = tier.name.to_string();
            match tier.angle_full.trim().parse::<f32>() {
                Ok(angle) => Ok((name, angle.abs())),
                Err(_) => Err(format!("the angle of {name} cannot be read")),
            }
        })
        .collect()
}

/// Changes every tier of the side `side` by one tangent ratio, `factor`; returns how many.
fn tilt_side(sc: &Sc<'_, '_>, side: char, factor: f32) -> Result<usize, String> {
    let nudges = side_nudges(&tier_angles(sc)?, side, factor)?;
    sc.nudge_tiers(&nudges)?;
    Ok(nudges.len())
}

/// Saves the design as the variant `name` and waits for its row and picture.
fn save_variant(sc: &Sc<'_, '_>, name: &str) -> Result<(), String> {
    let ui = sc.ui();
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_save(-1);
    pump(150);
    variants.set_form_name(name.into());
    variants.invoke_submit_form();
    let saved = Sc::wait(60, || {
        let rows: Vec<(String, bool)> = variants
            .get_rows()
            .iter()
            .map(|row| (row.name.to_string(), row.has_picture))
            .collect();
        variant_ready(&rows, name)
    });
    if !saved {
        return Err(format!("the variant {name:?} was not saved"));
    }
    pump(400);
    Ok(())
}

/// The pixels of the picture of the variant `name`.
fn variant_pixels(sc: &Sc<'_, '_>, name: &str) -> Option<Vec<u8>> {
    let ui = sc.ui();
    let rows = ui.global::<VariantsModel>().get_rows();
    rows.iter()
        .find(|row| row.name == name)
        .and_then(|row| row.picture.to_rgba8())
        .map(|pixels| pixels.as_bytes().to_vec())
}

/// `history_variants.png`: the History tab's Variants view with two saved variants, a lower
/// crown and a steeper pavilion.
///
/// # Errors
///
/// The design does not open or solve, a variant is not saved, Undo does not bring the angles
/// back, or the two pictures are equal.
pub fn history_variants(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_inspector_tab(4);
    let ui = sc.ui();
    ui.global::<VariantsModel>().set_view(1);
    pump(300);
    let start = tier_angles(sc)?;
    let changed = tilt_side(sc, 'C', 0.85)?;
    sc.set_inspector_tab(4);
    save_variant(sc, "Shorter Crown")?;
    let editor = ui.global::<EditorModel>();
    for _ in 0..changed {
        if tier_angles(sc)? == start {
            break;
        }
        editor.invoke_undo();
        sc.solved("an undo")?;
    }
    if tier_angles(sc)? != start {
        return Err("Undo did not bring the angles back".to_owned());
    }
    tilt_side(sc, 'P', 1.1)?;
    sc.set_inspector_tab(4);
    save_variant(sc, "Steeper Pavilion")?;
    pictures_differ(
        variant_pixels(sc, "Shorter Crown").as_deref(),
        variant_pixels(sc, "Steeper Pavilion").as_deref(),
    )?;
    pump(1000);
    expanded_inspector_shot(sc)
}

/// `cutting_mode.png`: Cutting Mode on the third step of the design.
///
/// # Errors
///
/// The design does not open, or cutting mode has nothing to step through.
pub fn cutting_mode(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.open_cutting_mode()?;
    let ui = sc.ui();
    let cutting = ui.global::<CuttingModeModel>();
    for _ in 0..2 {
        let before = cutting.get_step_index();
        cutting.invoke_next();
        reach("the next step of cutting mode", Duration::from_secs(30), || {
            cutting.get_step_index() != before
        })?;
    }
    sc.snap_main()
}

/// `angle_sweep.png`: the Angle Sweep dialog after a sweep of the selected crown tier over its
/// default range.
///
/// # Errors
///
/// The design does not open, or the sweep does not finish with results.
pub fn angle_sweep(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.select_tier(CROWN_TIER)?;
    let ui = sc.ui();
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    if !Sc::wait(30, || sweep.get_dialog_open()) {
        return Err("the Angle Sweep dialog did not open".to_owned());
    }
    pump(500);
    if !Sc::wait(30, || sweep.get_form_ok()) {
        return Err(format!(
            "the sweep form is not usable: {}",
            sweep.get_summary_text()
        ));
    }
    sweep.invoke_run();
    let done = Sc::wait(SWEEP_SECS, || {
        sweep.get_has_results() && !sweep.get_running()
    });
    if !done {
        return Err(format!("the sweep did not finish within {SWEEP_SECS} s"));
    }
    let usable = sweep
        .get_rows()
        .iter()
        .position(|row| row.is_valid && !row.is_current);
    if let Some(row) = usable.and_then(|row| i32::try_from(row).ok()) {
        sweep.invoke_select_row(row);
    }
    pump(1000);
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "SweepDialog")?.crop(&shot))
}
