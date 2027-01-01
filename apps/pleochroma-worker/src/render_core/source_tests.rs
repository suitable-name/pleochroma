//! Rules about the shape and the docs of the render core's sources that no behaviour test sees.

use crate::test_support::source::prose;
use std::{fs, path::Path};

/// The text of a file up to its inline test module.
fn production(source: &str) -> &str {
    source.split("\nmod tests {").next().unwrap_or(source)
}

/// Every `.rs` file below `src/`, as (path below `src/` with `/`, text).
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).expect("a readable source folder") {
            let entry = entry.expect("a readable folder entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}/"), out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = fs::read_to_string(&path).expect("a readable source file");
                out.push((format!("{prefix}{name}"), text));
            }
        }
    }
    let mut out = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        "",
        &mut out,
    );
    out.sort();
    out
}

/// The files of production code that hold `needle` before their inline test module. Test
/// folders, test files and the test support are left out.
fn production_files_with(needle: &str) -> Vec<String> {
    let files = sources();
    assert!(
        files.len() > 100,
        "the walk found only {} files",
        files.len()
    );
    files
        .into_iter()
        .filter(|(path, _)| {
            !path.contains("tests/")
                && !path.starts_with("test_support/")
                && !path.ends_with("tests.rs")
        })
        .filter(|(_, text)| production(text).contains(needle))
        .map(|(path, _)| path)
        .collect()
}

/// The helper that only tests call lives in the test
/// module of the split, not in a production file.
#[test]
fn the_test_only_split_helper_lives_in_the_test_module() {
    assert!(!include_str!("hybrid.rs").contains("fn hybrid_trace("));
    assert!(!include_str!("hybrid/split.rs").contains("fn hybrid_trace("));
    assert!(include_str!("hybrid/tests.rs").contains("fn hybrid_trace("));
}

/// The permit pool and the tests have files of their own, and `mod.rs` stays
/// within the line limit.
#[test]
fn the_permit_pool_and_the_tests_have_files_of_their_own() {
    let root = include_str!("mod.rs");
    assert!(include_str!("permits.rs").contains("struct ThreadPermits"));
    assert!(
        !root.contains("struct ThreadPermits"),
        "the pool moved back"
    );
    assert!(root.contains("\nmod tests;") && !root.contains("mod tests {"));
    assert!(
        root.lines().count() <= 800,
        "{} lines",
        root.lines().count()
    );
}

/// The two whole-frame entries only tests and examples call are declared in
/// the test support.
#[test]
fn the_whole_frame_entries_are_declared_in_the_test_support() {
    let root = include_str!("mod.rs");
    let support = include_str!("../test_support/trace.rs");
    assert!(!root.contains("fn trace_samples(") && !root.contains("fn trace_samples_with_gpu("));
    assert!(support.contains("pub fn trace_samples("));
    assert!(support.contains("pub fn trace_samples_with_gpu("));
}

/// One production function builds a camera from a scene's pose and one
/// builds the GPU request.
#[test]
fn production_code_builds_the_camera_and_the_gpu_request_in_one_place_each() {
    assert_eq!(
        production_files_with("Camera::new("),
        ["render_core/mod.rs"]
    );
    assert_eq!(
        production_files_with("GpuSceneRef {"),
        ["render_core/prepared.rs"]
    );
}

/// `join` and `serve` probe with the same scene; the serve function only
/// hands it on.
#[test]
fn join_and_serve_probe_with_one_scene() {
    assert_eq!(
        production_files_with("fn probe_scene("),
        ["render_core/hybrid/startup.rs", "serve/worker_side.rs"]
    );
    let shared = "crate::render_core::hybrid::probe_scene()";
    assert!(include_str!("../serve/worker_side.rs").contains(shared));
    assert!(include_str!("../join/mod.rs").contains(shared));
}

/// The render tests take their fixtures from the test support and size their
/// sub-batches with the production ramp.
#[test]
fn the_render_tests_keep_no_copy_of_a_fixture_or_of_the_sizing() {
    let copies = [
        concat!("fn adaptive_next_batch", "_size("),
        concat!("fn si", "lk("),
    ];
    for (path, text) in sources() {
        for copy in copies {
            assert!(!text.contains(copy), "{path} holds {copy}");
        }
    }
    let measure = include_str!("hybrid/tests/measure.rs");
    assert!(measure.contains("ramp.next(") && measure.contains("ramp.record("));
}

/// The resolution bucket is the floor of the logarithm, and its doc says so.
#[test]
fn the_resolution_bucket_doc_describes_the_floor() {
    let gpu = pleochroma::renderer::gpu_backend::GpuBackend::disabled();
    let scene = crate::test_support::scene(100, 100);
    let key = super::hybrid::job_key(&gpu, &scene, 1, crate::cli::ComputeMode::Hybrid);
    let doc = prose(include_str!("hybrid.rs"));
    assert!(
        format!("{key:?}").contains("resolution_bucket: 13,"),
        "{key:?}"
    );
    assert!(doc.contains("the floor of its base-2 logarithm"));
    assert!(!doc.contains("enclosing power of two"));
}

/// The live cache's module doc promises no sticky assignment of tiles.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_live_cache_doc_claims_no_sticky_assignment() {
    let doc = prose(include_str!("live_cache.rs"));
    assert!(doc.contains("which tiles a worker gets next is not fixed"));
    assert!(!doc.contains("assignment is sticky"));
}

/// The `# Panics` docs name the HDR map no request resolved, and that is the
/// panic a caller gets.
#[test]
#[should_panic(expected = "was not resolved before tracing")]
fn the_panics_docs_name_the_unresolved_hdr_map() {
    let doc = prose(include_str!("../test_support/trace.rs"));
    let named = "names an HDR map that no request resolved first";
    assert_eq!(doc.matches(named).count(), 2, "{doc}");
    let scene = crate::test_support::hdr_scene(b"never registered: panics docs", (4, 2), (8, 8));
    let _ = super::trace_samples(&scene, 0, 1, 1);
}
