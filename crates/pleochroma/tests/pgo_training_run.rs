//! The exit rule of the PGO training run (`examples/pgo_train`), used from the example's support
//! crate so a plain `cargo test` runs it.

use pleochroma_example_support::pgo_training_run::exit_code;

/// A run that skipped no scene succeeds; one that skipped any scene fails.
#[test]
fn a_training_run_with_a_refused_scene_fails() {
    assert_eq!(exit_code(0), 0);
    assert_eq!(exit_code(1), 1);
    assert_eq!(exit_code(9), 1);
    assert_eq!(exit_code(u32::MAX), 1);
}
