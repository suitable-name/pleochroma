//! Tier 3 for a concave stone: the CPU tracer with its tools against the megakernel with the
//! tool records packed after the planes, through the same disjoint-sample-range z-score
//! criteria as every other image comparison here ([`ImageComparisonResult::passed`]).
//!
//! The stone is the Diamond Standard Round Brilliant with a ball dimple in the table and a
//! cylinder groove across the crown (`tool_check::image_check_tools`), so the comparison
//! covers the tool intersection, the tool-surface normals, the shadow probe of the frosted
//! NEE, the Henyey-Greenstein exit walk and the edge-rounding rule end to end; the
//! per-primitive agreement is `tool_check`'s Tier 2.

use crate::{
    geometry::tool::{StoneGeometry, pack_planes_and_tools},
    optics::{
        materials::GemMaterial,
        raytracer::{
            BACKDROP_GREY, LightingPreset, TraceRay, TraceRequest, build_plane_soa,
            environment::environment_white_balance, pixel_rotations, sample_draws,
            trace_spectral_ray_with_finish_soa_geom,
        },
    },
    renderer::{
        buffers::{GpuGemMaterial, GpuTransportParams, encode_facet_finishes},
        gpu::{
            frame::{FrameParamInputs, classify_material, frame_params},
            self_check_error::SelfCheck,
            tool_check::image_check_tools,
        },
    },
};

use super::{
    MaterialForDispatch, SceneBuffersForDispatch, TransportPipelines, camera_params_for,
    cpu_samples, dispatch_transport_for_class,
    image_comparison::{ImageComparisonResult, compute_image_comparison_result},
    round_brilliant_planes, test_camera,
};

/// The studio rig of the concave comparison: the preset with the grey backdrop.
pub(super) const fn concave_environment(
    preset: LightingPreset,
    exposure: f32,
    light_yaw: f32,
    light_pitch: f32,
) -> crate::optics::raytracer::EnvironmentSource<'static> {
    preset
        .studio(exposure, light_yaw, light_pitch)
        .with_backdrop(BACKDROP_GREY)
}

/// The parameters of the concave comparison's GPU dispatch: the production frame builder's, with
/// `tool_count` tool records and the debug buffers off.
pub(super) fn concave_comparison_params(
    environment: crate::optics::raytracer::EnvironmentSource<'_>,
    tool_count: u32,
    pixels: u32,
    max_bounces: u32,
    sample_offset: u32,
) -> GpuTransportParams {
    frame_params(
        &FrameParamInputs {
            tool_count,
            ..FrameParamInputs::for_check(
                environment,
                environment_white_balance(environment),
                max_bounces,
                sample_offset,
            )
        },
        0,
        pixels as usize,
    )
}

/// Runs the concave-stone image comparison against the CPU reference.
///
/// # Panics
///
/// Panics if `"Diamond"` is ever removed from `GemMaterial::all_materials()`.
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, naming the check.
pub fn run_image_comparison_concave(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<ImageComparisonResult> {
    let mut pipelines = TransportPipelines::new(ctx);
    let material = GemMaterial::by_name("Diamond")
        .expect("\"Diamond\" is a built-in material in GemMaterial::all_materials()");
    let preset = LightingPreset::Daylight;
    let camera = test_camera();
    let (width, height) = (48u32, 48u32);
    let planes = round_brilliant_planes();
    let tools = image_check_tools();
    let packed = pack_planes_and_tools(&planes, &tools);
    let gpu_material = GpuGemMaterial::encode(&material);
    // One finish entry per packed `planes` entry, as the renderer sizes it.
    let gpu_finishes = encode_facet_finishes(&[], packed.len());
    let max_bounces = 10u32;
    let (exposure, light_yaw, light_pitch) = (1.0f32, 0.4f32, 0.35f32);
    let environment = concave_environment(preset, exposure, light_yaw, light_pitch);

    let cpu_samples_per_pixel = 500u32;
    let gpu_samples_per_pixel = 500u32;

    let soa = build_plane_soa(&planes);
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let prepared_tools = crate::geometry::tool::PreparedTools::new(&tools);
    let cpu_flat = cpu_samples(width, height, cpu_samples_per_pixel, 0, |pixel, sample| {
        let rot = pixel_rotations(pixel);
        let draws = sample_draws(pixel, sample, &rot);
        let ray = camera.generate_ray(
            (pixel % width) as f32,
            (pixel / width) as f32,
            width as f32,
            height as f32,
            draws.jitter_x,
            draws.jitter_y,
        );
        trace_spectral_ray_with_finish_soa_geom(
            TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces,
                    environment,
                    rng_seed: draws.seed,
                    hero_rand: draws.hero_rand,
                },
                geom,
                &soa,
                &prepared_tools,
                &[],
            ),
            &material,
            None,
        )
    });

    let camera_params = camera_params_for(&camera, width, height, gpu_samples_per_pixel);
    // Tier 3 reads `out_xyz` only.
    let params = concave_comparison_params(
        environment,
        u32::try_from(tools.len()).expect("a few tools"),
        width * height,
        max_bounces,
        cpu_samples_per_pixel,
    );
    let total_gpu = (width * height * gpu_samples_per_pixel) as usize;
    let gpu_dispatch = dispatch_transport_for_class(
        &mut pipelines,
        &camera_params,
        &params,
        MaterialForDispatch {
            encoded: &gpu_material,
            class: classify_material(&material),
        },
        SceneBuffersForDispatch {
            planes: &packed[..],
            facet_finishes: &gpu_finishes,
            hdr_env: None,
            tray_shadow: None,
            tray_mirror: None,
        },
        total_gpu,
    )?;

    Ok(compute_image_comparison_result(
        width,
        height,
        cpu_samples_per_pixel,
        gpu_samples_per_pixel,
        &cpu_flat,
        &gpu_dispatch.xyz,
    ))
}
