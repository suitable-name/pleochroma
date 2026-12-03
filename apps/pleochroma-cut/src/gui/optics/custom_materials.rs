//! The custom-material editor's callbacks: the name probe, the dialog's pre-fill from the stored
//! row, and the save and delete buttons. The save and delete logic is in `save`.

mod crystal_axis;
mod curves;
mod gem_data_form;
mod inclusions;
mod save;

use super::{
    dialog_color::{self, DialogColor},
    dispersion_editor::{prefill_for, push_prefill, setup_dispersion_callbacks},
};
use crate::{
    DispersionEditorModel, MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        optics::crystal_optics::{
            crystal_system_to_index, gem_material_from_row, optical_character_to_index,
        },
        refresh_material_options, show_toast,
        tutorial_events::raise,
    },
};
use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut_core::{
    material::{ColorMode, absorption_bands_from_json, absorption_ray_bands_from_json},
    native::dispersion_model_from_json,
};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

// The material editor's color helpers; `physics_ui` reaches them through this module.
use gem_data_form::GemDataForm;
pub(super) use save::{
    CUSTOM_KEEP_COLOR_INDEX, absorption_rgb_for_color_index, color_index_for_absorption_rgb,
};
use save::{
    CustomMaterialForm, SavedCustomMaterial, apply_custom_material_delete,
    apply_custom_material_save, built_in_name_collision, restore_trace,
};

/// Answers the material editor's two name-collision questions as the cutter types, against the
/// same sources as the save-time checks: [`built_in_name_collision`] and the live
/// `custom_materials` list.
///
/// Kept in Rust because Slint cannot loop over a list or test a string for a substring, and a
/// second implementation of the check could drift. Comparison ignores ASCII case, so "quartz"
/// is caught as readily as "Quartz".
fn setup_material_name_probe(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let render_ctx_probe = render_ctx.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_material_name_edited(move |name: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let trimmed = name.trim();
            let collides_builtin = built_in_name_collision(trimmed).is_some();
            let is_existing_custom = {
                let ctx = render_ctx_probe
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                ctx.custom_materials
                    .iter()
                    .any(|m| m.name.eq_ignore_ascii_case(trimmed))
            };
            let model = ui.global::<ViewportModel>();
            model.set_material_name_collides_with_builtin(collides_builtin);
            model.set_material_name_is_existing_custom(is_existing_custom);
        });
}

/// Pushes `selected_name`'s saved values into `ViewportModel.selected_custom_material_*`, the
/// material editor's pre-fill source.
///
/// Reads the stored `CustomMaterialRow`, not the `GemMaterial` in the render context: the RI,
/// dispersion and absorption scalars cannot be recovered from the material they expand into
/// (see `crystal_optics::save_gem_material`). Crystal system, optical character and biaxial
/// delta come from [`gem_material_from_row`], so a row without them pre-fills the inferred
/// values.
///
/// Sets `selected_custom_material_valid` to false for a built-in selection or a name that is
/// not stored. `material_editor_dialog.slint` gates its one-time pre-fill on that flag and must
/// never assign from a stale value while it is false.
fn push_selected_custom_material_fields(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    selected_name: &str,
) {
    // The dialog's read-only "Zones..." list of the selected material (cleared for a
    // plain material; a built-in with zones, Ametrine, lists its zones read-only).
    crate::gui::rough_colour::material_zones::push_zone_rows(ui, db, selected_name);
    let row = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_custom_material(selected_name)
        .ok()
        .flatten();

    let model = ui.global::<ViewportModel>();
    let Some(row) = row else {
        dialog_color::set(DialogColor::default());
        crystal_axis::push_row(ui, None, selected_name);
        inclusions::push_row(ui, None);
        model.set_selected_custom_material_valid(false);
        model.set_selected_material_color_outdated(false);
        // The Gem Data section starts blank for a built-in or vanished selection.
        GemDataForm::default().push(ui);
        // The Dispersion section reads its starting state unconditionally (unlike the
        // optics fields above, which the dialog gates on `selected_custom_material_valid`),
        // so a built-in or vanished selection must not leave the previous material's model.
        push_prefill(ui, &prefill_for(None));
        return;
    };
    crystal_axis::push_row(ui, Some(&row), selected_name);
    // The per-axis curves, inclusion families and play-of-color structure of the row.
    inclusions::push_row(ui, Some(&row));
    // The gem data the user entered, for the Gem Data section.
    // The row's name rides with it: a save under another name reads that row's unread keys.
    GemDataForm {
        origin: row.name.clone(),
        ..GemDataForm::from_json(row.gem_data_json.as_deref())
    }
    .push(ui);
    let material = gem_material_from_row(&row);
    model.set_selected_custom_material_valid(true);
    model.set_selected_custom_material_ri(row.refractive_index);
    model.set_selected_custom_material_dispersion(row.dispersion);
    model.set_selected_custom_material_birefringence(row.birefringence);
    model.set_selected_custom_material_specific_gravity(row.specific_gravity.unwrap_or(0.0));
    model.set_selected_custom_material_crystal_system_idx(crystal_system_to_index(
        material.crystal_system,
    ));
    model.set_selected_custom_material_optical_character_idx(optical_character_to_index(
        material.optical_character,
    ));
    model.set_selected_custom_material_biaxial_delta_beta_alpha(
        material.biaxial_delta_beta_alpha.unwrap_or(0.0),
    );
    // Reverse lookup in the preset table `apply_custom_material_save` resolves an index from.
    // `CUSTOM_KEEP_COLOR_INDEX` when the row's color matches none of the nine fixed presets, so
    // the dialog selects "Custom (keep)" rather than defaulting to "Clear".
    // The dialog's swatch row mirrors the FANTASY payload: a physics row's top-level color is
    // only the older-build fallback, so the stored `ColorMode`'s own fantasy color is used.
    let mode = row
        .color_recipe_json
        .as_deref()
        .and_then(ColorMode::from_json);
    let fantasy_rgb = mode.as_ref().map_or(row.absorption_rgb, |m| m.fantasy_rgb);
    model.set_selected_custom_material_color_idx(
        color_index_for_absorption_rgb(fantasy_rgb).unwrap_or(CUSTOM_KEEP_COLOR_INDEX),
    );
    model.set_selected_custom_material_rgb(ModelRc::new(VecModel::from(fantasy_rgb.to_vec())));
    // The L*C*h editor opens on the row's seven-band colour, and a plain re-save keeps it.
    // A material whose color depends on the direction stores its rows per ray in the same column;
    // such a row has no isotropic bands (and an older row no rays).
    dialog_color::set(DialogColor {
        bands: row
            .absorption_bands_json
            .as_deref()
            .and_then(absorption_bands_from_json),
        triple: Some(fantasy_rgb),
        rays: row
            .absorption_bands_json
            .as_deref()
            .and_then(absorption_ray_bands_from_json),
    });
    // The stored text itself, not a re-serialisation of it: the dialog hands it back untouched
    // when nothing about the color changed (see `PhysicsState::mode_json`).
    model.set_selected_custom_material_color_recipe_json(
        row.color_recipe_json
            .as_deref()
            .map(str::trim)
            .filter(|_| mode.is_some())
            .unwrap_or_default()
            .into(),
    );
    // The "color data updated" badge: the recipe predates the catalogue's data version.
    model.set_selected_material_color_outdated(
        mode.as_ref()
            .is_some_and(|m| m.data_outdated(ChromophoreCatalogue::global())),
    );
    // The Dispersion section opens in Coefficients mode on the stored model, or in Simple mode
    // on the row's refractive index and dispersion. An unusable stored model reads as none.
    let stored_model = row
        .dispersion_model_json
        .as_deref()
        .and_then(dispersion_model_from_json);
    push_prefill(ui, &prefill_for(stored_model.as_ref()));
}

/// Wires `ViewportModel::selected_material_changed_for_editor_prefill` (fired by that
/// global's own `changed selected_material_index` handler -- see `viewport.slint`'s
/// doc comment) to [`push_selected_custom_material_fields`], keeping the material
/// editor's pre-fill source fresh as the viewport's material selection changes.
/// `material_editor_dialog.slint` may also invoke the same callback directly right
/// before opening, to force a refresh against whatever is currently selected without
/// requiring the selection to have actually changed since the last one.
///
/// Also wires `ViewportModel::material_editor_prefill_for`, the same push for a material named by
/// the caller: the Material Reference opens the editor on a material that is not the design's
/// (`gui::material_reference`), and calls it before it opens the dialog. A name that is no saved
/// material but a built-in one fills the Simple optics from the built-in's own data.
fn setup_selected_material_prefill_callback(ui: &MainWindow, db: &Arc<Mutex<Database>>) {
    let named_db = Arc::clone(db);
    let named_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_material_editor_prefill_for(move |name: SharedString| {
            if let Some(ui) = named_weak.upgrade() {
                push_selected_custom_material_fields(&ui, &named_db, name.as_str());
                // A name that is no saved material but a built-in one: its Simple optics.
                crate::gui::material_reference::push_built_in_simple_optics(&ui, name.as_str());
            }
        });
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_selected_material_changed_for_editor_prefill(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let idx = usize::try_from(ui.global::<ViewportModel>().get_selected_material_index())
                .unwrap_or(0);
            let name = ui
                .global::<ViewportModel>()
                .get_material_options()
                .row_data(idx)
                .unwrap_or_default();
            push_selected_custom_material_fields(&ui, &db, &name);
        });
}

/// The success half of the save callback's result handling: refreshes the material combo and
/// crystal-axis availability, syncs the viewport selection when the save also applied, and
/// shows the toast. Kept out of [`setup_custom_material_callbacks`] to stay under clippy's
/// function-length lint.
fn handle_saved_custom_material(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    outcome: SavedCustomMaterial,
) {
    refresh_material_options(ui, &outcome.custom_list);
    // A plain "Save" leaves the live render's material untouched, so the
    // crystal-axis control (which tracks that selection) is only refreshed when the
    // save also applied.
    if let Some(c_axis_available) = outcome.c_axis_available {
        ui.global::<SettingsModel>()
            .set_c_axis_override_available(c_axis_available);
    }
    let applied = outcome.applied_to_live_render && {
        // "Save & Apply" is an explicit choice of the stone's material, so it is the DESIGN's
        // material, set as ONE undoable design edit -- never a hidden preview (a preview is only
        // started from the Stone tab's "Preview as..."). With a library design on the viewport
        // there is no design to edit, so it becomes the library view selection. Either way the
        // material list's displayed selection follows what `apply_custom_material_save` just
        // wrote into `RenderContext::material_name`.
        // Saved, but a busy design refuses the apply (toasted): do not claim "and applied".
        // Called with the render context unlocked.
        let busy =
            crate::gui::render::material::apply_explicit_material(ui, &outcome.trimmed_name, None)
                == crate::gui::render::material::ExplicitApply::Busy;
        if busy && let Some(previous) = outcome.previous_trace {
            // The save wrote the new material into the trace before asking the design; the
            // design refused, so the picture must keep tracing what the design has.
            let mut ctx = RenderContext::lock(render_ctx);
            restore_trace(&mut ctx, previous);
        }
        !busy
    };
    // No GPU caveat in this toast: a biaxial material stays GPU-supported unless its band count
    // or zoning declines the GPU path (`gpu_material_decline`).
    // Re-read the selected material's stored values (and its "color data updated" badge): a
    // save that kept the same selection does not fire the selection-changed handler itself.
    ui.global::<ViewportModel>()
        .invoke_selected_material_changed_for_editor_prefill();
    let verb = if outcome.overwrote_existing {
        "Overwrote"
    } else {
        "Saved"
    };
    let suffix = if applied { " and applied" } else { "" };
    // The SG is read back from the carat-weight side channel, so the toast confirms it arrived.
    let sg_suffix = outcome
        .specific_gravity
        .map_or_default(|sg| format!(" (SG {sg:.2})"));
    // The editor floats over every page (the palette opens it anywhere), but the material it
    // saved shows in the side panel's Stone tab and on the stone. Saved from the Cutting
    // Instructions or the Files tab, the Design place is brought forward with that Stone tab open.
    // In the Design place nothing moves: the stone is on screen and the panel is as the cutter
    // left it.
    if ui.get_active_tab() != crate::gui::commands::TAB_3D {
        crate::gui::commands::open_stone_properties(ui);
    }
    // A failed zone update replaces the success toast: the material is saved and listed, but the
    // cutter must hear that its zones were not.
    if let Some(warning) = &outcome.zones_warning {
        show_toast(ui, warning, "warning");
        return;
    }
    show_toast(
        ui,
        &format!(
            "{verb}{suffix} custom material '{}'{sg_suffix}",
            outcome.trimmed_name
        ),
        "success",
    );
}

/// Wires the material editor's callbacks: name probe, pre-fill, dispersion, inclusions, color
/// patterns and variants, save and delete.
#[expect(
    clippy::too_many_lines,
    reason = "wires the save callback and the material editor's other callbacks in one place"
)]
pub(in crate::gui) fn setup_custom_material_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
) {
    setup_material_name_probe(ui, render_ctx);
    setup_selected_material_prefill_callback(ui, db);
    crate::gui::color_pattern::setup_pattern_callbacks(ui, render_ctx, db);
    setup_dispersion_callbacks(ui);
    inclusions::setup_callbacks(ui);
    super::color_variants_section::setup(ui, render_ctx, db);
    let render_ctx_save = render_ctx.clone();
    let db_save = db.clone();
    let ui_weak_save = ui.as_weak();
    ui.global::<ViewportModel>().on_save_custom_material(
        move |name: SharedString,
              ri: f32,
              disp: f32,
              biref: f32,
              color_idx: i32,
              crystal_system_idx: i32,
              optical_character_idx: i32,
              biaxial_delta_beta_alpha: f32,
              specific_gravity: f32,
              apply_to_live_render: bool,
              color_recipe_json: SharedString| {
            // The Dispersion section's model travels beside this callback's arguments: the
            // dialog sets `DispersionEditorModel.save_json` right before invoking it (a
            // twelfth argument would change the shared `ViewportModel` signature). Read and
            // cleared here, so a stale model can never ride along with a later save.
            let dispersion_model_json = ui_weak_save.upgrade().map_or_default(|ui| {
                let section = ui.global::<DispersionEditorModel>();
                let json = section.get_save_json();
                section.set_save_json(SharedString::default());
                json
            });
            // Blank text is the plain two-slider path; anything else is a typed model.
            let typed_coefficients = !dispersion_model_json.trim().is_empty();
            // The zones the dialog showed and its "relative to stone" checkbox
            // ride beside the arguments the same way (read by the save below).
            if let Some(ui) = ui_weak_save.upgrade() {
                crate::gui::rough_colour::material_zones::stash_dialog_choice(&ui);
            }
            // The actual save (or its validation failure) always runs, whether or
            // not the window handle below still upgrades -- only the toast/UI
            // refresh afterward is conditional on that, matching every other
            // callback in this module.
            let result = apply_custom_material_save(
                &db_save,
                &render_ctx_save,
                CustomMaterialForm {
                    name,
                    ri,
                    disp,
                    biref,
                    color_idx,
                    crystal_system_idx,
                    optical_character_idx,
                    biaxial_delta_beta_alpha,
                    specific_gravity,
                    apply_to_live_render,
                    color_recipe_json,
                    dispersion_model_json,
                    body_bands: dialog_color::current().bands,
                    body_rays: dialog_color::current().rays,
                    default_axis: ui_weak_save
                        .upgrade()
                        .map_or_default(|ui| crystal_axis::read_form(&ui)),
                    // The dialog's three render-physics sections; without the window nothing was
                    // authored, so the stored data stays.
                    physics: ui_weak_save.upgrade().map(|ui| inclusions::read_form(&ui)),
                    // The Gem Data section's fields ride beside the arguments in
                    // `ViewportModel.gem_data_*`; without the window the stored data stays.
                    gem_data: ui_weak_save.upgrade().map(|ui| GemDataForm::read(&ui)),
                },
            );
            let Some(ui) = ui_weak_save.upgrade() else {
                return;
            };
            match result {
                Ok(outcome) => {
                    handle_saved_custom_material(&ui, &render_ctx_save, outcome);
                    // A tutorial step may wait for a material to be saved, and one for a
                    // material saved from typed coefficients.
                    raise(&ui, events::CUSTOM_MATERIAL_SAVED);
                    if typed_coefficients {
                        raise(&ui, events::COEFFICIENT_MATERIAL_SAVED);
                    }
                }
                Err(e) => show_toast(&ui, &e, "error"),
            }
        },
    );

    let render_ctx_del = render_ctx.clone();
    let db_del = db.clone();
    let ui_weak_del = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_delete_custom_material(move |name: SharedString| {
            let trimmed = name.trim();
            // See the save callback above for why this always runs regardless of
            // whether the window handle below still upgrades.
            let result = apply_custom_material_delete(&db_del, &render_ctx_del, trimmed);
            let Some(ui) = ui_weak_del.upgrade() else {
                return;
            };
            match result {
                Ok(outcome) => {
                    refresh_material_options(&ui, &outcome.custom_list);
                    ui.global::<SettingsModel>()
                        .set_c_axis_override_available(outcome.c_axis_available);
                    if outcome.existed {
                        show_toast(&ui, &format!("Deleted material '{trimmed}'"), "info");
                    } else {
                        show_toast(
                            &ui,
                            &format!(
                                "'{trimmed}' was not a saved custom material -- nothing to delete."
                            ),
                            "error",
                        );
                    }
                }
                Err(e) => show_toast(&ui, &e, "error"),
            }
        });

    super::physics_ui::setup_physics_callbacks(ui, render_ctx);
}

#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod tests;
