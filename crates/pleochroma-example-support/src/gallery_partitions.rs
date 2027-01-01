//! The partition and scatter stage of `examples/whitted_gallery`, and its two columns.

use std::{convert::Infallible, num::NonZeroU32};

use glam::Vec3;
use pleochroma::{
    optics::fluorescence::Fluorescence,
    renderer::{
        cpu_frame::{scatter_interleaved, trace_pixels_interleaved_geom},
        frame_scene::{FrameScene, PixelPartition, SampleRange, SceneError},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
    simd::PlanesSoA32,
};

/// One worker per available core.
#[must_use]
pub fn available_workers() -> NonZeroU32 {
    std::thread::available_parallelism()
        .ok()
        .and_then(|cores| NonZeroU32::try_from(cores).ok())
        .unwrap_or(NonZeroU32::MIN)
}

/// Summed samples of every pixel of a `pixels`-pixel frame.
///
/// `trace(first_pixel, stride)` runs once per worker, each on its own thread with its own
/// interleaved partition, and the parts are scattered back into one buffer. Each pixel's sum is
/// the one a single unpartitioned trace gives.
///
/// # Errors
///
/// The error of the first partition, by first pixel, whose trace fails.
///
/// # Panics
///
/// A panic of a trace thread is resumed on the caller.
pub fn traced_in_partitions<E: Send>(
    pixels: usize,
    workers: NonZeroU32,
    trace: impl Fn(u32, u32) -> Result<Vec<Vec3>, E> + Sync,
) -> Result<Vec<Vec3>, E> {
    let stride = workers.get();
    let parts: Vec<Result<Vec<Vec3>, E>> = std::thread::scope(|scope| {
        let trace = &trace;
        // Every thread is started before the first join.
        let mut handles = Vec::new();
        for first_pixel in 0..stride {
            handles.push(scope.spawn(move || trace(first_pixel, stride)));
        }
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
            })
            .collect()
    });
    let mut sums = vec![Vec3::ZERO; pixels];
    for (first_pixel, part) in (0..stride).zip(parts) {
        scatter_interleaved(&mut sums, first_pixel, stride, &part?);
    }
    Ok(sums)
}

/// The pixel count of `scene`'s frame.
const fn pixel_count(scene: &FrameScene<'_>) -> usize {
    scene.width as usize * scene.height as usize
}

/// The Ray-Traced column: the sum of the taps `samples` of every pixel.
#[must_use]
pub fn ray_column(
    scene: &FrameScene<'_>,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    samples: SampleRange,
    workers: NonZeroU32,
) -> Vec<Vec3> {
    let Ok(sums) =
        traced_in_partitions::<Infallible>(pixel_count(scene), workers, |first_pixel, stride| {
            Ok(whitted_pixels_interleaved_geom(
                scene,
                &[],
                plane_soa,
                prep,
                first_pixel,
                stride,
                samples,
            ))
        });
    sums
}

/// The path-traced column: the sum of the samples `samples` of every pixel.
///
/// # Errors
///
/// As [`trace_pixels_interleaved_geom`].
pub fn path_column(
    scene: &FrameScene<'_>,
    plane_soa: &PlanesSoA32,
    samples: SampleRange,
    workers: NonZeroU32,
) -> Result<Vec<Vec3>, SceneError> {
    traced_in_partitions(pixel_count(scene), workers, |first_pixel, stride| {
        trace_pixels_interleaved_geom(
            scene,
            &[],
            Fluorescence::none(),
            plane_soa,
            PixelPartition {
                first_pixel,
                stride,
            },
            samples,
        )
    })
}
