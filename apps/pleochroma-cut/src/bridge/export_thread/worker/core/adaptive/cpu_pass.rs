//! One adaptive pass on the CPU: the samples of a [`Pass`] for the pixels of its live tiles.
//!
//! # Threads
//!
//! The live tiles are claimed one at a time from an atomic counter, so a tile through the stone
//! (slow) and a tile of background (fast) balance out. A thread traces a whole tile into its own
//! small buffer, one `(pass sum, odd-sample sum)` pair per pixel; nothing is shared while tracing.
//! Each traced tile goes to the calling thread, which adds it into the frame's `sum` and `half_b`
//! and releases it. A pixel's pair depends only on `(pixel, sample index)`, and each pixel belongs
//! to exactly one tile, so the result does not depend on the thread count, on which thread got
//! which tile or on the order in which the tiles arrive.
//!
//! The per-pixel arithmetic is `renderer::cpu_frame::trace_live_tiles_surface`'s, step for step
//! (the pass total is formed first, from zero and in ascending sample order, then added to the
//! frame), so the two agree bit for bit; the tests pin that.

use crate::bridge::{
    adaptive_tiles::{TileGauge, TilePairs, TilesEnd, merge_tile, run_tiles},
    export_thread::{batch::ExportCtx, cache_run::CacheRun},
};
use glam::Vec3;
use pleochroma::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::{
        fluorescence::Fluorescence,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, FrameSolveReport, StudioLights,
            add_finite_sample, build_plane_soa, pixel_rotations, sample_draws,
            surface::{SurfaceScene, merged_facet_finishes},
            transport::{
                PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared_reported,
            },
        },
    },
    renderer::{
        adaptive::Pass,
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{PathCacheFrame, Shader},
    },
    simd::PlanesSoA32,
};
use std::{
    borrow::Cow,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

/// How a pass on this computer ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PassEnd {
    /// Every sample of the pass is in the buffers.
    Traced,
    /// `cancel` was raised; the buffers hold a part and are discarded with the render.
    Cancelled,
    /// Nothing was traced; the text is a sentence for the cutter.
    Failed(String),
}

/// What every CPU pass of one render reads, built at the first pass that runs on the CPU.
pub(super) struct CpuTables<'a> {
    plane_soa: PlanesSoA32,
    prepared_tools: PreparedTools,
    finishes: Cow<'a, [FacetFinish]>,
    /// The studio lights of the render's environment (`None` for an HDR map).
    lights: Option<StudioLights>,
}

impl<'a> CpuTables<'a> {
    /// The tables of the render of `ctx`: the same inputs `batch::render_batch` builds, from
    /// the context the GPU is offered.
    #[must_use]
    pub(super) fn of(ctx: &'a ExportCtx<'_>) -> Self {
        let scene = ctx.scene;
        Self {
            plane_soa: build_plane_soa(&scene.active_planes),
            prepared_tools: PreparedTools::new(&scene.tools),
            finishes: merged_facet_finishes(&scene.facet_finishes, ctx.surface.facet_surfaces),
            lights: ctx.gpu_scene.environment.studio_lights(),
        }
    }
}

/// Everything the tracer of one pass reads, built once per pass and shared by every thread.
struct PassTracer<'a, 'm> {
    camera: &'a Camera,
    width: u32,
    height: u32,
    stone: StoneGeometry<'a>,
    plane_soa: &'a PlanesSoA32,
    prepared_tools: &'a PreparedTools,
    finishes: &'a [FacetFinish],
    prepared: &'a PreparedMaterial<'m>,
    fluorescence: &'a Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'a>,
    /// The studio lights of `environment` (`None` for an HDR map).
    lights: Option<&'a StudioLights>,
    surface: SurfaceScene<'a>,
    /// The render's path cache: a pixel it has positions for is shaded from its records.
    cache: Option<&'a PathCacheFrame<'a, 'a>>,
    /// The cache's shader under this pass's lighting, built once per pass (`None` without a cache
    /// or when the cache does not serve this render).
    shader: Option<Shader<'a, 'a>>,
}

impl PassTracer<'_, '_> {
    /// The `(pass sum, odd-sample sum)` of every pixel of the rectangle `(x0, y0, x1, y1)`,
    /// row-major, for the samples `first_sample..first_sample + spp`, or `None` when `cancel`
    /// was raised (read before every row); a sample that lost light to a failed field solve is
    /// recorded in `report`.
    fn trace_rect(
        &self,
        (x0, y0, x1, y1): (u32, u32, u32, u32),
        (first_sample, spp): (u32, u32),
        report: &mut FrameSolveReport,
        cancel: &AtomicBool,
    ) -> Option<TilePairs> {
        let mut out = Vec::with_capacity((x1 - x0) as usize * (y1 - y0) as usize);
        for y in y0..y1 {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for x in x0..x1 {
                let pixel = y * self.width + x;
                let rot = pixel_rotations(pixel);
                let mut pass_sum = Vec3::ZERO;
                let mut pass_odd = Vec3::ZERO;
                for local_sample in 0..spp {
                    let sample_num = first_sample.saturating_add(local_sample);
                    let cached =
                        self.cache
                            .zip(self.shader.as_ref())
                            .and_then(|(cache, shader)| {
                                cache.shade_sample(shader, (x, y), sample_num, &rot)
                            });
                    let (sample, failed) = cached.map_or_else(
                        || {
                            let draws = sample_draws(pixel, sample_num, &rot);
                            let ray = self.camera.generate_ray(
                                x as f32,
                                y as f32,
                                self.width as f32,
                                self.height as f32,
                                draws.jitter_x,
                                draws.jitter_y,
                            );
                            trace_spectral_ray_prepared_reported(
                                TraceRequest {
                                    ray: TraceRay {
                                        initial_ray: ray,
                                        max_bounces: self.max_bounces,
                                        environment: self.environment,
                                        rng_seed: draws.seed,
                                        hero_rand: draws.hero_rand,
                                    },
                                    geom: self.stone,
                                    plane_soa: self.plane_soa,
                                    prepared_tools: self.prepared_tools,
                                    facet_finishes: self.finishes,
                                    fluorescence: self.fluorescence,
                                    studio_lights: self.lights,
                                },
                                self.prepared,
                                None,
                                self.surface,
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

/// Adds the samples of `pass` for every pixel of its live tiles to `sum`, and the odd-index ones
/// to `half_b`, on all CPU cores; pixels outside the live tiles are untouched. Returns
/// [`PassEnd::Cancelled`] when `cancel` was raised before the pass finished; the tiles merged
/// before that stay in the buffers. That is accepted only because every caller discards the sums
/// of a cancelled pass: `split_pass::trace_here` reports the cancel, `PassEngines::trace` turns it
/// into `AccumulationOutcome::Cancelled`, and `render_adaptive_with_lane` returns it with `?`
/// before the run, a snapshot or the image read `sum` and `half_b` again.
///
/// A pass whose buffers or frame size do not fit the picture is [`PassEnd::Failed`] and changes
/// nothing.
pub(super) fn trace_live_pass(
    ctx: &ExportCtx<'_>,
    tables: &CpuTables<'_>,
    pass: &Pass,
    sum: &mut [Vec3],
    half_b: &mut [Vec3],
    cancel: &AtomicBool,
) -> PassEnd {
    let threads = thread::available_parallelism().map_or(8, std::num::NonZero::get);
    trace_live_pass_gauged(
        ctx,
        tables,
        pass,
        (sum, half_b),
        (cancel, threads, &TileGauge::default()),
    )
}

/// [`trace_live_pass`] with its thread count and the account of its tile buffers.
pub(super) fn trace_live_pass_gauged(
    ctx: &ExportCtx<'_>,
    tables: &CpuTables<'_>,
    pass: &Pass,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
    (cancel, threads, gauge): (&AtomicBool, usize, &TileGauge),
) -> PassEnd {
    let (width, height) = (ctx.width, ctx.height);
    let pixels = width as usize * height as usize;
    let tiles = pass.live.indices();
    if tiles.is_empty() || pass.spp == 0 {
        return PassEnd::Traced;
    }
    if sum.len() != pixels
        || half_b.len() != pixels
        || pass.live.width() != width
        || pass.live.height() != height
    {
        return PassEnd::Failed("The adaptive pass does not fit the picture.".to_owned());
    }

    let scene = ctx.scene;
    let cache = ctx
        .path_cache
        .as_ref()
        .map(CacheRun::frame)
        .filter(|cache| cache.matches(width, height));
    let frame_scene = FrameScene {
        camera: ctx.camera,
        width,
        height,
        planes: &scene.active_planes,
        facet_finishes: &scene.facet_finishes,
        material: ctx.gpu_scene.material,
        max_bounces: scene.max_bounces,
        environment: ctx.gpu_scene.environment,
    };
    let extras = StoneExtras {
        tools: &scene.tools,
        fluorescence: &scene.fluorescence,
        surface: ctx.surface,
    };
    let shader = cache.and_then(|cache| {
        cache
            .current_shader(&frame_scene, &tables.plane_soa, extras, &ctx.prepared)
            .map_err(|reason| {
                tracing::debug!(%reason, "Tracing the whole export pass without the path cache");
            })
            .ok()
    });
    let tracer = PassTracer {
        camera: ctx.camera,
        width,
        height,
        stone: StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        plane_soa: &tables.plane_soa,
        prepared_tools: &tables.prepared_tools,
        finishes: &tables.finishes,
        prepared: &ctx.prepared,
        fluorescence: &scene.fluorescence,
        max_bounces: scene.max_bounces,
        environment: ctx.gpu_scene.environment,
        lights: tables.lights.as_ref(),
        surface: ctx.surface,
        cache,
        shader,
    };

    let ended = run_tiles(
        (tiles, threads),
        (cancel, gauge),
        |tile, lost| {
            tracer.trace_rect(
                pass.live.tile_rect(tile),
                (pass.first_sample, pass.spp),
                lost,
                cancel,
            )
        },
        |position, buffer| merge_tile(pass, position, buffer, (&mut *sum, &mut *half_b)),
    );
    match ended {
        TilesEnd::Finished(solve_report) => {
            ctx.note_solve_failures(&solve_report);
            PassEnd::Traced
        }
        TilesEnd::Cancelled => PassEnd::Cancelled,
    }
}

#[cfg(test)]
mod solve_report_tests;
