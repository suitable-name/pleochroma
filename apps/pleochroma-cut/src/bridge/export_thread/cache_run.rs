//! The path cache of one export render: the decision, the cache a render shades from, and its
//! copy on disk.
//!
//! # The decision
//!
//! [`decide`] runs once per render, before any sample, when the render asks for a cache
//! (`RenderTaps::path_cache`) with the path-traced engine:
//!
//! 1. The stone must be eligible (`PathCacheFrame::new`). If not, the render is traced without a
//!    cache and the reason (`PathCacheOff::message`) is one progress note.
//! 2. A render that does not keep its cache (`PathCacheSettings::persist` off) builds none and
//!    notes `placement::ONE_SHOT_NOTE`. A kept cache gets a pre-pass that measures the stone, and
//!    the placement rules choose a memory tier or refuse with a reason.
//! 3. With `persist`, the cache key names a folder under the cache directory. A complete folder
//!    is loaded. A miss, or a corrupt folder that `preload_from_disk` already deleted, creates a new one
//!    that [`write_cache`] fills on a background thread. A folder another process is writing, a
//!    finished one that cannot be read right now, or one finished meanwhile that still does not
//!    load is left alone: the render then runs without persisting. A cache that stops at its
//!    memory limit keeps the part that fits, and a later render with room for more adds the
//!    missing tiles to it. A cancelled render keeps no new folder; a stored part stays.
//!
//! # Rendering
//!
//! A [`CacheRun`] hangs on the render's `ExportCtx`. Fixed-spp batches go to the GPU's cached
//! entry without odd-sample sums with every tile live, or to the CPU's cached tracer when the GPU
//! declines or is not in use. Adaptive passes (the `adaptive-sampling` feature) follow the same
//! order. One engine runs a whole batch, so the hybrid CPU and GPU split is not used with a cache.
//!
//! # Memory
//!
//! The free-memory figures come from [`memory_hints`].

use super::{
    RenderTaps,
    batch::{BatchEnd, ExportCtx, cpu_batch_end},
    path_cache_memory::memory_hints,
    scene_snapshot::SceneSnapshot,
};

mod choice;
pub(super) use choice::{CacheOff, choose};

mod writing;
#[cfg(test)]
pub(super) use writing::write_tiles;
pub(super) use writing::{Kept, Persist, write_cache};

/// Decline reason: the render has no GPU cache to shade from (none built, a retired GPU, or an
/// earlier decline).
#[cfg(any(test, feature = "adaptive-sampling"))]
const DECLINE_CACHE_UNUSABLE: &str = "The GPU path cache is not in use for this render";
use crate::{
    gui::background::run_parts,
    settings::store::{default_render_cache_dir, peek_path_cache_disk_limit_gb},
};
use glam::Vec3;
#[cfg(any(test, feature = "adaptive-sampling"))]
use pleochroma::renderer::adaptive::Pass;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        raytracer::{FrameSolveReport, surface::SurfaceScene, transport::PreparedMaterial},
    },
    renderer::{
        accel::PathCacheSettings,
        adaptive::LiveTiles,
        cpu_frame::{scatter_interleaved, trace_pixels_interleaved_surface_cached_reported_until},
        frame_scene::{FrameScene, PixelPartition, SampleRange, SceneError, StoneExtras},
        gpu_backend::{
            CacheTier, GpuAccumulate, GpuBackend, GpuPathCache, MemoryHints, memory_budget,
        },
        path_cache::{
            BuildSettings, CacheKey, CacheOptions, KeyFolder, PathCacheFrame, Placement,
            RebuildReason, enforce_limit, estimate_size,
            persist::unix_now,
            placement::{MemoryBudget, plan},
        },
    },
    simd::PlanesSoA32,
};
#[cfg(test)]
use std::sync::{Mutex, PoisonError};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Instant,
};

/// The disk limit saved in the settings file, in bytes (decimal gigabytes), or the default when
/// the file has none.
pub(super) fn saved_limit_bytes() -> u64 {
    u64::from(peek_path_cache_disk_limit_gb()) * 1_000_000_000
}

/// The path cache a render chose to use.
pub(super) struct Chosen<'a> {
    /// The tiles, built on first use (or loaded).
    pub(super) frame: PathCacheFrame<'a, 'a>,
    /// Where the cache lives.
    pub(super) placement: Placement,
    /// The status line for the first progress note.
    pub(super) note: String,
    /// The folder to fill, for a render that keeps its cache and found none, or a part it can
    /// add to.
    pub(super) persist: Option<Persist>,
}

/// What [`decide`] settled.
pub(super) enum Decision<'a> {
    /// Render without a cache, for this reason.
    Off(CacheOff),
    /// Render with the cache.
    On(Box<Chosen<'a>>),
}

/// Build settings of a render's cache: the adaptive tile and noise target when adaptive.
pub(super) fn build_settings(taps: &RenderTaps) -> BuildSettings {
    taps.adaptive
        .as_ref()
        .map_or_else(BuildSettings::default, BuildSettings::from_adaptive)
}

/// Decides whether the render shades from a path cache; see the module doc.
///
/// `shared_memory` says whether the render's GPU takes its video memory from system RAM
/// (`GpuBackend::path_cache_shared_memory`).
pub(super) fn decide<'a>(
    frame_scene: &'a FrameScene<'a>,
    soa: &'a PlanesSoA32,
    snapshot: &'a SceneSnapshot,
    surface: SurfaceScene<'a>,
    taps: &RenderTaps,
    shared_memory: bool,
    prepared: &PreparedMaterial<'a>,
) -> Decision<'a> {
    let hints = MemoryHints {
        shared_memory,
        ..memory_hints()
    };
    let budget = memory_budget(hints, frame_scene.width, frame_scene.height);
    decide_with(
        frame_scene,
        soa,
        snapshot,
        surface,
        taps,
        budget,
        prepared,
    )
}

/// [`decide`] against an explicit memory `budget`.
pub(super) fn decide_with<'a>(
    frame_scene: &'a FrameScene<'a>,
    soa: &'a PlanesSoA32,
    snapshot: &'a SceneSnapshot,
    surface: SurfaceScene<'a>,
    taps: &RenderTaps,
    budget: MemoryBudget,
    prepared: &PreparedMaterial<'a>,
) -> Decision<'a> {
    let Some(asked) = taps.path_cache else {
        return Decision::Off(CacheOff::NotAsked);
    };
    let build = build_settings(taps);
    let options = CacheOptions {
        settings: build,
        budget_bytes: None,
    };
    let frame = match PathCacheFrame::new(
        frame_scene,
        soa,
        StoneExtras {
            tools: &snapshot.tools,
            fluorescence: &snapshot.fluorescence,
            surface,
        },
        options,
    ) {
        Ok(frame) => frame,
        Err(off) => return Decision::Off(CacheOff::Refused(off.message().to_owned())),
    };
    // A cache that is not kept would cost more than it saves for one render.
    if !asked.persist {
        return Decision::Off(CacheOff::NotKept);
    }
    let started = Instant::now();
    let estimate = match estimate_size(frame_scene, prepared, soa, &build) {
        Ok(estimate) => estimate,
        Err(off) => return Decision::Off(CacheOff::Refused(off.message().to_owned())),
    };
    tracing::info!(
        seconds = started.elapsed().as_secs_f64(),
        stone_pixels = estimate.stone_pixels,
        positions = estimate.positions,
        records_per_position = estimate.records_per_position,
        edge_share = estimate.edge_share,
        fire_share = estimate.fire_share,
        "path cache: pre-pass"
    );
    let (placement, line) = plan(&estimate, &budget);
    if !placement.is_cached() {
        return Decision::Off(CacheOff::Refused(line));
    }
    // The estimate comes from a pre-pass that samples a few pixels. The cache stops at the bytes
    // its tier holds, and the pixels of the tiles it did not build are traced.
    let limit = match (budget.usable_for(&placement), taps.cache_memory_cap_bytes) {
        (Some(usable), Some(cap)) => Some(usable.min(cap)),
        (usable, cap) => usable.or(cap),
    };
    let frame = frame.with_budget_bytes(limit);
    let (persist, loaded) = open_persist(&frame, asked, taps);
    let note = match loaded {
        Some(loaded) => format!("{line}, {loaded}"),
        None if persist.is_some() => format!("{line}. It is being kept for re-renders"),
        // No folder could be created: the cache is used for this render only.
        None => line,
    };
    Decision::On(Box::new(Chosen {
        frame,
        placement,
        note,
        persist,
    }))
}

/// The note of a cache that was loaded from disk whole.
const LOADED: &str = "loaded from disk";

/// The note of a disk cache of which only a part is in memory: a part was stored, or the memory
/// limit admitted no more.
const LOADED_IN_PART: &str = "loaded from disk in part";

/// What the progress note says about a frame just loaded from disk.
fn loaded_note(frame: &PathCacheFrame<'_, '_>) -> &'static str {
    if frame.built_tiles() < frame.tile_count() {
        LOADED_IN_PART
    } else {
        LOADED
    }
}

/// The persisted side of a render that keeps its cache, and only of such a render: loads a
/// finished folder into `frame` (the second value then says how much of it), or creates the
/// folder a background writer will fill.
fn open_persist<'a>(
    frame: &PathCacheFrame<'a, 'a>,
    asked: PathCacheSettings,
    taps: &RenderTaps,
) -> (Option<Persist>, Option<&'static str>) {
    let root = taps
        .cache_dir
        .clone()
        .unwrap_or_else(default_render_cache_dir);
    let limit = taps
        .cache_disk_limit_bytes
        .unwrap_or_else(saved_limit_bytes);
    let key = frame.fingerprint();
    match frame.preload_from_disk(&root) {
        Ok(taken) => {
            report_loaded(&root, &key, limit, taken);
            return (growth(frame, &root, &key, limit), Some(loaded_note(frame)));
        }
        // A tile or the metadata that could not be read for a transient reason leaves its folder
        // in place: it may be a finished cache, so nothing is created over it and this render does
        // not persist.
        Err(reason @ (RebuildReason::Corrupt { .. } | RebuildReason::Unreadable))
            if KeyFolder::folder_path(&root, &key).is_dir() =>
        {
            tracing::warn!(%reason, "path cache: the cache could not be read, not persisting");
            return (None, None);
        }
        // Not an error: a first render has no folder, and a corrupt one is deleted and rebuilt.
        Err(reason) => tracing::debug!(%reason, "path cache: building a new cache"),
    }
    let meta = frame.disk_metadata(asked.compression, unix_now());
    match KeyFolder::create(&root, &key, meta) {
        Ok(folder) => (
            Some(Persist {
                root,
                key,
                folder,
                limit,
                first: 0,
            }),
            None,
        ),
        // Another process finished this cache since the load above: use it if it loads now.
        Err(error) if error.is_exists() => match frame.preload_from_disk(&root) {
            Ok(taken) => {
                report_loaded(&root, &key, limit, taken);
                (growth(frame, &root, &key, limit), Some(loaded_note(frame)))
            }
            Err(reason) => {
                tracing::info!(%reason, "path cache: a finished cache is there but not usable, not persisting");
                (None, None)
            }
        },
        // Another process is writing this very cache: render without persisting, wipe nothing.
        Err(error) if error.is_in_use() => {
            tracing::info!(%key, "path cache: another process is writing this cache, not persisting");
            (None, None)
        }
        Err(error) => {
            tracing::warn!(%error, "path cache: could not create the cache folder");
            (None, None)
        }
    }
}

/// The writer of the tiles a stored part lacks: `None` for a frame that loaded every tile, and
/// for one whose memory limit did not take all that is stored.
pub(super) fn growth(
    frame: &PathCacheFrame<'_, '_>,
    root: &Path,
    key: &CacheKey,
    limit: u64,
) -> Option<Persist> {
    let built = frame.built_tiles();
    if built == frame.tile_count() {
        return None;
    }
    let folder = KeyFolder::open(root, key).ok()?;
    let first = folder.meta().stored_tiles;
    (usize::try_from(first) == Ok(built)).then(|| Persist {
        root: root.to_path_buf(),
        key: *key,
        folder,
        limit,
        first,
    })
}

/// Reports the disk hit and enforces the disk limit.
fn report_loaded(root: &Path, key: &CacheKey, limit: u64, taken: usize) {
    tracing::info!(%key, tiles = taken, "path cache: loaded from disk");
    if let Err(error) = enforce_limit(root, limit, Some(key)) {
        tracing::warn!(%error, "path cache: could not enforce the disk limit");
    }
}

/// The GPU side of a chosen cache, or `None` when the placement is off. The slab size is capped
/// at what the device can bind.
pub(super) fn gpu_cache<'a>(
    gpu: &GpuBackend,
    frame: &'a PathCacheFrame<'a, 'a>,
    placement: &Placement,
) -> Option<GpuPathCache<'a, 'a, 'a>> {
    let tier = CacheTier::of(placement)?;
    let cache = GpuPathCache::new(frame, tier);
    Some(match gpu.path_cache_slab_limit() {
        Some(limit) => cache.with_slab_budget_bytes(tier.slab_budget_bytes().min(limit)),
        None => cache,
    })
}

/// The progress note of a cache that stopped at its memory limit: the tiles it did not build were
/// traced.
pub(super) const LIMIT_NOTE: &str =
    "Path cache: larger than estimated, part of the stone was traced without it";

/// [`LIMIT_NOTE`] when `built` tiles of `count` are in the frame: the byte limit stopped the build.
pub(super) const fn limit_note(built: usize, count: usize) -> Option<&'static str> {
    if built < count {
        Some(LIMIT_NOTE)
    } else {
        None
    }
}

/// A flag raised by the first decline of a cached GPU pass; the call that raises it learns so.
#[derive(Default)]
pub(super) struct DeclineLatch(AtomicBool);

impl DeclineLatch {
    /// Raises the latch; `true` only for the call that found it down.
    pub(super) fn raise(&self) -> bool {
        !self.0.swap(true, Ordering::Relaxed)
    }

    /// The notice of a decline with the backend's `reason`: `Some(reason)` for the first decline
    /// (the one that is logged), `None` for every later one.
    pub(super) fn notice(&self, reason: &'static str) -> Option<&'static str> {
        self.raise().then_some(reason)
    }

    /// Whether the latch is up.
    pub(super) fn raised(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What a test scripts and reads at the two cached GPU calls of one [`CacheRun`].
#[cfg(test)]
#[derive(Default)]
pub(super) struct DeclineProbe {
    /// The outcomes the next cached GPU passes report instead of asking the backend.
    pub(super) script: Mutex<std::collections::VecDeque<GpuAccumulate>>,
    /// The reasons of the decline notices the render gave, in order.
    pub(super) notices: Mutex<Vec<&'static str>>,
    /// Per cached GPU call, in order: whether it handed over a half-buffer B.
    pub(super) second_sums: Mutex<Vec<bool>>,
}

/// The path cache of a render, as the batches use it.
pub(super) struct CacheRun<'a> {
    frame: &'a PathCacheFrame<'a, 'a>,
    gpu: Option<GpuPathCache<'a, 'a, 'a>>,
    scene: &'a FrameScene<'a>,
    soa: &'a PlanesSoA32,
    /// Every tile of the frame, for the fixed-spp batches.
    all_tiles: LiveTiles,
    /// Raised once the GPU declined a cached pass: the rest of the render stays on the CPU.
    gpu_declined: DeclineLatch,
    /// Raised once [`LIMIT_NOTE`] was queued.
    limit_noted: AtomicBool,
    /// See [`DeclineProbe`].
    #[cfg(test)]
    pub(super) probe: DeclineProbe,
}

impl<'a> CacheRun<'a> {
    /// The cache of `frame`; `gpu` is its GPU side when the placement allows one.
    pub(super) fn new(
        frame: &'a PathCacheFrame<'a, 'a>,
        gpu: Option<GpuPathCache<'a, 'a, 'a>>,
        scene: &'a FrameScene<'a>,
        soa: &'a PlanesSoA32,
    ) -> Self {
        Self {
            frame,
            gpu,
            scene,
            soa,
            all_tiles: LiveTiles::all(scene.width, scene.height, frame.settings().tile),
            gpu_declined: DeclineLatch::default(),
            limit_noted: AtomicBool::new(false),
            #[cfg(test)]
            probe: DeclineProbe::default(),
        }
    }

    /// The note for the end of a cached pass: [`LIMIT_NOTE`] when the frame stopped building at
    /// its byte limit.
    pub(super) fn limit_note(&self) -> Option<&'static str> {
        limit_note(self.frame.built_tiles(), self.frame.tile_count())
    }

    /// Queues [`LIMIT_NOTE`] on `ctx` once, after a pass that left a tile unbuilt, so the next
    /// progress report carries it.
    pub(super) fn note_limit(&self, ctx: &ExportCtx<'_>) {
        if let Some(note) = self.limit_note()
            && !self.limit_noted.swap(true, Ordering::Relaxed)
        {
            ctx.queue_cache_note(note);
        }
    }

    /// The cache shared by the CPU passes.
    #[cfg(any(test, feature = "adaptive-sampling"))]
    pub(super) const fn frame(&self) -> &'a PathCacheFrame<'a, 'a> {
        self.frame
    }

    /// Whether the GPU may still be offered a cached pass.
    fn gpu_usable(&self, ctx: &ExportCtx<'_>) -> bool {
        self.gpu.is_some()
            && !self.gpu_declined.raised()
            && !ctx.gpu_retired.load(Ordering::Relaxed)
    }

    /// Latches the decline of a cached GPU pass and logs it once with the backend's `reason`, so
    /// a render that falls back to the CPU for good leaves a trace of why.
    fn note_gpu_declined(&self, reason: &'static str) {
        if let Some(reason) = self.gpu_declined.notice(reason) {
            #[cfg(test)]
            self.probe
                .notices
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(reason);
            tracing::info!(
                reason,
                "path cache: the GPU declined a cached pass, the rest of the render stays on the CPU"
            );
        }
    }

    /// The one cached GPU call of both batch kinds: samples `spp` from `first_sample` of the
    /// tiles `live`, added to `sum` and, the odd ones, to `half_b` when one is given. The
    /// residuals the host completed for the GPU report their failed solves on the frame.
    fn offer_gpu(
        &self,
        ctx: &ExportCtx<'_>,
        cache: &GpuPathCache<'a, 'a, 'a>,
        (first_sample, spp): (u32, u32),
        live: &LiveTiles,
        (sum, half_b): (&mut [Vec3], Option<&mut [Vec3]>),
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        let ask_gpu = |sum: &mut [Vec3], half_b: Option<&mut [Vec3]>| {
            let pass = pleochroma::renderer::gpu_backend::GpuPass {
                scene: ctx.gpu_scene,
                tools: &ctx.scene.tools,
                surface: &ctx.surface,
                sample_offset: first_sample,
                spp,
            };
            match half_b {
                Some(half_b) => ctx.gpu.try_accumulate_cached_live_cancellable(
                    pass, live, cache, sum, half_b, cancel,
                ),
                None => ctx
                    .gpu
                    .try_accumulate_cached_cancellable(pass, live, cache, sum, cancel),
            }
        };
        #[cfg(test)]
        let outcome = {
            self.probe
                .second_sums
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(half_b.is_some());
            // The script's lock ends with this statement, before anything else runs.
            let scripted = self
                .probe
                .script
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            scripted.unwrap_or_else(|| ask_gpu(sum, half_b))
        };
        #[cfg(not(test))]
        let outcome = ask_gpu(sum, half_b);
        ctx.note_solve_failures(&self.frame.take_solve_report());
        outcome
    }

    /// One adaptive pass on the GPU with the cache; `Declined` where the GPU cannot take it (the
    /// caller then traces the pass on the CPU, with the cache).
    #[cfg(any(test, feature = "adaptive-sampling"))]
    pub(super) fn try_gpu_live(
        &self,
        ctx: &ExportCtx<'_>,
        pass: &Pass,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        let Some(cache) = self.gpu.as_ref().filter(|_| self.gpu_usable(ctx)) else {
            return GpuAccumulate::Declined(DECLINE_CACHE_UNUSABLE);
        };
        let samples = (pass.first_sample, pass.spp);
        let buffers = (sum, Some(half_b));
        let outcome = self.offer_gpu(ctx, cache, samples, &pass.live, buffers, cancel);
        if let Some(reason) = outcome.decline_reason() {
            self.note_gpu_declined(reason);
        }
        outcome
    }

    /// Adds samples `first_sample..first_sample + count` of every pixel to `accum`, shaded from
    /// the cache. Returns [`BatchEnd::Cancelled`] when `cancel` ended it and [`BatchEnd::Failed`]
    /// with the reason when the CPU refused the batch; nothing of the batch is then in `accum`.
    pub(super) fn accumulate(
        &self,
        ctx: &ExportCtx<'_>,
        first_sample: u32,
        count: u32,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> BatchEnd {
        if let Some(cache) = self.gpu.as_ref().filter(|_| self.gpu_usable(ctx)) {
            let outcome = self.offer_gpu(
                ctx,
                cache,
                (first_sample, count),
                &self.all_tiles,
                (&mut *accum, None),
                cancel,
            );
            match outcome {
                GpuAccumulate::Done => {
                    self.note_limit(ctx);
                    return BatchEnd::Done;
                }
                GpuAccumulate::Cancelled => return BatchEnd::Cancelled,
                GpuAccumulate::Declined(reason) => self.note_gpu_declined(reason),
                GpuAccumulate::Refused(error) => self.note_gpu_declined(error.message()),
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return BatchEnd::Cancelled;
        }
        // The cache frame admitted this same scene, so a refusal here is a bug; it ends the export
        // as failed with the reason (never as a cancel), nothing of the batch added.
        let traced = self.accumulate_cpu(ctx, (first_sample, count), accum, cancel);
        if matches!(traced, Ok(false)) {
            return BatchEnd::Cancelled;
        }
        let end = cpu_batch_end(traced.map(drop));
        if end == BatchEnd::Done {
            self.note_limit(ctx);
        }
        end
    }

    /// The CPU batch: every core takes every `stride`-th pixel, the sums are scattered back.
    ///
    /// `false` when `cancel` ended it (asked every few dozen pixels of a thread): nothing of the
    /// batch is then in `accum`.
    fn accumulate_cpu(
        &self,
        ctx: &ExportCtx<'_>,
        (first_sample, count): (u32, u32),
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> Result<bool, SceneError> {
        let stride = thread::available_parallelism()
            .map_or(8, std::num::NonZero::get)
            .try_into()
            .unwrap_or(8_u32);
        let tools: &[_] = &ctx.scene.tools;
        let fluorescence: &Fluorescence = &ctx.scene.fluorescence;
        let extras = StoneExtras {
            tools,
            fluorescence,
            surface: ctx.surface,
        };
        let parts = run_parts("export-cache-parts", stride as usize, |first| {
            let first = u32::try_from(first).unwrap_or(u32::MAX);
            let part = trace_pixels_interleaved_surface_cached_reported_until(
                self.scene,
                extras,
                self.soa,
                PixelPartition {
                    first_pixel: first,
                    stride,
                },
                SampleRange::new(first_sample, count),
                Some(self.frame),
                || ctx.stop_requested(cancel),
            )?;
            Ok(part.map(|part| (first, part)))
        })
        // The export guard reports lane panics as a failed export.
        .unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)));
        let parts: Result<Vec<_>, SceneError> = parts.into_iter().collect();
        // A dropped part means the whole batch is dropped: no other part is added either.
        let Some(parts) = parts?.into_iter().collect::<Option<Vec<_>>>() else {
            return Ok(false);
        };
        let mut solve_report = FrameSolveReport::default();
        for (first, part) in parts {
            scatter_interleaved(accum, first, stride, &part.sums);
            solve_report.merge(part.solve_report);
        }
        ctx.note_solve_failures(&solve_report);
        Ok(true)
    }
}
