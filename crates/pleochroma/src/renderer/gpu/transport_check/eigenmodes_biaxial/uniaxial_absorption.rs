//! Interior absorption of a biaxial stone whose absorption has no beta band set.
//!
//! Such a stone's absorption tensor is the two-coefficient `AbsorptionTensor::uniaxial(o, e)`.
//! The megakernel still takes the biaxial mode field (the eigen polarization of the biaxial
//! indicatrix) for it, with the ordinary coefficient standing in for the middle one
//! Both surface schedules and zoned and unzoned absorption share the segment geometry.
//! The reference resolves each wavelength's field independently against its tensor.
//!
//! The probe is appended to the generated megakernel source, as `tool_check` does, so the check
//! calls the production hoist and the production alpha function on the production `material`
//! binding. A gate that sent this stone to the uniaxial mode field would give another
//! eigen polarization between and around the optic axes, so `o != e` makes the two rules
//! differ; `the_bank_tells_the_biaxial_field_from_the_uniaxial_approximation` pins that.

use glam::Vec3;

use crate::{
    optics::{
        absorption::AbsorptionBand,
        birefringence::{AbsorptionTensor3, BiaxialIndicatrix, assigned_mode_alpha},
        materials::GemMaterial,
        raytracer::spectral_absorption,
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams},
        gpu::{
            compute,
            self_check_error::{InCheck, SelfCheck},
            transport_check::{UlpAccumulator, UlpCheckResult},
        },
    },
};

use super::biaxial_test_directions;

/// The generated megakernel unit the probe is appended to.
const MEGAKERNEL_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/spectral_transport.generated.wgsl"
));

/// The wavelengths of the eight channels; channel 0 is the hero. The probe kernel holds the same
/// literals.
const LAMBDAS: [f32; 8] = [450.0, 475.0, 500.0, 525.0, 550.0, 575.0, 600.0, 625.0];

/// The probe kernel. Bindings 1 and 2 are the megakernel's own `params` and `material`; 90 and 91
/// are the probe's.
const PROBE_WGSL: &str = "
struct UniaxialAbsorptionCase {
    k: vec3<f32>,
    is_extraordinary: u32,
}

@group(0) @binding(90) var<storage, read> ua_cases: array<UniaxialAbsorptionCase>;
// Eight floats per case: the absorption coefficient of each channel.
@group(0) @binding(91) var<storage, read_write> ua_out: array<f32>;

@compute @workgroup_size(64)
fn uniaxial_absorption_biaxial_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&ua_cases)) {
        return;
    }
    let c = ua_cases[idx];
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        RAY_LAMBDAS[k] = 450.0 + 25.0 * f32(k);
    }
    let rc = transport_hoist_ray_constants(HOIST_ALL);
    let alpha = segment_alpha_values(c.k, c.is_extraordinary != 0u, rc);
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        ua_out[idx * 8u + k] = alpha[k >> 2u][k & 3u];
    }
}
";

/// One input case for the uniaxial-absorption check: a wave normal and the eigenmode.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UniaxialAbsorptionBiaxialCase {
    k: [f32; 3],
    is_extraordinary: u32,
}

/// The kernel evaluates the same biaxial eigenvector solve as `assigned_mode_alpha_biaxial`, so
/// the budget is that bank's.
const UNIAXIAL_ABSORPTION_ULP_BUDGET: u32 = 1600;
const UNIAXIAL_ABSORPTION_ABS_FLOOR: f32 = 1e-5;

/// Topaz (biaxial, no beta band set) with an absorption that differs between the two rays at
/// every channel wavelength.
///
/// # Panics
///
/// Panics if the built-in "Topaz" is removed, or stops being biaxial.
fn test_material() -> GemMaterial {
    let mut material = GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Topaz")
        .expect("the uniaxial-absorption bank needs the built-in material Topaz");
    material.absorption.o_ray = vec![AbsorptionBand::new(500.0, 150.0, 2.0)];
    material.absorption.e_ray = vec![AbsorptionBand::new(550.0, 150.0, 0.5)];
    material.absorption.beta_ray = None;
    assert!(
        material.biaxial_indicatrix(LAMBDAS[0]).is_some(),
        "Topaz must be biaxial"
    );
    material
}

/// The wave normals: the generic sweep of the biaxial banks, and a sweep in the plane of the
/// alpha and gamma axes, which holds the optic axes, from one side of the gamma axis across it.
fn build_cases(indicatrix: &BiaxialIndicatrix) -> Vec<UniaxialAbsorptionBiaxialCase> {
    let gamma_axis = indicatrix.axes.z_axis;
    let mut normals = biaxial_test_directions(
        indicatrix.n_alpha,
        indicatrix.n_beta,
        indicatrix.n_gamma,
        gamma_axis,
    );
    for degrees in [
        -45.0f32, -30.0, -20.0, -10.0, 0.0, 10.0, 20.0, 30.0, 45.0, 60.0, 75.0,
    ] {
        let angle = degrees.to_radians();
        let normal = indicatrix.axes.z_axis * angle.cos() + indicatrix.axes.x_axis * angle.sin();
        normals.push(normal);
    }
    let mut cases = Vec::new();
    for normal in normals {
        for is_extraordinary in [false, true] {
            cases.push(UniaxialAbsorptionBiaxialCase {
                k: normal.to_array(),
                is_extraordinary: u32::from(is_extraordinary),
            });
        }
    }
    cases
}

/// The independently reapplied biaxial field against each channel's uniaxial tensor.
fn cpu_alphas(material: &GemMaterial, case: &UniaxialAbsorptionBiaxialCase) -> [f32; 8] {
    std::array::from_fn(|k| {
        let indicatrix = material
            .biaxial_indicatrix(LAMBDAS[k])
            .expect("test_material is biaxial");
        let e_hat =
            indicatrix.assigned_mode_e_field(Vec3::from_array(case.k), case.is_extraordinary != 0);
        let tensor = AbsorptionTensor3::uniaxial(
            spectral_absorption(&material.absorption.o_ray, LAMBDAS[k]),
            spectral_absorption(&material.absorption.e_ray, LAMBDAS[k]),
            indicatrix.axes.z_axis,
        );
        assigned_mode_alpha(&tensor, e_hat)
    })
}

/// Runs the uniaxial-absorption check of a biaxial stone against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches, or if
/// the built-in "Topaz" is no longer a biaxial material.
pub fn run_uniaxial_absorption_biaxial(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<UniaxialAbsorptionBiaxialCase>> {
    let material = test_material();
    let indicatrix = material
        .biaxial_indicatrix(LAMBDAS[0])
        .expect("test_material is biaxial");
    let cases = build_cases(&indicatrix);
    let total = cases.len();

    let device = &ctx.device;
    let params = GpuTransportParams::new(
        0,
        1,
        0,
        0,
        0.0,
        crate::renderer::buffers::StudioLight::NONE,
        [1.0; 3],
    );
    let params_buf = compute::upload(
        device,
        "uniaxial absorption params",
        std::slice::from_ref(&params),
        wgpu::BufferUsages::UNIFORM,
    );
    let gpu_material = GpuGemMaterial::encode(&material);
    let material_buf = compute::upload(
        device,
        "uniaxial absorption material",
        std::slice::from_ref(&gpu_material),
        wgpu::BufferUsages::STORAGE,
    );
    let in_buf = compute::upload(
        device,
        "uniaxial absorption in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        device,
        "uniaxial absorption out",
        total * 8,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let source = format!("{MEGAKERNEL_SRC}\n{PROBE_WGSL}");
    let pipeline = compute::create_compute_pipeline(
        device,
        "uniaxial_absorption_biaxial_main",
        &source,
        "uniaxial_absorption_biaxial_main",
    );
    let bind_group = compute::bind_buffers(
        device,
        "uniaxial absorption bind group",
        &pipeline,
        &[
            (1, &params_buf),
            (2, &material_buf),
            (90, &in_buf),
            (91, &out_buf),
        ],
    );
    let workgroups = u32::try_from(total)
        .expect("the case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("eigenmodes_biaxial::uniaxial_absorption")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(
        &out_buf,
        total * 8,
        "eigenmodes_biaxial::uniaxial_absorption",
    )?;

    let mut acc = UlpAccumulator::new(
        "uniaxial_absorption_biaxial",
        UNIAXIAL_ABSORPTION_ULP_BUDGET,
        UNIAXIAL_ABSORPTION_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_alphas(&material, case);
        for (channel, &cpu_alpha) in cpu.iter().enumerate() {
            acc.record(case, "alpha", cpu_alpha, gpu_out[idx * 8 + channel]);
        }
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::birefringence::assigned_mode_e_field_uniaxial;

    /// The cases separate the biaxial mode field from the uniaxial approximation, so a kernel
    /// that took the uniaxial field for this stone would miss the CPU reference by more than the
    /// bank's budget somewhere.
    #[test]
    fn the_bank_tells_the_biaxial_field_from_the_uniaxial_approximation() {
        let mut material = test_material();
        let n = material.dispersion.evaluate(LAMBDAS[0]);
        material.dispersion = crate::optics::dispersion::DispersionModel::Cauchy {
            a: n,
            b: 0.0,
            c: 0.0,
        };
        material.biaxial_principal_dispersion = None;
        let fixed = |lambda| {
            let frame = material.biaxial_indicatrix(lambda).expect("fixed frame");
            [frame.n_alpha, frame.n_beta, frame.n_gamma].map(f32::to_bits)
        };
        assert!(
            LAMBDAS
                .into_iter()
                .all(|lambda| fixed(lambda) == fixed(LAMBDAS[0]))
        );
        let indicatrix = material
            .biaxial_indicatrix(LAMBDAS[0])
            .expect("test_material is biaxial");
        let ordinary_hero = material.dispersion.evaluate(LAMBDAS[0]);
        let extra_hero = material.extraordinary_index_at(LAMBDAS[0], ordinary_hero);
        let c_axis = indicatrix.axes.z_axis;
        let mut widest = 0.0f32;
        for case in build_cases(&indicatrix) {
            let biaxial = cpu_alphas(&material, &case);
            let e_hat = assigned_mode_e_field_uniaxial(
                Vec3::from_array(case.k),
                c_axis,
                case.is_extraordinary != 0,
                ordinary_hero,
                extra_hero,
            );
            for (k, &biaxial_alpha) in biaxial.iter().enumerate() {
                let tensor = AbsorptionTensor3::uniaxial(
                    spectral_absorption(&material.absorption.o_ray, LAMBDAS[k]),
                    spectral_absorption(&material.absorption.e_ray, LAMBDAS[k]),
                    c_axis,
                );
                let uniaxial_alpha = assigned_mode_alpha(&tensor, e_hat);
                widest = widest.max((biaxial_alpha - uniaxial_alpha).abs());
            }
        }
        assert!(
            widest > 0.05,
            "the uniaxial field differs from the biaxial field by at most {widest}"
        );
    }
}
