//! The pure logic of the GPU golden capture tool (`examples/gpu_golden_capture/`).
//!
//! The example drives a GPU renderer and writes or compares captures. What decides whether two
//! captures compare, and how, needs no GPU and lives here so the normal `cargo test` runs its
//! tests:
//!
//! - [`scenes`]: the fixed list of 13 capture scenes.
//! - [`meta`]: reading a capture's `meta.json` and the cross-capture sanity checks.
//! - [`compare`]: the three-tier golden rule over two sum buffers (`compare_buffers`).
//! - [`compare_dirs`]: the comparison of two capture directories, scene by scene.
//! - [`json`]: the strict JSON reader behind [`meta`].
//! - [`observed`]: the check of the dispatches a capture observed against what it asked for.

pub mod compare;
pub mod compare_dirs;
pub mod json;
pub mod meta;
#[cfg(test)]
mod meta_decode_tests;
pub mod observed;
pub mod scenes;
