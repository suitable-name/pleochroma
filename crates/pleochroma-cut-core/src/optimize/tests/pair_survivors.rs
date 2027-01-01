//! The two directions of a free tier: which survive, what each scores and which is kept.
//!
//! The stone is an octahedron with half-height `h = 0.5 sqrt(2)`: the crown is the pyramid
//! `max(|x|, |z|) + y <= h`, the pavilion tier `P` (index 4) stands at 45 degrees and depth
//! `m = 0.5`. With the pavilion at `t` degrees the two sides meet at `R = (h + m / cos t) /
//! (1 + tan t)` and the volume is `4/3 (h + m / cos t)^3 / (1 + tan t)^2`. In a rough of
//! volume 8 under yield-only weights the score is the unused share, `100 - 12.5 V`.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, OptimizeOptions, candidate,
        space::{SearchSpace, measure_anchors},
    },
    fixtures::yield_only_weights,
    timing_axial::set_serial_pairs,
};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
    preform::PreformSpec,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use std::collections::BTreeMap;

/// The pavilion tier.
const PAVILION: usize = 4;

/// Four crown tiers and the pavilion tier at 45 degrees, depth 0.5, in a 2 x 2 x 2 block.
fn octahedron() -> Design {
    let tier = |name: String, angle_deg, indices| ConstraintTier {
        name,
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P".into(), -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    Design::new(PreformSpec::block(1.0, 1.0, 2.0), meta, tiers)
}

/// The score of the octahedron with its pavilion at `angle_deg`, worked out by hand.
fn expected_score(angle_deg: f64) -> f32 {
    let theta = angle_deg.abs().to_radians();
    let top = 0.5 * std::f64::consts::SQRT_2;
    let reach = top + 0.5 / theta.cos();
    let volume = 4.0 / 3.0 * reach.powi(3) / (1.0 + theta.tan()).powi(2);
    pleochroma::cast::f64_to_f32((-12.5_f64).mul_add(volume, 100.0))
}

fn bounded(low: f64, high: f64) -> SearchSpace {
    let mut options = OptimizeOptions::default();
    options.angle_bounds.insert(PAVILION, (low, high));
    SearchSpace::new(&options, BTreeMap::new())
}

/// The pavilion turns about `(1, 1, 0)`: its depth there is `sin t - cos t`, which is
/// negative below 45 degrees and positive above it.
fn anchored(design: &Design) -> SearchSpace {
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    options
        .anchor_hinges
        .insert(PAVILION, glam::DVec3::new(1.0, 1.0, 0.0));
    let solved = design.solve().expect("the octahedron solves");
    let planes = design.planes_from_solved(&solved);
    let anchors = measure_anchors(design, &options, &[PAVILION], &solved, &planes);
    assert_eq!(anchors.len(), 1, "premise: the pavilion has its anchor");
    SearchSpace::new(&options, anchors)
}

/// What one evaluation of `survivors` found, with the accepted pavilion angles and the number
/// of candidate evaluations this thread made.
struct Seen {
    best: Option<usize>,
    evaluations: usize,
    accepted: Vec<(f64, f32)>,
    calls_here: usize,
}

fn evaluate(
    design: &Design,
    survivors: Vec<(f64, Design)>,
    current_score: f32,
    serial: bool,
) -> Seen {
    let material = GemMaterial::diamond();
    let weights = yield_only_weights();
    let solved = design.solve().expect("the octahedron solves");
    let warnings = candidate::BaselineWarningCounts::count(&check_manufacturability(
        design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let space = SearchSpace::default();
    let ctx = candidate::SearchContext {
        cancel: None,
        material: &material,
        weights: &weights,
        baseline_warnings: &warnings,
        lighting: CANONICAL_LIGHTING_PRESET,
        space: &space,
        guard: None,
        shape_target: None,
        pattern_term: None,
        preform_volume: candidate::preform_volume(design),
        look_gate: None,
        look_badges: None,
    };
    set_serial_pairs(serial);
    let before = candidate::context_evaluations::count();
    let found = candidate::evaluate_survivors(survivors, &ctx, current_score);
    let calls_here = candidate::context_evaluations::count() - before;
    set_serial_pairs(false);
    Seen {
        best: found.best,
        evaluations: found.evaluations,
        accepted: found
            .accepted
            .iter()
            .map(|(design, score)| (design.tiers[PAVILION].angle_deg, *score))
            .collect(),
        calls_here,
    }
}

fn angles(survivors: &[(f64, Design)]) -> Vec<f64> {
    survivors.iter().map(|(deg, _)| *deg).collect()
}

fn accepted_angles(seen: &Seen) -> Vec<f64> {
    seen.accepted.iter().map(|(deg, _)| *deg).collect()
}

fn assert_scores(seen: &Seen) {
    for &(deg, score) in &seen.accepted {
        let expected = expected_score(deg);
        assert!(
            (score - expected).abs() < 1e-3,
            "{deg}: scored {score}, by hand {expected}"
        );
    }
}

/// A start inside, at and against both limits of a bounded tier, identical proposals and
/// a locked tier. Every survivor is one evaluation call and no dropped proposal is counted.
/// Fails when a discarded direction is evaluated or counted.
#[test]
fn every_survivor_of_a_bounded_step_is_evaluated_once_and_no_other() {
    let design = octahedron();
    let cases: [(f64, f64, f64, &[f64]); 6] = [
        (-47.0, -43.0, 1.0, &[-44.0, -46.0]),
        (-45.0, -43.0, 1.0, &[-44.0]),
        (-47.0, -45.0, 1.0, &[-46.0]),
        (-45.5, -44.5, 2.0, &[-44.5, -45.5]),
        (-50.0, -48.0, 1.0, &[-48.0]),
        (-45.0, -45.0, 1.0, &[]),
    ];
    let mut ran = 0;
    for (low, high, step, expected) in cases {
        let space = bounded(low, high);
        let survivors =
            candidate::select_candidate_directions(&design, PAVILION, -45.0, step, &space);
        assert_eq!(angles(&survivors), expected, "bounds {low} to {high}");
        let seen = evaluate(&design, survivors, f32::MAX, true);
        assert_eq!(seen.evaluations, expected.len());
        assert_eq!(seen.calls_here, expected.len());
        assert_eq!(accepted_angles(&seen), expected);
        assert_scores(&seen);
        ran += 1;
    }
    assert_eq!(ran, 6);
}

/// A direction whose anchor write fails is dropped before any evaluation: the depth at
/// 44 degrees is negative, at 46 degrees it is `sin 46 - cos 46`.
#[test]
fn a_failed_anchor_write_leaves_one_survivor() {
    let design = octahedron();
    let space = anchored(&design);
    let survivors = candidate::select_candidate_directions(&design, PAVILION, -45.0, 1.0, &space);
    assert_eq!(angles(&survivors), [-46.0]);
    let MeetConstraint::ScaleReference(depth) = survivors[0].1.tiers[PAVILION].constraint else {
        panic!("the pavilion stays pinned");
    };
    let theta = 46.0_f64.to_radians();
    assert!(
        (depth - (theta.sin() - theta.cos())).abs() < 1e-9,
        "{depth}"
    );
    let seen = evaluate(&design, survivors, f32::MAX, true);
    assert_eq!((seen.evaluations, seen.calls_here), (1, 1));
}

/// The accepted order is `+step` then `-step` whichever scores better, and the best is
/// the one strictly below the current score. Fails when the directions are swapped or when a
/// score equal to the current one counts.
#[test]
fn the_best_index_follows_the_lower_score_and_needs_a_strict_gain() {
    let design = octahedron();
    let both = |step| {
        candidate::select_candidate_directions(
            &design,
            PAVILION,
            -45.0,
            step,
            &SearchSpace::default(),
        )
    };
    assert!(expected_score(-44.0) < expected_score(-46.0), "premise");

    let plus_wins = evaluate(&design, both(1.0), f32::MAX, true);
    assert_eq!(accepted_angles(&plus_wins), [-44.0, -46.0]);
    assert_eq!(plus_wins.best, Some(0));
    assert_scores(&plus_wins);

    let minus_step = evaluate(&design, both(-1.0), f32::MAX, true);
    assert_eq!(accepted_angles(&minus_step), [-46.0, -44.0]);
    assert_eq!(minus_step.best, Some(1));

    let (better, worse) = (plus_wins.accepted[0].1, plus_wins.accepted[1].1);
    let level = evaluate(&design, both(-1.0), better, true);
    assert_eq!(level.best, None, "equal is not a gain");
    assert_eq!(level.accepted.len(), 2, "both are still reported");
    let between = evaluate(&design, both(-1.0), f32::midpoint(better, worse), true);
    assert_eq!(between.best, Some(1));
}

/// Of two equal scores the first is kept. Fails with a last-tie rule.
#[test]
fn the_first_of_equal_scores_is_the_best() {
    let design = octahedron();
    let mut shallower = design.clone();
    shallower.tiers[PAVILION].angle_deg = -44.0;
    let survivors = vec![(-44.0, shallower.clone()), (-44.0, shallower)];
    let seen = evaluate(&design, survivors, f32::MAX, true);
    assert_eq!(seen.accepted.len(), 2);
    assert_eq!(seen.accepted[0].1.to_bits(), seen.accepted[1].1.to_bits());
    assert_eq!(seen.best, Some(0));
}

/// A rejected first direction is counted but is not in the accepted list, so the best
/// index points at the survivor; with both rejected there is no best.
#[test]
fn a_rejected_direction_is_counted_and_skipped_by_the_best_index() {
    let design = octahedron();
    let mut broken = design.clone();
    broken.tiers[PAVILION].angle_deg = f64::NAN;
    let mut steeper = design.clone();
    steeper.tiers[PAVILION].angle_deg = -46.0;

    let seen = evaluate(
        &design,
        vec![(-44.0, broken.clone()), (-46.0, steeper)],
        f32::MAX,
        true,
    );
    assert_eq!((seen.evaluations, seen.calls_here), (2, 2));
    assert_eq!(accepted_angles(&seen), [-46.0]);
    assert_eq!(seen.best, Some(0));

    let none = evaluate(
        &design,
        vec![(-44.0, broken.clone()), (-46.0, broken)],
        f32::MAX,
        true,
    );
    assert_eq!(none.evaluations, 2);
    assert_eq!(none.accepted.len(), 0);
    assert_eq!(none.best, None);
}

/// The two-thread path gives the serial path's order, scores and best. The calling
/// thread's own call count (1, not 2) shows the second ran on its own thread.
#[test]
fn the_two_thread_pair_equals_the_serial_pair() {
    let design = octahedron();
    let pair = |step| {
        candidate::select_candidate_directions(
            &design,
            PAVILION,
            -45.0,
            step,
            &SearchSpace::default(),
        )
    };
    let mut ran = 0;
    for step in [1.0, -1.0] {
        let serial = evaluate(&design, pair(step), f32::MAX, true);
        let parallel = evaluate(&design, pair(step), f32::MAX, false);
        assert_eq!((serial.calls_here, parallel.calls_here), (2, 1));
        assert_eq!(serial.evaluations, parallel.evaluations);
        assert_eq!(serial.best, parallel.best);
        let bits = |seen: &Seen| -> Vec<(u64, u32)> {
            seen.accepted
                .iter()
                .map(|(deg, score)| (deg.to_bits(), score.to_bits()))
                .collect()
        };
        assert_eq!(bits(&serial), bits(&parallel));
        ran += 1;
    }
    assert_eq!(ran, 2);
}
