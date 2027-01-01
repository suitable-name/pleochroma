//! Tier 2 check for the shipped `nee_contribution_hg_scatter` (called through
//! `shaders/nee_probe.wgsl` on the megakernel's own bindings): the comparison is on the XYZ the
//! scattering event folds into `nee_xyz`, i.e. the per-channel deposit integrated with the
//! spectral-MIS family weights of the `path_pdf`/`compat` in force at that event.

use glam::Vec3;

use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            EnvironmentSource, FacetFinish, build_plane_soa, integrate_channels_to_xyz_families,
            scattering::{NeeContext, NeeScatterPoint, ShadowAlphas, nee_contribution_hg_scatter},
        },
    },
    renderer::{
        buffers::{GpuGemMaterial, encode_facet_finishes},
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

/// One input case for the nee hg scatter check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NeeHgScatterCase {
    scatter_point: [f32; 3],
    n_inside_hero: f32,
    scatter_dir_in: [f32; 3],
    g: f32,
    rng_seed: u32,
    bounce: u32,
    /// `optics::materials::GemMaterial::scattering_sigma_s`, the SAME
    /// quantity `maybe_scatter_or_extinguish`'s survive branch uses.
    sigma_s: f32,
    /// `optics::materials::GemMaterial::absorption_path_scale`.
    absorption_path_scale: f32,
    /// `1` marks every one of the cube's six exit facets
    /// [`crate::optics::raytracer::FacetFinish::Frosted`] (see
    /// [`accumulate_nee_hg_cpu_results`]) so
    /// `nee_contribution_hg_scatter`'s frosted-exit skip fires regardless of which facet
    /// the sampled shadow ray actually hits; `0` leaves every facet
    /// [`crate::optics::raytracer::FacetFinish::Polished`] (the CPU function's default).
    frosted_exit: u32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
    /// `optics::absorption::channel_absorption_alphas_solved`'s per-channel
    /// output, the same array `maybe_scatter_or_extinguish` reads. The shadow ray pays
    /// exactly this array whatever direction it takes: the CPU driver passes it as
    /// `ShadowAlphas::Fixed` (an isotropic medium's direction-independent coefficients),
    /// the WGSL kernel takes it as its explicit `alphas` input. The anisotropic
    /// re-evaluation at the shadow direction (`ShadowAlphas::AssignedMode`) is the
    /// megakernel's `segment_alpha_values` path, covered by the CPU unit tests and
    /// the frame-level equivalence harness, not by this per-function check.
    alphas: [f32; 8],
    lambdas: [f32; 8],
    stokes: [[f32; 4]; 8],
    /// Per-channel path density at the scattering event (`try_scatter_step`'s `path_pdf`).
    path_pdf: [f32; 8],
    /// Per-channel MIS family bitmasks at the scattering event (`try_scatter_step`'s
    /// `compat`, widened to `u32` for the GPU).
    compat: [u32; 8],
}

const _: () = assert!(size_of::<NeeHgScatterCase>() == 320);

const NEE_HG_ULP_BUDGET: u32 = 64;
const NEE_HG_ABS_FLOOR: f32 = 1e-4;

fn build_nee_hg_cases() -> Vec<NeeHgScatterCase> {
    let mut cases = Vec::new();
    let points = [
        Vec3::ZERO,
        Vec3::new(0.2, -0.3, 0.1),
        Vec3::new(-0.4, 0.2, 0.3),
    ];
    let dirs_in = [
        Vec3::Z,
        Vec3::new(0.3, 0.9, 0.1).normalize(),
        Vec3::new(-0.7, -0.1, 0.5).normalize(),
    ];
    let gs = [-0.6f32, 0.0, 0.4, 0.8];
    let n_heroes = [1.33f32, 1.5, 1.77];
    let seeds = [42u32, 9999, 123_456];
    let bounces = [0u32, 1, 3];
    let lambdas: [f32; 8] = std::array::from_fn(|k| (k as f32).mul_add(45.0, 400.0));
    let stokes: [[f32; 4]; 8] = std::array::from_fn(|k| {
        [
            (k as f32).mul_add(0.1, 1.0),
            (k as f32) * 0.05,
            -(k as f32) * 0.03,
            0.01,
        ]
    });
    // Spectral-MIS inputs: uniform densities, a ramp, and an uneven set, each paired
    // with either the full family or a +-1 neighbour band per channel, so the family
    // weights differ from 1 and from each other.
    let path_pdf_sets: [[f32; 8]; 3] = [
        [1.0; 8],
        std::array::from_fn(|k| (k as f32).mul_add(0.11, 0.3)),
        [0.5, 0.2, 1.0, 0.05, 0.7, 0.3, 0.9, 0.15],
    ];
    let compat_sets: [[u32; 8]; 2] = [
        [0xFF; 8],
        std::array::from_fn(|k| {
            (0..8usize)
                .filter(|j| j.abs_diff(k) <= 1)
                .fold(0, |m, j| m | (1 << j))
        }),
    ];

    // Medium-transmittance and frosted-exit-skip inputs, cycled by case index rather than
    // crossed with the axes above. This keeps the case count small while still covering
    // lossless, unit-scale and polished cases alongside absorbing, scattering and frosted ones.
    let sigma_s_values = [0.0f32, 0.4, 1.2];
    let path_scale_values = [1.0f32, 1.6];
    let alpha_sets: [[f32; 8]; 3] = [
        [0.0; 8],
        std::array::from_fn(|k| (k as f32).mul_add(0.02, 0.05)),
        std::array::from_fn(|k| (k as f32).mul_add(-0.01, 0.15)),
    ];

    let mut i: usize = 0;
    for &p in &points {
        for &d in &dirs_in {
            for &g in &gs {
                for &n_hero in &n_heroes {
                    for &s in &seeds {
                        for &b in &bounces {
                            let sigma_s = sigma_s_values[i % sigma_s_values.len()];
                            let absorption_path_scale =
                                path_scale_values[i % path_scale_values.len()];
                            let alphas = alpha_sets[i % alpha_sets.len()];
                            // Every seventh case exercises the frosted-exit
                            // skip; the rest stay polished.
                            let frosted_exit = u32::from(i.is_multiple_of(7));
                            let path_pdf = path_pdf_sets[(i / 7) % path_pdf_sets.len()];
                            let compat = compat_sets[(i / 5) % compat_sets.len()];
                            cases.push(NeeHgScatterCase {
                                scatter_point: p.to_array(),
                                n_inside_hero: n_hero,
                                scatter_dir_in: d.to_array(),
                                g,
                                rng_seed: s,
                                bounce: b,
                                sigma_s,
                                absorption_path_scale,
                                frosted_exit,
                                _pad0: 0.0,
                                _pad1: 0.0,
                                _pad2: 0.0,
                                alphas,
                                lambdas,
                                stokes,
                                path_pdf,
                                compat,
                            });
                            i += 1;
                        }
                    }
                }
            }
        }
    }
    cases
}

/// What every dispatch of the NEE bank shares: the pipeline, the `params` uniform, the cube's
/// planes and the HDR map.
struct ProbeScene<'a> {
    pipeline: &'a wgpu::ComputePipeline,
    params_buf: &'a wgpu::Buffer,
    planes_buf: &'a wgpu::Buffer,
    gpu_data: &'a HdrEnvGpuData,
}

impl ProbeScene<'_> {
    /// Runs `cases`, which share `sigma_s`, `absorption_path_scale` and `frosted_exit`, through
    /// the shipped `nee_contribution_hg_scatter`: the material holds the first two, the facet
    /// finishes of the cube's six planes (all frosted, or all polished) the third. Three floats
    /// per case come back (the XYZ increment).
    fn dispatch(
        &self,
        ctx: &crate::renderer::gpu::GpuContext,
        cases: &[NeeHgScatterCase],
    ) -> SelfCheck<Vec<f32>> {
        let first = cases[0];
        let mut material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
        material.scattering_sigma_s = first.sigma_s;
        material.absorption_path_scale = first.absorption_path_scale;
        let gpu_material = GpuGemMaterial::encode(&material);
        let material_buf = compute::upload(
            &ctx.device,
            "nee hg material",
            std::slice::from_ref(&gpu_material),
            wgpu::BufferUsages::STORAGE,
        );
        let finishes: &[FacetFinish] = if first.frosted_exit != 0 {
            &[FacetFinish::Frosted; 6]
        } else {
            &[]
        };
        let finishes_buf = compute::upload(
            &ctx.device,
            "nee hg facet finishes",
            &encode_facet_finishes(finishes, 6),
            wgpu::BufferUsages::STORAGE,
        );
        let total = cases.len();
        let in_buf = compute::upload(&ctx.device, "nee hg in", cases, wgpu::BufferUsages::STORAGE);
        let out_buf = compute::zeroed_buffer::<f32>(
            &ctx.device,
            "nee hg out",
            total * 3,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let mut bindings = vec![
            (1, self.params_buf),
            (2, &material_buf),
            (3, self.planes_buf),
            (8, &finishes_buf),
            (76, &in_buf),
            (77, &out_buf),
            (CIE_TABLES_BINDING, &ctx.cie_tables),
        ];
        bindings.extend(super::hdr_bindings(self.gpu_data));
        let bind_group =
            compute::bind_buffers(&ctx.device, "nee hg bind group", self.pipeline, &bindings);
        let workgroups = u32::try_from(total)
            .expect("the case count fits u32")
            .div_ceil(64);
        compute::dispatch_and_wait(
            &ctx.device,
            &ctx.queue,
            self.pipeline,
            &bind_group,
            (workgroups, 1, 1),
        )
        .in_check("nee::hg_scatter")?;
        ctx.checked_readback(&out_buf, total * 3, "nee::hg_scatter")
    }
}

/// Runs the Tier 2 check for [`nee_contribution_hg_scatter`].
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a dispatch or a readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches, or if
/// no case deposits any light on the CPU side.
pub fn run_nee_hg_scatter(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<NeeHgScatterCase>> {
    let map = synthetic_test_map();
    let gpu_data = HdrEnvGpuData::upload(&ctx.device, &map)?;
    let cases = build_nee_hg_cases();
    let total = cases.len();

    let cube_planes = [
        GpuFacetPlane::new(Vec3::X, -1.0),
        GpuFacetPlane::new(Vec3::NEG_X, -1.0),
        GpuFacetPlane::new(Vec3::Y, -1.0),
        GpuFacetPlane::new(Vec3::NEG_Y, -1.0),
        GpuFacetPlane::new(Vec3::Z, -1.0),
        GpuFacetPlane::new(Vec3::NEG_Z, -1.0),
    ];
    let planes_buf = compute::upload(
        &ctx.device,
        "nee hg planes",
        &cube_planes,
        wgpu::BufferUsages::STORAGE,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "nee_hg_scatter_main",
        &super::probe_source(),
        "nee_hg_scatter_main",
    );
    let params_buf =
        super::upload_probe_params(&ctx.device, &super::probe_params(EnvRotation::IDENTITY));
    let scene = ProbeScene {
        pipeline: &pipeline,
        params_buf: &params_buf,
        planes_buf: &planes_buf,
        gpu_data: &gpu_data,
    };

    // The shipped function reads `scattering_sigma_s` and `absorption_path_scale` from `material`
    // and the frosted-exit verdict from `facet_finishes`, so the cases that share a value of the
    // three are one dispatch, and the results go back to their slots.
    let mut groups: Vec<((u32, u32, u32), Vec<usize>)> = Vec::new();
    for (idx, case) in cases.iter().enumerate() {
        let key = (
            case.sigma_s.to_bits(),
            case.absorption_path_scale.to_bits(),
            case.frosted_exit,
        );
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(idx),
            None => groups.push((key, vec![idx])),
        }
    }
    let mut gpu_out = vec![0.0f32; total * 3];
    for (_, members) in &groups {
        let part: Vec<NeeHgScatterCase> = members.iter().map(|&idx| cases[idx]).collect();
        let out = scene.dispatch(ctx, &part)?;
        for (slot, &idx) in members.iter().enumerate() {
            gpu_out[idx * 3..idx * 3 + 3].copy_from_slice(&out[slot * 3..slot * 3 + 3]);
        }
    }

    let plane_soa = build_plane_soa(&cube_planes);
    let nee_ctx = NeeContext {
        environment: EnvironmentSource::hdr(&map),
        plane_soa: &plane_soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: true,
        edge_band: None,
        sun_key_dir: None,
        // Every case of the bank traces the wavelengths the case builder fills in.
        spectral_bases: std::array::from_fn(|k| {
            crate::renderer::env_map::SpectralBasis::at((k as f32).mul_add(45.0, 400.0))
        }),
    };

    let mut acc = UlpAccumulator::new("nee_hg_scatter", NEE_HG_ULP_BUDGET, NEE_HG_ABS_FLOOR);
    accumulate_nee_hg_cpu_results(&cases, &nee_ctx, &gpu_out, &mut acc);
    Ok(acc.finish())
}

/// Runs the real CPU [`nee_contribution_hg_scatter`] for every case, integrates its
/// deposit to XYZ exactly as `try_scatter_step` does (hero channel 0, the case's
/// `path_pdf` and `compat`), and records each XYZ component's CPU-vs-GPU comparison into
/// `acc`. Split out of [`run_nee_hg_scatter`] to keep that function short.
fn accumulate_nee_hg_cpu_results(
    cases: &[NeeHgScatterCase],
    nee_ctx: &NeeContext<'_>,
    gpu_out: &[f32],
    acc: &mut UlpAccumulator<NeeHgScatterCase>,
) {
    // Same six-facet cube `run_nee_hg_scatter`'s GPU side probes; marking
    // every facet `Frosted` (rather than trying to predict which one a given case's
    // shadow ray actually exits through) guarantees the skip fires whenever the
    // per-case `frosted_exit` flag is set, matching `frosted_exit: u32` driving the
    // WGSL twin's own skip (see `NeeHgScatterCase::frosted_exit`'s doc comment).
    let all_frosted = [FacetFinish::Frosted; 6];
    let mut non_zero_deposits = 0usize;
    for (idx, case) in cases.iter().enumerate() {
        let mut cpu_deposit = [0.0f32; 8];
        let stokes_cpu: [StokesVector; 8] = std::array::from_fn(|k| {
            StokesVector::new(
                case.stokes[k][0],
                case.stokes[k][1],
                case.stokes[k][2],
                case.stokes[k][3],
            )
        });
        let facet_finishes: &[FacetFinish] = if case.frosted_exit != 0 {
            &all_frosted
        } else {
            &[]
        };
        nee_contribution_hg_scatter(
            &NeeScatterPoint {
                nee: *nee_ctx,
                n_inside_hero: case.n_inside_hero,
                scatter_point: Vec3::from_array(case.scatter_point),
                scatter_dir_in: Vec3::from_array(case.scatter_dir_in),
                rng_seed: case.rng_seed,
                bounce: case.bounce,
                shadow_alphas: ShadowAlphas::Fixed(&case.alphas),
                facet_finishes,
            },
            &case.lambdas,
            case.g,
            &stokes_cpu,
            &mut cpu_deposit,
            case.sigma_s,
            case.absorption_path_scale,
        );
        let compat: [u8; 8] = std::array::from_fn(|k| {
            u8::try_from(case.compat[k]).expect("family masks cover eight channels")
        });
        let cpu_xyz = integrate_channels_to_xyz_families(
            &cpu_deposit,
            &case.lambdas,
            &case.path_pdf,
            0,
            compat,
        );
        if cpu_xyz != Vec3::ZERO {
            non_zero_deposits += 1;
        }
        let base = idx * 3;
        for (offset, component, cpu) in [
            (0, "x", cpu_xyz.x),
            (1, "y", cpu_xyz.y),
            (2, "z", cpu_xyz.z),
        ] {
            acc.record(case, component, cpu, gpu_out[base + offset]);
        }
    }
    // A bank whose CPU deposits are mostly zero compares zero with zero and proves little: a
    // tenth of the cases (the frosted-exit seventh, misses and total internal reflections take
    // the rest) has to put light into the pixel.
    assert!(
        non_zero_deposits * 10 >= cases.len(),
        "only {non_zero_deposits} of the {} NEE scatter cases deposit light on the CPU side",
        cases.len()
    );
}
