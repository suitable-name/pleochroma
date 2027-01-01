//! Converts the direct export controls into accelerator settings for the active estimator.

#[cfg(feature = "adaptive-sampling")]
use crate::settings::model::clamp_target_noise_index;
use crate::{ExportModel, MainWindow, TiltVideoExportModel};
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::TARGET_NOISE_PRESETS;
use pleochroma::{
    optics::raytracer::{Estimator, default_estimator},
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use slint::ComponentHandle;

/// The adaptive-sampling settings a dialog's "Adaptive Sampling" box and "Target Noise" combo ask
/// for, for a render of `samples` samples per pixel (the cap); `None` when the box is off or the
/// renderer is Ray-Traced, which has no noise to converge.
#[cfg(feature = "adaptive-sampling")]
#[must_use]
pub(in crate::gui) fn adaptive_choice(
    adaptive: bool,
    target_noise_index: i32,
    engine: pleochroma::renderer::engine::EngineSpec,
    samples: u32,
) -> Option<AdaptiveSettings> {
    if !adaptive || engine.is_ray() {
        return None;
    }
    let index = usize::try_from(clamp_target_noise_index(target_noise_index)).unwrap_or(0);
    let (_, target_noise) = TARGET_NOISE_PRESETS[index.min(TARGET_NOISE_PRESETS.len() - 1)];
    Some(AdaptiveSettings {
        target_noise,
        ..AdaptiveSettings::provisional(samples)
    })
}

/// The still dialog's adaptive-sampling choice for a render of `samples` samples per pixel.
#[cfg(feature = "adaptive-sampling")]
pub(in crate::gui) fn still_adaptive(
    ui: &MainWindow,
    engine: pleochroma::renderer::engine::EngineSpec,
    samples: u32,
) -> Option<AdaptiveSettings> {
    let model = ui.global::<ExportModel>();
    adaptive_choice(
        model.get_adaptive_sampling(),
        model.get_target_noise_index(),
        engine,
        samples,
    )
}

/// The tilt-video section's adaptive-sampling choice for frames of `samples` samples per pixel.
#[cfg(feature = "adaptive-sampling")]
pub(in crate::gui) fn tilt_adaptive(
    ui: &MainWindow,
    engine: pleochroma::renderer::engine::EngineSpec,
    samples: u32,
) -> Option<AdaptiveSettings> {
    let model = ui.global::<TiltVideoExportModel>();
    adaptive_choice(
        model.get_adaptive_sampling(),
        model.get_target_noise_index(),
        engine,
        samples,
    )
}

/// Without the `adaptive-sampling` feature the dialog has no "Adaptive Sampling" box: never
/// adaptive. The remembered box (`ExportModel.adaptive_sampling`) stays as the settings file
/// has it.
#[cfg(not(feature = "adaptive-sampling"))]
pub(in crate::gui) const fn still_adaptive(
    _ui: &MainWindow,
    _engine: pleochroma::renderer::engine::EngineSpec,
    _samples: u32,
) -> Option<AdaptiveSettings> {
    None
}

/// Without the `adaptive-sampling` feature the tilt-video section has no adaptive box: never
/// adaptive.
#[cfg(not(feature = "adaptive-sampling"))]
pub(in crate::gui) const fn tilt_adaptive(
    _ui: &MainWindow,
    _engine: pleochroma::renderer::engine::EngineSpec,
    _samples: u32,
) -> Option<AdaptiveSettings> {
    None
}

/// Whether the process estimator lets the path cache work: exit collection, the app's default,
/// does not use it, so the dialogs grey the box out.
pub(super) fn accelerators_available() -> bool {
    default_estimator() == Estimator::Branching
}

/// The path-cache settings a dialog's "Path Cache" box and its keep box ask for under the process
/// estimator (see [`path_cache_choice_with`]).
#[must_use]
pub(in crate::gui) fn path_cache_choice(
    path_cache: bool,
    keep: bool,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> Option<PathCacheSettings> {
    path_cache_choice_with(path_cache, keep, engine, default_estimator())
}

/// The path-cache settings a dialog's "Path Cache" box and its keep box ask for; `None` when the
/// box is off, the renderer is Ray-Traced, which has no light paths to cache, or `estimator` is
/// exit collection, which does not use the cache. `keep` writes the cache to disk.
#[must_use]
pub(in crate::gui) fn path_cache_choice_with(
    path_cache: bool,
    keep: bool,
    engine: pleochroma::renderer::engine::EngineSpec,
    estimator: Estimator,
) -> Option<PathCacheSettings> {
    if !path_cache || engine.is_ray() || estimator == Estimator::ExitCollection {
        return None;
    }
    Some(PathCacheSettings {
        persist: keep,
        ..PathCacheSettings::default()
    })
}

/// The still export dialog's path-cache choice ("Path Cache" with "Keep for Re-Renders").
pub(in crate::gui) fn still_path_cache(
    ui: &MainWindow,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> Option<PathCacheSettings> {
    let model = ui.global::<ExportModel>();
    path_cache_choice(model.get_path_cache(), model.get_keep_path_cache(), engine)
}

/// The tilt-video section's path-cache choice: the frames' caches reach the disk only with
/// "Keep Path Cache for This Video".
pub(in crate::gui) fn tilt_path_cache(
    ui: &MainWindow,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> Option<PathCacheSettings> {
    let model = ui.global::<TiltVideoExportModel>();
    path_cache_choice(model.get_path_cache(), model.get_keep_video_cache(), engine)
}
