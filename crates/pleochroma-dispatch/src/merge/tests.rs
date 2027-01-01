//! Tests for [`Merger`].

use super::*;
use std::sync::atomic::{AtomicI64, Ordering};

fn chunk(value: f32) -> Vec<Vec3> {
    vec![Vec3::splat(value); 2]
}

/// A merger for `pixels` pixels over `[first, first + samples)`.
fn merger(pixels: usize, first: u32, samples: u32) -> Merger {
    Merger::new(
        pixels,
        SampleRange::new(first, samples).expect("a valid test range"),
    )
}

/// A [`ParkedBudget`] test double capping total reserved bytes at `cap` (net of
/// releases), so a test can drive [`Merger::add`] past it and check both the refusal
/// and that a later fold releases the budget back.
#[derive(Debug)]
struct FakeBudget {
    cap: i64,
    used: AtomicI64,
}

impl FakeBudget {
    fn new(cap: i64) -> Arc<Self> {
        Arc::new(Self {
            cap,
            used: AtomicI64::new(0),
        })
    }
}

impl ParkedBudget for FakeBudget {
    fn reserve(&self, bytes: u64) -> bool {
        let bytes = i64::try_from(bytes).expect("test byte counts fit in i64");
        let prev = self.used.fetch_add(bytes, Ordering::SeqCst);
        if prev + bytes > self.cap {
            self.used.fetch_sub(bytes, Ordering::SeqCst);
            return false;
        }
        true
    }

    fn release(&self, bytes: u64) {
        let bytes = i64::try_from(bytes).expect("test byte counts fit in i64");
        self.used.fetch_sub(bytes, Ordering::SeqCst);
    }
}

#[test]
fn chunks_arriving_out_of_order_fold_in_start_order() {
    // Near 1e8 an f32 step is 8, so the two fold orders give different results. Folding
    // by ascending first_sample gives 100_000_016.0; folding by arrival order would give
    // 100_000_008.0. Comparing two mergers alone cannot catch an arrival-order fold, so
    // the test asserts the literal. Values are non-negative: `Merger::add` zeroes
    // negative radiance.
    let huge = chunk(1.0e8);
    let five = chunk(5.0);
    let another_five = chunk(5.0);
    let in_order = merger(2, 10, 3);
    in_order.add(10, 1, huge.clone()).unwrap();
    in_order.add(11, 1, five.clone()).unwrap();
    in_order.add(12, 1, another_five.clone()).unwrap();
    // Arrival order [12, 11, 10]: the two "5" chunks are added first (parked, ahead
    // of the frontier at 10), then the huge one releases the whole run.
    let shuffled = merger(2, 10, 3);
    shuffled.add(12, 1, another_five).unwrap();
    shuffled.add(11, 1, five).unwrap();
    assert_eq!(shuffled.total(), 2, "parked chunks count immediately");
    shuffled.add(10, 1, huge).unwrap();
    let (ordered_sum, ordered_count) = in_order.into_parts();
    let (shuffled_sum, shuffled_count) = shuffled.into_parts();
    assert_eq!((ordered_count, shuffled_count), (3, 3));
    assert_eq!(ordered_sum, vec![Vec3::splat(100_000_016.0); 2]);
    let bits = |sum: &[Vec3]| {
        sum.iter()
            .flat_map(|p| p.to_array().map(f32::to_bits))
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&ordered_sum), bits(&shuffled_sum));
}

#[test]
fn overlapping_or_misshapen_chunks_are_refused_and_not_counted() {
    let merger = merger(2, 0, 20);
    merger.add(0, 4, chunk(1.0)).unwrap();
    merger.add(10, 5, chunk(1.0)).unwrap();
    assert_eq!(
        merger.add(2, 2, chunk(1.0)),
        Err(MergeError::Overlap {
            first_sample: 2,
            done: 2
        })
    );
    assert!(matches!(
        merger.add(12, 1, chunk(1.0)),
        Err(MergeError::Overlap { .. })
    ));
    assert!(matches!(
        merger.add(8, 3, chunk(1.0)),
        Err(MergeError::Overlap { .. })
    ));
    assert_eq!(
        merger.add(4, 1, vec![Vec3::ONE; 3]),
        Err(MergeError::WrongLength {
            expected: 2,
            got: 3
        })
    );
    assert_eq!(
        merger.add(4, 0, Vec::new()),
        Ok(9),
        "an empty chunk is a no-op"
    );
    assert_eq!(merger.total(), 9);
    // The gap [4, 10) fills and the frontier folds everything.
    merger.add(4, 6, chunk(2.0)).unwrap();
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 15);
    assert_eq!(sum, vec![Vec3::splat(4.0); 2]);
}

/// a chunk past the end of the merger's range is refused at once, not parked
/// until `into_parts`; one that starts before the range is an overlap.
#[test]
fn a_chunk_outside_the_range_is_refused() {
    let merger = merger(2, 100, 10);
    assert_eq!(
        merger.add(108, 3, chunk(1.0)),
        Err(MergeError::OutOfRange {
            first_sample: 108,
            done: 3
        })
    );
    assert!(matches!(
        merger.add(95, 3, chunk(1.0)),
        Err(MergeError::Overlap { .. })
    ));
    assert_eq!(merger.total(), 0, "nothing was parked");
    assert_eq!(
        merger.add(108, 2, chunk(1.0)),
        Ok(2),
        "up to the end is fine"
    );
    let message = MergeError::Overlap {
        first_sample: 95,
        done: 3,
    }
    .to_string();
    assert!(message.contains("starts before the range"), "{message}");
}

/// NaN, infinity and a negative component each zero their pixel, the zeroed pixels
/// are counted, and a chunk that is refused is not counted.
#[test]
fn invalid_components_are_zeroed_and_counted_and_a_refused_chunk_is_not() {
    let merger = merger(4, 0, 10);
    let bad = vec![
        Vec3::new(f32::NAN, 1.0, 1.0),
        Vec3::new(f32::INFINITY, 1.0, 1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::ONE,
    ];
    assert_eq!(merger.add(0, 1, bad), Ok(1));
    assert_eq!(merger.dropped_pixels(), 3);
    let refused = merger.add(1, 1, vec![Vec3::new(f32::NAN, 0.0, 0.0)]);
    assert!(matches!(refused, Err(MergeError::WrongLength { .. })));
    assert_eq!(merger.dropped_pixels(), 3, "a refused chunk is not counted");
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 1);
    assert_eq!(sum, vec![Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ONE]);
}

/// `frontier` moves only when the chunk at the frontier arrives, and then past
/// every parked chunk that is contiguous with it.
#[test]
fn the_frontier_moves_when_the_chunk_at_it_arrives() {
    let merger = merger(2, 10, 20);
    assert_eq!(merger.frontier(), 10);
    merger.add(15, 2, chunk(1.0)).unwrap();
    assert_eq!(merger.frontier(), 10, "a parked chunk does not move it");
    merger.add(10, 5, chunk(1.0)).unwrap();
    assert_eq!(
        merger.frontier(),
        17,
        "the parked chunk is folded behind it"
    );
}

/// the overlap cases next to a parked chunk: an exact duplicate, a chunk that
/// contains it and a chunk before the first sample are refused; a chunk that starts exactly
/// where the parked one ends is accepted.
#[test]
fn overlaps_with_a_parked_chunk_are_refused_and_an_adjacent_chunk_is_not() {
    let merger = merger(2, 10, 100);
    merger.add(30, 5, chunk(1.0)).unwrap();
    for (first, done) in [(30, 5), (28, 10), (32, 1), (5, 2)] {
        assert!(
            matches!(
                merger.add(first, done, chunk(1.0)),
                Err(MergeError::Overlap { .. })
            ),
            "[{first}, +{done})"
        );
    }
    assert_eq!(
        merger.add(35, 3, chunk(1.0)),
        Ok(8),
        "adjacent to the parked chunk"
    );
    assert_eq!(merger.add(27, 3, chunk(1.0)), Ok(11), "adjacent from below");
}

/// one add can fold several parked chunks, and the budget gets every one of their
/// charges back (the factor in `merge_validated`).
#[test]
fn one_add_releases_the_charge_of_every_parked_chunk_it_folds() {
    let budget = FakeBudget::new(1000);
    let merger = merger(2, 0, 10).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);
    for first in [2, 3, 4] {
        merger.add(first, 1, chunk(1.0)).unwrap();
    }
    assert_eq!(budget.used.load(Ordering::SeqCst), 72);
    merger.add(0, 2, chunk(1.0)).unwrap();
    assert_eq!(merger.frontier(), 5);
    assert_eq!(
        budget.used.load(Ordering::SeqCst),
        0,
        "all three charges returned"
    );
}

#[test]
fn an_empty_merger_yields_a_zero_buffer() {
    let (buffer, count) = merger(3, 7, 10).into_parts();
    assert_eq!(buffer, vec![Vec3::ZERO; 3]);
    assert_eq!(count, 0);
}

/// Once the budget is exhausted a chunk that must park is refused, and filling the gap at
/// the frontier releases the folded chunks' charge so a later chunk can park again.
#[test]
fn parking_past_the_budget_is_refused_and_releases_once_the_frontier_catches_up() {
    // Each 2-pixel chunk costs 2 * size_of::<Vec3>() = 24 bytes; a cap of 24 admits
    // exactly one parked chunk at a time.
    let budget = FakeBudget::new(24);
    let merger = merger(2, 0, 10).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);

    // Parked (sample 0 hasn't arrived yet): the only parked chunk, charged 24 bytes.
    assert_eq!(merger.add(2, 1, chunk(1.0)), Ok(1));
    assert_eq!(budget.used.load(Ordering::SeqCst), 24);

    // A second parked chunk needs another 24 bytes -- over the cap, refused and not
    // counted.
    assert_eq!(
        merger.add(4, 1, chunk(1.0)),
        Err(MergeError::ParkedBudgetExceeded {
            bytes: 24,
            frontier: 0
        })
    );
    assert_eq!(merger.total(), 1, "the refused chunk is not counted");

    // Filling the gap at the frontier folds the parked chunk (and itself) away without
    // ever needing budget of its own, and releases the folded chunk's 24 bytes.
    assert_eq!(merger.add(0, 2, chunk(1.0)), Ok(3));
    assert_eq!(budget.used.load(Ordering::SeqCst), 0);

    // The budget is free again: a later chunk can park.
    assert_eq!(merger.add(4, 1, chunk(1.0)), Ok(4));
    assert_eq!(budget.used.load(Ordering::SeqCst), 24);
}

/// a refused chunk comes back whole with the frontier of the refusal; offering it
/// again after the frontier moved merges it without validating it a second time, and the
/// pixels its validation dropped are counted exactly once.
#[test]
fn a_refused_chunk_is_handed_back_and_merges_later_without_a_second_validation() {
    let budget = FakeBudget::new(24);
    let merger = merger(2, 0, 10).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);
    assert_eq!(merger.add(2, 1, chunk(1.0)), Ok(1));
    let invalid = vec![Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE];
    let refused = merger.try_add(4, 1, invalid).unwrap_err();
    assert_eq!(refused.deferred_frontier(), Some(0));
    assert_eq!(
        merger.dropped_pixels(),
        0,
        "a refused chunk is not counted yet"
    );
    assert_eq!(
        refused.clone().into_sum(),
        vec![Vec3::ZERO, Vec3::ONE],
        "the buffer comes back already validated"
    );
    assert_eq!(merger.add(0, 2, chunk(1.0)), Ok(3), "the frontier moves");
    assert_eq!(merger.add_refused(4, 1, refused), Ok(4));
    assert_eq!(merger.dropped_pixels(), 1, "counted once, at the merge");
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 4);
    assert_eq!(sum, vec![Vec3::splat(2.0), Vec3::splat(3.0)]);
}

/// A refusal that no waiting fixes carries no frontier.
#[test]
fn only_a_budget_refusal_is_deferred() {
    let merger = merger(2, 0, 10);
    merger.add(0, 2, chunk(1.0)).unwrap();
    let refused = merger.try_add(1, 1, chunk(1.0)).unwrap_err();
    assert!(matches!(refused.error, MergeError::Overlap { .. }));
    assert_eq!(refused.deferred_frontier(), None);
}

/// the merger lends an accepted chunk's validated buffer once, before it folds it
/// (the first chunk's buffer is adopted as the frame only afterwards); a refused chunk
/// never reaches the observer, and a refused chunk offered again is lent when it merges.
#[test]
fn an_accepted_chunk_is_lent_once_before_the_fold_and_a_refused_one_never() {
    let budget = FakeBudget::new(0);
    let merger = merger(2, 0, 4).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);
    let mut lent: Vec<Vec<Vec3>> = Vec::new();
    // Ahead of the frontier and no budget room to park it: refused, not lent.
    let refused = merger
        .try_add_observed(1, 1, chunk(2.0), &mut |sum| lent.push(sum.to_vec()))
        .unwrap_err();
    assert!(lent.is_empty(), "a refused chunk is not lent");
    // The first chunk, at the frontier: lent validated (the NaN pixel zeroed).
    let invalid = vec![Vec3::new(f32::NAN, 1.0, 2.0), Vec3::ONE];
    let total = merger.try_add_observed(0, 1, invalid, &mut |sum| lent.push(sum.to_vec()));
    assert_eq!(total, Ok(1));
    assert_eq!(lent, vec![vec![Vec3::new(0.0, 0.0, 0.0), Vec3::ONE]]);
    // The refused chunk now sits at the frontier: offered again, it is lent once.
    let total = merger.add_refused_observed(1, 1, refused, &mut |sum| lent.push(sum.to_vec()));
    assert_eq!(total, Ok(2));
    assert_eq!(lent.len(), 2);
    assert_eq!(lent[1], chunk(2.0));
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 2);
    assert_eq!(
        sum,
        vec![Vec3::new(2.0, 2.0, 2.0), Vec3::new(3.0, 3.0, 3.0)]
    );
}

/// Dropping a merger that still has parked chunks (a cancelled run) returns their
/// charge to the shared budget.
#[test]
fn dropping_a_merger_releases_its_parked_bytes() {
    let budget = FakeBudget::new(1000);
    let merger = merger(2, 0, 10).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);
    assert_eq!(merger.add(2, 1, chunk(1.0)), Ok(1));
    assert_eq!(merger.add(4, 1, chunk(1.0)), Ok(2));
    assert_eq!(budget.used.load(Ordering::SeqCst), 48);
    drop(merger);
    assert_eq!(budget.used.load(Ordering::SeqCst), 0);
}

/// `into_parts` releases the parked charge, and the drop that follows (inside it) must
/// not release it again; a second merger's charge stays untouched.
#[test]
fn into_parts_then_drop_does_not_double_release() {
    let budget = FakeBudget::new(1000);
    let shared = Arc::clone(&budget) as Arc<dyn ParkedBudget>;
    let other = merger(2, 0, 10).with_parked_budget(Arc::clone(&shared));
    assert_eq!(other.add(2, 1, chunk(1.0)), Ok(1));
    let merger = merger(2, 0, 10).with_parked_budget(shared);
    assert_eq!(merger.add(2, 1, chunk(1.0)), Ok(1));
    assert_eq!(budget.used.load(Ordering::SeqCst), 48);
    let (_, count) = merger.into_parts();
    assert_eq!(count, 1);
    assert_eq!(budget.used.load(Ordering::SeqCst), 24);
    drop(other);
    assert_eq!(budget.used.load(Ordering::SeqCst), 0);
}

/// A budget whose `reserve` panics.
#[derive(Debug)]
struct PanickingBudget;

impl ParkedBudget for PanickingBudget {
    fn reserve(&self, _bytes: u64) -> bool {
        panic!("a budget that panics");
    }

    fn release(&self, _bytes: u64) {}
}

fn bits(sum: &[Vec3]) -> Vec<u32> {
    sum.iter()
        .flat_map(|p| p.to_array().map(f32::to_bits))
        .collect()
}

/// The merger's internal counters agree with each other and with the public readers.
fn assert_state_consistent(merger: &Merger) {
    let state = merger.lock();
    let parked: u32 = state.parked.values().map(|chunk| chunk.done).sum();
    assert_eq!(state.parked_count, parked);
    assert_eq!(merger.frontier(), state.frontier);
    assert_eq!(merger.total(), state.merged_count + state.parked_count);
}

/// a chunk whose end does not fit `u32` is refused before the lock is taken (it
/// panicked in debug builds with the lock held and wrapped to a bogus count in release).
#[test]
fn a_chunk_running_past_the_last_sample_index_is_refused_without_poisoning() {
    let merger = merger(1, u32::MAX - 1, 1);
    assert_eq!(
        merger.add(u32::MAX - 1, 5, vec![Vec3::ONE]),
        Err(MergeError::OutOfRange {
            first_sample: u32::MAX - 1,
            done: 5
        })
    );
    assert!(!merger.state.is_poisoned());
    assert_eq!(merger.total(), 0);
    assert_eq!(merger.add(u32::MAX - 1, 1, vec![Vec3::ONE]), Ok(1));
}

/// the byte cost of a frame saturates instead of wrapping.
#[test]
fn the_cost_of_a_parked_frame_saturates() {
    assert_eq!(merger(usize::MAX, 0, 1).chunk_bytes(), u64::MAX);
    assert_eq!(merger(2, 0, 1).chunk_bytes(), 24);
}

/// two chunks that are each valid on their own must not add up to infinity.
#[test]
fn a_pixel_above_the_per_sample_bound_is_zeroed_and_counted() {
    let merger = merger(1, 0, 2);
    merger.add(0, 1, vec![Vec3::splat(2.0e38)]).unwrap();
    merger.add(1, 1, vec![Vec3::splat(2.0e38)]).unwrap();
    assert_eq!(merger.dropped_pixels(), 2);
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 2);
    assert_eq!(sum, vec![Vec3::ZERO]);
}

/// the bound is `done` times 2^94, inclusive; one ulp above it is dropped.
#[test]
fn a_value_at_the_bound_is_kept_and_one_above_it_is_dropped() {
    let at = MAX_SAMPLE_RADIANCE;
    let below = f32::from_bits(at.to_bits() - 1);
    let above = f32::from_bits(at.to_bits() + 1);
    let merger = merger(3, 0, 2);
    merger
        .add(
            0,
            1,
            vec![Vec3::new(at, below, 1.0), Vec3::ZERO, Vec3::ZERO],
        )
        .unwrap();
    assert_eq!(
        merger.dropped_pixels(),
        0,
        "values up to the bound are kept"
    );
    merger
        .add(
            1,
            1,
            vec![Vec3::new(1.0, above, 1.0), Vec3::ZERO, Vec3::ZERO],
        )
        .unwrap();
    assert_eq!(merger.dropped_pixels(), 1);
    let doubled = self::merger(1, 0, 2);
    doubled.add(0, 2, vec![Vec3::splat(at * 1.5)]).unwrap();
    assert_eq!(doubled.dropped_pixels(), 0, "the bound scales with `done`");
    let (sum, _) = merger.into_parts();
    assert_eq!(sum[0], Vec3::new(at, below, 1.0));
}

/// the proof in the constant's doc, as an inequality: even twice the largest
/// accepted exact sum of an epoch stays below `f32::MAX`.
#[test]
fn the_largest_accepted_values_cannot_reach_infinity() {
    let bound = f64::from(MAX_SAMPLE_RADIANCE);
    assert_eq!(bound, 2.0f64.powi(94));
    assert!(2.0 * bound * f64::from(u32::MAX) < f64::from(f32::MAX));
}

/// the first chunk merges like an add onto zeros, not like an adoption of its
/// buffer: a `-0.0` component becomes `+0.0` (`+0.0 + -0.0 = +0.0`).
#[test]
fn a_first_chunk_with_negative_zero_merges_like_the_add_onto_zeros() {
    let first = vec![
        Vec3::new(-0.0, 1.5, -0.0),
        Vec3::new(0.0, -0.0, 2.0),
        Vec3::new(-0.0, -0.0, -0.0),
    ];
    let second = vec![Vec3::new(0.25, -0.0, 3.0); 3];
    let mut onto_zeros = vec![Vec3::ZERO; 3];
    add_assign(&mut onto_zeros, &first);
    add_assign(&mut onto_zeros, &second);
    let merger = merger(3, 0, 2);
    merger.add(0, 1, first).unwrap();
    merger.add(1, 1, second).unwrap();
    let (sum, _) = merger.into_parts();
    assert_eq!(bits(&sum), bits(&onto_zeros));
    assert_eq!(
        sum[2].to_array().map(f32::to_bits),
        [0.25_f32.to_bits(), 0.0_f32.to_bits(), 3.0_f32.to_bits()],
        "the -0.0 + -0.0 component is +0.0 as on zeros, not the -0.0 an adopted buffer would keep"
    );
}

/// the lock-free readers agree with the state after every add of an
/// out-of-order sequence.
#[test]
fn frontier_and_total_follow_the_state_after_every_add() {
    let merger = merger(2, 10, 20);
    assert_state_consistent(&merger);
    for (first, done) in [(14, 2), (20, 3), (10, 4), (18, 2), (16, 2)] {
        merger.add(first, done, chunk(1.0)).unwrap();
        assert_state_consistent(&merger);
    }
    assert_eq!(merger.frontier(), 23);
    assert_eq!(merger.total(), 13);
}

/// a budget that refuses leaves the state exactly as it was.
#[test]
fn a_refused_chunk_leaves_the_state_untouched() {
    let budget = FakeBudget::new(0);
    let merger = merger(2, 0, 10).with_parked_budget(Arc::clone(&budget) as Arc<dyn ParkedBudget>);
    assert_eq!(
        merger.add(2, 3, chunk(1.0)),
        Err(MergeError::ParkedBudgetExceeded {
            bytes: 24,
            frontier: 0
        })
    );
    let state = merger.lock();
    assert!(state.parked.is_empty());
    assert_eq!(
        (state.parked_count, state.merged_count, state.frontier),
        (0, 0, 0)
    );
    drop(state);
    assert_eq!(budget.used.load(Ordering::SeqCst), 0);
    assert_state_consistent(&merger);
}

/// a budget that panics in `reserve` must not leave the chunk parked and counted.
#[test]
fn a_budget_that_panics_in_reserve_leaves_the_state_untouched() {
    let merger = merger(2, 0, 10).with_parked_budget(Arc::new(PanickingBudget));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        merger.add(2, 3, chunk(1.0))
    }));
    assert!(result.is_err(), "the panic propagates to the caller");
    assert_eq!(merger.total(), 0);
    assert_state_consistent(&merger);
    let state = merger.lock();
    assert!(state.parked.is_empty());
    assert_eq!(state.parked_count, 0);
}

/// `frontier` and `total` answer while another thread holds the state lock (a long
/// add, a caller's `accepted` observer): they read mirrors and never take it. A reader that
/// took the lock would block here, miss the timeout and fail the assertion once the guard
/// is dropped.
#[test]
fn the_readers_answer_while_the_state_lock_is_held() {
    let merger = merger(2, 10, 20);
    merger.add(15, 2, chunk(1.0)).unwrap();
    merger.add(10, 5, chunk(1.0)).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let answer = std::thread::scope(|scope| {
        let guard = merger.lock();
        scope.spawn(|| {
            let _ = sender.send((merger.frontier(), merger.total()));
        });
        let answer = receiver.recv_timeout(std::time::Duration::from_secs(30));
        drop(guard);
        answer
    });
    assert_eq!(
        answer,
        Ok((17, 7)),
        "frontier and total while the lock is held"
    );
}

/// the first chunk's buffer becomes the merged frame: the same allocation comes
/// back from `into_parts` (no copy onto zeros), and its `-0.0` components were already
/// normalised, so the output equals the add onto zeros bit for bit (the neighbouring test).
#[test]
fn the_first_chunks_buffer_is_adopted_as_the_frame() {
    let first = vec![Vec3::new(-0.0, 1.0, 2.0), Vec3::new(3.0, -0.0, 4.0)];
    let address = first.as_ptr();
    let merger = merger(2, 0, 4);
    merger.add(0, 2, first).unwrap();
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 2);
    assert_eq!(sum.as_ptr(), address, "adopted, not copied");
    assert_eq!(
        bits(&sum),
        bits(&[Vec3::new(0.0, 1.0, 2.0), Vec3::new(3.0, 0.0, 4.0)])
    );
}

/// the self-check of `benches/merge_fold.rs` is `bench_support::
/// assert_every_add_is_accepted`, the same code the bench's `main` runs (it is a module of
/// this crate for both), so `cargo test` checks the scenarios too: the three benchmarked
/// scenarios are accepted, not refused, and both orders merge to the same bits.
#[test]
fn the_bench_scenarios_are_accepted_not_refused() {
    let (in_order, parked) = crate::bench_support::assert_every_add_is_accepted();
    assert_eq!(parked.dropped_pixels() + in_order.dropped_pixels(), 0);
    let (in_order_sum, _) = in_order.into_parts();
    let (parked_sum, _) = parked.into_parts();
    assert_eq!(bits(&in_order_sum), bits(&parked_sum));
}

/// `advance_frontier` returns the buffers a fold is finished with and `fold` adopts
/// the first one: of three parked chunks, the first buffer becomes the merged frame and the
/// second and third (the very allocations) are handed back to be freed outside the lock.
/// A fold that copied, or freed inside the lock, would return other (or no) buffers.
#[test]
fn advance_frontier_hands_back_every_buffer_but_the_adopted_one() {
    let merger = merger(2, 0, 6);
    let buffers: Vec<Vec<Vec3>> = (1..=3).map(|n| chunk(n as f32)).collect();
    let addresses: Vec<*const Vec3> = buffers.iter().map(Vec::as_ptr).collect();
    let mut state = merger.lock();
    for (first, sum) in [0, 2, 4].into_iter().zip(buffers) {
        state.parked.insert(first, Parked { done: 2, sum });
        state.parked_count += 2;
    }
    let (folded, spent) = advance_frontier(&mut state);
    assert_eq!(folded, 3);
    assert_eq!(state.merged.as_ptr(), addresses[0], "the first is adopted");
    assert_eq!(
        spent.iter().map(Vec::as_ptr).collect::<Vec<_>>(),
        addresses[1..],
        "the others are handed back, in fold order"
    );
    assert_eq!(
        (state.frontier, state.merged_count, state.parked_count),
        (6, 6, 0)
    );
    assert_eq!(state.merged, vec![Vec3::splat(6.0); 2]);
    drop(state);
    let mut empty = Vec::new();
    assert!(
        fold(&mut empty, chunk(1.0)).is_none(),
        "the first fold adopts"
    );
    assert!(
        fold(&mut empty, chunk(1.0)).is_some(),
        "a later one hands back"
    );
}

/// A chunk that folded already released its charge; dropping afterwards releases only
/// what is still parked.
#[test]
fn folding_then_drop_does_not_double_release() {
    let budget = FakeBudget::new(1000);
    let shared = Arc::clone(&budget) as Arc<dyn ParkedBudget>;
    let other = merger(2, 0, 10).with_parked_budget(Arc::clone(&shared));
    assert_eq!(other.add(2, 1, chunk(1.0)), Ok(1));
    let merger = merger(2, 0, 10).with_parked_budget(shared);
    assert_eq!(merger.add(2, 1, chunk(1.0)), Ok(1));
    assert_eq!(merger.add(0, 2, chunk(1.0)), Ok(3));
    assert_eq!(
        budget.used.load(Ordering::SeqCst),
        24,
        "only `other` is parked"
    );
    drop(merger);
    assert_eq!(budget.used.load(Ordering::SeqCst), 24);
    drop(other);
    assert_eq!(budget.used.load(Ordering::SeqCst), 0);
}
