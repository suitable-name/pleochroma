//! The parts of the `pleochroma` examples that an example and a test of the crate both run.
//!
//! An example is its own crate, so a test of `pleochroma` cannot reach its modules. Each part
//! lives here once; the example uses it through this crate, and the test in
//! `crates/pleochroma/tests` runs the same code.

pub mod bench_walk;
pub mod bounce_histogram;
pub mod child_process;
pub mod ew_kernel_report;
pub mod gallery_partitions;
pub mod meet_oracle_db;
pub mod meet_solver_db;
pub mod pgo_scale_rules;
pub mod pgo_training_run;
pub mod simd_bench_rays;
