//! Source facts about this app's own files:
//! the worker's match on the GPU error of the Ray-Traced engine, and the `wgpu` line of the
//! manifest. Only files of this app are read.

use std::path::PathBuf;

/// The text of a file of this app, with CRLF folded to LF.
fn own(path: &str) -> String {
    let full = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("reading {}: {e}", full.display()))
        .replace("\r\n", "\n")
}

/// The browser worker's match on `WhittedGpuError` has an
/// arm for the invalid-values cause that posts an error (not a lost device), uses the one message
/// helper, and keeps a fallback arm for a later cause, since the enum is `#[non_exhaustive]`.
#[test]
fn the_worker_handles_every_whitted_gpu_error() {
    let ray = own("src/entry/ray.rs");
    let nonfinite = ray
        .find("Err(error @ WhittedGpuError::NonFinite(_)) => {")
        .expect("an arm for the invalid-values cause");
    let arm = &ray[nonfinite..];
    let arm = &arm[..arm.find("dropped(pass);").expect("the arm drops the pass")];
    assert!(arm.contains("FromWorker::Error"));
    assert!(arm.contains("error.pass_message()"));
    assert!(!arm.contains("GpuLost"));
    assert!(
        ray.contains("Err(other) => {"),
        "a catch-all arm for a later cause"
    );
}

/// The fragile Send feature needs wgpu's `std`: without it wgpu-sync's mutex
/// is a `Cell<bool>` and wgpu's own Send + Sync assertions fail to compile on wasm32.
#[test]
fn the_fragile_wgpu_line_has_std() {
    let manifest = own("Cargo.toml");
    let fragile: Vec<&str> = manifest
        .lines()
        .filter(|line| {
            line.starts_with("wgpu =") && line.contains("\"fragile-send-sync-non-atomic-wasm\"")
        })
        .collect();
    assert!(!fragile.is_empty(), "Cargo.toml has a fragile wgpu line");
    for line in fragile {
        assert!(line.contains("\"std\""), "{line} lacks \"std\"");
    }
}

/// In `report_pass` the only arm that marks the device lost is guarded by
/// `is_device_failure()`, so a declined request (a validation or out-of-memory error) falls into
/// the arm that refuses only this pass and drops its chunk.
#[test]
fn only_a_device_failure_marks_the_worker_device_lost() {
    let trace = own("src/entry/trace.rs");
    let start = trace
        .find("fn report_pass(")
        .expect("trace.rs has report_pass");
    let body = &trace[start..];
    let body = &body[..body.find("\n}\n").expect("report_pass ends")];
    assert_eq!(body.matches("DEVICE_LOST.with").count(), 1, "{body}");
    let lost_arm = body
        .find("Err(error) if error.is_device_failure() => {")
        .expect("the lost arm is guarded by is_device_failure()");
    assert!(body[lost_arm..].contains("DEVICE_LOST.with"));
    let refused = &body[body.find("Err(error) => {").expect("the refusal arm")..];
    assert!(refused.contains("FromWorker::Error"));
    assert!(refused.contains("post_dropped(pass)"));
    assert!(!refused.contains("DEVICE_LOST"));
}
