//! Every `thread_local!` of `pleochroma-formats` is a row of [`ALLOWED`] with its reason.
//!
//! A thread-local that memoizes a per-call value is a defect (a caller on another thread sees
//! another value), so the only thread-locals allowed are counters and switches that no result
//! reads. The scanner lives in `pleochroma-rules`; this test reads only this crate.

use std::path::Path;

use pleochroma_rules::{ThreadLocalRow, assert_thread_locals_listed};

/// The directories scanned, relative to this crate's directory.
const ROOTS: &[&str] = &["src", "tests"];

/// Fewest sites the scan must find (the rows of [`ALLOWED`]), so a walker that reads nothing
/// cannot pass.
const MIN_SITES: usize = 1;

/// Fewest files the scan must read: the `.rs` files below [`ROOTS`] when the floor was set.
const MIN_FILES: usize = 87;

/// The allowed thread-locals: (path from this crate's directory, static name, reason).
const ALLOWED: &[ThreadLocalRow] = &[(
    "src/native/observe.rs",
    "WORK",
    "A cfg(test) log of the codec and digest work on this thread; no result reads it.",
)];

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
