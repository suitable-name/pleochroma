//! Wasm-safe, thread-free "trace these pixels x samples" tracer over [`FrameScene`].
//!
//! The shared core both the desktop's threaded `renderer::gpu::hybrid::cpu_trace_range` and a
//! browser's per-Worker CPU tracer call.
//!
//! No threads, no [`std::time::Instant`], no filesystem access: every function here can
//! run inside a wasm32 Web Worker as well as a native thread.
//!
//! # Determinism and partitioning
//!
//! A pixel's sample stream is a pure function of `(pixel, sample_num)` alone (see
//! [`trace_pixels_interleaved`]'s own doc), so ANY partition of a frame's pixels across
//! however many callers -- one thread, one Worker, any `first_pixel`/`stride` choice --
//! produces per-pixel bit-identical summed radiance, as long as every pixel is covered
//! by exactly one partition. [`scatter_interleaved`] adds a partition's results back
//! into a full-frame buffer using the same `first_pixel`/`stride` convention, so summing
//! several partitions' scatters reproduces a single unpartitioned trace exactly.

use glam::Vec3;

use crate::{
    geometry::tool::{PreparedTools, StoneGeometry, ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        raytracer::{
            FieldSolveFailures, FrameSolveReport, PixelRotations, StudioLights, add_finite_sample,
            pixel_rotations, sample_draws,
            surface::{PreparedSurface, SurfaceScene, compensation::prepare_table_for_policy},
            transport::{
                PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_frame_counted,
            },
        },
    },
    simd::PlanesSoA32,
};

use super::{
    adaptive::{AdaptiveImage, AdaptiveRun, AdaptiveSettings, AdaptiveSettingsError, LiveTiles},
    frame_scene::{FrameScene, PixelPartition, SampleRange},
    path_cache::{PathCacheFrame, Shader},
    scene_admission::{FrameLayout, SceneError, ValidatedScene, validate_plane_arena},
};

mod cached;

pub use super::frame_scene::StoneExtras;
pub use cached::{
    render_adaptive_surface_cached, trace_pixels_interleaved_surface_cached,
    trace_pixels_interleaved_surface_cached_reported_until,
    trace_pixels_interleaved_surface_cached_until,
};

/// One traced partition: the sums of its pixels and the pixels that are not a full measurement.
#[derive(Clone, Debug, PartialEq)]
pub struct TracedPartition {
    /// One summed radiance per owned pixel, in partition order.
    pub sums: Vec<Vec3>,
    /// The pixels that lost light to a failed field solve, by frame pixel index.
    pub solve_report: FrameSolveReport,
}

impl TracedPartition {
    /// The sums, for a caller that has no way to mark single pixels as invalid.
    ///
    /// # Errors
    ///
    /// [`SceneError::FieldSolve`] when a pixel of the partition lost light to a failed solve.
    pub fn into_complete(self) -> Result<Vec<Vec3>, SceneError> {
        require_complete(&self.solve_report)?;
        Ok(self.sums)
    }
}

/// Refuses a pass that lost light to a failed field solve.
fn require_complete(report: &FrameSolveReport) -> Result<(), SceneError> {
    if report.is_clean() {
        Ok(())
    } else {
        Err(SceneError::FieldSolve {
            pixels: report.pixel_count(),
            solves: report.solve_count(),
        })
    }
}

fn validate_cpu<'s, 'a, 'e>(
    scene: &'s FrameScene<'a>,
    extras: StoneExtras<'e>,
    plane_soa: &PlanesSoA32,
) -> Result<ValidatedScene<'s, 'a, 'e>, crate::renderer::frame_scene::SceneError> {
    let checked = ValidatedScene::new(scene, extras)?;
    validate_plane_arena(scene, plane_soa)?;
    Ok(checked)
}

/// Interleaved partition's pixel count: how many of `num_pixels` pixels
/// `first_pixel, first_pixel + stride, ...` reach.
fn partition_len(num_pixels: usize, first_pixel: u32, stride: u32) -> usize {
    num_pixels
        .saturating_sub(first_pixel as usize)
        .div_ceil((stride as usize).max(1))
}

/// One `(pixel, sample_num)` sample, traced through the real
/// [`trace_spectral_ray_frame_counted`] -- never a reimplementation of the estimator,
/// only of the per-sample seed/jitter construction around it. The sample's
/// [`SampleDraws`](crate::optics::raytracer::SampleDraws) supplies the path's seed and hero value.
///
/// Takes the batch's `plane_soa` arena (built once by the caller) rather than
/// rebuilding it from `scene.planes` on every one of the many calls a batch makes.
///
/// `rot` is `pixel`'s [`PixelRotations`], computed once per pixel by the caller: it is a
/// pure function of `pixel` alone, so passing the precomputed value to
/// [`sample_draws`] yields the same draws as recomputing it for every sample.
fn cpu_sample_xyz(
    scene: &FrameScene<'_>,
    extras: &SceneExtras<'_>,
    plane_soa: &PlanesSoA32,
    pixel: u32,
    rot: &PixelRotations,
    sample_num: u32,
) -> (Vec3, FieldSolveFailures) {
    let width = scene.width;
    let x = pixel % width;
    let y = pixel / width;

    let draws = sample_draws(pixel, sample_num, rot);

    let ray = scene.camera.generate_ray(
        x as f32,
        y as f32,
        width as f32,
        scene.height as f32,
        draws.jitter_x,
        draws.jitter_y,
    );
    trace_spectral_ray_frame_counted(
        TraceRequest {
            ray: TraceRay {
                initial_ray: ray,
                max_bounces: extras.bounce_budget,
                environment: scene.environment,
                rng_seed: draws.seed,
                hero_rand: draws.hero_rand,
            },
            geom: StoneGeometry {
                planes: scene.planes,
                tools: extras.tools,
            },
            plane_soa,
            prepared_tools: &extras.prepared_tools,
            facet_finishes: &[],
            fluorescence: extras.fluorescence,
            studio_lights: extras.studio_lights.as_ref(),
        },
        &extras.prepared,
        &extras.surface,
    )
}

/// What rides beside a [`FrameScene`] for one partition: the prepared material (the zone kernels,
/// built once per partition call, not once per sample), the tools and their prepared form (the
/// pieces, built once per partition call too), the fluorescence, the resolved finish policy,
/// and the studio lights of the frame's environment (the rig and the head-shadow
/// pair, built once per partition call and carried into every trace; `None` for an HDR map).
struct SceneExtras<'a> {
    bounce_budget: u32,
    studio_lights: Option<StudioLights>,
    prepared: PreparedMaterial<'a>,
    tools: &'a [ToolPrimitive],
    prepared_tools: PreparedTools,
    fluorescence: &'a Fluorescence,
    surface: PreparedSurface<'a, 'a>,
}

impl<'a> SceneExtras<'a> {
    /// # Errors
    ///
    /// The material or its zoning cannot be prepared for transport.
    fn new(
        scene: &FrameScene<'a>,
        extras: StoneExtras<'a>,
        checked: &ValidatedScene<'_, 'a, 'a>,
    ) -> Result<Self, crate::renderer::frame_scene::SceneError> {
        let prepared = PreparedMaterial::try_new(scene.material)?;
        let surface = checked.prepare_surface();
        prepare_table_for_policy(&surface);
        Ok(Self {
            bounce_budget: checked.bounce_budget(),
            studio_lights: scene.environment.studio_lights(),
            prepared,
            tools: extras.tools,
            prepared_tools: PreparedTools::new(extras.tools),
            fluorescence: extras.fluorescence,
            surface,
        })
    }
}

/// Traces one interleaved partition of the frame's pixels and returns one SUMMED
/// [`Vec3`] per owned pixel.
///
/// Sample indices `[sample_offset, sample_offset + spp)` are traced for pixels
/// `first_pixel, first_pixel + stride, first_pixel + 2 * stride, …` (stopping once a
/// pixel index would reach `scene.width * scene.height`), in that same ascending
/// order. A non-finite sample is dropped but still counted, like the GPU reduction it
/// merges with (see [`add_finite_sample`]).
///
/// Because a pixel's sample stream depends only on `(pixel, sample_num)` -- never on
/// `first_pixel`, `stride`, or which caller happens to own that pixel -- any partition
/// of a frame's pixels into disjoint interleaved sets, traced independently and
/// recombined with [`scatter_interleaved`], reproduces the exact same per-pixel sums a
/// single unpartitioned call over the whole frame would produce. That is what lets a
/// desktop thread pool and a browser's Web Worker pool call this same function with
/// different `first_pixel`/`stride` splits and still agree bit-for-bit with each other
/// and with a single-threaded reference trace.
///
/// # Errors
///
/// The typed [`SceneError`] of the first rule the frame breaks (the camera, the frame size, a
/// plane, the material or its zoning, the intersection arena), or [`SceneError::Partition`] for
/// a stride of 0. A refused frame never returns an empty or untouched result.
/// [`SceneError::FieldSolve`] when a sample lost light to a failed field solve; a caller that can
/// keep the valid sums uses [`trace_pixels_interleaved_surface_reported`].
pub fn trace_pixels_interleaved(
    scene: &FrameScene<'_>,
    plane_soa: &PlanesSoA32,
    first_pixel: u32,
    stride: u32,
    sample_offset: u32,
    spp: u32,
) -> Result<Vec<Vec3>, SceneError> {
    trace_pixels_interleaved_geom(
        scene,
        &[],
        Fluorescence::none(),
        plane_soa,
        PixelPartition {
            first_pixel,
            stride,
        },
        SampleRange {
            offset: sample_offset,
            count: spp,
        },
    )
}

/// [`trace_pixels_interleaved`] for a stone with tools.
///
/// `scene.planes` stay the polyhedron and `tools` are subtracted from it; `plane_soa` is
/// the arena built from `scene.planes` alone. `FrameScene` carries no tools field of its
/// own because it is constructed by struct literal in the desktop, worker and web
/// crates, so the tools ride beside it here instead; the `fluorescence` of the material
/// rides beside the tools the same way. With empty `tools` and an empty `fluorescence`
/// the sums are [`trace_pixels_interleaved`]'s, bit for bit. A fluorescent frame, or a stone
/// with more tools than the GPU kernels trace, never reaches the GPU (see
/// `gpu_backend::scene_routes_to_gpu_with_tools`), so this CPU path is the one that traces it;
/// a concave stone within the limit is also traced by the GPU
/// (`GpuBackend::try_accumulate_geom`), with this function as its reference.
///
/// `partition` is the interleaved share of the pixels and `samples` the sample range.
///
/// # Errors
///
/// As [`trace_pixels_interleaved`], and [`SceneError::Tool`] for an invalid or too many tools.
pub fn trace_pixels_interleaved_geom(
    scene: &FrameScene<'_>,
    tools: &[ToolPrimitive],
    fluorescence: &Fluorescence,
    plane_soa: &PlanesSoA32,
    partition: PixelPartition,
    samples: SampleRange,
) -> Result<Vec<Vec3>, SceneError> {
    trace_pixels_interleaved_surface(
        scene,
        StoneExtras {
            tools,
            fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        plane_soa,
        partition.first_pixel,
        partition.stride,
        samples.offset,
        samples.count,
    )
}

/// [`trace_pixels_interleaved_geom`] with the surface finish of the facets and edges.
///
/// `extras` is the [`StoneExtras`] (tools, fluorescence, surface); the surface carries the per-facet
/// [`FacetSurface`](crate::optics::raytracer::surface::FacetSurface) words, the faceting machine
/// and the abraded-edge setting. With [`SurfaceScene::IDEAL`] the sums are
/// [`trace_pixels_interleaved_geom`]'s, bit for bit. The facet finish list is merged with the
/// ground words once here, not once per sample; so are the material's zone kernels
/// ([`PreparedMaterial`]).
///
/// # Errors
///
/// As [`trace_pixels_interleaved_geom`], [`SceneError::Surface`] for invalid surface settings and
/// [`SceneError::FieldSolve`] as there.
pub fn trace_pixels_interleaved_surface(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    first_pixel: u32,
    stride: u32,
    sample_offset: u32,
    spp: u32,
) -> Result<Vec<Vec3>, SceneError> {
    trace_pixels_interleaved_surface_reported(
        scene,
        extras,
        plane_soa,
        PixelPartition {
            first_pixel,
            stride,
        },
        SampleRange {
            offset: sample_offset,
            count: spp,
        },
    )?
    .into_complete()
}

/// [`trace_pixels_interleaved_surface`] that keeps the sums when a field solve fails.
///
/// The failed channel adds no light; the report names every pixel this happened to.
///
/// # Errors
///
/// The frame refusals of [`trace_pixels_interleaved_surface`].
pub fn trace_pixels_interleaved_surface_reported(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    partition: PixelPartition,
    samples: SampleRange,
) -> Result<TracedPartition, SceneError> {
    let checked = validate_cpu(scene, extras, plane_soa)?;
    let num_pixels = checked.layout().pixels();
    if partition.stride == 0 {
        return Err(SceneError::Partition);
    }
    let extras = SceneExtras::new(scene, extras, &checked)?;
    Ok(trace_partition_prepared(
        num_pixels,
        partition,
        samples,
        |pixel, rot, sample| cpu_sample_xyz(scene, &extras, plane_soa, pixel, rot, sample),
    ))
}

fn trace_partition_prepared(
    num_pixels: usize,
    partition: PixelPartition,
    samples: SampleRange,
    sample: impl Fn(u32, &PixelRotations, u32) -> (Vec3, FieldSolveFailures),
) -> TracedPartition {
    // A stop check that never answers true always yields the partition.
    trace_partition_prepared_until(num_pixels, partition, samples, sample, || false).unwrap_or_else(
        || TracedPartition {
            sums: Vec::new(),
            solve_report: FrameSolveReport::default(),
        },
    )
}

/// How many pixels a partition traces between two polls of its stop check.
pub const STOP_POLL_PIXELS: usize = 64;

/// [`trace_partition_prepared`] that polls `stop` every [`STOP_POLL_PIXELS`] pixels and gives up
/// with `None` once it answers true. A pass that is not stopped has the same sums bit for bit.
fn trace_partition_prepared_until(
    num_pixels: usize,
    partition: PixelPartition,
    samples: SampleRange,
    sample: impl Fn(u32, &PixelRotations, u32) -> (Vec3, FieldSolveFailures),
    stop: impl Fn() -> bool,
) -> Option<TracedPartition> {
    let PixelPartition {
        first_pixel,
        stride,
    } = partition;
    let SampleRange {
        offset: sample_offset,
        count: spp,
    } = samples;
    let mut out = Vec::with_capacity(partition_len(num_pixels, first_pixel, stride));
    let mut solve_report = FrameSolveReport::default();
    let mut pixel = first_pixel;
    while (pixel as usize) < num_pixels {
        if out.len() % STOP_POLL_PIXELS == 0 && stop() {
            return None;
        }
        let mut sum = Vec3::ZERO;
        // Per pixel, not per sample: the rotations depend on `pixel` alone (see
        // `PixelRotations`), so hoisting them leaves every sample's draws unchanged.
        let rot = pixel_rotations(pixel);
        for local_sample in 0..spp {
            // The sample index is a stream position that wraps, as in the Ray-Traced frame.
            let sample_num = sample_offset.wrapping_add(local_sample);
            let (value, failures) = sample(pixel, &rot, sample_num);
            solve_report.record(pixel, failures);
            add_finite_sample(&mut sum, value);
        }
        out.push(sum);
        // A step past `u32::MAX` ends the partition instead of wrapping to an earlier pixel.
        let Some(next) = pixel.checked_add(stride) else {
            break;
        };
        pixel = next;
    }
    Some(TracedPartition {
        sums: out,
        solve_report,
    })
}

/// Traces one adaptive pass: samples `first_sample..first_sample + spp` for every pixel of the
/// `live` tiles, added into the full-frame buffers `sum` and `half_b`.
///
/// `extras` is as in [`trace_pixels_interleaved_surface`]. `sum` receives every sample, `half_b`
/// only the samples with an odd absolute index; pixels outside the live tiles are untouched in
/// both. Each pixel's samples are the ones [`trace_pixels_interleaved_surface`] traces for the
/// same pixel and sample indices, bit for bit, and are added in ascending sample order (a pixel's
/// pass total is formed first, then added to the buffer, as [`scatter_interleaved`] does). A
/// non-finite sample is dropped, like there.
///
/// Does nothing when the buffers are not `scene.width * scene.height` long or `live` was built
/// for another frame size.
///
/// `pass` is the sample range of the pass (`offset` the first sample).
///
/// # Errors
///
/// As [`trace_pixels_interleaved_surface`], and [`SceneError::Buffer`] when a buffer or `live` does
/// not describe this frame. Nothing is written when a frame or buffer is refused. After
/// [`SceneError::FieldSolve`] the buffers hold the valid contributions of the pass;
/// [`trace_live_tiles_surface_reported`] names the pixels.
pub fn trace_live_tiles_surface(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    live: &LiveTiles,
    pass: SampleRange,
    sum: &mut [Vec3],
    half_b: &mut [Vec3],
) -> Result<(), SceneError> {
    let buffers = (sum, half_b);
    let report = trace_live_tiles_surface_reported(scene, extras, plane_soa, live, pass, buffers)?;
    require_complete(&report)
}

/// [`trace_live_tiles_surface`] that reports the pixels a failed field solve took light from.
///
/// `buffers` is the full-frame `(sum, half_b)`.
///
/// # Errors
///
/// The frame and buffer refusals of [`trace_live_tiles_surface`]; nothing is written then.
pub fn trace_live_tiles_surface_reported(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    live: &LiveTiles,
    pass: SampleRange,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
) -> Result<FrameSolveReport, SceneError> {
    let checked = validate_cpu(scene, extras, plane_soa)?;
    check_live_buffers(scene, checked.layout().pixels(), live, (&*sum, &*half_b))?;
    let extras = SceneExtras::new(scene, extras, &checked)?;
    Ok(trace_live_tiles_prepared(
        scene,
        live,
        pass,
        (sum, half_b),
        |_, pixel, rot, sample| cpu_sample_xyz(scene, &extras, plane_soa, pixel, rot, sample),
    ))
}

const fn check_live_buffers(
    scene: &FrameScene<'_>,
    count: usize,
    live: &LiveTiles,
    (sum, odd): (&[Vec3], &[Vec3]),
) -> Result<(), SceneError> {
    let matches = sum.len() == count
        && odd.len() == count
        && live.width() == scene.width
        && live.height() == scene.height;
    if matches {
        Ok(())
    } else {
        Err(SceneError::Buffer)
    }
}

fn trace_live_tiles_prepared(
    scene: &FrameScene<'_>,
    live: &LiveTiles,
    pass: SampleRange,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
    sample: impl Fn((u32, u32), u32, &PixelRotations, u32) -> (Vec3, FieldSolveFailures),
) -> FrameSolveReport {
    let mut report = FrameSolveReport::default();
    let SampleRange {
        offset: first_sample,
        count: spp,
    } = pass;
    for &tile in live.indices() {
        let (x0, y0, x1, y1) = live.tile_rect(tile);
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = y.wrapping_mul(scene.width).wrapping_add(x);
                let rot = pixel_rotations(pixel);
                let mut pass_sum = Vec3::ZERO;
                let mut pass_odd = Vec3::ZERO;
                for local_sample in 0..spp {
                    let sample_num = first_sample.wrapping_add(local_sample);
                    let (value, failures) = sample((x, y), pixel, &rot, sample_num);
                    report.record(pixel, failures);
                    add_finite_sample(&mut pass_sum, value);
                    if !sample_num.is_multiple_of(2) {
                        add_finite_sample(&mut pass_odd, value);
                    }
                }
                sum[pixel as usize] += pass_sum;
                half_b[pixel as usize] += pass_odd;
            }
        }
    }
    report
}

/// The pass loop of both CPU adaptive entries: the passes grow with the samples done, so
/// the convergence check runs a few dozen times, not after every `pass_spp` samples.
pub(crate) fn growing_run(
    scene: &FrameScene<'_>,
    settings: &AdaptiveSettings,
    sample_offset: u32,
) -> Result<AdaptiveRun, AdaptiveSettingsError> {
    FrameLayout::new(scene.width, scene.height).map_err(AdaptiveSettingsError::Scene)?;
    Ok(AdaptiveRun::new(*settings, scene.width, scene.height)?
        .with_sample_offset(sample_offset)
        .with_growing_passes())
}

/// Renders a whole frame with adaptive sampling on the CPU.
///
/// Prepares the scene once for the passes of an [`AdaptiveRun`]. `extras` is as in
/// [`trace_pixels_interleaved_surface`], `sample_offset` the absolute index of the first sample
/// and `scale` the display multiplier of the convergence check (see [`AdaptiveRun::finish_pass`]).
/// The passes grow with the samples done ([`AdaptiveRun::with_growing_passes`]), as in the export
/// worker and the resident run, so the convergence check runs a few dozen times rather than after
/// every `pass_spp` samples. The same inputs give a byte-identical image.
///
/// # Errors
///
/// Returns the rule `settings` breaks, see [`AdaptiveSettings::validate`].
pub fn render_adaptive_surface(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    settings: &AdaptiveSettings,
    sample_offset: u32,
    scale: f32,
) -> Result<AdaptiveImage, AdaptiveSettingsError> {
    let checked = validate_cpu(scene, extras, plane_soa).map_err(AdaptiveSettingsError::Scene)?;
    let run = growing_run(scene, settings, sample_offset)?;
    let extras = SceneExtras::new(scene, extras, &checked).map_err(AdaptiveSettingsError::Scene)?;
    let mut solve_report = FrameSolveReport::default();
    let mut image = run.run_with(scale, |pass, sum, half_b| {
        solve_report.merge(trace_live_tiles_prepared(
            scene,
            &pass.live,
            SampleRange {
                offset: pass.first_sample,
                count: pass.spp,
            },
            (sum, half_b),
            |_, pixel, rot, sample| cpu_sample_xyz(scene, &extras, plane_soa, pixel, rot, sample),
        ));
    });
    image.solve_report = solve_report;
    Ok(image)
}

struct CurrentCache<'c, 'f, 'g> {
    cache: &'c PathCacheFrame<'f, 'g>,
    shader: Shader<'c, 'c>,
}

fn current_cache<'c, 'a: 'c, 'f, 'g>(
    cache: Option<&'c PathCacheFrame<'f, 'g>>,
    scene: &FrameScene<'a>,
    extras: StoneExtras<'_>,
    prepared: &SceneExtras<'_>,
) -> Option<CurrentCache<'c, 'f, 'g>> {
    let cache = cache?;
    match cache.current_shader_with_surface(scene, extras, &prepared.surface, &prepared.prepared) {
        Ok(shader) => Some(CurrentCache { cache, shader }),
        Err(reason) => {
            tracing::debug!(%reason, "Tracing the whole CPU pass without the path cache");
            None
        }
    }
}

/// One sample of pixel `(x, y)`: shaded from the path cache when the pixel has cached positions,
/// else traced exactly as [`cpu_sample_xyz`] does.
fn cached_sample_xyz(
    scene: &FrameScene<'_>,
    extras: &SceneExtras<'_>,
    plane_soa: &PlanesSoA32,
    cache_and_shader: (&PathCacheFrame<'_, '_>, &Shader<'_, '_>),
    (x, y): (u32, u32),
    sample_num: u32,
    rot: &PixelRotations,
) -> (Vec3, FieldSolveFailures) {
    let (cache, shader) = cache_and_shader;
    cache
        .shade_sample(shader, (x, y), sample_num, rot)
        .map_or_else(
            || {
                cpu_sample_xyz(
                    scene,
                    extras,
                    plane_soa,
                    y.wrapping_mul(scene.width).wrapping_add(x),
                    rot,
                    sample_num,
                )
            },
            |parts| (parts.total(), parts.lost),
        )
}

/// [`trace_live_tiles_surface`] with an optional path cache.
///
/// With `cache` set (and built for this frame size), every pixel the cache has positions for is
/// shaded from its records (`PathCacheFrame::shade_sample`), every other pixel is traced as
/// there; the pass total and the odd-index total are formed and added exactly as there. With
/// `None`, or a cache of another frame size, this is [`trace_live_tiles_surface`] itself, bit
/// for bit.
///
/// `pass` is the sample range of the pass and `buffers` the full-frame `(sum, half_b)`. A cache is
/// only built for an eligible stone (see `PathCacheFrame::new`), so an ineligible render passes
/// `None`.
///
/// # Errors
///
/// As [`trace_live_tiles_surface`], with the same buffer contract.
pub fn trace_live_tiles_surface_cached(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    plane_soa: &PlanesSoA32,
    live: &LiveTiles,
    pass: SampleRange,
    buffers: (&mut [Vec3], &mut [Vec3]),
    cache: Option<&PathCacheFrame<'_, '_>>,
) -> Result<(), SceneError> {
    let checked = validate_cpu(scene, extras, plane_soa)?;
    check_live_buffers(
        scene,
        checked.layout().pixels(),
        live,
        (&*buffers.0, &*buffers.1),
    )?;
    let prepared = SceneExtras::new(scene, extras, &checked)?;
    let current = current_cache(cache, scene, extras, &prepared);
    require_complete(&trace_live_cached_prepared(
        scene,
        &prepared,
        plane_soa,
        live,
        pass,
        buffers,
        current.as_ref(),
    ))
}

fn trace_live_cached_prepared(
    scene: &FrameScene<'_>,
    prepared: &SceneExtras<'_>,
    plane_soa: &PlanesSoA32,
    live: &LiveTiles,
    pass: SampleRange,
    buffers: (&mut [Vec3], &mut [Vec3]),
    current: Option<&CurrentCache<'_, '_, '_>>,
) -> FrameSolveReport {
    if let Some(current) = current {
        trace_live_tiles_prepared(scene, live, pass, buffers, |xy, _, rot, sample| {
            cached_sample_xyz(
                scene,
                prepared,
                plane_soa,
                (current.cache, &current.shader),
                xy,
                sample,
                rot,
            )
        })
    } else {
        trace_live_tiles_prepared(scene, live, pass, buffers, |_, pixel, rot, sample| {
            cpu_sample_xyz(scene, prepared, plane_soa, pixel, rot, sample)
        })
    }
}

/// Adds one partition's `sums` back into the full-frame buffer `dst`.
///
/// `sums` must be in the same `first_pixel, first_pixel + stride, …` order
/// [`trace_pixels_interleaved`] produced them in -- this scatters them into `dst` at
/// those same pixel indices. ADDS rather than overwrites, matching every other
/// accumulation buffer in this crate (see `renderer::gpu::hybrid`'s "Merge convention"
/// doc): summing several partitions' scatters into the same zero-initialised buffer
/// reproduces a single unpartitioned trace's sums exactly.
///
/// # Panics
///
/// Panics if `sums` has more entries than `dst` has pixels starting at `first_pixel`
/// and stepping by `stride` -- i.e. if it was not produced by a
/// [`trace_pixels_interleaved`] call against a `dst`-shaped frame with the same
/// `first_pixel`/`stride`.
pub fn scatter_interleaved(dst: &mut [Vec3], first_pixel: u32, stride: u32, sums: &[Vec3]) {
    // Stride 0 is allowed through: `partition_len` treats it as 1, which would flag a caller that
    // scatters a stride-0 partition however it was traced.
    debug_assert!(
        stride == 0 || sums.len() == partition_len(dst.len(), first_pixel, stride),
        "a short or foreign partition"
    );
    let mut pixel = first_pixel as usize;
    for &sum in sums {
        dst[pixel] += sum;
        pixel = pixel.saturating_add(stride as usize);
    }
}

#[cfg(test)]
mod solve_report_tests;
#[cfg(test)]
mod stop_tests;
#[cfg(test)]
mod tests;
