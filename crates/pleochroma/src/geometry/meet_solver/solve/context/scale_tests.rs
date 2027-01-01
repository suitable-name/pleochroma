//! Scale normalisation and physical mast reconstruction at the ends of the `f64` range.

use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_1_SQRT_2, SQRT_2},
};

use super::{
    super::{
        super::{SolvedTier, SolvedTierFacts, solve_meet_points_verified},
        solve_meet_points_with_facts,
    },
    *,
};
use crate::{
    geometry::stone_metrics::ExternalProportions,
    observation::{ObservationReason, ObservationStatus},
};

/// The capped box: girdle half-width `scale`, table and culet at half of it, and a 45 degree
/// crown facet at tooth 0.5 of a 4-tooth gear.
fn box_tiers(girdle: f64, cap: f64, constraint: MeetConstraint) -> Vec<MeetTierInput> {
    use MeetConstraint::ScaleReference;
    let tier = |angle_deg: f64, indices: &[f64], constraint, name: &str| MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: vec![name.to_owned()],
        pick: None,
    };
    vec![
        tier(
            90.0,
            &[0.0, 1.0, 2.0, 3.0],
            ScaleReference(girdle),
            "girdle",
        ),
        tier(0.0, &[], ScaleReference(cap), "table"),
        tier(-0.0, &[], ScaleReference(cap), "culet"),
        tier(45.0, &[0.5], constraint, "P"),
    ]
}

fn scaled_box(scale: f64) -> Vec<MeetTierInput> {
    box_tiers(scale, 0.5 * scale, MeetConstraint::MeetExisting)
}

/// The facet's mast over the box half-width, from the planes: `n = (1/2, 1/sqrt 2, 1/2)` at
/// the first corner below first touch, `(1, -1/2, 1)`.
fn derived() -> f64 {
    0.5_f64.mul_add(-FRAC_1_SQRT_2, 1.0)
}

fn solve(tiers: &[MeetTierInput]) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    solve_meet_points_with_facts(4, tiers, &SolveControl::default()).expect("a small box")
}

fn assert_anchor_bits(solved: &[SolvedTier], tiers: &[MeetTierInput]) {
    for (row, input) in solved.iter().zip(tiers) {
        if let MeetConstraint::ScaleReference(mast) = input.constraint {
            assert_eq!(row.mast.to_bits(), mast.abs().to_bits(), "{row:?}");
            assert_eq!(row.strategy, SolveStrategy::ScaleReference);
        }
    }
}

fn assert_unrepresentable(row: &SolvedTier) {
    assert_eq!(row.strategy, SolveStrategy::Failed, "{row:?}");
    assert!(
        row.detail
            .starts_with("mast is outside the representable scale"),
        "{row:?}"
    );
    assert!(
        row.mast_observation().value.is_none(),
        "not a measured zero"
    );
}

/// The scale is taken from the largest absolute anchor in any order, and from 1 when
/// there is none or all are zero. Fails when the first anchor is used.
#[test]
fn the_scale_comes_from_the_largest_absolute_anchor() {
    let magnitudes = [0.25, -8.0, 3.0];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut tiers = scaled_box(1.0);
        for (tier, pick) in tiers.iter_mut().zip(order) {
            tier.constraint = MeetConstraint::ScaleReference(magnitudes[pick]);
        }
        assert_eq!(
            scale_prior(&tiers).to_bits(),
            8.0_f64.to_bits(),
            "{order:?}"
        );
        assert_eq!(
            SolveContext::new(4, &tiers).scale_norm.to_bits(),
            8.0_f64.to_bits()
        );
    }
    let mut absent = scaled_box(1.0);
    for tier in &mut absent {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    assert_eq!(scale_prior(&absent).to_bits(), 1.0_f64.to_bits());
    for zero in [0.0, -0.0] {
        let zeros = box_tiers(zero, zero, MeetConstraint::MeetExisting);
        assert_eq!(scale_prior(&zeros).to_bits(), 1.0_f64.to_bits());
    }
}

/// The scale rounds to a power of two at `sqrt 2`, through the normal/subnormal
/// transition and down to the smallest subnormal. Fails without the subnormal lift, which
/// leaves every scale below `2^-1022` at `2^-1022`.
#[test]
fn the_reconstruction_scale_rounds_at_the_binary_boundaries() {
    let bits = f64::from_bits;
    let table = [
        (SQRT_2.next_down(), 1.0),
        (SQRT_2, 2.0),
        (f64::MIN_POSITIVE, f64::MIN_POSITIVE),
        (f64::MIN_POSITIVE.next_down(), f64::MIN_POSITIVE),
        // 2^-1060 is 16384 steps of the smallest subnormal; sqrt 2 times it is 23170.475.
        (bits(23_170), bits(16_384)),
        (bits(23_171), bits(32_768)),
        (bits(1), bits(1)),
        (f64::MAX, bits(2046_u64 << 52)),
    ];
    for (prior, expected) in table {
        assert_eq!(
            reconstruction_scale(prior).to_bits(),
            expected.to_bits(),
            "{prior:e}"
        );
    }
}

/// Exact binary rescales, with the rows in another order too, keep strategy, incidence
/// and the proportional mast, and keep the anchors bit for bit.
#[test]
fn representable_binary_rescales_keep_the_solution() {
    let (reference, reference_facts) = solve(&scaled_box(1.0));
    assert!((reference[3].mast - derived()).abs() <= 1e-12);
    for scale in [
        f64::from_bits(1 << 44), // 2^-1030, subnormal with 44 bits
        f64::MIN_POSITIVE,
        2.0_f64.powi(-600),
        0.5,
        8.0,
        2.0_f64.powi(900),
    ] {
        let tiers = scaled_box(scale);
        let (solved, facts) = solve(&tiers);
        assert_anchor_bits(&solved, &tiers);
        assert_eq!(facts, reference_facts, "{scale:e}");
        assert_eq!(solved[3].strategy, reference[3].strategy, "{scale:e}");
        assert!(
            (solved[3].mast / scale - derived()).abs() <= 1e-12,
            "{scale:e}: {}",
            solved[3].mast
        );

        let mut reordered = tiers;
        reordered.swap(0, 2);
        reordered.swap(1, 3);
        let (solved, _) = solve(&reordered);
        assert_anchor_bits(&solved, &reordered);
        assert!(
            (solved[1].mast / scale - derived()).abs() <= 1e-12,
            "{scale:e}: {}",
            solved[1].mast
        );
    }
}

/// A derived mast that loses precision on the way back to a tiny scale fails, and the
/// verified report does not measure or accept it. Fails when the round-trip loss is ignored.
#[test]
fn a_subnormal_derived_mast_that_loses_precision_fails() {
    for scale in [f64::from_bits(2), f64::from_bits(1 << 24)] {
        let tiers = scaled_box(scale);
        let (solved, _) = solve(&tiers);
        assert_anchor_bits(&solved, &tiers);
        assert_unrepresentable(&solved[3]);
        assert_eq!(solved[3].mast.to_bits(), 0.0_f64.to_bits());

        let targets = ExternalProportions {
            hw: Some(0.5),
            ..Default::default()
        };
        let (verified, report) = solve_meet_points_verified(4, &tiers, &targets, &[]);
        assert_anchor_bits(&verified, &tiers);
        assert!(!report.accepted);
        assert_eq!(report.final_score, f64::INFINITY);
        let score = report.scores.final_score;
        let failed = ObservationStatus::Failed(ObservationReason::NonFinite);
        assert_eq!(score.proportions.coverage.status, failed, "{scale:e}");
        assert!(score.proportions.value.is_none());
        assert_eq!(score.masts.status, failed, "{scale:e}");
    }
}

/// Rescaling a finite normalised mast past `f64::MAX` fails instead of publishing an
/// infinity, next to a sibling that still fits.
#[test]
fn a_derived_mast_that_overflows_fails() {
    let fitting = scaled_box(f64::MAX);
    let (solved, _) = solve(&fitting);
    assert_anchor_bits(&solved, &fitting);
    assert!((solved[3].mast / f64::MAX - derived()).abs() <= 1e-12);

    // The stated meet takes the top corner (1, 1/2, 1): 1.35 times f64::MAX.
    let named = MeetConstraint::MeetNamed(vec!["girdle".to_owned(), "table".to_owned()]);
    let tiers = box_tiers(f64::MAX, 0.5 * f64::MAX, named);
    let (solved, _) = solve(&tiers);
    assert_anchor_bits(&solved, &tiers);
    assert_unrepresentable(&solved[3]);
}

/// An anchor that vanishes in the normalised frame invalidates every derived mast, and
/// all anchors keep their bits.
#[test]
fn mixed_extreme_anchors_invalidate_the_derived_masts() {
    let tiers = box_tiers(
        2.0_f64.powi(1000),
        2.0_f64.powi(-1000),
        MeetConstraint::MeetExisting,
    );
    let context = SolveContext::new(4, &tiers);
    let run = context
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("an unused control never cancels");
    assert!(run.invalid_anchor_scale);
    let (solved, _) = solve(&tiers);
    assert_anchor_bits(&solved, &tiers);
    assert_unrepresentable(&solved[3]);
}

/// A normalised zero is a legitimate zero, a positive normalised value that underflows
/// is not, and a zero anchor is a measured zero. Fails when the underflow to zero is accepted.
#[test]
fn an_underflow_is_not_a_zero() {
    let smallest = f64::from_bits(1);
    let tiers = box_tiers(smallest, smallest, MeetConstraint::MeetExisting);
    let context = SolveContext::new(4, &tiers);
    let mut run = context
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("an unused control never cancels");
    assert!(!run.invalid_anchor_scale);
    run.mast[3] = 0.0;
    assert_eq!(context.physical_mast(&run, 3), Some(0.0));
    // Far below the round-trip floor, so only the zero check can refuse it.
    run.mast[3] = 1e-30;
    assert_eq!(context.physical_mast(&run, 3), None);

    let zeros = box_tiers(1.0, 0.0, MeetConstraint::MeetExisting);
    let (solved, _) = solve(&zeros);
    assert_eq!(solved[1], SolvedTier::given(0.0));
    assert_eq!(
        solved[1].mast_observation().value.map(f64::to_bits),
        Some(0.0_f64.to_bits())
    );
}
