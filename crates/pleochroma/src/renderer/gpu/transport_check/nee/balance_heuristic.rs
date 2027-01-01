//! Tier 2 ULP check for `balance_heuristic`.

use crate::{
    optics::raytracer::balance_heuristic,
    renderer::gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
        transport_check::{SHADER_SRC, UlpAccumulator, UlpCheckResult},
    },
};

/// One input case for the balance heuristic check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BalanceHeuristicCase {
    pdf_a: f32,
    pdf_b: f32,
    _pad0: f32,
    _pad1: f32,
}

const _: () = assert!(size_of::<BalanceHeuristicCase>() == 16);

const BALANCE_HEURISTIC_ULP_BUDGET: u32 = 4;
const BALANCE_HEURISTIC_ABS_FLOOR: f32 = 1e-7;

fn build_balance_heuristic_cases() -> Vec<BalanceHeuristicCase> {
    let mut cases = Vec::new();
    let pdfs = [
        0.0f32, 1e-6, 1e-4, 0.01, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 100.0, 1e4,
    ];
    for &a in &pdfs {
        for &b in &pdfs {
            cases.push(BalanceHeuristicCase {
                pdf_a: a,
                pdf_b: b,
                _pad0: 0.0,
                _pad1: 0.0,
            });
        }
    }
    let adversarial = [
        (-1.0f32, 1.0f32),
        (1.0, -1.0),
        (-0.5, -0.5),
        (0.0, 0.0),
        (1.0, 0.0),
        (0.0, 1.0),
        (1e-7, 1e-7),
        (1e7, 1e7),
        (1e-5, 1e5),
    ];
    for &(a, b) in &adversarial {
        cases.push(BalanceHeuristicCase {
            pdf_a: a,
            pdf_b: b,
            _pad0: 0.0,
            _pad1: 0.0,
        });
    }
    cases
}

/// Runs the Tier 2 ULP check for [`balance_heuristic`].
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the case count does not fit in `u32` or readback does not contain one value per case.
pub fn run_balance_heuristic(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<BalanceHeuristicCase>> {
    let cases = build_balance_heuristic_cases();
    let gpu_out = dispatch_balance_heuristic(ctx, SHADER_SRC, &cases)?;
    assert_eq!(gpu_out.len(), cases.len(), "one weight per dispatched case");
    let mut acc = UlpAccumulator::new(
        "balance_heuristic",
        BALANCE_HEURISTIC_ULP_BUDGET,
        BALANCE_HEURISTIC_ABS_FLOOR,
    );
    for (case, gpu) in cases.iter().zip(gpu_out) {
        let cpu = balance_heuristic(case.pdf_a, case.pdf_b);
        acc.record(case, "weight", cpu, gpu);
    }
    Ok(acc.finish())
}

fn dispatch_balance_heuristic(
    ctx: &crate::renderer::gpu::GpuContext,
    source: &str,
    cases: &[BalanceHeuristicCase],
) -> SelfCheck<Vec<f32>> {
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "balance heuristic in",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::upload(
        &ctx.device,
        "balance heuristic out",
        &vec![f32::NAN; total],
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "balance_heuristic_main",
        source,
        "balance_heuristic_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "balance heuristic bind group",
        &pipeline,
        &[(60, &in_buf), (61, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("nee::balance_heuristic")?;
    ctx.checked_readback(&out_buf, total, "nee::balance_heuristic")
}

#[cfg(test)]
mod numerical_contract_tests {
    use super::*;
    use crate::renderer::gpu::test_support::require_gpu;

    const CASES: [(f32, f32, f32); 8] = [
        (0.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (1.0, 0.0, 1.0),
        (0.5e-12, 0.5e-12, 0.0),
        (1e-12_f32.next_down(), 0.0, 0.0),
        (1e-12_f32.next_up(), 0.0, 1.0),
        (1e-12, 3e-12, 0.25),
        (3.0, 1.0, 0.75),
    ];

    #[test]
    fn cpu_balance_heuristic_matches_analytic_probability_boundaries() {
        for (a, b, expected) in CASES {
            let actual = balance_heuristic(a, b);
            assert!((actual - expected).abs() <= 2e-7, "({a}, {b}): {actual}");
        }
    }

    #[test]
    fn gpu_balance_heuristic_oracle_detects_a_limit_mutation_in_the_wgsl_twin() {
        let Some(ctx) = require_gpu() else {
            return;
        };
        let cases = CASES.map(|(pdf_a, pdf_b, _)| BalanceHeuristicCase {
            pdf_a,
            pdf_b,
            _pad0: 0.0,
            _pad1: 0.0,
        });
        let expected = CASES.map(|(_, _, weight)| weight);
        let run = |source| dispatch_balance_heuristic(&ctx, source, &cases).expect("GPU readback");
        let matches = |actual: f32, expected: f32| (actual - expected).abs() <= 2e-7;
        let actual = run(SHADER_SRC);
        assert_eq!(actual.len(), expected.len());
        for (i, (&value, target)) in actual.iter().zip(expected).enumerate() {
            assert!(
                matches(value, target),
                "case {i}: got {value}, wanted {target}"
            );
        }

        // Change just the generated shader's cutoff and dispatch the same entry point.
        let original = "if (denom > 1e-12) {";
        assert_eq!(SHADER_SRC.matches(original).count(), 1);
        let mutant = SHADER_SRC.replacen(original, "if (denom > 1e-10) {", 1);
        let actual = run(&mutant);
        assert_eq!(actual.len(), expected.len());
        for (i, (&value, target)) in actual.iter().zip(expected).enumerate() {
            assert!(
                value.is_finite(),
                "mutation did not produce a value for case {i}"
            );
            if i == 5 || i == 6 {
                assert_eq!(value, 0.0, "mutated cutoff must suppress this case");
                assert!(!matches(value, target), "case {i} must catch the mutation");
            } else {
                assert!(matches(value, target), "unaffected case {i} changed");
            }
        }
    }
}
