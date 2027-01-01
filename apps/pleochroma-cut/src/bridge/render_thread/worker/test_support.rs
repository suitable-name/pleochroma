//! What the tests of the live loop share: a loop on a thread of its own that runs one
//! iteration per message, the UIs it pushes to and the small scenes they start from.

use super::{
    frame::{FinalMap, Frame, RemoteView, ShadowFrame, TrayFrame},
    state::LiveLoop,
    ui::ViewportUi,
};
use crate::{
    bridge::{
        render_thread::{
            RenderContext,
            context::{FrameInputs, wake::LoopWake},
            display_thread::DisplayHandle,
            frame_helpers::{FrameActivityFlags, ProgressAfterStop},
            metrics_worker::{MetricsWorker, push_figures_if_due},
        },
        sample_cursor::LiveEpoch,
    },
    gui::background::panic_text,
    harness_support::view_workers::ViewWorkers,
    settings::model::{LiveComputeTarget, LocalComputeTarget},
};
use pleochroma_net::client::Accumulator;
use slint::SharedString;
use std::{
    ops::Deref,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::AtomicBool,
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Only a guard against a hung test; no assertion depends on how long anything takes.
pub(super) const HANG: Duration = Duration::from_secs(120);

/// The samples per pixel of the picture: two passes of one sample each, whatever the pace.
const TARGET: u32 = 2;

/// The iterations [`Stepped::settle`] runs before it gives up.
const SETTLE_LIMIT: u32 = 64;

/// An 8 x 8 picture traced on `target`, seen from `distance`, without the background shadow
/// builder (its map would arrive at a time of its own).
pub(super) fn context(distance: f32, target: LocalComputeTarget) -> Arc<Mutex<RenderContext>> {
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    {
        let mut held = RenderContext::lock(&ctx);
        held.width = 8;
        held.height = 8;
        held.target_samples = TARGET;
        held.local_compute_target = target;
        held.switches.stone_shadow = false;
        held.distance = distance;
    }
    ctx
}

/// A combined image of the 8 x 8 [`context`] seen from `distance`, with `target` samples of
/// which one remote chunk has claimed `claimed`.
pub(super) fn combining(
    distance: f32,
    target: u32,
    claimed: u32,
) -> (
    Arc<Mutex<RenderContext>>,
    Arc<LiveEpoch>,
    Arc<Mutex<Accumulator>>,
) {
    let ctx = context(distance, LocalComputeTarget::Cpu);
    let chunk = Arc::new(Mutex::new(Accumulator::new(8, 8)));
    let epoch = {
        let mut held = RenderContext::lock(&ctx);
        held.target_samples = target;
        held.live_compute_target = LiveComputeTarget::Both;
        let epoch = Arc::new(LiveEpoch::new(8, 8, target).for_scene(held.scene_generation()));
        let reserved = epoch.claim_remote(claimed).expect("the epoch has samples");
        chunk
            .lock()
            .expect("a new accumulator")
            .begin_request_for_range(1, reserved.first_sample(), reserved.samples());
        epoch.begin_chunk(reserved, Arc::clone(&chunk));
        held.remote.active = true;
        held.dirty = true;
        held.live_epoch = Some(Arc::clone(&epoch));
        epoch
    };
    (ctx, epoch, chunk)
}

/// What a loop pushed to its UI.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Note(String),
    Gpu(String),
    Metrics(u64),
    Refusal(String),
    Announced,
    Stopped(ProgressAfterStop),
}

/// A UI that records what it was told.
pub(super) struct RecordingUi(pub(super) Sender<Shown>);

impl RecordingUi {
    fn record(&self, shown: Shown) {
        // A test that has ended listens no more.
        let _ = self.0.send(shown);
    }
}

impl ViewportUi for RecordingUi {
    fn trace_progress(&self, _: Arc<AtomicBool>, _: u64, _: FrameActivityFlags) {
        self.record(Shown::Announced);
    }
    fn trace_stopped(&self, progress: ProgressAfterStop) {
        self.record(Shown::Stopped(progress));
    }
    fn trace_refusal(&self, text: SharedString) {
        self.record(Shown::Refusal(text.to_string()));
    }
    fn trace_note(&self, text: SharedString) {
        self.record(Shown::Note(text.to_string()));
    }
    fn gpu_status(&self, text: SharedString) {
        self.record(Shown::Gpu(text.to_string()));
    }
    fn metrics_if_fresh(&self, worker: &MetricsWorker, pushed_version: &mut u64, ui_idle: bool) {
        let latest = worker.latest();
        let version = latest.0;
        push_figures_if_due(latest, pushed_version, ui_idle, |_| {
            self.record(Shown::Metrics(version));
        });
    }
}

/// A UI that shows nothing.
pub(super) struct SilentUi;

impl ViewportUi for SilentUi {
    fn trace_progress(&self, _: Arc<AtomicBool>, _: u64, _: FrameActivityFlags) {}
    fn trace_stopped(&self, _: ProgressAfterStop) {}
    fn trace_refusal(&self, _: SharedString) {}
    fn trace_note(&self, _: SharedString) {}
    fn gpu_status(&self, _: SharedString) {}
    fn metrics_if_fresh(&self, _: &MetricsWorker, _: &mut u64, _: bool) {}
}

/// A loop over `ctx` that pushes to `ui`, without a display thread and with a metrics worker
/// that publishes only when told: a result would wake a parked loop at a time of its own.
pub(super) fn live_loop(
    ctx: &Arc<Mutex<RenderContext>>,
    ui: impl ViewportUi + 'static,
) -> LiveLoop {
    let mut live = LiveLoop::new(Arc::clone(ctx), Rc::new(ui), DisplayHandle::detached);
    live.reports.metrics_worker = MetricsWorker::without_thread(Arc::default()).0;
    live
}

/// A frame of `inp` started now, without shadow, reflection or remote render.
pub(super) fn plain_frame(inp: FrameInputs) -> Frame {
    Frame {
        inp,
        started: Instant::now(),
        shadow: ShadowFrame {
            map: None,
            reset: false,
            eligible: false,
            final_map: FinalMap {
                needed: false,
                exact: false,
            },
        },
        tray: TrayFrame {
            mirror: None,
            refusal: None,
        },
        remote: RemoteView {
            active: false,
            epoch: None,
            done_now: 0,
        },
    }
}

/// A loop on a thread of its own that runs one iteration per message and reports `R` at the
/// end of each.
pub(super) struct Stepped<R> {
    steps: Sender<()>,
    reports: Receiver<R>,
    parks: Receiver<Option<Instant>>,
    shown: Receiver<Shown>,
    pub(super) wake: Arc<LoopWake>,
}

/// A stepped loop whose owner can stop and join it, including its view workers.
pub(super) struct OwnedStepped<R> {
    driver: Option<Stepped<R>>,
    worker: Option<JoinHandle<()>>,
    ctx: Arc<Mutex<RenderContext>>,
}

impl<R> OwnedStepped<R> {
    /// Stops the live context and joins its worker before the caller can publish a result.
    pub(super) fn finish(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        RenderContext::stop(&self.ctx);
        drop(self.driver.take());
        if let Err(failure) = worker.join() {
            if thread::panicking() {
                eprintln!(
                    "the stepped worker also panicked during capture teardown: {}",
                    panic_text(&*failure)
                );
            } else {
                resume_unwind(failure);
            }
        }
    }
}

impl<R> Drop for OwnedStepped<R> {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

impl<R> Deref for OwnedStepped<R> {
    type Target = Stepped<R>;

    fn deref(&self) -> &Self::Target {
        self.driver.as_ref().expect("the owned loop has not stopped")
    }
}

/// Starts a joined loop with a retirement hook for work owned outside the view-worker registry.
pub(super) fn start_owned<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
    report: impl Fn(&mut LiveLoop) -> R + Send + 'static,
    retire: impl FnOnce(&mut LiveLoop) + Send + 'static,
) -> OwnedStepped<R> {
    let (driver, worker) = spawn_stepped(ctx, prepare, LiveLoop::step_once, report, Some(retire));
    OwnedStepped { driver: Some(driver), worker: Some(worker), ctx: Arc::clone(ctx) }
}

/// Starts the loop over `ctx`: `prepare` runs on it before the first iteration and `report`
/// after each one.
pub(super) fn start<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
    report: impl Fn(&mut LiveLoop) -> R + Send + 'static,
) -> Stepped<R> {
    start_with(ctx, prepare, LiveLoop::step_once, report)
}

/// Like [`start`], with `step` as the iteration; its answer is ignored.
pub(super) fn start_with<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
    step: impl Fn(&mut LiveLoop) -> bool + Send + 'static,
    report: impl Fn(&mut LiveLoop) -> R + Send + 'static,
) -> Stepped<R> {
    // Fault and scheduling tests can deliberately leave a step at a test-owned barrier.
    spawn_stepped(ctx, prepare, step, report, None::<fn(&mut LiveLoop)>).0
}

fn spawn_stepped<R: Send + 'static>(
    ctx: &Arc<Mutex<RenderContext>>,
    prepare: impl FnOnce(&mut LiveLoop) + Send + 'static,
    step: impl Fn(&mut LiveLoop) -> bool + Send + 'static,
    report: impl Fn(&mut LiveLoop) -> R + Send + 'static,
    retire: Option<impl FnOnce(&mut LiveLoop) + Send + 'static>,
) -> (Stepped<R>, JoinHandle<()>) {
    let wake = Arc::clone(&RenderContext::lock(ctx).wake);
    let parks = wake.probe_parks();
    let (steps, next) = channel::<()>();
    let (ended, reports) = channel();
    let (pushes, shown) = channel();
    let ctx = Arc::clone(ctx);
    let worker = thread::spawn(move || {
        let drive = |live: &mut LiveLoop| {
            prepare(live);
            for () in next {
                step(live);
                if ended.send(report(live)).is_err() {
                    break;
                }
            }
        };
        if let Some(retire) = retire {
            drain_with_children(|| {
                let mut live = live_loop(&ctx, RecordingUi(pushes));
                let outcome = catch_unwind(AssertUnwindSafe(|| drive(&mut live)));
                retire(&mut live);
                if let Err(failure) = outcome {
                    resume_unwind(failure);
                }
            });
        } else {
            drive(&mut live_loop(&ctx, RecordingUi(pushes)));
        }
    });
    (Stepped { steps, reports, parks, shown, wake }, worker)
}

fn drain_with_children(work: impl FnOnce()) {
    let children = ViewWorkers::begin();
    let outcome = catch_unwind(AssertUnwindSafe(work));
    children.end();
    let drained = children.drained_within(HANG);
    let panicked = children.take_panicked();
    if let Err(failure) = outcome {
        if !drained || !panicked.is_empty() {
            eprintln!(
                "the stepped worker's children did not shut down cleanly: running {:?}, panicked {panicked:?}",
                children.remaining()
            );
        }
        resume_unwind(failure);
    }
    assert!(drained, "the stepped worker left children running: {:?}", children.remaining());
    assert_eq!(panicked, [] as [&str; 0], "a stepped child panicked");
}

impl<R> Stepped<R> {
    /// Starts an iteration.
    pub(super) fn step(&self) {
        self.steps.send(()).expect("the loop thread is alive");
    }

    /// Returns once the running iteration is parked, with the deadline of its wait.
    pub(super) fn parked(&self) -> Option<Instant> {
        let until = self.parks.recv_timeout(HANG).expect("the iteration parks");
        // The waiter told of its park under this lock, so it has released it by waiting.
        let _ = self.wake.epoch();
        until
    }

    /// Whether the loop parked since the last read.
    pub(super) fn has_parked(&self) -> bool {
        self.parks.try_recv().is_ok()
    }

    /// Starts an iteration and returns once it is parked, with the deadline of its wait.
    pub(super) fn step_until_parked(&self) -> Option<Instant> {
        self.step();
        self.parked()
    }

    /// The end of the running iteration.
    pub(super) fn ended(&self) -> R {
        self.reports.recv_timeout(HANG).expect("the iteration ends")
    }

    /// One iteration that ends by itself.
    pub(super) fn run(&self) -> R {
        self.step();
        self.ended()
    }

    /// Runs iterations until `done` answers.
    pub(super) fn settle<T>(&self, mut done: impl FnMut(R) -> Option<T>) -> T {
        for _ in 0..SETTLE_LIMIT {
            if let Some(answer) = done(self.run()) {
                return answer;
            }
        }
        panic!("the loop did not settle");
    }

    /// Nothing arrived: a wake-up without a delivery leaves the loop parked.
    pub(super) fn assert_stays_parked(&self) {
        self.wake.wake_without_edit();
        assert!(self.reports.try_recv().is_err(), "still parked");
    }

    /// Everything pushed since the last read.
    pub(super) fn pushed(&self) -> Vec<Shown> {
        self.shown.try_iter().collect()
    }

    /// The announces and stops pushed since the last read.
    pub(super) fn activity(&self) -> Vec<Shown> {
        self.pushed()
            .into_iter()
            .filter(|shown| matches!(shown, Shown::Announced | Shown::Stopped(_)))
            .collect()
    }

    /// The note line's texts pushed since the last read.
    pub(super) fn notes(&self) -> Vec<String> {
        self.pushed()
            .into_iter()
            .filter_map(|shown| match shown {
                Shown::Note(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    /// The refusal line's texts pushed since the last read.
    pub(super) fn refusals(&self) -> Vec<String> {
        self.pushed()
            .into_iter()
            .filter_map(|shown| match shown {
                Shown::Refusal(text) => Some(text),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::pass::CAMERA_REFUSAL, *};
    use crate::gui::thread_start::start_view_worker;
    use pleochroma::optics::raytracer::DEFAULT_POSE;

    #[test]
    fn an_owned_driver_releases_a_parked_loop_and_joins_its_held_child() {
        let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
        let (release, wait_to_exit) = channel();
        let (ended, exited) = channel();
        let (retired, retiring) = channel();
        let driven = start_owned(
            &ctx,
            move |_| {
                start_view_worker("stepped-test-child", move || {
                    wait_to_exit.recv_timeout(HANG).expect("the owner releases the child");
                    ended.send(()).expect("the owner can observe the exit");
                })
                .expect("start the test child");
            },
            |_| (),
            move |live| {
                let running = RenderContext::lock_for_loop(&live.ctx).running;
                retired.send(running).expect("the owner observes retirement");
            },
        );
        driven.step_until_parked();
        thread::scope(|scope| {
            let finishing = scope.spawn(move || driven.finish());
            let stopped = retiring.recv_timeout(HANG);
            let held = !finishing.is_finished();
            let released = release.send(());
            finishing.join().expect("the owned loop drains");
            assert_eq!(stopped, Ok(false), "shutdown stopped and woke the actual loop");
            assert!(held, "the loop must wait for its held child");
            assert_eq!(released, Ok(()));
            assert_eq!(exited.try_recv(), Ok(()), "the child exited before the join returned");
        });
    }

    #[test]
    fn an_owned_driver_runs_retirement_and_propagates_the_workers_panic() {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        let (retired, retiring) = channel();
        let driven = start_owned(
            &ctx,
            |_| panic!("injected stepped worker failure"),
            |_| (),
            move |_| retired.send(()).expect("the owner sees retirement"),
        );
        let failure = catch_unwind(AssertUnwindSafe(|| driven.finish())).expect_err("the join propagates the panic");
        assert_eq!(failure.downcast_ref::<&str>(), Some(&"injected stepped worker failure"));
        assert_eq!(retiring.try_recv(), Ok(()));
    }

    #[test]
    fn an_owned_driver_joins_on_capture_unwind_and_keeps_the_capture_panic() {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        let (retired, retiring) = channel();
        let outcome: thread::Result<()> = catch_unwind(AssertUnwindSafe(|| {
            let _driven = start_owned(
                &ctx,
                |_| panic!("second failure in the worker"),
                |_| (),
                move |_| retired.send(()).expect("the owner sees retirement"),
            );
            panic!("first failure in the capture");
        }));
        let failure = outcome.expect_err("capture unwind keeps the original failure");
        assert_eq!(failure.downcast_ref::<&str>(), Some(&"first failure in the capture"));
        assert_eq!(retiring.try_recv(), Ok(()));
    }

    /// The recording UI takes the decision of the window: a newer evaluation is sent, once,
    /// while the UI is idle.
    #[test]
    fn the_recording_ui_sends_figures_like_the_window() {
        let (worker, publish) = MetricsWorker::without_thread(Arc::default());
        publish.publish_one();
        let (pushes, shown) = channel();
        let ui = RecordingUi(pushes);
        // pushed version, UI idle -> recorded, version after
        let rows = [
            (0, true, true, 1),
            (1, true, false, 1),
            (0, false, false, 0),
            (2, true, false, 2),
        ];
        for (index, (version, ui_idle, sent, version_after)) in rows.into_iter().enumerate() {
            let row = index + 1;
            let mut pushed_version = version;
            ui.metrics_if_fresh(&worker, &mut pushed_version, ui_idle);
            let recorded: Vec<_> = shown.try_iter().collect();
            if sent {
                assert_eq!(recorded, [Shown::Metrics(1)], "row {row}");
            } else {
                assert_eq!(recorded, [] as [Shown; 0], "row {row}");
            }
            assert_eq!(pushed_version, version_after, "row {row}");
        }
    }

    #[test]
    fn the_driver_reports_a_park_and_the_end_of_an_iteration() {
        let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
        let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
        driven.step_until_parked();
        driven.assert_stays_parked();
        driven.wake.notify();
        assert_eq!(driven.ended(), 0);
        assert_eq!(driven.refusals(), [CAMERA_REFUSAL]);
    }

    #[test]
    fn the_driver_tells_a_park_once() {
        let ctx = context(f32::NAN, LocalComputeTarget::Cpu);
        let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
        driven.step();
        let deadline = Instant::now() + HANG;
        while !driven.has_parked() {
            assert!(Instant::now() < deadline, "the iteration parks");
            thread::yield_now();
        }
        assert!(!driven.has_parked(), "the park has been read");
        // The waiter told of its park under this lock, so it has released it by waiting.
        let _ = driven.wake.epoch();
        driven.wake.notify();
        assert_eq!(driven.ended(), 0);
    }

    #[test]
    fn the_driver_runs_until_the_report_is_what_the_test_wants() {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
        let mut seen = Vec::new();
        let last = driven.settle(|samples| {
            seen.push(samples);
            (samples == 2).then_some(samples)
        });
        assert_eq!(last, 2);
        assert_eq!(seen, [1, 1, 2], "the preview, then the finished picture");
    }

    #[test]
    #[should_panic(expected = "the loop did not settle")]
    fn the_driver_gives_up_on_a_loop_that_never_settles() {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        RenderContext::lock(&ctx).target_samples = 100_000;
        let driven = start(&ctx, |_| {}, |live| live.accum.accum_samples);
        driven.settle(|_| None::<()>);
    }

    /// A driver whose UI was told one thing of each kind, on a picture of no size, which
    /// pushes nothing itself.
    fn told() -> Stepped<()> {
        let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
        RenderContext::lock(&ctx).width = 0;
        let driven = start(
            &ctx,
            |live| {
                let ui = &live.reports.ui;
                ui.trace_note("a note".into());
                ui.trace_refusal("a refusal".into());
                ui.trace_stopped(ProgressAfterStop::Keep);
                ui.gpu_status("a status".into());
            },
            |_| {},
        );
        // Waits for the loop thread, so everything above has arrived.
        driven.step_until_parked();
        driven
    }

    #[test]
    fn the_recording_ui_sorts_what_it_was_told() {
        let driven = told();
        assert_eq!(driven.notes(), ["a note"]);
        assert_eq!(driven.notes(), [] as [String; 0]);

        let driven = told();
        assert_eq!(driven.refusals(), ["a refusal"]);
        assert_eq!(driven.refusals(), [] as [String; 0]);

        let driven = told();
        assert_eq!(
            driven.activity(),
            [Shown::Stopped(ProgressAfterStop::Keep)]
        );
        assert_eq!(driven.activity(), [] as [Shown; 0]);

        let driven = told();
        assert_eq!(
            driven.pushed(),
            [
                Shown::Note("a note".to_owned()),
                Shown::Refusal("a refusal".to_owned()),
                Shown::Stopped(ProgressAfterStop::Keep),
                Shown::Gpu("a status".to_owned()),
            ]
        );
        assert_eq!(driven.pushed(), [] as [Shown; 0]);
    }
}
