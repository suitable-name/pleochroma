//! The variables of a projection: which depths move, what the seed restores and how a
//! normalized depth becomes a pinned mast again.
use super::{FeasibleSpace, leaves_trust_region, movable_masts};
use crate::{
    ConstraintTier, Design, OptimizeOptions, PreformSpec, ScheduleMeta, TierTarget,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optimize::space::{MIN_HINGE_MAST, SearchSpace},
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A pinned tier of the tests' octahedron.
fn tier(name: &str, angle_deg: f64, indices: Vec<f64>) -> ConstraintTier {
    ConstraintTier {
        name: name.to_owned(),
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// An octahedron cut from a block of four: the crown facets `C0` to `C3` (tiers 0 to 3) and the
/// pavilion `P` (tier 4), all at 45 degrees and pinned 0.5 from the center. Every apex and
/// corner is `0.5 * sqrt(2)` from the center, so the stone is `sqrt(2)` across.
pub(super) fn octahedron() -> Design {
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(&format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P", -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let mut design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    design.ensure_tier_ids();
    design
}

/// The octahedron stretched by 1.04 along the axis, which keeps every meet: each slope's
/// tangent grows by the factor and each pin follows.
pub(super) fn stretched(design: &Design) -> Design {
    let mut proposed = design.clone();
    for tier in &mut proposed.tiers {
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / 1.04);
        tier.angle_deg = (theta.tan() * 1.04)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    proposed
}

/// The feasible space of `original` with the given free angles and movable depths.
pub(super) fn feasible(original: &Design, free: Vec<usize>, masts: Vec<usize>) -> FeasibleSpace {
    FeasibleSpace {
        baseline: Arc::new(MeetPreservationBaseline::capture(original).expect("captures")),
        free,
        masts,
        policy: PreservationPolicy::OPTIMIZE,
        turn_request: None,
    }
}

/// A search space without hinges, with the angle `bounds`.
pub(super) fn space(bounds: &[(usize, (f64, f64))]) -> SearchSpace {
    let options = OptimizeOptions {
        angle_bounds: bounds.iter().copied().collect(),
        ..OptimizeOptions::default()
    };
    SearchSpace::new(&options, BTreeMap::new())
}

fn pin(design: &Design, index: usize) -> f64 {
    let MeetConstraint::ScaleReference(mast) = design.tiers[index].constraint else {
        panic!("tier {index} is pinned");
    };
    mast
}

fn set_pin(design: &mut Design, index: usize, mast: f64) {
    design.tiers[index].constraint = MeetConstraint::ScaleReference(mast);
}

/// The guard of the line search against rounding. A point on the edge of the region is
/// inside, one step past it or a value that is not finite is outside.
#[test]
fn the_trust_region_ends_just_past_its_edge() {
    let origin = [0.0, 0.0];
    let limits = [5.0, 0.125];
    for inside in [[5.0, 0.125], [-5.0, -0.125], [0.0, 0.0]] {
        assert!(
            !leaves_trust_region(&inside, &origin, &limits),
            "{inside:?}"
        );
    }
    for outside in [
        [5.0_f64.next_up(), 0.0],
        [0.0, (-0.125_f64).next_down()],
        [f64::NAN, 0.0],
        [0.0, f64::INFINITY],
    ] {
        assert!(
            leaves_trust_region(&outside, &origin, &limits),
            "{outside:?}"
        );
    }
}

/// Exactly the pinned tiers with a hinge or a flat pin move; a girdle, a non-finite
/// angle, a flat meet tier, an unselected tier and a target tier stay. Fails when any of those
/// filters is dropped.
#[test]
fn the_movable_depths_follow_anchoring_reference_girdle_selection_and_target() {
    let mut design = octahedron();
    // 5: table, 6: flat meet tier, 7 and 8: girdle walls, 9: broken angle, 10: culet.
    for (name, angle) in [
        ("T", 0.0),
        ("M", 0.0),
        ("G", 90.0),
        ("H", -90.0),
        ("N", f64::NAN),
        ("K", -0.0),
    ] {
        design.tiers.push(tier(name, angle, vec![0.0]));
    }
    design.tiers[6].constraint = MeetConstraint::MeetExisting;
    design.ensure_tier_ids();
    let mut options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: (0..design.tiers.len()).map(|i| (i, DVec3::ONE)).collect(),
        ..OptimizeOptions::default()
    };
    assert_eq!(movable_masts(&design, &options), [0, 1, 2, 3, 4, 5, 10]);

    // Without hinges only the flat pins move.
    options.anchor_hinges.clear();
    assert_eq!(movable_masts(&design, &options), [5, 10]);
    options.anchor_hinges = (0..design.tiers.len()).map(|i| (i, DVec3::ONE)).collect();

    options.only_tiers = Some(BTreeSet::from([1, 5, 6, 7, 9]));
    assert_eq!(movable_masts(&design, &options), [1, 5]);
    options.only_tiers = None;

    for target in [2, 5] {
        let id = design.tier_ids[target];
        design.tier_targets.insert(id, TierTarget::DepthMm(2.0));
    }
    assert_eq!(movable_masts(&design, &options), [0, 1, 3, 4, 10]);

    options.vary_anchored = false;
    assert_eq!(movable_masts(&design, &options), [] as [usize; 0]);
}

/// The seed resets locked angles and pins, keeps free ones and settles the relation
/// follower from the restored driver. Fails when a locked perturbation survives or the
/// follower keeps the proposed angle.
#[test]
fn the_seed_restores_locked_data_and_settles_followers() {
    let mut original = octahedron();
    let relation = original.parse_relation("[C0] + 1.5").expect("a relation");
    let follower = original.tier_ids[1];
    original.tier_relations.insert(follower, relation);
    original.tiers[1].angle_deg = 46.5;
    let mut proposed = original.clone();
    proposed.tiers[0].angle_deg = 44.0;
    proposed.tiers[1].angle_deg = 50.0;
    proposed.tiers[2].angle_deg = 47.0;
    proposed.tiers[4].angle_deg = -44.0;
    set_pin(&mut proposed, 2, 0.6);
    set_pin(&mut proposed, 4, 0.55);

    let seed = feasible(&original, vec![0], vec![4])
        .seeded(&proposed)
        .expect("settles");
    let angles: Vec<f64> = seed.tiers.iter().map(|t| t.angle_deg).collect();
    assert_eq!(angles, [44.0, 45.5, 45.0, 45.0, -45.0]);
    let masts: Vec<f64> = (0..5).map(|i| pin(&seed, i)).collect();
    assert_eq!(masts, [0.5, 0.5, 0.5, 0.5, 0.55]);

    // With the driver locked it is restored first, and the follower follows the restored one.
    let seed = feasible(&original, Vec::new(), Vec::new())
        .seeded(&proposed)
        .expect("settles");
    assert_eq!(seed.tiers[0].angle_deg.to_bits(), 45.0_f64.to_bits());
    assert_eq!(seed.tiers[1].angle_deg.to_bits(), 46.5_f64.to_bits());

    // A free driver that takes the follower to 90 degrees cannot be settled.
    proposed.tiers[0].angle_deg = 88.5;
    assert!(
        feasible(&original, vec![0], Vec::new())
            .seeded(&proposed)
            .is_none()
    );
}

/// A depth variable is the pin's magnitude over the stone's extent, `sqrt(2)`, and comes
/// back with the source's sign; an unmoved one keeps its bits. Fails for unscaled masts, a
/// lost sign, or a round trip that rewrites the last bit.
#[test]
fn depths_round_trip_through_a_non_unit_scale() {
    let mut original = octahedron();
    set_pin(&mut original, 4, -0.5);
    let feasible = feasible(&original, vec![0], vec![1, 4]);
    let scale = feasible.baseline.scale();
    assert!((scale - std::f64::consts::SQRT_2).abs() < 1e-6, "{scale}");
    let x = feasible.parameters(&original).expect("pinned");
    assert_eq!(x.len(), 3);
    assert_eq!(x[0].to_bits(), 45.0_f64.to_bits());
    let normalized = 0.5 / std::f64::consts::SQRT_2;
    assert!((x[1] - normalized).abs() < 1e-6 && (x[2] - normalized).abs() < 1e-6);

    // A pin whose normalized round trip is not exact. The pins searched span 0.5 to 1.5: in
    // some stretches every pin survives (where `scale` times half a unit in the last place of
    // the quotient stays under half a unit of the pin), and which ones depends on the last
    // bits of the scale.
    let inexact = (1..100_000)
        .map(|k| f64::from(k).mul_add(1e-5, 0.5))
        .find(|m| ((m / scale) * scale).to_bits() != m.to_bits())
        .expect("premise: some pin does not survive the round trip");
    let mut base = original.clone();
    set_pin(&mut base, 1, inexact);
    let values = feasible.parameters(&base).expect("pinned");
    let same = feasible
        .materialize(&base, &values, &space(&[]))
        .expect("buildable");
    assert_eq!(pin(&same, 1).to_bits(), inexact.to_bits());
    assert_eq!(same, base);

    let moved = 0.6 / std::f64::consts::SQRT_2;
    let next = feasible
        .materialize(&original, &[45.0, moved, moved], &space(&[]))
        .expect("buildable");
    assert!((pin(&next, 1) - 0.6).abs() < 1e-6, "{}", pin(&next, 1));
    assert!((pin(&next, 4) + 0.6).abs() < 1e-6, "{}", pin(&next, 4));
    let solved = next.solve().expect("solves");
    assert!((solved[1].mast.abs() - 0.6).abs() < 1e-6);
    assert_eq!(next.tiers[0], original.tiers[0]);
}

/// Each unusable depth is refused on its own, and a depth variable needs a pin in both
/// the base and the source. Fails when a mast guard is dropped.
#[test]
fn unusable_depths_are_refused() {
    let original = octahedron();
    let pinned = feasible(&original, Vec::new(), vec![3]);
    let space = space(&[]);
    let build = |base: &Design, mast: f64| pinned.materialize(base, &[mast], &space);
    assert!(
        build(&original, MIN_HINGE_MAST.next_up()).is_some(),
        "control"
    );
    for mast in [MIN_HINGE_MAST, 0.0, -0.1, f64::NAN, f64::INFINITY, f64::MAX] {
        assert_eq!(build(&original, mast), None, "mast {mast}");
    }

    let mut adopted = original.clone();
    adopted.tiers[3].constraint = MeetConstraint::MeetExisting;
    assert_eq!(build(&adopted, 0.4), None, "the base has no pin");
    assert_eq!(pinned.parameters(&adopted), None);

    let meet_source = feasible(&adopted, Vec::new(), vec![3]);
    assert_eq!(
        meet_source.materialize(&original, &[0.4], &space),
        None,
        "the source has no pin to take the sign from"
    );

    // A source that stores a zero mast behind a target has no sign to give.
    let mut tiers = ConstraintTier::standard_round_brilliant();
    tiers.truncate(6);
    let mut pointed = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    pointed.ensure_tier_ids();
    set_pin(&mut pointed, 5, 0.0);
    let id = pointed.tier_ids[5];
    pointed.tier_targets.insert(id, TierTarget::CenterPoint);
    let zero = feasible(&pointed, Vec::new(), vec![5]);
    assert_eq!(zero.materialize(&pointed, &[0.4], &space), None);
}

/// An angle variable is refused outside its bounds, past 89.5 degrees, at zero, when
/// not finite and across the girdle from the SOURCE angle. Fails when a safety test is read
/// from the base instead or dropped.
#[test]
fn unsafe_and_out_of_bounds_angles_are_refused() {
    let original = octahedron();
    let free = feasible(&original, vec![0], Vec::new());
    let unbounded = space(&[]);
    assert!(free.materialize(&original, &[89.4], &unbounded).is_some());
    for angle in [89.5, 0.0, -0.0, -45.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            free.materialize(&original, &[angle], &unbounded),
            None,
            "angle {angle}"
        );
    }
    let mut flipped = original.clone();
    flipped.tiers[0].angle_deg = -45.0;
    assert_eq!(free.materialize(&flipped, &[-44.0], &unbounded), None);

    let bounded = space(&[(0, (44.0, 46.0))]);
    assert!(free.materialize(&original, &[46.0], &bounded).is_some());
    for angle in [43.999, 46.001, f64::NAN] {
        assert_eq!(free.materialize(&original, &[angle], &bounded), None);
    }
}
