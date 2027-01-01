//! The path-cached partition and adaptive entries of [`super`]: the fixed-sample partition tracer
//! and the whole-frame adaptive render that shade a pixel from a [`PathCacheFrame`] when it has
//! cached positions. The per-sample core ([`cached_sample_xyz`]) and the cached live-tile pass
//! ([`super::trace_live_tiles_surface_cached`]) stay in the parent beside the uncached ones they mirror.

use glam::Vec3;

use super::{
    SceneExtras, TracedPartition, cached_sample_xyz, cpu_sample_xyz, current_cache, growing_run,
    trace_live_cached_prepared, trace_partition_prepared_until, validate_cpu,
};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        adaptive::{AdaptiveImage, AdaptiveSettings, AdaptiveSettingsError},
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
        path_cache::PathCacheFrame,
        scene_admission::SceneError,
    },
    simd::PlanesSoA32,
};

/// [`super::trace_pixels_interleaved_surface`] with an optional path cache.
///
/// `partition` is the interleaved share of the pixels and `samples` the sample range. Pixels with
/// cached positions are shaded from the cache, the others traced; the sums are formed in the same
/// order as there. With `None`, or a cache of another frame size, this is
/// [`super::trace_pixels_interleaved_surface`] itself, bit for bit.
///
/// # Errors
///
/// As [`super::trace_pixels_interleaved_surface`].
pub fn trace_pixels_interleaved_surface_cached(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    partition: PixelPartition,
    samples: SampleRange,
    cache: Option<&PathCacheFrame<'_, '_>>,
) -> Result<Vec<Vec3>, SceneError> {
    Ok(trace_pixels_interleaved_surface_cached_until(
        scene,
        extras,
        plane_soa,
        partition,
        samples,
        cache,
        || false,
    )?
    .unwrap_or_default())
}

/// [`trace_pixels_interleaved_surface_cached`] that polls `stop` and can drop the pass.
///
/// It polls every [`super::STOP_POLL_PIXELS`] pixels; once `stop` answers true the pass is dropped
/// (`None`). A pass that is not stopped gives the same sums bit for bit.
///
/// # Errors
///
/// As [`trace_pixels_interleaved_surface_cached`].
pub fn trace_pixels_interleaved_surface_cached_until(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    partition: PixelPartition,
    samples: SampleRange,
    cache: Option<&PathCacheFrame<'_, '_>>,
    stop: impl Fn() -> bool,
) -> Result<Option<Vec<Vec3>>, SceneError> {
    trace_pixels_interleaved_surface_cached_reported_until(
        scene, extras, plane_soa, partition, samples, cache, stop,
    )?
    .map(TracedPartition::into_complete)
    .transpose()
}

/// [`trace_pixels_interleaved_surface_cached_until`] that keeps the sums when a field solve fails.
///
/// The report names every pixel a failed solve took light from.
///
/// # Errors
///
/// The frame refusals of [`trace_pixels_interleaved_surface_cached`].
pub fn trace_pixels_interleaved_surface_cached_reported_until(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    partition: PixelPartition,
    samples: SampleRange,
    cache: Option<&PathCacheFrame<'_, '_>>,
    stop: impl Fn() -> bool,
) -> Result<Option<TracedPartition>, SceneError> {
    let checked = validate_cpu(scene, extras, plane_soa)?;
    let num_pixels = checked.layout().pixels();
    if partition.stride == 0 {
        return Err(SceneError::Partition);
    }
    let prepared = SceneExtras::new(scene, extras, &checked)?;
    Ok(current_cache(cache, scene, extras, &prepared).map_or_else(
        || {
            trace_partition_prepared_until(
                num_pixels,
                partition,
                samples,
                |pixel, rot, sample| {
                    cpu_sample_xyz(scene, &prepared, plane_soa, pixel, rot, sample)
                },
                &stop,
            )
        },
        |current| {
            trace_partition_prepared_until(
                num_pixels,
                partition,
                samples,
                |pixel, rot, sample| {
                    cached_sample_xyz(
                        scene,
                        &prepared,
                        plane_soa,
                        (current.cache, &current.shader),
                        (pixel % scene.width, pixel / scene.width),
                        sample,
                        rot,
                    )
                },
                &stop,
            )
        },
    ))
}

/// [`render_adaptive_surface`](super::render_adaptive_surface) with an optional path cache, for
/// the live passes of [`super::trace_live_tiles_surface_cached`].
///
/// # Errors
///
/// Returns the rule `settings` breaks, see [`AdaptiveSettings::validate`].
pub fn render_adaptive_surface_cached(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    settings: &AdaptiveSettings,
    sample_offset: u32,
    scale: f32,
    cache: Option<&PathCacheFrame<'_, '_>>,
) -> Result<AdaptiveImage, AdaptiveSettingsError> {
    let checked = validate_cpu(scene, extras, plane_soa).map_err(AdaptiveSettingsError::Scene)?;
    let run = growing_run(scene, settings, sample_offset)?;
    let prepared =
        SceneExtras::new(scene, extras, &checked).map_err(AdaptiveSettingsError::Scene)?;
    let current = current_cache(cache, scene, extras, &prepared);
    let mut solve_report = FrameSolveReport::default();
    let mut image = run.run_with(scale, |pass, sum, half_b| {
        solve_report.merge(trace_live_cached_prepared(
            scene,
            &prepared,
            plane_soa,
            &pass.live,
            SampleRange {
                offset: pass.first_sample,
                count: pass.spp,
            },
            (sum, half_b),
            current.as_ref(),
        ));
    });
    image.solve_report = solve_report;
    Ok(image)
}
