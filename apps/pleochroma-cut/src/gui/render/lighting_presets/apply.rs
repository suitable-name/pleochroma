//! Applying a saved lighting: its map is decoded, and the whole look lands together.

use super::{apply_values_to_context, push_lighting_values_to_controls};
use crate::gui::render::look_angles::{POSE_ANGLES, drop_typed};
use crate::{
    MainWindow, ViewportModel,
    bridge::{remote::hdr_asset::MapUse, render_thread::RenderContext},
    gui::{
        background::{Asked, Lost},
        messages::MessageKind,
        render::{
            camera_lighting::resubmit_at_current_pose,
            design_lighting::{
                self, Arrival, MapLine, NormalEnvironment, keep_applied_preset, show_map_line,
            },
            fit_view,
            hdr_decode::decode_chosen,
            map_choice::MapChoice,
            preset_outcome::apply_outcome,
            stone_pose::{
                product_shot_for_view, push_stone_pose_to_controls, store_product_shot,
                with_corners, write_product_shot,
            },
        },
        render_jobs::view::session::{self, EndReason},
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
    settings::{
        LightingPreset as SavedLightingPreset, SettingsFile, SettingsPersister,
        model::LightingValues,
    },
};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::camera::FACE_UP_PITCH, render_setup::StonePose,
    renderer::env_map::EnvironmentMap,
};
use pleochroma_solid::preview::camera::{Framing, orbit_distance_bounds_in};
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};

/// What applying a saved lighting does to the render context's HDR environment map.
///
/// A saved lighting is a complete look, so one WITHOUT a map clears any loaded map (the lighting
/// rig it names comes back), the same as choosing a rig; old presets without a map path meant
/// "no map" too. One WITH a map loads it. A map that could not be reloaded (`Err`: the file
/// moved or was deleted) leaves the current environment untouched.
pub(super) fn apply_environment(
    ctx: &mut RenderContext,
    loaded: Option<&Result<Arc<EnvironmentMap>, String>>,
    path: Option<&str>,
) {
    match (loaded, path) {
        (Some(Ok(map)), Some(path)) => ctx.set_env_map(Arc::clone(map), path),
        (None, _) => ctx.clear_env_map(),
        // A map that could not be reloaded, or a decoded map with no path to name it, leaves
        // the environment as it is.
        _ => {}
    }
}

/// The turn belongs to the map. A saved lighting whose map could not be reloaded keeps the
/// current map, so it also keeps that map's current turn and camera switch: they replace the
/// ones in `values`, which are then applied, persisted and shown as usual. The queued export
/// follows the same rule (`render_export::queue`).
pub(super) fn keep_current_turn(values: &mut LightingValues, ctx: &RenderContext) {
    values.env_map_yaw_deg = ctx.hdr_yaw.to_degrees().rem_euclid(360.0) + 0.0;
    values.env_map_follows_camera = ctx.follows.hdr_follows_camera;
}

/// Applies the preset with key `id` (`SavedLightingPreset::key`) from the settings store's current preset list (the list the UI's
/// `lighting_presets` model is built from): pushes its fields into `RenderContext`, setting
/// `dirty` so the render restarts, mirrors them into the UI controls, and persists them as the
/// current settings so the look survives a restart.
///
/// The camera pose is restored only when the preset carries one (`camera_yaw`/`camera_pitch`
/// both `Some`). The HDR environment map is part of the look: a preset without one clears any
/// loaded map ([`apply_environment`]). A preset with `product_shot` (the built-in "Presentation")
/// then lays the stone out like the Product Shot button, for the design on screen: the stone
/// faces the camera on the tray, the camera drops to the product-shot elevation and the pan
/// places the stone (`stone_pose::product_shot`). The corners of the stone are measured on a
/// worker, so the lighting and the pose land together, shortly after the click.
pub(super) fn setup_apply_lighting_preset_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx_apply = render_ctx.clone();
    let settings_store_apply = settings_store.clone();
    let mesh_bounding_radius_apply = mesh_bounding_radius.clone();
    let preview_state_apply = Arc::clone(preview_state);
    let ui_weak_apply = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_apply_lighting_preset(move |id: SharedString| {
            let Some(ui) = ui_weak_apply.upgrade() else {
                return;
            };
            let snapshot = settings_store_apply.snapshot();
            let Some(preset) = snapshot.preset_by_id(&id).cloned() else {
                return;
            };
            start_apply(
                &ui,
                PresetApply {
                    render_ctx: render_ctx_apply.clone(),
                    settings_store: settings_store_apply.clone(),
                    mesh_bounding_radius: mesh_bounding_radius_apply.clone(),
                    preview_state: preview_state_apply.clone(),
                    preset,
                },
            );
        });
}

/// What applying a saved lighting needs once its HDR map, if it names one, is decoded.
pub(in crate::gui::render) struct PresetApply {
    pub(in crate::gui::render) render_ctx: Arc<Mutex<RenderContext>>,
    pub(in crate::gui::render) settings_store: Arc<SettingsPersister>,
    pub(in crate::gui::render) mesh_bounding_radius: Arc<Mutex<f64>>,
    pub(in crate::gui::render) preview_state: Arc<SolidPreviewState>,
    pub(in crate::gui::render) preset: SavedLightingPreset,
}

/// Starts applying a saved lighting. A preset with a map decodes it on the HDR worker, so the
/// window never waits on the file, and the whole look (light, camera, map, path, controls) is
/// applied together when the map lands, while it is the newest accepted choice ([`MapChoice`]).
/// A refused request changes nothing, a shown job view included. A preset without a map
/// applies at once.
fn start_apply(ui: &MainWindow, apply: PresetApply) {
    // The cutter chose a lighting: a job's view ends first and puts the cutter's own look back.
    let choose = || {
        session::end(ui, EndReason::LightingChosen);
        MapChoice::take()
    };
    let Some(path) = apply.preset.env_map_path.clone() else {
        let choice = choose();
        measure_and_finish(ui, apply, None, choice);
        return;
    };
    let queued = decode_chosen(
        ui,
        MapUse::Choice,
        &path,
        choose,
        move |ui, choice, answer| {
            measure_and_finish(ui, apply, Some(answer), choice);
        },
    );
    if let Err(reason) = queued {
        show_toast(
            ui,
            &format!("The lighting was not applied. {reason}"),
            MessageKind::Warning,
        );
    }
}

/// Lands the lighting. One that is a product shot first has the corners of the stone measured;
/// the choice itself says whether it is still wanted then.
fn measure_and_finish(
    ui: &MainWindow,
    apply: PresetApply,
    answer: Option<Result<Arc<EnvironmentMap>, String>>,
    choice: MapChoice,
) {
    if !apply.preset.flags.product_shot {
        choice.land(ui, move |ui, arrival| {
            finish_apply(ui, &apply, answer.as_ref(), None, arrival);
        });
        return;
    }
    let render_ctx = Arc::clone(&apply.render_ctx);
    with_corners(ui, &render_ctx, Asked::always(), move |ui, corners| {
        choice.land(ui, move |ui, arrival| {
            land_measured(ui, &apply, answer.as_ref(), corners, arrival);
        });
    });
}

/// What a measured lighting does when it lands: without the corners the light, the map and the
/// look are applied and the pose is left as it is.
pub(super) fn land_measured(
    ui: &MainWindow,
    apply: &PresetApply,
    map: Option<&Result<Arc<EnvironmentMap>, String>>,
    corners: Result<Vec<Vec3>, Lost>,
    arrival: Arrival,
) {
    match corners {
        Ok(corners) => finish_apply(ui, apply, map, Some(&corners), arrival),
        Err(lost) => {
            finish_apply(ui, apply, map, None, arrival);
            show_toast(
                ui,
                &lost.sentence("Product Shot could not measure the stone"),
                MessageKind::Warning,
            );
        }
    }
}

/// The zoom a saved lighting brings: fitted to the stone, the saved distance within the live
/// limits, or none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Framed {
    Fit(Framing),
    Kept(f32),
    AsIs,
}

/// A built-in view (the Grading tray) is framed to the stone like Fit: its stored distance suits
/// one stone only. A view the cutter saved keeps its own distance, limited to the zoom range of
/// the live orbit camera. At most one of `fit` and `limits` is called.
pub(super) fn framed(
    built_in: bool,
    distance: Option<f32>,
    fit: impl FnOnce() -> Framing,
    limits: impl FnOnce() -> (f32, f32),
) -> Framed {
    match distance {
        None => Framed::AsIs,
        Some(_) if built_in => Framed::Fit(fit()),
        Some(distance) => {
            let (near, far) = limits();
            Framed::Kept(distance.clamp(near, far))
        }
    }
}

/// Applies the visible light and map together. A failed map keeps the normal environment, or
/// the live one if no design lighting had covered it.
fn apply_visible_lighting(
    ctx: &mut RenderContext,
    values: &mut LightingValues,
    rig: pleochroma::optics::LightingPreset,
    env_map_result: Option<&Result<Arc<EnvironmentMap>, String>>,
    path: Option<&str>,
    normal: Option<&NormalEnvironment>,
) {
    if let Some(normal) = normal {
        normal.restore(ctx, values);
    } else {
        if matches!(env_map_result, Some(Err(_))) {
            keep_current_turn(values, ctx);
        }
        apply_environment(ctx, env_map_result, path);
    }
    apply_values_to_context(ctx, values, rig);
}

/// Works out a preset's framing before the caller locks the context.
fn frame_preset(ui: &MainWindow, apply: &PresetApply, values: &mut LightingValues) -> Framed {
    let render_ctx = &apply.render_ctx;
    let framing = framed(
        apply.preset.flags.built_in,
        values.camera_distance,
        || fit_view::fit_distance(ui, render_ctx, &apply.mesh_bounding_radius),
        || {
            let (radius, band) = fit_view::fit_basis(ui, render_ctx, &apply.mesh_bounding_radius);
            orbit_distance_bounds_in(radius, band)
        },
    );
    if let Framed::Fit(framing) = framing {
        values.camera_distance = Some(framing.distance);
    }
    framing
}

/// The second half of applying a saved lighting, once its HDR map (if it names one) is decoded
/// and, for a product shot, the `corners` of the stone are measured: lays out the whole look
/// together, persists it and tells the cutter. When a design opened since and shows its own
/// lighting (`arrival`), only the camera and pose are applied: the light and the map become the
/// normal lighting and wait behind the design's.
pub(in crate::gui::render) fn finish_apply(
    ui: &MainWindow,
    apply: &PresetApply,
    env_map_result: Option<&Result<Arc<EnvironmentMap>, String>>,
    corners: Option<&[Vec3]>,
    arrival: Arrival,
) {
    let covered = arrival == Arrival::Covered;
    let render_ctx_apply = &apply.render_ctx;
    let preset = &apply.preset;
    let lighting_preset =
        crate::gui::optics::offered_lighting::offered_from_label(&preset.lighting_rig);
    // The scene fields, each limited the way the live controls limit it, so a hand-edited
    // preset cannot feed the tracer nonsense.
    let mut values = preset.values().sanitised();
    let framing = frame_preset(ui, apply, &mut values);
    // A product-shot lighting lays the stone out like the Product Shot button: the pose and the
    // camera come from this design. `None` for a stone that closes no solid, which then keeps
    // its pose and camera.
    let shot = corners.and_then(|corners| product_shot_for_view(ui, render_ctx_apply, corners));

    let failed_newest = arrival == Arrival::Newest && matches!(env_map_result, Some(Err(_)));
    let normal = if failed_newest {
        design_lighting::normal_lighting_chosen(ui)
    } else {
        None
    };
    let applied_pose = {
        let mut ctx = RenderContext::lock(render_ctx_apply);
        if !covered {
            apply_visible_lighting(
                &mut ctx,
                &mut values,
                lighting_preset,
                env_map_result,
                preset.env_map_path.as_deref(),
                normal.as_ref(),
            );
        }
        match framing {
            // Fit's own distance is not clamped to the far end (see `fit_view::fit_distance`).
            Framed::Fit(framing) => {
                ctx.distance = framing.distance;
                ctx.frame_shift = framing.shift;
            }
            Framed::Kept(distance) => ctx.distance = distance,
            Framed::AsIs => {}
        }
        // Camera pose, only when the preset carries one; the pitch is clamped so a stored pose
        // stays in range.
        apply_camera_pose(&mut ctx, &values);
        if let Some(shot) = &shot {
            write_product_shot(&mut ctx, shot);
        }
        ctx.dirty = true;
        // A preset that moved the camera or the stone (a view, the Presentation shot, the
        // Grading tray) leaves the Solid raster at the old pose until it is redrawn.
        if matches!(framing, Framed::Fit(_))
            || shot.is_some()
            || values.camera_distance.is_some()
            || values.camera_pose().is_some()
            || values.pose_pan().is_some()
            || values.pose_stone_pose().is_some()
        {
            resubmit_at_current_pose(ui, &ctx, &apply.preview_state);
        }
        ctx.stone_pose
    };

    apply.settings_store.update(|s| {
        persist_preset_values(s, &values, preset, env_map_result);
        if normal.is_some() {
            values
                .env_map_path
                .as_deref()
                .unwrap_or_default()
                .clone_into(&mut s.settings.env_map_path);
        }
        if let Some(shot) = &shot {
            store_product_shot(&mut s.settings, shot);
        }
    });
    // The settings now hold this preset's look, so it is the cutter's normal lighting: a
    // design's own saved lighting that was showing is let go (it stays saved) instead of being
    // restored over this choice later. Not for an apply older than the latest opening: that
    // design's lighting (shown or still being looked up) stays.
    let restored_map_line = normal.map(NormalEnvironment::into_map_line);
    if arrival == Arrival::Newest && !failed_newest {
        drop(design_lighting::normal_lighting_chosen(ui));
    }
    // The app placed this camera, so the next design load frames its stone again.
    if let Framed::Fit(framing) = framing {
        fit_view::note_auto_framed(framing.distance);
    }

    // A view with a camera pose can change the Stone Pose; the STONE POSE group and the Live
    // view chip show the pose now in effect.
    if shot.is_some() || values.pose_stone_pose().is_some() {
        drop_typed(ui, &POSE_ANGLES);
    }
    push_stone_pose_to_controls(ui, applied_pose, false);
    if covered {
        let path = preset.env_map_path.as_deref();
        keep_applied_preset(ui, &preset.name, &values, path, env_map_result);
        return;
    }
    push_lighting_values_to_controls(ui, &values, lighting_preset);
    if let Some(line) = restored_map_line {
        show_map_line(ui, line);
    } else {
        show_environment_result(ui, preset, env_map_result);
    }
    let (text, kind) = apply_outcome(&preset.name, env_map_result);
    show_toast(ui, &text, kind);
}

/// Sets the camera pose when `values` carries one (a pose without a roll gets zero roll, one
/// without a pan centres the stone, one without a Stone Pose stands the stone as designed);
/// otherwise the current pose, pan and Stone Pose included, is kept.
pub(super) fn apply_camera_pose(ctx: &mut RenderContext, values: &LightingValues) {
    if let Some((yaw, pitch, roll)) = values.camera_pose() {
        ctx.yaw = yaw;
        ctx.pitch = pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH);
        ctx.camera_roll = roll;
    }
    if let Some(pan) = values.pose_pan() {
        ctx.camera_pan = pan;
    }
    if let Some(pose) = values.pose_stone_pose() {
        ctx.stone_pose = StonePose::from_array(pose);
    }
}

/// Writes an applied saved lighting into the settings file, so the applied look survives a
/// restart. The camera pose, Stone Pose and distance only when the preset carries a camera
/// view (a view without a Stone Pose stores the stone as designed); the environment
/// path follows `env_map_result` exactly as the render context does ([`apply_environment`]).
pub(super) fn persist_preset_values(
    s: &mut SettingsFile,
    values: &LightingValues,
    preset: &SavedLightingPreset,
    env_map_result: Option<&Result<Arc<EnvironmentMap>, String>>,
) {
    s.settings.light_yaw_deg = values.light_yaw_deg;
    s.settings.light_pitch_deg = values.light_pitch_deg;
    s.settings.exposure = values.exposure;
    s.settings.lighting_rig.clone_from(&values.lighting_rig);
    if let Some(distance) = values.camera_distance {
        s.settings.camera_distance = distance;
    }
    s.settings.surface_glare = values.surface_glare;
    s.settings.backdrop = values.backdrop;
    s.settings.head_shadow_deg = values.head_shadow_deg;
    s.settings.lighting_flags.stone_shadow = values.stone_shadow;
    s.settings.tray_reflection = values.tray_reflection;
    s.settings.env_map_yaw_deg = values.env_map_yaw_deg;
    s.settings.lighting_flags.env_map_follows_camera = values.env_map_follows_camera;
    if let Some((yaw, pitch, roll)) = values.camera_pose() {
        s.settings.camera_yaw = yaw;
        s.settings.camera_pitch = pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH);
        s.settings.camera_roll = roll;
    }
    if let Some(pan) = values.pose_pan() {
        s.settings.camera_pan = pan;
    }
    if let Some(pose) = values.pose_stone_pose() {
        s.settings.stone_pose = StonePose::from_array(pose).to_array();
    }
    match (env_map_result, preset.env_map_path.as_ref()) {
        (Some(Ok(_)), Some(path)) => s.settings.env_map_path.clone_from(path),
        // A saved lighting without a map means "no map": the rig comes back.
        (None, _) => s.settings.env_map_path.clear(),
        // A map that could not be reloaded leaves the current environment alone.
        (Some(_), _) => {}
    }
}

/// Mirrors the environment-map outcome of applying `preset` into the HDR map row: the row shows
/// the [`MapLine`] of the map, as a load by hand does, or the studio rig. A file that could not be
/// reloaded leaves the row as it is.
fn show_environment_result(
    ui: &MainWindow,
    preset: &SavedLightingPreset,
    env_map_result: Option<&Result<Arc<EnvironmentMap>, String>>,
) {
    match (env_map_result, preset.env_map_path.as_deref()) {
        (Some(Ok(map)), Some(path)) => show_map_line(ui, MapLine::loaded(map, path)),
        // The outcome toast ([`apply_outcome`]) says so; the status line keeps the map in use.
        // A loaded map always has the path that loaded it.
        (Some(Err(_)), _) | (Some(Ok(_)), None) => {}
        (None, _) => {
            // The preset carries no map, so a map loaded earlier is let go: a saved
            // lighting is a complete look, the same as choosing a rig.
            show_map_line(ui, MapLine::Studio);
            // Nothing still on its way (a decode of a design's saved map) may land
            // over this choice.
            design_lighting::env_map_chosen();
        }
    }
}
