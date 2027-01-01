//! Tiers that follow a relation keep following it through the retarget check.

use super::*;
use crate::retarget::test_fixtures::brilliant_with_a_follower;

#[test]
fn a_follower_turns_with_its_leader_through_the_check() {
    let (design, main, lower) = brilliant_with_a_follower();
    let target = target_at(1.7681);
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target, crown, &[]);
    let result = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert_eq!(
        result.validity.status,
        ValidityStatus::Valid,
        "{}",
        result.validity.headline()
    );
    let candidate = result
        .candidate
        .as_ref()
        .expect("a valid check carries its candidate");

    // The leader turned...
    assert_ne!(
        candidate.tiers[main].angle_deg.to_bits(),
        design.tiers[main].angle_deg.to_bits(),
        "the Pavilion Main turns in this shift"
    );
    // ...and the follower turned with it: its candidate angle differs from the design's and
    // is the one the relation gives.
    assert_ne!(
        candidate.tiers[lower].angle_deg.to_bits(),
        design.tiers[lower].angle_deg.to_bits(),
        "the follower turns with its leader"
    );
    let updates = candidate
        .evaluate_relations()
        .expect("the candidate's relations read");
    assert!(
        updates.iter().any(|&(index, _)| index == lower),
        "the follower is a driven tier: {updates:?}"
    );
    for (index, angle) in updates {
        assert_eq!(
            candidate.tiers[index].angle_deg.to_bits(),
            angle.to_bits(),
            "tier {index} already carries the angle its relation gives"
        );
    }
}

#[test]
fn a_failed_relation_measures_only_the_requested_original_columns() {
    use crate::retarget::metrics::reference::{canonical_column, count_columns};

    let (design, main, _) = brilliant_with_a_follower();
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan =
        plan_for(&design, &target_at(1.7681), crown, &[]).with_angles(&design, &[(main, -89.0)]);
    assert!(plan.relation_error.is_some());
    let current = resolved(&MaterialSelection {
        name: Some("Diamond".into()),
        ..MaterialSelection::none()
    });
    cached_analysis::stop_before_columns(&CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        girdle: None,
        metrics: MetricsRequest::Measure,
    });
    let target = plan.target.material().expect("optical target");
    let run = |metrics| {
        count_columns(|| {
            check_retarget(&CheckInputs {
                design: &design,
                plan: &plan,
                current_gem: Some(&current),
                girdle: None,
                metrics,
            })
        })
    };
    let (skipped, skipped_count) = run(MetricsRequest::Skip);
    assert_eq!(skipped_count, 0);
    assert_eq!(skipped.metrics, RetargetMetrics::default());
    assert!(matches!(
        skipped.validity.reasons.as_slice(),
        [InvalidReason::RelationFails(_)]
    ));
    assert!(skipped.candidate.is_none());
    assert!(skipped.validated_edit(&design).is_err());

    let (mut measured, measured_count) = run(MetricsRequest::Measure);
    assert_eq!(measured_count, 2);
    let gem_in = |material: &StoneMaterial| {
        let solved = design.solve().expect("the reference stone solves");
        let planes = crate::solve_policy::gpu_planes(&design.planes_from_solved(&solved))
            .expect("the reference planes are usable");
        material.rated(&design, &planes)
    };
    assert_eq!(
        measured.metrics,
        RetargetMetrics {
            current_in_current: Some(canonical_column(&design, &gem_in(&current))),
            current_in_target: Some(canonical_column(&design, &gem_in(target))),
            retargeted_in_target: None,
        }
    );
    measured.metrics = RetargetMetrics::default();
    assert_eq!(measured, skipped);
}
