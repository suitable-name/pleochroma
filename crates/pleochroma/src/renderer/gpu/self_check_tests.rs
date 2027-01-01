//! The adapter self-checks of `examples/gpu_equivalence_harness`, run as unit tests.
//!
//! Each test acquires the context through [`context_or_skip`] (it skips without an adapter, and
//! fails under `PLEOCHROMA_REQUIRE_GPU=1`) and asserts the pass rule the harness prints.

use super::{
    camera_check, determinism_check, environment_check, furnace_check, layout_check,
    polyhedron_check, rng_check, test_support::context_or_skip, tool_check, transport_check,
};

/// A self-test readback on a context that recorded a GPU failure returns an error that
/// names the check, because the output of a rejected dispatch is an untouched zero buffer and
/// two such outputs agree. Without the failure test inside `checked_readback` the call returns
/// the zeros.
#[test]
fn a_readback_after_a_recorded_gpu_failure_returns_an_error_instead_of_zeros() {
    let Some(ctx) = context_or_skip("a_readback_after_a_recorded_gpu_failure_returns_an_error")
    else {
        return;
    };
    let buffer = super::compute::zeroed_buffer::<f32>(
        &ctx.device,
        "failure readback source",
        4,
        wgpu::BufferUsages::COPY_SRC,
    );
    let clean: Vec<f32> = ctx
        .checked_readback(&buffer, 4, "lg3 clean")
        .expect("a readback on a clean context");
    assert_eq!(clean, [0.0; 4]);
    ctx.record_test_failure("injected unrecoverable device failure".to_owned());
    let outcome = ctx.checked_readback::<f32>(&buffer, 4, "lg3 failed");
    let error = outcome.expect_err("a readback on a failed context is an error");
    assert!(
        error.message().contains("lg3 failed"),
        "the error names the check: {error}"
    );
}

/// A whole self-check run on a context that recorded a GPU failure returns an error that names
/// the failing check instead of panicking or reporting a pass: the carried `Result` of every
/// `run_*` function reaches the caller (the harness reports it, the tests fail on it).
#[test]
fn a_self_check_run_on_a_failed_context_returns_an_error_naming_the_check() {
    let Some(ctx) = context_or_skip("a_self_check_run_on_a_failed_context_returns_an_error") else {
        return;
    };
    ctx.record_test_failure("injected unrecoverable device failure".to_owned());
    let errors = [
        (
            "dispersion::run",
            transport_check::run_dispersion(&ctx).map(|_| ()),
        ),
        ("layout_check::run", layout_check::run(&ctx).map(|_| ())),
        (
            "environment_check::blackbody",
            environment_check::run_blackbody(&ctx).map(|_| ()),
        ),
        (
            "tool_check::run: tool_check::ToolProbe::run",
            tool_check::run(&ctx).map(|_| ()),
        ),
    ];
    for (check, outcome) in errors {
        let error = outcome.expect_err("a self-check on a failed context is an error");
        assert_eq!(
            error.message(),
            format!(
                "{check}: the GPU recorded a failure, so its output is not a measurement: \
                 injected unrecoverable device failure"
            )
        );
    }
}

#[test]
fn the_gem_material_layout_echoes_byte_for_byte() {
    let Some(ctx) = context_or_skip("the_gem_material_layout_echoes_byte_for_byte") else {
        return;
    };
    let result = layout_check::run(&ctx).expect("the layout check runs");
    assert!(!result.output_bytes.is_empty(), "nothing was compared");
    assert!(
        result.passed(),
        "{} byte(s) mismatched: {:?}",
        result.mismatches.len(),
        result.mismatches.first().map(|m| m.offset)
    );
}

/// Every word of the transport uniform comes back from its WGSL struct, the sky axis at
/// offset 128 among them. Fails if the shader's struct or its echo misses a field.
#[test]
fn the_transport_uniform_echoes_byte_for_byte() {
    let Some(ctx) = context_or_skip("the_transport_uniform_echoes_byte_for_byte") else {
        return;
    };
    let result = layout_check::run_transport_params(&ctx).expect("the layout check runs");
    assert_eq!(result.output_bytes.len(), 144);
    assert!(
        result.passed(),
        "{} byte(s) mismatched: {:?}",
        result.mismatches.len(),
        result.mismatches.first().map(|m| m.offset)
    );
}

/// The shader copy of the studio lighting gives the CPU's radiance for every case,
/// those about the sky axis among them.
#[test]
fn the_studio_lighting_matches_the_cpu_within_the_ulp_budget() {
    let Some(ctx) = context_or_skip("the_studio_lighting_matches_the_cpu_within_the_ulp_budget")
    else {
        return;
    };
    let result = environment_check::run_studio_env(&ctx).expect("the studio check runs");
    // A direction without a length is compared twice: its finite flag, then its value.
    assert!(result.total_comparisons >= environment_check::build_studio_env_cases().len());
    assert!(
        result.passed(),
        "max ULP {} exceeds the budget {} ({} case(s) over budget), worst {:?}",
        result.max_ulp,
        result.budget,
        result.over_budget_count,
        result.argmax
    );
}

#[test]
fn the_rng_matches_the_cpu_bit_for_bit_and_within_the_ulp_budget() {
    let Some(ctx) =
        context_or_skip("the_rng_matches_the_cpu_bit_for_bit_and_within_the_ulp_budget")
    else {
        return;
    };
    let result = rng_check::run(&ctx, 64, 16).expect("the rng check runs");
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
    let result = determinism_check::run(&ctx, 4096, 16).expect("the determinism check runs");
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
    let result = camera_check::run(&ctx).expect("the camera check runs");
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
    let result = polyhedron_check::run(&ctx).expect("the polyhedron check runs");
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
    let result = furnace_check::run(&ctx).expect("the furnace check runs");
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
