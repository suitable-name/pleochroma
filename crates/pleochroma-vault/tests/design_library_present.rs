//! The counterpart of the skip rule of `pleochroma_vault::test_designs`: tests that read the
//! design library skip themselves when it is missing, and a skip line in the log of a passing
//! run is easy to miss. This one test fails instead, so a missing library is seen in every
//! plain run.
//!
//! Needs the `test-designs` feature, which every test build of the workspace turns on through
//! the dev-dependencies of its other crates.
#![cfg(feature = "test-designs")]

use pleochroma_vault::test_designs::check_library;

/// The design library is found, or the machine declared with `PLEOCHROMA_NO_TEST_LIBRARY=1`
/// that it has none on purpose. The failure message says how to point at the library.
#[test]
fn design_library_is_present() {
    if let Err(message) = check_library() {
        panic!("{message}");
    }
}
