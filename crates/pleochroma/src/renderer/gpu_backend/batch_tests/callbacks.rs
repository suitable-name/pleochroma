//! A supervised native probe for nested, cancelling and panicking batch callbacks.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::{
    GpuAccumulate, GpuBackend, acquire_or_skip, bits, three_different_pictures, traced_alone,
    traced_as_batch,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    renderer::gpu_backend::callback_watchdog::{mode, report, supervise},
};

fn check_unowned(backend: &GpuBackend) {
    assert!(backend.turnstile.is_idle(), "callback holds the FIFO turn");
    let mutex = backend.renderer.as_ref().expect("renderer");
    assert!(mutex.try_lock().is_ok(), "callback holds the renderer lock");
}

fn nested(backend: &GpuBackend) {
    let specs = three_different_pictures();
    let planes = StandardGemCuts::standard_round_brilliant();
    let expected = traced_alone(backend, &specs, &planes);
    let cancel = AtomicBool::new(false);
    let mut ids = Vec::new();
    let (outputs, results) = traced_as_batch(backend, &specs, &planes, &cancel, |index, result| {
        assert_eq!(result, GpuAccumulate::Done);
        check_unowned(backend);
        ids.push(index);
        if index == 0 {
            report("first-callback");
            let rendered = traced_alone(backend, &specs[1..2], &planes);
            assert_eq!(bits(&rendered[0]), bits(&expected[1]));
        }
    });
    assert_eq!(ids, [0, 1, 2]);
    assert!(
        results
            .iter()
            .all(|result| *result == Some(GpuAccumulate::Done))
    );
    for (out, expected) in outputs.iter().zip(&expected) {
        assert_eq!(bits(out), bits(expected));
    }
}

fn cancellation(backend: &GpuBackend) {
    let mut specs = three_different_pictures();
    specs[0].samples = 0;
    let planes = StandardGemCuts::standard_round_brilliant();
    let cancel = AtomicBool::new(false);
    let mut ids = Vec::new();
    let (outputs, results) = traced_as_batch(backend, &specs, &planes, &cancel, |index, _| {
        check_unowned(backend);
        ids.push(index);
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(ids, [0, 1, 2]);
    assert_eq!(
        results,
        [
            Some(GpuAccumulate::Done),
            Some(GpuAccumulate::Cancelled),
            Some(GpuAccumulate::Cancelled),
        ]
    );
    assert!(
        outputs
            .into_iter()
            .flatten()
            .all(|pixel| pixel == glam::Vec3::ZERO)
    );
}

fn panicking(backend: &GpuBackend) {
    let specs = three_different_pictures();
    let planes = StandardGemCuts::standard_round_brilliant();
    let cancel = AtomicBool::new(false);
    let mut ids = Vec::new();
    let expected = traced_alone(backend, &specs[..1], &planes);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        traced_as_batch(backend, &specs, &planes, &cancel, |index, _| {
            check_unowned(backend);
            ids.push(index);
            assert_ne!(index, 0, "deliberate callback panic");
        })
    }));
    assert!(panic.is_err());
    assert_eq!(
        ids,
        [0, 1, 2],
        "each staged or cancelled item was reported once"
    );
    check_unowned(backend);
    assert_eq!(
        bits(&traced_alone(backend, &specs[..1], &planes)[0]),
        bits(&expected[0])
    );
}

/// The child's progress window (60 s between "ready" and "first-callback") must not
/// include first-compile time, about 40 s per pipeline on RADV/ACO without a disk cache. It renders
/// the three pictures alone and as a batch once, before "ready", inside the startup window.
fn warm_pipelines(backend: &GpuBackend) {
    let specs = three_different_pictures();
    let planes = StandardGemCuts::standard_round_brilliant();
    let _ = traced_alone(backend, &specs, &planes);
    let cancel = AtomicBool::new(false);
    let _ = traced_as_batch(backend, &specs, &planes, &cancel, |_, _| {});
}

#[test]
#[ignore = "launched by the native callback watchdog"]
fn batch_callback_child() {
    let Some(mode) = mode() else { return };
    let Some(backend) = acquire_or_skip("batch_callback_child") else {
        report("no-adapter");
        return;
    };
    warm_pipelines(&backend);
    if mode == "retained-turn" {
        let ticket = backend.turnstile.take_ticket();
        let _turn = backend.turnstile.wait_for_turn(ticket);
        report("ready");
        let planes = StandardGemCuts::standard_round_brilliant();
        let specs = three_different_pictures();
        let _ = traced_alone(&backend, &specs[..1], &planes);
        panic!("nested render unexpectedly bypassed the retained FIFO turn");
    }
    assert_eq!(mode, "nested");
    report("ready");
    nested(&backend);
    report("nested-complete");
    cancellation(&backend);
    report("cancel-complete");
    panicking(&backend);
    report("panic-recovered");
}

#[test]
fn batch_callbacks_are_ordered_and_reentrant_after_releasing_the_turn() {
    let fixture = concat!(module_path!(), "::batch_callback_child");
    // The startup window (up to "ready") includes `warm_pipelines`: the first compilation of up to
    // three megakernel classes, about 40 s each on RADV with ACO_DEBUG=nosched and no disk cache,
    // several times longer under a parallel run. The 60 s progress windows after "ready", which
    // are what this test checks for stalls, are unchanged. No "warming" event is reported: every
    // event resets the deadline to the progress window, which would cut the compile short.
    let startup = Duration::from_secs(600);
    let positive = supervise(fixture, "nested", startup, Duration::from_secs(60));
    if positive.status.success() && positive.events == ["no-adapter"] {
        crate::renderer::gpu::test_support::skip_note(
            "batch_callbacks_are_ordered_and_reentrant_after_releasing_the_turn",
            "the isolated probe had no GPU adapter",
        );
        return;
    }
    assert!(
        positive.status.success() && !positive.timed_out,
        "{positive:?}"
    );
    assert_eq!(
        positive.events,
        [
            "ready",
            "first-callback",
            "nested-complete",
            "cancel-complete",
            "panic-recovered",
        ]
    );
    // The retained-turn child warms before "ready" too, so it gets the same startup window; its
    // 1 s window after "ready" is the stall it must hit.
    let negative = supervise(fixture, "retained-turn", startup, Duration::from_secs(1));
    assert!(
        negative.timed_out && !negative.status.success(),
        "{negative:?}"
    );
    assert_eq!(negative.events, ["ready"]);
}
