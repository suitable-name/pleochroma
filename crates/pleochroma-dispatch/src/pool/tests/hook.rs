//! The merge-time hook: [`WorkerLane::chunk_merged`].

use super::{
    fake::{Failure, FakeLane, Values, chunk_sum, scene, span},
    *,
};
use crate::ChunkResult;
use pleochroma_net::messages::LostLight;

/// What one call of the hook saw: the chunk's claimed range, its `done` and its buffer.
type Lent = (SampleRange, u32, Vec<Vec3>);

/// A lane that traces like a [`FakeLane`] and records what the pool lends it at merge
/// time; optionally panics in the hook.
struct Lending {
    inner: FakeLane,
    lent: Mutex<Vec<Lent>>,
    panics: bool,
}

impl Lending {
    fn new(name: &str, panics: bool) -> Arc<Self> {
        Arc::new(Self {
            inner: FakeLane::new(name, Values::Integer, Duration::ZERO, Failure::Never),
            lent: Mutex::new(Vec::new()),
            panics,
        })
    }

    fn lent(&self) -> Vec<Lent> {
        self.lent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl WorkerLane for Lending {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        self.inner.render_chunk(scene, range, cancel)
    }

    fn chunk_merged(&self, range: SampleRange, done: u32, sum: &[Vec3], _lost: LostLight) {
        self.lent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((range, done, sum.to_vec()));
        assert!(!self.panics, "the merge hook panics");
    }
}

fn pool_with(lanes: &[Arc<Lending>]) -> LanePool {
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for lane in lanes {
        pool.add_lane(
            Arc::clone(lane) as Arc<dyn WorkerLane>,
            RateModel::new(1000.0),
        );
    }
    pool
}

/// across all lanes the pool lends every merged chunk exactly once, with the sum the
/// lane traced for it (what the viewer's emitter takes from it), and
/// the lent chunks are exactly the `ChunkMerged` events.
#[test]
fn every_merged_chunk_is_lent_once_with_its_own_sum() {
    let lanes = [Lending::new("a", false), Lending::new("b", false)];
    let mut pool = pool_with(&lanes);
    let range = span(3, 100);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    let mut lent: Vec<Lent> = lanes.iter().flat_map(|lane| lane.lent()).collect();
    lent.sort_by_key(|(range, ..)| range.first_sample());
    let mut merged: Vec<(u32, u32)> = events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::ChunkMerged { range, done, .. } => Some((range.first_sample(), *done)),
            _ => None,
        })
        .collect();
    merged.sort_unstable();
    let seen: Vec<(u32, u32)> = lent
        .iter()
        .map(|(range, done, _)| (range.first_sample(), *done))
        .collect();
    assert_eq!(
        seen, merged,
        "one call per merged chunk, none for anything else"
    );
    let mut next = range.first_sample();
    for (chunk, done, sum) in &lent {
        assert_eq!(chunk.first_sample(), next, "the chunks tile the range once");
        assert_eq!(*sum, chunk_sum(Values::Integer, 4, *chunk, *done));
        next += done;
    }
    assert_eq!(next, range.end());
    let counted: u32 = lent.iter().map(|(_, done, _)| done).sum();
    assert_eq!(counted, outcome.count);
}

/// A lane whose first chunk stops after 4 samples, whose second result is refused (it claims
/// more samples than asked) and whose later chunks are whole, each saying what it lost.
struct Lossy {
    calls: std::sync::atomic::AtomicU32,
    told: Mutex<Vec<(u32, LostLight)>>,
}

impl WorkerLane for Lossy {
    fn name(&self) -> &'static str {
        "lossy"
    }

    fn render_chunk(&self, _: &SceneState, range: SampleRange, _: &CancelToken) -> ChunkResult {
        let lost = |solves, pixels| LostLight { solves, pixels };
        let sum = |done| chunk_sum(Values::Integer, 4, range, done);
        match self
            .calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        {
            0 => ChunkResult::partial(sum(4), 4, "dropped".to_owned()).with_lost(lost(3, 2)),
            1 => ChunkResult::complete(sum(range.samples()), range.samples() + 1, None)
                .with_lost(lost(100, 4)),
            _ => ChunkResult::complete(sum(range.samples()), range.samples(), None)
                .with_lost(lost(1, 1)),
        }
    }

    fn chunk_merged(&self, _: SampleRange, done: u32, _: &[Vec3], lost: LostLight) {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((done, lost));
    }
}

/// The losses of a chunk are told with its merge and only then. Fails when a refused
/// result's losses are told, or a requeued tail is counted with the chunk it came from.
#[test]
fn only_merged_samples_tell_their_losses_and_a_requeued_tail_counts_once() {
    let lane = Arc::new(Lossy {
        calls: std::sync::atomic::AtomicU32::new(0),
        told: Mutex::new(Vec::new()),
    });
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&lane) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let (outcome, _) = run_recording(&mut pool, &scene(2, 2), span(0, 20), &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    let told = lane
        .told
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(told.iter().map(|(done, _)| done).sum::<u32>(), 20);
    assert_eq!(
        told[0],
        (
            4,
            LostLight {
                solves: 3,
                pixels: 2
            }
        ),
        "the short chunk tells what its 4 samples lost"
    );
    assert!(
        told[1..].iter().all(|(_, lost)| *lost
            == LostLight {
                solves: 1,
                pixels: 1
            }),
        "the refused result tells nothing: {told:?}"
    );
}

/// A panic in the hook is contained like a panic of the event sink: the run goes on and
/// the merger still holds every chunk.
#[test]
fn a_panic_in_the_merge_hook_does_not_stop_the_run_or_lose_a_chunk() {
    let lanes = [Lending::new("a", true)];
    let mut pool = pool_with(&lanes);
    let range = span(0, 50);
    let (outcome, _) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    assert_eq!(outcome.count, 50);
    let traced = lanes[0].inner.traced();
    assert_eq!(outcome.sum, reference(4, &traced));
    assert_eq!(
        lanes[0].lent().len(),
        5,
        "the hook was called for every chunk"
    );
}
