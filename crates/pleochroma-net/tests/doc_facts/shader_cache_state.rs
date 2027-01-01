//! The worker's shader warm-up ends `Stopped` when a helper device built steps the render
//! device then declined to load, so the doc of `ShaderCacheState::Stopped` must say so.

use super::doc_before;

const SNAPSHOT: &str = include_str!("../../src/admin/status/snapshot.rs");

/// The doc of `ShaderCacheState::Stopped` covers both ways to end there: a cancel before every
/// step finished, and a finish with steps the render device did not load. Fails when either
/// half of the sentence is dropped from the doc.
#[test]
fn the_stopped_state_doc_names_a_cancel_and_steps_the_render_device_did_not_load() {
    // `CoordinatorState` has a `Stopped,` variant above this enum in the same file, so the
    // search starts at the enum itself.
    let (_, from_enum) = SNAPSHOT
        .split_once("pub enum ShaderCacheState")
        .expect("the shader cache state enum");
    let doc = doc_before(from_enum, "Stopped,").join(" ");
    assert!(
        doc.contains("Cancelled (the coordinator is stopping) before every step finished"),
        "{doc}"
    );
    assert!(
        doc.contains("finished with steps the render device did not load"),
        "{doc}"
    );
}
