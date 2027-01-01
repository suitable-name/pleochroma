//! The guard of the thread "render": what a panic leaves on screen, what a new loop keeps and
//! what ends the thread.

use super::{
    super::{
        RenderContext, context::FrameInputs, display_thread::DisplayHandle,
        frame_helpers::ProgressAfterStop, trace_state::TraceStamp,
    },
    state::{LiveLoop, SentCycle},
    supervise::{self, GAVE_UP_REFUSAL, PANIC_REFUSAL},
    test_support::{RecordingUi, Shown, SilentUi, context, live_loop, start_with},
};
use crate::settings::model::LocalComputeTarget;
use pleochroma::optics::raytracer::DEFAULT_POSE;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::channel,
    },
};

/// A probe that panics on every input.
fn always_panics(_: &FrameInputs) {
    panic!("the probe panics");
}

/// A display thread that cannot be started.
fn no_display() -> DisplayHandle {
    panic!("no display");
}

#[test]
fn a_panic_is_told_and_the_next_edit_draws_again() {
    assert_eq!(
        PANIC_REFUSAL,
        "The live render hit an internal error. Turn the view or change the design to try again."
    );
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    RenderContext::lock(&ctx).target_samples = 16;
    let calls = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&calls);
    let driven = start_with(
        &ctx,
        move |live| {
            live.probe = Some(Rc::new(move |inp: &FrameInputs| {
                counted.fetch_add(1, Ordering::SeqCst);
                assert!((inp.yaw - 1.0).abs() > f32::EPSILON, "the probe panics");
            }));
        },
        |live| supervise::step(live, &DisplayHandle::detached),
        |live| live.accum.accum_samples,
    );
    assert_eq!(driven.run(), 1);
    let _ = driven.pushed();

    RenderContext::lock(&ctx).yaw = 1.0;
    calls.store(0, Ordering::SeqCst);
    driven.step_until_parked();
    let pushed = driven.pushed();
    let told = Shown::Refusal(PANIC_REFUSAL.to_owned());
    let stopped = Shown::Stopped(ProgressAfterStop::Clear);
    assert_eq!(pushed.iter().filter(|shown| **shown == told).count(), 1);
    assert_eq!(pushed.iter().filter(|shown| **shown == stopped).count(), 1);
    assert!(!pushed.contains(&Shown::Announced));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A delivery, no edit: the same input is not tried again.
    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.pushed(), [] as [Shown; 0]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    RenderContext::lock(&ctx).yaw = 0.5;
    driven.ended();
    driven.run();
    assert!(driven.run() >= 1);
    assert_eq!(driven.refusals(), [""]);
}

#[test]
fn an_edit_during_the_panic_is_not_missed() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let edited = Arc::clone(&ctx);
    let driven = start_with(
        &ctx,
        move |live| {
            live.probe = Some(Rc::new(move |inp: &FrameInputs| {
                if (inp.yaw - 1.0).abs() < f32::EPSILON {
                    RenderContext::lock(&edited).yaw = 0.5;
                    panic!("the probe panics");
                }
            }));
        },
        |live| supervise::step(live, &DisplayHandle::detached),
        |live| live.accum.accum_samples,
    );
    RenderContext::lock(&ctx).yaw = 1.0;
    driven.run();
    assert_eq!(driven.run(), 1);
    assert_eq!(driven.refusals(), [PANIC_REFUSAL, ""]);
}

#[test]
fn a_restart_keeps_what_the_window_was_told() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let token = Arc::new(AtomicBool::new(false));
    for in_hand in [Some(Arc::clone(&token)), None] {
        let (pushes, shown) = channel();
        let mut live = live_loop(&ctx, RecordingUi(pushes));
        live.reports.last_gpu_status = Some("CPU fallback (GPU lost)".into());
        live.reports.last_trace_refusal = Some("a".into());
        live.reports.last_trace_note = Some("b".into());
        live.reports.trace_running = true;
        live.reports.sent = Some(SentCycle {
            stamp: TraceStamp::NONE,
            converged: false,
        });
        live.reports.display_failures = 3;
        live.accum.accum_samples = 9;
        live.probe = Some(Rc::new(always_panics));
        live.in_hand.clone_from(&in_hand);

        supervise::restart(&mut live, &DisplayHandle::detached);

        assert_eq!(
            live.reports.last_gpu_status.as_deref(),
            Some("CPU fallback (GPU lost)")
        );
        assert_eq!(live.reports.last_trace_refusal.as_deref(), Some("a"));
        assert_eq!(live.reports.last_trace_note.as_deref(), Some("b"));
        assert!(live.reports.trace_running);
        assert_eq!(live.accum.accum_samples, 0);
        assert!(live.reports.sent.is_none());
        assert_eq!(live.reports.display_failures, 0);
        assert!(live.probe.is_some());
        match (&live.halted, &in_hand) {
            (Some(halted), Some(token)) => assert!(Arc::ptr_eq(halted, token)),
            (halted, in_hand) => assert_eq!(halted.is_some(), in_hand.is_some()),
        }
        assert!(live.in_hand.is_none());
        assert_eq!(shown.try_iter().count(), 0);
    }
}

#[test]
fn a_retired_graphics_card_stays_retired_after_a_restart() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    for row in [(true, false), (false, true), (false, false)] {
        let mut live = live_loop(&ctx, SilentUi);
        if row.0 {
            live.tracer.gpu_backend.retire();
        }
        if row.1 {
            live.tracer.engine_cache.retire_gpu();
        }

        supervise::restart(&mut live, &DisplayHandle::detached);

        assert_eq!(
            (
                live.tracer.gpu_backend.retired(),
                live.tracer.engine_cache.gpu_retired()
            ),
            row
        );
        if row.0 {
            assert_eq!(
                live.tracer.gpu_backend.status_message(),
                Some("CPU fallback (GPU render thread panicked)")
            );
        }
    }
}

#[test]
fn a_restart_that_fails_has_a_last_word() {
    assert_eq!(
        GAVE_UP_REFUSAL,
        "The live render stopped because of an internal error. Restart the program to try again."
    );
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let told = RefCell::new(Vec::new());
    let panicking = || {
        let mut live = LiveLoop::new(
            Arc::clone(&ctx),
            Rc::new(SilentUi),
            DisplayHandle::detached,
        );
        live.probe = Some(Rc::new(always_panics));
        live
    };

    supervise::run(panicking, &no_display, |text| told.borrow_mut().push(text));
    assert_eq!(told.take(), [GAVE_UP_REFUSAL], "the restart panics");

    supervise::run(
        || panic!("no loop"),
        &DisplayHandle::detached,
        |text| told.borrow_mut().push(text),
    );
    assert_eq!(told.take(), [GAVE_UP_REFUSAL], "the first build panics");

    RenderContext::lock(&ctx).running = false;
    supervise::run(
        || live_loop(&ctx, SilentUi),
        &DisplayHandle::detached,
        |text| told.borrow_mut().push(text),
    );
    assert_eq!(told.take(), [] as [&str; 0], "an ordinary stop");
}

#[test]
fn a_step_says_when_the_loop_was_told_to_stop() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let mut live = live_loop(&ctx, SilentUi);
    assert!(supervise::step(&mut live, &DisplayHandle::detached));
    RenderContext::lock(&ctx).running = false;
    assert!(!supervise::step(&mut live, &DisplayHandle::detached));
}
