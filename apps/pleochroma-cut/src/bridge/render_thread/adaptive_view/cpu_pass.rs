//! One adaptive viewport pass on the CPU: the samples of a [`Pass`] for the pixels of its live
//! tiles.
//!
//! The live tiles are claimed one at a time from an atomic counter by scoped threads that live as
//! long as the pass, so a tile through the stone (slow) and a tile of background (fast) balance
//! out. A thread traces a whole tile into its own small buffer, one `(pass sum, odd-sample sum)`
//! pair per pixel; nothing is shared while tracing. Each traced tile goes to the calling thread,
//! which writes it into the pass's *stage* (one pair per pixel of the frame) and releases it. The
//! stage is added into the run's `sum` and `half_b` only when the whole pass finished
//! ([`commit_stage`]), so a cancelled pass leaves only the stage changed. A pixel's pair depends
//! only on `(pixel, sample index)` and each pixel belongs to exactly one tile, so the result does
//! not depend on the thread count, on which thread got which tile or on the order of arrival.
//!
//! The per-pixel arithmetic is `renderer::cpu_frame::trace_live_tiles_surface`'s, step for step
//! (the pass total is formed first, from zero and in ascending sample order, then added to the
//! frame), as the export thread's pass does. The viewport's own tracing partition is respected
//! like the scanline tracer does: one core stays free for the display thread and the tracing
//! lease is held for the pass.

use crate::bridge::{
    adaptive_tiles::{TileGauge, TilePairs, TilesEnd, run_tiles},
    render_thread::gpu_backend::BackendFrame,
    solve_note::warn_solve_failures,
};
use glam::Vec3;
use pleochroma::{
    geometry::tool::PreparedTools,
    optics::raytracer::{
        FacetFinish, FrameSolveReport, StudioLights, add_finite_sample, build_plane_soa,
        pixel_rotations, sample_draws,
        surface::merged_facet_finishes,
        transport::{
            PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared_reported,
        },
    },
    renderer::{
        adaptive::Pass,
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{PathCacheFrame, Shader},
        tonemap::live_cpu_budget,
    },
    simd::PlanesSoA32,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Everything the tracer of one pass reads, built once per pass and shared by every thread.
struct PassTracer<'a, 'scene> {
    frame: &'a BackendFrame<'scene>,
    planes: &'a PlanesSoA32,
    tools: &'a PreparedTools,
    finishes: &'a [FacetFinish],
    prepared: &'a PreparedMaterial<'a>,
    /// The studio lights of the frame's environment (`None` for an HDR map).
    lights: Option<&'a StudioLights>,
    /// The viewport's path cache: a pixel it has positions for is shaded from its records.
    cache: Option<&'a PathCacheFrame<'a, 'a>>,
    /// The cache's shader under this pass's lighting, built once per pass (`None` without a cache
    /// or when the cache does not serve this frame).
    shader: Option<Shader<'a, 'a>>,
}

impl PassTracer<'_, '_> {
    /// The pairs of every pixel of the rectangle `(x0, y0, x1, y1)` for the samples
    /// `first_sample..first_sample + spp`, or `None` when `cancel` was raised (checked per row).
    /// A sample that lost light to a failed field solve is recorded in `report`.
    fn trace_rect(
        &self,
        (x0, y0, x1, y1): (u32, u32, u32, u32),
        pass: &Pass,
        cancel: &AtomicBool,
        report: &mut FrameSolveReport,
    ) -> Option<TilePairs> {
        let frame = self.frame;
        let mut out = Vec::with_capacity((x1 - x0) as usize * (y1 - y0) as usize);
        for y in y0..y1 {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for x in x0..x1 {
                let pixel = y * frame.width + x;
                let rot = pixel_rotations(pixel);
                let mut pass_sum = Vec3::ZERO;
                let mut pass_odd = Vec3::ZERO;
                for local_sample in 0..pass.spp {
                    let sample_num = pass.first_sample.saturating_add(local_sample);
                    let cached =
                        self.cache
                            .zip(self.shader.as_ref())
                            .and_then(|(cache, shader)| {
                                cache.shade_sample(shader, (x, y), sample_num, &rot)
                            });
                    let (sample, failed) = cached.map_or_else(
                        || {
                            let draws = sample_draws(pixel, sample_num, &rot);
                            let ray = frame.camera.generate_ray(
                                x as f32,
                                y as f32,
                                frame.width as f32,
                                frame.height as f32,
                                draws.jitter_x,
                                draws.jitter_y,
                            );
                            trace_spectral_ray_prepared_reported(
                                TraceRequest {
                                    ray: TraceRay {
                                        initial_ray: ray,
                                        max_bounces: frame.max_bounces,
                                        environment: frame.environment,
                                        rng_seed: draws.seed,
                                        hero_rand: draws.hero_rand,
                                    },
                                    geom: frame.stone(),
                                    plane_soa: self.planes,
                                    prepared_tools: self.tools,
                                    facet_finishes: self.finishes,
                                    fluorescence: frame.fluorescence,
                                    studio_lights: self.lights,
                                },
                                self.prepared,
                                None,
                                frame.surface,
                            )
                        },
                        |parts| (parts.total(), parts.lost),
                    );
                    report.record(pixel, failed);
                    // A non-finite sample is dropped but still counted, the rule of every
                    // other backend's sums.
                    add_finite_sample(&mut pass_sum, sample);
                    if !sample_num.is_multiple_of(2) {
                        add_finite_sample(&mut pass_odd, sample);
                    }
                }
                out.push((pass_sum, pass_odd));
            }
        }
        Some(out)
    }
}

/// How a CPU pass ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CpuPass {
    /// Every sample of the pass is in the stage (or there was nothing to trace); the report says
    /// which pixels lost light to failed field solves.
    Finished(FrameSolveReport),
    /// `cancel` was raised before every tile was staged; only the stage may have changed.
    Cancelled,
    /// Nothing was traced; the text is the reason.
    Unavailable(String),
}

/// Writes the pairs of the live tile at `position` of `pass` to its pixels of `stage`.
pub(super) fn stage_tile(
    pass: &Pass,
    position: usize,
    pairs: &[(Vec3, Vec3)],
    stage: &mut [(Vec3, Vec3)],
) {
    let Some(&tile) = pass.live.indices().get(position) else {
        return;
    };
    let width = pass.live.width() as usize;
    let (x0, y0, x1, y1) = pass.live.tile_rect(tile);
    let mut results = pairs.iter();
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(&pair) = results.next() else {
                return;
            };
            if let Some(slot) = stage.get_mut(y as usize * width + x as usize) {
                *slot = pair;
            }
        }
    }
}

/// Adds the staged pairs of every pixel of every live tile of `pass` to `(sum, half_b)`, in
/// live-tile order; pixels outside the live tiles are untouched.
pub(super) fn commit_stage(
    pass: &Pass,
    stage: &[(Vec3, Vec3)],
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
) {
    let width = pass.live.width() as usize;
    for &tile in pass.live.indices() {
        let (x0, y0, x1, y1) = pass.live.tile_rect(tile);
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = y as usize * width + x as usize;
                if let (Some(&(total, odd)), Some(sum), Some(half_b)) =
                    (stage.get(pixel), sum.get_mut(pixel), half_b.get_mut(pixel))
                {
                    *sum += total;
                    *half_b += odd;
                }
            }
        }
    }
}

/// Traces the samples of `pass` for every pixel of its live tiles into `stage`, one
/// `(pass sum, odd-sample sum)` pair per pixel of the frame. Each tile is written and released
/// when it arrives (the temporary storage beside the stage scales with the thread count, not with
/// the frame). A cancelled pass leaves only the stage changed.
///
/// Traces nothing in three cases: the live tiles describe another frame size or the material is
/// refused ([`CpuPass::Unavailable`]), or there is no live tile or no sample
/// ([`CpuPass::Finished`], nothing to add).
///
/// With the viewport's path cache (`cache` set, built for this frame size) every pixel the cache
/// has positions for is shaded from its records and the others are traced. With `None` every
/// pixel is traced.
pub(super) fn trace_live_pass_cached(
    frame: &BackendFrame<'_>,
    pass: &Pass,
    stage: &mut Vec<(Vec3, Vec3)>,
    cache: Option<&PathCacheFrame<'_, '_>>,
    cancel: &AtomicBool,
) -> CpuPass {
    let threads = live_cpu_budget::partition().0;
    trace_live_pass_tiles(
        frame,
        pass,
        stage,
        cache,
        (cancel, threads, &TileGauge::default(), &mut || {}),
    )
}

/// [`trace_live_pass_cached`] with its thread count, the account of its tile buffers and a hook
/// that runs after every staged tile (the seam the tests use to cancel between two tiles).
pub(super) fn trace_live_pass_tiles(
    frame: &BackendFrame<'_>,
    pass: &Pass,
    stage: &mut Vec<(Vec3, Vec3)>,
    cache: Option<&PathCacheFrame<'_, '_>>,
    (cancel, threads, gauge, after_tile): (&AtomicBool, usize, &TileGauge, &mut dyn FnMut()),
) -> CpuPass {
    let cache = cache.filter(|cache| cache.matches(frame.width, frame.height));
    let (width, height) = (frame.width, frame.height);
    let pixels = width as usize * height as usize;
    let tiles = pass.live.indices();
    if pass.live.width() != width || pass.live.height() != height {
        return CpuPass::Unavailable("the live tiles describe another frame size".to_owned());
    }
    if tiles.is_empty() || pass.spp == 0 {
        return CpuPass::Finished(FrameSolveReport::default());
    }
    if cancel.load(Ordering::Relaxed) {
        return CpuPass::Cancelled;
    }

    let prepared = match PreparedMaterial::try_new(frame.material) {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::debug!(%error, "Adaptive viewport pass declined the material");
            return CpuPass::Unavailable(error.to_string());
        }
    };
    if stage.len() != pixels {
        stage.clear();
        stage.resize(pixels, (Vec3::ZERO, Vec3::ZERO));
    }
    let _lease = live_cpu_budget::single_core_lease();
    let _trace_lease = live_cpu_budget::trace_lease();
    let plane_soa = build_plane_soa(frame.planes);
    let prepared_tools = PreparedTools::new(frame.tools);
    let finishes = merged_facet_finishes(frame.facet_finishes, frame.surface.facet_surfaces);
    // The studio lights of the frame's environment, built once for the pass.
    let lights = frame.environment.studio_lights();
    let frame_scene = FrameScene {
        camera: frame.camera,
        width: frame.width,
        height: frame.height,
        planes: frame.planes,
        facet_finishes: frame.facet_finishes,
        material: frame.material,
        max_bounces: frame.max_bounces,
        environment: frame.environment,
    };
    let extras = StoneExtras {
        tools: frame.tools,
        fluorescence: frame.fluorescence,
        surface: frame.surface,
    };
    let shader = cache.and_then(|cache| {
        cache
            .current_shader(&frame_scene, &plane_soa, extras, &prepared)
            .map_err(|reason| {
                tracing::debug!(%reason, "Tracing the whole viewport pass without the path cache");
            })
            .ok()
    });
    let tracer = PassTracer {
        frame,
        planes: &plane_soa,
        tools: &prepared_tools,
        finishes: &finishes,
        prepared: &prepared,
        lights: lights.as_ref(),
        cache,
        shader,
    };

    let ended = run_tiles(
        (tiles, threads),
        (cancel, gauge),
        |tile, lost| tracer.trace_rect(pass.live.tile_rect(tile), pass, cancel, lost),
        |position, buffer| {
            stage_tile(pass, position, buffer.pairs(), stage.as_mut_slice());
            after_tile();
        },
    );
    match ended {
        TilesEnd::Finished(solve_report) => {
            warn_solve_failures(&solve_report);
            CpuPass::Finished(solve_report)
        }
        TilesEnd::Cancelled => CpuPass::Cancelled,
    }
}

#[cfg(test)]
mod solve_report_tests;
