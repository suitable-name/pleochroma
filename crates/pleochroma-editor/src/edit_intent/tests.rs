use super::{EditIntent, EditIntentQueue};
use crate::manipulate::DragValue;

fn nudge(tier: usize, delta_deg: f64) -> EditIntent {
    EditIntent::NudgeAngle {
        targets: vec![tier],
        delta_deg,
    }
}

fn assert_nudge_bits(intent: Option<EditIntent>, tier: usize, delta_deg: f64) {
    let Some(EditIntent::NudgeAngle {
        targets,
        delta_deg: actual,
    }) = intent
    else {
        panic!("expected a delivered nudge, got {intent:?}");
    };
    assert_eq!(targets, [tier]);
    assert_eq!(actual.to_bits(), delta_deg.to_bits());
}

fn coalesce(posts: impl IntoIterator<Item = EditIntent>) -> Option<EditIntent> {
    let mut queue = EditIntentQueue::default();
    for intent in posts {
        assert_eq!(queue.post(intent), None);
    }
    queue.drain()
}

#[test]
fn fifty_nudges_on_the_same_tier_coalesce_to_one_summed_delta() {
    assert_nudge_bits(coalesce((0..50).map(|_| nudge(3, 0.5))), 3, 25.0);
}

#[test]
fn an_intent_that_cannot_merge_is_handed_back() {
    let mut pending = nudge(0, 1.0);
    assert_eq!(pending.merge(nudge(1, 2.0)), Err(nudge(1, 2.0)));
    assert_eq!(pending, nudge(0, 1.0));
}

#[test]
fn a_queue_runs_the_pending_intent_before_a_different_one() {
    let mut queue = EditIntentQueue::default();
    assert_eq!(queue.drain(), None);
    assert_eq!(queue.post(nudge(0, 1.0)), None);
    assert_eq!(queue.post(nudge(1, 2.0)), Some(nudge(0, 1.0)));
    assert_eq!(queue.drain(), Some(nudge(1, 2.0)));
    assert_eq!(queue.drain(), None);
}

#[test]
fn an_empty_queue_says_so() {
    let mut queue = EditIntentQueue::default();
    assert!(queue.is_empty());
    assert_eq!(queue.post(EditIntent::RetargetCrown), None);
    assert!(!queue.is_empty());
    assert_eq!(queue.drain(), Some(EditIntent::RetargetCrown));
    assert!(queue.is_empty());
}

#[test]
fn compatible_posts_on_both_sides_of_an_incompatible_pair_merge() {
    let mut queue = EditIntentQueue::default();
    assert_eq!(queue.post(nudge(0, 1.0)), None);
    assert_eq!(queue.post(nudge(0, 2.0)), None);
    assert_eq!(queue.post(nudge(1, 4.0)), Some(nudge(0, 3.0)));
    assert_eq!(queue.post(nudge(1, -1.0)), None);
    assert_eq!(queue.drain(), Some(nudge(1, 3.0)));
    assert_eq!(queue.drain(), None);
}

#[test]
fn a_nudge_merges_only_with_the_same_full_target_list() {
    let mut pending = EditIntent::NudgeAngle {
        targets: vec![1, 3],
        delta_deg: 1.5,
    };
    let other_selection = EditIntent::NudgeAngle {
        targets: vec![1, 4],
        delta_deg: 2.0,
    };
    assert_eq!(pending.merge(other_selection.clone()), Err(other_selection));
    assert_eq!(
        pending.merge(EditIntent::NudgeAngle {
            targets: vec![1, 3],
            delta_deg: -0.5,
        }),
        Ok(()),
    );
    assert_eq!(
        pending,
        EditIntent::NudgeAngle {
            targets: vec![1, 3],
            delta_deg: 1.0,
        },
    );
}

#[test]
fn a_cutoff_slider_burst_drains_to_the_last_value() {
    let result = coalesce((10..=40).map(|count| EditIntent::CutOff { count }));
    assert_eq!(result, Some(EditIntent::CutOff { count: 40 }));
}

#[test]
fn a_drag_of_the_same_tier_and_kind_keeps_the_newest_value() {
    let result = coalesce((0..=5).map(|step| EditIntent::DragTier {
        tier: 2,
        value: DragValue::AngleDeg(40.0 + f64::from(step)),
    }));
    assert_eq!(
        result,
        Some(EditIntent::DragTier {
            tier: 2,
            value: DragValue::AngleDeg(45.0),
        })
    );
}

#[test]
fn a_drag_of_another_kind_or_tier_does_not_merge() {
    let first = EditIntent::DragTier {
        tier: 2,
        value: DragValue::AngleDeg(40.0),
    };
    let mut pending = first.clone();
    for other in [
        EditIntent::DragTier {
            tier: 2,
            value: DragValue::Mast(0.5),
        },
        EditIntent::DragTier {
            tier: 3,
            value: DragValue::AngleDeg(41.0),
        },
    ] {
        assert_eq!(pending.merge(other.clone()), Err(other));
        assert_eq!(pending, first);
    }
}

#[test]
fn retarget_crown_posts_always_coalesce_to_one_marker() {
    assert_eq!(
        coalesce([EditIntent::RetargetCrown]),
        Some(EditIntent::RetargetCrown)
    );
    let result = coalesce(std::iter::repeat_n(EditIntent::RetargetCrown, 20));
    assert_eq!(result, Some(EditIntent::RetargetCrown));
}

fn incompatible_nudges() -> [(f64, f64); 6] {
    let positive_nan = f64::from_bits(0x7ff8_0000_0000_1234);
    let negative_nan = f64::from_bits(0xfff8_0000_0000_5678);
    [
        (1.0, positive_nan),
        (1.0, negative_nan),
        (1.0, f64::INFINITY),
        (1.0, f64::NEG_INFINITY),
        (f64::MAX, f64::MAX),
        (negative_nan, 1.0),
    ]
}

#[test]
fn a_nonfinite_merge_keeps_both_original_nudge_deltas() {
    for (first, second) in incompatible_nudges() {
        let mut pending = nudge(0, first);
        assert_nudge_bits(pending.merge(nudge(0, second)).err(), 0, second);
        assert_nudge_bits(Some(pending), 0, first);
    }

    let mut pending = nudge(0, 2.0);
    assert_eq!(pending.merge(nudge(0, -0.5)), Ok(()));
    assert_nudge_bits(Some(pending), 0, 1.5);
}

#[test]
fn the_queue_delivers_nonfinite_merge_inputs_in_order() {
    for (first, second) in incompatible_nudges() {
        let mut queue = EditIntentQueue::default();
        assert_eq!(queue.post(nudge(0, first)), None);
        assert_nudge_bits(queue.post(nudge(0, second)), 0, first);
        assert_nudge_bits(queue.drain(), 0, second);
        assert_eq!(queue.drain(), None);
    }
}
