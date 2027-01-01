use std::collections::BTreeMap;

use super::{
    super::{
        MAX_PLANES, MeetConstraint, MeetNameResolver, MeetTierInput, NamePartKind, SolveControl,
        SolveError, SolveStrategy, TokenResolution, solve_meet_points_verified_with,
    },
    context::{SolveContext, preparation_work},
    solve_meet_points, solve_meet_points_with, solve_meet_points_with_facts,
};
use crate::geometry::stone_metrics::ExternalProportions;

fn tier(angle_deg: f64, indices: &[f64], constraint: MeetConstraint, name: &str) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: (!name.is_empty())
            .then(|| name.to_owned())
            .into_iter()
            .collect(),
        pick: None,
    }
}

fn capped_box(scale: f64) -> Vec<MeetTierInput> {
    use MeetConstraint::{MeetExisting, ScaleReference};
    vec![
        tier(90.0, &[0.0, 1.0, 2.0, 3.0], ScaleReference(scale), "girdle"),
        tier(0.0, &[], ScaleReference(0.6 * scale), "table"),
        tier(-0.0, &[], ScaleReference(0.6 * scale), "culet"),
        tier(45.0, &[0.5], MeetExisting, ""),
    ]
}

#[test]
fn compound_aliases_preserve_spelling_order_and_their_geometric_corner() {
    use MeetConstraint::{MeetNamed, ScaleReference};
    let mut tiers = vec![
        tier(90.0, &[1.0], ScaleReference(1.0), ""),
        tier(90.0, &[0.0], ScaleReference(1.0), "1"),
        tier(-0.0, &[], ScaleReference(0.6), "2"),
        tier(90.0, &[2.0, 3.0], ScaleReference(1.0), "1-2-G9"),
        tier(0.0, &[], ScaleReference(0.6), "C7"),
        tier(45.0, &[0.5], MeetNamed(vec!["1-2-giRDle".to_owned()]), "X"),
    ];
    let resolver = MeetNameResolver::new(&tiers);
    for token in ["1-2-G1", "1-2-giRDle"] {
        assert_eq!(
            resolver.resolve_token(token),
            TokenResolution::Tiers(vec![1, 2, 0])
        );
    }
    assert_eq!(
        resolver.resolve_token("1-2-g9"),
        TokenResolution::Tiers(vec![3])
    );
    assert_eq!(
        resolver.resolve_token("1-2-CuLeT"),
        TokenResolution::Tiers(vec![1, 2, 2])
    );
    assert_eq!(
        resolver.resolve_token("1-2-G"),
        TokenResolution::Tiers(vec![1, 2, 4])
    );
    assert_eq!(
        resolver.resolve_token("1-2-unknown"),
        TokenResolution::Partial(vec![1, 2])
    );
    assert_eq!(
        resolver.resolve_token("othergirdle"),
        TokenResolution::Unresolved
    );
    let list = resolver.resolve_names(&["1-2-1-PCP-unknown".to_owned()]);
    assert!(!list.fully);
    assert_eq!(list.refs, [1, 2]);
    assert_eq!(
        list.parts.iter().map(|p| p.kind).collect::<Vec<_>>(),
        [
            NamePartKind::Tier(1),
            NamePartKind::Tier(2),
            NamePartKind::Tier(1),
            NamePartKind::Point,
            NamePartKind::Unknown,
        ]
    );
    let (solved, facts) =
        solve_meet_points_with_facts(4, &tiers, &SolveControl::default()).expect("capped box");
    let expected = 0.6_f64.mul_add(-std::f64::consts::FRAC_1_SQRT_2, 1.0);
    assert!((solved[5].mast - expected).abs() <= 1e-12);
    assert_eq!(facts[5].constructive.enforced_named, [0, 1, 2]);
    assert_eq!(facts[5].final_incident_named, [0, 1, 2]);
    assert!(facts[5].used_named && facts[5].final_named_complete);

    tiers[2].angle_deg = -1.0;
    let pointed = MeetNameResolver::new(&tiers);
    let culet = pointed.resolve_names(&["1-2-culet".to_owned()]);
    assert!(culet.fully);
    assert_eq!(culet.refs, [1, 2]);
    assert_eq!(culet.parts[2].kind, NamePartKind::Point);
}

#[test]
fn capped_box_mast_and_provenance_follow_subnanometer_and_binary_scales() {
    let control = SolveControl::default();
    let (baseline, baseline_facts) =
        solve_meet_points_with_facts(4, &capped_box(1.0), &control).expect("baseline capped box");
    let expected = 0.6_f64.mul_add(-std::f64::consts::FRAC_1_SQRT_2, 1.0);
    for scale in [
        1e-12,
        2_f64.powi(-1023),
        2_f64.powi(-600),
        0.5,
        2.0,
        2_f64.powi(1000),
    ] {
        let tiers = capped_box(scale);
        let context = SolveContext::new(4, &tiers);
        let (solved, facts) =
            solve_meet_points_with_facts(4, &tiers, &control).expect("same geometry");
        let run = context
            .run_pipeline(&BTreeMap::default(), &BTreeMap::default(), &control)
            .expect("convergence evidence");
        assert!(run.converged);
        assert_eq!(facts, baseline_facts);
        for (reference, result) in baseline.iter().zip(&solved) {
            assert_eq!(result.strategy, reference.strategy);
            assert!((result.mast / scale - reference.mast).abs() < 1e-12);
        }
        assert!((solved[3].mast / scale - expected).abs() < 1e-12);
    }
    let zero_tiers = capped_box(0.0);
    let zero = SolveContext::new(4, &zero_tiers);
    assert_eq!(zero.scale_norm.to_bits(), 1.0_f64.to_bits());
}

#[test]
fn nonrepresentable_normalized_masts_cannot_be_published_as_solved() {
    use MeetConstraint::ScaleReference;
    let mut tiers = capped_box(1.0);
    let smallest = f64::from_bits(1);
    tiers[0].constraint = ScaleReference(smallest);
    tiers[1].constraint = ScaleReference(smallest);
    tiers[2].constraint = ScaleReference(smallest);
    // The rank-one level (sqrt(3/2) - 0.5) would round to a different, nonzero mast.
    tiers[3].angle_deg = 60.0;
    let solved = solve_meet_points(4, &tiers);
    assert_eq!(solved[0].mast.to_bits(), 1);
    assert_eq!(solved[3].strategy, SolveStrategy::Failed);
    assert!(solved[3].mast_observation().value.is_none());

    tiers[0].constraint = ScaleReference(f64::MAX);
    let solved = solve_meet_points(4, &tiers);
    assert_eq!(solved[0].mast.to_bits(), f64::MAX.to_bits());
    assert_eq!(solved[1].mast.to_bits(), 1);
    assert_eq!(solved[3].strategy, SolveStrategy::Failed);
    assert!(solved[3].mast_observation().value.is_none());
}

#[test]
fn preflight_rejects_before_allocating_normals_or_resolving_names() {
    use MeetConstraint::ScaleReference;
    let count = u32::try_from(MAX_PLANES - 6).expect("small plane cap");
    let instances: Vec<f64> = (0..count).map(f64::from).collect();
    let mut exactly = tier(90.0, &instances, ScaleReference(1.0), "girdle");
    let start = preparation_work();
    let stop = || true;
    let cancelled = SolveControl::with_stop(&stop);
    let targets = ExternalProportions::default();
    assert_eq!(
        solve_meet_points_with(count, std::slice::from_ref(&exactly), &cancelled).unwrap_err(),
        SolveError::Cancelled,
    );
    assert_eq!(
        solve_meet_points_verified_with(
            count,
            std::slice::from_ref(&exactly),
            &targets,
            &[],
            &cancelled
        )
        .unwrap_err(),
        SolveError::Cancelled,
    );
    assert_eq!(preparation_work(), start);

    let filled = solve_meet_points(count, std::slice::from_ref(&exactly));
    assert_eq!(filled[0].mast.to_bits(), 1.0_f64.to_bits());
    let allocated = preparation_work();
    assert_eq!(allocated, (start.0 + instances.len(), start.1));

    exactly.indices.push(f64::from(count));
    assert_eq!(
        solve_meet_points_with(count, std::slice::from_ref(&exactly), &cancelled).unwrap_err(),
        SolveError::TooManyPlanes {
            planes: MAX_PLANES + 1,
            max: MAX_PLANES
        },
    );
    let refused = solve_meet_points(count, &[exactly]);
    assert_eq!(refused[0].strategy, SolveStrategy::ScaleReference);
    assert_eq!(preparation_work(), allocated);
}

#[test]
fn a_long_name_list_polls_cancellation_during_resolution() {
    let mut tiers = capped_box(1.0);
    tiers[3].constraint = MeetConstraint::MeetNamed(vec!["girdle".to_owned(); 10_000]);
    let start = preparation_work();
    let lookups = std::cell::Cell::new(0);
    let abandon = || {
        if preparation_work().1 > start.1 {
            lookups.set(lookups.get() + 1);
        }
        lookups.get() >= 32
    };
    assert_eq!(
        solve_meet_points_with(4, &tiers, &SolveControl::with_stop(&abandon)).unwrap_err(),
        SolveError::Cancelled,
    );
    assert_eq!(lookups.get(), 32);
    assert_eq!(preparation_work(), (start.0 + 7, start.1 + 1));
    let (solved, facts) = solve_meet_points_with_facts(4, &tiers, &SolveControl::default())
        .expect("uncancelled name list");
    assert_eq!(solved[3].strategy, SolveStrategy::DependencyOrder);
    assert_eq!(facts[3].constructive.enforced_named, [0]);
}
