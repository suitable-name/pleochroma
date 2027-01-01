//! `cie_1931_cmf` ULP-budget self-test: [`build_cmf_lambdas`]'s dense wavelength sweep
//! plus adversarial points, dispatched by [`run_cmf`].

use crate::{
    color::cie1931::cie_1931_cmf,
    optics::raytracer::environment::d65_relative_spectral_power,
    renderer::gpu::{
        cie_tables::CIE_TABLES_BINDING,
        compute,
        self_check_error::{InCheck, SelfCheck},
    },
};

use super::{SHADER_SRC, UlpAccumulator, UlpCheckResult};

/// ULP budget for `cie_1931_cmf`.
///
/// `cie_1931_cmf` is a 5 nm table lookup with linear interpolation (`lo + (hi - lo) * t`), one
/// multiply-add chain per component. The budget is a conservative ceiling for that short chain.
/// See [`build_cmf_lambdas`] for the cases.
pub const CMF_ULP_BUDGET: u32 = 32;

/// Absolute-difference floor exempting near-zero comparisons from [`CMF_ULP_BUDGET`]
/// entirely.
///
/// [`crate::color::cie1931::cie_1931_cmf`] returns exactly zero outside 380-780 nm, so an
/// in-range/out-of-range disagreement is a large absolute difference that this floor cannot
/// hide. The floor only absorbs rounding-direction noise near zero, such as `z_bar` at the
/// table's zero entries (630 nm and above).
pub const CMF_ABS_FLOOR: f32 = 1e-6;

/// Dense 0.5 nm sweep plus the table nodes, their midpoints and the range edges.
///
/// Nodes are exact lookups (`t == 0`) and midpoints the worst case of the interpolation
/// (`t == 0.5`). The edge and range probes exercise the `>=`/`<=` test and the `floor` index
/// of a WGSL port, the points most likely to fail there.
#[must_use]
pub fn build_cmf_lambdas() -> Vec<f32> {
    let mut lambdas = Vec::new();
    // The constant (850 - 300) / 0.5 = 1100 is positive and far below `u32::MAX`.
    let steps = crate::cast::f64_to_u32((850.0 - 300.0) / 0.5);
    for step in 0..=steps {
        lambdas.push((step as f32).mul_add(0.5, 300.0));
    }
    lambdas.push(380.0);
    lambdas.push(780.0);
    // Every table node (380, 385, ..., 780 nm) and its interpolation midpoint.
    for node in 0..81u32 {
        let lambda = (node as f32).mul_add(5.0, 380.0);
        lambdas.push(lambda);
        if node < 80 {
            lambdas.push(lambda + 2.5);
        }
    }
    // Epsilon-scale probes just inside/outside the tabulated 380-780nm range, plus
    // points far outside it.
    for &lambda in &[379.999f32, 380.001, 779.999, 780.001, -100.0, 2000.0] {
        lambdas.push(lambda);
    }
    lambdas
}

/// Keeps the CMF sweep and adds each D65 knot, its adjacent float values, and off-step points.
fn build_d65_lambdas() -> Vec<f32> {
    let mut lambdas = build_cmf_lambdas();
    for index in 0..=48_u16 {
        let node = f32::from(index).mul_add(10.0, 300.0);
        lambdas.extend([node.next_down(), node, node.next_up()]);
        if index < 48 {
            lambdas.extend([node + 0.137, node + 3.625, node + 9.9375]);
        }
    }
    lambdas
}

/// Runs `cmf_main` over `lambdas` and returns the observer values (three floats for each
/// wavelength) and the D65 powers (one for each), both read from the `cie_tables` binding.
fn dispatch_tables(
    ctx: &crate::renderer::gpu::GpuContext,
    lambdas: &[f32],
) -> SelfCheck<(Vec<f32>, Vec<f32>)> {
    let total = lambdas.len();
    let in_buf = compute::upload(
        &ctx.device,
        "cmf lambdas",
        lambdas,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "cmf out",
        total * 3,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let d65_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "d65 out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "cmf_main", SHADER_SRC, "cmf_main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "cmf bind group",
        &pipeline,
        &[
            (0, &in_buf),
            (1, &out_buf),
            (15, &d65_buf),
            (CIE_TABLES_BINDING, &ctx.cie_tables),
        ],
    );
    let workgroups = u32::try_from(total)
        .expect("a check case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("environment_check::cmf")?;
    let xyz = ctx.checked_readback(&out_buf, total * 3, "environment_check::cmf")?;
    let d65 = ctx.checked_readback(&d65_buf, total, "environment_check::d65")?;
    Ok((xyz, d65))
}

/// Runs the `cie_1931_cmf` ULP-budget self-test against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse (see [`crate::renderer::gpu::layout_check::run`]'s doc comment for the
/// same rationale).
pub fn run_cmf(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<UlpCheckResult<f32>> {
    let lambdas = build_cmf_lambdas();
    let (gpu_xyz, _) = dispatch_tables(ctx, &lambdas)?;

    let mut acc = UlpAccumulator::new("cie_1931_cmf", CMF_ULP_BUDGET, CMF_ABS_FLOOR);
    for (idx, &lambda) in lambdas.iter().enumerate() {
        let cpu = cie_1931_cmf(lambda);
        acc.record(&lambda, "x", cpu[0], gpu_xyz[idx * 3]);
        acc.record(&lambda, "y", cpu[1], gpu_xyz[idx * 3 + 1]);
        acc.record(&lambda, "z", cpu[2], gpu_xyz[idx * 3 + 2]);
    }
    Ok(acc.finish())
}

/// Runs the `d65_relative_spectral_power` self-test against a live GPU.
///
/// `cmf_main` reads the D65 table from the `cie_tables` uniform binding over the wavelengths of
/// [`build_d65_lambdas`]. This includes the 0.5 nm sweep from 300 to 850 nm, each knot and
/// its neighboring float values, interior wavelengths, and both clamps. Every value must
/// equal the CPU function's bit for bit (zero ULP, no absolute floor).
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse (see [`crate::renderer::gpu::layout_check::run`]'s doc comment for the
/// same rationale).
pub fn run_d65(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<UlpCheckResult<f32>> {
    let lambdas = build_d65_lambdas();
    let (_, gpu) = dispatch_tables(ctx, &lambdas)?;

    let mut acc = UlpAccumulator::new("d65_relative_spectral_power", 0, 0.0);
    for (idx, &lambda) in lambdas.iter().enumerate() {
        acc.record(
            &lambda,
            "power",
            d65_relative_spectral_power(lambda),
            gpu[idx],
        );
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::{build_cmf_lambdas, build_d65_lambdas, d65_relative_spectral_power, run_d65};
    use crate::optics::raytracer::environment::CIE_D65_SPD_380_780_10NM;

    #[test]
    fn d65_power_matches_the_cpu_over_both_segments_and_clamps() {
        let name = "d65_power_matches_the_cpu_over_both_segments_and_clamps";
        let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
            return;
        };
        let observed = run_d65(&ctx).expect("the D65 probe runs on the device");
        assert_eq!(observed.total_comparisons, 1561, "{observed:?}");
        assert_eq!((observed.max_raw_ulp, observed.exempted_count), (0, 0), "{observed:?}");
        assert!(observed.passed(), "{observed:?}");
    }

    /// The former visible-only shader, with either of its float divisions lowered to
    /// reciprocal multiplication. This is a fault control exercised against real CPU values.
    fn visible_power(lambda: f32, approximate_position: bool, approximate_power: bool) -> f32 {
        let offset = lambda.clamp(380.0, 780.0) - 380.0;
        let position = if approximate_position { offset * 0.1 } else { offset / 10.0 };
        let index = crate::cast::f32_to_usize(position.floor()).min(39);
        let zero = CIE_D65_SPD_380_780_10NM[index];
        let one = CIE_D65_SPD_380_780_10NM[index + 1];
        let power = (position - index as f32).mul_add(one - zero, zero);
        if approximate_power { power * 0.01 } else { power / 100.0 }
    }

    #[test]
    fn the_d65_bank_rejects_the_old_clamp_and_either_reciprocal() {
        let original = build_cmf_lambdas();
        let bank = build_d65_lambdas();
        assert_eq!(original.len(), 1270);
        assert_eq!(&bank[..original.len()], &original);
        assert_eq!(bank.len(), 1561);
        let differs = |lambda: f32, position, power| {
            d65_relative_spectral_power(lambda).to_bits()
                != visible_power(lambda, position, power).to_bits()
        };
        let lost_uv = original.iter().filter(|&&lambda| lambda < 380.0).copied();
        assert_eq!(lost_uv.filter(|&lambda| differs(lambda, false, false)).count(), 162);

        for (position, power) in [(false, false), (true, false), (false, true)] {
            let mismatch = bank
                .iter()
                .copied()
                .filter(|&lambda| lambda >= 380.0)
                .find(|&lambda| differs(lambda, position, power));
            assert_eq!(mismatch.is_some(), position || power, "{position}, {power}: {mismatch:?}");
        }
    }
}
