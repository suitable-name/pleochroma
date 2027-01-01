//! Scattering: Henyey-Greenstein phase/sample, and `maybe_scatter_or_extinguish`.

use crate::{
    optics::{
        polarization::StokesVector,
        raytracer::{
            HazeScatterParams, maybe_scatter_or_extinguish, sample_henyey_greenstein_direction,
            scattering::hg::{clamped_asymmetry, clamped_sigma_s},
        },
    },
    renderer::gpu::compute,
};
use glam::Vec3;

use super::{InCheck, SHADER_SRC, SelfCheck, UlpAccumulator, UlpCheckResult};

mod hg_phase;
pub use hg_phase::{HgPhaseCase, run_hg_phase};

// ---------------------------------------------------------------------------------
// GPU port: optics::raytracer::sample_henyey_greenstein_direction.
// Compared against the real CPU function.
// ---------------------------------------------------------------------------------

/// One input case for the hg sample check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct HgSampleCase {
    u1: f32,
    u2: f32,
    g: f32,
    _pad0: f32,
    forward: [f32; 3],
    _pad1: f32,
}

/// Covers a CDF-inversion division, a `sqrt`, a `sin_cos` pair and an orthonormal-basis
/// construction: the cosine-hemisphere shape plus one more division.
const HG_SAMPLE_ULP_BUDGET: u32 = 128;
/// Absolute floor, wider than the cosine-hemisphere floor (1e-5).
///
/// With `u1`/`u2` near the `[0, 1)` edges, an output component can be a near-zero off-axis
/// residual of the CDF inversion, and its absolute difference then reaches about 7e-5. ULP is
/// the wrong metric at such a zero crossing; see `crate::renderer::gpu::ulp::within_tolerance`.
const HG_SAMPLE_ABS_FLOOR: f32 = 2e-4;

fn build_hg_sample_cases() -> Vec<HgSampleCase> {
    let mut cases = Vec::new();
    let forwards = [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::new(0.3, 0.9, 0.1).normalize(),
        Vec3::new(-0.95, 0.1, 0.05).normalize(),
    ];
    let gs = [-0.9f32, -0.5, -0.1, 0.0, 0.1, 0.5, 0.9];
    let steps = 8;
    for &forward in &forwards {
        for &g in &gs {
            for i in 0..=steps {
                let u1 = (i as f32 / steps as f32).mul_add(0.998, 0.001);
                for j in 0..=steps {
                    let u2 = j as f32 / steps as f32;
                    cases.push(HgSampleCase {
                        u1,
                        u2,
                        g,
                        _pad0: 0.0,
                        forward: forward.to_array(),
                        _pad1: 0.0,
                    });
                }
            }
        }
    }
    // Adversarial: u1/u2 at the boundary, g straddling the isotropic-branch threshold
    // (+-1e-3), g near +-1 (the CDF inversion's own near-singular regime).
    let adversarial_u_g = [
        (0.0f32, 0.0f32, 0.5f32),
        (1.0 - 1e-6, 0.999_999, 0.5),
        (0.5, 0.0, 1e-3 - 1e-6),
        (0.5, 0.0, -(1e-3 - 1e-6)),
        (0.5, 0.0, 1e-3 + 1e-6),
        (0.5, 0.0, 0.999),
        (0.5, 0.0, -0.999),
        (1e-7, 0.25, 0.7),
        (0.999_999, 0.75, -0.7),
    ];
    for &forward in &forwards {
        for &(u1, u2, g) in &adversarial_u_g {
            cases.push(HgSampleCase {
                u1,
                u2,
                g,
                _pad0: 0.0,
                forward: forward.to_array(),
                _pad1: 0.0,
            });
        }
    }
    cases
}

fn cpu_hg_sample(c: &HgSampleCase) -> [f32; 3] {
    sample_henyey_greenstein_direction(c.u1, c.u2, c.g, Vec3::from_array(c.forward)).to_array()
}

/// Runs the hg sample check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_hg_sample(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<HgSampleCase>> {
    let cases = build_hg_sample_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "hg sample in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "hg sample out",
        total * 3,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "hg_sample_main",
        SHADER_SRC,
        "hg_sample_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "hg sample bind group",
        &pipeline,
        &[(32, &in_buf), (33, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("scattering::run_directions")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total * 3, "scattering::run_directions")?;

    let mut acc = UlpAccumulator::new(
        "sample_henyey_greenstein_direction",
        HG_SAMPLE_ULP_BUDGET,
        HG_SAMPLE_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_hg_sample(case);
        for (c_idx, comp) in ["x", "y", "z"].iter().enumerate() {
            acc.record(case, comp, cpu[c_idx], gpu_out[idx * 3 + c_idx]);
        }
    }
    Ok(acc.finish())
}

// ---------------------------------------------------------------------------------
// GPU port: optics::raytracer::maybe_scatter_or_extinguish, the homogeneous-medium free-path
// sampler and per-channel extinction/scatter weighting. Compared against the real CPU function.
// See its doc comment for the estimator (hazards 1-5).
// ---------------------------------------------------------------------------------

/// One input case for the scatter or extinguish check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ScatterOrExtinguishCase {
    sigma_s: f32,
    g: f32,
    hit_t: f32,
    rng_seed: u32,
    bounce: u32,
    /// Path-length scale passed to the estimator; 1.0 is the default.
    path_scale: f32,
    _pad1: u32,
    _pad2: u32,
    ray_dir: [f32; 3],
    _pad3: f32,
    alphas: [f32; 8],
    stokes_in: [[f32; 4]; 8],
    path_pdf_in: [f32; 8],
}

const _: () = assert!(size_of::<ScatterOrExtinguishCase>() == 240);

/// Covers the distance-sampling chain, up to 8 channel `exp` calls and the HG direction sample.
///
/// The chain is the `log`/`exp`/division of hazard 2 in `maybe_scatter_or_extinguish`, the
/// sample is [`HG_SAMPLE_ULP_BUDGET`] on the scatter branch. The budget sits above that sum
/// rather than at it, since rounding does not compose exactly across a composite's parts.
const SCATTER_ULP_BUDGET: u32 = 512;
const SCATTER_ABS_FLOOR: f32 = 1e-5;

/// Distinct per-channel `alphas`, Stokes and `path_pdf` values, so a cross-channel indexing bug
/// cannot hide behind identical inputs. The frosted-bounce check uses the same approach.
fn scatter_varied_inputs() -> ([f32; 8], [[f32; 4]; 8], [f32; 8]) {
    let varied_alphas: [f32; 8] = std::array::from_fn(|k| 0.05f32.mul_add(k as f32, 0.02));
    let varied_stokes: [[f32; 4]; 8] = std::array::from_fn(|k| {
        [
            (k as f32).mul_add(0.1, 1.0),
            0.05 * k as f32,
            -0.03 * k as f32,
            0.02 * k as f32,
        ]
    });
    let varied_pdf: [f32; 8] = std::array::from_fn(|k| 0.05f32.mul_add(k as f32, 0.5));
    (varied_alphas, varied_stokes, varied_pdf)
}

/// The general grid (where a ray may also survive to the facet) followed by the forced-scatter
/// bank of the hostile asymmetries.
fn build_scatter_cases() -> Vec<ScatterOrExtinguishCase> {
    let mut cases = build_general_scatter_cases();
    cases.extend(scatter_extreme_asymmetry_cases());
    cases
}

fn build_general_scatter_cases() -> Vec<ScatterOrExtinguishCase> {
    let mut cases = Vec::new();
    let (varied_alphas, varied_stokes, varied_pdf) = scatter_varied_inputs();
    let uniform_zero_alphas = [0.0f32; 8];

    let ray_dirs = [
        Vec3::Z,
        Vec3::new(0.3, 0.9, 0.1).normalize(),
        Vec3::new(-0.6, 0.2, 0.77).normalize(),
    ];
    let sigma_gs = [(0.3f32, 0.0f32), (0.8, 0.4), (1.5, -0.6), (0.05, 0.9)];
    // hit_t spans both sides of the free-path sample for the sigma_t values above. Small hit_t
    // favors survival and large hit_t favors scatter, so both branches are covered.
    let hit_ts = [0.05f32, 0.3, 1.0, 3.0];
    let seeds = [0u32, 1, 7, 42, 1000, 0xDEAD_BEEF, 0xC0FF_EE00];
    let bounces = [0u32, 3, 5, 9];
    // 1.0 (the default) plus a larger and a smaller value, so both branches are covered at each.
    let path_scales = [1.0f32, 3.0, 0.4];

    for &alphas in &[uniform_zero_alphas, varied_alphas] {
        for &ray_dir in &ray_dirs {
            for &(sigma_s, g) in &sigma_gs {
                for &hit_t in &hit_ts {
                    for &seed in &seeds {
                        for &bounce in &bounces {
                            for &path_scale in &path_scales {
                                cases.push(ScatterOrExtinguishCase {
                                    sigma_s,
                                    g,
                                    hit_t,
                                    rng_seed: seed,
                                    bounce,
                                    path_scale,
                                    _pad1: 0,
                                    _pad2: 0,
                                    ray_dir: ray_dir.to_array(),
                                    _pad3: 0.0,
                                    alphas,
                                    stokes_in: varied_stokes,
                                    path_pdf_in: varied_pdf,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    cases
}

/// The asymmetries a material can carry that the Henyey-Greenstein sampler must never see raw:
/// NaN, `+-1` and `+-inf` (where `denom = 2 g u1 + 1 - g` is 0 or not finite) and
/// two values past the bound. Every ray scatters whatever its seed: without absorption and with
/// `sigma_s` 1.5 the free path is at most `-ln(1e-7) / 1.5` (10.75), far below `hit_t`
/// 1000. So the sampled direction is compared with the CPU, which clamps `g` with
/// `clamped_asymmetry` (NaN to 0, then `|g| <= 0.999`); `hg_clamped_asymmetry` does the same.
fn scatter_extreme_asymmetry_cases() -> Vec<ScatterOrExtinguishCase> {
    /// The facet distance of the forced bank, past every free path the sampler can draw.
    const FORCED_HIT_T: f32 = 1.0e3;
    let (_, varied_stokes, varied_pdf) = scatter_varied_inputs();
    let ray_dirs = [
        Vec3::Z,
        Vec3::new(0.3, 0.9, 0.1).normalize(),
        Vec3::new(-0.6, 0.2, 0.77).normalize(),
    ];
    let mut cases = Vec::new();
    for g in [
        f32::NAN,
        1.0,
        -1.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        5.0,
        -5.0,
    ] {
        for ray_dir in ray_dirs {
            for seed in [0u32, 1, 7, 42, 1000, 0xDEAD_BEEF, 0xC0FF_EE00, 0x1234_5678] {
                cases.push(ScatterOrExtinguishCase {
                    sigma_s: 1.5,
                    g,
                    hit_t: FORCED_HIT_T,
                    rng_seed: seed,
                    bounce: 0,
                    path_scale: 1.0,
                    _pad1: 0,
                    _pad2: 0,
                    ray_dir: ray_dir.to_array(),
                    _pad3: 0.0,
                    alphas: [0.0; 8],
                    stokes_in: varied_stokes,
                    path_pdf_in: varied_pdf,
                });
            }
        }
    }
    cases
}

/// Returns `(scattered, t_free, new_dir, stokes_out, path_pdf_out)`. It clamps `sigma_s` and `g`
/// like `scatter_or_survive` does where the tracer reads a material.
fn cpu_scatter_or_extinguish(
    c: &ScatterOrExtinguishCase,
) -> (bool, f32, [f32; 3], [[f32; 4]; 8], [f32; 8]) {
    let mut stokes: [StokesVector; 8] = std::array::from_fn(|k| {
        StokesVector::new(
            c.stokes_in[k][0],
            c.stokes_in[k][1],
            c.stokes_in[k][2],
            c.stokes_in[k][3],
        )
    });
    let mut path_pdf = c.path_pdf_in;
    let outcome = maybe_scatter_or_extinguish(
        HazeScatterParams {
            alphas: &c.alphas,
            // The values as the tracer reads them from a material (`scatter_or_survive`); the
            // shader applies the same limits inside its function.
            sigma_s_model: clamped_sigma_s(c.sigma_s),
            g: clamped_asymmetry(c.g),
            hero_idx: 0,
            ray_dir: Vec3::from_array(c.ray_dir),
            hit_t: c.hit_t,
            path_scale: c.path_scale,
            rng_seed: c.rng_seed,
            bounce: c.bounce,
        },
        &mut stokes,
        &mut path_pdf,
    );
    let (scattered, t_free, new_dir) = match outcome {
        Some((t, d)) => (true, t, d.to_array()),
        None => (false, 0.0, [0.0; 3]),
    };
    let stokes_out: [[f32; 4]; 8] =
        std::array::from_fn(|k| [stokes[k].i, stokes[k].q, stokes[k].u, stokes[k].v]);
    (scattered, t_free, new_dir, stokes_out, path_pdf)
}

/// Runs the scatter or extinguish check against the CPU reference.
///
/// # Errors
///
/// As [`run_hg_sample`].
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_scatter_or_extinguish(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<ScatterOrExtinguishCase>> {
    let cases = build_scatter_cases();
    let gpu_out = dispatch_scatter_cases(ctx, &cases)?;

    let mut acc = UlpAccumulator::new(
        "maybe_scatter_or_extinguish",
        SCATTER_ULP_BUDGET,
        SCATTER_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let (cpu_scattered, cpu_t_free, cpu_new_dir, cpu_stokes, cpu_pdf) =
            cpu_scatter_or_extinguish(case);
        let base = idx * SCATTER_OUT_FLOATS;
        acc.record(
            case,
            "scattered",
            u32::from(cpu_scattered) as f32,
            gpu_out[base],
        );
        acc.record(case, "t_free", cpu_t_free, gpu_out[base + 1]);
        for (c_idx, comp) in ["dir_x", "dir_y", "dir_z"].iter().enumerate() {
            acc.record(case, comp, cpu_new_dir[c_idx], gpu_out[base + 2 + c_idx]);
        }
        for k in 0..8 {
            for (c_idx, comp) in ["i", "q", "u", "v"].iter().enumerate() {
                acc.record(
                    case,
                    comp,
                    cpu_stokes[k][c_idx],
                    gpu_out[base + 5 + k * 4 + c_idx],
                );
            }
        }
        for k in 0..8 {
            acc.record(case, "path_pdf", cpu_pdf[k], gpu_out[base + 37 + k]);
        }
    }
    Ok(acc.finish())
}

/// Floats of one case in the kernel's output: hit flag, free path, direction, 8 Stokes vectors
/// and 8 path densities.
const SCATTER_OUT_FLOATS: usize = 45;

/// Runs `scatter_or_extinguish_main` over `cases` and returns its output floats.
fn dispatch_scatter_cases(
    ctx: &crate::renderer::gpu::GpuContext,
    cases: &[ScatterOrExtinguishCase],
) -> SelfCheck<Vec<f32>> {
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "scatter in",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "scatter out",
        total * SCATTER_OUT_FLOATS,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "scatter_or_extinguish_main",
        SHADER_SRC,
        "scatter_or_extinguish_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "scatter bind group",
        &pipeline,
        &[(34, &in_buf), (35, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("scattering::run_tensors")?;
    ctx.checked_readback(
        &out_buf,
        total * SCATTER_OUT_FLOATS,
        "scattering::run_tensors",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_bank_has_both_outcomes() {
        // Anti-vacuous guard: the bank must hold scattered and unscattered cases, so a GPU
        // that always answers one branch cannot pass.
        let cases = build_scatter_cases();
        let scattered = cases
            .iter()
            .filter(|case| cpu_scatter_or_extinguish(case).0)
            .count();
        assert!(scattered > 0, "no case scatters");
        assert!(scattered < cases.len(), "every case scatters");
    }

    /// What one forced case answered.
    #[derive(Clone, Copy)]
    struct ForcedRow {
        g: f32,
        hit: bool,
        dir: [f32; 3],
        densities: [f32; 8],
    }

    /// The hostile asymmetries the forced bank must hold, each on its own.
    const HOSTILE: [(&str, f32); 7] = [
        ("NaN", f32::NAN),
        ("+inf", f32::INFINITY),
        ("-inf", f32::NEG_INFINITY),
        ("+1", 1.0),
        ("-1", -1.0),
        ("+5", 5.0),
        ("-5", -5.0),
    ];

    /// The failures of the forced bank: a hostile class without a row, and every row that did
    /// not scatter, has a direction off unit length by more than `1e-5`, or a density that is
    /// not finite.
    fn forced_scatter_failures(rows: &[ForcedRow]) -> Vec<String> {
        let mut failures = Vec::new();
        for (label, g) in HOSTILE {
            let of_class: Vec<&ForcedRow> = rows
                .iter()
                .filter(|row| {
                    if g.is_nan() {
                        row.g.is_nan()
                    } else {
                        row.g.to_bits() == g.to_bits()
                    }
                })
                .collect();
            if of_class.is_empty() {
                failures.push(format!("{label}: no case"));
            }
            for row in of_class {
                let length_error = (Vec3::from_array(row.dir).length() - 1.0).abs();
                if !row.hit {
                    failures.push(format!("{label}: no scatter"));
                } else if length_error.is_nan() || length_error > 1e-5 {
                    failures.push(format!("{label}: direction {:?}", row.dir));
                } else if !row.densities.iter().all(|density| density.is_finite()) {
                    failures.push(format!("{label}: densities {:?}", row.densities));
                }
            }
        }
        failures
    }

    fn cpu_forced_rows() -> Vec<ForcedRow> {
        scatter_extreme_asymmetry_cases()
            .iter()
            .map(|case| {
                let (hit, _, dir, _, densities) = cpu_scatter_or_extinguish(case);
                ForcedRow {
                    g: case.g,
                    hit,
                    dir,
                    densities,
                }
            })
            .collect()
    }

    /// Every ray of every hostile asymmetry scatters into a
    /// unit direction with finite densities, so the GPU comparison has a real value to match.
    /// Fails on one missed scatter, a direction off unit length by `5e-5`, or a hostile value
    /// missing from the bank. The general grid keeps its own surviving rays.
    #[test]
    fn every_extreme_asymmetry_case_scatters_with_a_unit_direction() {
        let rows = cpu_forced_rows();
        assert_eq!(forced_scatter_failures(&rows), [] as [String; 0]);

        let mut one_miss = rows.clone();
        one_miss[0].hit = false;
        assert_eq!(forced_scatter_failures(&one_miss), ["NaN: no scatter"]);

        let mut long = rows.clone();
        let last = long.len() - 1;
        long[last].dir = [0.0, 0.0, 1.000_05];
        assert_eq!(forced_scatter_failures(&long).len(), 1);

        for (label, g) in HOSTILE {
            let without: Vec<ForcedRow> = rows
                .iter()
                .copied()
                .filter(|row| row.g.to_bits() != g.to_bits())
                .collect();
            assert_eq!(
                forced_scatter_failures(&without),
                [format!("{label}: no case")]
            );
        }

        let survived = build_general_scatter_cases()
            .iter()
            .map(cpu_scatter_or_extinguish)
            .filter(|(hit, _, _, _, densities)| {
                !hit && densities.iter().all(|density| density.is_finite())
            })
            .count();
        assert!(survived > 0, "the general grid keeps rays that survive");
    }

    /// The kernel answers the forced bank by the same rule.
    /// Fails when the WGSL clamp lets a hostile asymmetry through or a ray does not scatter.
    #[test]
    fn the_kernel_scatters_every_extreme_asymmetry_case() {
        let name = "the_kernel_scatters_every_extreme_asymmetry_case";
        let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
            return;
        };
        let cases = scatter_extreme_asymmetry_cases();
        let out = dispatch_scatter_cases(&ctx, &cases).expect("the forced bank ran");
        let rows: Vec<ForcedRow> = cases
            .iter()
            .zip(out.as_chunks::<SCATTER_OUT_FLOATS>().0)
            .map(|(case, floats)| ForcedRow {
                g: case.g,
                hit: floats[0].to_bits() == 1.0f32.to_bits(),
                dir: [floats[2], floats[3], floats[4]],
                densities: std::array::from_fn(|k| floats[37 + k]),
            })
            .collect();
        assert_eq!(rows.len(), cases.len());
        assert_eq!(forced_scatter_failures(&rows), [] as [String; 0]);
    }
}
