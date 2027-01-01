//! The pure rule of the PGO training run (`examples/pgo_train`): when the run fails.
//!
//! The example and the integration test `tests/pgo_training_run.rs` both use this module, so a
//! plain `cargo test` runs the rule's test.

/// The process exit code of a training run that skipped `skipped_scenes` scenes.
///
/// Scenes are skipped when the engine refuses them. A skipped scene leaves its path cold in the profile, so any skip fails
/// the run (code 1) and the instrumented build is not used to optimise an untrained path.
#[must_use]
pub const fn exit_code(skipped_scenes: u32) -> i32 {
    if skipped_scenes == 0 { 0 } else { 1 }
}
