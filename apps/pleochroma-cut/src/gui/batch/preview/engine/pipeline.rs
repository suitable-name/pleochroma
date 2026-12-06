//! The preview batch's two local pipelines, its progress throttle and the small pure rules of
//! the stream lanes.

use std::time::{Duration, Instant};

/// The shortest time between two pushes of the batch's progress to the dialog (10 Hz).
pub(super) const PUSH_INTERVAL: Duration = Duration::from_millis(100);

/// How the local side of a preview batch works; the kind of batch decides (see
/// `engine::pipeline_for`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::batch::preview) enum PreviewPipeline {
    /// Local lanes, each rendering one picture at a time: the solid stand-ins, Ray-Traced
    /// batches and every batch of a build without the `gpu` feature.
    Lanes,
    /// Producers prepare pictures, one GPU stream traces them, a pool encodes the results.
    Stream,
}

/// The producer threads of the stream lanes: a quarter of the cores, two to six.
#[must_use]
pub(in crate::gui::batch::preview) fn producer_count(cores: usize) -> usize {
    (cores / 4).clamp(2, 6)
}

/// Whether a push to the dialog is due: none yet, or `PUSH_INTERVAL` since the last.
#[must_use]
pub(super) fn push_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= PUSH_INTERVAL)
}

/// The share of `busy_ns` in `busy_ns + wait_ns` as a whole percent, `None` when both are zero.
#[cfg_attr(
    not(any(feature = "gpu", test)),
    expect(dead_code, reason = "only the GPU stream lanes read the busy share")
)]
#[must_use]
pub(super) fn busy_percent(busy_ns: u64, wait_ns: u64) -> Option<u32> {
    let total = u128::from(busy_ns) + u128::from(wait_ns);
    if total == 0 {
        return None;
    }
    let percent = u128::from(busy_ns) * 100 / total;
    Some(u32::try_from(percent).unwrap_or(100).min(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producers_are_a_quarter_of_the_cores_between_two_and_six() {
        assert_eq!(producer_count(1), 2);
        assert_eq!(producer_count(8), 2);
        assert_eq!(producer_count(16), 4);
        assert_eq!(producer_count(24), 6);
        assert_eq!(producer_count(64), 6);
    }

    #[test]
    fn progress_pushes_are_at_most_ten_per_second() {
        let start = Instant::now();
        assert!(push_due(None, start), "the first push always goes out");
        assert!(!push_due(Some(start), start));
        assert!(!push_due(Some(start), start + Duration::from_millis(99)));
        assert!(push_due(Some(start), start + Duration::from_millis(100)));
        // Calls every 10 ms: one push in ten is due.
        let mut last = None;
        let mut pushed = 0;
        for tick in 0..30u64 {
            let now = start + Duration::from_millis(tick * 10);
            if push_due(last, now) {
                last = Some(now);
                pushed += 1;
            }
        }
        assert_eq!(pushed, 3, "three pushes in 300 ms");
    }

    #[test]
    fn the_busy_percent_is_a_whole_share() {
        assert_eq!(busy_percent(0, 0), None);
        assert_eq!(busy_percent(90, 10), Some(90));
        assert_eq!(busy_percent(1, 2), Some(33));
        assert_eq!(busy_percent(5, 0), Some(100));
        assert_eq!(busy_percent(0, 5), Some(0));
    }
}
