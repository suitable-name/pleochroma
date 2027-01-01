//! A job's memory reservations go back after the memory they pay for, never before: the
//! lanes before their frame reservations, the parked allowance with the merger that parks in
//! it, the job's own buffers with the emitter. At 1 x 1 a lane is charged 48 bytes, the job
//! 48 and each parked frame 12 (one more than the lanes). Every figure is a literal.

use super::{
    Coordinator, JobConfig, LaneKey, OwnLaneSetup, WorkerIdentity,
    acquire::{LaneSet, TakenLane, job_lanes},
    limits::{LaneFrames, MemoryBudget},
    plan::{JobPlan, WorkerPick},
    producer::{Job, PoolEnd, RunState, reserve_lane_frames, run, run_merger, run_pool},
    served::LanesRun,
    stream_tests::{Wire, events},
};
use crate::{
    stream_emit::{Output, StreamSpec, TimeoutRead, TimeoutWrite, run_stream_with},
    test_support::scene,
};
use glam::Vec3;
use pleochroma_dispatch::{
    CancelToken, ChunkPolicy, ChunkResult, PoolConfig, PoolStatus, SampleRange, WorkerLane,
};
use pleochroma_net::{
    SceneState,
    messages::{
        PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
    },
};
use std::{
    io::{Read, Write},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// How the chunk at the merge frontier ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Complete,
    Cancelled,
    Failed,
}

/// The budget's bytes in use, as the lanes of a run saw them.
#[derive(Debug, Default)]
struct Seen {
    at_render: Vec<u64>,
    /// At each chunk accepted past sample 0.
    while_parked: Vec<u64>,
    at_lane_drop: Vec<u64>,
}

struct Probe {
    coordinator: Arc<Coordinator>,
    ending: Ending,
    /// The frontier chunk ends only once a later chunk was parked behind it.
    waits_for_a_park: bool,
    seen: Mutex<Seen>,
    changed: Condvar,
}

impl Probe {
    fn in_use(&self) -> u64 {
        self.coordinator.budget().in_use()
    }
}

struct ProbeLane {
    probe: Arc<Probe>,
    broke: AtomicBool,
}

impl WorkerLane for ProbeLane {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn fatal(&self) -> Option<String> {
        self.broke
            .swap(false, Ordering::SeqCst)
            .then(|| "broken for good".to_string())
    }

    fn render_chunk(
        &self,
        _scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        let in_use = self.probe.in_use();
        let mut seen = crate::blocks::lock::lock(&self.probe.seen);
        seen.at_render.push(in_use);
        let frontier = range.first_sample() == 0;
        while frontier && self.probe.waits_for_a_park && seen.while_parked.is_empty() {
            seen = crate::blocks::lock::wait(&self.probe.changed, seen);
        }
        drop(seen);
        match self.probe.ending {
            Ending::Cancelled if frontier => {
                cancel.cancel();
                ChunkResult::failed("cancelled".to_string())
            }
            Ending::Failed if frontier => {
                self.broke.store(true, Ordering::SeqCst);
                ChunkResult::failed("broken".to_string())
            }
            _ => ChunkResult::complete(vec![Vec3::ONE], range.samples(), None),
        }
    }

    fn chunk_merged(
        &self,
        range: SampleRange,
        _done: u32,
        _sum: &[Vec3],
        _lost: pleochroma_net::messages::LostLight,
    ) {
        if range.first_sample() > 0 {
            let in_use = self.probe.in_use();
            crate::blocks::lock::lock(&self.probe.seen)
                .while_parked
                .push(in_use);
            self.probe.changed.notify_all();
        }
    }
}

impl Drop for ProbeLane {
    fn drop(&mut self) {
        let in_use = self.probe.in_use();
        crate::blocks::lock::lock(&self.probe.seen)
            .at_lane_drop
            .push(in_use);
    }
}

/// A `1 x 1` job of four samples in chunks of one, on the own lane.
fn one_pixel_job() -> Job {
    let coordinator = Coordinator::new(None, Some(OwnLaneSetup::idle()), 0, 1 << 20);
    Job {
        coordinator: Arc::new(coordinator),
        viewer: Arc::from("laptop"),
        rates: Arc::default(),
        scene: scene(1, 1),
        range: SampleRange::new(0, 4).expect("a valid range"),
        intent: RequestIntent::Batch,
        plan: JobPlan {
            own: true,
            workers: WorkerPick::None,
            fifo: false,
            whole_image: false,
            pool: PoolConfig {
                policy: ChunkPolicy::fixed(1),
                ..JobConfig::default().batch
            },
        },
        asset: None,
        contribution: None,
        lanes_run: Arc::new(LanesRun::default()),
    }
}

fn request_of(job: &Job) -> RenderRequest {
    RenderRequest {
        intent: job.intent,
        request_id: 1,
        scene: job.scene.clone(),
        first_sample: 0,
        samples: 4,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 100,
            preview: None,
        },
    }
}

const fn spec_of(request: &RenderRequest) -> StreamSpec<'_> {
    StreamSpec {
        request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: true,
        final_encoder: None,
    }
}

/// What one run of [`run_pool`] left behind.
struct Ran {
    /// `None` for a complete run.
    stopped_short: Option<PoolStatus>,
    /// The samples of a complete run's merger.
    merged: u32,
    /// Bytes in use once `run_pool` returned, a complete run's merger still alive.
    after: u64,
    seen: Seen,
}

/// Runs probe lanes under `keys` through [`run_pool`].
fn run_probes(ending: Ending, whole_image: bool, keys: Vec<LaneKey>) -> Ran {
    let mut job = one_pixel_job();
    job.plan.whole_image = whole_image;
    let probe = Arc::new(Probe {
        coordinator: Arc::clone(&job.coordinator),
        ending,
        waits_for_a_park: keys.len() > 1,
        seen: Mutex::default(),
        changed: Condvar::new(),
    });
    let lanes: LaneSet = keys
        .into_iter()
        .map(|key| TakenLane {
            key,
            lane: Arc::new(ProbeLane {
                probe: Arc::clone(&probe),
                broke: AtomicBool::new(false),
            }) as Arc<dyn WorkerLane>,
            joined: None,
        })
        .collect();
    let request = request_of(&job);
    let (tell, told) = mpsc::channel();
    let (mut wire, _hang_up) = Wire::new(None);
    run_stream_with(&mut wire, &spec_of(&request), move |sink| {
        let sink = Arc::new(sink);
        let shared = job_lanes(&job);
        let stop = CancelToken::new();
        let state = RunState {
            shared: &shared,
            stop: &stop,
        };
        let (lanes, frames) = reserve_lane_frames(&job, lanes).expect("the lanes fit");
        let end = run_pool(
            &job,
            (lanes, frames),
            (&state, &sink),
            (job.range, job.range),
        );
        let after = job.coordinator.budget().in_use();
        let (stopped_short, merged) = match end {
            PoolEnd::Complete(merger) => (None, merger.into_parts().1),
            PoolEnd::Incomplete(status) => (Some(status), 0),
        };
        let _ = tell.send((stopped_short, merged, after));
    })
    .expect("the stream ends cleanly");
    let (stopped_short, merged, after) = told.try_recv().expect("the run ended");
    let seen = std::mem::take(&mut *crate::blocks::lock::lock(&probe.seen));
    Ran {
        stopped_short,
        merged,
        after,
        seen,
    }
}

/// Lanes and parked allowance of the two-lane runs: 2 x 48 + 3 x 12.
fn assert_charged_until_the_lanes_are_gone(seen: &Seen) {
    assert!(
        !seen.while_parked.is_empty(),
        "a chunk was parked: {seen:?}"
    );
    assert!(
        seen.while_parked.iter().all(|&held| held == 132),
        "{seen:?}"
    );
    assert_eq!(seen.at_lane_drop, [132, 132], "{seen:?}");
}

/// A cancelled run with parked chunks hands no merger out, and its
/// reservations go back after the lanes are gone. Fails when the lane frames are released
/// while the pool still holds the lanes.
#[test]
fn a_cancelled_run_with_parked_chunks_releases_after_its_frames() {
    let ran = run_probes(Ending::Cancelled, false, vec![LaneKey::Own, LaneKey::Own]);
    assert!(
        matches!(ran.stopped_short, Some(PoolStatus::Cancelled { .. })),
        "{:?}",
        ran.stopped_short
    );
    assert_charged_until_the_lanes_are_gone(&ran.seen);
    assert_eq!(ran.after, 0, "nothing of the run is left");
}

/// The same for a failed run.
#[test]
fn a_failed_run_with_parked_chunks_releases_after_its_frames() {
    let ran = run_probes(Ending::Failed, false, vec![LaneKey::Own, LaneKey::Own]);
    assert!(
        ran.stopped_short.as_ref().is_some_and(|status| !matches!(
            status,
            PoolStatus::Complete | PoolStatus::Cancelled { .. }
        )),
        "{:?}",
        ran.stopped_short
    );
    assert_charged_until_the_lanes_are_gone(&ran.seen);
    assert_eq!(ran.after, 0, "nothing of the run is left");
}

/// Control: a complete run hands its merger out with nothing parked in it, and the parked
/// allowance is free for a reclaim while the merger lives.
#[test]
fn a_complete_run_gives_its_allowance_back_and_keeps_its_picture() {
    let ran = run_probes(Ending::Complete, false, vec![LaneKey::Own, LaneKey::Own]);
    assert!(ran.stopped_short.is_none(), "{:?}", ran.stopped_short);
    assert_eq!((ran.merged, ran.after), (4, 0));
    assert_charged_until_the_lanes_are_gone(&ran.seen);
}

/// A whole-image job has no late-lane feed; its joined lane's frames (48,
/// with 2 x 12 of allowance) stay charged through the run. Fails when `LateLanes::for_job`
/// drops them before the pool starts.
#[test]
fn a_joined_lane_of_a_whole_image_job_stays_charged_while_it_renders() {
    let joined = LaneKey::Worker(WorkerIdentity::Id(7));
    let ran = run_probes(Ending::Complete, true, vec![joined]);
    assert_eq!(ran.seen.at_render, [72, 72, 72, 72]);
    assert_eq!(ran.seen.at_lane_drop, [72]);
    assert_eq!(ran.after, 0);
}

/// The parked allowance's reservation lives with the merger that parks in
/// it: with a frame parked, neither `settle` nor the end of every other holder gives it
/// back. With the frame folded (the control) `settle` does.
#[test]
fn the_allowance_stays_reserved_while_its_merger_holds_a_parked_frame() {
    let budget = MemoryBudget::new(1000);
    let merger_of = || {
        let LaneFrames { lanes, parked } =
            LaneFrames::charge(&budget, (1, 1), 1).expect("one lane fits");
        drop(lanes);
        run_merger(1, SampleRange::new(0, 4).expect("a valid range"), parked)
    };
    let (allowance, merger) = merger_of();
    merger.add(2, 2, vec![Vec3::ONE]).expect("the chunk parks");
    allowance.settle();
    drop(allowance);
    assert_eq!(budget.in_use(), 24, "the merger still holds the frame");
    drop(merger);
    assert_eq!(budget.in_use(), 0);

    let (allowance, merger) = merger_of();
    merger.add(2, 2, vec![Vec3::ONE]).expect("the chunk parks");
    merger
        .add(0, 2, vec![Vec3::ONE])
        .expect("the frontier chunk");
    allowance.settle();
    assert_eq!(budget.in_use(), 0, "nothing is parked");
    assert_eq!(merger.into_parts().1, 4);
}

/// A viewer connection that, when `DONE` is written, waits for the producer to have
/// returned and then reads the budget.
struct AfterProducer {
    wire: Wire,
    returned: mpsc::Receiver<()>,
    coordinator: Arc<Coordinator>,
    at_done: Option<u64>,
}

impl Read for AfterProducer {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.wire.read(buf)
    }
}

impl Write for AfterProducer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.wire.write(buf)?;
        let done = |event: &StreamEvent| matches!(event, StreamEvent::Done(_));
        if self.at_done.is_none() && events(&self.wire.written).iter().any(done) {
            self.returned.recv().expect("the producer returns");
            self.at_done = Some(self.coordinator.budget().in_use());
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.wire.flush()
    }
}

impl TimeoutRead for AfterProducer {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.wire.set_read_timeout(duration)
    }
}

impl TimeoutWrite for AfterProducer {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.wire.set_write_timeout(duration)
    }
}

/// The job's own frame buffers (48) are the emitter's too, and stay charged
/// after the producer returned, until the stream is over. Fails when the reservation is a
/// local of `producer::run`.
#[test]
fn the_jobs_own_buffers_stay_charged_until_the_stream_is_over() {
    let job = one_pixel_job();
    let coordinator = Arc::clone(&job.coordinator);
    let request = request_of(&job);
    let (tell, returned) = mpsc::channel();
    let mut wire = AfterProducer {
        wire: Wire::new(None).0,
        returned,
        coordinator: Arc::clone(&coordinator),
        at_done: None,
    };
    run_stream_with(&mut wire, &spec_of(&request), move |sink| {
        run(&job, sink);
        let _ = tell.send(());
    })
    .expect("the stream ends cleanly");
    assert_eq!(wire.at_done, Some(48));
    assert_eq!(coordinator.budget().in_use(), 0);
}
