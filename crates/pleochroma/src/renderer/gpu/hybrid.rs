//! The CPU mirror of [`GpuFrameRenderer::accumulate`](super::frame::GpuFrameRenderer::accumulate):
//! every CPU core traces a range of sample indices of one frame and the per-pixel radiance sums
//! are added into one buffer.
//!
//! Ports no physics of its own. The CPU side uses the same seed hash, stratified jitter,
//! Cranley-Patterson rotation and hero-wavelength draw as the CPU reference loop of
//! `estimator_check`, via `optics::raytracer::sampling::{pixel_rotations, sample_draws}`.
//! `estimator_check` keeps an independent copy of that loop, so a formula change must land in
//! both places.
//!
//! `sample_offset` lets workers own disjoint ranges of one frame, since the shader derives seed
//! and jitter from the absolute sample index: the GPU renders one range, [`cpu_accumulate`]
//! another, and the caller adds the two buffers (`merge_tests` pins that).
//!
//! # Merge convention: sum, never average
//!
//! Every accumulation buffer in this crate is a running SUM of per-sample radiance, divided by
//! sample count only once, by the caller, at display time. [`cpu_accumulate`] adds its sums into
//! the buffer it is given.
//!
//! # Determinism
//!
//! Two [`cpu_accumulate`] calls with the same range against the same scene produce
//! byte-identical sums: seed and jitter are pure functions of pixel and absolute sample index.

use glam::Vec3;

use crate::{
    optics::raytracer::{FrameSolveReport, build_plane_soa},
    renderer::{
        cpu_frame::{
            StoneExtras, TracedPartition, scatter_interleaved,
            trace_pixels_interleaved_surface_reported,
        },
        frame_scene::{PixelPartition, SampleRange},
        gpu::frame::GpuFrameScene,
        scene_admission::{FrameLayout, SceneError},
    },
    share_out::share_out,
};

/// The CPU-engine mirror of [`GpuFrameRenderer::accumulate`](super::frame::GpuFrameRenderer::accumulate).
///
/// Traces `spp` samples per pixel starting at sample index `sample_offset`, using the
/// exact per-sample seed/jitter construction the GPU shader draws from for the same
/// indices (see the module doc), and ADDS each pixel's summed radiance into `accum` --
/// same accumulate-not-overwrite convention, same `sample_offset` meaning, as its GPU
/// counterpart.
///
/// # Panics
///
/// Panics if the frame is refused: `accum.len()` is not `scene.width * scene.height`, or the frame
/// is not one the engines admit ([`try_cpu_accumulate`] returns the typed error instead).
///
/// The report names the pixels a failed field solve took light from; it is empty for a frame
/// that is a full measurement.
pub fn cpu_accumulate(
    scene: &GpuFrameScene<'_>,
    sample_offset: u32,
    spp: u32,
    accum: &mut [Vec3],
) -> FrameSolveReport {
    try_cpu_accumulate(scene, sample_offset, spp, accum)
        .expect("the frame is one the engines admit")
}

/// [`cpu_accumulate`] that refuses a frame the engines do not admit instead of panicking.
///
/// The pixel count is taken once from the checked frame layout, so a size whose product overflows
/// (`u32`, or a 32-bit `usize`) never sizes a buffer.
///
/// # Errors
///
/// [`SceneError::FrameSize`] or [`SceneError::RasterPrecision`] for such a frame,
/// [`SceneError::Buffer`] if `accum.len()` is not `scene.width * scene.height`, and the typed
/// error of the CPU tracer (camera, plane, material, tool, ...) for a frame it refuses
/// ([`trace_pixels_interleaved_surface_reported`]); nothing is traced or added to `accum` then.
/// A failed field solve is no refusal: its pixels are in the returned report.
pub fn try_cpu_accumulate(
    scene: &GpuFrameScene<'_>,
    sample_offset: u32,
    spp: u32,
    accum: &mut [Vec3],
) -> Result<FrameSolveReport, SceneError> {
    let num_pixels = FrameLayout::new(scene.width, scene.height)?.pixels();
    if accum.len() != num_pixels {
        return Err(SceneError::Buffer);
    }
    let mut sums = vec![Vec3::ZERO; num_pixels];
    let report = cpu_trace_range(scene, num_pixels, sample_offset, spp, &mut sums)?;
    for (dst, src) in accum.iter_mut().zip(sums) {
        *dst += src;
    }
    Ok(report)
}

// CPU sample construction lives in `renderer::cpu_frame` (wasm-safe, thread-free), so a
// browser's Web Worker pool can call it per pixel partition. The code below is only the
// threading wrapper: each thread traces its interleaved pixel partition with
// `trace_pixels_interleaved_surface_reported`, and the results are summed back with
// `scatter_interleaved`.

/// Traces `spp` samples per pixel on the CPU, sample indices `[sample_offset,
/// sample_offset + spp)`, across every available core, and ADDS one SUMMED `Vec3` per
/// pixel into `out` (never an average -- see the module doc's "Merge convention" section). A
/// non-finite sample is dropped but still counted, like the GPU reduction it merges with.
///
/// `out` holds one zeroed entry per pixel.
///
/// Pixels are partitioned across threads INTERLEAVED (thread `t` owns pixels `t`, `t +
/// num_threads`, ...) rather than in contiguous blocks, so a spatially clustered cost
/// difference doesn't pile all its extra work onto one thread. Each thread's partition
/// is traced by [`trace_pixels_interleaved_surface_reported`] and merged back with
/// [`scatter_interleaved`] -- the same wasm-safe, thread-free core a browser's Web Worker pool
/// calls -- so this function is bit-identical to summing one call per thread by hand.
fn cpu_trace_range(
    scene: &GpuFrameScene<'_>,
    num_pixels: usize,
    sample_offset: u32,
    spp: u32,
    out: &mut [Vec3],
) -> Result<FrameSolveReport, SceneError> {
    debug_assert_eq!(out.len(), num_pixels, "one output entry per pixel");
    if spp == 0 || num_pixels == 0 {
        return Ok(FrameSolveReport::default());
    }
    let (partials, _) = cpu_partials(scene, num_pixels, sample_offset, spp)?;
    Ok(reduce_partials(out, partials))
}

/// Scatters the per-thread partitions (partition `t` of `partials.len()` holds the pixels
/// `t`, `t + partials.len()`, ...) into `out` and merges their failure reports.
fn reduce_partials(out: &mut [Vec3], partials: Vec<TracedPartition>) -> FrameSolveReport {
    let stride = u32::try_from(partials.len()).expect("a thread count fits u32");
    let mut report = FrameSolveReport::default();
    for (first_pixel, part) in (0..stride).zip(partials) {
        scatter_interleaved(out, first_pixel, stride, &part.sums);
        report.merge(part.solve_report);
    }
    report
}

/// The per-thread partial sums of [`cpu_trace_range`] and the thread count: thread `t` traced the
/// interleaved pixels `t`, `t + threads`, ... .
///
/// # Errors
///
/// The typed error of the first thread whose trace the CPU tracer refused.
fn cpu_partials(
    scene: &GpuFrameScene<'_>,
    num_pixels: usize,
    sample_offset: u32,
    spp: u32,
) -> Result<(Vec<TracedPartition>, u32), SceneError> {
    let num_threads = std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(num_pixels);
    let num_threads_u32 = u32::try_from(num_threads).expect("a thread count fits u32");

    // Built ONCE for this batch and shared by reference across every worker thread.
    let plane_soa = build_plane_soa(scene.planes);

    // An item is the first pixel of its partition.
    let partials = share_out((0..num_threads_u32).collect(), |first_pixel: u32| {
        trace_pixels_interleaved_surface_reported(
            scene,
            StoneExtras::plain(),
            &plane_soa,
            PixelPartition {
                first_pixel,
                stride: num_threads_u32,
            },
            SampleRange::new(sample_offset, spp),
        )
    })
    .into_iter()
    .collect::<Result<Vec<_>, _>>()?;
    Ok((partials, num_threads_u32))
}

#[cfg(test)]
mod tests {
    use super::{
        PixelPartition, SampleRange, StoneExtras, build_plane_soa, cpu_partials, reduce_partials,
        trace_pixels_interleaved_surface_reported, try_cpu_accumulate,
    };
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, LightingPreset, refraction::InjectedFieldSolveFailure},
        },
        renderer::{gpu::frame::GpuFrameScene, scene_admission::SceneError},
    };

    /// The CPU workers together trace every pixel of a 4x4 frame exactly once: the lengths
    /// of their partial sums add up to the pixel count. No GPU involved.
    #[test]
    fn the_cpu_workers_trace_every_pixel_once() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
        let scene = GpuFrameScene {
            camera: &camera,
            width: 4,
            height: 4,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 2,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let (partials, threads) =
            cpu_partials(&scene, 16, 0, 1).expect("a valid frame is traced by every worker");
        assert_eq!(partials.len(), threads as usize);
        assert_eq!(
            partials.iter().map(|part| part.sums.len()).sum::<usize>(),
            16
        );
    }

    #[test]
    fn a_refused_helper_changes_no_result() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
        let scene = GpuFrameScene {
            camera: &camera,
            width: 4,
            height: 4,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 2,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let run = || {
            let (partials, threads) =
                cpu_partials(&scene, 16, 0, 1).expect("a valid frame is traced");
            let sums: Vec<Vec<[u32; 3]>> = partials
                .iter()
                .map(|part| {
                    part.sums
                        .iter()
                        .map(|sum| sum.to_array().map(f32::to_bits))
                        .collect()
                })
                .collect();
            (sums, threads)
        };
        let expected = run();
        let refused = crate::share_out::refuse_helpers(0);
        assert_eq!(run(), expected);
        assert_eq!(refused.refused(), usize::from(expected.1 >= 2));
    }

    /// The parallel reducer keeps the failures of every partition. Fails if
    /// the reducer scatters the sums and drops the reports.
    #[test]
    fn the_parallel_reducer_merges_the_reports_of_its_partitions() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::by_name("Zircon").expect("Zircon is a built-in material");
        let scene = GpuFrameScene {
            camera: &camera,
            width: 4,
            height: 4,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let soa = build_plane_soa(&planes);
        let trace = |first_pixel| {
            trace_pixels_interleaved_surface_reported(
                &scene,
                StoneExtras::plain(),
                &soa,
                PixelPartition {
                    first_pixel,
                    stride: 2,
                },
                SampleRange::new(0, 1),
            )
            .expect("a valid frame")
        };
        // The injection is per thread, so the partitions are traced here, not by workers.
        let parts = {
            let _injected = InjectedFieldSolveFailure::channel(3);
            vec![trace(0), trace(1)]
        };
        let each = [parts[0].solve_report.clone(), parts[1].solve_report.clone()];
        assert!(each.iter().all(|report| !report.is_clean()));
        let mut out = [glam::Vec3::ZERO; 16];
        let merged = reduce_partials(&mut out, parts);
        assert_eq!(
            merged.pixel_count(),
            each[0].pixel_count() + each[1].pixel_count()
        );
        assert_eq!(
            merged.solve_count(),
            each[0].solve_count() + each[1].solve_count()
        );
        let clean = reduce_partials(&mut out, vec![trace(0), trace(1)]);
        assert!(clean.is_clean(), "control without the injection");
    }

    /// A frame whose pixel count overflows `u32` (so a 32-bit
    /// `usize` product as well) is refused at the entry with the typed error, before anything is
    /// allocated or traced.
    #[test]
    fn a_frame_whose_pixel_count_overflows_is_refused_at_the_entry() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
        let scene = GpuFrameScene {
            camera: &camera,
            width: 1 << 16,
            height: 1 << 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 2,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        assert_eq!(
            try_cpu_accumulate(&scene, 0, 1, &mut []),
            Err(SceneError::FrameSize)
        );
    }
}
