//! Delivery must check a follower even when the candidate keeps every meet.

use super::*;
use crate::{
    optimize_view::test_support::{GIRDLE_CASES, GIRDLE_REFUSAL, brilliant_with_wall},
    retarget::{
        AnchorChange, RetargetProposal,
        check::RetargetCheck,
        metrics::RetargetMetrics,
        search::selection::{Scores, select},
        validity::{RetargetStrategy, judge_stone, judge_with_facts},
    },
};
use pleochroma_cut_core::{
    MastChange, meet_preservation::PreservationViolation, optimize::materialize_preserved_changes,
};

#[test]
fn checked_rows_keep_the_plan_when_a_pavilion_follower_reaches_the_girdle() {
    let (source, main, lower) = brilliant_with_a_follower();
    let plan = plan_for(&source, &target_at(1.72), CrownShift::fixed(), &[]);
    assert_eq!(plan.relation_error, None);
    assert!(plan.changes_nothing());
    let checked = |driver, follower| {
        let mut delivered = source.clone();
        delivered.tiers[main].angle_deg = driver;
        delivered.tiers[lower].angle_deg = follower;
        assert_eq!(delivered.evaluate_relations().unwrap(), [(lower, follower)]);
        plan.with_checked(&source, &delivered)
    };
    let valid = checked(-88.4999, -89.9999);
    assert_eq!(valid.relation_error, None);
    for (index, angle) in [(main, -88.4999), (lower, -89.9999)] {
        let row = valid
            .rows
            .iter()
            .find(|row| row.tier_index == index)
            .unwrap();
        assert_eq!(row.new_angle, angle);
    }

    let message = "Lower Girdle would come out at 90.00°. A relation must give an angle \
                   greater than 0° and less than 90°, outside the girdle tolerance.";
    let mut refused = plan.clone();
    refused.relation_error = Some(message.into());
    refused.notes.push(message.into());
    assert_eq!(checked(-88.5, -90.0), refused);
    assert_eq!(checked(-88.49995, -89.99995), refused);
}

#[test]
fn an_anchor_edit_rechecks_the_relation_after_materialization() {
    let proposal = RetargetProposal {
        rows: Vec::new(),
        target: target_at(1.72).into(),
        notes: Vec::new(),
    };
    for (angle, text) in GIRDLE_CASES {
        for relation in [None, Some(text)] {
            let (source, expected) = brilliant_with_wall(angle, relation);
            let before = source.clone();
            let index = tier_named(&source, "Table");
            let change = MastChange {
                index,
                from_mast: 0.32,
                to_mast: 0.32001,
            };
            let baseline = MeetPreservationBaseline::capture(&source).unwrap();
            let (delivered, _, count) = materialize_preserved_changes(
                &source,
                &[],
                &[change],
                Some(&baseline),
                PreservationPolicy::RETARGET,
            )
            .expect("the table move preserves all meets");
            assert_eq!(count, 1);
            assert_eq!(delivered, expected);
            assert!(delivered.tier_ids_eq(&expected));

            let anchor = AnchorChange {
                tier_index: index,
                old_mast: change.from_mast,
                new_mast: change.to_mast,
            };
            let edit = apply_with_anchors(&source, &proposal, &[anchor]);
            if relation.is_some() {
                assert_eq!(
                    edit.unwrap_err(),
                    PreservationViolation::Relation(GIRDLE_REFUSAL.into())
                );
            } else {
                let mut applied = source.clone();
                History::new().apply(&mut applied, edit.unwrap()).unwrap();
                assert_eq!(applied, expected);
            }
            assert_eq!(source, before);
            assert!(source.tier_ids_eq(&before));
        }
    }
}

/// A delivered verdict from a producer checking geometry alone. Confirm independently
/// that the full editor judgment has just the relation refusal, or none for a literal.
fn table_delivery(
    angle: f64,
    relation: Option<&str>,
) -> (Design, RetargetCheck, PreservationFacts) {
    let (source, delivered) = brilliant_with_wall(angle, relation);
    let original = analyze(&source, true).expect("the source has a meet baseline");
    let candidate = analyze(&delivered, false);
    let geometry = judge_stone(&source, &original, &candidate);
    assert!(geometry.is_empty(), "{geometry:?}");
    let validity = RetargetValidity::judged(
        &original,
        &candidate,
        geometry,
        RetargetStrategy::AnchoredRefit,
    );
    assert!(validity.allows_apply());
    let (reasons, facts) = judge_with_facts(&source, &original, &candidate);
    if relation.is_some() {
        assert_eq!(
            reasons,
            [InvalidReason::RelationFails(GIRDLE_REFUSAL.into())]
        );
    } else {
        assert!(reasons.is_empty(), "{reasons:?}");
    }
    let check = RetargetCheck {
        anchors: crate::retarget::anchors::mast_differences(&source, &delivered),
        baseline: original.preservation,
        candidate: Some(delivered),
        validity,
        metrics: RetargetMetrics::default(),
    };
    assert_eq!(check.anchors.len(), 1);
    assert_eq!(check.anchors[0].tier_index, tier_named(&source, "Table"));
    assert!(check.allows_apply());
    (
        source,
        check,
        facts.expect("the RETARGET geometry gate accepted the delivery"),
    )
}

#[test]
fn validated_edit_rechecks_a_driven_girdle_despite_an_applicable_verdict() {
    for (angle, text) in GIRDLE_CASES {
        for relation in [None, Some(text)] {
            let (source, check, _) = table_delivery(angle, relation);
            let before = source.clone();
            let edit = check.validated_edit(&source);
            if relation.is_some() {
                assert_eq!(edit.unwrap_err(), GIRDLE_REFUSAL);
            } else {
                let mut applied = source.clone();
                History::new().apply(&mut applied, edit.unwrap()).unwrap();
                assert_eq!(Some(applied), check.candidate);
            }
            assert_eq!(source, before);
            assert!(source.tier_ids_eq(&before));
        }
    }
}

#[test]
fn selection_drops_a_driven_girdle_even_with_cached_preservation_facts() {
    for (angle, text) in GIRDLE_CASES {
        for relation in [None, Some(text)] {
            let (source, check, facts) = table_delivery(angle, relation);
            let baseline = check.baseline.unwrap();
            let delivered = check.candidate.unwrap();
            for preservation in [None, Some(facts)] {
                let candidate = SearchCandidate {
                    preservation,
                    kind: CandidateKind::Optimized,
                    role: None,
                    angles: Vec::new(),
                    anchors: check.anchors.clone(),
                    validity: check.validity.clone(),
                    metrics: check.metrics,
                    numbers: numbers(),
                    design: delivered.clone(),
                };
                let selection = select(
                    vec![candidate],
                    &baseline,
                    Scores {
                        design: 20.0,
                        start: 20.0,
                    },
                    1,
                    false,
                    &AtomicBool::new(false),
                )
                .unwrap();
                assert_eq!(selection.not_scored, 0);
                assert_eq!(selection.not_better, 0);
                assert_eq!(selection.refused, [] as [Vec<InvalidReason>; 0]);
                if relation.is_some() {
                    assert_eq!(selection.offered, [] as [SearchCandidate; 0]);
                } else {
                    assert_eq!(selection.offered.len(), 1);
                    assert_eq!(selection.offered[0].design, delivered);
                    assert_eq!(selection.offered[0].role, Some(CandidateRole::BestOptics));
                }
                assert_eq!(baseline.original(), &source);
                assert!(baseline.original().tier_ids_eq(&source));
            }
        }
    }
}
