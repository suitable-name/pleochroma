//! Tier 2 check for the shipped `nee_contribution_ground` (called through
//! `shaders/nee_probe.wgsl` on the megakernel's own bindings): the next-event estimate of a ground
//! (frosted) facet event, the one the production frosted arm (`08d_arms_frosted_tir_uni_entry`)
//! deposits into the ray's radiance. The comparison is on the eight per-channel deposits.
//!
//! The probe builds the ground context with the shipped `ground_ctx_new` and the shipped
//! `ground_albedo` lookup (the table rides at the end of `dist_func`), so the context, the
//! light sample, the lobe evaluation and the MIS weight are all the production code.

use glam::Vec3;

use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{
        polarization::StokesVector,
        raytracer::{
            EnvironmentSource, build_plane_soa,
            scattering::NeeContext,
            surface::{
                GgxLobe, GroundCtx, GroundInterface, GroundParams,
                ground::{GroundNee, nee_contribution_ground},
            },
        },
    },
    renderer::{
        env_map::EnvRotation,
        env_map_gpu::HdrEnvGpuData,
        gpu::{
            cie_tables::CIE_TABLES_BINDING,
            compute,
            self_check_error::{InCheck, SelfCheck},
            transport_check::{UlpAccumulator, UlpCheckResult},
        },
    },
};

use super::synthetic_test_map;

/// One input case for the ground NEE check: the ground event (`ground_ctx_new`'s inputs), the
/// branch the light is evaluated for, and the ray state the deposit scales with.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NeeGroundCase {
    normal: [f32; 3],
    alpha_x: f32,
    k_in: [f32; 3],
    alpha_y: f32,
    across: [f32; 3],
    has_across: u32,
    origin: [f32; 3],
    /// `1` evaluates the reflection branch, `0` the transmission branch.
    is_refl: u32,
    n1: f32,
    n2: f32,
    cos_i: f32,
    sin2_t: f32,
    rng_seed: u32,
    bounce: u32,
    _pad0: f32,
    _pad1: f32,
    lambdas: [f32; 8],
    stokes: [[f32; 4]; 8],
}

const _: () = assert!(size_of::<NeeGroundCase>() == 256);

/// The deposit chains a distribution sample, a lobe evaluation (a table lookup, a GGX density and
/// a Fresnel term) and a balance heuristic, each within its own budget in the other banks.
const NEE_GROUND_ULP_BUDGET: u32 = 128;
const NEE_GROUND_ABS_FLOOR: f32 = 1e-4;

/// The names of the eight deposits in a failure report.
const DEPOSIT_NAMES: [&str; 8] = [
    "radiance[0]",
    "radiance[1]",
    "radiance[2]",
    "radiance[3]",
    "radiance[4]",
    "radiance[5]",
    "radiance[6]",
    "radiance[7]",
];

/// The case table: three lobes (round, anisotropic, sharp) on two interfaces (into and out of the
/// stone, the latter past the critical angle at the steepest incidence), three incidences, both
/// branches, three RNG seeds and two bounces.
fn build_nee_ground_cases() -> Vec<NeeGroundCase> {
    let normal = Vec3::new(0.2, 0.9, 0.3).normalize();
    let tangent = normal.cross(Vec3::X).normalize();
    let across = (tangent * 0.8 + normal.cross(tangent) * 0.6).normalize();
    // (alpha_x, alpha_y, has_across)
    let lobes = [
        (0.45f32, 0.45f32, false),
        (0.3, 0.6, true),
        (0.1, 0.1, false),
    ];
    let interfaces = [(1.0f32, 1.76f32), (1.76, 1.0)];
    let incidences = [0.9f32, 0.45, 0.2];
    let seeds = [42u32, 9999, 123_456];
    let bounces = [0u32, 3];
    let lambdas: [f32; 8] = std::array::from_fn(|k| (k as f32).mul_add(45.0, 400.0));
    let stokes: [[f32; 4]; 8] = std::array::from_fn(|k| {
        [
            (k as f32).mul_add(0.1, 1.0),
            (k as f32) * 0.05,
            -(k as f32) * 0.03,
            0.01,
        ]
    });
    let mut cases = Vec::new();
    for &(alpha_x, alpha_y, has_across) in &lobes {
        for &(n1, n2) in &interfaces {
            for &cos_i in &incidences {
                let sin_i = cos_i.mul_add(-cos_i, 1.0).sqrt();
                let k_in = (tangent * sin_i - normal * cos_i).normalize();
                let sin2_t = (n1 / n2) * (n1 / n2) * cos_i.mul_add(-cos_i, 1.0);
                for is_refl in [1u32, 0] {
                    for &rng_seed in &seeds {
                        for &bounce in &bounces {
                            cases.push(NeeGroundCase {
                                normal: normal.to_array(),
                                alpha_x,
                                k_in: k_in.to_array(),
                                alpha_y,
                                across: across.to_array(),
                                has_across: u32::from(has_across),
                                origin: Vec3::new(0.1, -0.2, 0.3).to_array(),
                                is_refl,
                                n1,
                                n2,
                                cos_i,
                                sin2_t,
                                rng_seed,
                                bounce,
                                _pad0: 0.0,
                                _pad1: 0.0,
                                lambdas,
                                stokes,
                            });
                        }
                    }
                }
            }
        }
    }
    cases
}

/// The cube of six planes the probe binds as `planes` (the shipped shadow probe is reachable
/// statically, so the binding exists; the check has no tools and never runs it).
fn cube_planes() -> [GpuFacetPlane; 6] {
    [
        GpuFacetPlane::new(Vec3::X, -1.0),
        GpuFacetPlane::new(Vec3::NEG_X, -1.0),
        GpuFacetPlane::new(Vec3::Y, -1.0),
        GpuFacetPlane::new(Vec3::NEG_Y, -1.0),
        GpuFacetPlane::new(Vec3::Z, -1.0),
        GpuFacetPlane::new(Vec3::NEG_Z, -1.0),
    ]
}

/// Runs `nee_ground_main` over `cases`: eight deposits per case come back.
fn dispatch_gpu(
    ctx: &crate::renderer::gpu::GpuContext,
    gpu_data: &HdrEnvGpuData,
    cases: &[NeeGroundCase],
) -> SelfCheck<Vec<f32>> {
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "nee_ground_main",
        &super::probe_source(),
        "nee_ground_main",
    );
    let params_buf =
        super::upload_probe_params(&ctx.device, &super::probe_params(EnvRotation::IDENTITY));
    let planes_buf = compute::upload(
        &ctx.device,
        "nee ground planes",
        &cube_planes(),
        wgpu::BufferUsages::STORAGE,
    );
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "nee ground in",
        cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "nee ground out",
        total * 8,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let mut bindings = vec![
        (1, &params_buf),
        (3, &planes_buf),
        (78, &in_buf),
        (79, &out_buf),
        (CIE_TABLES_BINDING, &ctx.cie_tables),
    ];
    bindings.extend(super::hdr_bindings(gpu_data));
    let bind_group =
        compute::bind_buffers(&ctx.device, "nee ground bind group", &pipeline, &bindings);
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
    .in_check("nee::ground")?;
    ctx.checked_readback(&out_buf, total * 8, "nee::ground")
}

/// The CPU deposits of `case`: the real `nee_contribution_ground` on the same ground event.
fn cpu_deposits(case: &NeeGroundCase, nee_ctx: &NeeContext<'_>) -> [f32; 8] {
    let params = GroundParams {
        lobe: GgxLobe {
            alpha_x: case.alpha_x,
            alpha_y: case.alpha_y,
        },
        across: (case.has_across != 0).then(|| Vec3::from_array(case.across)),
    };
    let iface = GroundInterface {
        n1: case.n1,
        n2: case.n2,
        cos_i: case.cos_i,
        sin2_t: case.sin2_t,
    };
    let ground = GroundCtx::new(
        Vec3::from_array(case.normal),
        Vec3::from_array(case.k_in),
        params,
        iface,
    );
    let stokes: [StokesVector; 8] = std::array::from_fn(|k| {
        StokesVector::new(
            case.stokes[k][0],
            case.stokes[k][1],
            case.stokes[k][2],
            case.stokes[k][3],
        )
    });
    let mut radiance = [0.0f32; 8];
    nee_contribution_ground(
        &GroundNee {
            nee: *nee_ctx,
            ground: &ground,
            reflect: case.is_refl != 0,
            origin: Vec3::from_array(case.origin),
            lambdas: &case.lambdas,
            rng_seed: case.rng_seed,
            bounce: case.bounce,
        },
        &stokes,
        &mut radiance,
    );
    radiance
}

/// Runs the Tier 2 check for the ground NEE
/// ([`nee_contribution_ground`](crate::optics::raytracer::surface::ground::nee_contribution_ground)).
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches, or if
/// fewer than a tenth of the cases deposit any light on the CPU side.
pub fn run_nee_ground(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<NeeGroundCase>> {
    let map = synthetic_test_map();
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, &map)?;
    let cases = build_nee_ground_cases();
    let gpu_out = dispatch_gpu(ctx, &gpu_data, &cases)?;

    let plane_soa = build_plane_soa(&cube_planes());
    let nee_ctx = NeeContext {
        environment: EnvironmentSource::hdr(&map),
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: true,
        edge_band: None,
        sun_key_dir: None,
        // Every case of the bank traces the wavelengths `build_nee_ground_cases` fills in.
        spectral_bases: std::array::from_fn(|k| {
            crate::renderer::env_map::SpectralBasis::at((k as f32).mul_add(45.0, 400.0))
        }),
    };
    let mut acc = UlpAccumulator::new("nee_ground", NEE_GROUND_ULP_BUDGET, NEE_GROUND_ABS_FLOOR);
    let mut non_zero = 0usize;
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_deposits(case, &nee_ctx);
        if cpu.iter().any(|&v| v != 0.0) {
            non_zero += 1;
        }
        for (k, &name) in DEPOSIT_NAMES.iter().enumerate() {
            acc.record(case, name, cpu[k], gpu_out[idx * 8 + k]);
        }
    }
    // A bank whose CPU deposits are mostly zero compares zero with zero and proves little: the
    // light direction has to land on the evaluated side of the facet for a tenth of the cases.
    assert!(
        non_zero * 10 >= cases.len(),
        "only {non_zero} of the {} ground NEE cases deposit light on the CPU side",
        cases.len()
    );
    Ok(acc.finish())
}
