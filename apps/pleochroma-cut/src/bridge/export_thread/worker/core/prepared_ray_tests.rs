//! The Ray-Traced frame of an export: the finishes it is prepared and traced with, and the CPU
//! claims and cancelled output of a declined frame upload.

use super::*;
use crate::bridge::render_thread::RenderContext;
use pleochroma::{
    geometry::tool::PreparedTools,
    optics::raytracer::{FacetFinish, add_finite_sample, surface::FacetSurface},
    renderer::{
        engine::RenderEngine, gpu_backend::whitted::WhittedGpuBackend, whitted::whitted_tap_xyz,
    },
};
use std::sync::{Arc, Mutex};

/// A Ray-Traced scene of the default stone, four taps, with `words` as its facet words.
fn ray_scene(words: Vec<u32>) -> SceneSnapshot {
    let mut ctx = RenderContext::default();
    ctx.engine.engine = RenderEngine::RayTraced;
    ctx.engine.ray.aa_taps = 4;
    ctx.scene_effects = pleochroma_net::scene::effects::SceneEffects {
        facet_surfaces: words,
        ..Default::default()
    };
    SceneSnapshot::capture(&Mutex::new(ctx)).expect("Diamond resolves")
}

/// The sums of the four taps of an 8 x 8 picture of `scene`, traced on the CPU.
fn cpu_sums(scene: &SceneSnapshot) -> Vec<Vec3> {
    cpu_sums_at(scene, (8, 8))
}

fn cpu_sums_at(scene: &SceneSnapshot, size: (u32, u32)) -> Vec<Vec3> {
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let mut sums = vec![Vec3::ZERO; (size.0 * size.1) as usize];
    with_export_ctx(
        CtxBase {
            scene,
            pose: (scene.yaw, scene.pitch),
            size,
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.unwrap();
            assert!(!super::super::export_ray::accumulate(
                ctx,
                ctx.ray.expect("a ray scene"),
                0,
                4,
                &mut sums,
                &cancel
            ));
        },
    );
    sums
}

#[test]
fn ray_chunks_are_identical_with_a_refused_helper() {
    use crate::harness_support::refuse_next_thread;

    let scene = ray_scene(Vec::new());
    let normal = cpu_sums_at(&scene, (32, 32));
    let fault = refuse_next_thread("export-ray-chunks");
    let fallback = cpu_sums_at(&scene, (32, 32));
    let _ = fault.withdraw();
    let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
    assert!(normal.into_iter().map(bits).eq(fallback.into_iter().map(bits)));
}

#[test]
fn a_ground_word_reaches_the_frame_of_a_ray_traced_export() {
    let count = RenderContext::default().active_planes.len();
    let ground = FacetSurface::ground(0.3, 1.0).packed();
    let polished = FacetSurface::polished(50.0, 1.0).packed();
    let all = ray_scene(vec![ground; count]);
    let one = ray_scene({
        let mut words = vec![0; count];
        words[0] = polished;
        words[1] = ground;
        words
    });
    let plain = ray_scene(Vec::new());

    let surfaces = all.facet_surfaces();
    let finishes = ray_finishes_of(&all, all.surface_scene(&surfaces));
    assert_eq!(finishes.len(), count);
    assert!(finishes.iter().all(|f| *f == FacetFinish::Frosted));

    let surfaces = one.facet_surfaces();
    let finishes = ray_finishes_of(&one, one.surface_scene(&surfaces));
    assert_eq!(finishes.len(), count);
    for (index, finish) in finishes.iter().enumerate() {
        let expected = if index == 1 {
            FacetFinish::Frosted
        } else {
            FacetFinish::default()
        };
        assert_eq!(*finish, expected, "plane {index}");
    }

    let surfaces = plain.facet_surfaces();
    let finishes = ray_finishes_of(&plain, plain.surface_scene(&surfaces));
    assert!(finishes.is_empty());
    assert!(matches!(finishes, std::borrow::Cow::Borrowed(_)));
}

#[test]
fn a_ground_facet_is_frosted_in_the_ray_traced_export() {
    let count = RenderContext::default().active_planes.len();
    let ground = ray_scene(vec![FacetSurface::ground(0.3, 1.0).packed(); count]);
    let polished = ray_scene(Vec::new());
    let frosted = {
        let mut scene = ray_scene(Vec::new());
        scene.facet_finishes = vec![FacetFinish::Frosted; count];
        scene
    };
    assert_eq!(cpu_sums(&ground), cpu_sums(&frosted));
    assert_ne!(cpu_sums(&ground), cpu_sums(&polished));
}

#[test]
fn the_cpu_traces_the_frame_the_preparation_was_made_from() {
    let count = RenderContext::default().active_planes.len();
    let ground = FacetSurface::ground(0.3, 1.0).packed();
    let switched = |words: Vec<u32>| {
        let ctx = RenderContext {
            scene_effects: pleochroma_net::scene::effects::SceneEffects {
                facet_surfaces: words,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut scene = SceneSnapshot::capture(&Mutex::new(ctx)).expect("Diamond resolves");
        scene.engine.engine = RenderEngine::RayTraced;
        scene.engine.ray.aa_taps = 4;
        scene
    };
    let scene = switched(vec![ground; count]);
    let polished = switched(Vec::new());

    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let mut want = vec![Vec3::ZERO; 64];
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (8, 8),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.unwrap();
            let ray = ctx.ray.expect("a ray scene");
            assert_eq!(ray.frame.facet_finishes.len(), count);
            assert!(
                ray.frame
                    .facet_finishes
                    .iter()
                    .all(|f| *f == FacetFinish::Frosted)
            );
            let tools = PreparedTools::new(&ctx.scene.tools);
            for (pixel, value) in (0..64_u32).zip(&mut want) {
                for tap in 0..4 {
                    add_finite_sample(
                        value,
                        whitted_tap_xyz(ray.frame, &tools, ray.soa, ray.prep, pixel, tap, None),
                    );
                }
            }
        },
    );
    assert_eq!(cpu_sums(&scene), want);
    assert_ne!(cpu_sums(&scene), cpu_sums(&polished));
}

#[test]
fn only_a_ray_traced_render_carries_a_ray_frame() {
    let path = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let mut ray = path.clone();
    ray.engine.engine = RenderEngine::RayTraced;
    ray.engine.ray.aa_taps = 4;
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let frame_size_of = |scene: &SceneSnapshot| {
        with_export_ctx(
            CtxBase {
                scene,
                pose: (scene.yaw, scene.pitch),
                size: (8, 8),
                gpu: &gpu,
                ray_gpu: None,
                cancel: &cancel,
            },
            |ctx| ctx.unwrap().ray.map(|ray| (ray.frame.width, ray.frame.height)),
        )
    };
    assert_eq!(frame_size_of(&path), None);
    assert_eq!(frame_size_of(&ray), Some((8, 8)));
}

#[test]
fn the_ray_traced_backend_of_a_sweep_is_handed_out_again() {
    let path = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let mut ray = path.clone();
    ray.engine.engine = RenderEngine::RayTraced;
    let kept = Arc::new(WhittedGpuBackend::disabled());

    let mut slot = Some(Arc::clone(&kept));
    for _ in 0..2 {
        let got = ray_gpu_of(
            &ray,
            LocalComputeTarget::CpuGpu,
            ComputeTarget::Both,
            &mut slot,
        );
        assert!(got.is_some_and(|got| Arc::ptr_eq(&got, &kept)));
    }
    assert!(slot.is_some_and(|held| Arc::ptr_eq(&held, &kept)));

    let mut empty = None;
    for (scene, compute, target) in [
        (&ray, LocalComputeTarget::Cpu, ComputeTarget::Both),
        (&ray, LocalComputeTarget::CpuGpu, ComputeTarget::RemoteOnly),
        (&path, LocalComputeTarget::CpuGpu, ComputeTarget::Both),
    ] {
        assert!(ray_gpu_of(scene, compute, target, &mut empty).is_none());
    }
    assert!(empty.is_none());
}

#[test]
fn the_export_core_acquires_a_ray_traced_backend_in_one_place() {
    let core = include_str!("../core.rs");
    assert_eq!(core.matches("WhittedGpuBackend::acquire").count(), 1);
}

#[test]
fn a_declined_frame_upload_preserves_cpu_claims_and_cancelled_output() {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    scene.engine.engine = RenderEngine::RayTraced;
    scene.engine.ray.aa_taps = 4;
    let gpu = GpuBackend::disabled();
    let ray_gpu = WhittedGpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let mut cpu = vec![Vec3::ZERO; 64];
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (8, 8),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.unwrap();
            assert!(!super::super::export_ray::accumulate(
                ctx,
                ctx.ray.expect("a ray scene"),
                0,
                4,
                &mut cpu,
                &cancel
            ));
        },
    );
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (8, 8),
            gpu: &gpu,
            ray_gpu: Some(&ray_gpu),
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.unwrap();
            assert!(
                ctx.ray_gpu.is_none(),
                "a disabled adapter declines the frame upload"
            );
            let mut actual = vec![Vec3::ZERO; 64];
            assert!(!super::super::export_ray::accumulate(
                ctx,
                ctx.ray.expect("a ray scene"),
                0,
                4,
                &mut actual,
                &cancel
            ));
            assert_eq!(
                actual, cpu,
                "upload decline retries the complete absolute tap claim"
            );
            cancel.store(true, Ordering::Release);
            let before = actual.clone();
            assert!(super::super::export_ray::accumulate(
                ctx,
                ctx.ray.expect("a ray scene"),
                0,
                1,
                &mut actual,
                &cancel
            ));
            assert_eq!(
                actual, before,
                "cancellation commits no CPU fallback output"
            );
        },
    );
}
