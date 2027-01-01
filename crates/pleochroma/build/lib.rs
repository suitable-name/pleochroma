//! The build support of the `pleochroma` crate, shared by its build script and its tests.
//!
//! `build.rs` assembles the generated WGSL units, walks the crate's files for the source hash and
//! reads the lock file for the identity of `glam`. The same code is a library so that the unit tests
//! of `pleochroma` and its integration tests use it by its public API instead of compiling the
//! files a second time.

pub mod bisect;
pub mod cie_tables;
pub mod echo;
pub mod lock_file;
pub mod private_spectra;
pub mod shader_emit;
pub mod shader_inputs;
pub mod shader_output;
pub mod source_files;
pub mod source_hash;
pub mod zoning;
