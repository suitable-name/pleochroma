//! The named-lighting and view-preset callbacks: save (with or without the camera pose),
//! apply, rename, delete, and toggle export-usable.

use crate::gui::messages::MessageKind;
use crate::gui::render::look_angles::{LIGHT_ANGLES, drop_typed};
use crate::{
    MainWindow, SaveLightingAnswer, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        refresh_lighting_preset_options, render::design_lighting::from_live, show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
    local_time::WallClock,
    settings::{
        LightingPreset as SavedLightingPreset, SettingsPersister,
        model::{
            Existing, LightingValues, PITCH_RANGE_RAD, PresetFlags, SaveDone, SaveRefused,
            percent_from_surface_glare,
        },
    },
};
use pleochroma::optics::LightingPreset;
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};

mod apply;

#[cfg(test)]
pub(super) use apply::{PresetApply, finish_apply};

#[cfg(test)]
use {
    super::preset_outcome::apply_outcome,
    apply::{apply_camera_pose, apply_environment, keep_current_turn, persist_preset_values},
};

/// Wires every named-lighting and view-preset callback. A thin orchestrator over one helper per
/// callback, kept apart to stay under clippy's function-length lint.
pub(in crate::gui) fn setup_lighting_preset_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
    preview_state: &Arc<SolidPreviewState>,
) {
    setup_suggest_lighting_name_callback(ui, render_ctx, settings_store);
    setup_save_lighting_callback(ui, render_ctx, settings_store);
    apply::setup_apply_lighting_preset_callback(
        ui,
        render_ctx,
        settings_store,
        mesh_bounding_radius,
        preview_state,
    );
    setup_rename_lighting_preset_callback(ui, settings_store);
    setup_delete_lighting_preset_callback(ui, settings_store);
    setup_toggle_preset_export_usable_callback(ui, settings_store);
}

/// The lighting as it is on screen, as a user record of `name`: the rig, the light and the HDR
/// map in use (`None` without one; the map is part of the look, see
/// `LightingPreset::env_map_path`). With `with_pose` it also holds the camera yaw, pitch, roll,
/// pan and distance, and the Stone Pose when the stone is posed, so that applying it restores
/// the exact shot. A camera pose is part of a saved lighting only then.
fn captured_preset(ctx: &RenderContext, name: &str, with_pose: bool) -> SavedLightingPreset {
    // The file of the map actually in use: not the settings' saved path, which a design's
    // lighting, a job's view or a map still decoding leaves at another file. No map in use
    // is `None`.
    let mut values = from_live(ctx, ctx.loaded_env_source().map(str::to_owned));
    if with_pose {
        values.camera_yaw = Some(ctx.yaw);
        values.camera_pitch = Some(ctx.pitch);
        values.camera_roll = Some(ctx.camera_roll);
        values.camera_pan = Some(ctx.camera_pan);
        values.camera_distance = Some(ctx.distance);
        values.stone_pose = LightingValues::recorded_stone_pose(ctx.stone_pose.to_array());
    }
    SavedLightingPreset::from_values(name, &values, PresetFlags::USER)
}

/// The message of a save that stored a lighting.
fn saved_text(name: &str, with_pose: bool, replaced: bool) -> String {
    if replaced {
        format!("Replaced the saved lighting '{name}'")
    } else if with_pose {
        format!("Saved lighting '{name}' with the camera view")
    } else {
        format!("Saved lighting '{name}'")
    }
}

/// The question before `existing` is replaced, and what that does to its camera pose.
fn replace_question(existing: &SavedLightingPreset, with_pose: bool) -> String {
    let has_pose = existing.camera_yaw.is_some() && existing.camera_pitch.is_some();
    let mut question = format!(
        "A saved lighting called \"{}\" exists. Replace its look with the one you see now?",
        existing.name
    );
    if has_pose && !with_pose {
        question.push_str(" Its camera pose is dropped, because Include the camera pose is off.");
    } else if !has_pose && with_pose {
        question.push_str(" The camera pose is added.");
    }
    question
}

/// `base`, or `base (2)`, `base (3)`, ... when a saved lighting of that name exists already,
/// so a name offered for a new save never silently overwrites one.
fn unique_name(base: String, taken: &[String]) -> String {
    let is_taken = |name: &str| taken.iter().any(|existing| existing == name);
    if !is_taken(&base) {
        return base;
    }
    let mut n = 2_u32;
    loop {
        let candidate = format!("{base} ({n})");
        if !is_taken(&candidate) || n == u32::MAX {
            return candidate;
        }
        n += 1;
    }
}

/// Wires `ViewportModel.suggest_lighting_name`, the default name of a new saved lighting:
/// "<rig> – <date>" ([`SavedLightingPreset::default_save_name`]), made unique among the saved
/// lightings. The date is today's local date as `YYYY-MM-DD`.
fn setup_suggest_lighting_name_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    ui.global::<ViewportModel>()
        .on_suggest_lighting_name(move || {
            let rig = RenderContext::lock(&render_ctx).lighting_preset.title();
            let taken: Vec<String> = settings_store
                .snapshot()
                .presets
                .iter()
                .map(|preset| preset.name.clone())
                .collect();
            suggested_lighting_name(rig, WallClock::now(), &taken).into()
        });
}

fn suggested_lighting_name(rig: &str, clock: WallClock, taken: &[String]) -> String {
    unique_name(SavedLightingPreset::default_save_name(rig, &clock.date_text()), taken)
}

/// Wires `ViewportModel.save_lighting`: saves the live lighting (rig, light, exposure, the
/// loaded HDR map if any and, with the camera pose, the camera) under a name. A taken name is
/// answered with a question and nothing is stored; a second call with `replace` replaces the
/// look. See `settings::model::LightingPreset`.
fn setup_save_lighting_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>().on_save_lighting(
        move |name: SharedString, with_pose: bool, replace: bool| {
            let answer = |saved: bool, question: String| SaveLightingAnswer {
                saved,
                question: question.into(),
            };
            let Some(ui) = ui_weak.upgrade() else {
                return answer(false, String::new());
            };
            // What is typed in a degree box is part of the lighting on screen.
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return answer(false, String::new());
            }
            let name = name.trim();
            // The lock ends with this statement, before the store is touched.
            let preset = captured_preset(&RenderContext::lock(&render_ctx), name, with_pose);
            let existing = if replace {
                Existing::Replace
            } else {
                Existing::Ask
            };

            let mut result = Err(SaveRefused::NameTaken);
            let mut question = String::new();
            settings_store.update(|file| {
                result = file.save_user_preset(preset, existing);
                if result == Err(SaveRefused::NameTaken) {
                    question = file
                        .preset_named(name)
                        .map_or_default(|old| replace_question(old, with_pose));
                }
            });

            match result {
                Ok(done) => {
                    refresh_lighting_preset_options(&ui, &settings_store.snapshot().presets);
                    let replaced = done == SaveDone::Replaced;
                    show_toast(
                        &ui,
                        &saved_text(name, with_pose, replaced),
                        MessageKind::Success,
                    );
                    answer(true, String::new())
                }
                Err(SaveRefused::Invalid(sentence)) => {
                    show_toast(&ui, &sentence, MessageKind::Error);
                    answer(false, String::new())
                }
                Err(SaveRefused::NameTaken) => answer(false, question),
            }
        },
    );
}

/// Puts the scene fields of `values` into the render context: the light, exposure, rig, surface
/// glare, backdrop, head shadow, Stone Shadow, Tray Reflection and the HDR map's rotation and
/// camera switch. Fields an older preset lacks take their serde defaults, so applying any preset
/// sets the whole look. The caller sets the camera, the environment map and `dirty`.
pub(in crate::gui) const fn apply_values_to_context(
    ctx: &mut RenderContext,
    values: &LightingValues,
    rig: LightingPreset,
) {
    ctx.light_yaw = values.light_yaw_deg.to_radians();
    ctx.light_pitch = values
        .light_pitch_deg
        .to_radians()
        .clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1);
    ctx.exposure = values.exposure;
    ctx.lighting_preset = rig;
    ctx.surface_glare = values.surface_glare;
    ctx.backdrop = values.backdrop;
    ctx.head_shadow_deg = values.head_shadow_deg;
    ctx.switches.stone_shadow = values.stone_shadow;
    ctx.tray_reflection = values.tray_reflection;
    ctx.hdr_yaw = values.env_map_yaw_deg.to_radians();
    ctx.follows.hdr_follows_camera = values.env_map_follows_camera;
}

/// The controls half of showing `values`: the lighting sliders, pills and toggles and the rig
/// drop-down. Setting a property from Rust does not fire the control's own "changed"
/// callback, so nothing is written to the settings file by this. Shared by applying a saved
/// lighting and by the Lighting tab's reset, so the two cannot drift apart.
pub(in crate::gui) fn push_lighting_values_to_controls(
    ui: &MainWindow,
    values: &LightingValues,
    rig: LightingPreset,
) {
    drop_typed(ui, &LIGHT_ANGLES);
    let settings = ui.global::<SettingsModel>();
    settings.set_light_yaw_deg(values.light_yaw_deg);
    settings.set_light_pitch_deg(values.light_pitch_deg);
    settings.set_exposure_val(values.exposure);
    settings.set_surface_glare_pct(percent_from_surface_glare(values.surface_glare));
    settings.set_backdrop_index(values.backdrop.index());
    settings.set_head_shadow_deg(values.head_shadow_deg);
    settings.set_stone_shadow(values.stone_shadow);
    settings.set_tray_reflection_pct(crate::settings::model::percent_from_tray_reflection(
        values.tray_reflection,
    ));
    settings.set_env_map_yaw_deg(values.env_map_yaw_deg);
    settings.set_env_map_follows_camera(values.env_map_follows_camera);
    ui.global::<ViewportModel>()
        .set_selected_lighting_index(rig.index());
}

fn setup_rename_lighting_preset_callback(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let settings_store_rename = settings_store.clone();
    let ui_weak_rename = ui.as_weak();
    ui.global::<ViewportModel>().on_rename_lighting_preset(
        move |id: SharedString, new_name: SharedString| {
            let mut result = Ok(());
            settings_store_rename.update(|s| result = s.rename_preset_by_id(&id, &new_name));

            let Some(ui) = ui_weak_rename.upgrade() else {
                return false;
            };
            match result {
                Ok(()) => {
                    refresh_lighting_preset_options(&ui, &settings_store_rename.snapshot().presets);
                    show_toast(&ui, "Lighting renamed.", MessageKind::Success);
                    true
                }
                Err(err) => {
                    show_toast(&ui, &err, MessageKind::Error);
                    false
                }
            }
        },
    );
}

fn setup_delete_lighting_preset_callback(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let settings_store_delete = settings_store.clone();
    let ui_weak_delete = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_delete_lighting_preset(move |id: SharedString| {
            let name = settings_store_delete
                .snapshot()
                .preset_by_id(&id)
                .map_or_else(String::new, |preset| preset.name.clone());
            let mut result = Ok(());
            settings_store_delete.update(|s| result = s.delete_preset_by_id(&id));

            let Some(ui) = ui_weak_delete.upgrade() else {
                return;
            };
            match result {
                Ok(()) => {
                    refresh_lighting_preset_options(&ui, &settings_store_delete.snapshot().presets);
                    show_toast(&ui, &format!("Deleted lighting '{name}'"), MessageKind::Info);
                }
                Err(err) => show_toast(&ui, &err, MessageKind::Error),
            }
        });
}

/// The Lighting tab's "usable for export" checkbox next to each preset row -- see
/// `settings::model::LightingPreset::export_usable`'s own doc comment for what this
/// controls, and `SettingsFile::set_preset_export_usable_by_id` for why this is deliberately
/// NOT refused for a built-in preset the way rename/delete are.
fn setup_toggle_preset_export_usable_callback(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store_toggle = settings_store.clone();
    let ui_weak_toggle = ui.as_weak();
    ui.global::<ViewportModel>().on_toggle_preset_export_usable(
        move |id: SharedString, usable: bool| {
            let mut result = Ok(());
            settings_store_toggle
                .update(|s| result = s.set_preset_export_usable_by_id(&id, usable));

            let Some(ui) = ui_weak_toggle.upgrade() else {
                return;
            };
            match result {
                Ok(()) => {
                    refresh_lighting_preset_options(&ui, &settings_store_toggle.snapshot().presets);
                }
                Err(err) => show_toast(&ui, &err, MessageKind::Error),
            }
        },
    );
}

#[cfg(test)]
mod tests;
