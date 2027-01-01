//! The gate of the tests that need a GPU adapter: they run with one, skip visibly without one,
//! and fail without one when the owner asks for a GPU round.

/// The workspace-wide switch of a GPU round (`crates/pleochroma` and `apps/pleochroma-cut` use the
/// same one): with `PLEOCHROMA_REQUIRE_GPU=1` a missing adapter fails the test instead of
/// skipping it.
pub const REQUIRE_GPU_VAR: &str = "PLEOCHROMA_REQUIRE_GPU";

/// What a GPU test does about the adapter it found (or did not find).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// An adapter is there: run.
    Run,
    /// No adapter: report the skip and return.
    Skip,
    /// No adapter although the round requires one: fail.
    Fail,
}

/// The decision, from whether an adapter was `found` and whether the round `required` one.
#[must_use]
pub const fn gate(found: bool, required: bool) -> Gate {
    if found {
        Gate::Run
    } else if required {
        Gate::Fail
    } else {
        Gate::Skip
    }
}

/// Returns whether a test has a usable GPU adapter.
///
/// Without one it reports and records the skip, then returns `false`. A required GPU round,
/// selected by [`REQUIRE_GPU_VAR`] set to `1`, fails instead.
///
/// # Panics
///
/// With no adapter while [`REQUIRE_GPU_VAR`] is `1`.
#[must_use]
pub fn require_gpu(found: bool, test: &str) -> bool {
    let required = std::env::var(REQUIRE_GPU_VAR).is_ok_and(|value| value == "1");
    match gate(found, required) {
        Gate::Run => true,
        Gate::Skip => {
            pleochroma_vault::test_designs::report_skip(&format!(
                "{test}: no usable GPU adapter ({REQUIRE_GPU_VAR}=1 makes this fail)"
            ));
            false
        }
        Gate::Fail => panic!("{test}: no usable GPU adapter, and {REQUIRE_GPU_VAR}=1 requires one"),
    }
}
