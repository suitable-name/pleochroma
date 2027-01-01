//! The `gpu_equivalence_harness` dispatches every `pub fn run_*` of `environment_check`.

use std::{fs, path::Path};

/// The names of the `pub fn run_*` items in every file under `dir`.
fn run_functions(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).expect("the environment_check directory exists") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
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
    names.sort();
    names
}

/// The text of every file of the harness.
fn harness_text(dir: &Path) -> String {
    let mut all = String::new();
    for entry in fs::read_dir(dir).expect("the harness directory exists") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            all.push_str(&fs::read_to_string(&path).expect("a source file is UTF-8"));
        }
    }
    all
}

/// `run_hdr_env_radiance` had no caller, so an error in the WGSL `direction_to_uv` or the
/// bilinear lookup showed only in the Y-only HDR images. Every environment check must be called
/// from the harness as `environment_check::run_*(`. That the groups reach these calls is shown by
/// the recording tests of the harness (`checks/tests.rs`); this scan finds a check that the
/// harness does not name at all.
#[test]
fn the_harness_calls_every_environment_check_including_the_hdr_lookup() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let functions = run_functions(&root.join("src/renderer/gpu/environment_check"));
    assert!(
        functions.contains(&"run_hdr_env_radiance".to_owned()),
        "the scan must find the HDR lookup check, found {functions:?}"
    );
    assert!(
        functions.len() >= 7,
        "the scan found too few: {functions:?}"
    );
    let harness = harness_text(&root.join("examples/gpu_equivalence_harness"));
    let missing: Vec<&String> = functions
        .iter()
        .filter(|name| !harness.contains(&format!("environment_check::{name}(")))
        .collect();
    assert!(
        missing.is_empty(),
        "the harness never runs these environment checks: {missing:?}"
    );
}
