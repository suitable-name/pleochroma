//! What a loop with nothing to do waits for, and how fast a picture is traced and shown: an
//! idle loop rests until something changes, only a moving camera is held to the frame pace,
//! and an iteration that neither traced nor showed anything waits for the display.

use super::{
    super::{
        RenderContext,
        display_thread::{Delivery, DisplayHandle, HeldDisplay},
        pacing::{DENOISE_MIN_INTERVAL, FRAME_PACE},
        posed_stone::SHADOW_SETTLE,
    },
    state::LiveLoop,
    test_support::{HANG, Stepped, combining, context, start},
};
use crate::{bridge::sample_cursor::tests::apply_frame, settings::model::LocalComputeTarget};
use pleochroma::optics::raytracer::DEFAULT_POSE;
use std::{
    sync::{Arc, Mutex, mpsc::channel},
    time::{Duration, Instant},
};

/// An edit of the context.
type Edit = fn(&mut RenderContext);

/// A traced scene on the processor.
fn traced() -> Arc<Mutex<RenderContext>> {
    context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu)
}

/// A driver that reports the local samples of its loop.
fn sampling(ctx: &Arc<Mutex<RenderContext>>) -> Stepped<u32> {
    start(ctx, |_| {}, |live| live.accum.accum_samples)
}

/// The iteration parks without a deadline and nothing ends the wait before `event`.
fn wakes_only_by(name: &str, driven: &Stepped<u32>, event: impl FnOnce()) {
    assert_eq!(driven.step_until_parked(), None, "{name}: no clock");
    driven.assert_stays_parked();
    event();
    driven.ended();
}

/// A loop whose display the test answers.
fn held_loop<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    report: impl Fn(&mut LiveLoop) -> R + Send + 'static,
) -> (Stepped<R>, HeldDisplay) {
    let (sender, receiver) = channel();
    let wake = Arc::clone(&RenderContext::lock(ctx).wake);
    let driven = start(
        ctx,
        move |live| {
            let (display, held) = DisplayHandle::held(wake);
            live.display = display;
            // A test that has ended listens no more.
            let _ = sender.send(held);
        },
        report,
    );
    let held = receiver
        .recv_timeout(HANG)
        .expect("the loop thread hands out its display");
    (driven, held)
}

/// The states that one edit ends: no size, hidden, paused and a refused material.
fn suspended_loops_sleep_until_the_edit() {
    let rows: [(&str, Edit, Edit); 4] = [
        ("no size", |c| c.width = 0, |c| c.width = 8),
        (
            "hidden",
            |c| c.suspend.tab_visible = false,
            |c| c.suspend.tab_visible = true,
        ),
        (
            "paused",
            |c| c.suspend.paused = true,
            |c| c.suspend.paused = false,
        ),
        (
            "refused material",
            |c| c.material_unresolved = Some("A".to_owned()),
            |c| c.material_unresolved = Some("B".to_owned()),
        ),
    ];
    for (name, reach, event) in rows {
        let ctx = traced();
        reach(&mut RenderContext::lock(&ctx));
        let driven = sampling(&ctx);
        wakes_only_by(name, &driven, || event(&mut RenderContext::lock(&ctx)));
    }
}

/// A finished picture sleeps until its target rises.
fn a_converged_loop_sleeps_until_the_target_rises() {
    let ctx = traced();
    let driven = sampling(&ctx);
    driven.settle(|samples| (samples == 2).then_some(()));
    wakes_only_by("converged", &driven, || {
        RenderContext::lock(&ctx).target_samples = 4;
    });
}

/// Local + Remote with every sample claimed by the remote chunk: there is nothing to show
/// until samples arrive, and after two of them nothing until the rest does.
fn a_loop_waiting_for_the_remote_sleeps_until_samples_arrive() {
    let (ctx, _epoch, chunk) = combining(DEFAULT_POSE.distance, 4, 4);
    let driven = sampling(&ctx);
    let arrive = |first| {
        apply_frame(&chunk, 1, first, 2, 1.0);
        driven.wake.notify();
    };
    wakes_only_by("nothing to show yet", &driven, || arrive(0));
    driven.run();
    wakes_only_by("the rest is on its way", &driven, || arrive(2));
}

/// Every state with nothing to do sleeps until something changes, and the change ends the
/// sleep.
#[test]
fn an_idle_loop_waits_without_a_clock() {
    suspended_loops_sleep_until_the_edit();
    a_converged_loop_sleeps_until_the_target_rises();
    a_loop_waiting_for_the_remote_sleeps_until_samples_arrive();
}

/// Only the pause after a released pose drag gives the wait a deadline.
#[test]
fn a_released_pose_sets_the_clock_of_an_idle_loop() {
    for held in [false, true] {
        let later = Instant::now() + Duration::from_secs(3600);
        let ctx = traced();
        RenderContext::lock(&ctx).holds.pose.drag_held = held;
        let driven = start(
            &ctx,
            move |live| {
                live.scene.pose_hold.builds_allowed(true, later);
            },
            |live| live.accum.accum_samples,
        );
        driven.settle(|samples| (samples == 2).then_some(()));
        let expected = (!held).then_some(later + SHADOW_SETTLE);
        assert_eq!(driven.step_until_parked(), expected, "held: {held}");
    }
}

/// A still picture is never held to the frame pace, with the denoiser off and on, also while
/// the display is busy. Fails when a due cycle pads the iteration.
#[test]
fn a_still_picture_is_traced_without_pauses() {
    for denoise in [false, true] {
        let ctx = traced();
        {
            let mut held = RenderContext::lock(&ctx);
            held.target_samples = 64;
            held.switches.denoise_enabled = denoise;
        }
        let (driven, display) = held_loop(&ctx, |live| {
            let report = (
                live.tracer.passes.len(),
                live.paced,
                live.accum.accum_samples,
            );
            // A cycle is due in the next iteration, without a clock.
            live.accum.last_cycle_at = None;
            report
        });
        driven.run();
        display
            .next()
            .expect("the preview")
            .settle(Delivery::Shown);
        // The first pass of the final picture; its cycle stays in the display for good.
        let (mut passes, _, _) = driven.run();
        let mut last = (0, 0);
        for _ in 0..5 {
            let (now, paced, samples) = driven.run();
            assert_eq!(now, passes + 1, "denoise {denoise}: one pass");
            passes = now;
            last = (paced, samples);
        }
        assert_eq!(last.0, 0, "denoise {denoise}: never paced");
        assert!(last.1 < 64, "denoise {denoise}: still tracing");
    }
}

/// The control: a moving camera keeps the frame pace.
#[test]
fn a_moving_camera_is_held_to_the_frame_pace() {
    let ctx = traced();
    RenderContext::lock(&ctx).holds.camera_moving = true;
    let driven = start(&ctx, |_| {}, |live| live.paced);
    assert_eq!(driven.run(), 1);
    for expected in [2, 3] {
        RenderContext::lock(&ctx).yaw += 0.1;
        assert_eq!(driven.run(), expected);
    }
    RenderContext::lock(&ctx).holds.camera_moving = false;
    assert_eq!(driven.run(), 3, "a still picture is not paced");
}

/// While the display is busy, an iteration with nothing to trace waits for the end of its
/// cycle, without a clock.
#[test]
fn an_iteration_that_cannot_show_waits_for_the_busy_display() {
    let (ctx, _epoch, chunk) = combining(DEFAULT_POSE.distance, 8, 8);
    let (driven, display) = held_loop(&ctx, |live| {
        let shown = live.accum.last_displayed_remote_samples;
        live.accum.last_cycle_at = None;
        shown
    });
    apply_frame(&chunk, 1, 0, 2, 1.0);
    assert_eq!(driven.run(), 2, "a cycle was sent");
    apply_frame(&chunk, 1, 2, 2, 1.0);
    assert_eq!(driven.step_until_parked(), None);
    display
        .next()
        .expect("the first cycle")
        .settle(Delivery::Shown);
    assert_eq!(driven.ended(), 2);
    assert_eq!(driven.run(), 4);
}

/// With a free display whose next cycle is not yet due, the wait ends when it is.
#[test]
fn an_iteration_that_cannot_show_waits_until_the_next_cycle_is_due() {
    for (denoise, gap) in [(true, DENOISE_MIN_INTERVAL), (false, FRAME_PACE)] {
        let later = Instant::now() + Duration::from_secs(3600);
        let (ctx, _epoch, chunk) = combining(DEFAULT_POSE.distance, 8, 8);
        RenderContext::lock(&ctx).switches.denoise_enabled = denoise;
        let driven = start(
            &ctx,
            |_| {},
            move |live| {
                let shown = live.accum.last_displayed_remote_samples;
                live.accum.last_cycle_at = Some(later);
                shown
            },
        );
        apply_frame(&chunk, 1, 0, 2, 1.0);
        assert_eq!(driven.run(), 2);
        apply_frame(&chunk, 1, 2, 2, 1.0);
        assert_eq!(
            driven.step_until_parked(),
            Some(later + gap),
            "denoise {denoise}"
        );
    }
}

/// An iteration that only showed remote samples goes on without a wait.
#[test]
fn a_cycle_that_was_sent_starts_the_next_iteration_at_once() {
    let (ctx, _epoch, chunk) = combining(DEFAULT_POSE.distance, 8, 8);
    let driven = start(
        &ctx,
        |_| {},
        |live| {
            let shown = live.accum.last_displayed_remote_samples;
            live.accum.last_cycle_at = None;
            shown
        },
    );
    apply_frame(&chunk, 1, 0, 2, 1.0);
    assert_eq!(driven.run(), 2);
    apply_frame(&chunk, 1, 2, 2, 1.0);
    assert_eq!(driven.run(), 4);
}
