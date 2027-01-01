//! What reaches a parked loop without an edit: each thing another thread delivers wakes it,
//! and the next iteration shows it. And what a loop that renders nothing tells the UI: the
//! announced trace ends, and the refusal line says why a pass cannot run.

use super::{
    pass::CAMERA_REFUSAL,
    state::LiveLoop,
    test_support::{HANG, RecordingUi, Shown, Stepped, combining, context, live_loop, start},
};
use crate::{
    bridge::{
        render_thread::{
            PoseHolds, RenderContext,
            context::snapshot_frame_inputs,
            display_thread::DisplayHandle,
            frame_helpers::ProgressAfterStop,
            gpu_backend::PREPARING_STATUS,
            metrics_worker::MetricsWorker,
            test_materials::broken,
            tray_shadow_worker::{Delivery, Refusal, TrayShadowWorker},
        },
        sample_cursor::{LiveEpoch, tests::apply_frame},
    },
    settings::model::{LiveComputeTarget, LocalComputeTarget},
};
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{DEFAULT_POSE, LightingPreset},
    },
    renderer::{engine::RenderEngine, whitted::WhittedDecline},
};
use pleochroma_net::client::Accumulator;
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

/// A driver that reports the remote samples shown at the end of each iteration.
fn stepped(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
) -> Stepped<u32> {
    start(ctx, prepare, |live| live.accum.last_displayed_remote_samples)
}

/// A loop whose camera makes every pass impossible, with the Stone Shadow on and a builder the
/// test plays.
fn shadow_loop(ctx: &Arc<Mutex<RenderContext>>) -> (Stepped<u32>, Receiver<Delivery>) {
    let (hand_over, delivery) = channel();
    let driven = stepped(ctx, move |live| {
        let wake = Arc::clone(&RenderContext::lock(&live.ctx).wake);
        let (worker, builder) = TrayShadowWorker::without_builder(wake);
        live.scene.shadow_worker = worker;
        let _ = hand_over.send(builder);
    });
    (driven, delivery)
}

fn shadow_context() -> Arc<Mutex<RenderContext>> {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    RenderContext::lock(&ctx).switches.stone_shadow = true;
    ctx
}

fn failed_note(shown: &[Shown]) -> bool {
    shown
        .iter()
        .any(|shown| matches!(shown, Shown::Note(note) if note.contains(Refusal::Failed.message())))
}

/// A Stone Shadow refusal that arrives from the builder ends the park and is shown, with no
/// edit. Fails without the builder's wake (the iteration never ends).
#[test]
fn a_parked_loop_shows_a_stone_shadow_refusal_without_an_edit() {
    let (driven, delivery) = shadow_loop(&shadow_context());
    let delivery = delivery.recv_timeout(HANG).expect("the loop is built");
    driven.step_until_parked();
    driven.assert_stays_parked();
    assert!(!failed_note(&driven.pushed()), "nothing has failed yet");

    assert!(delivery.fail_pending(), "a build was requested");
    driven.ended();
    driven.step_until_parked();
    assert!(
        failed_note(&driven.pushed()),
        "the refusal is on the note line"
    );
}

/// The pause after a released pose drag ends by time; a loop about to park does not wait for
/// an edit to notice. Fails when it parks with the build still held back (the first iteration
/// never ends), and the control shows a held stone still parks without a build.
#[test]
fn a_settling_pose_does_not_leave_the_shadow_unbuilt_in_a_parked_loop() {
    let ctx = shadow_context();
    let (hand_over, delivery) = channel();
    let driven = stepped(&ctx, move |live| {
        // Released, with a pause that has an hour left.
        let later = Instant::now() + Duration::from_secs(3600);
        live.scene.pose_hold.builds_allowed(true, later);
        let wake = Arc::clone(&RenderContext::lock(&live.ctx).wake);
        let (worker, builder) = TrayShadowWorker::without_builder(wake);
        live.scene.shadow_worker = worker;
        let _ = hand_over.send(builder);
    });
    let delivery = delivery.recv_timeout(HANG).expect("the loop is built");
    driven.step();
    driven.ended();
    driven.step_until_parked();
    assert!(delivery.fail_pending(), "the build started");

    let holds: [fn(&mut PoseHolds); 2] = [
        |pose| pose.drag_held = true,
        |pose| pose.slider_held = true,
    ];
    for hold in holds {
        let held = shadow_context();
        hold(&mut RenderContext::lock(&held).holds.pose);
        let (driven, delivery) = shadow_loop(&held);
        let delivery = delivery.recv_timeout(HANG).expect("the loop is built");
        driven.step_until_parked();
        driven.assert_stays_parked();
        assert!(!delivery.fail_pending(), "a held stone starts no build");
    }
}

/// A metrics result wakes a parked loop, which sends it without a display cycle. Fails without
/// the worker's wake (the iteration never ends) or without the push before the park.
#[test]
fn a_parked_loop_pushes_a_metrics_result() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let (hand_over, publisher) = channel();
    let driven = stepped(&ctx, move |live| {
        let wake = Arc::clone(&RenderContext::lock(&live.ctx).wake);
        let (worker, publish) = MetricsWorker::without_thread(wake);
        live.reports.metrics_worker = worker;
        let _ = hand_over.send(publish);
    });
    let publisher = publisher.recv_timeout(HANG).expect("the loop is built");
    driven.step_until_parked();
    driven.assert_stays_parked();
    assert!(!driven.pushed().contains(&Shown::Metrics(1)));

    publisher.publish_one();
    driven.ended();
    driven.step_until_parked();
    assert!(driven.pushed().contains(&Shown::Metrics(1)));
}

/// Remote samples of a combined image are shown by a loop whose own pass cannot run. The wake
/// is the one the remote frame handler gives (its own test is beside it). Fails when the park
/// path shows nothing.
#[test]
fn a_parked_loop_shows_the_remote_samples_that_arrived() {
    let (ctx, _epoch, chunk) = combining(f32::NAN, 16, 4);
    let driven = stepped(&ctx, |_| {});
    driven.step_until_parked();
    driven.assert_stays_parked();

    apply_frame(&chunk, 1, 0, 4, 1.0);
    driven.wake.notify();
    assert_eq!(driven.ended(), 0, "read before the samples arrived");
    driven.step_until_parked();
    driven.wake.notify();
    assert_eq!(driven.ended(), 4, "shown before the park");
}

/// A remote computer's loss reaches the note line, once also when the local passes lost
/// light too, in both compute targets; a clean remote picture shows no note. Fails when the
/// loop reads only the local report.
#[test]
fn the_note_line_tells_a_remote_loss_once() {
    use crate::bridge::solve_note::SOLVE_NOTE;
    use pleochroma::optics::raytracer::FieldSolveFailures;
    use pleochroma_net::{
        messages::{FrameHeader, LostLight, StreamEvent},
        radiance,
    };

    for target in [LiveComputeTarget::Both, LiveComputeTarget::RemoteOnly] {
        for (lossy, local) in [(false, false), (true, false), (true, true)] {
            let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
            let chunk = Arc::new(Mutex::new(Accumulator::new(8, 8)));
            {
                let mut held = RenderContext::lock(&ctx);
                held.target_samples = 16;
                held.live_compute_target = target;
                let epoch = Arc::new(LiveEpoch::new(8, 8, 16).for_scene(held.scene_generation()));
                let reserved = epoch.claim_remote(4).expect("the epoch has samples");
                chunk
                    .lock()
                    .expect("a new accumulator")
                    .begin_request_for_range(1, reserved.first_sample(), reserved.samples());
                epoch.begin_chunk(reserved, Arc::clone(&chunk));
                held.remote.active = true;
                held.dirty = true;
                held.live_epoch = Some(epoch);
            }
            let bytes = radiance::encode(&[glam::Vec3::ONE; 64]);
            let lost = LostLight {
                solves: u64::from(lossy) * 3,
                pixels: u32::from(lossy),
            };
            let header = FrameHeader::for_payload_sized(1, 0, 4, (8, 8), &bytes).with_lost(lost);
            chunk
                .lock()
                .expect("the chunk")
                .apply(&StreamEvent::Frame(header), Some(&bytes))
                .expect("a loss that fits the picture");
            let (pushes, shown) = channel();
            let mut live = live_loop(&ctx, RecordingUi(pushes));
            if local {
                let mut failures = FieldSolveFailures::NONE;
                failures.record(0);
                live.accum.solve_report.record(0, failures);
            }
            // The note step of one iteration, without the passes or the park behind it.
            let frame = live.frame(snapshot_frame_inputs(&ctx), Instant::now());
            live.publish_notes(&frame, None);
            let note = shown
                .try_iter()
                .filter_map(|shown| match shown {
                    Shown::Note(note) => Some(note),
                    _ => None,
                })
                .last()
                .unwrap_or_default();
            assert_eq!(
                note.matches(SOLVE_NOTE).count(),
                usize::from(lossy),
                "{target:?} {local}: {note}"
            );
        }
    }
}

/// A park ends the announced trace, once: a wake that changes nothing parks again without
/// repeating it. Fails when the park leaves the announced trace running.
#[test]
fn a_park_ends_the_announced_trace_once() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let driven = stepped(&ctx, |_| {});
    driven.step_until_parked();
    assert_eq!(
        driven.activity(),
        [Shown::Announced, Shown::Stopped(ProgressAfterStop::Clear)]
    );

    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// While a remote chunk of a combined image is being traced the picture progresses, so the
/// activity stays; it ends when the chunk ends with no other. Fails when the park stops it at
/// once, or never.
#[test]
fn a_combined_image_keeps_its_activity_while_a_remote_chunk_runs() {
    let (ctx, epoch, chunk) = combining(f32::NAN, 16, 4);
    let driven = stepped(&ctx, |_| {});
    driven.step_until_parked();
    assert_eq!(driven.activity(), [Shown::Announced]);

    apply_frame(&chunk, 1, 0, 4, 1.0);
    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0], "still arriving");

    epoch.finish_chunk().expect("the chunk was in flight");
    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(
        driven.activity(),
        [Shown::Stopped(ProgressAfterStop::Clear)]
    );
}

/// Whatever stops the trace in the middle ends its activity, once. The progress stays where it
/// still describes the picture and is taken back for a refused material. Fails when the activity is
/// left running in one of the cases.
#[test]
fn whatever_suspends_a_running_trace_ends_its_activity() {
    type Suspend = fn(&mut RenderContext);
    let cases: [(&str, Suspend, ProgressAfterStop); 6] = [
        (
            "paused",
            |c| c.suspend.paused = true,
            ProgressAfterStop::Keep,
        ),
        (
            "view hidden",
            |c| c.suspend.tab_visible = false,
            ProgressAfterStop::Keep,
        ),
        (
            "export",
            |c| c.export_active_count = 1,
            ProgressAfterStop::Keep,
        ),
        (
            "remote owns the image",
            |c| {
                c.live_compute_target = LiveComputeTarget::RemoteOnly;
                c.remote.active = true;
                c.remote.answered = true;
                c.dirty = true;
            },
            ProgressAfterStop::Keep,
        ),
        (
            "material refused",
            |c| {
                c.material_unresolved = Some("Unknown material.".to_owned());
                c.dirty = true;
            },
            ProgressAfterStop::Clear,
        ),
        ("no picture size", |c| c.width = 0, ProgressAfterStop::Keep),
    ];
    for (name, suspend, progress) in cases {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        RenderContext::lock(&ctx).target_samples = 16;
        let driven = stepped(&ctx, |_| {});
        driven.run();
        assert_eq!(driven.activity(), [Shown::Announced], "{name}: running");

        suspend(&mut RenderContext::lock(&ctx));
        driven.step_until_parked();
        assert_eq!(driven.activity(), [Shown::Stopped(progress)], "{name}");
        driven.wake.notify();
        driven.ended();
        driven.step_until_parked();
        assert_eq!(driven.activity(), [] as [Shown; 0], "{name}: once");
    }
}

/// A material that resolves to nothing stops the trace and the loop waits, as for a
/// suspension; nothing stands in for it.
#[test]
fn a_loop_without_a_material_stops_its_trace_and_waits() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    RenderContext::lock(&ctx).target_samples = 16;
    let driven = stepped(&ctx, |_| {});
    driven.run();
    assert_eq!(driven.activity(), [Shown::Announced]);

    {
        let mut held = RenderContext::lock(&ctx);
        held.material_name = "No Such Stone".to_owned();
        held.dirty = true;
    }
    driven.step_until_parked();
    assert_eq!(
        driven.activity(),
        [Shown::Stopped(ProgressAfterStop::Clear)]
    );
    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// The refusal of the snapshot reaches the refusal line and nothing is traced.
#[test]
fn a_frame_without_a_material_traces_nothing_and_says_why() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    RenderContext::lock(&ctx).material_name = "No Such Stone".to_owned();
    let driven = stepped(&ctx, |_| {});
    driven.step_until_parked();
    let pushed = driven.pushed();
    assert!(
        pushed.contains(&Shown::Refusal(
            "Material No Such Stone is not in the library. Pick a material in the Stone tab, \
             or save the custom material again."
                .to_owned()
        )),
        "{pushed:?}"
    );
    assert!(!pushed.contains(&Shown::Announced), "nothing is traced");

    RenderContext::lock(&ctx).material_name = "Diamond".to_owned();
    driven.ended();
    driven.run();
    assert_eq!(driven.refusals(), [""]);
}

/// A finished picture has ended its activity itself; a pause afterwards stops nothing, so the
/// shown "Complete" stays. Fails when every suspension pushes a stop.
#[test]
fn a_pause_after_the_picture_finished_stops_nothing() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
    // The preview, then the two samples of the target.
    driven.settle(|samples| (samples == 2).then_some(()));
    let _ = driven.pushed();
    RenderContext::lock(&ctx).suspend.paused = true;
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
}

/// A loop whose display thread the system refused says so on the refusal line, ends a running
/// activity, traces nothing and parks; a wake that changes nothing repeats neither. Fails when
/// it traces into the dropped channel (an announce, and no park).
#[test]
fn a_refused_display_thread_is_told_and_parks_the_loop() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    let driven = stepped(&ctx, |live| {
        let error = std::io::Error::other("no more threads");
        live.display = DisplayHandle::refused(&error);
        live.reports.trace_running = true;
    });
    driven.step_until_parked();
    let pushed = driven.pushed();
    assert!(
        pushed
            .iter()
            .any(|shown| matches!(shown, Shown::Refusal(text)
            if text.contains("The live view cannot be drawn") && text.contains("no more threads"))),
        "{pushed:?}"
    );
    assert!(pushed.contains(&Shown::Stopped(ProgressAfterStop::Clear)));
    assert!(!pushed.contains(&Shown::Announced), "nothing is traced");

    driven.wake.notify();
    driven.ended();
    driven.step_until_parked();
    assert_eq!(driven.activity(), [] as [Shown; 0]);
    assert_eq!(driven.refusals(), [] as [String; 0]);
}

/// A view whose pose makes no camera says so on the refusal line, and the line is cleared once
/// the scene changes. Fails when the refusal is only logged.
#[test]
fn an_invalid_camera_is_explained_on_the_refusal_line() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let driven = stepped(&ctx, |_| {});
    driven.step_until_parked();
    assert_eq!(driven.refusals(), [CAMERA_REFUSAL]);

    RenderContext::lock(&ctx).distance = DEFAULT_POSE.distance;
    driven.ended();
    driven.run();
    assert_eq!(driven.refusals(), [""]);
}

/// A scene the Ray-Traced engine declines says why on the same line, and the line is cleared
/// once the scene changes. Fails when the reason is only logged.
#[test]
fn a_declined_scene_is_explained_on_the_refusal_line() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.engine.engine = RenderEngine::RayTraced;
        held.lighting_preset = LightingPreset::UvLamp365;
    }
    let driven = stepped(&ctx, |_| {});
    // This decline is known before a pass, so it suspends the trace like an unresolved
    // material: the loop rests until an edit.
    driven.step_until_parked();
    let pushed = driven.pushed();
    assert!(
        pushed.contains(&Shown::Refusal(WhittedDecline::UvLamp.message().to_owned())),
        "{pushed:?}"
    );
    assert!(!pushed.contains(&Shown::Announced), "nothing is traced");

    {
        let mut held = RenderContext::lock(&ctx);
        held.lighting_preset = LightingPreset::RingLights;
        held.dirty = true;
    }
    driven.ended();
    driven.run();
    assert_eq!(driven.refusals(), [""]);
}

/// A material no tracer can draw is told once on the refusal line and the loop parks; the
/// edit that repairs it clears the line. Fails when the refusal is read as a cancel.
#[test]
fn a_material_no_tracer_can_draw_is_explained_and_parks_the_loop() {
    for target in [LocalComputeTarget::Cpu, LocalComputeTarget::CpuGpu] {
        let ctx = context(DEFAULT_POSE.distance, target);
        {
            let mut held = RenderContext::lock(&ctx);
            held.material_override = Some(broken());
            held.dirty = true;
        }
        let driven = stepped(&ctx, |_| {});
        driven.step_until_parked();
        driven.assert_stays_parked();
        assert_eq!(
            driven.refusals(),
            ["Material 'Broken' cannot be rendered: the birefringence must be finite and keep \
              the extraordinary index at or above 1."]
        );

        driven.wake.notify();
        driven.ended();
        driven.step_until_parked();
        assert_eq!(driven.refusals(), [] as [String; 0]);

        {
            let mut held = RenderContext::lock(&ctx);
            held.material_override = Some(GemMaterial::diamond());
            held.dirty = true;
        }
        driven.ended();
        driven.run();
        assert_eq!(driven.refusals(), [""]);
    }
}

/// Nothing is prepared for a frame that cannot run, so a parked loop drops the preparing
/// status instead of leaving it up with nobody to clear it. Fails when the park keeps it.
#[test]
fn a_parked_loop_drops_the_preparing_status() {
    let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
    let driven = stepped(&ctx, |live| {
        live.tracer
            .gpu_backend
            .set_ray_status(Some(PREPARING_STATUS));
        live.reports.gpu_status(Some(PREPARING_STATUS));
    });
    driven.step_until_parked();
    let statuses: Vec<Shown> = driven
        .pushed()
        .into_iter()
        .filter(|shown| matches!(shown, Shown::Gpu(_)))
        .collect();
    assert_eq!(
        statuses,
        [
            Shown::Gpu(PREPARING_STATUS.to_owned()),
            Shown::Gpu(String::new())
        ]
    );
}
