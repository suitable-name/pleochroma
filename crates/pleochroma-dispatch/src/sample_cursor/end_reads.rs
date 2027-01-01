//! Every public call of [`SampleCursor`] reads the budget's `end` exactly once: a
//! call that compared against two reads could pop a retry range below one `end` and claim
//! fresh work against another when `set_end` runs in between.

use super::SampleCursor;
use crate::SampleRange;

fn range(first_sample: u32, samples: u32) -> SampleRange {
    SampleRange::new(first_sample, samples).expect("a valid test range")
}

/// Runs `call` and returns how often it read `end`.
fn reads_of<R>(cursor: &SampleCursor, call: impl FnOnce(&SampleCursor) -> R) -> u32 {
    let before = cursor.end_loads();
    std::hint::black_box(call(cursor));
    cursor.end_loads() - before
}

/// One read per call, whichever branch the call takes: a fresh claim, a hit on the requeued
/// pile and a miss that falls through to a fresh claim, the local variants, and the
/// read-only queries.
#[test]
fn every_call_reads_end_exactly_once() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(reads_of(&cursor, |c| c.claim(10)), 1, "claim");
    assert_eq!(
        reads_of(&cursor, |c| c.claim_any(10)),
        1,
        "claim_any on an empty pile (falls through to a fresh claim)"
    );
    cursor.requeue(range(0, 10));
    cursor.return_to_local(range(10, 10));
    assert_eq!(
        reads_of(&cursor, |c| c.claim_any(4)),
        1,
        "claim_any on a pile hit"
    );
    assert_eq!(
        reads_of(&cursor, |c| c.claim_local_bounded(4)),
        1,
        "claim_local_bounded, pile hit"
    );
    assert_eq!(
        reads_of(&cursor, |c| c.claim_local_bounded(0)),
        0,
        "want 0 reads nothing"
    );
    assert_eq!(
        reads_of(&cursor, SampleCursor::fully_claimed),
        1,
        "fully_claimed"
    );
    assert_eq!(reads_of(&cursor, SampleCursor::unclaimed), 1, "unclaimed");
    assert_eq!(
        reads_of(&cursor, SampleCursor::shared_pool_exhausted),
        1,
        "shared_pool_exhausted"
    );
}
