//! Production GPU frame rendering: the general entry point to the `transport_main`
//! megakernel that `renderer::gpu`'s self-tests verify.
//!
//! Every other public entry point in `renderer::gpu` is a *check*: it renders one
//! hardcoded scene and reports a verdict. This module is the callable counterpart --
//! hand it a scene, camera and resolution and get pixels back -- and introduces no
//! physics of its own. `encode_and_dispatch_with_tables` is the single buffer-binding/dispatch
//! routine, shared with `estimator_check::dispatch_transport`, so the Tier 2/Tier 3
//! equivalence checks exercise exactly the code this module ships.
//!
//! # Chunking
//!
//! `transport_main` writes up to four output buffers per (pixel, sample) thread: final
//! XYZ plus three 8-channel debug arrays (radiance, lambdas, `path_pdf`), 27 floats
//! total. Self-tests read the debug arrays; this module's production dispatch never
//! does, and `GpuTransportParams::write_debug_buffers` (default "on") lets it skip
//! those three writes entirely -- [`TransportOutputs::new_production`] backs the
//! skipped writes with tiny fixed-size buffers instead of chunk-sized ones. A chunk's
//! byte budget is thus spent on 3 floats/tuple, not 27, roughly 9x more samples per
//! [`CHUNK_BUDGET_BYTES`] dispatch.
//!
//! A frame is split into pixel chunks that fit [`CHUNK_BUDGET_BYTES`], dispatched in
//! sequence. `GpuTransportParams::pixel_offset` tells the shader where a chunk starts,
//! so camera-ray generation and the per-pixel Cranley-Patterson rotations stay a
//! function of the pixel's true place in the frame while output slots stay
//! chunk-local. Chunking is over pixels, never samples: a pixel's samples all land in
//! one dispatch, since each thread's output depends only on its own `(pixel,
//! sample_num)` and splitting would only re-upload the scene per sample for nothing.
//!
//! # Time-budgeted chunk sizing
//!
//! [`CHUNK_BUDGET_BYTES`] alone sizes a chunk by output bytes, with no notion of how
//! long that takes a given adapter -- a chunk sized for a fast discrete GPU could take
//! 2-3s on a slow integrated one, inside Windows' ~2s TDR watchdog window.
//! [`GpuFrameRenderer::next_chunk_pixels`] sizes each chunk after the first toward
//! [`TARGET_CHUNK_MS`], from an exponential moving average of ns-per-tuple,
//! booked from the previous read-back (or the chunk's own submission, when later) to the
//! chunk's own read-back (see [`GpuFrameRenderer::drain_pending_chunk`]). `chunk_budget_bytes` stays a hard
//! ceiling this can only shrink below, never exceed. Before any measurement exists,
//! dispatches use [`FIRST_DISPATCH_MAX_TUPLES`] instead, so a cold adapter's first
//! chunk alone cannot trip a TDR.
//!
//! # Cancellation
//!
//! [`GpuFrameRenderer::accumulate_cancellable`] checks a caller-supplied `AtomicBool`
//! between chunks and can stop early -- see [`AccumulateOutcome`] for what `accum` holds
//! afterwards (the chunks already summed, nothing from the chunk then in flight).
//! [`GpuFrameRenderer::accumulate`] delegates to the same loop with `cancel: None`,
//! which can never fire.
//!
//! # Overlapped chunk pipeline
//!
//! `accumulate` alternates between R [`TransportOutputs`] (`self.outputs[chunk_index %
//! ring]`, R = [`GpuFrameRenderer::ring`], two unless a stream raised it), each paired with
//! its own persistent [`StagingSlot`]: chunk i's dispatch and readback-copy are submitted
//! (non-blocking) BEFORE chunk i-1's result is mapped/read/summed, so chunk i's GPU work is
//! already queued while the CPU blocks on chunk i-1's map. Reusing a slot R chunks later is
//! safe because a chunk's own result is always drained before its slot is reused -- the
//! pending queue is at most R-1 chunks deep (exactly one chunk deep for R = 2, which every
//! single-picture call uses). This changes only WHEN a result is read back, never WHAT is
//! computed, so results stay bit-identical (`run_chunk_equivalence` checks this).
//!
//! The batch stepper (`batch.rs`, driven by `GpuBackend::try_accumulate_batch_cancellable`)
//! extends the same overlap ACROSS pictures: the slot index comes from a batch-global chunk
//! counter, so the next picture's first chunk is queued before the previous picture's last
//! chunk is read back, and the next picture's scene is written into the persistent scene
//! buffers while that last chunk may still run (safe by `wgpu`'s submission-order semantics
//! for `write_buffer`). A stream (`GpuBackend::open_stream`) runs the same discipline with
//! R = 3 or 4 and one feeder thread.
//!
//! # Per-frame uploads, persistent staging
//!
//! Of `transport_main`'s five scene-input buffers, only [`GpuTransportParams`]
//! (`pixel_offset`, chunk pixel count) differs between chunks of one frame; the other
//! four (camera, material, facet geometry, facet finishes) are PERSISTENT across every
//! `accumulate` call, not merely uploaded once per call -- see
//! [`FrameSceneBuffers::ensure`], which either creates them (first call) or updates them
//! in place via `queue.write_buffer` (every later call), avoiding a four-buffer
//! reallocation on every call. [`GpuTransportParams`] itself is likewise a persistent
//! per-output-slot buffer (see [`GpuFrameRenderer::params_buffers`]), written rather than
//! recreated each chunk. Likewise [`GpuFrameRenderer::staging`] holds R persistent
//! [`StagingSlot`]s, grown -- never shrunk -- only when
//! [`GpuFrameRenderer::ensure_staging_capacity`] finds one too small (see
//! [`staging_needs_growth`]), mirroring [`GpuFrameRenderer::ensure_capacity`]'s policy
//! for `outputs`. [`GpuFrameRenderer::dispatch_chunk`] therefore uploads nothing at all
//! via [`bind_groups::build_chunk_bind_group`]: only `queue.write_buffer`s into
//! already-allocated buffers. The wasm32 [`GpuFrameRenderer::accumulate_async`] path runs on
//! the same persistent chunk buffers and `bind_groups::build_chunk_bind_group`; it awaits the
//! map instead of blocking, and has no such overlap.
//!
//! # Material-class kernel specialisation
//!
//! `transport_main` handles three material classes (isotropic/cubic, uniaxial,
//! biaxial) with runtime branches in one megakernel; a plain isotropic dispatch
//! otherwise still carries every class's per-ray register state, since
//! `is_anisotropic`/`is_biaxial` are ordinary runtime booleans no compiler can prove
//! false ahead of time. [`compute::create_persisted_compute_pipeline`] fixes
//! `spectral_transport.wgsl`'s `MATERIAL_CLASS` pipeline-overridable constant at
//! pipeline-creation time; [`GpuFrameRenderer`] builds one specialised pipeline per
//! class LAZILY, on first use of that class. The GENERIC pipeline is lazy too: it compiles
//! on the first `pipeline_for_class(GENERIC)` request, which only the self-tests and
//! equivalence checks make (`classify_material` never returns GENERIC). A session that
//! renders one or two classes never pays the others' shader-compile cost.
//!
//! [`classify_material`] selects the class using the same rule as
//! `renderer::buffers::GpuGemMaterial::encode`. A noncubic material with any nonzero
//! principal-index offset or independent dispersion curves selects a crystal class, with
//! a biaxial indicatrix selecting biaxial and the other crystal materials selecting
//! uniaxial. The remaining materials use the isotropic class. `accumulate_via_pipeline` lets
//! `run_chunk_equivalence`/`run_specialisation_equivalence` force a specific
//! pipeline for the same material, which is what proves the two agree.
//!
//! **The GENERIC and specialised pipelines are NOT guaranteed byte-identical on the
//! same input, and this module does not require it.** Removing the
//! anisotropic/biaxial branches changes the compiled kernel's register pressure and
//! scheduling enough that a stochastic branch comparison (Fresnel reflect-vs-refract,
//! Russian roulette) can round 1 ULP differently between pipelines, flipping which
//! branch a handful of (pixel, sample) tuples take -- isolated, large-delta-per-pixel,
//! the signature of a flipped branch rather than a bug. Tolerated the same way the
//! CPU/GPU estimators already are (every stochastic decision divides by its own
//! locally recomputed probability, so either branch stays unbiased): verified via
//! `run_specialisation_equivalence` gating on GPU dispatch DETERMINISM (the same
//! specialised pipeline, dispatched twice, must be byte-identical) plus a diagnostic
//! diff count, while `estimator_check::run_specialisation_image_comparison` (the pipeline
//! kind) and `estimator_check::run_specialisation_feature_image_comparison` (the feature
//! bits, against a GENERIC pipeline with every feature compiled in) are the rigorous
//! GENERIC-vs-specialised correctness gates (Tier 3 statistical image comparison).
//!
//! # What this does NOT do
//!
//! - **No guide buffers.** The megakernel returns radiance only, with no first-hit
//!   depth/normal/facet-id for the A-Trous denoiser to key on. `apps/pleochroma-cut`'s
//!   `bridge::guide_pass` regenerates them locally from one un-jittered primary ray per
//!   pixel instead, reused unchanged from the remote path.
//! - **Material routing.** `GemMaterial::gpu_supported` is this crate's routing predicate.
//!   [`GpuFrameRenderer::accumulate`] declines a material it rejects with
//!   [`GpuFrameError::SceneDeclined`], so such a material renders on the CPU.
//!   Every Beer-Lambert/extinction-transmittance site whose CPU twin calls
//!   `crate::simd::exp_f32x8` -- `apply_absorption_solved` (`absorption.rs`), the achromatic
//!   scatter/survive branches of `maybe_scatter_or_extinguish`, and
//!   `nee_contribution_hg_scatter`'s medium transmittance (`maybe_scatter_or_extinguish` in
//!   `scattering/hg.rs`, the NEE function in `scattering/hg_nee.rs`) --
//!   has a WGSL twin (`exp_poly`, in `transport_physics/04_scattering.wgsl`) that ports
//!   `exp_f32x8`'s scalar reference op-for-op (same Cody-Waite reduction, same `mul_add`
//!   placement, same coefficients), not the `exp()` builtin, at each of those call sites in
//!   the transport units. `spectral_absorption`'s band-shape evaluation
//!   (`optics::absorption::AbsorptionBand::evaluate`) is the exception: the CPU calls
//!   `f32::exp()` there, so its WGSL twin keeps the `exp()` builtin. Its residual ULP gap is
//!   the adapter's transcendental-vs-`libm` rounding and stays within its own ULP budget,
//!   never 0. No CPU-vs-GPU comparison should be made bit-exact on that basis, but the
//!   Beer-Lambert sites above are bit-exact (0 ULP), since both sides run the same polynomial.
//! - **HDR environment maps.** `EnvironmentSource::HdrMap` renders on the
//!   GPU: `env_mode == transport_env_mode::HDR_MAP` routes the megakernel's miss-branch
//!   and exit-splitting environment lookups through `hdr_env_radiance_at`
//!   (`spectral_transport.wgsl`), which ports [`crate::renderer::env_map::EnvironmentMap`]'s
//!   `direction_to_uv`/`sample_bilinear`/`radiance_at` -- pure trig and bilinear-blend
//!   arithmetic, no `exp()` in this part of the path -- verified against
//!   [`crate::renderer::gpu::environment_check`]'s `run_hdr_env_radiance` ULP check (see
//!   `renderer::env_map_gpu::HdrEnvGpuData`'s doc comment for the texel-buffer layout),
//!   **not** claimed bit-exact: `run_hdr_env_radiance` gates on a ULP budget, not `== 0`,
//!   the same way every other Tier 2 check in this module does, for any material whose
//!   absorption/scattering feeds into what gets looked up. The map's exposure
//!   (`GpuTransportParams::hdr_exposure`) scales every texel the kernel reads, the miss
//!   lookups and the NEE draws alike, through `hdr_rgb_at_exposure` (the twin of
//!   `optics::raytracer::environment::hdr_rgb_at_exposure`, skipped at exactly 1.0).
//!   The CPU (`optics::raytracer::transport::trace_spectral_ray_inner`'s own
//!   white-balance step) and this GPU path both skip the Von-Kries white-balance round
//!   trip for `HdrMap` --
//!   `env_mode == 1u` (`Studio`) gates it on the GPU, `EnvironmentSource::HdrMap { .. } => xyz`
//!   (no-op) on the CPU -- so a hybrid CPU/GPU HDR frame never disagrees by that
//!   transform's own non-exact-inverse floor (`max|B*A - I| ~= 5.2e-7`), the way it would
//!   if only one side applied the transform. [`GpuFrameError::UnsupportedEnvironment`] is
//!   reachable: the device's `HdrEnvCache` returns it
//!   for an HDR map whose texel buffer would exceed the
//!   device's `max_storage_buffer_binding_size` (see
//!   [`crate::renderer::env_map_gpu::HdrEnvGpuData::fits_storage_binding`]).
//!
//! # Wavefront pipeline
//!
//! [`GpuPipelineKind::Wavefront`] (selected via [`GpuFrameRenderer::set_pipeline_kind`]/
//! [`crate::renderer::gpu_backend::GpuBackend::set_pipeline_kind`], `Megakernel` is
//! still the default for every existing caller) dispatches the same per-ray physics
//! through a different kernel SHAPE: ray state in storage buffers instead of per-thread
//! locals, one bounce of every still-alive ray as its own dispatch, so a divergent
//! material keeps a whole warp/wavefront resident only through one bounce, not through the
//! entire bounce loop the way the megakernel's single mega-dispatch does. See
//! `shaders/wavefront_transport.wgsl`'s own header comment for the full kernel sequence
//! and determinism argument; this section covers the HOST side.
//!
//! ## Buffer layout
//!
//! [`WavefrontRayBuffers`] is one flat struct-of-arrays buffer per ray-state field
//! (`vec3<f32>` fields stored as `vec4<f32>`, `w` unused), sized to `chunk_rays =
//! pixels_this_chunk * spp` -- the same `tuples` the megakernel path's
//! [`TransportOutputs`] is sized to, so both pipelines share
//! `outputs`/`pixel_output`/the reduce/staging/readback tail unchanged (see
//! [`GpuFrameRenderer::dispatch_chunk`]'s own comment at its pipeline-kind branch).
//! Deliberately NOT persistent/grown-never-shrunk like `outputs`: allocated FRESH every
//! `dispatch_chunk_wavefront` call, sized exactly to that chunk -- a documented
//! simplification (see [`GpuFrameRenderer::dispatch_chunk_wavefront`]'s
//! own doc comment for why). Also deliberately NOT storing the megakernel's per-ray
//! "hoisted" material-derived constants (dispersion/absorption arrays, the biaxial axis
//! frame, hero indices, studio rig directions): `wavefront_bounce` recomputes them fresh
//! every bounce round from each ray's own stored `lambdas` instead (see
//! `transport_hoist_ray_constants`'s doc comment in `shaders/transport_bounce.wgsl`).
//!
//! ## Per-bounce traffic estimate
//!
//! Each bounce round reads and writes essentially the full per-ray state for every
//! still-alive ray -- roughly 360 bytes: four `vec4<f32>` fields (`origin`, `dir`, `k`,
//! `prev_plane_normal`, 64 bytes), one `u32` flags word, six eight-channel arrays
//! (`stokes`, `radiance`, `path_pdf`, `split_radiance`, `compat`, `lambdas`, about 288
//! bytes total), plus `pending_light_mis`/`seed` (8 bytes). At `max_bounces` rounds with
//! no compaction shrinkage this is `max_bounces` times the megakernel's total
//! register/cache traffic for the same rays, paid as actual VRAM bandwidth instead
//! of registers -- the trade this pipeline makes is register-pressure
//! relief in exchange for this bandwidth and the active list's copy between rounds (see
//! [`GpuFrameRenderer::dispatch_chunk_wavefront`]'s doc comment: the rounds run on the device
//! without a host wait).
//!
//! ## When to prefer which
//!
//! The two pipelines are not yet profiled on real scenes: [`GpuPipelineKind::Megakernel`]
//! stays the default for every caller. The wavefront
//! pipeline's theoretical advantage is scenes with high bounce-to-bounce divergence
//! (mixed material classes, frequent early ray termination via Russian roulette or
//! misses) where the megakernel's whole-warp occupancy is dominated by its slowest
//! rays; its theoretical cost is the per-bounce struct-of-arrays read/write traffic
//! above plus this implementation's synchronous compaction stall, both of which the
//! megakernel avoids entirely by keeping everything in registers for one dispatch's
//! whole lifetime.
//!
//! ## Equivalence
//!
//! `renderer::gpu::frame::run_pipeline_equivalence` renders the same chunk through both
//! pipelines and requires the twin rule of `event_wavefront::compare` (two kernels, which a
//! driver may round differently); a companion determinism check runs the wavefront pipeline
//! twice and requires bit-identical `out_xyz`.
//!
//! # Adaptive (live-tile) passes
//!
//! `GpuFrameRenderer::accumulate_live_turn` (module `live`) traces only the pixels of a
//! `renderer::adaptive::LiveTiles` and adds the odd-index samples to a second accumulator
//! (half-buffer B). It compiles the UNCHANGED megakernel unit with one patched line (the pixel
//! lookup, module `live_source`), so ordinary passes keep their pipelines, shader text and
//! results byte for byte, and allocates nothing until the first live pass. See `live`'s module
//! doc comment.
//!
//! A GPU-resident adaptive run (module `resident`) keeps the frame's sums on the GPU for the
//! whole run: its passes add into resident buffers (nothing is read back per pass) and its
//! convergence check runs on the GPU, one noise value per live tile crossing to the host.
//!
//! # Module layout
//!
//! [`scene_buffers`] owns the persistent scene/output GPU buffers, [`bind_groups`] builds
//! pipelines and bind groups (including the wavefront kernel's five pipelines),
//! [`specialisation`] is the material-class routing decision, [`renderer`] is
//! [`GpuFrameRenderer`] itself with its construction and capacity-management methods,
//! [`accumulate`]/[`dispatch`] hold the per-frame accumulate loop and the per-chunk GPU
//! dispatch, [`readback`] is the GPU-side reduce and CPU readback, [`async_impl`] is the
//! wasm32-only async counterpart, [`live`]/[`resident`] are the adaptive passes,
//! [`sorted`]/[`staged`] are the alternative megakernel engines, and `equivalence` holds
//! the equivalence self-tests that other doc comments reference (bit-exact where one kernel
//! runs twice, the twin rule of `event_wavefront::compare` where two kernels run the same
//! expressions).

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use glam::Vec3;

use crate::renderer::gpu::GpuAcquireError;

mod accumulate;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use accumulate::check_sample_count;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use accumulate::preflight_browser_frame;
#[cfg(target_arch = "wasm32")]
mod async_impl;
// The batch path reads every chunk back with a blocking wait, which the browser cannot run.
#[cfg(not(target_arch = "wasm32"))]
mod batch;
mod bind_groups;
// The path cache's phase B passes: a child of this module (it needs the renderer's private state).
// The phase B kernel source is in `renderer/gpu/path_cache/`. Native only: the pass waits
// for every chunk with a blocking read, which the browser cannot run.
#[cfg(not(target_arch = "wasm32"))]
mod cached_pass;
mod dispatch;
// The wavefront pipeline's blocking chunk dispatch; native only, like the wavefront itself.
#[cfg(not(target_arch = "wasm32"))]
mod dispatch_wavefront;
// The equivalence self-tests: with the feature `gpu-self-test` and in this crate's unit tests.
#[cfg(test)]
pub(crate) mod absorption_hoist_tests;
#[cfg(any(test, feature = "gpu-self-test"))]
mod equivalence;
#[cfg(not(target_arch = "wasm32"))]
mod execution;
#[cfg(not(target_arch = "wasm32"))]
pub use execution::{FrameDispatch, FrameExecution, FramePath};
mod failure;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use failure::FaultedExit;
mod kernel_patch;
#[cfg(test)]
mod legacy_specialisation_tests;
mod live;
pub(crate) mod live_source;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod lost_light_tests;
// The browser path's open-frame mark; the unit tests run it on the host.
#[cfg(any(target_arch = "wasm32", test))]
mod open_frame;
#[cfg(not(target_arch = "wasm32"))]
mod picture_generation;
mod prepared;
mod readback;
mod renderer;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use picture_generation::PictureGeneration;
mod resident;
mod scene_buffers;
mod sorted;
mod sorted_plan;
mod specialisation;
mod staged;
mod tables_buffer;
pub(crate) mod tables_source;
mod tray_shadow_buffer;
pub(crate) mod tray_shadow_source;
mod turn_types;
#[cfg(not(target_arch = "wasm32"))]
mod warmup;
mod workload;

#[cfg(test)]
mod browser_path_pin_tests;
#[cfg(test)]
mod chunk_params_tests;
#[cfg(test)]
mod clock_guard_tests;
#[cfg(test)]
mod doc_pin_tests;

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod gpu_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod hdr_env_share_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod cache_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod live_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod slow_chunk_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod exit_classification_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod tables_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod collect_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod hdr_rotation_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod sky_axis_hardware_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod sorted_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod wavefront_round_tests;

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod wavefront_device_rounds_tests;

// `GpuPipelineKind` itself is defined in `renderer::gpu_backend`, NOT
// here, and re-exported -- see that module's own doc comment on why `GpuBackend` exists
// in both build configurations (with and without `feature = "gpu"`) and its types must
// therefore be reachable without the feature too. Re-exporting it here (rather than every
// caller reaching into `gpu_backend` directly) keeps `GpuFrameRenderer::set_pipeline_kind`'s
// own signature reading naturally as `renderer::gpu::frame::GpuPipelineKind`.
pub use crate::renderer::gpu_backend::GpuPipelineKind;

#[cfg(test)]
pub(crate) use renderer::{collect_applies, resolve_estimator};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use batch::StreamBound;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use batch::{BatchEvent, BatchState};
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) use bind_groups::TransportDispatchArgs;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use cached_pass::GpuPhaseBParams;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use cached_pass::{CachedSlabJob, CachedSlabProgress, SlabGeometry};
#[cfg(test)]
pub(in crate::renderer::gpu) use dispatch::build_chunk_params;
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) use dispatch::encode_and_dispatch_with_tables;
pub(crate) use dispatch::environment_params;
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) use dispatch::{FrameParamInputs, frame_params};
#[cfg(any(test, feature = "gpu-self-test"))]
pub use equivalence::{
    ChunkEquivalenceResult, PipelineEquivalenceResult, SceneTwinReport, SpecialisationCaseResult,
    SpecialisationEquivalenceResult, SubmittedKey, diagnose_event_wavefront, run_chunk_equivalence,
    run_event_wavefront_equivalence, run_pipeline_equivalence, run_specialisation_equivalence,
    run_wavefront_determinism,
};
#[cfg(test)]
pub(crate) use live::live_pixel_indices;
pub(crate) use live::{GpuReduceLiveParams, try_live_pixel_indices};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use live::{LivePass, LivePixelPlan, LiveSums};
pub(crate) use live_source::{LIVE_PIXELS_BINDING, LIVE_REDUCE_ENTRY, LIVE_REDUCE_SHADER_SRC};
pub use prepared::{
    DECLINE_DEVICE_LOST, DECLINE_INVALID, DECLINE_REJECTED, DECLINE_TOO_MANY_TOOLS,
    DECLINE_UNSUPPORTED, DeclineReason, PreparedPicture, error_reason,
};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use prepared::nothing_to_build;
pub(crate) use readback::GpuReduceParams;
pub use renderer::GpuFrameRenderer;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use resident::ResidentCheck;
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) use scene_buffers::TransportOutputs;
#[cfg(test)]
pub(crate) use scene_buffers::build_hdr_env;
pub(crate) use scene_buffers::{HdrEnvKey, SceneBufferInputs, hdr_env_key};
pub use sorted_plan::{SortedSettings, SortedSwitch, sorted_requested};
pub use specialisation::{classify_material, classify_material_with_tables, material_class};
pub use staged::stage_ends_requested;
pub(crate) use tables_buffer::{OpticsTablesGpu, tables_supported_by};
#[cfg(test)]
pub(crate) use tables_source::megakernel_uses_tables;
pub(crate) use tables_source::{
    event_wavefront_live_generate_source_for, event_wavefront_source_for,
    event_wavefront_uses_tables,
};
pub use turn_types::AccumulateOutcome;
pub(crate) use turn_types::TurnRequest;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use turn_types::{ChunkCursor, ChunkTurnOutcome};
pub use workload::TimingKeyMode;

/// `spectral_transport.wgsl` alone is not valid WGSL: the transport physics units must come
/// first, and `build.rs` concatenates them. Shared with `estimator_check` so both compile the
/// identical source text.
pub(crate) const SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/spectral_transport.generated.wgsl"
));

/// `reduce_xyz.wgsl`'s source. It is a standalone kernel that `build.rs` does not
/// concatenate with the transport units (unlike [`SHADER_SRC`]), so it is pulled in with
/// `include_str!`. See [`GpuFrameRenderer::dispatch_chunk`]'s doc comment for why it exists.
const REDUCE_SHADER_SRC: &str = include_str!("../../shaders/reduce_xyz.wgsl");

/// `shaders/wavefront_transport.wgsl`'s generated source: the transport physics and bounce
/// units in front of it, concatenated by `build.rs` the same way
/// [`SHADER_SRC`] is (see that constant's own doc comment and `build.rs`'s own doc
/// comment on `generate_transport_shaders`). Used only when
/// [`GpuPipelineKind::Wavefront`] is selected -- see [`GpuFrameRenderer::set_pipeline_kind`].
#[cfg(not(target_arch = "wasm32"))]
const WAVEFRONT_SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/wavefront_transport.generated.wgsl"
));

/// Floats this module's production dispatch writes and reads back per (pixel, sample)
/// thread: XYZ only. The chunk budget is sized against this, not the shader's full
/// 27-floats-per-tuple capacity -- see the module doc comment's "Chunking" section.
const FLOATS_PER_TUPLE: usize = 3;

/// Fixed, deliberately tiny float count backing each of a production
/// [`TransportOutputs`]'s three debug buffers (`radiance`/`lambdas`/`path_pdf`) -- with bit 0
/// of `write_debug_buffers` clear the shader never writes them, so they only need to satisfy
/// the megakernel's static bind-group layout, never hold real per-chunk data. One tuple's
/// worth is an arbitrary safe size that never needs to grow with chunk size.
const DEBUG_BUFFER_FLOATS: usize = 8;

/// Output-buffer budget for a single dispatch, in bytes.
///
/// 64 MiB is well inside what an integrated GPU will allocate without complaint, and
/// keeps a chunk short enough that a progressive frame stays responsive. It bounds only
/// how many chunks a frame takes, never what a frame can contain.
pub const CHUNK_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Target wall-clock duration of one chunk, in milliseconds. The time of a chunk is booked
/// from the previous read-back (or its own submission, when later) to its own read-back.
///
/// [`GpuFrameRenderer::next_chunk_pixels`] sizes every chunk after the first toward this,
/// from an EMA of measured ns/tuple (see [`GpuFrameRenderer::ns_per_tuple_ema`]) -- a slow
/// integrated GPU converges to small (TDR-safe) chunks, a fast discrete one to large
/// (fewer dispatches) ones, without a hand-tuned [`CHUNK_BUDGET_BYTES`] per machine.
/// `chunk_budget_bytes` stays the hard ceiling this can never exceed.
const TARGET_CHUNK_MS: f64 = 50.0;

/// Hard floor on a time-budgeted chunk: [`MIN_CHUNK_BYTES`] worth of tuples, so a
/// pessimistic EMA can never shrink a chunk small enough that fixed per-dispatch overhead
/// (encoder creation, submission, polling) dominates its actual GPU work.
const MIN_CHUNK_BYTES: usize = 64 * 1024;

/// Tuples the very first dispatch(es) of a freshly constructed [`GpuFrameRenderer`] use,
/// regardless of `chunk_budget_bytes` -- with no measured per-tuple cost yet, a
/// byte-budget-only guess can exceed a driver watchdog on an expensive material.
/// Start with 32k paths, then size each chunk at most twice the tuple count of the last chunk
/// drained, toward the time budget. The next chunk is sized before the previous one drains, so
/// the size doubles about every two chunks. This bounds cold calibration work independently of
/// frame resolution/spp.
const FIRST_DISPATCH_MAX_TUPLES: usize = 32_768;

/// Smoothing factor for [`GpuFrameRenderer::ns_per_tuple_ema`]'s exponential moving
/// average -- low enough that one unusual dispatch (cold cache, driver hiccup) doesn't
/// whipsaw the next chunk's size, high enough to track a real throughput change quickly.
#[cfg(not(target_arch = "wasm32"))]
const CHUNK_TIMING_EMA_ALPHA: f64 = 0.3;

/// `transport_main`'s declared `@workgroup_size(64)` -- a dispatch of `n` workgroups
/// covers `n * WORKGROUP_SIZE` (pixel, sample) tuples.
const WORKGROUP_SIZE: usize = 64;

/// The lowest cross-backend guarantee for `maxComputeWorkgroupsPerDimension`
/// (WebGPU/Vulkan/D3D12's shared floor) -- `dispatch_workgroups(x, 1, 1)` is only valid
/// for `x <=` this. `transport_main` indexes purely off `global_invocation_id.x`, so every
/// dispatch here is one-dimensional and this bounds how many tuples ONE dispatch may
/// cover, independent of [`CHUNK_BUDGET_BYTES`] -- an 800x600 frame at 32 spp can exceed
/// it in a single chunk if not capped. [`dispatch::chunk_pixels_for`] caps against this in
/// addition to the byte budget so a chunk is never too large to dispatch.
const MAX_WORKGROUPS_PER_DIMENSION: usize = 65_535;

/// Why a GPU frame could not be produced. Every variant is a condition the caller is
/// expected to handle by falling back to the CPU tracer -- none is a bug.
///
/// `#[non_exhaustive]`: a later cause is a new variant, so a caller outside the
/// crate keeps a fallback arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum GpuFrameError {
    /// No usable adapter or device on this machine. Expected on plenty of systems; see
    /// [`GpuContext::acquire`](crate::renderer::gpu::GpuContext::acquire).
    Acquire(GpuAcquireError),
    /// The scene's environment cannot be dispatched as-is.
    ///
    /// Every [`EnvironmentSource`] variant has an `env_mode`, `HdrMap` included (see
    /// [`dispatch::environment_params`]). This is returned when the device's `HdrEnvCache`
    /// declines an HDR map whose texel buffer exceeds the device's
    /// `max_storage_buffer_binding_size` (`HdrEnvGpuData::fits_storage_binding` decides).
    /// Callers fall back to the CPU tracer, which has no such ceiling. See
    /// `renderer::gpu_backend::GpuBackend::try_accumulate_cancellable`'s other `Err` arms.
    UnsupportedEnvironment,
    /// This GPU route cannot preserve the position-dependent stone shadow or trace the tray
    /// reflection (both need the tray variant of the megakernel).
    TrayVariant,
    /// The device cannot bind enough storage buffers in one compute stage for the
    /// megakernel (`needed` is `MEGAKERNEL_STORAGE_BUFFERS`). WebGPU's baseline is 8;
    /// the adapter offered `available`. The backend declines to the CPU tracer.
    DeviceLimits { needed: u32, available: u32 },
    /// The material of a cached (path reuse) pass is one [`GemMaterial::gpu_supported`]
    /// rejects, such as a zoned stone with a mesh-shell zone or a material with more absorption
    /// bands than the GPU encoding holds. Carries the material's name, for a log line that says
    /// which stone. The frame entries decline such a material as [`Self::SceneDeclined`].
    UnsupportedMaterial(String),
    /// A shared frame or GPU kernel constraint declined this request.
    SceneDeclined(crate::renderer::gpu_backend::GpuSceneDecline),
    /// The device stopped making forward progress -- a `Device::poll` timeout/error, a
    /// buffer-mapping callback failure, or an unreadable mapped range. Carries a
    /// human-readable message for the caller's log line. Unlike every other variant here,
    /// this is NOT a per-scene routing decision: `renderer::gpu_backend::GpuBackend`
    /// treats it as a signal to stop using this renderer altogether, not merely to fall
    /// this one call back to the CPU. The backend replaces it with a freshly acquired
    /// renderer once its recovery cool-down has passed; this renderer never recovers.
    DeviceLost(String),
    /// The device rejected this request with a validation or out-of-memory error. Like a
    /// routing decline, the caller traces the request elsewhere; unlike
    /// [`Self::DeviceLost`], the device and this renderer stay in use and the next request is
    /// served normally. Carries the device's message for a log line.
    Declined(String),
    /// The request itself cannot be traced on the GPU: an accumulation buffer of the wrong
    /// length, an empty plane list, more tools or samples per pixel than one dispatch holds.
    /// Declined before any GPU work or renderer state is touched, so the renderer is exactly
    /// as it was; the caller traces the request elsewhere or fixes it.
    InvalidRequest(String),
    /// An adaptive (live-tile) pass cannot run on this renderer or device.
    ///
    /// The legacy wavefront kernels have no live variant, a device may not fit the live pixel
    /// list in one storage binding, and a shader unit may have lost the line the live variant
    /// patches. It is also what the blocking frame path answers in a browser, which has neither a
    /// clock nor a blocking wait (`accumulate_async` is its entry point). Like the other routing
    /// declines, the caller traces the pass elsewhere.
    LivePassUnavailable(String),
    /// The frame would run exit collection (its own estimator, the renderer's or the process
    /// default), which applies to it, but this renderer runs the legacy bounce wavefront,
    /// which never collects. The caller traces the frame
    /// elsewhere (the CPU tracer collects), so a frame never silently renders with the other
    /// estimator than the one its scene names.
    LegacyWavefrontCollect,
}

impl std::fmt::Display for GpuFrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Acquire(e) => write!(f, "no usable GPU adapter or device: {e:?}"),
            Self::DeviceLimits { needed, available } => write!(
                f,
                "the GPU device allows {available} storage buffers per compute stage; the transport megakernel needs {needed}"
            ),
            Self::UnsupportedEnvironment => {
                write!(
                    f,
                    "the environment map is too large for one GPU storage binding"
                )
            }
            Self::TrayVariant => write!(
                f,
                "the Stone Shadow and the Tray Reflection need the megakernel's tray variant; \
                 rendering on the CPU"
            ),
            Self::SceneDeclined(reason) => write!(f, "the GPU declined the scene ({reason})"),
            Self::UnsupportedMaterial(name) => write!(
                f,
                "{name} is not GPU-supported (GemMaterial::gpu_supported), so it renders on the CPU"
            ),
            Self::DeviceLost(why) => write!(
                f,
                "GPU device lost or unresponsive, GPU rendering is suspended until the backend recovers: {why}"
            ),
            Self::Declined(why) => {
                write!(
                    f,
                    "the GPU rejected this request, rendering elsewhere: {why}"
                )
            }
            Self::InvalidRequest(why) => {
                write!(f, "the GPU cannot trace this request: {why}")
            }
            Self::LivePassUnavailable(why) => {
                write!(f, "an adaptive pass cannot run on this GPU path: {why}")
            }
            Self::LegacyWavefrontCollect => write!(
                f,
                "the legacy bounce wavefront cannot collect exit leaves; rendering elsewhere"
            ),
        }
    }
}

impl std::error::Error for GpuFrameError {}

impl From<crate::renderer::gpu_backend::GpuSceneDecline> for GpuFrameError {
    fn from(reason: crate::renderer::gpu_backend::GpuSceneDecline) -> Self {
        Self::SceneDeclined(reason)
    }
}

/// Everything the megakernel needs to render a frame.
///
/// A type alias, not a struct of its own: the field-for-field definition lives at
/// [`crate::renderer::frame_scene::FrameScene`] (backend-independent, so the wasm-safe
/// CPU tracer in [`crate::renderer::cpu_frame`] can use it with no `gpu` feature
/// enabled), kept alive at this path so every existing `GpuFrameScene { .. }`
/// construction and import keeps compiling unchanged.
///
/// Bundled so [`GpuFrameRenderer::accumulate`] stays within clippy's argument-count limit and so
/// the caller assembles the scene once rather than per chunk.
pub type GpuFrameScene<'a> = crate::renderer::frame_scene::FrameScene<'a>;

/// The per-frame values [`GpuFrameRenderer::dispatch_chunk`] needs but that never change
/// between chunks of the SAME [`GpuFrameRenderer::accumulate_via_pipeline`] call --
/// computed once and threaded through by reference, purely so both functions stay under
/// clippy's argument-count and function-length limits.
///
/// `gpu_material`/`gpu_finishes` are uploaded ONCE into a [`scene_buffers::FrameSceneBuffers`]
/// alongside this state instead of living here, since their bytes never change between
/// chunks either -- see [`GpuFrameRenderer::accumulate_via_pipeline`].
pub(crate) struct ChunkFrameState<'a> {
    pub(crate) scene: GpuFrameScene<'a>,
    /// Entries in the `planes` binding for this scene: the planes plus the packed tool
    /// records. This, not `scene.planes.len()`, is the bound byte range of `planes` and of
    /// the parallel `facet_finishes` buffer (see [`GpuFrameRenderer::prepare_turn`]).
    pub(crate) packed_len: usize,
    /// Number of tool records in the `planes` binding (`GpuTransportParams::num_tools`).
    pub(crate) tool_count: u32,
    pub(crate) pipeline_class: u32,
    pub(crate) sample_offset: u32,
    pub(crate) spp: u32,
    pub(crate) env_mode: u32,
    pub(crate) temp_k: f32,
    pub(crate) spot_mult: f32,
    pub(crate) exposure: f32,
    pub(crate) light_yaw: f32,
    pub(crate) light_pitch: f32,
    pub(crate) white_balance: Vec3,
    /// See [`dispatch::environment_params`]'s own doc comment.
    pub(crate) use_d65: bool,
    pub(crate) studio_model: u32,
    pub(crate) backdrop: f32,
    /// The estimator this frame asks for; `GpuTransportParams::with_estimator` decides per
    /// dispatch whether it is honoured.
    pub(crate) estimator: crate::optics::raytracer::Estimator,
    /// Whether the frame's surface scene is ideal (exit collection needs it).
    pub(crate) ideal_surface: bool,
}

/// The GPU-side preparation [`GpuFrameRenderer::accumulate_turn`] must redo on EVERY
/// turn -- pipeline selection, buffer-capacity growth, and refreshing the four
/// persistent [`scene_buffers::FrameSceneBuffers`] -- before it can dispatch a single
/// chunk. Bundles [`GpuFrameRenderer::prepare_turn`]'s three outputs purely to keep
/// `accumulate_turn` under clippy's function-length limit; see that function's own doc
/// comment for why this setup cannot be skipped on a resumed turn.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct TurnSetup<'a> {
    pub(crate) state: ChunkFrameState<'a>,
    pub(crate) frame_buffers: scene_buffers::FrameSceneBuffers,
    /// [`dispatch::chunk_pixels_for`]'s hard ceiling for this request, computed once
    /// here rather than once per chunk since it depends only on values fixed for the
    /// whole request.
    pub(crate) byte_budget_pixels: usize,
}

/// The four per-slot GPU resources [`GpuFrameRenderer::dispatch_chunk`] reads for one
/// chunk, bundled purely to keep that method under clippy's function-length limit.
pub(crate) struct ChunkSlotResources<'a> {
    pub(crate) outputs: &'a scene_buffers::TransportOutputs,
    pub(crate) pixel_output: &'a readback::PixelXyzOutput,
    pub(crate) staging_buffer: &'a wgpu::Buffer,
    pub(crate) params_buf: &'a wgpu::Buffer,
}

/// One in-flight chunk's readback state, between "dispatch and copy submitted" and
/// "mapped, read, and summed into `accum`" -- see [`GpuFrameRenderer::accumulate`]'s
/// pipeline.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PendingChunk {
    /// Index into [`GpuFrameRenderer::staging`] holding this chunk's persistent staging
    /// buffer -- always `chunk_index % ring`, matching `outputs`. The buffer itself lives in
    /// `self.staging` for [`GpuFrameRenderer::drain_pending_chunk`] to look up, so it
    /// survives being reused R chunks later (R is [`GpuFrameRenderer::ring`]).
    pub(crate) staging_slot: usize,
    pub(crate) copy_index: wgpu::SubmissionIndex,
    pub(crate) rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    pub(crate) first_pixel: usize,
    pub(crate) pixels_this_chunk: usize,
    /// Wall-clock time this chunk's dispatch was submitted -- the per-tuple timing measurement
    /// runs from this, or from the previous chunk's read-back when that came later (the chunk
    /// waited behind it), to the map completion in [`GpuFrameRenderer::drain_pending_chunk`].
    pub(crate) submitted_at: Instant,
    /// Only update timing for the scene that produced this chunk (a batch may have
    /// already prepared its next, differently expensive scene before draining it).
    pub(crate) workload_key: Option<u64>,
    /// The fine identity of the picture that produced this chunk (`GpuFrameRenderer::timing_owner`
    /// at dispatch), so a chunk of an earlier picture never counts as the next picture's own first
    /// measurement under the coarse timing key.
    pub(crate) timing_owner: Option<u64>,
    /// The dispatch half of this chunk's opt-in timing (`PLEOCHROMA_GPU_TIMING`); `None`
    /// when timing is off. See `renderer::gpu::timing`.
    pub(crate) timing: Option<crate::renderer::gpu::timing::ChunkTiming>,
}
