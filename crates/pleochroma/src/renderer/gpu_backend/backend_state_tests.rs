//! Tests of the backend's health bookkeeping: the capability getters, the recovery claim and the
//! decline reasons.
//!
//! Tests that need an adapter skip with a reported skip without one, and fail under
//! `PLEOCHROMA_REQUIRE_GPU=1` (`tests::acquire_or_skip`).

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use glam::Vec3;

use super::{
    GpuAccumulate, GpuBackend, GpuBatchItem, GpuPipelineKind, GpuSceneRef, GpuWorkLimits,
    backend::DECLINE_BATCH_WITH_LIMITS, recovery::COOL_DOWN, tests::acquire_or_skip,
};

use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, surface::SurfaceScene},
    },
};

/// Runs `work` on a helper thread while this thread keeps `held` (a lock), and returns its answer
/// if it finished within ten seconds, `None` if it did not. `held` is released afterwards either
/// way, so a regression that waits for the lock fails the caller's assertion instead of hanging
/// the test.
pub(super) fn finishes_while_held<G, T: Send>(
    held: G,
    work: impl FnOnce() -> T + Send,
) -> Option<T> {
    thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        scope.spawn(move || {
            let _ = sender.send(work());
        });
        let answer = receiver.recv_timeout(Duration::from_secs(10)).ok();
        drop(held);
        answer
    })
}

/// Moves the backend's clock two cool-downs on, so whatever is on record has cooled down.
fn age_the_loss(backend: &GpuBackend) {
    backend.clock.advance(COOL_DOWN * 2);
}

/// A recovery counts a new renderer, and an attempt is due only after the cool-down.
#[test]
fn a_recovered_backend_counts_a_new_renderer() {
    let Some(backend) = acquire_or_skip("a_recovered_backend_counts_a_new_renderer") else {
        return;
    };
    let read = || (backend.renderer_epoch(), backend.recovery_due());
    assert_eq!(read(), (0, false));
    backend.mark_lost_for_test();
    assert_eq!(read(), (0, false));
    age_the_loss(&backend);
    assert_eq!(read(), (0, true));
    backend.fail_next_acquire.store(true, Ordering::Relaxed);
    assert!(!backend.try_recover(), "the injected failure fails it");
    assert_eq!(read(), (0, false));
    age_the_loss(&backend);
    assert!(backend.try_recover(), "a later attempt recovers");
    assert_eq!(read(), (1, false));
}

#[test]
fn the_stand_in_and_a_disabled_backend_have_no_renderer() {
    assert_ne!(GpuBackend::disabled().has_renderer(), GpuBackend::BUILT_IN);
}

/// A lost device does not turn the capability answers into "this graphics card cannot":
/// the tray and slab answers stay what the renderer reported, so a caller never shows the
/// "traced on the CPU on this graphics card" note for a device loss.
#[test]
fn a_lost_device_keeps_the_capability_answers_it_reported() {
    let Some(backend) = acquire_or_skip("a_lost_device_keeps_the_capability_answers_it_reported")
    else {
        return;
    };
    let tray = backend.supports_tray_shadow();
    let slab = backend.path_cache_slab_limit();
    assert!(slab.is_some(), "a healthy device reports its slab limit");
    backend.mark_lost_for_test();
    assert!(backend.has_renderer(), "a lost device still counts");
    assert_eq!(backend.supports_tray_shadow(), tray);
    assert_eq!(backend.supports_tray_mirror(), tray);
    assert_eq!(backend.path_cache_slab_limit(), slab);
    assert!(
        !backend.persists_pipelines(),
        "a lost device keeps no pipelines"
    );
}

/// The capability getters never wait for the renderer mutex, which a compile holds for
/// minutes. Asked from the thread that holds the lock, a waiting getter would deadlock the test.
#[test]
fn the_capability_getters_do_not_wait_for_a_busy_renderer() {
    let Some(backend) = acquire_or_skip("the_capability_getters_do_not_wait_for_a_busy_renderer")
    else {
        return;
    };
    let tray = backend.supports_tray_shadow();
    let slab = backend.path_cache_slab_limit();
    let persists = backend.persists_pipelines();
    let mutex = backend
        .renderer
        .as_ref()
        .expect("acquire_or_skip returns a backend with a renderer");
    let answers = finishes_while_held(mutex.lock().expect("a fresh mutex"), || {
        (
            backend.supports_tray_shadow(),
            backend.path_cache_slab_limit(),
            backend.persists_pipelines(),
        )
    });
    assert_eq!(
        answers,
        Some((tray, slab, persists)),
        "a getter waited for the busy renderer, or answered differently"
    );
    assert!(!backend.is_lost(), "a busy renderer is not a lost one");
}

/// A video-memory cache has a host copy; unknown RAM or one shared pool must leave room
/// for it. The backend reports a shared pool for an integrated or software adapter, and a backend
/// without a device reports none.
#[test]
fn the_backend_reports_shared_memory_for_an_integrated_adapter() {
    assert!(!GpuBackend::disabled().path_cache_shared_memory());
    let Some(backend) =
        acquire_or_skip("the_backend_reports_shared_memory_for_an_integrated_adapter")
    else {
        return;
    };
    let mutex = backend
        .renderer
        .as_ref()
        .expect("acquire_or_skip returns a backend with a renderer");
    let kind = backend
        .lock_renderer(mutex)
        .expect("a healthy renderer")
        .adapter_device_type();
    assert_eq!(
        backend.path_cache_shared_memory(),
        matches!(
            kind,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
        ),
        "adapter kind {kind:?}"
    );
}

/// The kernel kind `backend`'s renderer runs.
fn renderer_kind(backend: &GpuBackend) -> GpuPipelineKind {
    let mutex = backend
        .renderer
        .as_ref()
        .expect("a backend with a renderer");
    backend
        .lock_renderer(mutex)
        .expect("a healthy renderer")
        .pipeline_kind()
}

/// `set_pipeline_kind` never waits for a render. While the renderer is busy the kind is
/// stored, and the next lock of the renderer applies it.
#[test]
fn set_pipeline_kind_does_not_wait_and_is_applied_at_the_next_lock() {
    let Some(backend) =
        acquire_or_skip("set_pipeline_kind_does_not_wait_and_is_applied_at_the_next_lock")
    else {
        return;
    };
    backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
    let wavefront = renderer_kind(&backend);
    backend.set_pipeline_kind(GpuPipelineKind::Megakernel);
    assert_eq!(renderer_kind(&backend), GpuPipelineKind::Megakernel);

    let mutex = backend.renderer.as_ref().expect("a renderer");
    let done = finishes_while_held(mutex.lock().expect("a fresh mutex"), || {
        backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
    });
    assert!(done.is_some(), "the setter waited for the busy renderer");
    assert_eq!(
        renderer_kind(&backend),
        wavefront,
        "the next lock gives the renderer the stored kind"
    );
}

/// A setter never uses a poisoned renderer. It stores the kind, the backend is marked lost,
/// the cached capability bits stay what they were, and the replacement renderer gets the stored
/// kind.
#[test]
fn set_pipeline_kind_on_a_poisoned_renderer_marks_lost_and_the_replacement_gets_the_kind() {
    let Some(backend) = acquire_or_skip(
        "set_pipeline_kind_on_a_poisoned_renderer_marks_lost_and_the_replacement_gets_the_kind",
    ) else {
        return;
    };
    backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
    let wavefront = renderer_kind(&backend);
    backend.set_pipeline_kind(GpuPipelineKind::Megakernel);
    let tray = backend.supports_tray_shadow();
    let slab = backend.path_cache_slab_limit();

    let mutex = backend.renderer.as_ref().expect("a renderer");
    let joined = thread::scope(|scope| {
        scope
            .spawn(|| {
                let _guard = mutex.lock().expect("a fresh mutex");
                panic!("deliberate poison for set_pipeline_kind");
            })
            .join()
    });
    assert!(joined.is_err() && mutex.is_poisoned());
    backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
    assert!(
        backend.is_lost(),
        "the poisoned renderer was noted as a loss"
    );
    assert_eq!(backend.supports_tray_shadow(), tray);
    assert_eq!(backend.path_cache_slab_limit(), slab);

    age_the_loss(&backend);
    assert!(backend.try_recover(), "the poisoned renderer is replaced");
    assert_eq!(
        renderer_kind(&backend),
        wavefront,
        "the replacement runs the kind stored while the old renderer was poisoned"
    );
}

/// The claim on a re-acquisition attempt declines once another attempt began inside the
/// cool-down (the caller's own check had passed before), and a declined or dropped claim is
/// released, so the next one is granted.
#[test]
fn a_claim_declines_after_another_attempt_began_inside_the_cool_down() {
    let backend = GpuBackend::disabled();
    assert!(
        backend.claim_attempt().is_none(),
        "a backend that is not lost has nothing to claim"
    );
    backend.mark_lost_for_test();
    age_the_loss(&backend);
    backend
        .recovery
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_attempt(backend.clock.now());
    assert!(
        backend.claim_attempt().is_none(),
        "another attempt began inside the cool-down"
    );

    age_the_loss(&backend);
    let claim = backend.claim_attempt();
    assert!(claim.is_some(), "the declined claim was released");
    assert!(backend.claim_attempt().is_none(), "one claim at a time");
    drop(claim);
    assert!(backend.claim_attempt().is_some(), "dropping releases it");
}

/// A poisoned renderer mutex is treated as a loss by the getters (once), and they keep
/// answering from what was read before instead of reading the poisoned state.
#[test]
fn a_poisoned_renderer_marks_the_backend_lost_through_the_getters() {
    let Some(backend) =
        acquire_or_skip("a_poisoned_renderer_marks_the_backend_lost_through_the_getters")
    else {
        return;
    };
    let tray = backend.supports_tray_shadow();
    let slab = backend.path_cache_slab_limit();
    let mutex = backend
        .renderer
        .as_ref()
        .expect("acquire_or_skip returns a backend with a renderer");
    let joined = thread::scope(|scope| {
        scope
            .spawn(|| {
                let _guard = mutex.lock().expect("a fresh mutex");
                panic!("deliberate poison for the capability getters");
            })
            .join()
    });
    assert!(joined.is_err() && mutex.is_poisoned());
    assert_eq!(backend.path_cache_slab_limit(), slab);
    assert!(backend.is_lost(), "the poisoned mutex was noted as a loss");
    assert_eq!(backend.supports_tray_shadow(), tray);
}

/// A panic inside the re-acquisition (a shader back end panics on IR it cannot lower)
/// releases the recovery claim, so a later attempt still runs instead of declining for good.
#[test]
fn a_panic_inside_the_reacquisition_does_not_disable_recovery_for_good() {
    let Some(backend) =
        acquire_or_skip("a_panic_inside_the_reacquisition_does_not_disable_recovery_for_good")
    else {
        return;
    };
    backend.mark_lost_for_test();
    age_the_loss(&backend);
    backend.panic_next_acquire.store(true, Ordering::Relaxed);
    let panicked = catch_unwind(AssertUnwindSafe(|| backend.try_recover()));
    assert!(
        panicked.is_err(),
        "the injected panic must reach the caller"
    );
    assert!(backend.is_lost());

    // The next attempt must reach the acquisition: the injected failure is consumed by it.
    age_the_loss(&backend);
    backend.fail_next_acquire.store(true, Ordering::Relaxed);
    assert!(!backend.try_recover(), "the injected failure fails it");
    assert!(
        !backend.fail_next_acquire.load(Ordering::Relaxed),
        "the claim was released, so the attempt ran"
    );

    age_the_loss(&backend);
    assert!(backend.try_recover(), "a later attempt recovers");
    assert!(!backend.is_lost());
}

/// A lit round brilliant at `size` x `size`, borrowing `camera`, `planes` and `material`.
const fn brilliant<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    material: &'a GemMaterial,
    size: u32,
) -> GpuSceneRef<'a> {
    GpuSceneRef {
        interior_extent: None,
        camera,
        width: size,
        height: size,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    }
}

/// A batch on a backend with work limits declines every picture, and each outcome carries
/// the reason, so a caller can tell the user why the CPU ran.
#[test]
fn a_batch_on_a_backend_with_work_limits_declines_with_its_reason() {
    let backend = GpuBackend::disabled();
    backend.set_work_limits(GpuWorkLimits::MOBILE);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let mut outs = [vec![Vec3::ZERO; 16], vec![Vec3::ZERO; 16]];
    let [first, second] = &mut outs;
    let mut items = [first, second].map(|out| GpuBatchItem {
        scene: brilliant(&camera, &planes, &material, 4),
        tools: &[],
        surface: SurfaceScene::IDEAL,
        first_sample: 0,
        samples: 1,
        out: out.as_mut_slice(),
    });
    let mut outcomes = Vec::new();
    backend.try_accumulate_batch_cancellable(
        &mut items,
        &AtomicBool::new(false),
        &mut |index, outcome, _| outcomes.push((index, outcome)),
    );
    let declined = GpuAccumulate::Declined(DECLINE_BATCH_WITH_LIMITS);
    assert_eq!(outcomes, vec![(0, declined), (1, declined)]);
    assert!(
        DECLINE_BATCH_WITH_LIMITS.contains("batch")
            && DECLINE_BATCH_WITH_LIMITS.contains("work limits"),
        "{DECLINE_BATCH_WITH_LIMITS}"
    );
}

/// The reason texts say what was exceeded, whichever budget is set: no pixels and no
/// samples are not "exceeds", and neither budget is called "mobile".
#[test]
fn each_work_limit_decline_names_what_it_exceeded() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    for limits in [GpuWorkLimits::WHITTED, GpuWorkLimits::MOBILE] {
        let empty = limits
            .decline_reason(&brilliant(&camera, &planes, &material, 0), 1)
            .expect("a frame without pixels is declined");
        assert!(empty.contains("no pixels"), "{empty}");
        assert!(!empty.contains("exceeds"), "{empty}");

        let none = limits
            .decline_reason(&brilliant(&camera, &planes, &material, 4), 0)
            .expect("no samples is declined");
        assert!(none.contains("No samples"), "{none}");
        assert!(!none.contains("exceeds"), "{none}");

        let big = u32::try_from(limits.max_frame_pixels).expect("a small budget");
        let frame = limits
            .decline_reason(&brilliant(&camera, &planes, &material, big), 1)
            .expect("a frame over the budget is declined");
        assert!(frame.contains("exceeds"), "{frame}");
        let samples = limits
            .decline_reason(
                &brilliant(&camera, &planes, &material, 4),
                limits.max_samples_per_call + 1,
            )
            .expect("too many samples are declined");
        assert!(samples.contains("exceeds"), "{samples}");
        assert_ne!(frame, samples);
        for text in [empty, none, frame, samples] {
            assert!(!text.to_lowercase().contains("mobile"), "{text}");
        }
    }
}

mod lengths;
