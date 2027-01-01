//! Tests of the own lane's thread: how it ends, and what ends its sleep.
//!
//! The lane runs its real loop. A test learns that it went to sleep from the lane's wake
//! (with the limit of the sleep), so it acts on a sleeping lane without sleeping itself. Where
//! a heartbeat deadline has to pass, the test raises the wake in place of the timer.

use super::*;
use crate::{
    blocks::{lock::lock, thread_start::spawn_named},
    cli::ComputeMode,
    serve::Outgoing,
    test_support::{WAIT, tiny_scene},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::BatchItem;
use std::sync::{
    Mutex,
    atomic::{AtomicU32, AtomicU64},
};

/// Records what the lane reports.
#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Recorder {
    fn events(&self) -> Vec<String> {
        lock(&self.0).clone()
    }
}

impl LaneSink for Recorder {
    fn on_lane_event(&self, _key: &LaneKey, event: LaneEvent) {
        lock(&self.0).push(format!("{event:?}"));
    }
}

fn cpu_env() -> PipelineEnv {
    PipelineEnv {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 1,
        compute_mode: ComputeMode::OnlyCpu,
    }
}

/// A pipeline that traces nothing: its events are what the test sends it.
struct Source {
    events: mpsc::Receiver<Outgoing>,
    total: Arc<AtomicU32>,
    rows: Arc<AtomicU64>,
    /// The wait asked of each look.
    looks: Arc<Mutex<Vec<Duration>>>,
    /// The cancel flag of each submitted batch.
    submitted: mpsc::Sender<Arc<AtomicBool>>,
    /// One message per `flags_raised`.
    raised: mpsc::Sender<()>,
    /// Sent a `Stop` during the first look, which is after the lane emptied its commands and
    /// before it sleeps.
    stop_at_first_look: Option<WakingSender<LaneCommand>>,
}

impl BatchPipeline for Source {
    fn submit(&mut self, batch: QueuedBatch) {
        let _ = self.submitted.send(batch.cancel);
    }

    fn cancel(&mut self, _request_id: u32) {}

    fn flags_raised(&self) {
        let _ = self.raised.send(());
    }

    fn recv_timeout(&self, wait: Duration) -> Result<Outgoing, mpsc::RecvTimeoutError> {
        let first = {
            let mut looks = lock(&self.looks);
            looks.push(wait);
            looks.len() == 1
        };
        if first && let Some(cmd) = &self.stop_at_first_look {
            let _ = cmd.send(LaneCommand::Stop);
        }
        self.events.try_recv().map_err(|why| match why {
            mpsc::TryRecvError::Empty => mpsc::RecvTimeoutError::Timeout,
            mpsc::TryRecvError::Disconnected => mpsc::RecvTimeoutError::Disconnected,
        })
    }

    fn try_recv(&self) -> Option<Outgoing> {
        None
    }

    fn heartbeat_total(&self) -> u32 {
        self.total.load(Ordering::Relaxed)
    }

    fn heartbeat_rows(&self) -> u64 {
        self.rows.load(Ordering::Relaxed)
    }

    fn status_total(&self) -> u32 {
        0
    }

    fn shutdown(self: Box<Self>, _join: bool) {}
}

/// A running own lane on a [`Source`].
struct Rig {
    cmd: WakingSender<LaneCommand>,
    events: WakingSender<Outgoing>,
    wake: Arc<Wake>,
    sleeps: mpsc::Receiver<Option<Duration>>,
    submitted: mpsc::Receiver<Arc<AtomicBool>>,
    raised: mpsc::Receiver<()>,
    total: Arc<AtomicU32>,
    rows: Arc<AtomicU64>,
    looks: Arc<Mutex<Vec<Duration>>>,
    sink: Arc<Recorder>,
    ended: mpsc::Receiver<Result<bool, String>>,
}

impl Rig {
    /// Starts the lane's loop; `stop_at_first_look` as in [`Source`].
    fn start(stop_at_first_look: bool) -> Self {
        let wake = Arc::new(Wake::default());
        let sleeps = wake.watch_sleeps();
        let (cmd, commands) = mpsc::channel();
        let cmd = WakingSender::waking(cmd, Arc::clone(&wake));
        let (events, event_rx) = mpsc::channel();
        let events = WakingSender::waking(events, Arc::clone(&wake));
        let (submitted_tx, submitted) = mpsc::channel();
        let (raised_tx, raised) = mpsc::channel();
        let total = Arc::new(AtomicU32::new(0));
        let rows = Arc::new(AtomicU64::new(0));
        let looks = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::new(Recorder::default());
        let mut lane = OwnLane {
            pipeline: Box::new(Source {
                events: event_rx,
                total: Arc::clone(&total),
                rows: Arc::clone(&rows),
                looks: Arc::clone(&looks),
                submitted: submitted_tx,
                raised: raised_tx,
                stop_at_first_look: stop_at_first_look.then(|| cmd.clone()),
            }),
            key: LaneKey::Own,
            sink: Arc::<Recorder>::clone(&sink),
            commands,
            flags: BTreeMap::new(),
            last_request_id: 0,
            last_total: 0,
            last_rows: 0,
            cancel_bound: Duration::from_secs(3600),
            wake: Arc::clone(&wake),
        };
        let (done, ended) = mpsc::channel();
        spawn_named("own-lane-wake-test", move || {
            let _ = done.send(lane.serve());
        })
        .expect("the system starts the test thread");
        Self {
            cmd,
            events,
            wake,
            sleeps,
            submitted,
            raised,
            total,
            rows,
            looks,
            sink,
            ended,
        }
    }

    /// The limit of the next sleep the lane begins.
    fn asleep(&self) -> Option<Duration> {
        self.sleeps
            .recv_timeout(WAIT)
            .expect("the lane goes to sleep")
    }

    fn command(&self, command: LaneCommand) {
        self.cmd.send(command).expect("the lane's channel is open");
    }

    /// Sends request 1 to the sleeping lane and returns its cancel flag.
    fn send_request(&self) -> Arc<AtomicBool> {
        self.command(LaneCommand::Send(LaneRequest {
            lane_request_id: 1,
            items: Vec::new(),
        }));
        assert_eq!(self.asleep(), Some(HEARTBEAT_INTERVAL), "busy");
        self.submitted
            .try_recv()
            .expect("the request was submitted")
    }

    fn finish_request(&self) {
        let done = BatchDone {
            request_id: 1,
            cancelled: true,
        };
        self.events
            .send((StreamEvent::BatchDone(done), None))
            .expect("the lane holds its pipeline");
    }

    fn result(&self) -> Result<bool, String> {
        self.ended.recv_timeout(WAIT).expect("the lane ends")
    }
}

/// An idle lane sleeps without a timer after one look; a request, its cancel, a
/// heartbeat deadline and the pipeline's answer are each acted on by a sleeping lane. Fails
/// when the command sender or the pipeline does not raise the wake (the next sleep is never
/// reported), when an idle sleep has a limit, or when a busy one has none.
#[test]
fn the_own_lane_sleeps_until_an_event_and_every_event_wakes_it() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None, "idle: no timer");
    assert_eq!(*lock(&rig.looks), [Duration::ZERO]);

    let flag = rig.send_request();

    rig.command(LaneCommand::Cancel(1));
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    assert!(flag.load(Ordering::Relaxed), "the Cancel raised the flag");
    rig.raised.try_recv().expect("the pipeline was woken");

    rig.total.store(5, Ordering::Relaxed);
    rig.wake.raise();
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    let events = rig.sink.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].contains("samples_done: 5"), "{events:?}");

    rig.finish_request();
    assert_eq!(rig.asleep(), None, "idle again");
    let events = rig.sink.events();
    assert!(events[1].contains("BatchDone"), "{events:?}");
    assert!(
        lock(&rig.looks).iter().all(Duration::is_zero),
        "the lane never waits on its pipeline alone"
    );

    rig.command(LaneCommand::Stop);
    assert_eq!(rig.result(), Ok(true));
}

/// Rows that grew are reported while the samples stand still, and only when they grew.
#[test]
fn the_own_lane_reports_rows_that_grew_inside_a_picture() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None);
    let _flag = rig.send_request();

    rig.rows.store(7, Ordering::Relaxed);
    rig.wake.raise();
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    let events = rig.sink.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].contains("samples_done: 0"), "{events:?}");
    assert!(events[0].contains("rows_done: 7"), "{events:?}");

    rig.wake.raise();
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    assert_eq!(rig.sink.events().len(), 1, "nothing grew");

    rig.total.store(5, Ordering::Relaxed);
    rig.wake.raise();
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    let events = rig.sink.events();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events[1].contains("samples_done: 5"), "{events:?}");
    assert!(events[1].contains("rows_done: 7"), "{events:?}");

    rig.command(LaneCommand::Stop);
    assert_eq!(rig.result(), Ok(false));
}

/// A command that arrives after the lane emptied its commands and before it sleeps is
/// run without any sleep. Fails when the lane reads the wake's generation after its looks.
#[test]
fn a_command_that_arrives_between_the_looks_and_the_sleep_is_not_slept_through() {
    let rig = Rig::start(true);
    assert_eq!(rig.result(), Ok(true));
    assert!(rig.sleeps.try_recv().is_err(), "the lane never slept");
}

/// During a `Release` the lane sleeps at most a heartbeat at a time, and the last
/// `BATCH_DONE` ends it. Fails when the wind-down polls or the answer does not wake it.
#[test]
fn a_releasing_lane_is_woken_by_the_answer_it_waits_for() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None);
    let flag = rig.send_request();
    rig.command(LaneCommand::Release);
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    assert!(flag.load(Ordering::Relaxed));
    rig.finish_request();
    assert_eq!(rig.result(), Ok(true), "joinable");
}

/// A `Stop` during a `Release` ends the lane at once. Fails when the wind-down does not
/// read its commands (the lane waits out its cancel bound, here an hour).
#[test]
fn a_stop_ends_a_releasing_lane_at_once() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None);
    let _flag = rig.send_request();
    rig.command(LaneCommand::Release);
    assert_eq!(rig.asleep(), Some(HEARTBEAT_INTERVAL));
    rig.command(LaneCommand::Stop);
    assert_eq!(rig.result(), Ok(false), "a request is still outstanding");
}

/// A pipeline that ends wakes an idle lane, which reports it. Fails when the drop of
/// the pipeline's last sender does not raise the wake.
#[test]
fn an_idle_lane_learns_that_its_pipeline_ended() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None);
    let Rig {
        events,
        ended,
        cmd: _cmd,
        ..
    } = rig;
    drop(events);
    let why = ended
        .recv_timeout(WAIT)
        .expect("the lane ends")
        .expect_err("a broken pipeline is an error");
    assert!(why.contains("pipeline ended"), "{why}");
}

/// The real pipeline raises the wake for what its tracer thread sends (the item's
/// progress) and for what its encoder sends (the picture and the batch's end). Fails when
/// either sender is a plain one.
#[test]
fn every_event_of_the_real_pipeline_raises_the_wake() {
    let wake = Arc::new(Wake::default());
    let mut pipeline = Pipeline::start_waking(cpu_env(), &BatchSetup::default(), 4, &wake);
    pipeline.submit(QueuedBatch {
        request: BatchRenderRequest {
            request_id: 5,
            reply: BatchReply::FinalPng,
            items: vec![BatchItem {
                item_id: 4,
                scene: tiny_scene(),
                first_sample: 0,
                samples: 2,
                width: 4,
                height: 4,
            }],
        },
        cancel: Arc::new(AtomicBool::new(false)),
    });
    let sleep_for_a_raise = |seen: u64| {
        wake.wait(seen, Some(WAIT));
        assert_ne!(wake.generation(), seen, "no raise for a pipeline event");
    };
    let mut answers = Vec::new();
    while answers.len() < 3 {
        let seen = wake.generation();
        match pipeline.recv_timeout(Duration::ZERO) {
            Ok((event, _)) => answers.push(event),
            Err(mpsc::RecvTimeoutError::Timeout) => sleep_for_a_raise(seen),
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the pipeline ended"),
        }
    }
    assert!(matches!(answers[0], StreamEvent::BatchItemProgress(_)));
    assert!(matches!(answers[1], StreamEvent::BatchItemDone(_)));
    assert!(matches!(answers[2], StreamEvent::BatchDone(_)));
    // Every sender is still alive, so each raise is one of the three events.
    while wake.generation() < 3 {
        sleep_for_a_raise(wake.generation());
    }
    Box::new(pipeline).shutdown(true);
    assert!(wake.generation() > 3, "the senders that are gone raised it");
}

/// Runs an idle own lane that was sent `command` first; returns what it reported.
fn report_after(command: LaneCommand) -> Vec<String> {
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn LaneSink> = Arc::<Recorder>::clone(&recorder);
    let PendingLane { spec, body, .. } = prepare_own(
        &cpu_env(),
        &Arc::new(BatchSetup::default()),
        1_000_000,
        sink,
    );
    spec.cmd.send(command).expect("the lane's channel is open");
    let (done, ended) = mpsc::channel();
    spawn_named("own-lane-test", move || {
        body();
        let _ = done.send(());
    })
    .expect("the system starts the test thread");
    ended
        .recv_timeout(WAIT)
        .expect("an idle own lane ends at its command");
    drop(spec);
    recorder.events()
}

/// An idle own lane ends at `Release` and at `Stop`, reporting `Released` once.
#[test]
fn an_idle_own_lane_ends_at_a_release_and_at_a_stop() {
    assert_eq!(report_after(LaneCommand::Release), ["Released"]);
    assert_eq!(report_after(LaneCommand::Stop), ["Released"]);
}

/// A `Stop` ends a busy own lane at once: the request's cancel flag is raised and the
/// lane does not wait for the `BATCH_DONE` that the idle pipeline never sends (it would wait
/// the whole cancel bound, here an hour).
///
/// Fails when `Stop` is handled like `Release`.
#[test]
fn a_stop_does_not_wait_for_the_cancel_answers_of_a_busy_own_lane() {
    let rig = Rig::start(false);
    assert_eq!(rig.asleep(), None);
    let flag = rig.send_request();
    rig.command(LaneCommand::Stop);
    assert_eq!(
        rig.result(),
        Ok(false),
        "not joinable: a request is still outstanding"
    );
    assert!(flag.load(Ordering::Relaxed), "the request was cancelled");
}

/// A pipeline that records, at each `flags_raised`, what the lane's watched request flag
/// held (a blocked submit sleeps until that call, so the flag must already be up), and at
/// its one look sends the lane the command that ends the run.
struct Watcher {
    flag: Arc<AtomicBool>,
    raised: Arc<Mutex<Vec<bool>>>,
    calls_at_look: Arc<Mutex<Vec<usize>>>,
    ending: fn() -> LaneCommand,
    end: WakingSender<LaneCommand>,
}

impl BatchPipeline for Watcher {
    fn submit(&mut self, _batch: QueuedBatch) {}

    fn cancel(&mut self, _request_id: u32) {}

    fn flags_raised(&self) {
        lock(&self.raised).push(self.flag.load(Ordering::Relaxed));
    }

    fn recv_timeout(&self, _wait: Duration) -> Result<Outgoing, mpsc::RecvTimeoutError> {
        let calls = lock(&self.raised).len();
        lock(&self.calls_at_look).push(calls);
        let _ = self.end.send((self.ending)());
        Err(mpsc::RecvTimeoutError::Timeout)
    }

    fn try_recv(&self) -> Option<Outgoing> {
        None
    }

    fn heartbeat_total(&self) -> u32 {
        0
    }

    fn status_total(&self) -> u32 {
        0
    }

    fn shutdown(self: Box<Self>, _join: bool) {}
}

/// Runs a busy own lane (request 1 outstanding) on a [`Watcher`] that was first sent
/// `first`; returns the flag as each `flags_raised` found it and the number of calls made
/// by the time the pipeline was looked at once.
fn raised_calls(first: Option<LaneCommand>, ending: fn() -> LaneCommand) -> (Vec<bool>, usize) {
    let flag = Arc::new(AtomicBool::new(false));
    let raised = Arc::new(Mutex::new(Vec::new()));
    let calls_at_look = Arc::new(Mutex::new(Vec::new()));
    let wake = Arc::new(Wake::default());
    let (cmd, commands) = mpsc::channel();
    let cmd = WakingSender::waking(cmd, Arc::clone(&wake));
    if let Some(command) = first {
        cmd.send(command).expect("the lane's channel is open");
    }
    let mut lane = OwnLane {
        pipeline: Box::new(Watcher {
            flag: Arc::clone(&flag),
            raised: Arc::clone(&raised),
            calls_at_look: Arc::clone(&calls_at_look),
            ending,
            end: cmd.clone(),
        }),
        key: LaneKey::Own,
        sink: Arc::new(Recorder::default()),
        commands,
        flags: BTreeMap::from([(1, flag)]),
        last_request_id: 1,
        last_total: 0,
        last_rows: 0,
        cancel_bound: Duration::ZERO,
        wake,
    };
    let _ = lane.serve();
    drop(cmd);
    let at_look = lock(&calls_at_look).clone();
    assert_eq!(at_look.len(), 1, "the lane looked at its pipeline once");
    let raised = lock(&raised).clone();
    (raised, at_look[0])
}

/// The own lane wakes its pipeline after every raise of a cancel
/// flag, and only then. A `Cancel` of an outstanding request, a `Stop` (`stop_now`) and a
/// `Release` (`wind_down`) each call `flags_raised` once with the flag already up; a
/// `Cancel` of an unknown request raises nothing and calls nothing.
///
/// Fails when any of the three `flags_raised` calls in the lane is removed.
#[test]
fn the_own_lane_wakes_its_pipeline_after_each_raise_of_a_cancel_flag() {
    let endings: [fn() -> LaneCommand; 2] = [|| LaneCommand::Stop, || LaneCommand::Release];
    for ending in endings {
        let (raised, at_look) = raised_calls(Some(LaneCommand::Cancel(1)), ending);
        assert_eq!(at_look, 1, "the Cancel woke the pipeline before the look");
        assert_eq!(
            raised,
            [true, true],
            "the Cancel and the ending, flag up each time"
        );

        let (raised, at_look) = raised_calls(None, ending);
        assert_eq!(at_look, 0);
        assert_eq!(raised, [true], "the ending alone");

        let (raised, at_look) = raised_calls(Some(LaneCommand::Cancel(9)), ending);
        assert_eq!(at_look, 0, "a Cancel of an unknown request raised no flag");
        assert_eq!(raised, [true]);
    }
}
