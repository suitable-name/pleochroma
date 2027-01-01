//! Determinism: two dispatches of `transport_main` against byte-identical input.

use crate::{
    optics::raytracer::{
        LightingPreset, environment::environment_white_balance, illuminant_temperature_k,
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, transport_env_mode},
        gpu::self_check_error::{SelfCheck, SelfCheckError},
    },
};

use super::{
    TransportPipelines, all_polished_finishes, camera_params_for, dispatch_transport_repeated,
    round_brilliant_planes, test_camera, tier3_material,
};

/// Outcome of the determinism check.
#[derive(Debug, Clone)]
pub struct DeterminismResult {
    /// Total values.
    pub total_values: usize,
    /// Mismatches found.
    pub mismatches: usize,
}

impl DeterminismResult {
    /// Whether no value differs between the two runs.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.total_values > 0 && self.mismatches == 0
    }
}

/// Two dispatches of `transport_main` against byte-identical input.
///
/// Same material, planes, camera, and params both times -- per-thread pixel ownership
/// and no atomics means GPU scheduling order can never affect the result (see
/// `shaders/spectral_transport.wgsl`'s doc comment), so the two runs' `out_xyz` buffers
/// must be bit-for-bit identical.
///
/// # Errors
///
/// The failure of a dispatch or readback, or an all-zero first run: two zero runs agree, so a
/// rejected dispatch would pass.
pub fn run_determinism(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<DeterminismResult> {
    let mut pipelines = TransportPipelines::new(ctx);
    let camera = test_camera();
    let (width, height, samples) = (32u32, 32u32, 16u32);
    let planes = round_brilliant_planes();
    let material = tier3_material();
    let gpu_material = GpuGemMaterial::encode(&material);
    let camera_params = camera_params_for(&camera, width, height, samples);
    let temp_k = illuminant_temperature_k(LightingPreset::Daylight);
    // The production scale (identity for the D65 Daylight rig), exactly as the frame
    // path derives it from the studio environment.
    let wb = environment_white_balance(LightingPreset::Daylight.studio(1.0, 0.0, 0.0));
    let params = GpuTransportParams::new(
        width * height,
        10,
        0,
        transport_env_mode::STUDIO_RIG,
        0.0,
        crate::renderer::buffers::StudioLight::new(temp_k, 1.0, 1.0, 0.0, 0.0),
        wb.to_array(),
    )
    .with_debug_buffers_disabled();
    let total = (width * height * samples) as usize;

    let finishes = all_polished_finishes(planes.len());
    let [run1, run2] = dispatch_transport_repeated(
        &mut pipelines,
        &camera_params,
        &params,
        &gpu_material,
        &planes,
        &finishes,
        total,
    )?;

    compare_runs(&run1.xyz, &run2.xyz)
}

fn compare_runs(a: &[f32], b: &[f32]) -> SelfCheck<DeterminismResult> {
    const LABEL: &str = "estimator_check::run_determinism";
    if a.is_empty() || a.len() != b.len() || !a.len().is_multiple_of(3) {
        return Err(SelfCheckError::new(format!(
            "{LABEL}: invalid XYZ lengths {} and {}",
            a.len(),
            b.len()
        )));
    }
    for (side, values) in [("first run", a), ("second run", b)] {
        if let Some(index) = values.iter().position(|v| !v.is_finite()) {
            return Err(SelfCheckError::new(format!(
                "{LABEL}: {side}, tuple {}, component {} is non-finite",
                index / 3,
                index % 3
            )));
        }
    }
    // The daylight image of this gem must contain light.
    if a.iter().all(|&v| v == 0.0) {
        return Err(SelfCheckError::new(format!(
            "{LABEL}: the dispatch produced an all-zero image"
        )));
    }
    let mismatches = a
        .iter()
        .zip(b)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    Ok(DeterminismResult {
        total_values: a.len(),
        mismatches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn determinism_rejects_each_nonfinite_channel_even_with_identical_nan_bits() {
        let good = [1.0, 2.0, 3.0];
        assert!(compare_runs(&good, &good).unwrap().passed());
        assert!(!compare_runs(&good, &[1.0, -2.0, 3.0]).unwrap().passed());
        assert!(compare_runs(&good, &good[..2]).is_err());
        for component in 0..3 {
            for invalid in [
                f32::from_bits(0x7fc0_0001),
                f32::INFINITY,
                f32::NEG_INFINITY,
            ] {
                let mut bad = good;
                bad[component] = invalid;
                for (a, b) in [(&good, &bad), (&bad, &good), (&bad, &bad)] {
                    let error = compare_runs(a, b).unwrap_err();
                    assert!(
                        error
                            .to_string()
                            .contains(&format!("component {component}"))
                    );
                }
            }
        }
    }
}
