//! `pleochroma-update` has no `thread_local!`; a new one needs a row of [`ALLOWED`] with its
//! reason.
//!
//! A thread-local that memoizes a per-call value is a defect (a caller on another thread sees
//! another value), so the only thread-locals allowed are counters and switches that no result
//! reads. The scanner lives in `pleochroma-rules`; this test reads only this crate.

use std::path::Path;

use pleochroma_rules::{ThreadLocalRow, assert_thread_locals_listed};

/// The directories scanned, relative to this crate's directory.
const ROOTS: &[&str] = &["src", "tests"];

/// The crate has no thread-local, so the floor on sites is zero; the file floor keeps a walker
/// that reads nothing from passing.
const MIN_SITES: usize = 0;

/// Fewest files the scan must read: the `.rs` files below [`ROOTS`] when the floor was set.
const MIN_FILES: usize = 6;

/// The allowed thread-locals: (path from this crate's directory, static name, reason).
const ALLOWED: &[ThreadLocalRow] = &[];

/// a thread-local is allowed only with a row that says why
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
