//! A failure no retry can fix: [`WorkerLane::fatal`].

use super::{
    fake::{scene, span},
    *,
};
use crate::ChunkResult;

/// A lane whose backend refused the job itself: every chunk fails and it says why.
struct Refusing;

impl WorkerLane for Refusing {
    fn name(&self) -> &'static str {
        "refusing"
    }

    fn render_chunk(
        &self,
        _scene: &SceneState,
        _range: SampleRange,
        _cancel: &CancelToken,
    ) -> ChunkResult {
        ChunkResult::failed("the worker refused the chunk".to_owned())
    }

    fn fatal(&self) -> Option<String> {
        Some("worker #1 refused the job: the scene is invalid".to_owned())
    }
}

/// A lane that names a reason ends the run at its first failed chunk, with that reason, and
/// the pool neither retries the range nor backs off.
#[test]
fn a_lane_with_a_fatal_reason_ends_the_run_at_once_with_it() {
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::new(Refusing) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let (outcome, events) =
        run_recording(&mut pool, &scene(2, 2), span(0, 100), &CancelToken::new());
    // The lane's own reason is the status of its own kind, never a failed merge.
    assert_eq!(
        outcome.status,
        PoolStatus::LaneRefused {
            error: "worker #1 refused the job: the scene is invalid".to_owned()
        }
    );
    assert_eq!(outcome.count, 0);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneFailed { .. })),
        "no retry schedule ran: {events:?}"
    );
}
