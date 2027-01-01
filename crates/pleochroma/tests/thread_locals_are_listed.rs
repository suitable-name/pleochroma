//! Every `thread_local!` of this crate is a row of [`ALLOWED`] with its reason.
//!
//! A thread-local that memoizes a per-call value is a defect (a caller on another thread sees
//! another value), so the only thread-locals allowed are counters and switches that no result
//! reads, plus a few resource tables. The source is plain text, so no feature is needed. The
//! scanner lives in `pleochroma-rules`; other crates have their own
//! `thread_locals_are_listed` test, so a crate's tests read only that crate.

use std::path::Path;

use pleochroma_rules::{ThreadLocalRow, assert_thread_locals_listed};

/// The directories scanned, relative to this crate's directory.
const ROOTS: &[&str] = &["src", "tests", "benches", "examples"];

/// Fewest sites the scan must find (the rows of [`ALLOWED`]), so a walker that reads nothing
/// cannot pass.
const MIN_SITES: usize = 36;

/// Fewest files the scan must read: the 1179 `.rs` files below [`ROOTS`] when the floor was set.
const MIN_FILES: usize = 1170;

/// The allowed thread-locals: (path from this crate's directory, static name, reason).
const ALLOWED: &[ThreadLocalRow] = &[
    (
        "tests/zone_kernel_alloc_probe.rs",
        "ARMED",
        "The counting allocator of the probe binary switches on this flag; no result reads it.",
    ),
    (
        "tests/zone_kernel_alloc_probe.rs",
        "COUNT",
        "The counting allocator of the probe binary counts allocations here; no result reads it.",
    ),
    (
        "tests/hdr_alloc_probe.rs",
        "THRESHOLD",
        "The counting allocator of the probe binary sets its size threshold here; no result reads it.",
    ),
    (
        "tests/hdr_alloc_probe.rs",
        "BIG",
        "The counting allocator of the probe binary counts large allocations here; no result reads it.",
    ),
    (
        "src/renderer/env_map/env_map_spectrum.rs",
        "BASIS_BUILDS",
        "A cfg(test) counter of spectral basis evaluations; no result reads it.",
    ),
    (
        "src/renderer/whitted/chain.rs",
        "PRIMARY_INTERSECTIONS",
        "A cfg(test) counter of primary intersections; no result reads it.",
    ),
    (
        "src/renderer/gpu/whitted/env_cache.rs",
        "UPLOADS",
        "A cfg(test) counter of environment uploads; no result reads it.",
    ),
    (
        "src/geometry/stone_metrics/mesh.rs",
        "FACE_RING_CALLS",
        "A cfg(test) counter of face-ring builds; no result reads it.",
    ),
    (
        "src/renderer/path_cache/record.rs",
        "F16_DECODES",
        "A cfg(test) counter of half-float decodes; no result reads it.",
    ),
    (
        "src/optics/inclusions/bragg.rs",
        "KAPPA_EVALUATIONS",
        "A cfg(test) counter of kappa evaluations; no result reads it.",
    ),
    (
        "src/optics/birefringence/biaxial.rs",
        "WAVE_INDEX_SOLVES",
        "A cfg(test) counter of wave-index solves; no result reads it.",
    ),
    (
        "src/optics/raytracer/zoned.rs",
        "KERNEL_BUILDS",
        "A cfg(test) counter of zone kernel builds; no result reads it.",
    ),
    (
        "src/optics/raytracer/uniaxial_fresnel/frame.rs",
        "Q_ROOT_SOLVES",
        "A cfg(test) counter of root solves; no result reads it.",
    ),
    (
        "src/optics/raytracer/uniaxial_fresnel/complex.rs",
        "DIVISIONS",
        "A cfg(test) counter of complex divisions; no result reads it.",
    ),
    (
        "src/optics/raytracer/surface/compensation.rs",
        "PREPARE_CALLS",
        "A cfg(test) counter of compensation preparations; no result reads it.",
    ),
    (
        "src/optics/raytracer/scattering/oriented.rs",
        "NEEDLE_WEIGHT_BUILDS",
        "A cfg(test) counter of needle weight builds; no result reads it.",
    ),
    (
        "src/optics/materials/mod.rs",
        "TABLE_BUILDS",
        "A cfg(test) counter of material table builds; no result reads it.",
    ),
    (
        "src/optics/raytracer/environment/rig.rs",
        "DIRECTION_LIGHTING_BASES",
        "A cfg(test) counter of direction lighting evaluations; no result reads it.",
    ),
    (
        "src/optics/raytracer/environment/nee.rs",
        "KEY_DIR_BUILDS",
        "A cfg(test) counter of key direction builds; no result reads it.",
    ),
    (
        "src/optics/raytracer/environment/studio_lights.rs",
        "STUDIO_LIGHTS_BUILDS",
        "A cfg(test) counter of studio light builds; no result reads it.",
    ),
    (
        "src/renderer/gpu/event_wavefront/diagnostics.rs",
        "COUNTS",
        "A counter pair of the cfg(test) probe module; no result reads it.",
    ),
    (
        "src/renderer/gpu/event_wavefront/diagnostics.rs",
        "MAP_FAILURES",
        "The readback failures the cfg(test) probe module records for tests; no result reads them.",
    ),
    (
        "src/renderer/gpu/event_wavefront/chunk/census.rs",
        "ROWS",
        "The census rows of a cfg(test) module that tests read; no result reads them.",
    ),
    (
        "src/renderer/gpu/event_wavefront/clock.rs",
        "TIMER_CALLBACKS",
        "The wasm32 table that owns the JS timer closures by key; it holds handles, not results.",
    ),
    (
        "src/renderer/gpu/event_wavefront/clock.rs",
        "LOG",
        "The call log of the recording host in the cfg(test) test module; no result reads it.",
    ),
    (
        "src/renderer/gpu/event_wavefront/clock.rs",
        "TABLE",
        "The callback table of the recording host in the cfg(test) test module; no result reads it.",
    ),
    (
        "src/geometry/stone_metrics/concave/tessellation.rs",
        "ICOSPHERE_BUILDS",
        "A cfg(test) counter of icosphere mesh builds; no result reads it.",
    ),
    (
        "src/geometry/tool.rs",
        "PIECE_BUILDS",
        "A cfg(test) counter of tool piece decompositions; no result reads it.",
    ),
    (
        "src/geometry/meet_solver/names.rs",
        "RESOLVERS_BUILT",
        "The meet-resolver-probe feature counts constructions per test thread. No solve reads this count.",
    ),
    (
        "src/geometry/stone_metrics/vertices.rs",
        "FEASIBLE_VERTEX_CALLS",
        "A work counter read through arrangement_walk_count by tests of this and another crate; it feeds no result.",
    ),
    (
        "src/color/metrics/prepared.rs",
        "PREPARES",
        "A cfg(test) counter of stone preparations; no result reads it.",
    ),
    (
        "src/color/metrics/ledger/frame.rs",
        "EXTENT_MEASUREMENTS",
        "A cfg(test) counter of stone extent measurements; no result reads it.",
    ),
    (
        "src/color/metrics/ledger/pose/probe.rs",
        "POSES_ASKED",
        "A cfg(test) counter of the poses asked of the tracer; no result reads it.",
    ),
    (
        "src/render_setup/stone_width.rs",
        "MEASUREMENTS",
        "A cfg(test) counter of model width measurements; no result reads it.",
    ),
    (
        "src/renderer/gpu_backend/limits.rs",
        "MEASURED",
        "A counter of interior extent measurements in a cfg(test) module; no result reads it.",
    ),
    (
        "src/renderer/gpu/pipeline_cache.rs",
        "THREAD_FRESH_COMPILES",
        "Counts the pipelines this thread compiled from source for the warm-up report; an output, never an input.",
    ),
    (
        "src/renderer/gpu/timing.rs",
        "CHUNK",
        "The per-thread phase timing slots of the native timing report; no effect on pixels.",
    ),
    (
        "src/optics/raytracer/refraction/exit_split.rs",
        "TRUNCATED_ENERGY",
        "A debug-assertions diagnostic sum of dropped exit energy; no result reads it.",
    ),
    (
        "src/color/metrics/image_scint.rs",
        "TRACES",
        "A cfg(test) counter of the chain runs of the scintillation sampler; no result reads it.",
    ),
    (
        "src/geometry/stone_metrics/build_probe.rs",
        "WATCH",
        "Counts solid construction and measurement for the selected planes in tests. No geometry result reads it.",
    ),
    (
        "src/geometry/stone_metrics/measure.rs",
        "SCALED_VERTEX_COPIES",
        "A cfg(test) counter of the vertices copied by scaled_vertices; no result reads it.",
    ),
    (
        "src/geometry/meet_solver/work_probe.rs",
        "WORK",
        "The test-only work probe's record of candidate visits and arena bytes during one measured call; no solve reads it.",
    ),
    (
        "src/geometry/meet_solver/solve/context.rs",
        "PREPARATION_WORK",
        "A cfg(test) counter of the preparation work of a solve context; no solve reads it.",
    ),
    (
        "src/optics/chromophore/solver/cost_tests.rs",
        "COST",
        "The cfg(test) evaluation counters of one measured solve; no solve reads them.",
    ),
    (
        "src/optics/chromophore/solver/cost_tests.rs",
        "REFERENCE",
        "The cfg(test) switch that makes the cost test count the reference path; no result reads it.",
    ),
    (
        "src/optics/raytracer/environment/tray_shadow/lookup.rs",
        "SPATIAL_PREPARATIONS",
        "A cfg(test) counter of tray shadow spatial preparations; no result reads it.",
    ),
    (
        "src/optics/raytracer/refraction/boundary_dispatch.rs",
        "INJECTED_FAILURE",
        "A seam of test builds and the field-solve-injection feature that makes one channel's boundary solve fail so tests reach the failure path; production never sets it.",
    ),
    (
        "src/share_out.rs",
        "REFUSAL",
        "A seam of test builds and the refuse-helpers feature that refuses helper threads; production never sets it.",
    ),
    // Each is a cfg(test) counter, a probe of a test
    // binary or the bench-only timing scope, and no result reads any of them.
    (
        "src/color/body_color/work.rs",
        "COUNTS",
        "A cfg(test) counter of body color band sums, exponentials and illuminant tabulations; no result reads it.",
    ),
    (
        "src/optics/raytracer/surface/finishes.rs",
        "FINISH_WORK",
        "A cfg(test) counter of finish resolutions and their scanned entries; no result reads it.",
    ),
    (
        "src/optics/zoning/kernels/flight.rs",
        "FLIGHT_GEOMETRY_PASSES",
        "A cfg(test) counter of segment profile builds; no result reads it.",
    ),
    (
        "src/renderer/gpu/bench_timing.rs",
        "ACTIVE",
        "The host-timing scope of the gpu-bench-telemetry benchmarks (native only, absent from a normal build); it records durations for the benchmark report, an output never read back by a render.",
    ),
    (
        "src/renderer/gpu/event_wavefront/pipelines.rs",
        "RECOMPUTE_ABSORPTION",
        "A cfg(test) probe that makes a test renderer compile the scalar absorption reference; production never sets it.",
    ),
    (
        "src/renderer/gpu/event_wavefront/readback.rs",
        "PAUSE_NEXT_MAP",
        "A cfg(test), non-wasm flag that lets a test pause the next buffer mapping; production never sets it.",
    ),
    (
        "src/renderer/path_cache/build.rs",
        "TREES_TRACED",
        "A cfg(test) counter of trees traced on this thread; no result reads it.",
    ),
    (
        "src/renderer/thread_audit.rs",
        "AUDIT",
        "The audit of a cfg(test) module that records the worker ranges of a threaded image test; no result reads it.",
    ),
    (
        "tests/gpu_host_measurement.rs",
        "MEASURED",
        "The bench fixture counts its measured iterations here; no result reads it.",
    ),
    (
        "tests/gpu_host_measurement.rs",
        "SCRIPT",
        "The bench fixture's scripted step of the measured iterations; it is test input, no render result reads it.",
    ),
    (
        "tests/shader_build_performance.rs",
        "ALLOCATIONS",
        "The counting allocator of the shader build performance test counts allocations here; no result reads it.",
    ),
];

/// A thread-local is allowed only with a row that says why
#[test]
fn every_thread_local_of_this_crate_is_listed_with_its_reason() {
    assert_thread_locals_listed(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        ROOTS,
        ALLOWED,
        MIN_FILES,
        MIN_SITES,
    );
}
