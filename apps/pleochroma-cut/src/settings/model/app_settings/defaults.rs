//! The serde default and clamp hooks of the remote-batch, search-limit and editor-layout
//! fields, and `Default for AppSettings`.

use super::{
    AppSettings, Backdrop, DEFAULT_C_AXIS_AZIMUTH_DEG, DEFAULT_C_AXIS_TILT_DEG,
    DEFAULT_CAMERA_DISTANCE, DEFAULT_CAMERA_PITCH, DEFAULT_CAMERA_YAW,
    DEFAULT_EDGE_ROUNDING_RADIUS, DEFAULT_EDITOR_AUTO_SOLVE_BUDGET_MS, DEFAULT_EDITOR_DOCK_WIDTH,
    DEFAULT_EDITOR_INSPECTOR_HEIGHT, DEFAULT_EXPORT_FILENAME_TEMPLATE, DEFAULT_EXPOSURE,
    DEFAULT_HEAD_SHADOW_DEG, DEFAULT_INCLUSION_SIGMA_S, DEFAULT_LIGHT_PITCH_DEG,
    DEFAULT_LIGHT_YAW_DEG, DEFAULT_LIGHTING_RIG, DEFAULT_LIVE_COMPUTE_TARGET,
    DEFAULT_LOCAL_COMPUTE_TARGET, DEFAULT_LOCAL_PREVIEW_SCALE, DEFAULT_MATERIAL,
    DEFAULT_MAX_BOUNCES, DEFAULT_PREVIEW_SIZE, DEFAULT_PREVIEW_SPP, DEFAULT_REMOTE_BATCH_LANES,
    DEFAULT_REMOTE_PREVIEW_BATCH_SIZE, DEFAULT_RENDER_HEIGHT, DEFAULT_RENDER_WIDTH,
    DEFAULT_SOLID_VIEW_MODE, DEFAULT_STONE_WIDTH_MM, DEFAULT_SURFACE_GLARE, DEFAULT_TARGET_SAMPLES,
    InterfaceSwitches, LayoutSwitches, LightingSwitches, MAX_REMOTE_BATCH_LANES,
    MAX_REMOTE_PREVIEW_BATCH_SIZE, MIN_REMOTE_BATCH_LANES, MIN_REMOTE_PREVIEW_BATCH_SIZE,
    PanelSwitches, ReferenceSwitches, RemoteSwitches, SectionSwitches, StoneSwitches,
    TiltVideoCompute, ToolSwitches, UiMode, ViewportSwitches,
};
use serde::Deserialize;
use std::collections::BTreeSet;

pub(super) const fn default_remote_batch_lanes() -> u32 {
    DEFAULT_REMOTE_BATCH_LANES
}

pub(super) const fn default_remote_preview_batch_size() -> u32 {
    DEFAULT_REMOTE_PREVIEW_BATCH_SIZE
}

/// Reads [`AppSettings::remote_preview_batch_size`] as a signed integer and limits it, like
/// [`deserialize_remote_batch_lanes`].
pub(super) fn deserialize_remote_preview_batch_size<'de, D>(
    deserializer: D,
) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = i64::deserialize(deserializer)?;
    let limited = raw.clamp(
        i64::from(MIN_REMOTE_PREVIEW_BATCH_SIZE),
        i64::from(MAX_REMOTE_PREVIEW_BATCH_SIZE),
    );
    Ok(u32::try_from(limited).unwrap_or(DEFAULT_REMOTE_PREVIEW_BATCH_SIZE))
}

/// Reads [`AppSettings::remote_batch_lanes`] as a signed integer and limits it, so a
/// hand-edited value outside `1..=32` (a negative one included) loads as the nearest
/// valid count instead of failing the whole settings file.
pub(super) fn deserialize_remote_batch_lanes<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = i64::deserialize(deserializer)?;
    let limited = raw.clamp(
        i64::from(MIN_REMOTE_BATCH_LANES),
        i64::from(MAX_REMOTE_BATCH_LANES),
    );
    Ok(u32::try_from(limited).unwrap_or(DEFAULT_REMOTE_BATCH_LANES))
}

/// Reads [`AppSettings::color_search_budget`] as a signed integer and brings it into the range
/// ([`crate::color_search::clamp_budget`]). A negative number gives the smallest budget, not
/// `0`, which would mean "no limit".
pub(super) fn deserialize_color_search_budget<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = i64::deserialize(deserializer)?;
    if raw < 0 {
        return Ok(crate::color_search::MIN_BUDGET);
    }
    Ok(crate::color_search::clamp_budget(
        u32::try_from(raw).unwrap_or(u32::MAX),
    ))
}

/// Reads [`AppSettings::plan_time_limit_secs`] as a signed integer and brings it into the range
/// ([`crate::plan_limit::clamp_limit_secs`]). A negative number gives the default limit, not
/// `0`, which would mean "no limit".
pub(super) fn deserialize_plan_time_limit_secs<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = i64::deserialize(deserializer)?;
    if raw < 0 {
        return Ok(crate::plan_limit::DEFAULT_LIMIT_SECS);
    }
    Ok(crate::plan_limit::clamp_limit_secs(
        u32::try_from(raw).unwrap_or(u32::MAX),
    ))
}

pub(super) const fn default_editor_auto_solve_budget_ms() -> u32 {
    DEFAULT_EDITOR_AUTO_SOLVE_BUDGET_MS
}

pub(super) const fn default_editor_dock_width() -> f32 {
    DEFAULT_EDITOR_DOCK_WIDTH
}

pub(super) const fn default_editor_inspector_height() -> f32 {
    DEFAULT_EDITOR_INSPECTOR_HEIGHT
}

pub(super) fn default_export_filename_template() -> String {
    DEFAULT_EXPORT_FILENAME_TEMPLATE.to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ray_trace: super::super::RaySettings::default(),
            target_samples: DEFAULT_TARGET_SAMPLES,
            render_width: DEFAULT_RENDER_WIDTH,
            render_height: DEFAULT_RENDER_HEIGHT,
            max_bounces: DEFAULT_MAX_BOUNCES,
            quality_preset: super::super::QualityPreset::default(),
            custom_quality: None,
            exposure: DEFAULT_EXPOSURE,
            light_yaw_deg: DEFAULT_LIGHT_YAW_DEG,
            light_pitch_deg: DEFAULT_LIGHT_PITCH_DEG,
            lighting_rig: DEFAULT_LIGHTING_RIG.to_string(),
            camera_yaw: DEFAULT_CAMERA_YAW,
            camera_pitch: DEFAULT_CAMERA_PITCH,
            camera_roll: 0.0,
            camera_pan: [0.0, 0.0],
            stone_pose: [0.0, 0.0, 0.0],
            camera_distance: DEFAULT_CAMERA_DISTANCE,
            selected_material: DEFAULT_MATERIAL.to_string(),
            remote: None,
            legacy_remote_workers: Vec::new(),
            backdrop: Backdrop::default(),
            surface_glare: DEFAULT_SURFACE_GLARE,
            head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
            tray_reflection: 0.0,
            inclusion_sigma_s: DEFAULT_INCLUSION_SIGMA_S,
            c_axis_tilt_deg: DEFAULT_C_AXIS_TILT_DEG,
            c_axis_azimuth_deg: DEFAULT_C_AXIS_AZIMUTH_DEG,
            edge_rounding_radius: DEFAULT_EDGE_ROUNDING_RADIUS,
            stone_width_mm: DEFAULT_STONE_WIDTH_MM,
            local_preview_scale: DEFAULT_LOCAL_PREVIEW_SCALE,
            live_compute_target: DEFAULT_LIVE_COMPUTE_TARGET,
            local_compute_target: DEFAULT_LOCAL_COMPUTE_TARGET,
            tilt_video_compute_target: TiltVideoCompute::Both,
            remote_batch_lanes: DEFAULT_REMOTE_BATCH_LANES,
            remote_preview_batch_size: DEFAULT_REMOTE_PREVIEW_BATCH_SIZE,
            plan_time_limit_secs: crate::plan_limit::DEFAULT_LIMIT_SECS,
            color_search_budget: crate::color_search::DEFAULT_BUDGET,
            color_search_max_elements: crate::color_search::DEFAULT_MAX_ELEMENTS,
            import_preview_choice: super::super::ImportPreviewChoice::Ask,
            payload_encoding: pleochroma_net::messages::adaptive::PayloadChoice::Auto,
            env_map_path: String::new(),
            env_map_yaw_deg: 0.0,
            preview_size: DEFAULT_PREVIEW_SIZE,
            thumbnail_renderer: pleochroma::renderer::engine::RenderEngine::default(),
            thumbnail_backdrop: Backdrop::Grey,
            preview_spp: DEFAULT_PREVIEW_SPP,
            export_directory: String::new(),
            last_import_directory: String::new(),
            export_filename_template: DEFAULT_EXPORT_FILENAME_TEMPLATE.to_string(),
            solid_view_mode: DEFAULT_SOLID_VIEW_MODE,
            editor_auto_solve_budget_ms: DEFAULT_EDITOR_AUTO_SOLVE_BUDGET_MS,
            editor_dock_width: DEFAULT_EDITOR_DOCK_WIDTH,
            editor_inspector_height: DEFAULT_EDITOR_INSPECTOR_HEIGHT,
            recent_native_files: Vec::new(),
            suppressed_confirmations: BTreeSet::new(),
            // A brand-new install: the simple interface, with the welcome tour still to
            // come. A settings file that merely lacks these keys is an EXISTING install
            // and loads the field defaults above instead (Advanced, tour done).
            ui_mode: UiMode::Simple,
            tutorials_completed: BTreeSet::new(),
            ui_scale_percent: 0,
            tilt_average_range_deg: super::default_tilt_average_range_deg(),
            path_cache_disk_limit_gb: super::DEFAULT_PATH_CACHE_DISK_LIMIT_GB,
            material_reference_sort_column: 0,
            material_reference_filter: 0,
            material_reference_query: String::new(),
            render_body_color_override: None,
            render_body_color_bands: None,
            render_body_color_variant: None,
            output: super::super::output_settings::OutputSettings::default(),
            design_panel_tab: 0,
            stone_folds_open: 0,
            update_check: pleochroma_update::UpdatePreferences::default(),
            faceting_machine: super::super::FacetingMachineSetting::default(),
            radv_scheduler_workaround: None,
            // A brand-new install: the groups' own defaults (the tour still to come, no old
            // per-app stone effects to carry over).
            lighting_flags: LightingSwitches::default(),
            stone_flags: StoneSwitches::default(),
            remote_flags: RemoteSwitches::default(),
            panel_flags: PanelSwitches::default(),
            section_flags: SectionSwitches::default(),
            layout_flags: LayoutSwitches::default(),
            ui_flags: InterfaceSwitches::default(),
            viewport_flags: ViewportSwitches::default(),
            tool_flags: ToolSwitches::default(),
            reference_flags: ReferenceSwitches::default(),
        }
    }
}
