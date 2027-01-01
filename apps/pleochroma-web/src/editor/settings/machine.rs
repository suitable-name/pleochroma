//! The Faceting Machine preference: the Preferences dialog's section
//! (`ui/components/faceting_machine_section.slint`) and its global `FacetingMachineModel`.
//!
//! The machine decides the direction of the scratches a polished or ground facet shows
//! (`pleochroma::optics::raytracer::surface::sweep`). Cutters' machines differ, so it is a
//! per-user preference stored in the browser's settings payload (`WebApp::faceting_machine`),
//! never part of a design. Every change is published to the model, saved through
//! [`schedule_save`], redraws the Show Surface Finish marks (`views::surface_overlay`) and
//! reaches the renderer, which restarts only when the open design has a surface finish, as on
//! the desktop. The labels and the figure come from
//! `pleochroma_editor::surface_finish::machine`.

use crate::{
    AppWindow, FacetingMachineModel, PreferencesModel,
    app::{Ctx, persist::schedule_save},
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_editor::surface_finish::machine::{
    CUSTOM_PRESET, machine_angles_text, machine_figure, machine_from_values, sweep_preset_index,
    sweep_range_of_preset,
};
use slint::ComponentHandle;

/// Writes `machine` into the model's numbers, the sweep picker, the angle sentence and the
/// figure's path data.
pub fn publish(ui: &AppWindow, machine: &FacetingMachine) {
    let model = ui.global::<FacetingMachineModel>();
    model.set_arm_offset_deg(machine.arm_offset_deg);
    model.set_lap_radius_mm(machine.lap_radius_mm);
    model.set_mast_distance_mm(machine.mast_distance_mm);
    model.set_sweep_inner_mm(machine.sweep.inner_mm);
    model.set_sweep_outer_mm(machine.sweep.outer_mm);
    model.set_sweep_preset(sweep_preset_index(machine));
    model.set_angles_text(machine_angles_text(machine).into());
    let figure = machine_figure(machine);
    model.set_lap_commands(figure.lap.into());
    model.set_band_commands(figure.band.into());
    model.set_arm_commands(figure.arm.into());
    model.set_scratch_commands(figure.scratches.into());
}

/// The machine the model's five numbers describe, rebuilt through the editor's rules: a
/// value out of range falls back to the plain machine's for that part.
fn machine_of(ui: &AppWindow) -> FacetingMachine {
    let model = ui.global::<FacetingMachineModel>();
    machine_from_values(
        model.get_arm_offset_deg(),
        model.get_lap_radius_mm(),
        model.get_mast_distance_mm(),
        model.get_sweep_inner_mm(),
        model.get_sweep_outer_mm(),
    )
}

/// Stores `machine` as the browser's preference, publishes it to the dialog and saves the
/// settings payload. The live render compares the effects record it was traced with against
/// the new one, so a machine change restarts it only when the open design has a surface
/// finish.
fn set(ctx: &Ctx, machine: FacetingMachine) {
    let has_surface = {
        let mut app = ctx.state.borrow_mut();
        app.faceting_machine = machine;
        app.design
            .as_ref()
            .is_some_and(|design| design.session.design.has_surface())
    };
    if let Some(ui) = ctx.ui.upgrade() {
        publish(&ui, &machine);
        // The scratch tick direction of the Show Surface Finish marks follows the machine.
        crate::views::surface_overlay::refresh(&ui, ctx);
    }
    schedule_save(ctx);
    if has_surface {
        crate::render::request_sync(ctx);
    }
}

/// Puts the model's sweep picker on `preset` after [`set`] published the preset the radii
/// match, so a picked Custom is not folded back into a named preset.
fn keep_preset(ctx: &Ctx, preset: i32) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<FacetingMachineModel>().set_sweep_preset(preset);
    }
}

/// One of the numbers or the mast choice changed by hand. While the sweep is a named preset
/// it follows the lap radius; a picked Custom keeps its radii and stays Custom.
fn value_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let preset = ui.global::<FacetingMachineModel>().get_sweep_preset();
    let mut machine = machine_of(&ui);
    if let Some(range) = sweep_range_of_preset(preset, machine.lap_radius_mm) {
        machine.sweep = range;
    }
    set(ctx, machine);
    if preset == CUSTOM_PRESET {
        keep_preset(ctx, CUSTOM_PRESET);
    }
}

/// A sweep name was picked: Narrow, Typical and Wide set the radii, Custom keeps them.
fn preset_chosen(ctx: &Ctx, preset: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let mut machine = machine_of(&ui);
    if let Some(range) = sweep_range_of_preset(preset, machine.lap_radius_mm) {
        machine.sweep = range;
    }
    set(ctx, machine);
    // `set` published the preset the radii match; a picked Custom stays Custom.
    keep_preset(ctx, preset);
}

/// Back to the plain machine.
fn reset(ctx: &Ctx) {
    set(ctx, FacetingMachine::DEFAULT);
}

/// Wires the model's callbacks and seeds it from the stored preference. Called once from
/// `editor::wire`, after the payload has been restored; `publish` runs again each time the
/// Preferences dialog opens.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    publish(ui, &ctx.state.borrow().faceting_machine);

    let c = ctx.clone();
    ui.global::<FacetingMachineModel>()
        .on_value_changed(move || value_changed(&c));
    let c = ctx.clone();
    ui.global::<FacetingMachineModel>()
        .on_sweep_preset_chosen(move |preset: i32| preset_chosen(&c, preset));
    let c = ctx.clone();
    ui.global::<FacetingMachineModel>()
        .on_reset_requested(move || reset(&c));

    let c = ctx.clone();
    ui.global::<PreferencesModel>()
        .on_dialog_open_changed(move || {
            let Some(ui) = c.ui.upgrade() else {
                return;
            };
            if ui.global::<PreferencesModel>().get_dialog_open() {
                let machine = c.state.borrow().faceting_machine;
                publish(&ui, &machine);
            }
        });
}
