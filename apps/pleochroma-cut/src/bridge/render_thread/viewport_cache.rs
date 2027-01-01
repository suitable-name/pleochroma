//! The path cache of the live viewport (Preferences > Rendering > "Speed Up Still Views With a
//! Path Cache"): memory only, built for a pose that has stood still.
//!
//! # When it lives
//!
//! While the stone moves there is no cache. When a still view (the final phase, the path-traced
//! engine) has refined for [`VIEWPORT_CACHE_AFTER_SPP`] progressive samples, [`ViewportCache`]
//! builds the cache of that pose in system RAM (phase A on every core the viewport may use), and
//! the rest of the refinement shades the stone pixels from it (phase B), with or without the
//! adaptive viewport. Any reset of the progressive accumulation (a pose, design, material,
//! lighting, resolution or engine change, a preview phase, the preference itself) drops it at once,
//! and a stone the cache cannot serve (see `PathCacheOff`) or one that would not fit
//! [`VIEWPORT_CACHE_CAP_BYTES`] is refused for the rest of that accumulation, with the ordinary
//! refinement carrying on. Nothing is ever written to disk.
//!
//! # Tiles, not a frame
//!
//! A `PathCacheFrame` borrows the scene of the frame it was built for, and the viewport rebuilds
//! its frame description every pass, so what lives between passes is the built tiles
//! ([`ViewportCache::with_pass_frame`] hands them to a fresh frame of the pass and takes them
//! back). The frame is cheap to make: it builds no tile.
//!
//! # One engine per pass
//!
//! A pass runs on the GPU's cached live entry (the cache streams to it from system RAM, a slab at
//! a time) when the compute choice allows and the backend takes it, and on the CPU otherwise.

use super::{
    engine::frame_scene,
    gpu_backend::{BackendFrame, LivePass, ViewportGpu},
    local_preview::RenderPhase,
};
use crate::{
    bridge::{export_thread::path_cache_memory::memory_hints, solve_note::warn_solve_failures},
    gui::background::run_parts,
    settings::model::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{
            Estimator, FrameSolveReport, build_plane_soa, default_estimator,
            transport::PreparedMaterial,
        },
    },
    renderer::{
        adaptive::LiveTiles,
        cpu_frame::{
            TracedPartition, scatter_interleaved,
            trace_pixels_interleaved_surface_cached_reported_until,
        },
        frame_scene::{PixelPartition, SampleRange, SceneError, StoneExtras},
        gpu_backend::{GpuAccumulate, memory_budget},
        path_cache::{
            BuildSettings, CacheOptions, PathCacheFrame, SharedTiles, estimate_size,
            placement::plan,
        },
        tonemap::live_cpu_budget,
    },
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Progressive samples a still pose needs before its cache is built.
pub const VIEWPORT_CACHE_AFTER_SPP: u32 = 64;

/// The most memory the viewport's cache may take, in bytes (4 GiB).
pub const VIEWPORT_CACHE_CAP_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Whether the viewport may use a path cache this frame: the preference is on, the engine is the
/// path tracer, the view is still (the final phase) and the process estimator is branching
/// (see [`applies_with`]).
#[must_use]
pub(super) fn applies(enabled: bool, ray_traced: bool, phase: RenderPhase) -> bool {
    applies_with(enabled, ray_traced, phase, default_estimator())
}

/// [`applies`] for an explicit `estimator`: exit collection never uses the path cache, so it is
/// refused under it whatever the preference says.
#[must_use]
pub(super) const fn applies_with(
    enabled: bool,
    ray_traced: bool,
    phase: RenderPhase,
    estimator: Estimator,
) -> bool {
    enabled
        && !ray_traced
        && matches!(phase, RenderPhase::Final)
        && matches!(estimator, Estimator::Branching)
}

/// What [`ViewportCache::sync`] needs to know about this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct CacheWanted {
    /// [`applies`] for this frame.
    pub(super) applies: bool,
    /// The progressive accumulation was reset this frame (a scene change or a new size).
    pub(super) reset: bool,
    /// The samples per pixel the ordinary accumulation holds.
    pub(super) samples: u32,
    /// The frame size.
    pub(super) size: (u32, u32),
}

/// How a cached pass ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CacheOutcome {
    /// The samples are in the accumulator.
    Done,
    /// The frame's cancellation fired; the accumulator is untouched.
    Cancelled,
    /// There is no cache to shade from, or the graphics card failed in the middle; the buffer
    /// handed in is to be thrown away and the ordinary pass runs.
    Unavailable,
}

/// The built tiles of one pose.
struct Built {
    tiles: SharedTiles,
    size: (u32, u32),
    /// The bytes of the tiles, for the tests ([`ViewportCache::built_bytes`]).
    #[cfg(test)]
    bytes: u64,
}

/// Where the cache of the current accumulation stands.
enum Stage {
    /// Not built (yet).
    Idle,
    /// Built and ready to shade.
    Built(Built),
    /// Refused for this accumulation: ineligible stone, too large, or no room.
    Refused,
}

/// The viewport's path cache.
pub(super) struct ViewportCache {
    stage: Stage,
    /// The GPU declined a cached pass: the rest of this cache's life is the CPU's.
    gpu_declined: bool,
    /// What the finished passes since [`Self::take_solve_report`] lost to failed field solves.
    solve_report: FrameSolveReport,
}

impl Default for ViewportCache {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            gpu_declined: false,
            solve_report: FrameSolveReport::default(),
        }
    }
}

impl ViewportCache {
    /// Brings the cache in step with this frame and says whether it should be built or used: the
    /// path cache applies, the still pose has refined for [`VIEWPORT_CACHE_AFTER_SPP`] samples and
    /// the stone was not refused.
    ///
    /// A reset of the accumulation, a frame the cache does not apply to or a new size drops
    /// whatever was built, and the refusal with it.
    pub(super) fn sync(&mut self, want: CacheWanted) -> bool {
        let size_changed = matches!(&self.stage, Stage::Built(built) if built.size != want.size);
        if !want.applies || want.reset || size_changed {
            self.stage = Stage::Idle;
            self.gpu_declined = false;
        }
        want.applies
            && want.samples >= VIEWPORT_CACHE_AFTER_SPP
            && !matches!(self.stage, Stage::Refused)
    }

    /// Prepares `material` for the cache's size estimate. A material the preparation refuses
    /// refuses the cache for this accumulation (`None`); the ordinary pass is then declined for
    /// the same reason and shows it.
    fn prepare_or_refuse<'m>(&mut self, material: &'m GemMaterial) -> Option<PreparedMaterial<'m>> {
        match PreparedMaterial::try_new(material) {
            Ok(prepared) => Some(prepared),
            Err(error) => {
                tracing::debug!(reason = %error, "viewport path cache: refused");
                self.stage = Stage::Refused;
                None
            }
        }
    }

    /// What the finished cached passes since the last call lost to failed field solves; the
    /// render loop adds it to the accumulation the passes joined.
    pub(super) fn take_solve_report(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.solve_report)
    }

    /// Whether a cache is built.
    pub(super) const fn is_built(&self) -> bool {
        matches!(self.stage, Stage::Built(_))
    }

    /// Whether the stone was refused for this accumulation.
    #[cfg(test)]
    pub(super) const fn is_refused(&self) -> bool {
        matches!(self.stage, Stage::Refused)
    }

    /// The bytes of the built tiles; zero without a cache.
    #[cfg(test)]
    pub(super) const fn built_bytes(&self) -> u64 {
        match &self.stage {
            Stage::Built(built) => built.bytes,
            _ => 0,
        }
    }

    /// Builds the cache of `frame`'s pose when none is built: eligibility, the size estimate and the
    /// placement rules (cap [`VIEWPORT_CACHE_CAP_BYTES`]), then phase A of every tile on the
    /// viewport's tracing threads. Returns whether a cache is built afterwards.
    ///
    /// A raised `cancel` ends the build and discards it (the next frame starts it again); a stone
    /// that cannot use the cache, or does not fit, is refused until the accumulation resets.
    pub(super) fn ensure_built(&mut self, frame: &BackendFrame<'_>, cancel: &AtomicBool) -> bool {
        if frame.environment.tray_shadow().is_some() {
            // Not a refusal: the cache is built once the shadow is off. `PathCacheFrame::new`
            // refuses a shadow map on its own, pass by pass.
            tracing::debug!(
                reason = "the stone shadow needs exit positions the cache does not keep",
                "viewport path cache: not built"
            );
            return false;
        }
        if frame.environment.tray_mirror().is_some() {
            // Not a refusal, as for the stone shadow: the tray reflection needs paths the cache
            // does not keep.
            tracing::debug!(
                reason = "the tray reflection needs paths the cache does not keep",
                "viewport path cache: not built"
            );
            return false;
        }
        match self.stage {
            Stage::Built(_) => return true,
            Stage::Refused => return false,
            Stage::Idle => {}
        }
        let scene = frame_scene(frame);
        let soa = build_plane_soa(frame.planes);
        let settings = BuildSettings::default();
        let options = CacheOptions {
            settings,
            budget_bytes: Some(VIEWPORT_CACHE_CAP_BYTES),
        };
        let extras = StoneExtras {
            tools: frame.tools,
            fluorescence: frame.fluorescence,
            surface: frame.surface,
        };
        let cache = match PathCacheFrame::new(&scene, &soa, extras, options) {
            Ok(cache) => cache,
            Err(off) => {
                tracing::debug!(reason = off.message(), "viewport path cache: refused");
                self.stage = Stage::Refused;
                return false;
            }
        };
        let Some(prepared) = self.prepare_or_refuse(scene.material) else {
            return false;
        };
        let estimate = match estimate_size(&scene, &prepared, &soa, &settings) {
            Ok(estimate) => estimate,
            Err(off) => {
                tracing::debug!(reason = off.message(), "viewport path cache: refused");
                self.stage = Stage::Refused;
                return false;
            }
        };
        let budget = memory_budget(memory_hints(), frame.width, frame.height);
        let (placement, line) = plan(&estimate, &budget);
        if estimate.raw_bytes > VIEWPORT_CACHE_CAP_BYTES || !placement.is_cached() {
            tracing::debug!(%line, "viewport path cache: no room, sampling as usual");
            self.stage = Stage::Refused;
            return false;
        }

        let _lease = live_cpu_budget::single_core_lease();
        let _trace_lease = live_cpu_budget::trace_lease();
        let count = cache.tile_count();
        let threads = live_cpu_budget::partition().0.min(count).max(1);
        let next = AtomicUsize::new(0);
        run_parts("cache-tiles", threads, |_| {
            while !cancel.load(Ordering::Relaxed) {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= count {
                    break;
                }
                let _ = cache.tile(u32::try_from(index).unwrap_or(u32::MAX));
            }
        })
        .unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)));
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let bytes = u64::try_from(cache.built_bytes()).unwrap_or(u64::MAX);
        if bytes > VIEWPORT_CACHE_CAP_BYTES {
            tracing::debug!(bytes, "viewport path cache: larger than its cap, dropped");
            self.stage = Stage::Refused;
            return false;
        }
        self.stage = Stage::Built(Built {
            tiles: cache.shared_tiles(),
            size: (frame.width, frame.height),
            #[cfg(test)]
            bytes,
        });
        true
    }

    /// Runs `run` with a path-cache frame sharing compatible tiles, or with `None` when
    /// no cache is available.
    pub(super) fn with_pass_frame<R>(
        &mut self,
        frame: &BackendFrame<'_>,
        run: impl FnOnce(Option<&PathCacheFrame<'_, '_>>) -> R,
    ) -> R {
        let Stage::Built(built) = &mut self.stage else {
            return run(None);
        };
        let scene = frame_scene(frame);
        let soa = build_plane_soa(frame.planes);
        let options = CacheOptions {
            settings: BuildSettings::default(),
            budget_bytes: Some(VIEWPORT_CACHE_CAP_BYTES),
        };
        let extras = StoneExtras {
            tools: frame.tools,
            fluorescence: frame.fluorescence,
            surface: frame.surface,
        };
        let Ok(cache) = PathCacheFrame::new(&scene, &soa, extras, options) else {
            // The pass no longer qualifies (it did when the tiles were built): drop them.
            self.stage = Stage::Refused;
            return run(None);
        };
        if cache.preload(&built.tiles).is_err() {
            self.stage = Stage::Idle;
            return run(None);
        }
        let result = run(Some(&cache));
        built.tiles = cache.shared_tiles();
        result
    }

    /// [`Self::accumulate`] with the engine the compute choice allows: an explicit GPU choice waits
    /// for the shader, the combined choice never holds up a pass for it and uses the CPU until the
    /// GPU is ready.
    pub(super) fn accumulate_on(
        &mut self,
        backend: &mut ViewportGpu,
        compute: LocalComputeTarget,
        frame: &BackendFrame<'_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> CacheOutcome {
        let gpu = match compute {
            LocalComputeTarget::Cpu => None,
            LocalComputeTarget::Gpu => Some((backend, true)),
            LocalComputeTarget::CpuGpu => Some((backend, false)),
        };
        self.accumulate(gpu, frame, accum, cancel)
    }

    /// Adds the samples `frame.sample_offset..frame.sample_offset + frame.spp` of every pixel to
    /// `accum`, shading the stone from the cache: on the GPU when `gpu` is given (with whether to
    /// wait for its preparation) and it takes the pass, else on the CPU.
    pub(super) fn accumulate(
        &mut self,
        gpu: Option<(&mut ViewportGpu, bool)>,
        frame: &BackendFrame<'_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> CacheOutcome {
        let gpu = gpu.filter(|_| !self.gpu_declined);
        let mut declined = false;
        let mut lost = FrameSolveReport::default();
        let outcome = self.with_pass_frame(frame, |cache| {
            let Some(cache) = cache else {
                return CacheOutcome::Unavailable;
            };
            if let Some((backend, wait)) = gpu {
                let live = LiveTiles::all(frame.width, frame.height, cache.settings().tile);
                let outcome = backend.try_accumulate_cached_live_cancellable(
                    frame,
                    (frame.sample_offset, frame.spp),
                    (&live, cache),
                    (&mut *accum, None),
                    wait,
                    cancel,
                );
                // The residuals the host completed for the GPU report on the cache frame.
                lost.merge(cache.take_solve_report());
                match outcome {
                    LivePass::Ended(GpuAccumulate::Done) => return CacheOutcome::Done,
                    LivePass::Ended(GpuAccumulate::Cancelled) => return CacheOutcome::Cancelled,
                    LivePass::Ended(GpuAccumulate::Declined(reason)) => {
                        tracing::debug!(reason, "GPU declined, the CPU renders this pass");
                        declined = true;
                    }
                    LivePass::Ended(GpuAccumulate::Refused(error)) => {
                        tracing::warn!(%error, "GPU refused the pass, the CPU renders it");
                        declined = true;
                    }
                    // The card is being prepared or brought back: this pass is the CPU's.
                    LivePass::Preparing => {}
                    // The sums may hold a part of the pass.
                    LivePass::Panicked => {
                        declined = true;
                        return CacheOutcome::Unavailable;
                    }
                }
            }
            accumulate_cpu(frame, cache, accum, (cancel, &mut lost))
        });
        self.gpu_declined |= declined;
        if outcome == CacheOutcome::Done {
            warn_solve_failures(&lost);
            self.solve_report.merge(lost);
        }
        outcome
    }
}

/// One tracing thread's result: its first pixel and the sums of its pixels, or `None` when a
/// cancel ended it.
type ThreadSums = Option<(u32, TracedPartition)>;

/// The CPU pass: every part takes every `stride`-th pixel and the sums are scattered back; a
/// cancel raised during the pass discards it.
fn accumulate_cpu(
    frame: &BackendFrame<'_>,
    cache: &PathCacheFrame<'_, '_>,
    accum: &mut [Vec3],
    (cancel, lost): (&AtomicBool, &mut FrameSolveReport),
) -> CacheOutcome {
    if cancel.load(Ordering::Relaxed) {
        return CacheOutcome::Cancelled;
    }
    let _lease = live_cpu_budget::single_core_lease();
    let _trace_lease = live_cpu_budget::trace_lease();
    let stride = u32::try_from(live_cpu_budget::partition().0.max(1)).unwrap_or(1);
    let scene = frame_scene(frame);
    let soa = build_plane_soa(frame.planes);
    let extras = StoneExtras {
        tools: frame.tools,
        fluorescence: frame.fluorescence,
        surface: frame.surface,
    };
    let samples = SampleRange::new(frame.sample_offset, frame.spp);
    let parts = run_parts(
        "cache-rows",
        stride as usize,
        |part| -> Result<ThreadSums, SceneError> {
            // `part` is below `stride`, a `u32`.
            let first = u32::try_from(part).unwrap_or(u32::MAX);
            // A newer camera raises `cancel`: every part then ends at its next poll instead of
            // finishing the whole frame's samples first.
            let sums = trace_pixels_interleaved_surface_cached_reported_until(
                &scene,
                extras,
                &soa,
                PixelPartition {
                    first_pixel: first,
                    stride,
                },
                samples,
                Some(cache),
                || cancel.load(Ordering::Relaxed),
            )?;
            Ok(sums.map(|sums| (first, sums)))
        },
    )
    .unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)));
    let parts: Result<Vec<ThreadSums>, SceneError> = parts.into_iter().collect();
    if cancel.load(Ordering::Relaxed) {
        return CacheOutcome::Cancelled;
    }
    // A frame the CPU refuses is the typed reason in the log at the default level, and the
    // ordinary pass (which reports its own refusal) runs instead of a half-written accumulator.
    let parts = match parts {
        Ok(parts) => parts,
        Err(error) => {
            tracing::warn!(%error, "The CPU declined the cached pass, the ordinary pass runs");
            return CacheOutcome::Unavailable;
        }
    };
    for (first, part) in parts.into_iter().flatten() {
        scatter_interleaved(accum, first, stride, &part.sums);
        lost.merge(part.solve_report);
    }
    CacheOutcome::Done
}

#[cfg(test)]
mod tests;
