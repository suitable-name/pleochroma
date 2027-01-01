//! Warm-up and diagnostic hardware tests of the frame renderer, a child of `gpu_hardware_tests`
//! (it shares that file's scene fixture and skip rule): every test needs a real adapter and skips
//! without one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use glam::Vec3;

use super::{super::GpuFrameScene, tiny_scene_material};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{Camera, EnvironmentSource, LightingPreset},
    renderer::{env_map::EnvironmentMap, gpu::merge_tests::renderer_or_skip},
};

/// What [`warm_case`] measured.
#[cfg(not(target_arch = "wasm32"))]
struct WarmCase {
    /// Stages of the staged plan of the scene's chunk under the stage ends of the case (0: the
    /// chunk runs the single megakernel).
    planned_stages: usize,
    /// Pipelines held (class, staged) right after the warm-up.
    after_warm: (usize, usize),
    /// Pipelines held (class, staged) after the first frame of the warmed renderer.
    after_frame: (usize, usize),
    /// Whether the warmed frame is bit for bit the frame of a renderer that was never warmed.
    same_frame: bool,
    /// Whether the warmed frame holds light.
    lit: bool,
    /// Survivor records the staged engine held right after the warm-up.
    records_after_warm: usize,
    /// Records the staged plan of the one warm-up pixel needs.
    records_for_one_pixel: usize,
}

/// Warms one renderer for a scene of `max_bounces` bounces, renders it on the warmed and on a
/// cold renderer, and reports what each step held. `ends` sets the stage ends of both renderers
/// (`None`: the process default) and switches the sorted wavefront off, so the staged engine is
/// the chunk engine. `None` when the machine has no adapter, or cannot run the staged kernel
/// while `ends` asks for it.
#[cfg(not(target_arch = "wasm32"))]
fn warm_case(name: &str, max_bounces: u32, ends: Option<&[u32]>) -> Option<WarmCase> {
    use super::super::{SortedSwitch, TurnRequest, classify_material, staged::stage_plan};
    use crate::renderer::gpu_backend::GpuWarmFamilies;

    let mut warmed = renderer_or_skip(name)?;
    let mut cold = renderer_or_skip(name)?;
    let staged_wanted = ends.is_some();
    for renderer in [&mut warmed, &mut cold] {
        if let Some(ends) = ends {
            renderer.set_sorted(SortedSwitch::Off);
            renderer.set_stage_ends(Some(ends.to_vec()));
        }
    }
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let (width, height, spp) = (16u32, 16u32, 2u32);
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let class = classify_material(&material);
    if staged_wanted
        && !crate::renderer::gpu::test_support::able_or_skip(
            name,
            warmed.can_run_staged(class),
            "cannot run the staged kernel",
        )
    {
        return None;
    }
    let planned_stages = stage_plan(
        warmed.stage_ends(),
        max_bounces,
        (width * height * spp) as usize,
        usize::MAX,
    )
    .map_or(0, |plan| plan.params.len());
    let request = TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: class,
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
    };
    let families = GpuWarmFamilies {
        live: true,
        path_cache: true,
    };
    warmed
        .warm_pipelines(&request, families)
        .expect("warming a supported scene succeeds");
    let held = |renderer: &super::super::GpuFrameRenderer| {
        (
            renderer.pipelines_specialised.len(),
            renderer.staged.pipelines.len(),
        )
    };
    let after_warm = held(&warmed);
    let records_after_warm = warmed.survivor_records();
    let records_for_one_pixel =
        stage_plan(warmed.stage_ends(), max_bounces, spp as usize, usize::MAX)
            .map_or(0, |plan| plan.records);

    let num_pixels = (width * height) as usize;
    let mut from_warmed = vec![Vec3::ZERO; num_pixels];
    warmed
        .accumulate_via_pipeline(&scene, class, 0, spp, &mut from_warmed, None)
        .expect("the warmed renderer renders");
    let mut from_cold = vec![Vec3::ZERO; num_pixels];
    cold.accumulate_via_pipeline(&scene, class, 0, spp, &mut from_cold, None)
        .expect("the cold renderer renders");

    let same_frame = from_warmed
        .iter()
        .zip(&from_cold)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    Some(WarmCase {
        planned_stages,
        after_warm,
        after_frame: held(&warmed),
        same_frame,
        lit: from_warmed.iter().any(|v| v.length_squared() > 0.0),
        records_after_warm,
        records_for_one_pixel,
    })
}

/// Warming builds a scene's pipelines up front and changes nothing else: the pipelines held
/// after an accumulation are the ones held after the warm-up, and the frame is bit for bit the
/// frame of a renderer that was never warmed (the warm-up advances no sample index).
///
/// At 4 bounces the default stage ends (5 and 12) leave no stage, so no staged pipeline exists
/// here; `warming_at_eight_bounces_prepares_the_staged_pipelines_too` is the staged case.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn warming_prepares_the_pipelines_and_leaves_the_frame_unchanged() {
    let name = "warming_prepares_the_pipelines_and_leaves_the_frame_unchanged";
    let Some(case) = warm_case(name, 4, None) else {
        return;
    };
    assert_eq!(
        case.planned_stages, 0,
        "at 4 bounces the default stage ends leave no stage: no staged pipeline is warmed"
    );
    assert_eq!(
        case.after_frame, case.after_warm,
        "the first frame still compiled a pipeline after the warm-up"
    );
    assert!(case.lit, "the warmed frame is black");
    assert!(case.same_frame, "warming changed the frame");
}

/// At 8 bounces with stage end 3 the chunk runs the staged engine, and the warm-up builds
/// its pipeline too (`ensure_chunk_engine` of `prepare_class_without_dispatch`): the first frame
/// builds nothing, and is bit for bit the frame of a renderer that was never warmed.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn warming_at_eight_bounces_prepares_the_staged_pipelines_too() {
    let name = "warming_at_eight_bounces_prepares_the_staged_pipelines_too";
    let Some(case) = warm_case(name, 8, Some(&[3])) else {
        return;
    };
    assert!(case.planned_stages >= 1, "the scene has a staged plan");
    assert!(
        case.after_warm.1 >= 1,
        "the warm-up built no staged pipeline: {} held for {} stages",
        case.after_warm.1,
        case.planned_stages
    );
    assert_eq!(
        case.after_frame, case.after_warm,
        "the first frame still compiled a pipeline after the warm-up"
    );
    assert!(case.lit, "the warmed frame is black");
    assert!(case.same_frame, "warming changed the frame");
}

/// The warm-up prepares the staged engine for its one pixel and
/// allocates the survivor records that pixel needs, not a growth step of 65,536 records; the
/// frame that follows still equals the cold renderer's.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_warm_up_allocates_survivor_records_for_its_one_pixel_only() {
    let name = "the_warm_up_allocates_survivor_records_for_its_one_pixel_only";
    let Some(case) = warm_case(name, 8, Some(&[3])) else {
        return;
    };
    assert!(
        case.records_for_one_pixel > 0,
        "the scene has a staged plan"
    );
    assert_eq!(
        case.records_after_warm, case.records_for_one_pixel,
        "the warm-up allocated more survivor records than its pixel needs"
    );
    assert!(case.same_frame, "warming changed the frame");
}

/// The scene of the declined-preparation tests: the warm-up scene at 4 bounces, 16 x 16 pixels.
#[cfg(not(target_arch = "wasm32"))]
const fn decline_scene<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    material: &'a crate::optics::materials::GemMaterial,
) -> GpuFrameScene<'a> {
    GpuFrameScene {
        camera,
        width: 16,
        height: 16,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    }
}

/// Whether `renderer` holds a pipeline in any cache a declined preparation clears.
#[cfg(not(target_arch = "wasm32"))]
fn holds_any_pipeline(renderer: &super::super::GpuFrameRenderer) -> bool {
    !renderer.pipelines_specialised.is_empty()
        || renderer.pipeline_generic.get().is_some()
        || !renderer.wavefront_pipelines.is_empty()
        || renderer.staged.pipeline_count() != 0
        || renderer.sorted.pipeline_count() != 0
        || renderer.live.pipeline_count() != 0
        || renderer.live.cached.pipeline_count() != 0
}

/// Renders `scene` on `renderer` through the megakernel of `class`.
#[cfg(not(target_arch = "wasm32"))]
fn render_frame(
    renderer: &mut super::super::GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    class: u32,
) -> Result<Vec<Vec3>, super::super::GpuFrameError> {
    let mut accum = vec![Vec3::ZERO; 256];
    renderer.accumulate_via_pipeline(scene, class, 0, 2, &mut accum, None)?;
    Ok(accum)
}

/// A preparation the device declines leaves no pipeline in any cache. The invalid
/// device call (`test_invalid_call_in_preparation`) stands for the driver's verdict on the
/// pipeline just built; the eviction is production code. The next warm-up builds again, and the
/// frame is bit for bit the frame of a renderer that never saw the fault.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_declined_preparation_leaves_no_pipeline_in_the_class_cache() {
    use super::super::{GpuFrameError, TurnRequest, classify_material, material_class};

    let name = "a_declined_preparation_leaves_no_pipeline_in_the_class_cache";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut reference) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = decline_scene(&camera, &planes, &material);
    let class = classify_material(&material);
    let key = material_class::pipeline_key(class);
    let request = TurnRequest {
        scene: &scene,
        tools: &[],
        pipeline_class: class,
        sample_offset: 0,
        spp: 2,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
        interior_extent: None,
    };
    let families = crate::renderer::gpu_backend::GpuWarmFamilies {
        live: true,
        path_cache: true,
    };
    assert!(!renderer.pipelines_specialised.contains_key(&key));

    renderer.test_invalid_call_in_preparation = Some(());
    match renderer.warm_pipelines(&request, families) {
        Err(GpuFrameError::Declined(text)) => assert!(
            text.starts_with("GPU preparation validation"),
            "unexpected text: {text}"
        ),
        other => panic!("expected a declined preparation, got {other:?}"),
    }
    assert!(!renderer.poisoned, "a declined preparation poisons nothing");
    assert!(!renderer.turn_in_progress);
    assert!(
        !renderer.pipelines_specialised.contains_key(&key),
        "the declined pipeline stayed in the class cache"
    );
    assert!(
        !holds_any_pipeline(&renderer),
        "a pipeline cache kept an entry"
    );
    assert_eq!(renderer.ctx.failure(), None, "the error went to the scope");

    renderer
        .warm_pipelines(&request, families)
        .expect("the seam is consumed: the next warm-up succeeds");
    assert!(renderer.pipelines_specialised.contains_key(&key));
    let warmed = render_frame(&mut renderer, &scene, class).expect("the frame renders");
    let expected = render_frame(&mut reference, &scene, class).expect("the reference renders");
    assert!(
        warmed.iter().any(|v| v.length_squared() > 0.0),
        "a black frame"
    );
    assert!(
        warmed
            .iter()
            .zip(&expected)
            .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)),
        "the frame after a declined preparation differs from an untouched renderer's"
    );
}

/// The pipelines of the cached pass are forgotten with the others when the device
/// declines a preparation, and the next warm-up builds them again.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_declined_preparation_forgets_the_cached_pass_pipelines_too() {
    use super::super::{GpuFrameError, TurnRequest, classify_material, material_class};

    let name = "a_declined_preparation_forgets_the_cached_pass_pipelines_too";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = decline_scene(&camera, &planes, &material);
    let class = classify_material(&material);
    let key = material_class::pipeline_key(class);
    let request = TurnRequest {
        scene: &scene,
        tools: &[],
        pipeline_class: class,
        sample_offset: 0,
        spp: 2,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
        interior_extent: None,
    };
    let families = crate::renderer::gpu_backend::GpuWarmFamilies {
        live: false,
        path_cache: true,
    };
    renderer
        .warm_pipelines(&request, families)
        .expect("the first warm-up succeeds");
    assert!(
        renderer.live.cached.pipeline_count() > 0,
        "the warm-up built the cached pass pipelines"
    );

    // The class pipeline is built again by the next preparation, which the seam then declines.
    renderer.pipelines_specialised.remove(&key);
    renderer.test_invalid_call_in_preparation = Some(());
    assert!(matches!(
        renderer.warm_pipelines(&request, families),
        Err(GpuFrameError::Declined(_))
    ));
    assert_eq!(
        renderer.live.cached.pipeline_count(),
        0,
        "the cached pass pipelines stayed after a declined preparation"
    );

    renderer
        .warm_pipelines(&request, families)
        .expect("the next warm-up succeeds");
    assert!(renderer.live.cached.pipeline_count() > 0);
}

/// A frame the device declines forgets its pipelines, and a frame declined for lack of
/// memory does not (that decline retires the engine that grew, and keeps the rest).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_declined_turn_forgets_its_pipelines_but_an_out_of_memory_decline_does_not() {
    use super::super::{GpuFrameError, classify_material, material_class};

    let name = "a_declined_turn_forgets_its_pipelines_but_an_out_of_memory_decline_does_not";
    let Some(mut rejected) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut starved) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = decline_scene(&camera, &planes, &material);
    let class = classify_material(&material);
    let key = material_class::pipeline_key(class);

    rejected.test_invalid_call_in_preparation = Some(());
    let declined = render_frame(&mut rejected, &scene, class);
    assert!(
        matches!(&declined, Err(GpuFrameError::Declined(text)) if !text.contains("[out of memory]")),
        "expected a validation decline, got {:?}",
        declined.err()
    );
    assert!(
        !holds_any_pipeline(&rejected),
        "a declined turn kept a pipeline"
    );
    render_frame(&mut rejected, &scene, class).expect("the next frame builds again and renders");
    assert!(rejected.pipelines_specialised.contains_key(&key));

    render_frame(&mut starved, &scene, class).expect("the first frame renders");
    assert!(starved.pipelines_specialised.contains_key(&key));
    starved.test_oom_at_chunk = Some(0);
    let declined = render_frame(&mut starved, &scene, class);
    assert!(
        matches!(&declined, Err(GpuFrameError::Declined(text)) if text.contains("[out of memory]")),
        "expected an out-of-memory decline, got {:?}",
        declined.err()
    );
    assert!(
        starved.pipelines_specialised.contains_key(&key),
        "an out-of-memory decline dropped the class pipeline"
    );
}

/// Diagnostic: the energy a sample escapes with per bounce cap, CPU against GPU.
///
/// The two sides of this test do not run the same estimator: the GPU runs the plain megakernel
/// with the branching estimator, the CPU side follows the process estimator, so the printed
/// difference mixes the estimators with the way the engines count a path. The same-estimator
/// claim is pinned by the furnace anchor with NEE on both sides at cap 12
/// (`run_furnace_scattering_same_estimator_at_the_default_cap` in `estimator_check/furnace.rs`).
///
/// It renders the lossless scattering furnace stone (`sigma_a == 0`, `sigma_s = 1.2`, `g = 0.4`, a
/// uniform HDR map of radiance 2.5) on the CPU and on the GPU at bounce caps 1 to 12, over the
/// same sample indices, and prints per cap the mean Y a sample escapes with on each side, the
/// step from the cap before, and the relative difference of the GPU from the CPU. A cap at which
/// the two steps part is where the estimators or the engines count a path differently. The test
/// asserts only that both sides traced light.
#[test]
#[ignore = "diagnostic: prints the escaped energy per bounce cap; run on request"]
fn the_escaped_energy_per_bounce_cap_of_the_scattering_furnace_cpu_against_gpu() {
    use crate::renderer::gpu::{estimator_check::furnace_material, hybrid::cpu_accumulate};

    let name = "the_escaped_energy_per_bounce_cap_of_the_scattering_furnace_cpu_against_gpu";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let mut renderer = super::super::equivalence::EnginePins::plain_megakernel(&mut renderer);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = furnace_material().with_scattering(1.2, 0.4);
    let map = EnvironmentMap::uniform(4, 4, [2.5, 2.5, 2.5]);
    let (width, height, spp) = (32u32, 32u32, 400u32);
    let pixels = (width * height) as usize;
    let samples = f64::from(width * height * spp);
    let escaped = |frame: &[Vec3]| frame.iter().map(|p| f64::from(p.y)).sum::<f64>() / samples;

    println!("cap    cpu mean Y    gpu mean Y      cpu step      gpu step   gpu vs cpu %");
    let mut previous: Option<(f64, f64)> = None;
    for max_bounces in 1..=12u32 {
        let scene = GpuFrameScene {
            camera: &camera,
            width,
            height,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces,
            environment: EnvironmentSource::hdr(&map),
        };
        let mut cpu = vec![Vec3::ZERO; pixels];
        cpu_accumulate(&scene, 0, spp, &mut cpu);
        let mut gpu = vec![Vec3::ZERO; pixels];
        renderer
            .accumulate(&scene, 0, spp, &mut gpu)
            .expect("the scattering furnace stone is GPU-supported");
        let (cpu_y, gpu_y) = (escaped(&cpu), escaped(&gpu));
        let (cpu_step, gpu_step) = previous.map_or((cpu_y, gpu_y), |(cpu_before, gpu_before)| {
            (cpu_y - cpu_before, gpu_y - gpu_before)
        });
        let relative = (gpu_y - cpu_y) / cpu_y * 100.0;
        println!(
            "{max_bounces:>3} {cpu_y:>13.6} {gpu_y:>13.6} {cpu_step:>13.6} {gpu_step:>13.6} \
             {relative:>13.4}"
        );
        previous = Some((cpu_y, gpu_y));
    }
    let (cpu_y, gpu_y) = previous.expect("the loop ran for twelve caps");
    assert!(
        cpu_y > 0.0 && gpu_y > 0.0,
        "both sides must have traced light: cpu {cpu_y}, gpu {gpu_y}"
    );
}
