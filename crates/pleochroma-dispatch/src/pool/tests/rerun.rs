//! A pool is run again after a run in which a lane retired: the retirement is that
//! run's own, so the lane takes part in the next run and counts in its share sizing.
//!
//! Orders between threads are made with signals; a wait that is never answered ends after
//! the signal's own timeout and fails the assertions.

use super::{
    fake::{FnLane, Signal, scene, span},
    *,
};
use crate::ChunkResult;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Both runs use one pixel. Report the calibrated rate so the first run's synchronization
/// and the speed of the fake renderer cannot change the second run's share.
fn measured(range: SampleRange) -> ChunkResult {
    ChunkResult::complete(
        chunk_sum(Values::Integer, 1, range, range.samples()),
        range.samples(),
        Some(100.0),
    )
}

/// The steady lane waits for the retirement signal before completing the first run.
fn run_until_retirement(pool: &mut LanePool, retired: &Signal) {
    let events = Mutex::new(Vec::new());
    let first = run_pool(
        pool,
        &scene(1, 1),
        span(0, 300),
        &CancelToken::new(),
        &|event| {
            if matches!(event, PoolEvent::LaneRetired { lane: 0, .. }) {
                retired.raise();
            }
            events.lock().unwrap().push(event);
        },
    );
    assert_eq!(first.status, PoolStatus::Complete);
    assert_eq!(first.count, 300);
    assert_eq!(first.sum, reference(1, &(0..300).collect::<Vec<_>>()));
    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { lane: 0, .. })),
        "lane 0 retired in run 1"
    );
}

/// The first run retires lane 0 (three failed chunks in a row). The second run, over 40
/// samples, must size lane 1's first chunk as the share of two lanes of the same rate: 20.
/// A pool that kept lane 0 retired (or out of its share) would hand lane 1 all 40. Lane 0
/// does not look at the cursor before lane 1 holds its first chunk of the second run (its
/// `lost` check, the first thing a lane's loop does, waits for that), so lane 1 is the
/// first to claim and sees all 40 samples unclaimed.
#[test]
fn a_lane_retired_in_one_run_takes_part_in_the_next_run() {
    let retired = Arc::new(Signal::new());
    let claimed = Arc::new(Signal::new());
    let second_run = Arc::new(AtomicBool::new(false));
    let failed_chunks = AtomicU32::new(0);
    let first_look = AtomicBool::new(true);
    let (waits_for, in_second) = (Arc::clone(&claimed), Arc::clone(&second_run));
    let flaky = FnLane::new("flaky", move |_, range, _| {
        if failed_chunks.fetch_add(1, Ordering::SeqCst) < 3 {
            ChunkResult::failed("down".to_owned())
        } else {
            measured(range)
        }
    })
    .with_lost(move || {
        if in_second.load(Ordering::SeqCst) && first_look.swap(false, Ordering::SeqCst) {
            assert!(waits_for.wait(), "the other lane never claimed in run 2");
        }
        false
    });
    let sizes = Arc::new(Mutex::new(Vec::<u32>::new()));
    let first_chunk = AtomicBool::new(true);
    let (holds_until, announces, recorded, in_second) = (
        Arc::clone(&retired),
        Arc::clone(&claimed),
        Arc::clone(&sizes),
        Arc::clone(&second_run),
    );
    let steady = FnLane::new("steady", move |_, range, _| {
        if in_second.load(Ordering::SeqCst) {
            let mut seen = recorded.lock().unwrap();
            seen.push(range.samples());
            if seen.len() == 1 {
                announces.raise();
            }
        } else if first_chunk.swap(false, Ordering::SeqCst) {
            assert!(holds_until.wait(), "lane 0 never retired in run 1");
        }
        measured(range)
    });
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    };
    let mut pool = LanePool::new(config(policy));
    for lane in [flaky, steady] {
        pool.add_lane(Arc::new(lane), RateModel::calibrated(100.0));
    }

    run_until_retirement(&mut pool, &retired);

    second_run.store(true, Ordering::SeqCst);
    let events = Mutex::new(Vec::new());
    let second = run_pool(
        &mut pool,
        &scene(1, 1),
        span(1000, 40),
        &CancelToken::new(),
        &|event| {
            events.lock().unwrap().push(event);
        },
    );
    assert_eq!(second.status, PoolStatus::Complete);
    assert_eq!(second.count, 40);
    assert_eq!(second.sum, reference(1, &(1000..1040).collect::<Vec<_>>()));
    assert!(
        events
            .lock()
            .unwrap()
            .contains(&PoolEvent::LaneStarted { lane: 0 }),
        "lane 0 takes part in run 2"
    );
    assert_eq!(sizes.lock().unwrap().first(), Some(&20));
}
