//! The viewport's GPU status text and the workload identity the pacing state keys on.

use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{
        BACKDROP_GREY, DEFAULT_FOV_DEG, LightingPreset, environment::TrayMirror,
    },
    renderer::gpu_backend::GpuRouteDecline,
};

const LOSS: &str = "CPU fallback (GPU lost: test)";

pub(super) fn frame<'a>(
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    size: u32,
    spp: u32,
) -> BackendFrame<'a> {
    BackendFrame {
        width: size,
        height: size,
        yaw: 0.0,
        pitch: 0.0,
        distance: 5.0,
        camera,
        planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 1,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        spp,
        sample_offset: 0,
        scene_generation: None,
    }
}

/// `gpu_scene` hands on every field of the frame.
#[test]
fn the_scene_of_a_frame_is_the_frame() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let finishes = [FacetFinish::Frosted];
    let source = BackendFrame {
        height: 9,
        max_bounces: 5,
        facet_finishes: &finishes,
        ..frame(&camera, &planes, &material, 8, 1)
    };
    let scene = source.gpu_scene(None);
    assert!(std::ptr::eq(scene.camera, source.camera));
    assert!(std::ptr::eq(scene.material, source.material));
    assert!(std::ptr::eq(scene.planes, source.planes));
    assert!(std::ptr::eq(scene.facet_finishes, source.facet_finishes));
    assert_eq!((scene.width, scene.height, scene.max_bounces), (8, 9, 5));
    assert_eq!(
        scene.environment.lighting_preset(),
        source.environment.lighting_preset()
    );
    assert!(scene.estimator.is_none());
    assert!(scene.interior_extent.is_none());
}

/// Every `PassBudget` ramp step (1, 2, 4, 8, ...) is another `spp`; none of them is
/// another workload, or the measured CPU/GPU rates and the calibration would be dropped
/// on each doubling.
#[test]
fn the_workload_key_ignores_the_pass_size_but_not_the_resolution() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let key = |size, spp| pacing::workload_key(&frame(&camera, &planes, &material, size, spp));
    assert_eq!(key(8, 1), key(8, 2));
    assert_eq!(key(8, 1), key(8, 64));
    assert_ne!(key(8, 1), key(16, 1));
}

/// The snapshot the background preparation owns keeps the sky axis of its lighting.
/// Fails if `OwnedFrame` rebuilds the description with another axis.
#[test]
fn an_owned_frame_keeps_the_sky_axis() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let mut source = frame(&camera, &planes, &material, 8, 1);
    // A unit direction with three different components, `(2, 3, 6) / 7`.
    source.environment = LightingPreset::IsoHemisphere
        .studio(1.0, 0.85, 0.95)
        .for_viewer(Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0));
    let owned = owned_frame::OwnedFrame::new(&source, None);
    assert_eq!(
        owned.as_frame().environment.sky_axis(),
        Vec3::new(-2.0 / 7.0, -3.0 / 7.0, -6.0 / 7.0)
    );
}

/// A tray mirror changes the path costs (floor bounces), so its plane and reflectance are part
/// of the workload; a frame without one hashes nothing for it.
#[test]
fn the_workload_key_follows_the_tray_mirror_and_keeps_every_old_key_without_one() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let plain = pacing::workload_key(&frame(&camera, &planes, &material, 8, 1));
    let key = |mirror: Option<TrayMirror>| {
        let mut mirrored = frame(&camera, &planes, &material, 8, 1);
        mirrored.environment = mirrored.environment.with_tray_mirror(mirror);
        pacing::workload_key(&mirrored)
    };
    assert_eq!(key(None), plain, "no mirror hashes nothing");
    let glossy = key(TrayMirror::new(-0.3, 0.04));
    assert_ne!(glossy, plain);
    assert_eq!(glossy, key(TrayMirror::new(-0.3, 0.04)));
    assert_ne!(glossy, key(TrayMirror::new(-0.3, 0.5)));
    assert_ne!(glossy, key(TrayMirror::new(-0.2, 0.04)));
}

#[test]
fn the_ramp_keeps_the_measured_rates() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let mut pacing = HybridPacing::new();
    pacing.prepare_frame(&frame(&camera, &planes, &material, 8, 1));
    pacing.observe_cpu_only(1, std::time::Duration::from_millis(10));
    assert!(!pacing.needs_cpu_timing());
    for spp in [2, 4, 8] {
        pacing.prepare_frame(&frame(&camera, &planes, &material, 8, spp));
        assert!(!pacing.needs_cpu_timing(), "spp={spp}");
    }
}

/// Frames of one scene generation (and size, bounce limit and
/// camera) are one workload and hash the stone once, whatever the pass size; another
/// generation, a resized frame or a frame without a generation hashes again.
#[test]
fn pacing_hashes_the_frame_once_per_scene_generation() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let versioned = |size, spp, generation| BackendFrame {
        scene_generation: Some(generation),
        ..frame(&camera, &planes, &material, size, spp)
    };
    let mut pacing = HybridPacing::new();
    for spp in [1, 2, 4, 8] {
        pacing.prepare_frame(&versioned(8, spp, 3));
    }
    assert_eq!(pacing.key_hashes(), 1, "one generation is hashed once");
    pacing.prepare_frame(&versioned(8, 1, 4));
    assert_eq!(pacing.key_hashes(), 2, "a new generation is hashed");
    pacing.prepare_frame(&versioned(16, 1, 4));
    assert_eq!(pacing.key_hashes(), 3, "a new size is hashed");
    let unversioned = frame(&camera, &planes, &material, 16, 1);
    pacing.prepare_frame(&unversioned);
    pacing.prepare_frame(&unversioned);
    assert_eq!(
        pacing.key_hashes(),
        5,
        "a frame without a generation is always hashed"
    );
}

/// A CPU frame never polls the preparation worker, so a "Preparing GPU renderer" text
/// left by an earlier GPU frame (or by Ray-Traced) would stay on screen for good. A
/// device-loss message still describes the GPU and stays.
#[test]
fn a_cpu_frame_drops_a_stale_preparing_status_but_keeps_a_loss_message() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let frame = frame(&camera, &planes, &material, 2, 1);
    let mut backend = ViewportGpu::without_card();
    let mut hybrid = HybridPacing::new();
    let mut run = |backend: &mut ViewportGpu| {
        let (mut accum, mut depth) = (vec![Vec3::ZERO; 4], vec![0.0; 4]);
        let (mut normal, mut facet_id) = (vec![Vec3::ZERO; 4], vec![0; 4]);
        accumulate_frame_samples(
            backend,
            &frame,
            &mut FrameOutputs {
                accum: &mut accum,
                depth: &mut depth,
                normal: &mut normal,
                facet_id: &mut facet_id,
            },
            &mut hybrid,
            LocalComputeTarget::Cpu,
        );
    };
    backend.card.preparing = true;
    backend.card.tray = Some("tray");
    run(&mut backend);
    assert_eq!(backend.status_message(), None);
    backend.card.lost = Some(LOSS.to_owned());
    run(&mut backend);
    assert_eq!(backend.status_message(), Some(LOSS));

    backend.card.lost = None;
    backend.card.show_ray(Some(PREPARING_STATUS));
    backend.clear_preparing_status();
    assert_eq!(backend.status_message(), None);
    backend.card.show_ray(Some("CPU fallback (GPU lost)"));
    backend.clear_preparing_status();
    assert_eq!(backend.status_message(), Some("CPU fallback (GPU lost)"));
}

/// Ray-Traced writes its own status text; Path-Traced must not inherit it, nor lose the
/// text it wrote itself.
#[test]
fn a_ray_status_is_dropped_on_return_to_path_but_a_path_status_is_not() {
    let mut backend = ViewportGpu::without_card();
    backend.set_ray_status(Some(PREPARING_STATUS));
    backend.clear_ray_status();
    assert_eq!(backend.status_message(), None);

    backend.card.lost = Some(LOSS.to_owned());
    backend.clear_ray_status();
    assert_eq!(backend.status_message(), Some(LOSS));

    // A healthy Ray frame shows no text of its own and leaves the Path-Traced one alone.
    backend.set_ray_status(None);
    assert_eq!(backend.status_message(), None);
    backend.clear_ray_status();
    assert_eq!(backend.status_message(), Some(LOSS));
}

/// Nothing removes the word of a card that was given up.
#[test]
fn a_given_up_card_is_still_named_after_a_ray_traced_frame_and_a_tray_note() {
    const GIVEN_UP: Option<&str> = Some("CPU fallback (GPU render thread panicked)");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let mut backend = ViewportGpu::without_card();
    backend.retire();
    backend.set_ray_status(None);
    backend.clear_ray_status();
    assert_eq!(backend.status_message(), GIVEN_UP);
    backend.card.tray = Some(GpuRouteDecline::STONE_SHADOW_MESSAGE);
    assert_eq!(backend.status_message(), GIVEN_UP);
    backend.card.tray = None;
    assert_eq!(backend.status_message(), GIVEN_UP);
    backend.clear_preparing_status();
    assert_eq!(backend.status_message(), GIVEN_UP);
    let _ = draw(
        &mut backend,
        &frame(&camera, &planes, &material, 2, 1),
        LocalComputeTarget::Gpu,
    );
    assert_eq!(backend.status_message(), GIVEN_UP);
}

/// Another stone does not bring a given-up card back.
#[test]
fn a_given_up_card_stays_given_up_for_another_scene() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("a built-in material");
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let frame = frame(&camera, &planes, &material, 4, 1);
    let mut backend = ViewportGpu::without_card();
    backend.retire();

    let radiance = draw(&mut backend, &frame, LocalComputeTarget::Gpu);
    assert!(backend.card.retired);
    assert_eq!(
        radiance,
        draw(
            &mut ViewportGpu::without_card(),
            &frame,
            LocalComputeTarget::Cpu
        )
    );
    assert!(backend.poll_preparation(&frame));
    assert!(backend.warmup.task.is_none());
    assert_eq!(
        backend.live_ready(&frame, false, &AtomicBool::new(false)),
        Err(LivePass::Ended(GpuAccumulate::Declined(DECLINE_GPU_RETIRED)))
    );
    assert_eq!(
        backend.status_message(),
        Some("CPU fallback (GPU render thread panicked)")
    );
}

/// A loss is no retirement: its text goes when the backend is not lost any more.
#[test]
fn a_lost_device_is_named_until_it_is_back() {
    const NAMED: Option<&str> = Some("CPU fallback (GPU lost: driver reset)");
    let mut backend = ViewportGpu::without_card();

    backend.card.note_loss(Some("driver reset".to_owned()));
    assert_eq!(backend.status_message(), NAMED);
    // A disabled backend is never lost.
    backend.sync_device_loss();
    assert_eq!(backend.status_message(), None);
    assert!(!backend.card.retired);

    backend.card.note_loss(Some("driver reset".to_owned()));
    assert_eq!(backend.status_message(), NAMED);
    backend.note_card_works();
    assert_eq!(backend.status_message(), None);
    assert!(!backend.card.retired);
}

/// One pass of `frame` on `target` with a new pacing; returns the radiance.
fn draw(
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    target: LocalComputeTarget,
) -> Vec<Vec3> {
    let pixels = (frame.width * frame.height) as usize;
    let (mut accum, mut depth) = (vec![Vec3::ZERO; pixels], vec![0.0; pixels]);
    let (mut normal, mut facet_id) = (vec![Vec3::ZERO; pixels], vec![0; pixels]);
    accumulate_frame_samples(
        backend,
        frame,
        &mut FrameOutputs {
            accum: &mut accum,
            depth: &mut depth,
            normal: &mut normal,
            facet_id: &mut facet_id,
        },
        &mut HybridPacing::new(),
        target,
    );
    accum
}

/// Tray Reflection on a computer without a card shows no banner, prepares nothing and draws
/// the processor's picture.
#[test]
fn a_computer_without_a_card_has_no_graphics_status() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let mut frame = frame(&camera, &planes, &material, 2, 1);
    frame.environment = LightingPreset::RingLights
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(BACKDROP_GREY)
        .with_tray_mirror(TrayMirror::new(-0.3, 0.04));
    assert!(
        frame.environment.tray_mirror().is_some(),
        "premise: the tray mirrors"
    );
    let processor = draw(
        &mut ViewportGpu::without_card(),
        &frame,
        LocalComputeTarget::Cpu,
    );
    for target in [LocalComputeTarget::Gpu, LocalComputeTarget::CpuGpu] {
        let mut backend = ViewportGpu::without_card();
        for _ in 0..2 {
            let radiance = draw(&mut backend, &frame, target);
            assert_eq!(backend.status_message(), None, "{target:?}");
            assert!(backend.warmup.task.is_none(), "{target:?}");
            assert_eq!(radiance, processor, "{target:?}");
        }
    }
}

/// Before the first preparation has ended it is not known whether there is a card.
#[test]
fn a_card_is_ruled_out_only_after_the_first_preparation() {
    let unasked = ViewportGpu::from_backend(GpuBackend::disabled(), false, Arc::default());
    assert_eq!(unasked.has_no_card(), !GpuBackend::BUILT_IN);
    let mut backend = ViewportGpu::without_card();
    assert!(backend.has_no_card());
    let (_sender, task) = crate::bridge::render_thread::handover::handover(Arc::default());
    backend.warmup.task = Some(task);
    assert_eq!(backend.has_no_card(), !GpuBackend::BUILT_IN);
}

/// A refused preparation thread is told until a preparation works or starts.
#[test]
fn a_refused_start_is_told_until_a_preparation_works() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera =
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let frame = frame(&camera, &planes, &material, 2, 1);
    let mut backend = ViewportGpu::without_card();

    let fault = refuse_next_thread("gpu-prepare");
    assert!(backend.poll_preparation(&frame));
    assert!(fault.reached());
    assert_eq!(
        backend.status_message(),
        Some(
            "The graphics card could not be prepared: the worker thread could not be created \
             (refused by the UI harness)."
        )
    );
    backend.note_card_works();
    assert_eq!(backend.status_message(), None);

    let fault = refuse_next_thread("gpu-prepare");
    assert!(backend.poll_preparation(&frame));
    assert!(fault.reached());
    // Raised first, so the preparation this poll starts does no work.
    backend.warmup.cancel.store(true, Ordering::Release);
    let _ = backend.poll_preparation(&frame);
    assert_eq!(backend.card.refused, None);
    assert!(backend.card.preparing);
}
