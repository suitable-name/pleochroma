//! Tests for [`SampleRange`].

use super::SampleRange;

#[test]
fn a_range_whose_end_overflows_is_refused() {
    assert_eq!(SampleRange::new(u32::MAX - 10, 100), None);
    assert_eq!(SampleRange::new(u32::MAX, 1), None);
}

#[test]
fn a_range_ending_exactly_at_the_last_index_is_valid_and_cannot_overflow() {
    let range = SampleRange::new(u32::MAX - 10, 10).expect("ends at u32::MAX");
    assert_eq!(range.end(), u32::MAX);
    assert_eq!(range.first_sample(), u32::MAX - 10);
    assert_eq!(range.samples(), 10);
    let tail = range.after_prefix(4);
    assert_eq!(tail.first_sample(), u32::MAX - 6);
    assert_eq!(tail.samples(), 6);
    assert!(range.after_prefix(99).is_empty());
    assert_eq!(
        SampleRange::new(u32::MAX, 0).map(SampleRange::end),
        Some(u32::MAX)
    );
}

#[test]
fn a_clamped_range_never_runs_past_the_last_index() {
    let range = SampleRange::clamped(u32::MAX - 3, 100);
    assert_eq!(range.samples(), 3);
    assert_eq!(range.end(), u32::MAX);
    assert_eq!(
        SampleRange::clamped(5, 7),
        SampleRange::new(5, 7).expect("valid")
    );
}
