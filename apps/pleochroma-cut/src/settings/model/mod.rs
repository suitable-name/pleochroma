//! Plain-data settings model: settings persistence and lighting presets.
//!
//! No dependency on Slint or any threading primitive: every type and method here is pure
//! data plus pure logic, exercised directly by unit tests. The `gui` modules are the only
//! place that bridges these types to Slint properties and render-thread state.
//!
//! Submodules: [`app_settings`] (`AppSettings`, persisted render and UI configuration),
//! [`worker`] (`PreviewScale`, `LocalPreviewScale`, `WorkerSettings`), [`remote_endpoint`]
//! (`RemoteEndpoint`, the single configured remote and its transfer preferences),
//! [`local_compute`] (`LocalComputeTarget`, the local CPU, CPU+GPU or GPU choice),
//! [`lighting_preset`] (`LightingPreset`, saveable lighting snapshots) and [`settings_file`]
//! (`SettingsFile`, the full on-disk document).

mod app_settings;
mod camera_pan;
#[cfg(test)]
mod doc_facts;
mod faceting_machine;
mod head_shadow;
mod import_preview;
mod lighting_preset;
pub mod lighting_values;
mod local_compute;
pub mod normalization;
mod output_settings;
mod parameter_defaults;
mod quality_preset;
mod radv_workaround;
mod ray_trace;
mod recent_files;
pub(in crate::settings) use recent_files::tidied as tidied_recent_files;
mod view_settings;
pub use ray_trace::RaySettings;
mod remote_endpoint;
mod settings_file;
mod surface_glare;
mod switches;
#[cfg(test)]
mod tests_batch_lanes;
#[cfg(test)]
mod tests_payload_encoding;
#[cfg(test)]
mod tests_preview_batch_size;
#[cfg(test)]
mod tests_remote;
mod tilt_range;
mod tray_reflection;
mod ui_preferences;
mod worker;

pub use app_settings::STONE_FOLD_BITS;
pub use app_settings::{
    DEFAULT_PATH_CACHE_DISK_LIMIT_GB,
    DEFAULT_REMOTE_PREVIEW_BATCH_SIZE, MAX_PATH_CACHE_DISK_LIMIT_GB, MAX_RECENT_NATIVE_FILES,
    MIN_PATH_CACHE_DISK_LIMIT_GB, clamp_path_cache_disk_limit_gb, clamp_remote_batch_lanes,
    clamp_remote_preview_batch_size, effective_remote_batch_lanes, offered_thumbnail_backdrop,
};
#[cfg(test)]
pub use app_settings::{DEFAULT_REMOTE_BATCH_LANES, GPU_REMOTE_BATCH_LANES};
pub use camera_pan::clamp_camera_pan;
pub use faceting_machine::FacetingMachineSetting;
pub use head_shadow::{
    DEFAULT_HEAD_SHADOW_DEG, clamp_head_shadow_deg, head_shadow_deg_from_slider,
};
pub use import_preview::ImportPreviewChoice;
#[cfg(test)]
pub use lighting_preset::PresetShadowFlags;
pub use lighting_preset::{LightingPreset, PresetFlags};
pub use lighting_values::{
    EXPOSURE_RANGE, FORMAT_VERSION, LightingValues, PITCH_RANGE_RAD,
    lighting_values_from_app_settings, write_lighting_into,
};
pub use local_compute::LocalComputeTarget;
pub use output_settings::{
    BOUNCE_LADDER, CUSTOM_VIDEO_RESOLUTION_INDEX, DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE,
    EXPORT_SAMPLES_EXPONENT_RANGE,
    LIVE_SAMPLES_EXPONENT_RANGE, MAX_EXPORT_BOUNCES, MAX_EXPORT_DIM, MIN_EXPORT_BOUNCES,
    MIN_EXPORT_DIM, MIN_VIDEO_DIM, OutputSettings, PREVIEW_SAMPLES_RANGE, PREVIEW_SIZE_RANGE,
    RemoteAvailability, SET_UP_COORDINATOR, STILL_SIZES, StillOutput, TiltPoseMetrics,
    TiltSweepMetrics, TiltVideoAccel, TiltVideoLabels, TiltVideoMetrics, TiltVideoOutput,
    bounce_index, clamp_exponent, clamp_target_noise_index, displayed_bounce_cap,
    exact_bounce_index, nearest_bounce_cap, output_size_problem, still_samples, still_size,
    still_size_preset, video_dimension,
};
pub use parameter_defaults::{LegacyStoneDefaults, ParameterTab, reset_tab};
pub use quality_preset::{QualityPreset, QualityValues};
pub use radv_workaround::{RadvWorkaroundChoice, should_ask as should_ask_radv_workaround};
pub use remote_endpoint::{ExportTransfer, LiveTransfer, RemoteEndpoint, TiltVideoCompute};
pub use settings_file::{Existing, SaveDone, SaveRefused, SettingsFile};
#[cfg(test)]
pub(in crate::settings) use settings_file::tests::{differing_keys, user_preset};
pub use surface_glare::{
    DEFAULT_SURFACE_GLARE, clamp_surface_glare, percent_from_surface_glare,
    surface_glare_from_percent,
};
pub use tray_reflection::{
    clamp_tray_reflection, percent_from_tray_reflection, tray_reflection_from_percent,
};
/// Serde `skip_serializing_if` helper of the sibling modules: a value at its type's default
/// (an off flag, a zero port, a zero reflectance) is left out of the stored file. Generic, so
/// no copy type is passed by reference through a concrete signature.
pub(super) fn is_default_value<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
pub use app_settings::{
    AppSettings, Backdrop, DEFAULT_MATERIAL, DEFAULT_LIGHT_PITCH_DEG, DEFAULT_LIGHT_YAW_DEG, DEFAULT_LIGHTING_RIG,
};
pub use lighting_preset::built_in_presets;
pub use ui_preferences::{UiMode, ui_scale_factor_text};
pub use worker::{LiveComputeTarget, LocalPreviewScale, PreviewScale, WorkerSettings};
// Named through this `model::` path only from `#[cfg(test)]` code, so a non-test build
// does not re-export them.
#[cfg(test)]
pub use app_settings::{
    DEFAULT_CAMERA_YAW, DEFAULT_PREVIEW_SIZE, DEFAULT_PREVIEW_SPP, DEFAULT_RENDER_HEIGHT, DEFAULT_RENDER_WIDTH,
    DEFAULT_TARGET_SAMPLES,
};
#[cfg(test)]
pub use lighting_preset::PRESENTATION_TRAY_REFLECTION;
#[cfg(test)]
pub use worker::DEFAULT_WORKER_CADENCE_MS;

#[cfg(test)]
mod tests;
