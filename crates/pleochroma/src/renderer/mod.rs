pub mod accel;
pub mod adaptive;
/// Per-pixel attribution of the spectral renderer's own samples.
///
/// See the module's own doc comment.
pub mod attribution_map;
pub mod buffers;
/// Wasm-safe, thread-free per-pixel CPU tracer.
///
/// See the module's own doc comment.
pub mod cpu_frame;
pub mod denoise;
pub mod engine;
pub mod frame_denoise;
/// The backend-independent frame-scene bundle.
///
/// See the module's own doc comment.
pub mod frame_scene;
pub mod guide_pass;
pub mod optical_overlay;
/// The attribution map as an overlay layer, in the analytical overlay's palette.
///
/// See the module's own doc comment.
pub mod optical_overlay_spectral;
pub mod path_cache;
/// The rock maps of a pattern stack and the lookup of a stone point to its cell.
///
/// See the module's own doc comment.
pub mod pattern_overlay;
mod scene_admission;
// The one unit-length rule of the frame admission, also asserted where a sky axis is made.
pub(crate) use scene_admission::unit_axis;
// CPU statistics helpers shared by the path-cache tests.
#[cfg(test)]
pub mod test_stats;
#[cfg(test)]
mod thread_audit;
// The turned-stone fixture of the three CPU engines' sky-axis tests.
#[cfg(test)]
mod tilt_fixture;

pub mod tonemap;
pub mod whitted;
// The test fixtures of the GPU self-tests: the z-score statistics, the zoned stones, the pure
// logic of the golden capture tool (scenes, `meta.json`, comparison rule) and the pure parts of
// the equivalence harness's run summary. They need no GPU, so unit tests of every build run
// them, but an application build carries none of them: they exist only in this crate's tests and
// with the feature `gpu-self-test`. `renderer::gpu::{z_stats, zoned_cases}` re-export the z-score
// and zoned-stone modules.
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod golden_capture;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod harness_record;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod harness_summary;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod z_stats;
#[cfg(any(test, feature = "gpu-self-test"))]
pub mod zoned_cases;

pub use pattern_overlay::{PatternLayer, pattern_cell_at, pattern_map_rgba};

// Parses and validates every WGSL shader with `naga`, so a shader error fails `cargo test`
// on any machine. Declared outside the `gpu` gate so plain `cargo test` runs it.
#[cfg(test)]
mod bisect_anchor_tests;
#[cfg(test)]
mod shader_validation_layout_tests;
#[cfg(test)]
mod shader_validation_sorted_tests;
#[cfg(test)]
pub(crate) mod shader_validation_tests;
#[cfg(test)]
mod shader_validation_whitted_tests;

/// CPU-side HDR environment-map loading and importance sampling.
///
/// Always available (no `gpu` feature required); see module docs for the `hdr`
/// feature gating actual file decoding.
pub mod env_map;

#[cfg(feature = "gpu")]
pub mod env_map_gpu;

// GPU compute infrastructure and its mandatory self-tests; see that module's doc comment.
#[cfg(feature = "gpu")]
pub mod gpu;

// Not gated behind `feature = "gpu"`: this decline-and-fall-back wrapper exists in both
// configurations so callers' render loops need no `#[cfg]` of their own.
pub mod gpu_backend;

// The RADV scheduler workaround shared by every GPU-running binary (start-up environment and
// recorded adapter identity). Compiled in every build.
pub mod gpu_driver;
