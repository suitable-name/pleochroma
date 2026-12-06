//! GPU compute infrastructure for `pleochroma` (behind the `gpu` feature).
//!
//! Adapter/device acquisition, a minimal compute-pipeline harness, buffer
//! upload/readback helpers, and the struct-layout/RNG/self-determinism
//! self-tests any physics port must pass before its output can be trusted --
//! plus [`frame`], the production GPU port of
//! `optics::raytracer::trace_spectral_ray` (the `transport_main` megakernel
//! and the `Wavefront` pipeline alternative) that
//! `renderer::gpu_backend::GpuBackend` dispatches scenes through.
//!
//! # Modules
//!
//! - [`context`]: adapter/device acquisition ([`GpuContext`]).
//! - [`compute`]: generic compute-pipeline/buffer helpers.
//!
//! # Self-test code
//!
//! The self-tests are compiled into the library only with the cargo feature `gpu-self-test`
//! (and in this crate's own unit tests, `cfg(test)`), so an application that turns on `gpu`
//! carries none of them:
//!
//! - `layout_check`: struct-layout GPU echo test.
//! - `rng_check`: RNG/integer bit-exactness test against the CPU.
//! - `determinism_check`: GPU self-determinism test.
//! - `camera_check`/`environment_check`/`furnace_check`/`polyhedron_check`/`estimator_check`/
//!   `transport_check`/`shading_normal_check`/`tool_check`, with their shared helpers `ulp`,
//!   `z_stats` and `zoned_cases`.
//! - [`frame`]'s own chunk/wavefront/specialisation equivalence checks.
//!
//! `examples/gpu_equivalence_harness/` (needs `gpu-self-test` and a real adapter, so it isn't a
//! `cargo test` target) runs every one of them.

pub mod compute;
pub mod context;
pub mod pipeline_cache;
pub mod timing;

// Self-test modules: only with the feature `gpu-self-test`, and in this crate's unit tests.

// Struct layout, RNG bit-exactness and GPU self-determinism.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod determinism_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod layout_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod rng_check;

// Geometry/environment self-tests against analytic truth: camera rays, the
// `intersect_polyhedron` slab test, studio environment sampling, CIE 1931 CMF
// integration, von Kries white balance. No transport physics.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod camera_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod environment_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod furnace_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod polyhedron_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) mod ulp;

// Spectral estimator self-tests: Fresnel/TIR, Stokes-Mueller transport, pleochroic
// Beer-Lambert absorption, Russian roulette, spectral MIS.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod estimator_check;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod transport_check;

// Welford/z-score/connected-component statistics and the pass criteria shared by
// `estimator_check`'s Tier 3 image comparisons and `merge_tests`.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod z_stats;

// Self-test for `shading_normal_near_edge`; kept separate (own `planes`
// binding) from `transport_check`.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod shading_normal_check;

// Concave-stone (tool) self-tests: the megakernel's tool carve against the CPU reference,
// per tool primitive, plus a CPU-vs-GPU frame comparison.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod tool_check;

// Not a self-test: renders an arbitrary scene with the megakernel every
// module above verifies, via the dispatch routine `estimator_check` uses.
pub mod event_wavefront;
pub mod frame;
// Path cache phase B on the GPU: the kernel source and the slab streaming (a child of `frame`).
pub mod path_cache;
// Beam tracing on the GPU: leaf and kept buffers, fragment kernels, the reference variant.
#[cfg(feature = "beam")]
pub mod beam;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod test_support;
// One creation or teardown of an instance and device at a time, process-wide.
#[cfg(not(target_arch = "wasm32"))]
mod lifecycle;
// The stall reproduction of `scripts/retest.sh`: ignored tests that each create and drop a
// device of their own.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod lifecycle_repro_tests;
// Thread exits the lifecycle turn does not order.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod lifecycle_exit_repro_tests;
pub mod whitted;
// The zoned stones the GPU checks render.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod zoned_cases;
// `shader_validation_tests` is declared in `renderer/mod.rs`, outside this module's `gpu`
// feature gate, because it needs no GPU adapter.

// CPU+GPU hybrid rendering: GPU and every CPU core trace disjoint sample
// ranges of one frame concurrently, merging into one image.
//
// Excluded on wasm32: `std::thread::scope` needs real OS threads, and the
// `webgpu` backend's `wgpu::Device` holds `Rc`-based handles that aren't
// `Send` -- a hard compile error there regardless. `apps/pleochroma-web`
// never calls this module.
#[cfg(not(target_arch = "wasm32"))]
pub mod hybrid;

// Cross-backend merge tests (CPU and GPU over disjoint sample ranges, merged by summed
// buffers and summed counts) -- see the module's own doc comment.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod merge_tests;

// The adapter self-checks of the equivalence harness, run as unit tests.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod self_check_tests;

// Identity pin on `hybrid::cpu_accumulate`; see the module's own doc comment for what it guards.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod pin_tests;

pub(in crate::renderer::gpu) use context::instance_descriptor;
pub use context::{
    GpuAcquireError, GpuContext, MEGAKERNEL_STORAGE_BUFFERS, WAVEFRONT_BOUNCE_TOTAL_BUFFERS,
    WAVEFRONT_STORAGE_BUFFERS,
};
pub use frame::{
    AccumulateOutcome, GpuFrameError, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind,
};
