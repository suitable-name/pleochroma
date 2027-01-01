//! Caller code and refused merges must neither wedge nor corrupt a run: a panicking
//! event sink or `lost`, a lane counted out too late, a merge that can never succeed.
//!
//! Orders between threads are made with events and condition variables, never with
//! sleeps; a wait that is never answered ends after [`WAIT`] and fails the assertions.

use super::{
    fake::{Failure, FakeLane, FnLane, Rendezvous, Signal, Values, scene, span},
    live::{NoLanes, assert_exact},
    *,
};
use crate::ChunkResult;
use epoch::Epoch;
use std::sync::{
    Condvar,
    atomic::{AtomicU32, Ordering},
};

/// The longest any test thread waits for another one.
const WAIT: Duration = Duration::from_secs(30);

/// Runs `test` against a bare [`Epoch`] over `[0, target)` whose roster holds `active`
/// lanes and whose registered lanes are `lanes`.
pub(super) fn with_epoch_of<R>(
    target: u32,
    config: &PoolConfig,
    lanes: Vec<Arc<LaneSlot>>,
    active: usize,
    events: &(dyn Fn(PoolEvent) + Sync),
    test: impl FnOnce(&Epoch<'_>) -> R,
) -> R {
    let scene = scene(1, 1);
    let merger = Merger::new(1, span(0, target));
    let cancel = CancelToken::new();
    let contained = Arc::new(epoch::Contained::new());
    let epoch = Epoch {
        scene: &scene,
        cursor: SampleCursor::new(0, target),
        merger: &merger,
        cancel: &cancel,
        events,
        config,
        target,
        pixels: 1,
        sched: epoch::Sched::new(),
        lanes: Mutex::new(lanes),
        roster: epoch::Roster::new(active, Arc::clone(&contained)),
        fatal: Mutex::new(None),
        contained,
    };
    test(&epoch)
}

/// Runs `test` against a bare [`Epoch`] over `[0, target)` without lanes.
fn with_epoch<R>(target: u32, test: impl FnOnce(&Epoch<'_>) -> R) -> R {
    let config = config(ChunkPolicy::fixed(4));
    with_epoch_of(target, &config, Vec::new(), 0, &|_: PoolEvent| {}, test)
}

fn is_progress(event: &PoolEvent) -> bool {
    matches!(event, PoolEvent::ChunkMerged { .. })
}

/// the sink panics on every progress event. The run completes, the sum equals the
/// reference and no sample is traced twice (the merged prefix is not handed back).
#[test]
fn a_panicking_sink_does_not_stop_the_run_or_retrace_merged_samples() {
    let lanes = [
        fake("a", Values::Integer, Duration::ZERO, Failure::Never),
        fake("b", Values::Integer, Duration::ZERO, Failure::Never),
    ];
    let mut pool = pool_of(config(ChunkPolicy::fixed(9)), &lanes);
    let range = span(2, 120);
    let outcome = run_pool(
        &mut pool,
        &scene(2, 2),
        range,
        &CancelToken::new(),
        &|event| {
            assert!(!is_progress(&event), "the sink panics on progress");
        },
    );
    assert_complete(&outcome, &lanes, range, 4);
}

/// the same in a fed run, where an escaped panic left the roster one lane too
/// long and the feeder polling forever. A watchdog turns a hang into a failure.
#[test]
fn a_fed_run_with_a_panicking_sink_returns() {
    let lanes = [fake("a", Values::Integer, Duration::ZERO, Failure::Never)];
    let mut pool = pool_of(config(ChunkPolicy::fixed(9)), &lanes);
    let range = span(0, 60);
    let merger = Merger::new(4, range);
    let cancel = CancelToken::new();
    let finished = Signal::new();
    let status = std::thread::scope(|scope| {
        scope.spawn(|| {
            if !finished.wait() {
                cancel.cancel();
            }
        });
        let status = pool.run_into_fed(
            &scene(2, 2),
            range,
            &merger,
            &cancel,
            &|event| assert!(!is_progress(&event), "the sink panics on progress"),
            Some(&NoLanes),
        );
        finished.raise();
        status
    });
    assert_eq!(status, Ok(PoolStatus::Complete));
    assert_eq!(merger.total(), 60);
}

/// A lane whose `lost` panics; it traces like the lane it wraps.
struct PanickingLost(Arc<FakeLane>);

impl WorkerLane for PanickingLost {
    fn name(&self) -> &'static str {
        "panicking lost"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        self.0.render_chunk(scene, range, cancel)
    }

    fn lost(&self) -> bool {
        panic!("lost panics");
    }
}

/// A lane that renders its first chunk only after `until` was raised.
struct HeldLane {
    inner: Arc<FakeLane>,
    until: Arc<Signal>,
    first: AtomicBool,
}

impl WorkerLane for HeldLane {
    fn name(&self) -> &'static str {
        "held"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        if self.first.swap(false, Ordering::Relaxed) {
            self.until.wait();
        }
        self.inner.render_chunk(scene, range, cancel)
    }
}

/// a lane whose `lost` panics counts as lost: it is removed and the other lane
/// finishes the run. The other lane renders only after the removal was announced, so
/// the removal cannot be skipped by a race.
#[test]
fn a_lane_whose_lost_panics_is_removed_and_the_run_completes_on_the_other() {
    let broken = fake("broken", Values::Integer, Duration::ZERO, Failure::Never);
    let steady = fake("steady", Values::Integer, Duration::ZERO, Failure::Never);
    let removed = Arc::new(Signal::new());
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(9)));
    pool.add_lane(
        Arc::new(PanickingLost(Arc::clone(&broken))),
        RateModel::new(1000.0),
    );
    pool.add_lane(
        Arc::new(HeldLane {
            inner: Arc::clone(&steady),
            until: Arc::clone(&removed),
            first: AtomicBool::new(true),
        }),
        RateModel::new(1000.0),
    );
    let events = Mutex::new(Vec::new());
    let range = span(0, 90);
    let outcome = run_pool(
        &mut pool,
        &scene(2, 2),
        range,
        &CancelToken::new(),
        &|event| {
            if matches!(event, PoolEvent::LaneRemoved { lane: 0, .. }) {
                removed.raise();
            }
            events.lock().unwrap().push(event);
        },
    );
    let events = events.into_inner().unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRemoved { lane: 0, .. }))
    );
    assert_eq!(broken.traced(), Vec::<u32>::new());
    assert_complete(&outcome, &[broken, steady], range, 4);
}

/// (The merge's own lock-free readers are tested in `merge`.) A lane that merges
/// the chunk itself, so the pool's own merge of the same range overlaps.
struct Remerging {
    merger: Arc<Merger>,
    calls: AtomicU32,
}

impl WorkerLane for Remerging {
    fn name(&self) -> &'static str {
        "remerging"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        _cancel: &CancelToken,
    ) -> ChunkResult {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let sum = vec![Vec3::ONE; scene.width as usize * scene.height as usize];
        self.merger
            .add(range.first_sample(), range.samples(), sum.clone())
            .expect("the lane's own merge is the first one");
        ChunkResult::complete(sum, range.samples(), None)
    }
}

/// an overlap is never transient. A discarded chunk would be hit again by the next attempt
/// until every lane had retired, so the run ends at the first one.
#[test]
fn an_overlapping_merge_ends_the_run_at_once_with_merge_failed() {
    let range = span(0, 40);
    let merger = Arc::new(Merger::new(4, range));
    let lane = Arc::new(Remerging {
        merger: Arc::clone(&merger),
        calls: AtomicU32::new(0),
    });
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(8)));
    pool.add_lane(
        Arc::clone(&lane) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let cancel = CancelToken::new();
    let status = pool
        .run_into_fed(&scene(2, 2), range, &merger, &cancel, &|_| {}, None)
        .expect("a fresh merger for this image");
    assert!(
        matches!(&status, PoolStatus::MergeFailed { error } if error.contains("overlaps")),
        "got {status:?}"
    );
    assert_eq!(
        lane.calls.load(Ordering::Relaxed),
        1,
        "nothing is traced again"
    );
    assert!(cancel.is_cancelled(), "the run was cancelled");
}

/// A lane that fails every chunk with a connection-closed error once released; before
/// that it holds its first chunk. It is `lost` from its first failure on, and counts
/// how often `lost` was asked after that.
struct DyingOnRelease {
    inner: Arc<FakeLane>,
    release: Arc<Signal>,
    progress: Arc<Progress>,
    first: AtomicBool,
    dead: AtomicBool,
}

/// What lane A's decisions looked like to the test: `lost` polls after its failure, and
/// whether it was removed.
struct Progress {
    state: Mutex<(u32, bool)>,
    changed: Condvar,
}

impl Progress {
    fn update(&self, change: impl FnOnce(&mut (u32, bool))) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }

    /// Waits until the lane was removed or asked twice whether it is lost (once for the
    /// failed chunk, once more at its next loop turn), at most [`WAIT`].
    fn wait_decided(&self) {
        let guard = self.state.lock().unwrap();
        drop(
            self.changed
                .wait_timeout_while(guard, WAIT, |&mut (polls, removed)| polls < 2 && !removed)
                .unwrap(),
        );
    }
}

impl WorkerLane for DyingOnRelease {
    fn name(&self) -> &'static str {
        "dying on release"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        if self.first.swap(false, Ordering::Relaxed) {
            self.release.wait();
            self.dead.store(true, Ordering::Relaxed);
            return ChunkResult::failed("connection closed".to_owned());
        }
        self.inner.render_chunk(scene, range, cancel)
    }

    fn lost(&self) -> bool {
        let dead = self.dead.load(Ordering::Relaxed);
        if dead {
            self.progress.update(|state| state.0 += 1);
        }
        dead
    }
}

/// lane B reaches the failure limit; at the moment its `LaneRetired` is announced,
/// lane A's chunk fails with its connection gone. A is then the last lane and must stay
/// (and finish the run through its retry schedule); counting B until after the
/// announcement would remove A and end the run with nobody left.
#[test]
fn a_lost_lane_is_not_removed_while_the_only_other_lane_is_retiring() {
    let broken = fake(
        "broken",
        Values::Integer,
        Duration::ZERO,
        Failure::Always { after: 0 },
    );
    let healthy = fake("healthy", Values::Integer, Duration::ZERO, Failure::Never);
    let release = Arc::new(Signal::new());
    let progress = Arc::new(Progress {
        state: Mutex::new((0, false)),
        changed: Condvar::new(),
    });
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(8)));
    pool.add_lane(
        Arc::clone(&broken) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(
        Arc::new(DyingOnRelease {
            inner: Arc::clone(&healthy),
            release: Arc::clone(&release),
            progress: Arc::clone(&progress),
            first: AtomicBool::new(true),
            dead: AtomicBool::new(false),
        }),
        RateModel::new(1000.0),
    );
    let events = Mutex::new(Vec::new());
    let range = span(0, 40);
    let outcome = run_pool(
        &mut pool,
        &scene(2, 2),
        range,
        &CancelToken::new(),
        &|event| {
            match &event {
                // Lane A's chunk fails now; the retiring lane's thread waits here until A
                // has decided whether it is removed.
                PoolEvent::LaneRetired { lane: 0, .. } => {
                    release.raise();
                    progress.wait_decided();
                }
                PoolEvent::LaneRemoved { lane: 1, .. } => progress.update(|state| state.1 = true),
                _ => {}
            }
            events.lock().unwrap().push(event);
        },
    );
    let events = events.into_inner().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRemoved { lane: 1, .. })),
        "the last lane is never removed"
    );
    assert_complete(&outcome, &[broken, healthy], range, 4);
}

/// a backoff too long for an `Instant` panicked while the pause was computed.
#[test]
fn a_pause_too_long_for_an_instant_waits_for_the_cancel_only() {
    with_epoch(10, |epoch| {
        std::thread::scope(|scope| {
            scope.spawn(|| epoch.cancel.cancel());
            assert!(!epoch.pause(Duration::MAX), "only the cancel ends it");
        });
    });
}

/// samples already merged never go back to the cursor when a claim is dropped.
#[test]
fn a_dropped_claim_returns_only_the_tail_after_its_merged_prefix() {
    with_epoch(10, |epoch| {
        let mut claim = epoch.claim(10).expect("work is left");
        assert_eq!(claim.range(), span(0, 10));
        claim.record_merged(4);
        drop(claim);
        assert_eq!(epoch.cursor.claim_any(100), Some(span(4, 6)));
    });
    with_epoch(10, |epoch| {
        drop(epoch.claim(10).expect("work is left"));
        assert_eq!(
            epoch.cursor.claim_any(100),
            Some(span(0, 10)),
            "an unmerged claim returns whole"
        );
    });
}

/// the pixel count of an image is checked, not wrapped. The function the run calls
/// refuses an overflow with the scene's own size, typed (`RunRefused::ImageTooLarge`), and
/// the refusal reads as the sentence a log shows.
#[test]
fn an_overflowing_pixel_count_is_a_typed_refusal_with_the_scenes_size() {
    let scene = scene(7, 9);
    assert_eq!(pixels_or_refusal(3, 4, &scene), Ok(12));
    assert_eq!(pixels_or_refusal(usize::MAX, 0, &scene), Ok(0));
    let refused = pixels_or_refusal(usize::MAX, 2, &scene);
    assert_eq!(
        refused,
        Err(RunRefused::ImageTooLarge {
            width: 7,
            height: 9
        })
    );
    assert_eq!(
        refused.unwrap_err().to_string(),
        "an image of 7 x 9 pixels is too large to address"
    );
    assert_eq!(pixel_count(&scene), Ok(63), "the run's own count");
}

/// a lane that became lost while it waited inside `Epoch::claim` gets no chunk.
/// The test holds the only chunk (so the lane has to wait for a claim), reports the lane
/// lost right after its first `lost` check, and hands the chunk back. The lane claims it,
/// finds itself lost and leaves, and its `render_chunk` is never called; the range is back
/// on the cursor.
#[test]
fn a_lane_that_became_lost_while_waiting_in_claim_gets_no_chunk() {
    let renders = Arc::new(AtomicU32::new(0));
    let dead = Arc::new(AtomicBool::new(false));
    let lane = {
        let renders = Arc::clone(&renders);
        let dead_at_check = Arc::clone(&dead);
        fake::FnLane::new("lost in claim", move |_, range, _| {
            renders.fetch_add(1, Ordering::Relaxed);
            ChunkResult::failed(format!("rendered {range:?}"))
        })
        // The first check passes and the lane is lost from then on.
        .with_lost(move || dead_at_check.swap(true, Ordering::Relaxed))
    };
    let slot = Arc::new(LaneSlot::new(Arc::new(lane), RateModel::new(1000.0)));
    let events = Mutex::new(Vec::new());
    let sink = |event: PoolEvent| events.lock().unwrap().push(event);
    let config = config(ChunkPolicy::fixed(10));
    // Two lanes on the roster: the other one stays, so this one may be removed.
    with_epoch_of(10, &config, vec![Arc::clone(&slot)], 2, &sink, |epoch| {
        let held = epoch.claim(10).expect("work is left");
        let exit = std::thread::scope(|scope| {
            let running = scope.spawn(|| lane_loop::run_lane(epoch, 0, &slot));
            drop(held);
            running.join().expect("the lane thread does not panic")
        });
        assert_eq!(exit, lane_loop::LaneExit::Left);
        assert_eq!(
            epoch.cursor.claim_any(100),
            Some(span(0, 10)),
            "handed back"
        );
    });
    assert_eq!(renders.load(Ordering::Relaxed), 0, "no chunk was rendered");
    assert!(dead.load(Ordering::Relaxed));
    let events = events.into_inner().unwrap();
    assert!(events.contains(&PoolEvent::LaneRemoved {
        lane: 0,
        chunks: 0,
        samples: 0
    }));
}

/// Guard in the signature: a second run on the same pool works after the first,
/// and lanes fed in during the first run are in the pool for the second.
#[test]
fn a_second_run_offers_the_fed_lane_again() {
    let join = super::live::LateJoin::new(3);
    let (first, joiner) = (&join.first, &join.late);
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), std::slice::from_ref(first));
    let range = span(0, 300);
    let (status, _, _) = super::live::run_fed_watching(&mut pool, range, &join.feed, &|event| {
        join.watch(event);
    });
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(pool.lane_count(), 2);
    assert!(
        !joiner.traced().is_empty(),
        "the fed lane took part in the first run"
    );

    // The second run offers both lanes again; each of them is started (and ends once).
    let second = span(1_000, 300);
    let (status, merger, events) = super::live::run_fed(&mut pool, second, &NoLanes);
    assert_eq!(status, PoolStatus::Complete);
    for lane in 0..2 {
        assert!(
            events.contains(&PoolEvent::LaneStarted { lane }),
            "the lane {lane} fed in during the first run was offered the second one"
        );
    }
    super::rules::assert_lifecycle(&events, 2);
    let all: Vec<u32> = first
        .traced()
        .into_iter()
        .chain(joiner.traced())
        .filter(|&sample| sample >= 1_000)
        .collect();
    assert_exact(merger, &all, second);
}

/// the `LaneFailed` text of a lane that panicked inside `render_chunk` carries the
/// panic message, not only that the lane failed. The lane retires after its
/// third failure; every one of them names the panic.
#[test]
fn the_failure_text_of_a_panicking_lane_contains_the_panic_message() {
    let lane = FnLane::new("exploding", |_, _, _| panic!("render exploded"));
    let mut pool = super::rules::pool_with(lane, config(ChunkPolicy::fixed(10)));
    let (outcome, events) =
        run_recording(&mut pool, &scene(2, 2), span(0, 30), &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::LanesExhausted { missing: 30 });
    let texts: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::LaneFailed { error, .. } => Some(error.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        ["lane panicked while rendering a chunk: render exploded"; 3]
    );
}

/// lane threads are named `dispatch-lane-<index>`. Both lanes meet inside their
/// first chunk, so each of them renders on its own thread and reports that thread's name.
#[test]
fn lane_threads_are_named_after_their_index() {
    let gate = Arc::new(Rendezvous::new(2));
    let names = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for label in ["a", "b"] {
        let (gate, names) = (Arc::clone(&gate), Arc::clone(&names));
        let first = AtomicBool::new(true);
        let lane = FnLane::new(label, move |_, range, _| {
            let thread = std::thread::current();
            names
                .lock()
                .unwrap()
                .push(thread.name().unwrap_or("<unnamed>").to_owned());
            if first.swap(false, Ordering::Relaxed) {
                assert!(gate.meet(), "the other lane never claimed its first chunk");
            }
            super::rules::good(range)
        });
        pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    }
    let range = span(0, 40);
    let (outcome, _) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    let mut names = names.lock().unwrap().clone();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, ["dispatch-lane-0", "dispatch-lane-1"]);
}

/// a lane whose thread the system refuses to start counts itself out of the roster
/// and is reported as failed (no pause, its own reason) and then retired, with an empty
/// share, in that order.
#[test]
fn a_lane_whose_thread_cannot_start_is_failed_and_retired() {
    let slot = Arc::new(LaneSlot::new(
        Arc::new(FnLane::new("refused", |_, _, _| {
            ChunkResult::failed("never rendered".to_owned())
        })),
        RateModel::new(1000.0),
    ));
    let events = Mutex::new(Vec::new());
    let sink = |event: PoolEvent| events.lock().unwrap().push(event);
    let config = config(ChunkPolicy::fixed(10));
    with_epoch_of(10, &config, vec![Arc::clone(&slot)], 1, &sink, |epoch| {
        feed::start_refused(epoch, 0, &slot, &std::io::Error::other("no threads"));
    });
    assert!(slot.has_left(), "the lane counted itself out");
    assert_eq!(
        events.into_inner().unwrap(),
        [
            PoolEvent::LaneFailed {
                lane: 0,
                error: "the lane's thread could not be started: no threads".to_owned(),
                returned: SampleRange::clamped(0, 0),
                consecutive_failures: 1,
                pause: None,
            },
            PoolEvent::LaneRetired {
                lane: 0,
                consecutive_failures: 1,
                chunks: 0,
                samples: 0,
            },
        ]
    );
}

/// a refused spawn counts the lane out of the roster: with the only active lane
/// the roster closes and the run's signal is raised (a fed run then ends); with two active
/// lanes the other one keeps it open. Without the `leave` in `start_refused` a fed run
/// would wait for a lane that is gone.
#[test]
fn a_refused_spawn_counts_the_lane_out_of_the_roster() {
    let make = || {
        Arc::new(LaneSlot::new(
            Arc::new(FnLane::new("refused", |_, _, _| {
                ChunkResult::failed("never rendered".to_owned())
            })),
            RateModel::new(1000.0),
        ))
    };
    let config = config(ChunkPolicy::fixed(10));
    for (active, closed) in [(1, true), (2, false)] {
        let slot = make();
        with_epoch_of(
            10,
            &config,
            vec![Arc::clone(&slot)],
            active,
            &|_: PoolEvent| {},
            |epoch| {
                feed::start_refused(epoch, 0, &slot, &std::io::Error::other("no threads"));
                assert_eq!(epoch.roster.is_closed(), closed, "{active} active lanes");
                assert_eq!(
                    epoch.roster.over().is_over(),
                    closed,
                    "{active} active lanes"
                );
            },
        );
    }
}

/// the `Debug` output of a pool shows how many lanes it holds and their names,
/// not the opaque lane handles.
#[test]
fn the_debug_output_of_a_pool_shows_the_lane_count_and_names() {
    let lanes = [
        fake("amber", Values::Integer, Duration::ZERO, Failure::Never),
        fake("birch", Values::Integer, Duration::ZERO, Failure::Never),
    ];
    let pool = pool_of(config(ChunkPolicy::fixed(10)), &lanes);
    let text = format!("{pool:?}");
    assert!(text.contains("lane_count: 2"), "{text}");
    assert!(text.contains("\"amber\""), "{text}");
    assert!(text.contains("\"birch\""), "{text}");
}
