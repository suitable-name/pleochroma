//! Tail sizing at pool level: the size of the first chunk of each lane of a run when the
//! lanes' rates are known, across two runs of one pool.
//!
//! A lane that holds its first chunk of the run until every lane holds one makes each of
//! them take part whatever its speed, so the sizes depend on the lanes' claim order only
//! through what is left when each of them claims.

use super::{
    fake::{Rendezvous, scene, span},
    *,
};
use std::sync::PoisonError;

/// A policy that sizes a chunk to `target` seconds of the lane's rate.
const fn seconds(target: Duration) -> ChunkPolicy {
    ChunkPolicy {
        target,
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    }
}

/// A lane that traces instantly, reports a fixed rate and records the length of every chunk
/// it is handed. Unlike `SizeRecorder` it can hold the first chunk of every run
/// (`arm`), so the same lanes can be run again with the same meeting.
struct Held {
    rate: f64,
    sizes: Mutex<Vec<u32>>,
    /// Met at inside the first chunk of the armed run; taken by that chunk.
    gate: Mutex<Option<Arc<Rendezvous>>>,
}

impl Held {
    fn new(rate: f64) -> Arc<Self> {
        Arc::new(Self {
            rate,
            sizes: Mutex::new(Vec::new()),
            gate: Mutex::new(None),
        })
    }

    fn arm(&self, gate: &Arc<Rendezvous>) {
        *self.gate.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(gate));
    }

    fn sizes(&self) -> Vec<u32> {
        self.sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl WorkerLane for Held {
    fn name(&self) -> &'static str {
        "held"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        _cancel: &CancelToken,
    ) -> ChunkResult {
        self.sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(range.samples());
        let gate = self
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(gate) = gate {
            assert!(gate.meet(), "the other lane never claimed its first chunk");
        }
        let pixels = scene.width as usize * scene.height as usize;
        ChunkResult::complete(vec![Vec3::ZERO; pixels], range.samples(), Some(self.rate))
    }
}

/// A pool of `lanes`, each calibrated at its own rate.
fn pool_at(policy: ChunkPolicy, lanes: &[Arc<Held>]) -> LanePool {
    let mut pool = LanePool::new(config(policy));
    for lane in lanes {
        pool.add_lane(
            Arc::clone(lane) as Arc<dyn WorkerLane>,
            RateModel::calibrated(lane.rate),
        );
    }
    pool
}

/// Runs `pool` once over `range` with every lane holding its first chunk of the run until
/// all of them hold one; the length of each lane's first chunk of this run, in lane order,
/// the samples all lanes traced in this run, and the status.
fn run_meeting(
    pool: &mut LanePool,
    lanes: &[Arc<Held>],
    range: SampleRange,
) -> (Vec<u32>, u32, PoolStatus) {
    let gate = Arc::new(Rendezvous::new(lanes.len()));
    let before: Vec<usize> = lanes.iter().map(|lane| lane.sizes().len()).collect();
    for lane in lanes {
        lane.arm(&gate);
    }
    let outcome = run_pool(pool, &scene(1, 1), range, &CancelToken::new(), &|_| {});
    let mut firsts = Vec::new();
    let mut traced = 0;
    for (lane, skip) in lanes.iter().zip(before) {
        let sizes = lane.sizes();
        firsts.push(sizes[skip]);
        traced += sizes[skip..].iter().sum::<u32>();
    }
    (firsts, traced, outcome.status)
}

/// the left flag of every lane is cleared at the start of a run. Two equal lanes
/// split a 240-sample run into 100 (the target chunk; the share is 120) and 70 (the share
/// of the 140 left). A pool whose flags stayed set by the first run counts no rate for any
/// lane in the second one: the share term disappears and both lanes would get 100.
///
/// The lanes size and claim under one scheduler lock (`Epoch::claim_sized`),
/// so the second lane to claim always sees what the first took (before, both could size their
/// chunks first and claim 100 and 100).
#[test]
fn the_left_flag_is_cleared_at_the_start_of_every_run() {
    let lanes = [Held::new(100.0), Held::new(100.0)];
    let mut pool = pool_at(seconds(Duration::from_secs(1)), &lanes);
    for run in 0..2 {
        let (mut firsts, traced, status) = run_meeting(&mut pool, &lanes, span(run * 1000, 240));
        assert_eq!(status, PoolStatus::Complete, "run {run}");
        assert_eq!(traced, 240, "run {run}");
        firsts.sort_unstable();
        assert_eq!(firsts, [70, 100], "the first chunks of run {run}");
    }
}
