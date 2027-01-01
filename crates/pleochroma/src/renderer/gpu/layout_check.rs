//! The mandatory GPU struct-layout self-test.
//!
//! Uploads a populated [`GpuGemMaterial`], has `shaders/layout_echo.wgsl` echo every
//! field through to an independent output buffer, and compares the two buffers' raw
//! bytes.
//!
//! A hand-derived `#[repr(C)]` offset can look right and still disagree with what WGSL
//! computes. These tests do not trust the `offset_of!` comments in `renderer::buffers`; they
//! prove the layouts against the GPU itself.

use crate::{
    geometry::GpuFacetPlane,
    renderer::{
        buffers::{
            DispersionParams, GpuAbsorptionBand, GpuCameraParams, GpuGemMaterial, GpuRay,
            GpuTransportParams, GpuWavefrontParams, MAX_ABSORPTION_BANDS,
        },
        env_map_gpu::{GpuDistDims, GpuHdrEnvDims},
        gpu::{
            compute,
            frame::GpuReduceParams,
            self_check_error::{InCheck, SelfCheck},
        },
    },
};

// The echo units `build.rs` assembles from the echo shaders and the production struct
// declarations (`generate_echo_shaders`).
const SHADER_SRC: &str = include_str!(concat!(env!("OUT_DIR"), "/layout_echo.generated.wgsl"));
const PHASE1_SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/phase1_layout_echo.generated.wgsl"
));
const PHASE2_SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/phase2_layout_echo.generated.wgsl"
));

/// One byte-level disagreement between the input and echoed-output buffers.
#[derive(Debug, Clone, Copy)]
pub struct ByteMismatch {
    /// Offset.
    pub offset: usize,
    /// Expected.
    pub expected: u8,
    /// Actual.
    pub actual: u8,
}

/// Result of [`run`]: either every byte echoed back exactly, or the first N mismatches
/// (capped so a total layout mismatch doesn't dump 320 individual diagnostics).
#[derive(Debug, Clone)]
pub struct LayoutCheckResult {
    /// Input bytes.
    pub input_bytes: Vec<u8>,
    /// Output bytes.
    pub output_bytes: Vec<u8>,
    /// Mismatches found.
    pub mismatches: Vec<ByteMismatch>,
}

impl LayoutCheckResult {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.mismatches.is_empty()
    }
}

/// A small test index as the `u32` the GPU structs store.
fn small(index: usize) -> u32 {
    u32::try_from(index).expect("a small test index")
}

/// Builds a [`GpuGemMaterial`] with distinct, non-zero, non-symmetric values in every
/// field.
///
/// Distinct values keep a swap of two fields of the same size from hiding behind equal values.
/// The echo still cannot see a permutation of same-sized fields: it reads and writes through
/// one WGSL struct, so it detects a size mismatch and a field that lands on padding, not a
/// renamed or reordered field. Names and offsets of the shipped megakernel structs are pinned by
/// `shader_validation_layout_tests::the_megakernel_param_structs_match_the_rust_layouts`. Padding fields
/// are left zeroed (via
/// [`bytemuck::Zeroable::zeroed`]) and never touched again, so any padding byte that
/// comes back non-zero after the echo is itself evidence of a layout bug (a real field
/// landed where padding should be).
#[must_use]
pub fn sample_material() -> GpuGemMaterial {
    let mut m = GpuGemMaterial::zeroed_material();
    m.dispersion.model_type = crate::renderer::buffers::dispersion_model_type::SELLMEIER3;
    m.dispersion.param_a = [1.431_349, 0.650_547, 5.341_402, 0.0];
    m.dispersion.param_b = [0.00528, 0.01424, 325.015, 0.0];
    m.dispersion.param_c = [11.0, 12.0, 13.0, 14.0];
    m.dispersion.c_axis_and_birefringence = [0.1, 0.2, 0.3, -0.0081];
    m.dispersion.is_anisotropic = 1;
    m.dispersion.biaxial_delta_beta_alpha = 0.001_951;
    m.dispersion.has_biaxial_delta = 1;
    m.dispersion.a_axis_and_flag = [0.6, -0.48, 0.64, 1.0];

    m.crystal_system = crate::renderer::buffers::crystal_system::TRIGONAL;
    m.optical_character = crate::renderer::buffers::optical_character::UNIAXIAL_NEGATIVE;
    m.reserved_120 = 1;
    m.o_ray_band_count = 2;
    m.e_ray_band_count = 3;

    for (i, band) in m.o_ray_bands.iter_mut().enumerate() {
        *band = GpuAbsorptionBand {
            center_nm: 400.0 + i as f32,
            width_nm: 20.0 + i as f32,
            peak: (i as f32).mul_add(0.1, 1.0),
            // Alternating discriminant: proves the echo round-trips BOTH `shape`
            // values, not just whichever one happens to be the zeroed default.
            shape: small(i % 2),
        };
    }
    for (i, band) in m.e_ray_bands.iter_mut().enumerate() {
        *band = GpuAbsorptionBand {
            center_nm: 500.0 + i as f32,
            width_nm: 30.0 + i as f32,
            peak: (i as f32).mul_add(0.1, 2.0),
            shape: small((i + 1) % 2),
        };
    }
    // Distinct, non-zero, non-symmetric values for the scattering fields.
    m.scattering_sigma_s = 0.734;
    m.scattering_g = 0.417;
    m.edge_rounding_radius = 0.0512;

    // Distinct, non-zero, non-symmetric values for the beta-ray fields, same rationale
    // as every other field here.
    m.has_beta_ray = 1;
    m.beta_ray_band_count = 2;
    for (i, band) in m.beta_ray_bands.iter_mut().enumerate() {
        *band = GpuAbsorptionBand {
            center_nm: 600.0 + i as f32,
            width_nm: 40.0 + i as f32,
            peak: (i as f32).mul_add(0.1, 3.0),
            shape: small(i % 2),
        };
    }

    // A distinct, non-zero, non-1.0 value -- same rationale as every other field here
    // (and specifically != 1.0, since 1.0 is this field's semantically-meaningful
    // default and would not distinguish "echoed correctly" from "defaulted to
    // zeroed-then-reset").
    m.absorption_path_scale = 2.375;

    // Distinct, non-zero, non-symmetric values for the extraordinary-dispersion fields,
    // same rationale as every other field here.
    m.has_extraordinary_dispersion = 1;
    m.extraordinary_model_type = crate::renderer::buffers::dispersion_model_type::SELLMEIER3;
    m.extraordinary_param_a = [0.288_518, 1.095_099, 1.156_625, 0.0];
    m.extraordinary_param_b = [0.0, 0.010_210, 100.0, 0.0];

    // The two blocks appended after the zone table (the table itself stays zero here: it has
    // its own echo). Distinct values in every named field, padding and reserved words zero.
    let f = |base: f32, i: usize| (i as f32).mul_add(0.0625, base);
    m.biaxial_curves.types = [
        crate::renderer::buffers::dispersion_model_type::SELLMEIER3,
        crate::renderer::buffers::dispersion_model_type::CAUCHY,
        1,
        0,
    ];
    m.biaxial_curves.alpha_a = [0.61, 0.62, 0.63, 0.64];
    m.biaxial_curves.alpha_b = [0.71, 0.72, 0.73, 0.74];
    m.biaxial_curves.gamma_a = [0.81, 0.82, 0.83, 0.84];
    m.biaxial_curves.gamma_b = [0.91, 0.92, 0.93, 0.94];
    m.inclusions.header = [3, 1, 0x00C0_FFEE, 5];
    for (i, (dir, params)) in m
        .inclusions
        .fam_dir
        .iter_mut()
        .zip(m.inclusions.fam_params.iter_mut())
        .enumerate()
    {
        *dir = [f(0.1, i), f(0.2, i), f(0.3, i), f(0.0, i)];
        *params = [f(1.1, i), f(2.2, i), f(3.3, i), f(4.4, i)];
    }
    m.inclusions.haze = [0.456, 0.789, 0.0, 0.0];
    for (i, row) in m.inclusions.structure.iter_mut().enumerate() {
        *row = [f(5.5, i), f(6.6, i), f(7.7, i), f(8.8, i)];
    }
    m.inclusions.edge = [0.0321, 0.654, 0.0, 0.0];
    for (i, column) in m.inclusions.lattice.iter_mut().enumerate() {
        *column = [f(9.1, i), f(9.2, i), f(9.3, i), f(9.4, i)];
    }
    m.inclusions.scratch_up = [0.111, 0.222, 0.333, 1.0];
    m.inclusions.scratch_side = [0.444, 0.555, 0.666, 0.0];
    m
}

/// Trivial helper kept local to this module: `GpuGemMaterial` is `bytemuck::Zeroable`,
/// but spelling `<GpuGemMaterial as bytemuck::Zeroable>::zeroed()` at every call site
/// above would be noisier than this one-line wrapper.
trait ZeroedMaterial {
    fn zeroed_material() -> Self;
}
impl ZeroedMaterial for GpuGemMaterial {
    fn zeroed_material() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

/// Runs the struct-echo self-test against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails, or when the context recorded a GPU failure (a
/// rejected dispatch, such as a shader that fails validation or a binding-size error, leaves the
/// output zeroed: `GpuContext::acquire` replaces wgpu's panic with a sticky flag, and the
/// readback reads it).
///
/// # Panics
///
/// On a bug in this crate's shader/Rust struct correspondence at the WGSL-syntax level, which
/// this function does not recover from.
pub fn run(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let material = sample_material();
    let input_bytes = bytemuck::bytes_of(&material).to_vec();

    let pipeline = compute::create_compute_pipeline(&ctx.device, "layout_echo", SHADER_SRC, "main");

    let input_buf = compute::upload(
        &ctx.device,
        "layout_echo input",
        std::slice::from_ref(&material),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<GpuGemMaterial>(
        &ctx.device,
        "layout_echo output",
        1,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );

    let bind_group = compute::bind_buffers(
        &ctx.device,
        "layout_echo bind group",
        &pipeline,
        &[(0, &input_buf), (1, &output_buf)],
    );

    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run")?;

    let output: Vec<GpuGemMaterial> = ctx.checked_readback(&output_buf, 1, "layout_check::run")?;
    let output_bytes = bytemuck::bytes_of(&output[0]).to_vec();

    let mismatches = diff_bytes(&input_bytes, &output_bytes);

    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}

/// Shared byte-diff step for every echo test in this module: the first 32 mismatching byte
/// offsets, capped so a total layout mismatch doesn't dump hundreds of individual diagnostics.
fn diff_bytes(input_bytes: &[u8], output_bytes: &[u8]) -> Vec<ByteMismatch> {
    input_bytes
        .iter()
        .zip(output_bytes.iter())
        .enumerate()
        .filter_map(|(offset, (&expected, &actual))| {
            (expected != actual).then_some(ByteMismatch {
                offset,
                expected,
                actual,
            })
        })
        .take(32)
        .collect()
}

/// Generic single-struct echo test, shared by the three Phase-1 struct-layout self-tests
/// below ([`run_facet_plane`], [`run_camera_params`], [`run_ray`]). Uploads `sample` to a `read`-only storage binding, dispatches
/// `entry_point` from `PHASE1_SHADER_SRC` (which copies every named field into a
/// separate `read_write` storage binding), and diffs the raw bytes -- exactly
/// [`run`]'s mechanism, generalized over `T` since all four Phase-1 structs share the
/// same "one instance, one dispatch, compare bytes" shape.
///
/// # Panics
///
/// See [`run`]'s doc comment for the same rationale (a `wgpu` API-misuse panic here is
/// a bug in this crate's shader/Rust correspondence, not a runtime condition to recover
/// from).
fn run_echo<T: bytemuck::Pod + bytemuck::Zeroable>(
    ctx: &crate::renderer::gpu::GpuContext,
    entry_point: &str,
    in_binding: u32,
    out_binding: u32,
    sample: T,
) -> SelfCheck<LayoutCheckResult> {
    let input_bytes = bytemuck::bytes_of(&sample).to_vec();

    let pipeline =
        compute::create_compute_pipeline(&ctx.device, entry_point, PHASE1_SHADER_SRC, entry_point);

    let input_buf = compute::upload(
        &ctx.device,
        "phase1 layout_echo input",
        std::slice::from_ref(&sample),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<T>(
        &ctx.device,
        "phase1 layout_echo output",
        1,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );

    // Each of the four Phase-1 structs occupies its own fixed pair of binding slots in
    // `PHASE1_SHADER_SRC` (see that file's own doc comment) -- `wgpu`'s auto-inferred
    // bind group layout (`layout: None`) is scoped to exactly the bindings the chosen
    // `entry_point` references, so the bind group here must name the SAME slots that
    // entry point declared, not always (0, 1).
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "phase1 layout_echo bind group",
        &pipeline,
        &[(in_binding, &input_buf), (out_binding, &output_buf)],
    );

    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run_echo")?;

    let output: Vec<T> = ctx.checked_readback(&output_buf, 1, "layout_check::run_echo")?;
    let output_bytes = bytemuck::bytes_of(&output[0]).to_vec();
    let mismatches = diff_bytes(&input_bytes, &output_bytes);

    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}

/// Runs the Phase-1 [`GpuFacetPlane`] struct-echo self-test (`shaders/
/// phase1_layout_echo.wgsl`'s `echo_plane` entry point, bindings 0/1). See [`run_echo`].
///
/// # Errors
///
/// As [`run`].
pub fn run_facet_plane(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuFacetPlane {
        normal: [0.267_261, 0.534_522, 0.801_784],
        d: -0.732_051,
    };
    run_echo(ctx, "echo_plane", 0, 1, sample)
}

/// Runs the Phase-1 [`GpuCameraParams`] struct-echo self-test (`echo_camera` entry
/// point, bindings 2/3). See [`run_echo`].
///
/// # Errors
///
/// As [`run`].
pub fn run_camera_params(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuCameraParams {
        origin: [1.1, 2.2, 3.3],
        fov_tan: 0.4663,
        forward: [4.4, 5.5, 6.6],
        width: 800.0,
        right: [7.7, 8.8, 9.9],
        height: 600.0,
        up: [10.1, 11.2, 12.3],
        num_samples: 64,
    };
    run_echo(ctx, "echo_camera", 2, 3, sample)
}

/// Runs the Phase-1 [`GpuRay`] struct-echo self-test (`echo_ray` entry point, bindings
/// 4/5). See [`run_echo`].
///
/// # Errors
///
/// As [`run`].
pub fn run_ray(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuRay::new([0.1, 0.2, 0.3], [0.4, 0.5, 0.6]);
    run_echo(ctx, "echo_ray", 4, 5, sample)
}

/// Tier 1 struct-layout echo test for `renderer::buffers::facet_finish`'s `array<u32>` upload.
///
/// Uses `echo_facet_finishes` (bindings 8/9 of `PHASE1_SHADER_SRC`). The finishes live in a
/// separate storage buffer parallel to `planes`, rather than widening `GpuFacetPlane`. The
/// test checks what the GPU does with the bytes, including that a multi-element
/// `array<u32>` round-trips index for index.
///
/// # Errors
///
/// As [`run`].
pub fn run_facet_finish(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample: Vec<u32> = vec![0, 1, 0, 1, 1, 0, 1, 0];
    let input_bytes = bytemuck::cast_slice(&sample).to_vec();

    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "echo_facet_finishes",
        PHASE1_SHADER_SRC,
        "echo_facet_finishes",
    );
    let input_buf = compute::upload(
        &ctx.device,
        "facet finish layout_echo input",
        &sample,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "facet finish layout_echo output",
        sample.len(),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "facet finish layout_echo bind group",
        &pipeline,
        &[(8, &input_buf), (9, &output_buf)],
    );
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run_facet_finish")?;

    let output: Vec<u32> =
        ctx.checked_readback(&output_buf, sample.len(), "layout_check::run_facet_finish")?;
    let output_bytes = bytemuck::cast_slice(&output).to_vec();
    let mismatches = diff_bytes(&input_bytes, &output_bytes);

    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}

/// Runs the Phase-2 [`GpuTransportParams`] struct-echo self-test.
///
/// Uses `shaders/phase2_layout_echo.wgsl`'s `echo_transport_params` entry point,
/// bindings 0/1 of its OWN independent bind group -- a separate shader module from
/// `PHASE1_SHADER_SRC`, so [`run_echo`]'s hardcoded shader source can't be reused
/// directly here.
///
/// # Errors
///
/// As [`run`].
pub fn run_transport_params(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<LayoutCheckResult> {
    let sample = transport_echo_sample();
    let input_bytes = bytemuck::bytes_of(&sample).to_vec();

    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "echo_transport_params",
        PHASE2_SHADER_SRC,
        "echo_transport_params",
    );
    let input_buf = compute::upload(
        &ctx.device,
        "phase2 layout_echo input",
        std::slice::from_ref(&sample),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<GpuTransportParams>(
        &ctx.device,
        "phase2 layout_echo output",
        1,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "phase2 layout_echo bind group",
        &pipeline,
        &[(0, &input_buf), (1, &output_buf)],
    );
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run_transport_params")?;

    let output: Vec<GpuTransportParams> =
        ctx.checked_readback(&output_buf, 1, "layout_check::run_transport_params")?;
    let output_bytes = bytemuck::bytes_of(&output[0]).to_vec();
    let mismatches = diff_bytes(&input_bytes, &output_bytes);

    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}

/// The uniform [`run_transport_params`] echoes: a distinct non-default value in every field.
fn transport_echo_sample() -> GpuTransportParams {
    let mut sample = GpuTransportParams::new(
        1234,
        9,
        4096,
        1,
        2.5,
        crate::renderer::buffers::StudioLight::new(6500.0, 1.6, 1.1, 0.4, 0.35),
        [1.05, 1.0, 0.92],
    )
    // A distinct, non-zero value for `studio_use_d65`, same rationale as every other
    // field here.
    .with_studio_use_d65(true)
    // A distinct, non-zero value for `studio_model` (LightTent).
    .with_studio_model(crate::renderer::buffers::studio_model::LIGHT_TENT)
    // A distinct, non-zero backdrop, same rationale.
    .with_backdrop(0.23)
    // A distinct value below one, same rationale.
    .with_surface_glare(0.37)
    // A distinct head-shadow cone (22 degrees), same rationale.
    .with_head_shadow(crate::optics::raytracer::head_shadow_cosines(22.0))
    // Four distinct non-default tent values, same rationale.
    .with_tent(crate::optics::raytracer::TentParams {
        walls: 0.31,
        cards: 0.62,
        spark: 0.93,
        ground: 0.74,
        flat: 0.55,
    })
    // A distinct, non-default HDR exposure (offset 92), same rationale.
    .with_hdr_exposure(1.75)
    // A distinct, non-identity HDR map yaw (offsets 112 and 116), same rationale.
    .with_hdr_rotation(crate::renderer::env_map::EnvRotation::from_yaw(0.7))
    // Distinct, non-zero values for the first pixel (offset 44) and the tool count (offset 88).
    .with_pixel_offset(777)
    .with_tool_count(5);
    // Three distinct lanes of a unit axis, (2, 3, 6) / 7, and a zero fourth (offset 128).
    sample.sky_axis = [2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0];
    sample
}

/// Generic single-struct echo test against `PHASE2_SHADER_SRC` -- the [`run_echo`] of
/// this file's Phase-2 structs, kept separate from [`run_echo`] itself only because it
/// reads from a different shader module (`phase2_layout_echo.wgsl`, not
/// `phase1_layout_echo.wgsl`). See [`run_echo`]'s own doc comment for the shared
/// mechanism and its `# Errors` rationale.
fn run_phase2_echo<T: bytemuck::Pod + bytemuck::Zeroable>(
    ctx: &crate::renderer::gpu::GpuContext,
    entry_point: &str,
    in_binding: u32,
    out_binding: u32,
    sample: T,
) -> SelfCheck<LayoutCheckResult> {
    let input_bytes = bytemuck::bytes_of(&sample).to_vec();

    let pipeline =
        compute::create_compute_pipeline(&ctx.device, entry_point, PHASE2_SHADER_SRC, entry_point);

    let input_buf = compute::upload(
        &ctx.device,
        "phase2 layout_echo input",
        std::slice::from_ref(&sample),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<T>(
        &ctx.device,
        "phase2 layout_echo output",
        1,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );

    let bind_group = compute::bind_buffers(
        &ctx.device,
        "phase2 layout_echo bind group",
        &pipeline,
        &[(in_binding, &input_buf), (out_binding, &output_buf)],
    );

    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run_phase2_echo")?;

    let output: Vec<T> = ctx.checked_readback(&output_buf, 1, "layout_check::run_phase2_echo")?;
    let output_bytes = bytemuck::bytes_of(&output[0]).to_vec();
    let mismatches = diff_bytes(&input_bytes, &output_bytes);

    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}

/// `reduce_xyz.wgsl`'s [`GpuReduceParams`] struct-echo self-test.
///
/// Uses the `echo_reduce_params` entry point, bindings 2/3 of
/// `phase2_layout_echo.wgsl`'s shared bind group -- covers `GpuReduceParams` (and the
/// three structs below) so none of them is left only "verified matching by eye".
///
/// # Errors
///
/// As [`run`].
pub fn run_reduce_params(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuReduceParams {
        num_pixels: 1234,
        num_samples: 8,
        lost_tail: 111,
        _pad1: 222,
    };
    run_phase2_echo(ctx, "echo_reduce_params", 2, 3, sample)
}

/// `wavefront_transport.wgsl`'s [`GpuWavefrontParams`] struct-echo self-test
/// (`echo_wavefront_params` entry point, bindings 4/5). See [`run_reduce_params`]'s doc
/// comment for why this exists.
///
/// # Errors
///
/// As [`run`].
pub fn run_wavefront_params(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuWavefrontParams {
        chunk_rays: 4096,
        active_count: 3072,
        bounce: 5,
        workgroup_count: 48,
    };
    run_phase2_echo(ctx, "echo_wavefront_params", 4, 5, sample)
}

/// `spectral_transport.wgsl`'s [`GpuHdrEnvDims`] struct-echo self-test
/// (`echo_hdr_env_dims` entry point, bindings 6/7). See [`run_reduce_params`]'s doc
/// comment for why this exists.
///
/// # Errors
///
/// As [`run`].
pub fn run_hdr_env_dims(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuHdrEnvDims {
        width: 640,
        height: 320,
        _pad0: 111,
        _pad1: 222,
    };
    run_phase2_echo(ctx, "echo_hdr_env_dims", 6, 7, sample)
}

/// `spectral_transport.wgsl`'s [`GpuDistDims`] struct-echo self-test
/// (`echo_dist_dims` entry point, bindings 8/9). See [`run_reduce_params`]'s doc comment
/// for why this exists.
///
/// # Errors
///
/// As [`run`].
pub fn run_dist_dims(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    let sample = GpuDistDims {
        width: 128,
        height: 64,
        marginal_func_int: 3.5,
        _pad0: 7.25,
    };
    run_phase2_echo(ctx, "echo_dist_dims", 8, 9, sample)
}

/// Human-readable field name for a byte offset within [`GpuGemMaterial`], for
/// diagnostics -- best-effort, only as granular as is useful to point a human at the
/// right struct definition.
#[must_use]
pub const fn field_name_at_offset(offset: usize) -> &'static str {
    match offset {
        0..=15 => "dispersion.model_type (+ implicit pad)",
        16..=31 => "dispersion.param_a",
        32..=47 => "dispersion.param_b",
        48..=63 => "dispersion.param_c",
        64..=79 => "dispersion.c_axis_and_birefringence",
        80..=83 => "dispersion.is_anisotropic",
        84..=87 => "dispersion.biaxial_delta_beta_alpha",
        88..=91 => "dispersion.has_biaxial_delta",
        92..=95 => "dispersion._pad_tail",
        96..=111 => "dispersion.a_axis_and_flag",
        112..=115 => "crystal_system",
        116..=119 => "optical_character",
        120..=123 => "reserved_120",
        124..=127 => "o_ray_band_count",
        128..=131 => "e_ray_band_count",
        132..=259 => "o_ray_bands[..]",
        260..=387 => "e_ray_bands[..]",
        388..=391 => "scattering_sigma_s",
        392..=395 => "scattering_g",
        396..=399 => "edge_rounding_radius",
        400..=403 => "has_beta_ray",
        404..=407 => "beta_ray_band_count",
        408..=535 => "beta_ray_bands[..]",
        536..=539 => "absorption_path_scale",
        540..=543 => "has_extraordinary_dispersion",
        544..=547 => "extraordinary_model_type",
        548..=559 => "_pad_before_extraordinary_params",
        560..=575 => "extraordinary_param_a",
        576..=591 => "extraordinary_param_b",
        592..=3167 => "zones (echoed by zone_table_echo)",
        3168..=3183 => "biaxial_curves.types",
        3184..=3199 => "biaxial_curves.alpha_a",
        3200..=3215 => "biaxial_curves.alpha_b",
        3216..=3231 => "biaxial_curves.gamma_a",
        3232..=3247 => "biaxial_curves.gamma_b",
        3248..=3263 => "inclusions.header",
        3264..=3327 => "inclusions.fam_dir[..]",
        3328..=3391 => "inclusions.fam_params[..]",
        3392..=3407 => "inclusions.haze",
        3408..=3455 => "inclusions.structure[..]",
        3456..=3471 => "inclusions.edge",
        3472..=3519 => "inclusions.lattice[..]",
        3520..=3535 => "inclusions.scratch_up",
        3536..=3551 => "inclusions.scratch_side",
        _ => "out of range (GpuGemMaterial is 3552 bytes)",
    }
}

const _: () = assert!(size_of::<DispersionParams>() == 112);
const _: () = assert!(MAX_ABSORPTION_BANDS == 8);

#[cfg(test)]
mod tests;
mod zone;

pub use zone::{ZoneEchoSegment, run_zone_kernel_echo, run_zone_table, sample_zone_table};
