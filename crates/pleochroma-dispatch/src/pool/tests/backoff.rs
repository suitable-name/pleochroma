//! The pauses a failing lane takes: the schedule, its cap and its normalisation.

use super::{nz, *};

/// The pauses a lane really takes. A lane retires at its last allowed failure
/// before it would pause, so `EXPORT` (pause from the 2nd, retire at the 5th) pauses at
/// the failures 1 to 4 only: 0, 15, 30 and 60 s. The 120 s of the
/// schedule belong to counts no lane ever sees, so nothing is asserted about them.
#[test]
fn backoff_follows_the_schedule_a_lane_really_takes() {
    let config = PoolConfig::EXPORT;
    let reachable = config
        .retire_after_failures
        .map_or(0, |limit| limit.get() - 1);
    let secs: Vec<u64> = (1..=reachable)
        .map(|n| config.backoff(n).as_secs())
        .collect();
    assert_eq!(secs, [0, 15, 30, 60]);
    assert!(config.retires(5) && !config.retires(4));
    let interactive = PoolConfig::INTERACTIVE;
    assert_eq!(interactive.backoff(1), Duration::from_millis(250));
    assert_eq!(interactive.backoff(2), Duration::from_millis(500));
    assert!(interactive.retires(3) && !interactive.retires(2));
}

/// the cap of the schedule and the doubling limit, with a config that retires never.
#[test]
fn the_backoff_is_capped_and_its_doubling_stops() {
    let config = PoolConfig::new(
        ChunkPolicy::fixed(4),
        nz(1),
        None,
        Duration::from_millis(10),
        Duration::from_millis(100),
        1,
    );
    let ms: Vec<u128> = (1..=6).map(|n| config.backoff(n).as_millis()).collect();
    assert_eq!(ms, [10, 20, 40, 80, 100, 100]);
    assert!(!config.retires(u32::MAX), "None never retires");
    assert_eq!(config.backoff(u32::MAX), Duration::from_millis(100));
}

/// a zero backoff would be a hot retry loop; the constructor raises it, and a
/// maximum below the first pause, and a literal that skips the constructor is normalised
/// when the pause is computed.
#[test]
fn a_zero_or_inverted_backoff_is_normalised() {
    let config = PoolConfig::new(
        ChunkPolicy::fixed(4),
        nz(1),
        Some(nz(2)),
        Duration::ZERO,
        Duration::ZERO,
        3,
    );
    assert_eq!(config.backoff_initial, MIN_BACKOFF);
    assert_eq!(config.backoff_max, MIN_BACKOFF);
    let inverted = PoolConfig::new(
        ChunkPolicy::fixed(4),
        nz(1),
        None,
        Duration::from_secs(4),
        Duration::from_secs(1),
        3,
    );
    assert_eq!(inverted.backoff_max, Duration::from_secs(4));
    let literal = PoolConfig {
        backoff_initial: Duration::ZERO,
        backoff_max: Duration::ZERO,
        ..config
    };
    assert_eq!(literal.backoff(1), MIN_BACKOFF);
    assert_eq!(config.max_deferrals, 3);
    assert_eq!(PoolConfig::EXPORT.max_deferrals, DEFAULT_MAX_DEFERRALS);
}
