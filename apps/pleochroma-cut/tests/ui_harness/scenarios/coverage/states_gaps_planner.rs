//! The Rough Planner state for the Crystal Axis panel's controls that no other state reaches.
//!
//! "Second Axis (deg)" and the Orientation Rule editor's own controls ("Kind of Orientation
//! Rule", "Preferred", "Required", "Tolerance (deg)", "Weight (% per deg)").
//!
//! Some controls exist only in some shapes:
//!
//! * "Second Axis (deg)" exists only for a BIAXIAL material (`axis_biaxial`); the states of
//!   `planner_axis.rs` pick a sapphire, which is uniaxial;
//! * the rule's kind combo, its two pills and its two fields exist only while the rule is the
//!   cutter's own (`plan_rule_choice == 2`, the rule editor's "Set" pill); the other states leave
//!   it on "Material Default";
//! * "From Color Zones" is enabled only when the saved plan's stored rough color has a zone that
//!   runs along the crystal; no state can store one (see `coverage_allow.rs`).
//!
//! The state is a tanzanite block (else another biaxial material) with its crystal axis fitted and
//! the plan's rule set to "Set", then the pass over the planner window follows (`run_window`).

use super::{
    super::{Piece, existing_install, planner_runs::open_ready_planner},
    overlays,
    windows_reach::{press_to_show, run_window},
};
use crate::support::{
    HarnessApp, Profile, SecondaryWindow, SettingsSeed, app::pump, reach,
};
use pleochroma_cut::{
    RoughPlanModel, harness_effects::judges::states::first_listed, harness_routes::control::Control,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The state's name in the report.
const STATE: &str = "a biaxial crystal axis with its own rule";

/// Biaxial materials the planner's list may hold, in the order they are tried.
const BIAXIAL: [&str; 6] = [
    "tanzanite",
    "iolite",
    "topaz",
    "kyanite",
    "peridot",
    "alexandrite",
];

/// The pieces of this file: one `window:reach-planner:<state>` piece.
pub fn pieces() -> Vec<Piece> {
    vec![Piece::new(
        format!("window:reach-planner:{STATE}"),
        existing_install,
        |ctx| {
            let profile: &Profile = ctx.profile;
            let mut open = |app: &mut HarnessApp| prepare(app, profile);
            run_window(
                ctx,
                SecondaryWindow::RoughPlanner,
                STATE,
                false,
                &[],
                &mut open,
            );
        },
    )]
}

/// Picks the first biaxial material of [`BIAXIAL`] the planner lists.
fn choose_biaxial(model: &RoughPlanModel<'_>) -> Result<(), String> {
    let names: Vec<String> = model
        .get_materials()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let index =
        first_listed(&names, &BIAXIAL).ok_or("the planner lists no biaxial material")?;
    model.set_material_index(i32::try_from(index).map_err(|error| error.to_string())?);
    Ok(())
}

/// A 40 x 30 x 25 mm block of a biaxial material with its crystal axis fitted to the block's
/// length (so the axis fields, the Second Axis among them, and the rule editor show).
fn biaxial_block_with_axis(model: &RoughPlanModel<'_>) -> Result<(), String> {
    choose_biaxial(model)?;
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.set_max_designs(2);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    pump(250);
    reach(
        "the planner offers a crystal axis for the block",
        Duration::from_secs(10),
        || model.get_axis_available(),
    )?;
    model.invoke_axis_fit_length();
    reach(
        "the axis is fitted and biaxial",
        Duration::from_secs(10),
        || model.get_axis_set() && model.get_axis_biaxial(),
    )
}

/// The library, then the planner on the biaxial block with its axis and its own rule.
fn prepare(app: &mut HarnessApp, profile: &Profile) -> Result<(), String> {
    let seed = SettingsSeed::ExistingInstall;
    overlays::launch_library(app, profile, &seed)?;
    let window = open_ready_planner(app)?;
    let model = window.global::<RoughPlanModel>();
    biaxial_block_with_axis(&model)?;
    // The rule editor's own "Set" pill: the plan's rule (entry -1), field 0 (the choice), value 2.
    // The axis panel has a "Known" segment too (it was a "Set" pill), so the callback is called as
    // the rule editor's pill calls it.
    model.invoke_rule_edit(-1, 0, "2".into());
    reach("the plan's own rule is set", Duration::from_secs(10), || {
        model.get_plan_rule_choice() == 2
    })?;
    reach("the planner is at rest", Duration::from_secs(10), || {
        !model.get_running() && !model.get_mesh_busy()
    })?;
    // The axis panel is the second step of the left column, and its rule editor folds open from
    // the "Change" link of the rule line.
    model.set_open_step(1);
    pump(300);
    press_to_show(
        app,
        SecondaryWindow::RoughPlanner,
        Control::named("Change the Orientation Rule"),
        "Kind of Orientation Rule",
    )?;
    pump(300);
    Ok(())
}
