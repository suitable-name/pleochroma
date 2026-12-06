//! The adapter self-checks of `examples/gpu_equivalence_harness`, run as unit tests.
//!
//! Each test acquires the context through [`context_or_skip`] (it skips without an adapter, and
//! fails under `PLEOCHROMA_REQUIRE_GPU=1`) and asserts the pass rule the harness prints.

use super::{
    camera_check, determinism_check, furnace_check, layout_check, polyhedron_check, rng_check,
    test_support::context_or_skip,
};

#[test]
fn the_gem_material_layout_echoes_byte_for_byte() {
    let Some(ctx) = context_or_skip("the_gem_material_layout_echoes_byte_for_byte") else {
        return;
    };
    let result = layout_check::run(&ctx);
    assert!(!result.output_bytes.is_empty(), "nothing was compared");
    assert!(
        result.passed(),
        "{} byte(s) mismatched: {:?}",
        result.mismatches.len(),
        result.mismatches.first().map(|m| m.offset)
    );
}

#[test]
fn the_rng_matches_the_cpu_bit_for_bit_and_within_the_ulp_budget() {
    let Some(ctx) =
        context_or_skip("the_rng_matches_the_cpu_bit_for_bit_and_within_the_ulp_budget")
    else {
        return;
    };
    let result = rng_check::run(&ctx, 64, 16);
    assert!(result.total_records > 0, "nothing was compared");
    assert!(
        result.tier1_passed(),
        "{} integer mismatch(es) out of {} records",
        result.mismatches.len(),
        result.total_records
    );
    let float = result.float_ulp;
    assert!(
        float.total_values_compared > 0,
        "no float value was compared"
    );
    assert!(
        float.passed(),
        "max ULP {} exceeds the budget {}",
        float.max_ulp,
        float.budget
    );
}

#[test]
fn two_gpu_runs_of_the_same_dispatch_are_byte_identical() {
    let Some(ctx) = context_or_skip("two_gpu_runs_of_the_same_dispatch_are_byte_identical") else {
        return;
    };
    let result = determinism_check::run(&ctx, 4096, 16);
    assert!(result.num_pixels > 0, "nothing was compared");
    assert!(
        result.passed(),
        "{} pixel(s) differed between two runs",
        result.mismatches.len()
    );
}

#[test]
fn the_camera_rays_match_the_cpu_within_the_ulp_budget() {
    let Some(ctx) = context_or_skip("the_camera_rays_match_the_cpu_within_the_ulp_budget") else {
        return;
    };
    let result = camera_check::run(&ctx);
    assert!(result.total_cases > 0, "no case was compared");
    assert!(
        result.passed(),
        "max ULP {} exceeds the budget {} ({} component(s) over budget)",
        result.max_ulp,
        result.budget,
        result.over_budget_count
    );
}

#[test]
fn the_polyhedron_case_bank_matches_the_cpu() {
    let Some(ctx) = context_or_skip("the_polyhedron_case_bank_matches_the_cpu") else {
        return;
    };
    let result = polyhedron_check::run(&ctx);
    assert!(result.total_cases > 0, "no case was compared");
    assert!(
        result.passed(),
        "{} mismatch(es) out of {} cases",
        result.total_mismatches,
        result.total_cases
    );
}

#[test]
fn the_furnace_anchor_converges_and_matches_the_cpu_per_tuple() {
    let Some(ctx) = context_or_skip("the_furnace_anchor_converges_and_matches_the_cpu_per_tuple")
    else {
        return;
    };
    let result = furnace_check::run(&ctx);
    assert!(result.total_tuples > 0, "no tuple was compared");
    assert!(
        result.passed(),
        "furnace anchor failed: CPU relative error {}, GPU relative error {}, {} tuple(s) over \
         the ULP budget {}, {}/{} pixel-sum values differed between two runs",
        result.cpu_relative_error,
        result.gpu_relative_error,
        result.per_tuple_over_budget_count,
        result.per_tuple_ulp_budget,
        result.determinism_mismatches,
        result.determinism_value_count
    );
    assert_eq!(result.per_tuple_over_budget_count, 0);
}
