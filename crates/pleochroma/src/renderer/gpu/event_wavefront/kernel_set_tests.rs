//! Native GPU test of the scene key of the timing estimate: another kernel set is another cost
//! per ray.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{EventWavefrontRenderer, EwError, EwKernel, kernels::needed_kernels};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset},
    },
    renderer::{
        env_map::{EnvRotation, EnvironmentMap},
        frame_scene::FrameScene,
        gpu::{
            frame::{classify_material, material_class, tables_supported_by},
            test_support::{context_or_skip, few_storage_buffers_context},
        },
    },
};

const SIDE: u32 = 16;
const BOUNCES: u32 = 4;
/// The seeded cost per ray, far above anything a pass measures.
const SEEDED_NS: f64 = 1.0e15;

/// One pass of `material` under `environment` over a 16 x 16 frame.
fn render(
    renderer: &mut EventWavefrontRenderer,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> Result<Vec<Vec3>, EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: BOUNCES,
        environment,
    };
    let mut accum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
    pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut accum))?;
    Ok(accum)
}

/// The test dispatch runs the class as this device supports it. On a device that grants
/// too few storage buffers for the optics table binding, a class asking for the tables runs as the
/// class without them: no validation error, the tables are not in use and only the class without
/// the bit is compiled. Dropping the `supported_class` call builds the table pipeline on a device
/// that cannot bind it.
#[test]
fn ew_test_dispatch_runs_the_class_this_device_supports() {
    let name = "ew_test_dispatch_runs_the_class_this_device_supports";
    let Some(full) = context_or_skip(name) else {
        return;
    };
    let ctx = few_storage_buffers_context(&full);
    assert!(
        !tables_supported_by(&ctx.device),
        "the second device must lack the table binding"
    );
    let device = ctx.device.clone();
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let base = classify_material(&GemMaterial::by_name("Spinel").expect("Spinel is built in"));
    assert_eq!(base & material_class::OPTICS_TABLES, 0);
    let kernel = EwKernel::Extend;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = pollster::block_on(
        renderer.test_dispatch_kernel(kernel, base | material_class::OPTICS_TABLES),
    );
    let error = pollster::block_on(scope.pop());
    assert!(result.is_ok(), "{result:?}");
    assert!(error.is_none(), "the dispatch raised {error:?}");
    assert!(!renderer.optics_tables_in_use());
    let built: Vec<(EwKernel, u32)> = renderer.compiled_pipelines().collect();
    assert!(built.contains(&(kernel, base)), "{built:?}");
    assert!(
        built
            .iter()
            .all(|&(_, class)| class & material_class::OPTICS_TABLES == 0),
        "a table pipeline was built: {built:?}"
    );
}

/// A hazy stone under an HDR map runs the extra `NeeHg` kernel, another cost per ray with
/// every other part of the scene equal, so the kernel set drops the timing estimate; the same
/// kernel set keeps it. Removing the kernel mask from the key fails the step after the switch to
/// the HDR map. It stands beside the bounce-count test of `tests.rs`, which changes only the
/// bounce count.
#[test]
fn ew_a_changed_kernel_set_resets_the_timing_estimate() {
    let name = "ew_a_changed_kernel_set_resets_the_timing_estimate";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let material = GemMaterial::ruby().with_scattering(1.2, 0.4);
    let map = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    let studio = || LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let hdr = || EnvironmentSource::HdrMap {
        map: &map,
        exposure: 1.0,
        rotation: EnvRotation::IDENTITY,
    };

    // The two scenes differ in the kernel set only.
    let class = classify_material(&material);
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let scene_with = |environment| FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: BOUNCES,
        environment,
    };
    let (studio_scene, hdr_scene) = (scene_with(studio()), scene_with(hdr()));
    assert!(!needed_kernels(class, &studio_scene).contains(&EwKernel::NeeHg));
    assert!(needed_kernels(class, &hdr_scene).contains(&EwKernel::NeeHg));

    // The first chunk of a session never measures; a seeded estimate stands in.
    render(&mut renderer, &material, studio()).expect("the first pass");
    renderer.note_chunk_failure(&EwError::ChunkTimeout, SEEDED_NS, 1);
    render(&mut renderer, &material, studio()).expect("the same scene");
    assert!(
        renderer.ns_per_tuple_ema().is_some_and(|ns| ns > 1.0e14),
        "the same scene must keep its estimate, got {:?}",
        renderer.ns_per_tuple_ema()
    );

    renderer.note_chunk_failure(&EwError::ChunkTimeout, SEEDED_NS, 1);
    render(&mut renderer, &material, hdr()).expect("the HDR scene");
    let measured = renderer.ns_per_tuple_ema();
    println!("{name}: estimate after the switch to the HDR map: {measured:?}");
    assert!(
        measured.is_some_and(|ns| ns < 1.0e12),
        "a new kernel set must size from its own measurement, got {measured:?}"
    );

    renderer.note_chunk_failure(&EwError::ChunkTimeout, SEEDED_NS, 1);
    render(&mut renderer, &material, hdr()).expect("the HDR scene again");
    assert!(
        renderer.ns_per_tuple_ema().is_some_and(|ns| ns > 1.0e14),
        "the same kernel set must keep its estimate, got {:?}",
        renderer.ns_per_tuple_ema()
    );
    renderer.note_chunk_failure(&EwError::ChunkTimeout, SEEDED_NS, 1);
    render(&mut renderer, &material, studio()).expect("back to the studio");
    assert!(
        renderer.ns_per_tuple_ema().is_some_and(|ns| ns < 1.0e12),
        "the switch back must size from its own measurement, got {:?}",
        renderer.ns_per_tuple_ema()
    );
}
