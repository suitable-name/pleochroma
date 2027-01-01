//! Live passes with a path cache through [`GpuBackend`]: the entry point beside
//! `try_accumulate_geom_surface_live_cancellable`.
//!
//! A pass adds the samples `sample_offset..sample_offset + spp` to every pixel of the live tiles of
//! a [`LiveTiles`], into the summed accumulator and, for a caller that asks, into half-buffer B
//! (the odd absolute samples only). The cached stone pixels of the live tiles shade in the phase B
//! kernel, one slab of the cache at a time; every other live pixel goes to the ordinary live
//! path-tracer pass with an explicit pixel list, so each live pixel is traced exactly once.
//!
//! Like the other entry points, the pass runs turn by turn under the turnstile into private
//! scratch sums, and the caller's buffers change only when the whole pass is done. Between turns
//! the calling thread prepares the next slab (phase A on worker threads runs ahead of it). The
//! fired samples of a slab are completed on the GPU inside each chunk; only a renderer that cannot
//! run the completion pass hands them back, and the calling thread completes them after the slab's
//! turns (`GpuPathCache::complete_residuals`).

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use glam::Vec3;

use super::{
    DECLINE_CACHE_CONCAVE, DECLINE_CACHE_FRAME, DECLINE_CACHE_NO_SHADOW, DECLINE_CACHE_NO_TRAY,
    DECLINE_DEVICE_LOST, DECLINE_FRAME_SIZE, DECLINE_NO_ADAPTER, DECLINE_SLAB_PREPARE, GpuBackend,
    check_one_entry_per_pixel,
};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{FrameSolveReport, build_plane_soa, transport::PreparedMaterial},
    },
    renderer::{
        adaptive::LiveTiles,
        buffers::GpuSurfaceScene,
        frame_scene::StoneExtras,
        gpu::{
            GpuFrameRenderer,
            frame::{
                CachedSlabJob, CachedSlabProgress, ChunkCursor, LiveSums, SlabGeometry,
                TurnRequest, classify_material,
            },
        },
        gpu_backend::{
            GpuAccumulate, GpuPass, GpuPathCache, HostSlab, SlabWalkError,
            turnstile::CHUNKS_PER_TURN,
        },
        path_cache::{PathCacheOff, Shader},
    },
};

/// The material prepared for a cached pass, or the pass declined with the path cache's reason
/// when the material does not prepare.
fn prepare_cached_material(material: &GemMaterial) -> Result<PreparedMaterial<'_>, GpuAccumulate> {
    PreparedMaterial::try_new(material)
        .map_err(|error| GpuAccumulate::Declined(PathCacheOff::from(error).message()))
}

/// The summed samples of the cached pixels of one slab, one entry per `pixels` entry.
struct SlabSums {
    pixels: Vec<u32>,
    sum: Vec<Vec3>,
    half_b: Vec<Vec3>,
}

/// Everything a whole cached pass summed, before it reaches the caller's buffers.
struct PassSums {
    slabs: Vec<SlabSums>,
    /// The live pixels the cache does not shade, and their sums from the path tracer.
    rest: SlabSums,
    /// What the whole pass lost to failed crystal boundary solves, by frame pixel.
    lost: FrameSolveReport,
}

impl GpuBackend {
    /// What a cached pass checks before it takes a turn, in order: the absolute sample range, the
    /// scene's admission, the length of every accumulator of `buffer_lens` (one entry per pixel),
    /// and the cached declines ([`Self::cached_decline`]). `Err` is the outcome to return, with
    /// the accumulators untouched.
    fn cached_admission(
        &self,
        pass: &GpuPass<'_>,
        gpu_scene: &crate::renderer::frame_scene::FrameScene<'_>,
        buffer_lens: &[usize],
        live: &LiveTiles,
        cache: &GpuPathCache<'_, '_, '_>,
    ) -> Result<super::super::admission::GpuSceneAdmission, GpuAccumulate> {
        let scene = pass.scene;
        if let Err(reason) =
            super::super::admission::check_sample_range(pass.sample_offset, pass.spp)
        {
            return Err(GpuAccumulate::Declined(reason.message()));
        }
        let accepted = match super::super::admission::admit(
            gpu_scene,
            pass.tools,
            *pass.surface,
            scene.interior_extent.as_ref(),
        ) {
            Ok(accepted) => accepted,
            Err(reason) => return Err(GpuAccumulate::Declined(reason.message())),
        };
        for &len in buffer_lens {
            if let Err(error) = check_one_entry_per_pixel(len, scene.width, scene.height) {
                return Err(GpuAccumulate::Refused(error));
            }
        }
        if let Some(reason) = self.cached_decline(pass, live, cache) {
            tracing::debug!("GPU declined: {reason}");
            return Err(GpuAccumulate::Declined(reason));
        }
        Ok(accepted)
    }

    /// The reason a cached pass is declined before any GPU work, `None` when it goes on: tiles of
    /// another frame size, a stone with concave tools, a tray shadow or mirror, a cache of
    /// another frame or tile size, or a pass over the work limits.
    fn cached_decline(
        &self,
        pass: &GpuPass<'_>,
        live: &LiveTiles,
        cache: &GpuPathCache<'_, '_, '_>,
    ) -> Option<&'static str> {
        let scene = pass.scene;
        if live.width() != scene.width || live.height() != scene.height {
            return Some(DECLINE_FRAME_SIZE);
        }
        if !pass.tools.is_empty() {
            return Some(DECLINE_CACHE_CONCAVE);
        }
        if scene.environment.tray_shadow().is_some() {
            return Some(DECLINE_CACHE_NO_SHADOW);
        }
        if scene.environment.tray_mirror().is_some() {
            return Some(DECLINE_CACHE_NO_TRAY);
        }
        if !cache.frame().matches(scene.width, scene.height)
            || cache.frame().settings().tile != live.tile()
        {
            return Some(DECLINE_CACHE_FRAME);
        }
        self.work_decline(scene, pass.spp)
    }

    /// [`Self::try_accumulate_geom_surface_live_cancellable`] with a path cache: the cached stone
    /// pixels of the live tiles shade in the GPU phase B kernel, every other live pixel on the
    /// live path tracer.
    ///
    /// Adds the samples `sample_offset..sample_offset + spp` (absolute indices) to `accum` at
    /// every live pixel, and the samples with an ODD absolute index only to `half_b`. Pixels
    /// outside the live tiles are left untouched in both. The cache stands for the path tracer's
    /// mean (see `renderer::path_cache`), so the result agrees with the uncached live pass in
    /// mean, not sample for sample.
    ///
    /// Declines (`accum` and `half_b` untouched, [`GpuAccumulate::Declined`]) exactly where the
    /// live entry does, and also when the stone has concave tools (the cache is off for them),
    /// when `live` or `cache` describe another frame size or tile size, or when a slab does not
    /// fit a storage binding of the device. [`GpuAccumulate::Cancelled`] likewise leaves both
    /// untouched.
    ///
    /// An `accum` or `half_b` that is not `scene.width * scene.height` long is declined with the
    /// typed `SceneError::Buffer` reason, both untouched.
    ///
    /// What a [`GpuAccumulate::Done`] pass lost to failed crystal boundary solves (the slab
    /// turns, the completions on the host and the path-traced rest) is recorded by frame pixel
    /// in the report of `cache`'s frame, for its `take_solve_report`. Any other outcome records
    /// nothing there.
    pub fn try_accumulate_cached_live_cancellable(
        &self,
        pass: GpuPass<'_>,
        live: &LiveTiles,
        cache: &GpuPathCache<'_, '_, '_>,
        accum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        self.cached_pass(pass, live, cache, accum, Some(half_b), cancel)
    }

    /// [`Self::try_accumulate_cached_live_cancellable`] for a caller that needs the sums only:
    /// no half-buffer B is asked for and none is written. Every other rule is the same.
    pub fn try_accumulate_cached_cancellable(
        &self,
        pass: GpuPass<'_>,
        live: &LiveTiles,
        cache: &GpuPathCache<'_, '_, '_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        self.cached_pass(pass, live, cache, accum, None, cancel)
    }

    /// The one body of both cached entries: `half_b` is half-buffer B of a caller that reads the
    /// odd-index sums, `None` for one that does not.
    fn cached_pass(
        &self,
        pass: GpuPass<'_>,
        live: &LiveTiles,
        cache: &GpuPathCache<'_, '_, '_>,
        accum: &mut [Vec3],
        half_b: Option<&mut [Vec3]>,
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        let GpuPass {
            scene,
            tools,
            surface,
            sample_offset,
            spp,
        } = pass;
        let gpu_scene = scene.frame();
        let buffer_lens: Vec<usize> = std::iter::once(accum.len())
            .chain(half_b.as_deref().map(<[Vec3]>::len))
            .collect();
        let accepted = match self.cached_admission(
            &pass,
            &gpu_scene,
            &buffer_lens,
            live,
            cache,
        ) {
            Ok(accepted) => accepted,
            Err(outcome) => return outcome,
        };
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
        }
        let Some(mutex) = &self.renderer else {
            return GpuAccumulate::Declined(DECLINE_NO_ADAPTER);
        };
        let Some(&last_live) = live.indices().last() else {
            return GpuAccumulate::Done;
        };
        if spp == 0 {
            return GpuAccumulate::Done;
        }

        if let Err(reason) = self.check_scratch_device_admission(
            mutex,
            &gpu_scene,
            tools,
            accepted.layout.pixels(),
            spp,
        ) {
            return GpuAccumulate::Declined(reason);
        }
        let soa = build_plane_soa(gpu_scene.planes);
        let extras = StoneExtras {
            tools,
            surface: *surface,
            ..StoneExtras::plain()
        };
        let prepared = match prepare_cached_material(gpu_scene.material) {
            Ok(prepared) => prepared,
            Err(outcome) => return outcome,
        };
        let shader = match cache
            .frame()
            .current_shader(&gpu_scene, &soa, extras, &prepared)
        {
            Ok(shader) => shader,
            Err(reason) => return GpuAccumulate::Declined(reason.message()),
        };
        let gpu_surface = GpuSurfaceScene::from_scene(surface);
        let request = TurnRequest {
            scene: &gpu_scene,
            tools,
            pipeline_class: classify_material(gpu_scene.material),
            sample_offset,
            spp,
            cancel: Some(cancel),
            max_chunks: self
                .configured_limits()
                .map_or(CHUNKS_PER_TURN, |limits| limits.chunks_per_turn),
            surface: Some(&gpu_surface),
            estimator: scene.estimator,
            interior_extent: accepted.extent,
        };

        let started = Instant::now();
        let built_before = cache.frame().built_tiles();
        let result = cache.with_prefetch(last_live, cancel, || {
            self.run_cached_pass(mutex, &request, live, (cache, &shader), last_live)
        });
        if !cache.tier().keeps_slabs_resident() {
            // The system-RAM tier holds no slab beyond its pass. A slab staged for a turn
            // that never came (a cancelled or failed pass, a pass that ended on the slab before)
            // would stay resident until a pass of another cache.
            self.defer_cache_release(mutex, cache.id());
        }
        let sums = match result {
            Ok(sums) => sums,
            Err(outcome) => return outcome,
        };
        tracing::debug!(
            sample_offset,
            spp,
            live_tiles = live.indices().len(),
            slabs = sums.slabs.len(),
            tiles_built = cache.frame().built_tiles().saturating_sub(built_before),
            seconds = started.elapsed().as_secs_f64(),
            "path cache: cached pass"
        );
        finish_pass(cache, sums, accum, half_b);
        GpuAccumulate::Done
    }

    /// Drops the slabs of `cache` from the GPU (the video-memory tier keeps them between passes).
    ///
    /// Never waits for a render: while another render holds the renderer, the slabs are handed
    /// to it and freed by its next lock ([`Self::defer_cache_release`]).
    pub fn release_path_cache(&self, cache: &GpuPathCache<'_, '_, '_>) {
        let Some(mutex) = &self.renderer else {
            return;
        };
        self.defer_cache_release(mutex, cache.id());
    }

    /// The largest slab, in bytes, this device can bind: the figure to build a
    /// [`GpuPathCache`] with (`with_slab_budget_bytes`). `None` without a usable GPU.
    ///
    /// Never waits for a render: while the renderer is busy the figure is the one last read from
    /// it.
    #[must_use]
    pub fn path_cache_slab_limit(&self) -> Option<u64> {
        let mutex = self.renderer.as_ref()?;
        if let Some(renderer) = self.peek_renderer(mutex) {
            self.slab_limit
                .store(renderer.storage_binding_limit(), Ordering::Relaxed);
        }
        Some(self.slab_limit.load(Ordering::Relaxed)).filter(|&limit| limit > 0)
    }

    /// Whether this device takes its video memory from system RAM (an integrated GPU or a software
    /// adapter): the figure for `MemoryHints::shared_memory`. `false` without a
    /// usable GPU.
    ///
    /// Never waits for a render: while the renderer is busy the figure is the one last read from
    /// it.
    #[must_use]
    pub fn path_cache_shared_memory(&self) -> bool {
        let Some(mutex) = self.renderer.as_ref() else {
            return false;
        };
        if let Some(renderer) = self.peek_renderer(mutex) {
            self.shared_memory
                .store(renderer.shares_system_memory(), Ordering::Relaxed);
        }
        self.shared_memory.load(Ordering::Relaxed)
    }

    /// The whole pass into private sums: every slab with cached pixels, then the live pixels the
    /// cache does not shade. `Err` carries the outcome that ended the pass early.
    fn run_cached_pass(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        live: &LiveTiles,
        (cache, shader): (&GpuPathCache<'_, '_, '_>, &Shader<'_, '_>),
        last_live: u32,
    ) -> Result<PassSums, GpuAccumulate> {
        let geometry = SlabGeometry {
            tile: live.tile(),
            tiles_x: live.tiles_x(),
            width: live.width(),
        };
        let mut rest_pixels: Vec<u32> = Vec::new();
        let mut slabs = Vec::new();
        let mut lost = FrameSolveReport::default();
        let mut index = 0_usize;
        let cancel = request.cancel;
        let mut current = next_slab(
            cache,
            (live, last_live),
            cancel,
            &mut index,
            &mut rest_pixels,
        )?;
        while let Some(host) = current {
            let ahead = next_slab(
                cache,
                (live, last_live),
                cancel,
                &mut index,
                &mut rest_pixels,
            )?;
            let sums = self.run_slab(
                mutex,
                request,
                (cache, shader),
                (&host, ahead.as_ref()),
                geometry,
                &mut lost,
            )?;
            slabs.push(sums);
            current = ahead;
        }

        let rest = self.run_rest(mutex, request, rest_pixels, &mut lost)?;
        Ok(PassSums { slabs, rest, lost })
    }

    /// One slab: its turns (phase B, the completion of its fired samples, the reduce), then the host
    /// completion of any samples read back (only where the GPU cannot complete them).
    fn run_slab(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        (cache, shader): (&GpuPathCache<'_, '_, '_>, &Shader<'_, '_>),
        (host, next): (&HostSlab<'_>, Option<&HostSlab<'_>>),
        geometry: SlabGeometry,
        lost: &mut FrameSolveReport,
    ) -> Result<SlabSums, GpuAccumulate> {
        let count = host.pixels.len();
        let mut sum = vec![Vec3::ZERO; count];
        let mut half_b = vec![Vec3::ZERO; count];
        let mut progress = CachedSlabProgress::default();
        let mut cursor = ChunkCursor::default();
        let job = CachedSlabJob {
            cache_id: cache.id(),
            resident: cache.tier().keeps_slabs_resident(),
            slab: host,
            next,
            geometry,
            fire: host.has_residual,
            stage_delay: cache.stage_delay(),
            cpu_completion: cache.cpu_completion(),
        };
        let outcome = self.run_step_turns(mutex, "cached pass", lost, |renderer| {
            renderer.accumulate_cached_slab_turn(
                request,
                &job,
                &mut progress,
                &mut LiveSums {
                    sum: &mut sum,
                    half_b: &mut half_b,
                },
                &mut cursor,
            )
        });
        if outcome != GpuAccumulate::Done {
            return Err(outcome);
        }
        let mut fired = std::mem::take(&mut progress.fired);
        for (virtual_pixel, sample, value) in
            cache.complete_residuals_reported(shader, host, geometry.width, &mut fired, lost)
        {
            // A non-finite sample is dropped but still counted, as in the CPU's
            // `add_finite_sample`: the sample count does not depend on this sum.
            if !value.is_finite() {
                continue;
            }
            sum[virtual_pixel] += value;
            if !sample.is_multiple_of(2) {
                half_b[virtual_pixel] += value;
            }
        }
        Ok(SlabSums {
            pixels: host.pixels.clone(),
            sum,
            half_b,
        })
    }

    /// The live pixels the cache does not shade, on the ordinary live path tracer.
    fn run_rest(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        pixels: Vec<u32>,
        lost: &mut FrameSolveReport,
    ) -> Result<SlabSums, GpuAccumulate> {
        if pixels.is_empty() {
            return Ok(SlabSums {
                pixels,
                sum: Vec::new(),
                half_b: Vec::new(),
            });
        }
        let pass = match self.begin_pixel_pass(mutex, pixels.clone()) {
            Ok(pass) => pass,
            Err(reason) => return Err(GpuAccumulate::Declined(reason)),
        };
        let mut sum = vec![Vec3::ZERO; pixels.len()];
        let mut half_b = vec![Vec3::ZERO; pixels.len()];
        let outcome = self.run_live_turns(
            mutex,
            request,
            &pass,
            &mut LiveSums {
                sum: &mut sum,
                half_b: &mut half_b,
            },
            lost,
        );
        if outcome != GpuAccumulate::Done {
            return Err(outcome);
        }
        Ok(SlabSums {
            pixels,
            sum,
            half_b,
        })
    }
}

/// The next slab at or after `*index` that has cached live pixels, with `*index` moved past it,
/// or `None` when the live tiles end first. The live pixels of the slabs on the way that the
/// cache does not cover go to `rest`.
///
/// `Err` ends the pass: [`GpuAccumulate::Cancelled`] when `cancel` is set before a slab is
/// built, [`GpuAccumulate::Declined`] when a slab of the plan cannot be prepared (its pixels
/// would get no samples).
fn next_slab<'f>(
    cache: &GpuPathCache<'f, '_, '_>,
    (live, last_live): (&LiveTiles, u32),
    cancel: Option<&AtomicBool>,
    index: &mut usize,
    rest: &mut Vec<u32>,
) -> Result<Option<HostSlab<'f>>, GpuAccumulate> {
    cache
        .next_slab_with((live, last_live), cancel, (&mut *index, rest), |slab| {
            cache.prepare_slab(slab, live)
        })
        .map_err(|error| match error {
            SlabWalkError::Cancelled => GpuAccumulate::Cancelled,
            SlabWalkError::PrepareFailed => {
                tracing::debug!("GPU declined this cached pass: {DECLINE_SLAB_PREPARE}");
                GpuAccumulate::Declined(DECLINE_SLAB_PREPARE)
            }
        })
}

/// What a finished pass hands out: its sums into the caller's buffers (the odd-index ones only
/// when there is a half-buffer B) and its losses into the report of the cache's frame.
fn finish_pass(
    cache: &GpuPathCache<'_, '_, '_>,
    sums: PassSums,
    accum: &mut [Vec3],
    mut half_b: Option<&mut [Vec3]>,
) {
    for slab in &sums.slabs {
        add_sums(slab, accum, half_b.as_deref_mut());
    }
    add_sums(&sums.rest, accum, half_b);
    cache.frame().record_solve_report(sums.lost);
}

/// Adds compact sums into the caller's full-frame buffers at their real pixel indices.
fn add_sums(sums: &SlabSums, accum: &mut [Vec3], half_b: Option<&mut [Vec3]>) {
    for (&pixel, &sum) in sums.pixels.iter().zip(&sums.sum) {
        accum[pixel as usize] += sum;
    }
    if let Some(half_b) = half_b {
        for (&pixel, &odd) in sums.pixels.iter().zip(&sums.half_b) {
            half_b[pixel as usize] += odd;
        }
    }
}
