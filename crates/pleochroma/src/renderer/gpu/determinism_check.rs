//! GPU self-determinism self-test.
//!
//! Dispatches `shaders/self_determinism.wgsl` twice against identical input on the same
//! adapter and requires complete, identical outputs that match an independent host reference.
//!
//! The GPU raytracer's per-pixel accumulation needs this property (see the shader's doc
//! comment): each thread owns its pixels' floating-point accumulation, without atomic addition
//! or cross-thread reduction. A separate atomic counter audits each write.

use crate::renderer::gpu::{
    compute,
    self_check_error::{InCheck, SelfCheck, SelfCheckError},
};

const SHADER_SRC: &str = include_str!("../shaders/self_determinism.wgsl");

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    num_pixels: u32,
    num_samples: u32,
    _pad0: u32,
    _pad1: u32,
}

/// One pixel's disagreement between the two runs.
#[derive(Debug, Clone, Copy)]
pub struct DeterminismMismatch {
    /// Index of the pixel.
    pub pixel: u32,
    /// Value from the first run.
    pub run1: f32,
    /// Value from the second run.
    pub run2: f32,
}

/// Outcome of the determinism check.
#[derive(Debug, Clone)]
pub struct DeterminismCheckResult {
    /// Number of pixels in the dispatch.
    pub num_pixels: u32,
    /// Number of samples per pixel.
    pub num_samples: u32,
    /// Mismatches found.
    pub mismatches: Vec<DeterminismMismatch>,
}

impl DeterminismCheckResult {
    /// Whether the two complete runs were bit-for-bit identical and matched the reference.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.mismatches.is_empty()
    }
}

const UNWRITTEN: f32 = -1.0;

/// Runs the kernel once with separate value and write-count buffers.
fn run_once(
    ctx: &crate::renderer::gpu::GpuContext,
    shader: &str,
    params: Params,
) -> SelfCheck<Vec<f32>> {
    let count = params.num_pixels as usize;
    let params_buf = compute::upload(
        &ctx.device,
        "self_determinism params",
        std::slice::from_ref(&params),
        wgpu::BufferUsages::UNIFORM,
    );
    let readable_storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
    let out_buf = compute::upload(
        &ctx.device,
        "self_determinism output",
        &vec![UNWRITTEN; count],
        readable_storage,
    );
    let writes_buf = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "self_determinism write counts",
        count,
        readable_storage,
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "self_determinism", shader, "main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "self_determinism bind group",
        &pipeline,
        &[(0, &params_buf), (1, &out_buf), (2, &writes_buf)],
    );

    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (params.num_pixels.div_ceil(64), 1, 1),
    )
    .in_check("determinism_check::run_once")?;

    let writes: Vec<u32> =
        ctx.checked_readback(&writes_buf, count, "determinism_check::write_counts")?;
    let sums: Vec<f32> = ctx.checked_readback(&out_buf, count, "determinism_check::sums")?;
    if writes.len() != count || sums.len() != count {
        return Err(SelfCheckError::new(format!(
            "determinism_check: expected {count} sums and write counts, read {} and {}",
            sums.len(),
            writes.len(),
        )));
    }
    for (pixel, (&writes, sum)) in writes.iter().zip(&sums).enumerate() {
        if writes != 1 {
            return Err(SelfCheckError::new(format!(
                "determinism_check: pixel {pixel} received {writes} writes, expected 1",
            )));
        }
        // Every term is non-negative, and even u32::MAX unit terms fit in f32.
        if !sum.is_finite() || *sum < 0.0 {
            return Err(SelfCheckError::new(format!(
                "determinism_check: pixel {pixel} retained the sentinel or is invalid ({sum})",
            )));
        }
    }
    Ok(sums)
}

fn expected_sum(pixel: u32, samples: u32) -> f32 {
    const fn hash(mut word: u32) -> u32 {
        word = word.wrapping_mul(0x85eb_ca6b);
        word ^= word >> 13;
        word = word.wrapping_mul(0xc2b2_ae35);
        word ^ (word >> 16)
    }

    (0..samples).fold(0.0, |sum, sample| {
        let input = pixel.wrapping_mul(0x9e37_79b9) ^ sample.wrapping_mul(0x85eb_ca6b);
        // The WGSL f32 denominator rounds to 2^32. Scaling a rounded integer by
        // this power of two is exact. The cap excludes 1.0 after rounding.
        let unit = (hash(hash(input)) as f32 * (1.0 / 4_294_967_296.0))
            .min(f32::from_bits(1.0_f32.to_bits() - 1));
        sum + unit
    })
}

/// Checks both complete dispatches against an independent host calculation and compares them
/// bit for bit.
///
/// # Errors
///
/// Returns a self-check error for an invalid workload, a dispatch or readback failure,
/// incomplete writes, or an incorrect value reproduced by both dispatches.
///
/// # Panics
///
/// On `wgpu` API misuse, as with the other GPU self-checks.
pub fn run(
    ctx: &crate::renderer::gpu::GpuContext,
    num_pixels: u32,
    num_samples: u32,
) -> SelfCheck<DeterminismCheckResult> {
    run_with_shader(ctx, num_pixels, num_samples, SHADER_SRC)
}

fn run_with_shader(
    ctx: &crate::renderer::gpu::GpuContext,
    num_pixels: u32,
    num_samples: u32,
    shader: &str,
) -> SelfCheck<DeterminismCheckResult> {
    if num_samples == 0 {
        return Err(SelfCheckError::new(
            "determinism_check: sample count is zero",
        ));
    }
    let limits = ctx.device.limits();
    let buffer_bytes = u64::from(num_pixels) * 4;
    if num_pixels == 0
        || num_pixels.div_ceil(64) > limits.max_compute_workgroups_per_dimension
        || buffer_bytes > limits.max_buffer_size
        || buffer_bytes > limits.max_storage_buffer_binding_size
    {
        return Err(SelfCheckError::new(format!(
            "determinism_check: unsupported pixel count {num_pixels}",
        )));
    }
    let params = Params {
        num_pixels,
        num_samples,
        _pad0: 0,
        _pad1: 0,
    };
    let run1 = run_once(ctx, shader, params)?;
    let run2 = run_once(ctx, shader, params)?;
    let mut mismatches = Vec::new();
    for (pixel, (&a, &b)) in (0..num_pixels).zip(run1.iter().zip(&run2)) {
        let expected = expected_sum(pixel, num_samples);
        if a.to_bits() != b.to_bits() {
            if mismatches.len() < 64 {
                mismatches.push(DeterminismMismatch {
                    pixel,
                    run1: a,
                    run2: b,
                });
            }
        } else if a.to_bits() != expected.to_bits() {
            return Err(SelfCheckError::new(format!(
                "determinism_check: pixel {pixel} produced {a}, expected {expected}",
            )));
        }
    }
    Ok(DeterminismCheckResult {
        num_pixels,
        num_samples,
        mismatches,
    })
}

#[cfg(test)]
mod tests {
    use super::{SHADER_SRC, expected_sum, run, run_with_shader};
    use crate::renderer::gpu::test_support::require_gpu;

    #[test]
    fn host_determinism_reference_has_known_one_sample_bits() {
        // Pixel zero's all-zero hash stays zero. The other words are fixed
        // one-sample results from independent integer arithmetic.
        assert_eq!(expected_sum(0, 1).to_bits(), 0);
        assert_eq!(expected_sum(1, 1).to_bits(), 0x3f7f_b052);
        assert_eq!(expected_sum(2, 1).to_bits(), 0x3d69_f14d);
    }

    #[test]
    fn gpu_determinism_distinguishes_zero_from_missing_duplicate_and_wrong_writes() {
        let Some(ctx) = require_gpu() else {
            return;
        };
        assert!(run(&ctx, 1, 1).expect("one valid zero").passed());
        assert!(run(&ctx, 3, 1).expect("three reference values").passed());
        assert_eq!(
            run(&ctx, 1, 0).unwrap_err().message(),
            "determinism_check: sample count is zero",
        );

        let write = "write_sum(pixel, sum);";
        let store = "atomicStore(&out_sums[pixel], bitcast<u32>(sum));";
        let hash = "let v = unit_from_u32(hash_u32(seed));";
        for (pixels, original, replacement, expected_error) in [
            (
                1,
                write,
                "if (pixel != 0u) { write_sum(pixel, sum); }",
                "pixel 0 received 0 writes",
            ),
            (
                3,
                write,
                "write_sum(pixel - select(0u, 1u, pixel == 2u), sum);",
                "pixel 1 received 2 writes",
            ),
            (
                1,
                store,
                "if (pixel != 0u) { atomicStore(&out_sums[pixel], bitcast<u32>(sum)); }",
                "pixel 0 retained the sentinel",
            ),
            (
                1,
                hash,
                "let v = unit_from_u32(hash_u32(seed ^ 1u));",
                "expected 0",
            ),
        ] {
            assert_eq!(SHADER_SRC.matches(original).count(), 1);
            let mutant = SHADER_SRC.replace(original, replacement);
            let error = run_with_shader(&ctx, pixels, 1, &mutant).unwrap_err();
            assert!(error.message().contains(expected_error), "{error}");
        }
    }
}
