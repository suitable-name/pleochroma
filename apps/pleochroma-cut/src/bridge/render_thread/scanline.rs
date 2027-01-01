//! The CPU scanline tracer: renders one full frame in parallel on the threads of the live
//! CPU budget (`live_cpu_budget::partition`).

use super::{
    gpu_backend::{BackendFrame, GuideBuffers},
    pass_end::{PassDecline, PassEnd},
    rows::trace_rows,
};
use crate::bridge::{StopCheck, solve_note::warn_solve_failures};
use glam::Vec3;
use pleochroma::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::raytracer::{
        FacetFinish, FrameSolveReport, HitRecord, StudioLights, build_plane_soa, pixel_rotations,
        sample_draws,
        surface::merged_facet_finishes,
        transport::{
            PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared,
            trace_spectral_ray_prepared_reported,
        },
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

/// One row's worth of the output buffers, handed to one thread.
struct RowSlices<'a> {
    acc: &'a mut [Vec3],
    /// `None` when the frame writes no guides.
    guides: Option<GuideRow<'a>>,
}

/// One row's worth of the three guide buffers.
struct GuideRow<'a> {
    depth: &'a mut [f32],
    normal: &'a mut [Vec3],
    facet: &'a mut [i32],
}

/// The first `height` rows of `accum` and, when there are guides, of the guide buffers, each
/// with its own number.
fn split_rows<'a>(
    accum: &'a mut [Vec3],
    guides: Option<GuideBuffers<'a>>,
    (width, height): (usize, usize),
) -> Vec<(usize, RowSlices<'a>)> {
    let Some(GuideBuffers {
        depth,
        normal,
        facet_id,
    }) = guides
    else {
        return accum
            .chunks_mut(width)
            .map(|acc| RowSlices { acc, guides: None })
            .enumerate()
            .take(height)
            .collect();
    };
    accum
        .chunks_mut(width)
        .zip(depth.chunks_mut(width))
        .zip(normal.chunks_mut(width))
        .zip(facet_id.chunks_mut(width))
        .map(|(((acc, depth), normal), facet)| RowSlices {
            acc,
            guides: Some(GuideRow {
                depth,
                normal,
                facet,
            }),
        })
        .enumerate()
        .take(height)
        .collect()
}

#[cfg(test)]
mod cancel_tests;
#[cfg(test)]
mod solve_report_tests;

/// [`render_frame_scanlines_cancellable`] with a flag nobody raises.
#[cfg(test)]
pub(super) fn render_frame_scanlines(
    frame: &BackendFrame<'_>,
    buffers: (&mut [Vec3], Option<GuideBuffers<'_>>),
) {
    let _ = render_frame_scanlines_cancellable(frame, buffers, &AtomicBool::new(false));
}

/// Stops between samples when the camera changes. A partial frame must be discarded.
///
/// `Done` with what the frame lost to failed field solves; see [`PassEnd`] for the other
/// two ends.
pub(super) fn render_frame_scanlines_cancellable(
    frame: &BackendFrame<'_>,
    buffers: (&mut [Vec3], Option<GuideBuffers<'_>>),
    cancel: &AtomicBool,
) -> PassEnd<FrameSolveReport> {
    let num_threads = pleochroma::renderer::tonemap::live_cpu_budget::partition().0;
    render_frame_scanlines_with_threads_cancellable(frame, buffers, num_threads, cancel)
}

/// [`render_frame_scanlines_cancellable`] on `num_threads` threads (at least one), the calling
/// one among them.
///
/// The hybrid CPU+GPU frame passes a share of the budget smaller than all cores: the GPU
/// driver and display threads are runnable at the same time, and a tracer thread on every
/// core lost to GPU-only in the worker's identical split (0.58x). Each row is claimed once
/// and each pixel depends only on its index, so the output is bit-identical for any thread
/// count.
pub(super) fn render_frame_scanlines_with_threads_cancellable(
    frame: &BackendFrame<'_>,
    buffers: (&mut [Vec3], Option<GuideBuffers<'_>>),
    num_threads: usize,
    cancel: &AtomicBool,
) -> PassEnd<FrameSolveReport> {
    render_frame_scanlines_until(
        frame,
        buffers,
        (num_threads, &|| cancel.load(Ordering::Relaxed)),
    )
}

/// Renders one full frame's scanlines in parallel, accumulating each pixel's radiance into
/// the sum and, when guide buffers are given, its PRIMARY-ray first hit (depth, normal, facet
/// index) into them; they feed the À-Trous denoiser. Tone-mapping is not done here:
/// `denoise_and_tonemap_frame` runs once over the whole frame afterwards, since the
/// denoiser needs every pixel's guide data at once.
///
/// The frame ends once `stop` says `true`: asked before every row and before every sample, so
/// a stop costs no further sample of that thread.
fn render_frame_scanlines_until(
    frame: &BackendFrame<'_>,
    (accum, guides): (&mut [Vec3], Option<GuideBuffers<'_>>),
    (num_threads, stop): (usize, StopCheck<'_>),
) -> PassEnd<FrameSolveReport> {
    if stop() {
        return PassEnd::Cancelled;
    }
    let width = frame.width;
    let height = frame.height;
    if width == 0 || height == 0 {
        return PassEnd::Done(FrameSolveReport::default());
    }
    let prepared = match PreparedMaterial::try_new(frame.material) {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::debug!(%error, "CPU scanlines declined the material");
            return PassEnd::Declined(PassDecline::Material(error));
        }
    };
    let _lease = pleochroma::renderer::tonemap::live_cpu_budget::single_core_lease();
    let _trace_lease = pleochroma::renderer::tonemap::live_cpu_budget::trace_lease();
    let num_threads = num_threads
        .min(pleochroma::renderer::tonemap::live_cpu_budget::partition().0)
        .max(1);
    let width_usize = width as usize;

    let rows = split_rows(accum, guides, (width_usize, height as usize));

    // Built once per call, not per traced sample: `trace_spectral_ray_with_finish` would
    // rebuild this SIMD arena from `frame.planes` on every sample. The arena depends only on
    // `frame.planes`, which is fixed for the frame, so results stay bit-identical.
    let plane_soa = build_plane_soa(frame.planes);
    // Each tool's pieces are built once per call, not per traced sample.
    let prepared_tools = PreparedTools::new(frame.tools);
    // A ground facet surface is also a frosted facet to the readers of the finish list; merged
    // once per frame (borrowed untouched for every stone without one).
    let merged_finishes = merged_facet_finishes(frame.facet_finishes, frame.surface.facet_surfaces);
    // The studio lights of the frame's environment, built once for the whole pass.
    let lights = frame.environment.studio_lights();
    let job = ScanlineJob {
        frame,
        planes: &plane_soa,
        tools: &prepared_tools,
        finishes: &merged_finishes,
        prepared: &prepared,
        lights: lights.as_ref(),
        stop,
    };
    let reports = trace_rows(
        num_threads,
        rows,
        |(y, row), lost: &mut FrameSolveReport| !stop() && trace_row(&job, y, row, lost),
    );
    // A live frame keeps the picture of its valid samples; the caller shows the note.
    let mut solve_report = FrameSolveReport::default();
    for lost in reports {
        solve_report.merge(lost);
    }
    frame_end(solve_report, stop(), warn_solve_failures)
}

/// The end of a frame whose threads are done. Only a frame that is handed out tells what it
/// lost: a cut-off one is discarded, and its retry would tell it again.
fn frame_end(
    lost: FrameSolveReport,
    stopped: bool,
    warn: impl FnOnce(&FrameSolveReport),
) -> PassEnd<FrameSolveReport> {
    if stopped {
        return PassEnd::Cancelled;
    }
    warn(&lost);
    PassEnd::Done(lost)
}

struct ScanlineJob<'a, 'scene> {
    frame: &'a BackendFrame<'scene>,
    planes: &'a pleochroma::simd::PlanesSoA32,
    tools: &'a PreparedTools,
    finishes: &'a [FacetFinish],
    prepared: &'a PreparedMaterial<'a>,
    /// The studio lights of the frame's environment (`None` for an HDR map).
    lights: Option<&'a StudioLights>,
    stop: StopCheck<'a>,
}

fn trace_row(
    job: &ScanlineJob<'_, '_>,
    y: usize,
    row: RowSlices<'_>,
    report: &mut FrameSolveReport,
) -> bool {
    let ScanlineJob {
        frame,
        planes: plane_soa,
        tools: prepared_tools,
        finishes,
        prepared,
        lights,
        stop,
    } = *job;
    let width = frame.width;
    let height = frame.height;
    let width_usize = width as usize;
    let RowSlices {
        acc: acc_row,
        mut guides,
    } = row;
    for x in 0..width_usize {
        let global_pixel_idx =
            u32::try_from(y * width_usize + x).expect("pixel index of a frame fits u32");
        let mut sample_sum = Vec3::ZERO;
        let mut primary_hit: Option<HitRecord> = None;

        // Per-pixel Cranley-Patterson rotations for the stratified pixel-jitter and
        // hero-wavelength draws below, pure functions of `global_pixel_idx`. Must stay in
        // sync with `pleochroma-worker/src/render_core/mod.rs::trace_into`, which computes
        // through the same shared functions.
        let rot = pixel_rotations(global_pixel_idx);

        for sample_number in frame.sample_offset..frame.sample_offset + frame.spp {
            if stop() {
                return false;
            }
            let draws = sample_draws(global_pixel_idx, sample_number, &rot);

            let ray = frame.camera.generate_ray(
                x as f32,
                y as f32,
                width as f32,
                height as f32,
                draws.jitter_x,
                draws.jitter_y,
            );

            // `finishes`: the finishes of the frame with every ground facet surface added as
            // frosted; empty for a stone that is polished all over.
            let (sample_xyz, failed) = trace_spectral_ray_prepared_reported(
                TraceRequest {
                    ray: TraceRay {
                        initial_ray: ray,
                        max_bounces: frame.max_bounces,
                        environment: frame.environment,
                        rng_seed: draws.seed,
                        hero_rand: draws.hero_rand,
                    },
                    geom: StoneGeometry {
                        planes: frame.planes,
                        tools: frame.tools,
                    },
                    plane_soa,
                    prepared_tools,
                    facet_finishes: finishes,
                    fluorescence: frame.fluorescence,
                    studio_lights: lights,
                },
                prepared,
                guides.is_some().then_some(&mut primary_hit),
                frame.surface,
            );
            report.record(global_pixel_idx, failed);

            // Non-finite samples are dropped: the accumulator never resets except on a scene
            // change, so one NaN or Inf would poison the pixel's running average from then on.
            if sample_xyz.is_finite() {
                sample_sum += sample_xyz;
            }
        }

        acc_row[x] += sample_sum;
        // `primary_hit` is the first hit of the LAST sample traced in this call (the hero
        // channel). AA jitter can put consecutive samples on different facets at a silhouette
        // edge. The denoiser's facet-identity term is a hard Kronecker delta, so a facet id
        // one sample stale costs at most a conservative edge stop, never a wrong blend.
        if let Some(row) = guides.as_mut() {
            row.depth[x] = primary_hit.map_or(1.0e6, |h| h.t);
            row.normal[x] = primary_hit.map_or(Vec3::ZERO, |h| h.normal);
            row.facet[x] = primary_hit.map_or(-1, |h| {
                i32::try_from(h.facet_idx).expect("facet index fits i32")
            });
        }
    }
    true
}

/// Estimates CPU sample throughput from at most 64 spatially distributed rays.
///
/// The probe has no image contribution: its deterministic samples are measured, then
/// discarded. It does not hold up a camera update for a full CPU pass. Two milliseconds is
/// a soft limit checked after each ray; a ray already inside the optical kernel must finish
/// before cancellation.
pub(super) fn measure_cpu_rate(frame: &BackendFrame<'_>, cancel: &AtomicBool) -> Option<f64> {
    if cancel.load(Ordering::Relaxed) || frame.width == 0 || frame.height == 0 {
        return None;
    }
    let prepared = match PreparedMaterial::try_new(frame.material) {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::debug!(%error, "CPU rate probe declined the material");
            return None;
        }
    };
    let planes = build_plane_soa(frame.planes);
    let prepared_tools = PreparedTools::new(frame.tools);
    let finishes = merged_facet_finishes(frame.facet_finishes, frame.surface.facet_surfaces);
    let lights = frame.environment.studio_lights();
    let started = std::time::Instant::now();
    let mut completed = 0u32;
    for sample in 0..64u32 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        // A permutation of an 8x8 grid, beginning near the gem's centre.
        let cell = (sample * 37 + 27) % 64;
        let x = ((cell % 8 * 2 + 1) * frame.width / 16).min(frame.width.saturating_sub(1));
        let y = ((cell / 8 * 2 + 1) * frame.height / 16).min(frame.height.saturating_sub(1));
        let pixel = y * frame.width + x;
        let draws = sample_draws(pixel, frame.sample_offset, &pixel_rotations(pixel));
        let ray = frame.camera.generate_ray(
            x as f32,
            y as f32,
            frame.width as f32,
            frame.height as f32,
            draws.jitter_x,
            draws.jitter_y,
        );
        let value = trace_spectral_ray_prepared(
            TraceRequest {
                ray: TraceRay {
                    initial_ray: ray,
                    max_bounces: frame.max_bounces,
                    environment: frame.environment,
                    rng_seed: draws.seed,
                    hero_rand: draws.hero_rand,
                },
                geom: frame.stone(),
                plane_soa: &planes,
                prepared_tools: &prepared_tools,
                facet_finishes: &finishes,
                fluorescence: frame.fluorescence,
                studio_lights: lights.as_ref(),
            },
            &prepared,
            None,
            frame.surface,
        );
        let _ = std::hint::black_box(value);
        completed += 1;
        if started.elapsed() >= std::time::Duration::from_millis(2) {
            break;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let workers = pleochroma::renderer::tonemap::live_cpu_budget::partition().0;
    let workers = f64::from(u32::try_from(workers).unwrap_or(u32::MAX));
    // Conservative scaling: memory traffic and thread coordination make a pool less than
    // perfectly linear. Actual hybrid frames replace this estimate.
    let pixels = f64::from(frame.width) * f64::from(frame.height);
    Some(
        f64::from(completed) * workers * 0.5 / (started.elapsed().as_secs_f64().max(1e-9) * pixels),
    )
}
