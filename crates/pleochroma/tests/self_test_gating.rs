//! The GPU self-test code is compiled only with the `gpu-self-test` feature: an application that turns on `gpu` carries none of the check modules, the
//! equivalence checks or their scaffolding.

mod self_test_gating_support;

use self_test_gating_support::{
    features::required_features,
    inventory::{TEST_ONLY_MODULES, check_modules, frame_exports, load_tree},
};
use std::{fs, path::Path};

const GATE: &str = "#[cfg(any(test, feature = \"gpu-self-test\"))]";

fn read(relative: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative))
        .expect("a source file is UTF-8")
}

/// The name of the module a `mod x;` line declares.
fn declared_module(line: &str) -> Option<&str> {
    let rest = line
        .trim()
        .strip_prefix("pub(crate) ")
        .unwrap_or_else(|| line.trim());
    let rest = rest.strip_prefix("pub ").unwrap_or(rest);
    rest.strip_prefix("mod ")?.strip_suffix(';')
}

/// Every `*_check` module (`transport_check` included) and `ulp` under
/// `renderer::gpu`, found on disk, is declared once behind the self-test gate (the test-only
/// probes behind a test-only gate, privately). (`z_stats` and `zoned_cases` are declared in
/// `renderer` behind the same gate; see
/// `the_test_fixture_modules_of_renderer_sit_behind_the_self_test_gate`.)
#[test]
fn every_gpu_check_module_sits_behind_the_self_test_gate() {
    let found = check_modules(&load_tree()).unwrap_or_else(|problems| panic!("{problems:#?}"));
    for expected in TEST_ONLY_MODULES.into_iter().chain([
        "renderer::gpu::transport_check",
        "renderer::gpu::tool_check",
        "renderer::gpu::ulp",
    ]) {
        assert!(
            found.iter().any(|module| module == expected),
            "the walk must find `{expected}`, found {found:?}"
        );
    }
}

/// Every public `run_*` check of `renderer::gpu::frame`, in whatever file, every public
/// re-export of one and `encode_and_dispatch_with_tables` are behind the gate.
#[test]
fn the_frame_equivalence_checks_and_their_dispatch_helper_sit_behind_the_gate() {
    let found = frame_exports(&load_tree()).unwrap_or_else(|problems| panic!("{problems:#?}"));
    for expected in [
        "run_chunk_equivalence",
        "run_pipeline_equivalence",
        "run_gated_loop_equivalence",
    ] {
        assert!(
            found.iter().any(|entry| entry.ends_with(expected)),
            "the walk must find `{expected}`, found {found:?}"
        );
    }
}

/// The names of the `pub fn run_*` items in every file under `dir`, nested folders included.
fn run_functions(dir: &Path, names: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("the directory exists") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            run_functions(&path, names);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = fs::read_to_string(&path).expect("a source file is UTF-8");
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("pub fn run_") {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    names.push(format!("run_{name}"));
                }
            }
        }
    }
}

/// Every `pub fn run_*` case bank of `transport_check` has its `#[test]` line in the
/// `bank_tests!` table of `transport_check/mod.rs`, so `cargo test` runs it.
#[test]
fn every_transport_check_bank_has_a_cargo_test() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/gpu/transport_check");
    let mut banks = Vec::new();
    run_functions(&root, &mut banks);
    assert!(
        banks.len() >= 40 && banks.contains(&"run_bragg".to_owned()),
        "the scan must find the banks, found {banks:?}"
    );
    let table = read("src/renderer/gpu/transport_check/mod.rs");
    for bank in &banks {
        assert!(
            table.contains(&format!("=> super::{bank},")),
            "`{bank}` has no line in the `bank_tests!` table of transport_check/mod.rs"
        );
    }
}

/// Every `.rs` file under `dir` as `(path relative to the crate, text)`, nested folders included.
fn rust_sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).expect("the directory exists") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = fs::read_to_string(&path).expect("a source file is UTF-8");
            let relative = path
                .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((relative, text));
        }
    }
}

/// A self-test reads a GPU buffer back through `GpuContext::checked_readback`, which fails
/// on a failure the context recorded; the unchecked `compute::readback` is called from
/// `renderer/gpu/context.rs` only and is visible inside `renderer::gpu` only.
#[test]
fn every_gpu_readback_goes_through_the_failure_check() {
    let mut files = Vec::new();
    rust_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 300, "the scan found {} files", files.len());
    let mut offenders = Vec::new();
    let mut checked_files = 0;
    for (path, text) in &files {
        if text.contains("checked_readback(") {
            checked_files += 1;
        }
        let raw = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .any(|line| line.contains("compute::readback"));
        // The destroyed-device test of the submission module calls the raw readback to pin its
        // error value.
        let allowed = path == "src/renderer/gpu/context.rs"
            || path == "src/renderer/gpu/compute/submission.rs";
        if raw && !allowed {
            offenders.push(path.clone());
        }
    }
    assert!(
        offenders.is_empty(),
        "these files call the unchecked `compute::readback`: {offenders:?}"
    );
    assert!(
        checked_files > 20,
        "only {checked_files} files call `checked_readback(`"
    );
    let compute = read("src/renderer/gpu/compute.rs");
    assert!(compute.contains("pub(in crate::renderer::gpu) fn readback<"));
    assert!(!compute.contains("pub fn readback<"));
    // No panicking twin of a self-test helper: the helpers return their failure.
    for name in [
        "try_readback",
        "try_dispatch_and_wait",
        "try_checked_readback",
    ] {
        assert!(!compute.contains(name), "compute.rs still has `{name}`");
    }
    assert!(!read("src/renderer/gpu/context.rs").contains("try_checked_readback"));
    assert!(compute.contains("-> Result<(), ComputeWaitError>"));
    assert!(!compute.contains("the self-test dispatch failed"));
}

/// The attribute lines (`#[..]`) directly above line `index`, comments skipped.
fn attributes_above<'a>(lines: &[&'a str], index: usize) -> Vec<&'a str> {
    let mut found = Vec::new();
    for line in lines[..index].iter().rev().map(|line| line.trim()) {
        if line.starts_with("//") {
            continue;
        }
        if line.starts_with("#[") {
            found.push(line);
        } else {
            break;
        }
    }
    found
}

/// The test fixtures of `renderer` (the z-score statistics, the zoned stones, the golden
/// capture logic and the harness summary) are compiled only in tests and with `gpu-self-test`,
/// and every other `pub mod` of `renderer/mod.rs` that carries no `cfg` attribute is one of the
/// listed production modules, so a new fixture module cannot join them ungated.
#[test]
fn the_test_fixture_modules_of_renderer_sit_behind_the_self_test_gate() {
    const UNGATED: [&str; 19] = [
        "accel",
        "adaptive",
        "attribution_map",
        "buffers",
        "cpu_frame",
        "denoise",
        "engine",
        "env_map",
        "frame_denoise",
        "frame_scene",
        "gpu_backend",
        "gpu_driver",
        "guide_pass",
        "optical_overlay",
        "optical_overlay_spectral",
        "path_cache",
        "pattern_overlay",
        "tonemap",
        "whitted",
    ];
    let text = read("src/renderer/mod.rs");
    let lines: Vec<&str> = text.lines().collect();
    let mut ungated = Vec::new();
    let mut fixtures = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(name) = declared_module(line) else {
            continue;
        };
        if !line.trim_start().starts_with("pub mod ") {
            continue;
        }
        let attributes = attributes_above(&lines, index);
        if [
            "z_stats",
            "zoned_cases",
            "golden_capture",
            "harness_summary",
        ]
        .contains(&name)
        {
            assert!(
                attributes.contains(&GATE),
                "`{name}` in renderer/mod.rs must carry {GATE}, found {attributes:?}"
            );
            fixtures.push(name);
        } else if !attributes
            .iter()
            .any(|attribute| attribute.starts_with("#[cfg("))
        {
            ungated.push(name);
        }
    }
    assert_eq!(fixtures.len(), 4, "found {fixtures:?}");
    let mut expected = UNGATED.to_vec();
    expected.sort_unstable();
    ungated.sort_unstable();
    assert_eq!(
        ungated, expected,
        "the production modules of renderer/mod.rs changed: gate the new module or list it"
    );
    assert!(
        !Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/renderer/training_run.rs")
            .exists(),
        "the training run rule lives in pleochroma-example-support, used by examples/pgo_train"
    );
    assert_eq!(
        pleochroma_example_support::pgo_training_run::exit_code(0),
        0
    );
    assert_eq!(
        pleochroma_example_support::pgo_training_run::exit_code(1),
        1
    );
}

/// `renderer::gpu::hybrid` is the CPU mirror of `accumulate` only: the GPU+CPU hybrid
/// render, its split calibration and its scratch type no production code calls are gone, and
/// the PGO GPU stage trains `accumulate`.
#[test]
fn the_hybrid_module_is_the_cpu_mirror_only() {
    let hybrid = read("src/renderer/gpu/hybrid.rs");
    for gone in [
        "render_hybrid",
        "HybridSplit",
        "HybridScratch",
        "HybridStats",
        "floor_to_u32",
        "run_halves",
        "samples_per_sec",
        "AtomicBool",
    ] {
        assert!(!hybrid.contains(gone), "hybrid.rs still holds `{gone}`");
    }
    assert!(hybrid.contains("pub fn cpu_accumulate("));
    let stages = read("examples/pgo_train/stages.rs");
    assert!(stages.contains(".accumulate(&scene, 0, total_spp, &mut accum)"));
    assert!(!stages.contains("render_hybrid"));
    let benches = read("benches/gpu_host/main.rs");
    assert!(!benches.contains("render_hybrid") && !benches.contains("HybridSplit"));
}

/// Whether an attribute line removes the item on wasm32.
fn removes_on_wasm(attribute: &str) -> bool {
    attribute.contains("not(target_arch = \"wasm32\")")
}

/// The name of the function a line declares, `None` for any other line.
fn declared_function(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub(") {
        rest = after.split_once(')')?.1.trim_start();
    } else if let Some(after) = rest.strip_prefix("pub ") {
        rest = after;
    }
    for prefix in ["const ", "async ", "unsafe "] {
        rest = rest.strip_prefix(prefix).unwrap_or(rest);
    }
    let after = rest.strip_prefix("fn ")?;
    let end = after.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&after[..end])
}

/// Every declaration of `module_gated` (`(file, declaring file, declaration)`) carries an
/// attribute that removes the module on wasm32.
fn assert_module_declarations_gated(module_gated: &[(&str, &str, &str)]) {
    for &(_, declaring, declaration) in module_gated {
        let text = read(declaring);
        let lines: Vec<&str> = text.lines().collect();
        let index = lines
            .iter()
            .position(|line| line.trim() == declaration)
            .unwrap_or_else(|| panic!("{declaring} has no `{declaration}`"));
        assert!(
            attributes_above(&lines, index)
                .into_iter()
                .any(removes_on_wasm),
            "`{declaration}` in {declaring} stays on wasm32"
        );
    }
}

/// The compute files define each blocking helper behind the wasm32-removing attribute, with no
/// wasm32 body and no `Unsupported` error.
fn assert_helper_definitions_gated(helpers: &[&str]) {
    for definitions in [
        "src/renderer/gpu/compute/pipelined.rs",
        "src/renderer/gpu/compute/submission.rs",
    ] {
        let text = read(definitions);
        assert!(
            !text.contains("ComputeWaitError::Unsupported"),
            "{definitions}"
        );
        assert!(
            !text
                .lines()
                .any(|line| line.trim() == "#[cfg(target_arch = \"wasm32\")]"),
            "{definitions} holds a wasm32 body"
        );
        let lines: Vec<&str> = text.lines().collect();
        let mut seen = 0;
        for (index, line) in lines.iter().enumerate() {
            if declared_function(line).is_some_and(|name| helpers.contains(&name)) {
                seen += 1;
                assert!(
                    attributes_above(&lines, index)
                        .into_iter()
                        .any(removes_on_wasm),
                    "{definitions}: `{}` stays on wasm32",
                    line.trim()
                );
            }
        }
        assert!(seen >= 1, "{definitions} defines no blocking helper");
    }
}

/// The blocking GPU waits do not exist on wasm32. The five helpers sit behind
/// `not(target_arch = "wasm32")` with no wasm32 stub and no `Unsupported` error, and every call
/// of one in non-test code sits in a function behind the same attribute or in a module whose
/// declaration carries it.
#[test]
fn the_blocking_gpu_waits_do_not_exist_on_wasm32() {
    const HELPERS: [&str; 5] = [
        "wait_for_submission",
        "finish_map_read",
        "finish_map_read_within",
        "finish_map_read_into",
        "finish_map_read_into_within",
    ];
    // Files that hold blocking waits throughout, with the declaration that removes each.
    const MODULE_GATED: [(&str, &str, &str); 4] = [
        (
            "src/renderer/gpu/frame/dispatch_wavefront.rs",
            "src/renderer/gpu/frame/mod.rs",
            "mod dispatch_wavefront;",
        ),
        (
            "src/renderer/gpu/frame/live/chunks.rs",
            "src/renderer/gpu/frame/live.rs",
            "mod chunks;",
        ),
        (
            "src/renderer/gpu/whitted/native_dispatch.rs",
            "src/renderer/gpu/whitted/mod.rs",
            "mod native_dispatch;",
        ),
        (
            "src/renderer/gpu/frame/cached_pass/submit.rs",
            "src/renderer/gpu/frame/mod.rs",
            "mod cached_pass;",
        ),
    ];
    assert_module_declarations_gated(&MODULE_GATED);
    assert_helper_definitions_gated(&HELPERS);
    let compute = read("src/renderer/gpu/compute.rs");
    assert!(
        !compute.contains("Unsupported"),
        "compute.rs names `Unsupported`"
    );

    let mut files = Vec::new();
    rust_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/gpu"),
        &mut files,
    );
    let mut offenders = Vec::new();
    let mut calls = 0;
    for (path, text) in &files {
        if path.contains("/compute/") || path.ends_with("/compute.rs") {
            continue;
        }
        // A file whose `mod` line is gated is gone on wasm32 as a whole: its calls count toward
        // the scan's floor and none of them is an offender.
        let module_gated = MODULE_GATED.iter().any(|(file, _, _)| path == file);
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test") {
                break;
            }
            let code = line.trim_start();
            if code.starts_with("//") || code.starts_with("use ") {
                continue;
            }
            let calls_helper = HELPERS.iter().any(|name| {
                code.contains(&format!("{name}::<")) || code.contains(&format!("{name}("))
            }) && declared_function(line).is_none();
            if !calls_helper {
                continue;
            }
            calls += 1;
            let enclosing = (0..index)
                .rev()
                .find(|&at| declared_function(lines[at]).is_some());
            let gated = module_gated
                || enclosing.is_some_and(|at| {
                    attributes_above(&lines, at)
                        .into_iter()
                        .any(removes_on_wasm)
                });
            if !gated {
                offenders.push(format!("{path}:{}", index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "blocking waits outside a wasm32-gated function: {offenders:?}"
    );
    assert!(calls >= 5, "the scan found only {calls} call sites");
}

/// Whether `code` calls the function `name`: `name(` or `name::<`, not preceded by an identifier
/// character (so `my_run_x(` is not a call of `run_x`) and not a definition (`fn name(`).
fn calls_function(code: &str, name: &str) -> bool {
    ["(", "::<"].iter().any(|tail| {
        let needle = format!("{name}{tail}");
        code.match_indices(&needle).any(|(at, _)| {
            let before = code[..at].chars().next_back();
            let boundary = !before.is_some_and(|c| c.is_alphanumeric() || c == '_');
            boundary && !code[..at].trim_end().ends_with("fn")
        })
    })
}

/// Every `run_*` runner the `estimator_check` module exports is called by a row of the
/// equivalence harness, so no anchor exists only as a unit test of the library. A call is a call
/// of that name, not a longer name that contains it.
#[test]
fn every_estimator_check_runner_has_a_harness_row() {
    let module = read("src/renderer/gpu/estimator_check/mod.rs");
    let mut runners = Vec::new();
    for statement in module
        .split(';')
        .filter(|s| s.trim_start().starts_with("pub use "))
    {
        for word in statement.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if word.starts_with("run_") && !runners.contains(&word) {
                runners.push(word);
            }
        }
    }
    assert!(
        runners.len() >= 40 && runners.contains(&"run_furnace"),
        "the scan must find the runners, found {runners:?}"
    );
    let mut harness = Vec::new();
    rust_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/gpu_equivalence_harness"),
        &mut harness,
    );
    let code: String = harness
        .iter()
        .flat_map(|(_, text)| text.lines())
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let missing: Vec<&&str> = runners
        .iter()
        .filter(|runner| !calls_function(&code, runner))
        .collect();
    assert!(missing.is_empty(), "no harness row calls {missing:?}");
    assert!(code.contains("passed_same_estimator()"));
}

/// The polyhedron check runs the megakernel's own `intersect_ray` through the tool probe;
/// no standalone `intersect_polyhedron.wgsl` is left to stand in for it.
#[test]
fn the_polyhedron_check_runs_the_megakernel_probe() {
    let check = read("src/renderer/gpu/polyhedron_check.rs");
    assert!(
        check.contains("ToolProbe::new("),
        "the check must use ToolProbe"
    );
    assert!(!check.contains("create_compute_pipeline"));
    assert!(!check.contains("SHADER_SRC"));
    let shader = "shaders/intersect_polyhedron.wgsl";
    for file in [
        "src/renderer/shader_validation_tests.rs",
        "src/renderer/shader_validation_tests/copies.rs",
        "src/renderer/gpu/polyhedron_check.rs",
    ] {
        assert!(!read(file).contains(shader), "{file} names {shader}");
    }
    assert!(
        !Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/renderer")
            .join(shader)
            .exists(),
        "{shader} is deleted"
    );
}

/// The harness example requires exactly `gpu` and `gpu-self-test`, and the
/// feature itself exists.
#[test]
fn the_harness_example_requires_the_self_test_feature() {
    let text = read("Cargo.toml");
    let manifest: toml::Value = toml::from_str(&text).expect("Cargo.toml is valid TOML");
    assert!(
        manifest
            .get("features")
            .and_then(|features| features.get("gpu-self-test"))
            .is_some_and(toml::Value::is_array),
        "Cargo.toml must define the `gpu-self-test` feature"
    );
    required_features(&text, "gpu_equivalence_harness", &["gpu", "gpu-self-test"])
        .unwrap_or_else(|problem| panic!("{problem}"));
}
