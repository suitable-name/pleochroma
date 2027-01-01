//! Applies settings loaded from disk at startup ([`apply_loaded_settings`]).
//!
//! They go into the render context and the UI's own mirrored properties, with the
//! settings-value <-> UI-pill-index conversions that go with it (`bounces_index`,
//! `resolution_index`, `local_preview_scale_index`/`from_index`,
//! `local_compute_target_index`/`from_index`, `color_space_from_index`, `find_option_index`). It
//! also holds the option-list refreshers ([`refresh_lighting_preset_options`],
//! [`refresh_material_options`]) and [`is_c_axis_override_available`],
//! which a user-initiated callback shares. This lives apart from `gui::mod` to keep that file
//! small.

use crate::gui::messages::MessageKind;
use crate::{
    EditorModel, LibraryModel, LightingPresetItem, LightingRigRow, MainWindow, RemoteWorkerModel,
    SettingsModel, SolidPreviewModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        model_sync::{push_rows, sync_rows},
        optics::offered_lighting::{
            offered_from_label, rig_blurb, rig_group,
        },
        remote::live_compute_target_index,
        render::design_lighting::{MapLine, remember_map_path, show_map_line},
        show_toast,
    },
    settings::{
        LightingPreset as SavedLightingPreset, LocalComputeTarget, LocalPreviewScale, SettingsFile,
        model::{
            DEFAULT_MATERIAL, EXPOSURE_RANGE, LightingValues, PITCH_RANGE_RAD, clamp_head_shadow_deg,
            clamp_surface_glare, percent_from_surface_glare,
        },
    },
};
use pleochroma::{
    color::ColorSpace,
    render_setup::find_material,
    optics::{
        LightingPreset,
        materials::{GemMaterial, OpticalCharacter},
        raytracer::LightingModel,
    },
};
use pleochroma_editor::rating::lighting_short_name;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

mod material_options;
pub(in crate::gui) use material_options::{refresh_material_options, show_traced_material};
mod own_materials;
pub(in crate::gui) use own_materials::OwnMaterialsAtStart;
use own_materials::missing_material_notice;
mod saved_hdr;
#[cfg(test)]
pub(in crate::gui) use saved_hdr::land_saved_hdr;
use saved_hdr::reload_saved_hdr;
pub(in crate::gui) use saved_hdr::saved_hdr_failure_status;

/// Applies settings loaded from disk to the render context and to the models whose controls
/// mirror them.
///
/// The stone's size and render effects are the open design's, not the file's. Called once at the
/// start, before the render thread and the callbacks exist, so nothing reacts half-way.
///
/// Returns the name that replaced the remembered material, `None` when that was found or the
/// library may still hold it.
pub(super) fn apply_loaded_settings(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    loaded: &SettingsFile,
    own: &OwnMaterialsAtStart,
) -> Option<&'static str> {
    // The placeholder stone has no width of its own.
    crate::gui::render::stone_width::push_shown_width(ui, 0.0);
    let s = &loaded.settings;
    super::startup_ray::apply(ui, render_ctx, s);
    // The upload compression setting has no UI mirror: the connection layer reads it.
    crate::bridge::remote::remote_render::set_payload_choice(s.payload_encoding);
    // Parse the persisted lighting-rig label back into its enum here. `from_label` maps legacy
    // and unrecognized labels itself instead of resetting the user's choice (see
    // `pleochroma::optics::LightingPreset::from_label`).
    // A stored UV lamp falls back to the default rig in a build without `physical-color`.
    let lighting_preset = crate::gui::optics::offered_lighting::offered_from_label(&s.lighting_rig);

    // Resolve the persisted material once upfront so the render context, dropdown,
    // and UI defaults all agree on the effective name. A deleted custom material
    // must not leave mismatched state between context and UI.
    let material_options = ui.global::<ViewportModel>().get_material_options();
    let material_found = find_option_index(&material_options, &s.selected_material).is_some();
    let effective_material_name: &str = if material_found {
        &s.selected_material
    } else {
        DEFAULT_MATERIAL
    };

    apply_loaded_render_context(render_ctx, s, lighting_preset, effective_material_name);
    apply_loaded_ui_mirrors(ui, s, lighting_preset);

    show_traced_material(ui, effective_material_name);
    // The Stone tab's material facts for the library view's starting material.
    let (custom, custom_gem, custom_sg) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.custom_materials.clone(),
            ctx.custom_material_gem_data.clone(),
            ctx.custom_material_specific_gravity.clone(),
        )
    };
    crate::gui::editor::push_gem_card(
        ui,
        Some(effective_material_name),
        &custom,
        &custom_gem,
        &custom_sg,
    );
    let notice = missing_material_notice(&s.selected_material, material_found, own);
    let replaced = notice.as_ref().map(|_| DEFAULT_MATERIAL);
    if let Some(notice) = notice {
        show_toast(ui, &notice, MessageKind::Info);
    }
    // The crystal-axis control's enabled state depends on the STARTING material, so it is set
    // here too: `on_material_changed` only fires on a later change. `find_material` returns
    // `Option`, so a `None` falls back to Diamond for these two UI defaults only, the same way
    // `render::material::setup_material_changed_callback` does. Nothing that reaches the
    // tracer uses that fallback.
    let custom = RenderContext::custom_catalog(render_ctx);
    let starting_material = find_material(&custom, effective_material_name);
    ui.global::<SettingsModel>()
        .set_c_axis_override_available(starting_material.is_some_and(is_c_axis_override_available));
    // The RI-tolerance filter default is pushed here for the same reason: without it, a
    // session restored on any starting material would show the `.slint` placeholder RI
    // until the material changes. The center starts at the loaded material's index; turning
    // RI Match on takes the index of the material on screen then.
    let ri_default = starting_material.map_or_else(
        || crate::bridge::preview_render::material_ri_at_sodium_d(&GemMaterial::diamond()),
        crate::bridge::preview_render::material_ri_at_sodium_d,
    );
    // `ri_default` is an f64; Slint's `float` property type is f32 -- a lossy but
    // harmless narrowing for a display/filter-default value in the 1.0-3.0 RI range.
    let ri_default_f32 = pleochroma::cast::f64_to_f32(ri_default);
    ui.global::<LibraryModel>()
        .set_ri_material_default(ri_default_f32);
    ui.global::<LibraryModel>()
        .set_ri_tolerance_center(ri_default_f32);

    // Reload the last-loaded HDR environment map, if any. This runs before any callback is
    // wired up, so a failure here only toasts. `s.env_map_path` is kept either way, so a
    // transient failure (an unmounted drive, say) does not forget the path.
    // The file dialog opens where the last map was, also when that map cannot be read now.
    remember_map_path(&s.env_map_path);
    show_map_line(ui, MapLine::Studio);
    if !s.env_map_path.is_empty() {
        reload_saved_hdr(ui, render_ctx, &s.env_map_path);
    }
    replaced
}

/// Whether the start stores the default material in place of the remembered one.
///
/// Only for a replaced name that cannot exist any more, in a library that is not temporary:
/// otherwise storing it would forget the cutter's choice for a passing fault.
#[must_use]
pub(in crate::gui) const fn stores_fallback(
    replaced: bool,
    may_exist: bool,
    temporary: bool,
) -> bool {
    replaced && !may_exist && !temporary
}

/// The `RenderContext` half of [`apply_loaded_settings`]: writes every
/// render-context field the settings load restores. Split out to keep
/// [`apply_loaded_settings`] under clippy's length lint.
///
/// `material_name` is the caller's already-resolved effective name, never the
/// raw persisted value, so this cannot reintroduce stale-name mismatches.
fn apply_loaded_render_context(
    render_ctx: &Arc<Mutex<RenderContext>>,
    s: &crate::settings::model::AppSettings,
    lighting_preset: LightingPreset,
    material_name: &str,
) {
    let mut ctx = RenderContext::lock(render_ctx);
    ctx.target_samples = s.target_samples;
    ctx.width = s.render_width;
    ctx.height = s.render_height;
    ctx.max_bounces = s.max_bounces;
    // Clamped the same way the live exposure handler does -- a hand-edited or stale settings
    // file could otherwise carry an out-of-range value straight into the render loop,
    // which every live-drag path already refuses to do.
    ctx.exposure = s.exposure.clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
    // The stone's size and render effects (inclusion haze, crystal axis, frosted girdle, edge
    // rounding) belong to the open design, so the render context keeps its built-in defaults
    // here. The settings file's app-level values are read only by
    // `AppSettings::legacy_stone_defaults`, the one-shot migration onto the first design opened.
    ctx.light_yaw = s.light_yaw_deg.to_radians();
    ctx.light_pitch = s
        .light_pitch_deg
        .to_radians()
        .clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1);
    ctx.lighting_preset = lighting_preset;
    ctx.yaw = s.camera_yaw;
    ctx.pitch = crate::gui::render::camera_lighting::wrap_pitch(s.camera_pitch);
    ctx.camera_roll = crate::gui::render::camera_lighting::wrap_pitch(s.camera_roll);
    // Limited to what a renderer accepts; a damaged component centres the stone on that axis.
    ctx.camera_pan = crate::settings::model::clamp_camera_pan(s.camera_pan);
    // The Stone Pose stored with the camera pose, limited to its ranges.
    ctx.stone_pose = pleochroma::render_setup::StonePose::from_array(s.stone_pose);
    // Clamped with the live orbit camera's bounds. This runs once at startup, before any
    // design has changed the live bounding radius, so the default radius is the live value.
    let (min_distance, max_distance) = crate::gui::render::camera_lighting::orbit_distance_bounds(
        crate::gui::solid_preview::preview_state::DEFAULT_MESH_BOUNDING_RADIUS,
    );
    ctx.distance = s.camera_distance.clamp(min_distance, max_distance);
    ctx.material_name = material_name.to_string();
    ctx.switches.denoise_enabled = s.lighting_flags.denoise_enabled;
    ctx.backdrop = s.backdrop;
    ctx.surface_glare = clamp_surface_glare(s.surface_glare);
    ctx.switches.stone_shadow = s.lighting_flags.stone_shadow;
    ctx.tray_reflection = crate::settings::model::clamp_tray_reflection(s.tray_reflection);
    ctx.head_shadow_deg = clamp_head_shadow_deg(s.head_shadow_deg);
    // The HDR map's turn: wrapped, and a damaged value reads as the map as loaded.
    let hdr = pleochroma::renderer::env_map::HdrOrientation {
        yaw: s.env_map_yaw_deg.to_radians(),
        follows_camera: s.lighting_flags.env_map_follows_camera,
    }
    .sanitized();
    ctx.hdr_yaw = hdr.yaw;
    ctx.follows.hdr_follows_camera = hdr.follows_camera;
    // The cutter's faceting machine (a per-user preference, never in a design).
    ctx.set_faceting_machine(s.faceting_machine.to_machine());
    // Local preview and the live compute targets. `camera_moving` keeps its default
    // (`false`): `gui::remote::poll_tick` derives it from camera polling within the first
    // tick after the window opens, so a settings file has no say in it.
    ctx.local_preview_scale = s.local_preview_scale;
    ctx.live_compute_target = s.live_compute_target;
    ctx.local_compute_target = s.local_compute_target;
    // The Preferences switch for adaptive sampling of a still view (off by default).
    ctx.options.adaptive_viewport = s.viewport_flags.adaptive_viewport;
    ctx.options.path_cache_viewport = s.viewport_flags.path_cache_viewport;
    // The Preferences switch for instant lighting changes in the Ray-Traced view (off by default).
    ctx.options.instant_lighting = s.viewport_flags.instant_lighting;
    ctx.dirty = true;
}

/// The HDR map's turn (sanitized as the render loop reads it) and its follow-the-camera switch.
fn apply_loaded_env_map_mirrors(ui: &MainWindow, s: &crate::settings::model::AppSettings) {
    ui.global::<SettingsModel>().set_env_map_yaw_deg(
        pleochroma::renderer::env_map::HdrOrientation {
            yaw: s.env_map_yaw_deg.to_radians(),
            follows_camera: false,
        }
        .sanitized()
        .yaw
        .to_degrees(),
    );
    ui.global::<SettingsModel>()
        .set_env_map_follows_camera(s.lighting_flags.env_map_follows_camera);
}

/// Shows every value of the settings file that a control mirrors: the models of the settings, the
/// library, the Solid view, the editor and the viewport.
fn apply_loaded_ui_mirrors(
    ui: &MainWindow,
    s: &crate::settings::model::AppSettings,
    lighting_preset: LightingPreset,
) {
    push_quality_controls(ui, s);
    ui.global::<SettingsModel>()
        .set_preview_size_val(s.preview_size as f32);
    ui.global::<SettingsModel>()
        .set_thumbnail_renderer_index(i32::from(s.thumbnail_renderer.index()));
    crate::gui::batch::preview::apply_thumbnail_backdrop(ui, s.thumbnail_backdrop);
    ui.global::<SettingsModel>()
        .set_preview_spp_val(s.preview_spp as f32);
    // Clamped identically to `apply_loaded_render_context`'s own write into
    // `RenderContext` (same bounds the live handlers use) -- so a hand-edited or
    // stale out-of-range value shows the slider at the value ACTUALLY being traced,
    // not the raw unclamped figure the file happened to carry.
    ui.global::<SettingsModel>()
        .set_exposure_val(s.exposure.clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1));
    ui.global::<SettingsModel>()
        .set_backdrop_index(s.backdrop.index());
    ui.global::<SettingsModel>()
        .set_surface_glare_pct(percent_from_surface_glare(s.surface_glare));
    ui.global::<SettingsModel>()
        .set_head_shadow_deg(clamp_head_shadow_deg(s.head_shadow_deg));
    ui.global::<SettingsModel>()
        .set_stone_shadow(s.lighting_flags.stone_shadow);
    ui.global::<SettingsModel>().set_tray_reflection_pct(
        crate::settings::model::percent_from_tray_reflection(s.tray_reflection),
    );
    crate::gui::render::stone_pose::push_stone_pose_to_controls(
        ui,
        pleochroma::render_setup::StonePose::from_array(s.stone_pose),
        false,
    );
    apply_loaded_env_map_mirrors(ui, s);
    // (The stone effects and width controls show the open design's values, not the file's.)
    ui.global::<SettingsModel>()
        .set_local_preview_scale_index(local_preview_scale_index(s.local_preview_scale));
    ui.global::<SettingsModel>()
        .set_live_compute_target_index(live_compute_target_index(s.live_compute_target));
    ui.global::<SettingsModel>()
        .set_local_compute_target_index(local_compute_target_index(s.local_compute_target));
    ui.global::<SettingsModel>()
        .set_contribute_to_final_picture(s.remote_flags.contribute_to_final_picture);
    // The tilt-video section opens with the settings of its last run, and the Render & Output
    // tab shows the remembered output defaults (the still export dialog seeds itself each time
    // it opens). This also sets the section's compute pill from the persisted choice.
    crate::gui::render::output_defaults::seed_tilt_dialog(ui, s);
    crate::gui::render::output_defaults::publish_summaries(
        ui,
        &s.output.clone().sanitised(),
        s.tilt_video_compute_target,
    );
    ui.global::<SettingsModel>()
        .set_light_yaw_deg(s.light_yaw_deg);
    // Clamped like `ctx.light_pitch` in `apply_loaded_render_context`, so the slider shows
    // the pitch the render loop uses (`PITCH_RANGE_RAD`, the live drag's bound).
    ui.global::<SettingsModel>().set_light_pitch_deg(
        s.light_pitch_deg
            .to_radians()
            .clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1)
            .to_degrees(),
    );
    // Restore the library panel's collapsed/expanded state.
    ui.global::<LibraryModel>()
        .set_panel_collapsed(s.panel_flags.library_panel_collapsed);
    // The picture always starts in Solid mode (0), whatever
    // `AppSettings::solid_view_mode` remembers. The stored value is kept and still follows
    // the user's in-session choice; it is only not applied at startup. 0 is also the
    // property's default, so this normally fires no `changed` handler.
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    // The editor's auto-solve budget (`gui::editor::auto_solve`).
    ui.global::<EditorModel>()
        .set_auto_solve_budget_ms(i32::try_from(s.editor_auto_solve_budget_ms).unwrap_or(i32::MAX));
    ui.global::<ViewportModel>()
        .set_selected_lighting_index(lighting_preset.index());
    // The rig table (names, picture kind, group, blurb, Studio and Stone Shadow flags of every
    // rig, in `LightingPreset::ALL` order): the viewport's rig menu, the Lighting tab's rig card
    // and the gallery all read it.
    push_lighting_rig_tables(ui);
    // The two viewport hints the cutter has dealt with (shown once; never reset by a tab reset).
    ui.global::<ViewportModel>()
        .set_gestures_seen(s.panel_flags.gestures_seen);
    ui.global::<ViewportModel>()
        .set_figures_folded(s.panel_flags.figures_folded);
    // File > Open Recent (`MainWindow.recent_native_files`, a root property of `ui/app.slint`)
    // and the start card (`RecentDesignsModel`).
    // `gui::editor::native_io` keeps it current on every Save and Open through the same
    // `SettingsPersister` snapshot seeded from `s`, so the list on screen matches the list
    // written on exit. This seeds it once, before those callbacks are wired.
    crate::gui::recent_designs::push(ui, &s.recent_native_files);
}

/// Whether the crystal-axis orientation override has any effect on
/// `material` -- `false` for an isotropic material (Diamond, Spinel, Cubic Zirconia,
/// and any custom material with `birefringence_delta == 0.0`), whose optic axis is
/// physically meaningless: there is no birefringence to orient. Drives
/// `SettingsModel.c_axis_override_available`, which the side panel uses to grey
/// out the control and explain why, rather than silently letting the user drag a
/// slider that does nothing.
pub(in crate::gui) fn is_c_axis_override_available(material: &GemMaterial) -> bool {
    material.optical_character != OpticalCharacter::Isotropic
}

/// Index of the bounce choice that `bounces` highlights, or -1 for any other value.
///
/// The choices are 4, 8, 12, 24, 64, 128 at 0 to 5. For -1 the list shows the number as a custom
/// one. The stored `max_bounces` is never changed by this.
fn bounces_index(bounces: u32) -> i32 {
    crate::settings::model::exact_bounce_index(bounces)
}

/// Pushes every Render & Output tab value of `s` into the render context and the controls
/// that mirror it: the live quality, the compute targets, the denoise switch, the output
/// defaults and the library thumbnail values. Used after "Reset this tab"; start-up has its
/// own two halves above. Like the live handlers, an actual live-compute change releases a
/// settled remote epoch.
pub(in crate::gui) fn apply_render_output_settings(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    s: &crate::settings::model::AppSettings,
) {
    super::startup_ray::apply(ui, render_ctx, s);
    {
        let mut ctx = RenderContext::lock(render_ctx);
        ctx.target_samples = s.target_samples;
        ctx.width = s.render_width;
        ctx.height = s.render_height;
        ctx.max_bounces = s.max_bounces;
        ctx.local_preview_scale = s.local_preview_scale;
        ctx.local_compute_target = s.local_compute_target;
        if ctx.live_compute_target != s.live_compute_target {
            if ctx.remote.active || ctx.live_epoch.is_some() {
                ctx.release_remote();
            }
            ctx.live_compute_target = s.live_compute_target;
        }
        ctx.switches.denoise_enabled = s.lighting_flags.denoise_enabled;
        ctx.redisplay_requested = true;
        ctx.dirty = true;
    }
    let settings = ui.global::<SettingsModel>();
    push_quality_controls(ui, s);
    settings.set_preview_size_val(s.preview_size as f32);
    settings.set_thumbnail_renderer_index(i32::from(s.thumbnail_renderer.index()));
    crate::gui::batch::preview::apply_thumbnail_backdrop(ui, s.thumbnail_backdrop);
    settings.set_preview_spp_val(s.preview_spp as f32);
    settings.set_local_preview_scale_index(local_preview_scale_index(s.local_preview_scale));
    settings.set_live_compute_target_index(live_compute_target_index(s.live_compute_target));
    settings.set_local_compute_target_index(local_compute_target_index(s.local_compute_target));
    settings.set_contribute_to_final_picture(s.remote_flags.contribute_to_final_picture);
    ui.global::<RemoteWorkerModel>()
        .set_denoise_enabled(s.lighting_flags.denoise_enabled);
    crate::gui::render::output_defaults::seed_tilt_dialog(ui, s);
    crate::gui::render::output_defaults::publish_summaries(
        ui,
        &s.output.clone().sanitised(),
        s.tilt_video_compute_target,
    );
}

/// Pushes the live-view quality of `s` into the Render tab's controls: the Target Samples slider,
/// the resolution and bounce lists, and the preset tile. Used after a preset is picked; the render
/// context is the caller's.
pub(in crate::gui) fn push_quality_controls(
    ui: &MainWindow,
    s: &crate::settings::model::AppSettings,
) {
    push_sample_controls(ui, s.target_samples);
    push_resolution_controls(ui, s.render_width, s.render_height);
    push_bounce_controls(ui, s.max_bounces);
    ui.global::<SettingsModel>()
        .set_quality_preset_index(s.quality_preset_shown().index());
}

pub(in crate::gui) fn push_sample_controls(ui: &MainWindow, samples: u32) {
    let model = ui.global::<SettingsModel>();
    let safe_count = u16::try_from(samples).unwrap_or(u16::MAX);
    model.set_target_samples_count(i32::from(safe_count));
    model.set_target_samples_exponent(f32::from(safe_count.max(1)).log2());
}

pub(in crate::gui) fn push_resolution_controls(ui: &MainWindow, width: u32, height: u32) {
    let model = ui.global::<SettingsModel>();
    model.set_resolution_index(resolution_index(width, height));
    model.set_resolution_width(i32::try_from(width).unwrap_or(i32::MAX));
    model.set_resolution_height(i32::try_from(height).unwrap_or(i32::MAX));
}

pub(in crate::gui) fn push_bounce_controls(ui: &MainWindow, bounces: u32) {
    let model = ui.global::<SettingsModel>();
    model.set_bounce_index(bounces_index(bounces));
    model.set_bounce_count(i32::try_from(bounces).unwrap_or(i32::MAX));
}

/// Index of an exact resolution preset, or the custom display.
const fn resolution_index(width: u32, height: u32) -> i32 {
    match (width, height) {
        (640, 480) => 0,
        (800, 600) => 1,
        (1280, 720) => 2,
        (1920, 1080) => 3,
        _ => -1,
    }
}

/// Reverse of the mapping baked into the Render tab's "Motion Preview
/// Resolution" pill selector (Off/Half/Quarter at indices 0-2) -- same fixed-list
/// treatment as `resolution_index` above, used to seed the pill at startup from a
/// persisted `LocalPreviewScale`.
const fn local_preview_scale_index(scale: LocalPreviewScale) -> i32 {
    match scale {
        LocalPreviewScale::Off => 0,
        LocalPreviewScale::Half => 1,
        LocalPreviewScale::Quarter => 2,
    }
}

/// Inverse of [`local_preview_scale_index`]: what `on_local_preview_scale_changed`
/// (in `render::quality`) converts the pill's clicked index back into. Falls back to `Off`
/// for anything outside `0..=2`, which the pill can never send.
pub(in crate::gui) const fn local_preview_scale_from_index(index: i32) -> LocalPreviewScale {
    match index {
        1 => LocalPreviewScale::Half,
        2 => LocalPreviewScale::Quarter,
        _ => LocalPreviewScale::Off,
    }
}

/// Reverse of the mapping baked into the Render tab's "Local Compute" pill
/// selector (CPU/CPU+GPU/GPU only at indices 0-2) -- same fixed-list treatment as
/// `local_preview_scale_index` above, used to seed the pill at startup from a
/// persisted `LocalComputeTarget`.
const fn local_compute_target_index(target: LocalComputeTarget) -> i32 {
    match target {
        LocalComputeTarget::Cpu => 0,
        LocalComputeTarget::CpuGpu => 1,
        LocalComputeTarget::Gpu => 2,
    }
}

/// Inverse of [`local_compute_target_index`]: what `on_local_compute_target_changed` (in
/// `render::quality`) converts the pill's clicked index back into. Falls back to `CpuGpu`,
/// matching `LocalComputeTarget::default()`, for anything outside `0..=2`.
pub(in crate::gui) const fn local_compute_target_from_index(index: i32) -> LocalComputeTarget {
    match index {
        0 => LocalComputeTarget::Cpu,
        2 => LocalComputeTarget::Gpu,
        _ => LocalComputeTarget::CpuGpu,
    }
}

/// Finds `needle`'s index in a Slint `[string]` model, to restore `ComboBox` selections
/// (material, lighting rig) from persisted names. Returns `None` when the name is absent,
/// for example a deleted custom material.
///
/// Case-insensitive, like the other material and lighting name lookups (`find_material`).
#[must_use]
pub(in crate::gui) fn find_option_index(
    options: &ModelRc<SharedString>,
    needle: &str,
) -> Option<i32> {
    (0..options.row_count()).find_map(|i| {
        let matches = options
            .row_data(i)
            .is_some_and(|s| s.as_str().eq_ignore_ascii_case(needle));
        matches.then_some(i).and_then(|row| i32::try_from(row).ok())
    })
}

/// Brings `ViewportModel.lighting_presets` up to the settings store's preset list, changing the
/// model in place so the rows of the Lighting tab keep the keyboard. Called after startup load
/// and after every create, rename, delete and export choice.
pub(in crate::gui) fn refresh_lighting_preset_options(
    ui: &MainWindow,
    presets: &[SavedLightingPreset],
) {
    let items: Vec<LightingPresetItem> = presets
        .iter()
        .map(|p| LightingPresetItem {
            id: p.key().into(),
            name: p.name.clone().into(),
            built_in: p.flags.built_in,
            export_usable: p.flags.export_usable,
            has_env_map: p.env_map_path.is_some(),
            // Not export-dialog state -- see `LightingPresetItem.selected`'s own doc
            // comment; this list is the Lighting tab's, which never reads it.
            selected: false,
        })
        .collect();
    let kinds: Vec<i32> = presets
        .iter()
        .map(|p| offered_from_label(&p.lighting_rig).index())
        .collect();
    let design_index = crate::gui::render::design_lighting::design_values()
        .map_or(-1, |values| design_preset_index(presets, &values));
    let viewport = ui.global::<ViewportModel>();
    sync_rows(
        &viewport.get_lighting_presets(),
        items,
        |row| row.id.clone(),
        |model| viewport.set_lighting_presets(model),
    );
    push_rows(&viewport.get_lighting_preset_kinds(), kinds, |model| {
        viewport.set_lighting_preset_kinds(model);
    });
    viewport.set_design_lighting_preset(design_index);
}

/// Index into `presets` of the first saved lighting whose lighting fields equal `design`'s (the
/// camera pose and the export flag are not compared), or -1 when none does or no design lighting
/// is remembered. Feeds `ViewportModel.design_lighting_preset`.
#[must_use]
pub(in crate::gui) fn design_preset_index(
    presets: &[SavedLightingPreset],
    design: &LightingValues,
) -> i32 {
    presets
        .iter()
        .position(|p| same_lighting(design, &p.values()))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1)
}

/// Whether `a` and `b` set the same light: every lighting field equal (floats within a
/// thousandth), the camera pose ignored.
fn same_lighting(a: &LightingValues, b: &LightingValues) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= 1e-3;
    a.lighting_rig == b.lighting_rig
        && close(a.light_yaw_deg, b.light_yaw_deg)
        && close(a.light_pitch_deg, b.light_pitch_deg)
        && close(a.exposure, b.exposure)
        && close(a.surface_glare, b.surface_glare)
        && a.backdrop == b.backdrop
        && close(a.head_shadow_deg, b.head_shadow_deg)
        && a.stone_shadow == b.stone_shadow
        && close(a.tray_reflection, b.tray_reflection)
        && a.env_map_path == b.env_map_path
        && close(a.env_map_yaw_deg, b.env_map_yaw_deg)
        && a.env_map_follows_camera == b.env_map_follows_camera
}

/// The row of `preset` in `ViewportModel.lighting_rigs`: every field comes from the preset
/// and its tables (`gui::optics::offered_lighting`), so a rig has one row and one definition.
fn lighting_rig_row(preset: LightingPreset) -> LightingRigRow {
    LightingRigRow {
        full_name: SharedString::from(preset.title()),
        short_name: SharedString::from(lighting_short_name(preset)),
        blurb: SharedString::from(rig_blurb(preset)),
        kind: preset.index(),
        group: rig_group(preset),
        studio: preset.model() == LightingModel::Studio,
        stone_shadow: preset.tray_options_apply(),
        stays_with_viewer: preset.stays_with_viewer(),
    }
}

/// Fills `ViewportModel.lighting_rigs`, one row per offered `LightingPreset::ALL` entry in that
/// order (the index `lighting_changed` carries).
fn push_lighting_rig_tables(ui: &MainWindow) {
    let rows = crate::gui::optics::offered_lighting::offered_presets(
        crate::gui::optics::physics_state::PHYSICS_COLOR_UI,
    )
    .into_iter()
    .map(lighting_rig_row)
    .collect::<Vec<_>>();
    ui.global::<ViewportModel>()
        .set_lighting_rigs(ModelRc::new(VecModel::from(rows)));
}

/// Inverse of `export_dialog.slint`'s color space pill selector (sRGB, Display P3,
/// Rec.2020 at indices 0-2), with the same fallback as [`local_preview_scale_from_index`].
/// Falls back to `ColorSpace::Srgb`, index 0, for any value the pill can never send.
///
/// `ColorSpace::AcesCg` has no index: the picker does not offer it, because a scene-linear
/// space does not belong in an 8-bit PNG export (see `bridge::export_thread`).
pub(in crate::gui) const fn color_space_from_index(index: i32) -> ColorSpace {
    match index {
        1 => ColorSpace::DisplayP3,
        2 => ColorSpace::Rec2020,
        _ => ColorSpace::Srgb,
    }
}

#[cfg(test)]
mod tests;
