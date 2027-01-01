//! What the loop books when the display reports what became of a picture.

use super::{
    super::{
        RenderContext,
        adaptive_view::AdaptiveView,
        display_thread::{Delivery, DisplayHandle, DisplayWork, HeldDisplay},
        frame_helpers::ProgressAfterStop,
        metrics_worker::MetricsWorker,
        trace_state::TraceStamp,
        tray_shadow_worker::{Delivery as ShadowDelivery, TrayShadowWorker},
    },
    notes::DISPLAY_REFUSAL,
    state::{LiveLoop, SentCycle},
    test_support::{HANG, RecordingUi, Shown, Stepped, context, live_loop, start},
};
use crate::settings::model::{Backdrop, LiveComputeTarget, LocalComputeTarget};
use pleochroma::{
    optics::raytracer::{DEFAULT_POSE, LightingPreset},
    render_setup::StonePose,
};
use std::sync::{
    Arc, Mutex,
    mpsc::{Receiver, channel},
};

/// A driven loop whose display the test answers.
fn held_loop<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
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
            prepare(live);
        },
        report,
    );
    let held = receiver
        .recv_timeout(HANG)
        .expect("the loop thread hands out its display");
    (driven, held)
}

/// Runs iterations until a finished picture is sent, answering every other one with `Shown`.
fn next_converged<R>(driven: &Stepped<R>, held: &HeldDisplay, most: usize) -> DisplayWork {
    next_converged_reported(driven, held, most).1
}

/// [`next_converged`] with the report of the iteration that sent the picture.
fn next_converged_reported<R>(
    driven: &Stepped<R>,
    held: &HeldDisplay,
    most: usize,
) -> (R, DisplayWork) {
    for _ in 0..most {
        let report = driven.run();
        if let Some(work) = held.next() {
            if work.converged() {
                return (report, work);
            }
            work.settle(Delivery::Shown);
        }
    }
    panic!("no finished picture");
}

#[test]
fn a_converged_picture_that_was_never_shown_leaves_a_trace_to_stop() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let (driven, held) = held_loop(&ctx, |_| {}, |_| {});
    let work = next_converged(&driven, &held, 8);
    let _ = driven.pushed();

    RenderContext::lock(&ctx).suspend.paused = true;
    driven.step_until_parked();
    assert_eq!(
        driven.activity(),
        [Shown::Stopped(ProgressAfterStop::Keep)]
    );

    work.settle(Delivery::Withdrawn);
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// The first picture that reaches the target is handed over as converged, no earlier one is,
/// and once shown it ends the trace.
#[test]
fn a_shown_final_picture_ends_the_trace_by_itself() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let (driven, held) = held_loop(&ctx, |_| {}, |_| {});
    let mut earlier = Vec::new();
    let work = (0..8)
        .find_map(|_| {
            driven.run();
            let work = held.next()?;
            if work.converged() {
                return Some(work);
            }
            earlier.push((work.converged(), work.samples()));
            work.settle(Delivery::Shown);
            None
        })
        .expect("a finished picture");
    assert!(work.converged());
    assert_eq!(work.samples(), 2);
    assert_ne!(earlier, [] as [(bool, u32); 0]);
    assert!(
        earlier
            .iter()
            .all(|&(converged, samples)| !converged && samples < 2),
        "{earlier:?}"
    );
    work.settle(Delivery::Shown);
    driven.step_until_parked();
    let _ = driven.pushed();

    RenderContext::lock(&ctx).suspend.paused = true;
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// The target reaches the loop through the context. Fails when a new sample target starts the
/// accumulation again.
#[test]
fn a_new_sample_target_keeps_the_samples_already_traced() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
    driven.settle(|samples| (samples == 2).then_some(()));

    RenderContext::lock(&ctx).target_samples = 4;
    let mut seen = Vec::new();
    driven.settle(|samples| {
        seen.push(samples);
        (samples == 4).then_some(())
    });
    assert!(seen.iter().all(|&samples| samples >= 2), "{seen:?}");
    assert_eq!(seen.last(), Some(&4));

    RenderContext::lock(&ctx).target_samples = 1;
    assert_eq!(driven.run(), 4);
    driven.step_until_parked();
    driven.wake.notify();
    assert_eq!(driven.ended(), 4);
}

#[test]
fn a_lost_picture_is_sent_again_and_three_losses_are_told() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let (driven, held) = held_loop(&ctx, |_| {}, |_| {});
    let mut work = next_converged(&driven, &held, 8);
    let samples = work.samples();
    let sum = work.sum().to_vec();
    assert_eq!(samples, 2);
    let _ = driven.pushed();

    for _ in 0..2 {
        work.settle(Delivery::Failed);
        driven.run();
        work = held.next().expect("the lost picture comes again");
        assert!(work.converged());
        assert_eq!(work.samples(), samples);
        assert_eq!(work.sum(), sum.as_slice());
    }

    work.settle(Delivery::Failed);
    driven.step_until_parked();
    assert!(held.next().is_none());
    let pushed = driven.pushed();
    let count = |wanted: &Shown| pushed.iter().filter(|shown| *shown == wanted).count();
    assert_eq!(count(&Shown::Stopped(ProgressAfterStop::Clear)), 1);
    assert_eq!(count(&Shown::Refusal(DISPLAY_REFUSAL.to_owned())), 1);

    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert!(held.next().is_none());
    let pushed = driven.pushed();
    assert!(!pushed.contains(&Shown::Stopped(ProgressAfterStop::Clear)));
    assert!(!pushed.contains(&Shown::Refusal(DISPLAY_REFUSAL.to_owned())));

    RenderContext::lock(&ctx).yaw += 0.1;
    driven.ended();
    driven.run();
    held.next()
        .expect("an edit tries again")
        .settle(Delivery::Shown);
    driven.run();
    assert_eq!(driven.refusals(), [""]);
}

/// Fails when the adaptive picture carries another count than the samples of its run, so that
/// the filter smooths a refined picture like a one-sample one.
#[test]
fn an_adaptive_picture_is_filtered_for_the_samples_it_holds() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.target_samples = 64;
        held.options.adaptive_viewport = true;
        held.switches.denoise_enabled = true;
    }
    let (driven, held) = held_loop(
        &ctx,
        |_| {},
        |live| {
            let view = &live.tracer.adaptive_view;
            let mut sum = Vec::new();
            view.write_sum(&mut sum);
            (view.picture_samples(), sum)
        },
    );
    let ((samples, sum), work) = next_converged_reported(&driven, &held, 16);
    assert!(samples >= 32, "the run traced {samples} samples");
    assert_eq!(work.samples(), samples);
    assert_eq!(work.sum(), sum.as_slice());
    assert_eq!(work.flags().samples, 64, "the bar reads complete");
}

/// Fails when a pass that no picture follows builds a full frame.
#[test]
fn a_picture_is_built_only_when_it_is_sent() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.target_samples = 4096;
        held.options.adaptive_viewport = true;
        held.switches.denoise_enabled = false;
    }
    let (driven, held) = held_loop(
        &ctx,
        |live| live.tracer.adaptive_view = AdaptiveView::with_target_noise(1e-6),
        |live| {
            let view = &live.tracer.adaptive_view;
            let report = (view.pictures.get(), view.picture_samples());
            // A picture is due in every iteration.
            live.accum.last_cycle_at = None;
            report
        },
    );
    let mut reached = None;
    for _ in 0..16 {
        let (pictures, samples) = driven.run();
        if samples >= 16 {
            reached = Some((pictures, samples));
            break;
        }
        if let Some(work) = held.next() {
            work.settle(Delivery::Shown);
        }
    }
    let (pictures, mut samples) = reached.expect("the run traces a pass");
    assert_eq!(pictures, 1);

    // The picture stays with the display, which is therefore busy.
    for _ in 0..3 {
        let (pictures, now) = driven.run();
        assert_eq!(pictures, 1);
        assert!(now > samples, "{now} samples after {samples}");
        samples = now;
    }
}

/// A stop behind a finished picture would clear its progress, so a parked loop waits for the
/// window's answer. Fails when the park stops the trace while that picture is on its way.
#[test]
fn a_park_waits_for_the_answer_of_a_finished_picture() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let stamp = TraceStamp::next();
    let (driven, held) = held_loop(
        &ctx,
        move |live| {
            live.reports.sent = Some(SentCycle {
                stamp,
                converged: true,
            });
        },
        |_| {},
    );
    driven.step_until_parked();
    assert_eq!(driven.activity(), [Shown::Announced]);

    held.tell(stamp, Delivery::Shown);
    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(
        driven.activity(),
        [Shown::Stopped(ProgressAfterStop::Clear)]
    );
}

/// Figures that travelled with a picture the window never showed reach the figures card
/// without it.
#[test]
fn figures_of_a_picture_that_was_not_shown_are_sent_again() {
    let rows = [
        (Delivery::Withdrawn, true),
        (Delivery::Failed, true),
        (Delivery::Shown, false),
    ];
    for (answer, again) in rows {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        RenderContext::lock(&ctx).target_samples = 16;
        let (driven, held) = held_loop(
            &ctx,
            |live| {
                let (worker, publish) = MetricsWorker::without_thread(Arc::default());
                publish.publish_one();
                live.reports.metrics_worker = worker;
            },
            |live| live.reports.pushed_metrics_version,
        );
        let figures = || -> Vec<Shown> {
            driven
                .pushed()
                .into_iter()
                .filter(|shown| matches!(shown, Shown::Metrics(_)))
                .collect()
        };
        assert_eq!(driven.run(), 1, "{answer:?}");
        let work = held.next().expect("a cycle was sent");
        let _ = driven.pushed();

        RenderContext::lock(&ctx).suspend.tab_visible = false;
        driven.step_until_parked();
        assert_eq!(figures(), [] as [Shown; 0], "{answer:?}: on its way");

        work.settle(answer);
        driven.ended();
        driven.step_until_parked();
        if again {
            assert_eq!(figures(), [Shown::Metrics(1)], "{answer:?}");
        } else {
            assert_eq!(figures(), [] as [Shown; 0], "{answer:?}");
        }
        driven.wake.notify();
        driven.ended();
        driven.step_until_parked();
        assert_eq!(figures(), [] as [Shown; 0], "{answer:?}: once");
    }
}

/// "Rendering" ends once when the view is suspended while the last filter run is on its way.
#[test]
fn a_finished_picture_that_was_not_shown_ends_its_activity() {
    type Suspend = fn(&mut RenderContext);
    let rows: [(&str, Suspend); 3] = [
        ("view hidden", |c| c.suspend.tab_visible = false),
        ("paused", |c| c.suspend.paused = true),
        ("export", |c| c.export_active_count = 1),
    ];
    for (name, suspend) in rows {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        let (driven, held) = held_loop(&ctx, |_| {}, |live| live.accum.accum_samples);
        let work = next_converged(&driven, &held, 8);
        assert_eq!(work.samples(), 2, "{name}");
        let _ = driven.pushed();

        suspend(&mut RenderContext::lock(&ctx));
        driven.step_until_parked();
        assert_eq!(
            driven.activity(),
            [Shown::Stopped(ProgressAfterStop::Keep)],
            "{name}"
        );

        work.settle(Delivery::Withdrawn);
        driven.ended();
        driven.step_until_parked();
        assert_eq!(driven.activity(), [] as [Shown; 0], "{name}: once");
    }
}

/// The control: a finished picture the window showed has ended its activity itself.
#[test]
fn a_finished_picture_that_was_shown_needs_no_stop() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let (driven, held) = held_loop(&ctx, |_| {}, |live| live.accum.accum_samples);
    next_converged(&driven, &held, 8).settle(Delivery::Shown);
    driven.step_until_parked();
    let _ = driven.pushed();

    RenderContext::lock(&ctx).suspend.tab_visible = false;
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// A driven Remote Only loop with the Stone Shadow on, over a builder the test plays. It reports
/// the samples of the picture.
fn remote_only_loop() -> (Arc<Mutex<RenderContext>>, Stepped<u32>, ShadowDelivery) {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.switches.stone_shadow = true;
        held.lighting_preset = LightingPreset::LightTent;
        held.backdrop = Backdrop::White;
        held.live_compute_target = LiveComputeTarget::RemoteOnly;
    }
    let (hand_over, delivery) = channel();
    let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
    let driven = start(
        &ctx,
        move |live| {
            let (worker, builder) = TrayShadowWorker::without_builder(wake);
            live.scene.shadow_worker = worker;
            // A test that has ended listens no more.
            let _ = hand_over.send(builder);
        },
        |live| live.accum.accum_samples,
    );
    let delivery = delivery.recv_timeout(HANG).expect("the loop is built");
    (ctx, driven, delivery)
}

/// Under Remote Only with Stone Shadow each step of a drag gives a picture at once, and the
/// still picture waits for the exact shadow.
#[test]
fn a_remote_only_drag_previews_without_waiting_for_the_shadow() {
    let (ctx, driven, _delivery) = remote_only_loop();
    {
        let mut held = RenderContext::lock(&ctx);
        held.holds.pose.drag_held = true;
        held.holds.camera_drag_held = true;
    }
    // No map yet: the loop waits.
    driven.step_until_parked();
    for (index, tilt_deg) in [10.0, 11.0].into_iter().enumerate() {
        RenderContext::lock(&ctx).stone_pose = StonePose {
            tilt_deg,
            turn_deg: 0.0,
            spin_deg: 0.0,
        };
        if index == 0 {
            assert_eq!(driven.ended(), 0, "no map yet");
        }
        assert_eq!(driven.run(), 1, "pose {tilt_deg}");
    }

    let (ctx, driven, delivery) = remote_only_loop();
    RenderContext::lock(&ctx).holds.camera_drag_held = true;
    driven.step_until_parked();
    for step in 1..=2 {
        RenderContext::lock(&ctx).light_yaw += 0.2;
        if step == 1 {
            assert_eq!(driven.ended(), 0, "no map yet");
        }
        assert_eq!(driven.run(), 1, "light step {step}");
    }

    RenderContext::lock(&ctx).holds.camera_drag_held = false;
    // The still picture waits.
    driven.step_until_parked();
    assert!(delivery.fail_pending(), "a build was requested");
    assert_eq!(driven.ended(), 0, "the still picture waited");
    assert_eq!(driven.run(), 1, "a refusal ends the wait");
}

/// One case of `settle_display`: what the loop believes, the answer and what is left.
struct Books {
    live: LiveLoop,
    held: HeldDisplay,
    shown: Receiver<Shown>,
}

impl Books {
    fn new() -> Self {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        let (pushes, shown) = channel();
        let mut live = live_loop(&ctx, RecordingUi(pushes));
        let (display, held) = DisplayHandle::held(Arc::default());
        live.display = display;
        Self { live, held, shown }
    }

    fn set(&mut self, sent: SentCycle, announced: TraceStamp, failures: u32) {
        let reports = &mut self.live.reports;
        reports.trace_running = true;
        reports.pushed_metrics_version = 5;
        reports.sent = Some(sent);
        reports.announced = announced;
        reports.display_failures = failures;
        self.live.accum.publication_pending = false;
        self.live.accum.last_displayed_remote_samples = 4;
    }
}

#[test]
fn the_books_follow_the_answer_of_the_newest_cycle() {
    let a = TraceStamp::next();
    let b = TraceStamp::next();
    let c = TraceStamp::next();
    let (ok, gone, lost) = (Delivery::Shown, Delivery::Withdrawn, Delivery::Failed);
    // converged, announced, failures, answer -> running, pending, failures, version
    let rows = [
        (true, a, 2, (b, ok), (false, false, 0, 5)),
        (true, c, 0, (b, ok), (true, false, 0, 5)),
        (false, a, 0, (b, ok), (true, false, 0, 5)),
        (true, a, 1, (b, gone), (true, true, 1, 0)),
        (true, a, 0, (b, lost), (true, true, 1, 0)),
        (true, a, 1, (b, lost), (true, true, 2, 0)),
        (true, a, 2, (b, lost), (false, false, 3, 0)),
        (false, a, 2, (b, lost), (true, false, 3, 0)),
        (true, a, 1, (a, lost), (true, false, 1, 5)),
    ];
    let mut books = Books::new();
    for (index, (converged, announced, failures, (stamp, answer), expected)) in
        rows.into_iter().enumerate()
    {
        let row = index + 1;
        books.set(SentCycle { stamp: b, converged }, announced, failures);
        books.held.tell(stamp, answer);
        books.live.settle_display();
        check_row(&books, row, expected);
    }

    books.set(SentCycle { stamp: b, converged: true }, a, 1);
    books.live.settle_display();
    check_row(&books, 9, (true, false, 1, 5));
}

/// Checks the books after row `row`, whose own columns are `expected`.
fn check_row(books: &Books, row: usize, expected: (bool, bool, u32, u64)) {
    let (running, pending, failures, version) = expected;
    let reports = &books.live.reports;
    let accum = &books.live.accum;
    assert_eq!(reports.trace_running, running, "row {row}");
    assert_eq!(accum.publication_pending, pending, "row {row}");
    assert_eq!(reports.display_failures, failures, "row {row}");
    assert_eq!(reports.pushed_metrics_version, version, "row {row}");
    let remote = if (4..=6).contains(&row) { 0 } else { 4 };
    assert_eq!(accum.last_displayed_remote_samples, remote, "row {row}");
    assert_eq!(reports.sent.is_some(), row == 9, "row {row}");
    let refusal = matches!(row, 7 | 8).then_some(DISPLAY_REFUSAL);
    assert_eq!(reports.display_refusal(), refusal, "row {row}");
    let stops: Vec<_> = books.shown.try_iter().collect();
    if row == 7 {
        assert_eq!(stops, [Shown::Stopped(ProgressAfterStop::Clear)]);
    } else {
        assert_eq!(stops, [] as [Shown; 0], "row {row}");
    }
}
