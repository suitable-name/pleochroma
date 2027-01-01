//! Public API points of the pool: the config presets, validation and the run guards.

use super::{
    fake::{Failure, Values, scene, span},
    *,
};

/// the presets are the single definitions of the rules; the pool configs are built
/// from the chunk policies and never diverge from them.
#[test]
fn the_pool_presets_use_the_chunk_policy_presets() {
    assert_eq!(PoolConfig::EXPORT.policy, ChunkPolicy::EXPORT);
    assert_eq!(PoolConfig::INTERACTIVE.policy, ChunkPolicy::INTERACTIVE);
    for config in [PoolConfig::EXPORT, PoolConfig::INTERACTIVE] {
        assert!(config.backoff_initial >= MIN_BACKOFF);
        assert!(config.backoff_max >= config.backoff_initial);
        assert_eq!(config.max_deferrals, DEFAULT_MAX_DEFERRALS);
    }
}

/// the pause threshold is a non-zero type, so `pause_after_failures = 0` is
/// unrepresentable; the lowest value pauses after every failure.
#[test]
fn a_pause_threshold_of_one_pauses_after_every_failure() {
    let config = config(ChunkPolicy::fixed(4));
    assert_eq!(config.pause_after_failures.get(), 1);
    assert!(config.backoff(1) > Duration::ZERO);
    assert_eq!(config.backoff(0), Duration::ZERO);
}

/// `rate` answers for the lanes that exist: the first and the last index, and `None` for
/// the index just past them, a huge one, and any index of an empty pool.
#[test]
fn rate_answers_none_for_an_index_without_a_lane() {
    let lanes = [
        fake("a", Values::Integer, Duration::ZERO, Failure::Never),
        fake("b", Values::Integer, Duration::ZERO, Failure::Never),
    ];
    let pool = pool_of(config(ChunkPolicy::fixed(4)), &lanes);
    assert!(pool.rate(0).is_some());
    assert!(pool.rate(1).is_some());
    assert!(pool.rate(2).is_none());
    assert!(pool.rate(usize::MAX).is_none());
    assert!(
        LanePool::new(config(ChunkPolicy::fixed(4)))
            .rate(0)
            .is_none()
    );
}

/// the pool runs one run after another through `&mut self`, so a second run on the
/// same pool is a plain call and the lane keeps its calibrated rate.
#[test]
fn a_pool_runs_twice_in_a_row() {
    let lane = fake("solo", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = pool_of(config(ChunkPolicy::fixed(5)), std::slice::from_ref(&lane));
    for first in [0, 100] {
        let range = span(first, 25);
        let outcome = run_pool(&mut pool, &scene(1, 1), range, &CancelToken::new(), &|_| {});
        assert_eq!(outcome.status, PoolStatus::Complete);
        assert_eq!(outcome.count, 25);
    }
    assert_eq!(lane.traced().len(), 50);
    assert_eq!(pool.lane_count(), 1);
}
