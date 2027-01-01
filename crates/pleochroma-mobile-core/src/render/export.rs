//! The local picture export: a scene snapshot at export size, traced to a sample target
//! and encoded as a PNG with an ICC profile for the chosen color space.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use glam::Vec3;
use pleochroma::{
    cast::{f32_to_u32, f64_to_f32},
    color::ColorSpace,
    render_setup::encode_png_with_icc,
    renderer::{
        env_map::EnvironmentMap,
        tonemap::{tonemap_to_rgba_with_threads, tonemap_wide_gamut_with_threads},
    },
    share_out::share_out,
};
use pleochroma_web_core::{
    display::{MAX_EXPORT_EDGE, export_size},
    render::{
        Accumulator, ChunkAssignment, ChunkDecline, ChunkOutcome, ChunkPlanner, ChunkRange,
        ChunkTrace, EXPORT_MAX_SPP, EXPORT_MIN_SPP,
    },
    scene::{CustomMaterialSpec, GeometrySceneSpec, OwnedScene},
};

use super::{
    DesignScene, ExportRequest, PROBE_WAIT_SENTENCE, RenderView, base_workers,
    choice::{cpu_reason, engine_of},
    scene,
};
use crate::{
    app_state::AppState,
    remote::{final_image::with_warning, rendering::RemoteConfig},
    settings::RenderBackend,
};

#[cfg(test)]
mod tests;

/// The message of a cancelled export.
pub const CANCELLED: &str = "The export was cancelled.";

/// The shortest export edge in pixels.
const MIN_EXPORT_EDGE: u32 = 16;

/// Snapshots the scene for a picture export.
///
/// The size follows the live view's aspect (or the viewport's, or 4:3) with the requested
/// long edge. The long edge and the samples are capped by `settings.render.export_cap_px`
/// and `export_cap_spp`.
///
/// # Errors
///
/// A sentence for the user when there is nothing to render (see [`start`](super::start)).
pub fn export_job(state: &AppState, request: &ExportRequest) -> Result<ExportJob, String> {
    // No export is created while the GPU probe runs; the ask is remembered like a render's.
    if state.render.held_by_probe() {
        state.render.note_start_asked();
        return Err(PROBE_WAIT_SENTENCE.to_owned());
    }
    let settings = &state.settings.render;
    let mut engine = settings.engine_spec();
    if engine.is_ray() {
        engine.ray.aa_taps = 16;
    }
    // The same engine mark and "Use the CPU" choice as the live render.
    let backend = if cpu_reason(state, engine_of(engine), settings.backend).is_some() {
        RenderBackend::DeviceCpu
    } else {
        settings.backend
    };
    let (view_width, view_height) = state.render.view.map_or_else(
        || {
            let (width, height) = state.viewport.view_size;
            if width >= 1.0 && height >= 1.0 {
                (f32_to_u32(width), f32_to_u32(height))
            } else {
                (4, 3)
            }
        },
        |view| (view.width, view.height),
    );
    let cap = settings
        .export_cap_px
        .clamp(MIN_EXPORT_EDGE, MAX_EXPORT_EDGE);
    let long_edge = request.long_edge_px.clamp(MIN_EXPORT_EDGE, cap);
    let (width, height) = export_size(view_width, view_height, long_edge);
    let path_spp = request
        .spp
        .clamp(EXPORT_MIN_SPP, EXPORT_MAX_SPP)
        .min(settings.export_cap_spp.max(1));
    let spp = engine.target_samples(path_spp);
    let prepared = scene::prepare(state, RenderView { width, height })?;
    let scene = DesignScene::new(
        GeometrySceneSpec {
            scene: prepared.key.spec,
            tools: prepared.key.tools,
        },
        prepared.key.effects,
    );
    Ok(ExportJob {
        engine,
        width: scene.scene.width,
        height: scene.scene.height,
        scene,
        customs: prepared.key.customs,
        backend,
        remote: (settings.backend == RenderBackend::Remote).then(|| RemoteConfig {
            platform: Arc::clone(state.platform()),
            settings: state.settings.remote.clone(),
        }),
        hdr: prepared.hdr,
        policy: Arc::clone(&state.render.shared.policy),
        probe: state.render.shared.backend.probe(),
        spp,
        color_space: request.color_space.space(),
        workers: base_workers(state.render.cores),
        rate_per_thread: state.render.shared.rate_per_thread(),
    })
}

/// One traced chunk: its assignment, its sums (`None` when it was aborted), its time in
/// milliseconds and the field solves that failed in it.
type Traced = (
    ChunkAssignment,
    Result<Option<Vec<Vec3>>, ChunkDecline>,
    f64,
    u64,
);

/// A finished export: the PNG, and what to say about light it lost to failed field solves
/// (`None`: none failed).
pub type Exported = (Vec<u8>, Option<String>);

/// A picture export that owns everything it needs: the scene snapshot, the size and the
/// sample target. Send it to a thread and call [`Self::run`].
pub struct ExportJob {
    engine: pleochroma::renderer::engine::EngineSpec,
    scene: DesignScene,
    /// Custom material recipes and their optical data for the export scene.
    customs: Vec<CustomMaterialSpec>,
    backend: crate::settings::RenderBackend,
    remote: Option<crate::remote::rendering::RemoteConfig>,
    hdr: Option<Arc<EnvironmentMap>>,
    policy: Arc<crate::compute_policy::ComputePolicy>,
    /// The live render's GPU probe: the export reuses it, it never acquires the GPU again.
    probe: super::backend::GpuProbe,
    width: u32,
    height: u32,
    spp: u32,
    color_space: ColorSpace,
    workers: usize,
    /// Measured pixel-samples per millisecond of one thread, if the live render has run.
    rate_per_thread: Option<f64>,
}

impl ExportJob {
    /// The picture's width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The picture's height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Samples per pixel the export traces.
    #[must_use]
    pub const fn spp(&self) -> u32 {
        self.spp
    }

    /// A guess of how long [`Self::run`] takes, from the live render's measured speed.
    /// A local Path-Traced export needs a positive measured rate to have an estimate.
    #[must_use]
    pub fn estimate_seconds(&self) -> Option<f32> {
        if self.remote.is_some() || self.engine.is_ray() {
            return None;
        }
        let rate = self.rate_per_thread.filter(|rate| *rate > 0.0)?;
        let work = f64::from(self.width) * f64::from(self.height) * f64::from(self.spp);
        let millis = work / (rate * self.workers.max(1) as f64);
        Some(f64_to_f32(millis / 1000.0))
    }

    /// Whether this export would run on a Remote endpoint (so a server job can be made).
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// Hands the export to the endpoint as a durable server job instead of waiting for it.
    ///
    /// The server stores the scene, renders it on its own schedule and keeps the PNG, so the
    /// phone may disconnect, sleep or be closed and fetch it later (`remote::jobs`). Blocks
    /// for the upload only.
    ///
    /// # Errors
    ///
    /// [`CANCELLED`] when `cancel` was set; a sentence when the export is not Remote, the
    /// endpoint refuses (no job service, color zones, size), or the transport fails.
    pub fn submit_server_job(
        &self,
        label: &str,
        cancel: &AtomicBool,
    ) -> Result<crate::remote::jobs::JobInfo, String> {
        let remote = self.remote.as_ref().ok_or_else(|| {
            "Server jobs need the Remote backend. Select Remote in the Render view first."
                .to_owned()
        })?;
        let cancelled = || cancel.load(Ordering::Acquire);
        crate::remote::jobs::submit(
            remote.platform.as_ref(),
            &remote.settings,
            &self.scene,
            &self.customs,
            self.engine,
            self.hdr.as_ref(),
            self.spp,
            self.color_space,
            label,
            &self.policy,
            &cancelled,
        )
        .map_err(|error| {
            if cancelled() {
                CANCELLED.to_owned()
            } else {
                String::from(error)
            }
        })
    }

    /// The Remote half of [`Self::run`]: the endpoint renders, the phone tone-maps and
    /// encodes (or, for `DisplayOnly`, only attaches the ICC profile).
    fn run_remote(
        &self,
        remote: &crate::remote::rendering::RemoteConfig,
        progress: &dyn Fn(f32),
        cancel: &AtomicBool,
    ) -> Result<Exported, String> {
        let cancelled = || cancel.load(Ordering::Acquire);
        // A session ended by the caller's cancel reads as the export's own message.
        let message = |error: crate::remote::rendering::RunError| {
            if cancelled() {
                CANCELLED.to_owned()
            } else {
                String::from(error)
            }
        };
        if remote.settings.transfer == crate::settings::RemoteTransfer::DisplayOnly {
            // A coordinator renders, averages and tone-maps the range itself and
            // answers with the finished PNG; the phone only attaches the ICC profile.
            progress(0.0);
            return crate::remote::final_image::run(
                &crate::remote::final_image::FinalTarget {
                    platform: remote.platform.as_ref(),
                    settings: &remote.settings,
                    spec: &self.scene,
                    customs: &self.customs,
                    engine: self.engine,
                    hdr: self.hdr.as_ref(),
                    samples: self.spp,
                    color_space: self.color_space,
                },
                &self.policy,
                &cancelled,
                progress,
            )
            .map(with_warning)
            .map_err(message);
        }
        let output = crate::remote::rendering::run(
            remote.platform.as_ref(),
            &remote.settings,
            &self.scene,
            &self.customs,
            self.engine,
            self.hdr.as_ref(),
            self.spp,
            false,
            pleochroma_net::messages::RequestIntent::Batch,
            &self.policy,
            &cancelled,
            &|_| {},
            &|frame| progress((frame.samples as f32 / self.spp.max(1) as f32).min(1.0)),
        )
        .map_err(message)?;
        let _permit = self
            .policy
            .acquire(&cancelled)
            .ok_or_else(|| CANCELLED.to_owned())?;
        let scale = 1.0 / output.samples.max(1) as f32;
        let rgba = if self.color_space == ColorSpace::Srgb {
            tonemap_to_rgba_with_threads(&output.sum, scale, 1)
        } else {
            tonemap_wide_gamut_with_threads(&output.sum, scale, self.color_space, 1)
        };
        if cancelled() {
            return Err(CANCELLED.to_owned());
        }
        encode_png_with_icc(&rgba, self.width, self.height, self.color_space)
            .map(|png| with_warning((png, output.lost_light)))
    }

    /// Traces the picture and encodes it as a PNG.
    ///
    /// Blocks; run it on a thread of its own. It uses the render thread count, reports the
    /// fraction done (0.0 to 1.0) after every pass, and setting `cancel` ends it within a
    /// fraction of a second.
    ///
    /// # Errors
    ///
    /// [`CANCELLED`] when `cancel` was set; otherwise a sentence about what failed (a
    /// thread panicked, the PNG encoder failed).
    pub fn run(&self, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<Exported, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        if let Some(remote) = &self.remote {
            return self.run_remote(remote, progress, cancel);
        }
        // Material probing and scene allocation belong to this worker, never the sheet
        // callback. The GPU probe is the live render's own, so the export never acquires the
        // adapter and compiles the kernels a second time.
        let manager = super::backend::BackendManager::sharing(&self.probe);
        manager.select(self.backend);
        manager.begin(0);
        let (scene, backend) = {
            let _permit = self
                .policy
                .acquire(&|| cancel.load(Ordering::Relaxed))
                .ok_or_else(|| CANCELLED.to_owned())?;
            let mut scene = self
                .scene
                .build_with_customs(self.hdr.clone(), &self.customs)?;
            scene
                .set_engine(self.engine)
                .map_err(|reason| reason.message().to_owned())?;
            let backend = manager.prepare(&scene, 0)?;
            (scene, backend)
        };
        let partitions = if backend.is_gpu() {
            1
        } else {
            u32::try_from(self.workers).unwrap_or(1).max(1)
        };
        let pixels = self.width.saturating_mul(self.height);
        let mut planner = ChunkPlanner::new(partitions, pixels, self.spp);
        let mut acc = Accumulator::new(0, self.width, self.height, partitions);
        progress(0.0);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.to_owned());
            }
            // All partitions of one pass, so the pass completes before the next starts.
            let round: Vec<ChunkAssignment> = (0..partitions)
                .filter_map(|partition| planner.next_chunk(partition, acc.completed_passes()))
                .collect();
            if round.is_empty() {
                break;
            }
            for (assignment, sums, millis, failed_solves) in
                self.trace_round(&manager, &backend, &scene, &round, cancel)?
            {
                acc.add_failed_solves(0, failed_solves);
                let sums = sums.map_err(|decline| {
                    format!("The export stopped: the scene was refused ({decline}).")
                })?;
                let sums = sums.ok_or_else(|| {
                    if cancel.load(Ordering::Relaxed) {
                        CANCELLED.to_owned()
                    } else {
                        "The export stopped unexpectedly: the render backend failed.".to_owned()
                    }
                })?;
                planner.record_timing(assignment.first_pixel, assignment.spp, millis);
                let outcome = acc.add_chunk(
                    0,
                    assignment.first_pixel,
                    assignment.stride,
                    assignment.sample_offset,
                    assignment.spp,
                    sums,
                );
                if let ChunkOutcome::Rejected(reason) = outcome {
                    return Err(format!("The export stopped unexpectedly ({reason:?})."));
                }
            }
            progress((acc.sample_count() as f32 / self.spp.max(1) as f32).min(1.0));
        }
        let _permit = self
            .policy
            .acquire(&|| cancel.load(Ordering::Relaxed))
            .ok_or_else(|| CANCELLED.to_owned())?;
        let scale = 1.0 / acc.sample_count().max(1) as f32;
        let rgba = if self.color_space == ColorSpace::Srgb {
            tonemap_to_rgba_with_threads(acc.sum(), scale, 1)
        } else {
            tonemap_wide_gamut_with_threads(acc.sum(), scale, self.color_space, 1)
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        encode_png_with_icc(&rgba, self.width, self.height, self.color_space)
            .map(|png| (png, acc.solve_warning()))
    }

    /// Traces one chunk per partition of `round`, on helper threads and this one; a helper the system refuses only costs time.
    fn trace_round(
        &self,
        manager: &super::backend::BackendManager,
        backend: &super::backend::TraceBackend,
        scene: &OwnedScene,
        round: &[ChunkAssignment],
        cancel: &AtomicBool,
    ) -> Result<Vec<Traced>, String> {
        traced(|| {
            share_out(round.to_vec(), |assignment| {
                self.trace_chunk(manager, backend, scene, assignment, cancel)
            })
        })
    }

    /// Traces one chunk, again after a pause that stopped it.
    fn trace_chunk(
        &self,
        manager: &super::backend::BackendManager,
        backend: &super::backend::TraceBackend,
        scene: &OwnedScene,
        assignment: ChunkAssignment,
        cancel: &AtomicBool,
    ) -> Traced {
        let range = ChunkRange {
            first_pixel: assignment.first_pixel,
            stride: assignment.stride,
            sample_offset: assignment.sample_offset,
            spp: assignment.spp,
        };
        let started = Instant::now();
        let cancelled = || cancel.load(Ordering::Relaxed);
        let mut sums = None;
        let mut refusal = None;
        let mut failed_solves = 0;
        // Set when the trace was stopped by a pause (not by a cancel): only that retries; a
        // trace that fails on its own ends the export.
        let paused = AtomicBool::new(false);
        while !cancelled() {
            let Some(permit) = self.policy.acquire(&cancelled) else {
                break;
            };
            let traced = manager.trace(
                backend,
                scene,
                range,
                cancel,
                &|| {
                    if cancelled() {
                        return true;
                    }
                    let pause = self.policy.paused();
                    if pause {
                        paused.store(true, Ordering::Release);
                    }
                    pause
                },
                0,
            );
            drop(permit);
            // Each attempt replaces the chunk, so only the last one counts.
            failed_solves = 0;
            match traced {
                ChunkTrace::Traced(done) => sums = Some(done),
                // The export keeps the valid sums.
                ChunkTrace::Incomplete(done, report) => {
                    failed_solves = report.solve_count();
                    sums = Some(done);
                }
                ChunkTrace::Aborted => sums = None,
                // A refused scene ends the export with its reason; no retry.
                ChunkTrace::Declined(decline) => {
                    refusal = Some(decline);
                    break;
                }
            }
            // A thermal/background pause retries the same uncommitted chunk.
            if sums.is_some() || !paused.swap(false, Ordering::AcqRel) {
                break;
            }
        }
        let result = refusal.map_or(Ok(sums), Err);
        let millis = started.elapsed().as_secs_f64() * 1000.0;
        (assignment, result, millis, failed_solves)
    }
}

/// Runs the tracing of one pass and turns a panic in it into the export's sentence.
pub(super) fn traced(work: impl FnOnce() -> Vec<Traced>) -> Result<Vec<Traced>, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| "The export stopped unexpectedly.".to_owned())
}
