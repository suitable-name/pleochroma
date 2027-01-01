//! Which tiers are movable and which plane a hinge owns, and the axial stretch with its
//! relations, depths and refusals. Expected planes are worked out here from points and
//! cross products, never read from the code under test.

use super::{
    super::{
        OptimizeOptions, candidate,
        families::axial_preference,
        free_tier_indices_with,
        space::{MIN_HINGE_MAST, SearchSpace, free_tiers_with_anchors, write_hinge_depth},
    },
    fixtures::{brilliant, pinned_mast},
};
use crate::{Design, TierTarget, design::tier_plane_ranges};
use glam::DVec3;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use std::collections::{BTreeMap, BTreeSet};

/// Brilliant tiers: table, star, crown main, upper girdle, girdle, pavilion main, lower
/// girdle, culet.
const STAR: usize = 1;
const CROWN_MAIN: usize = 2;
const UPPER_GIRDLE: usize = 3;
const PAVILION_MAIN: usize = 5;
const LOWER_GIRDLE: usize = 6;
/// The pavilion main's magnitude and pinned depth.
const PAVILION_DEG: f64 = 41.0;
const PAVILION_MAST: f64 = 0.67;
/// The hinge's distance from the axis, along `+z`.
const HINGE_RADIUS: f64 = 1.2;

/// A point on the pavilion main facet at azimuth 90 degrees (index 24), moved `lift` outward
/// along that plane's normal equation. Its residual on that facet is exactly `lift`.
fn hinge(lift: f64) -> DVec3 {
    let (sin_t, cos_t) = PAVILION_DEG.to_radians().sin_cos();
    let height = (sin_t.mul_add(HINGE_RADIUS, -PAVILION_MAST) - lift) / cos_t;
    DVec3::new(0.0, height, HINGE_RADIUS)
}

/// The depth of the pavilion plane at `angle_deg`, azimuth 90 degrees, through `point`:
/// `n . p` with `n = (0, -cos t, sin t)`.
fn depth_through(angle_deg: f64, point: DVec3) -> f64 {
    let (sin_t, cos_t) = angle_deg.abs().to_radians().sin_cos();
    sin_t.mul_add(point.z, -cos_t * point.y)
}

fn solved_of(design: &Design) -> (Vec<SolvedTier>, Vec<(DVec3, f64)>) {
    let solved = design.solve().expect("the fixture solves");
    let planes = design.planes_from_solved(&solved);
    (solved, planes)
}

/// The brilliant with one tier of each kind: tier 2 meets, tier 3 has a target, tier 6
/// follows the pavilion main, tier 1 is pinned with an unusable hinge.
fn mixed() -> Design {
    let mut design = brilliant();
    design.ensure_tier_ids();
    design.tiers[CROWN_MAIN].constraint = MeetConstraint::MeetExisting;
    let target_id = design.tier_ids[UPPER_GIRDLE];
    design
        .tier_targets
        .insert(target_id, TierTarget::DepthMm(2.2));
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("the relation reads");
    let follower = design.tier_ids[LOWER_GIRDLE];
    design.tier_relations.insert(follower, relation);
    design
}

fn mixed_options(vary_anchored: bool, selection: Option<&[usize]>) -> OptimizeOptions {
    let mut anchor_hinges: BTreeMap<usize, DVec3> = [0, 2, 3, 4, 5, 6, 7]
        .into_iter()
        .map(|tier| (tier, hinge(0.0)))
        .collect();
    anchor_hinges.insert(STAR, DVec3::new(f64::NAN, 0.0, 0.0));
    OptimizeOptions {
        vary_anchored,
        anchor_hinges,
        only_tiers: selection.map(|set| set.iter().copied().collect::<BTreeSet<_>>()),
        ..OptimizeOptions::default()
    }
}

/// Fails when a driven, horizontal, vertical, unhinged or unselected tier becomes
/// free, or a target stops overriding the stored constraint.
#[test]
fn free_indices_follow_selection_target_relation_and_hinge() {
    type Row = (bool, Option<&'static [usize]>, &'static [usize]);
    let rows: [Row; 8] = [
        (false, None, &[2]),
        (false, Some(&[5]), &[]),
        (false, Some(&[2, 3]), &[2]),
        (true, None, &[2, 3, 5]),
        (true, Some(&[]), &[]),
        (true, Some(&[0, 1, 4, 6, 7]), &[]),
        (true, Some(&[5, 6, 0]), &[5]),
        (true, Some(&[2, 42]), &[2]),
    ];
    let design = mixed();
    for (vary, selection, expected) in rows {
        let options = mixed_options(vary, selection);
        let found = free_tier_indices_with(&design, &options);
        assert_eq!(found, expected, "vary {vary}, selection {selection:?}");
        if vary && selection.is_none() {
            let mut freed_locked = found;
            freed_locked.insert(0, STAR);
            assert_ne!(freed_locked, expected, "the star has no usable hinge");
        }
    }
}

/// Fails when a tier owns a hinge without anchoring on, with an unusable hinge, or
/// although a target or meet gives its depth.
#[test]
fn only_a_pinned_untargeted_tier_with_a_finite_hinge_is_anchored() {
    let design = mixed();
    let on = mixed_options(true, None);
    let off = mixed_options(false, None);
    for (tier, owned) in [
        (STAR, false),
        (CROWN_MAIN, false),
        (UPPER_GIRDLE, false),
        (PAVILION_MAIN, true),
        // A follower keeps its depth freedom, so its hinge stays usable.
        (LOWER_GIRDLE, true),
        (42, false),
    ] {
        let expected = owned.then(|| hinge(0.0));
        assert_eq!(on.anchored_hinge(&design, tier), expected, "tier {tier}");
        assert_eq!(off.anchored_hinge(&design, tier), None, "tier {tier}");
    }
    // Without a hinge entry the pinned tier is neither anchored nor free.
    let mut missing = on;
    missing.anchor_hinges.remove(&PAVILION_MAIN);
    assert_eq!(missing.anchored_hinge(&design, PAVILION_MAIN), None);
    assert_eq!(
        free_tier_indices_with(&design, &missing),
        [CROWN_MAIN, UPPER_GIRDLE]
    );
}

/// Fails when an anchored tier with nothing to measure stays movable, or takes an
/// unaffected free tier with it.
#[test]
fn an_unmeasurable_anchor_drops_only_its_own_tier() {
    let (solved, planes) = solved_of(&brilliant());
    let design = mixed();
    let options = mixed_options(true, None);
    let measured = |solved: &[SolvedTier], planes: &[(DVec3, f64)]| {
        let (free, anchors) = free_tiers_with_anchors(&design, &options, solved, planes);
        (free, anchors.keys().copied().collect::<Vec<_>>())
    };
    assert_eq!(measured(&solved, &planes), (vec![2, 3, 5], vec![5]));
    // One mast short of one per tier: the solve is not this design's.
    assert_eq!(
        measured(&solved[..solved.len() - 1], &planes),
        (vec![2, 3], Vec::new())
    );
    assert_eq!(measured(&solved, &[]), (vec![2, 3], Vec::new()));
}

/// The anchor space of the pavilion main of the brilliant, turning about `point`.
fn pavilion_space(point: DVec3) -> SearchSpace {
    let design = brilliant();
    let (solved, planes) = solved_of(&design);
    let options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: BTreeMap::from([(PAVILION_MAIN, point)]),
        only_tiers: Some(BTreeSet::from([PAVILION_MAIN])),
        ..OptimizeOptions::default()
    };
    let (free, anchors) = free_tiers_with_anchors(&design, &options, &solved, &planes);
    assert_eq!(free, [PAVILION_MAIN]);
    SearchSpace::new(&options, anchors)
}

/// Fails when the first plane of a multi-plane tier is taken instead of the one with
/// the smallest absolute residual, or when the residual's sign decides. The hinge lies 0.01
/// outside the facet at 90 degrees; every other facet of the tier misses it by more than 0.2
/// with a negative residual.
#[test]
fn a_hinge_takes_the_facet_with_the_smallest_absolute_residual() {
    let design = brilliant();
    let (solved, planes) = solved_of(&design);
    let range = tier_plane_ranges(&design, &solved)[PAVILION_MAIN].clone();
    assert_eq!(range.len(), 8);
    let point = hinge(0.01);
    let residuals: Vec<f64> = planes[range.clone()]
        .iter()
        .map(|&(normal, offset)| normal.dot(point) - offset)
        .collect();
    assert!(residuals[0] < -0.5, "premise: the first facet is far off");
    let near: Vec<usize> = (0..8).filter(|&i| residuals[i].abs() < 0.02).collect();
    assert_eq!(near.len(), 1, "premise: one facet is near: {residuals:?}");
    assert!(planes[range.start + near[0]].0.z > 0.5);
    assert!(residuals.iter().any(|&residual| residual < -1.0));

    let space = pavilion_space(point);
    let mut turned = design;
    assert!(space.write_angle(&mut turned, PAVILION_MAIN, -39.0));
    let mast = pinned_mast(&turned, PAVILION_MAIN);
    assert!(
        (mast - depth_through(-39.0, point)).abs() < 1e-6,
        "mast {mast}"
    );
    let (turned_solved, turned_planes) = solved_of(&turned);
    let turned_range = tier_plane_ranges(&turned, &turned_solved)[PAVILION_MAIN].clone();
    let closest = turned_planes[turned_range]
        .iter()
        .map(|&(normal, offset)| (normal.dot(point) - offset).abs())
        .fold(f64::INFINITY, f64::min);
    assert!(closest < 1e-6, "no turned facet holds the hinge: {closest}");
}

/// The signed angle and depth of the plane `(angle_deg, mast)` after stretching the height by
/// `factor`: three points of the plane are moved and the plane through them is found again.
fn stretched(angle_deg: f64, mast: f64, factor: f64) -> (f64, f64) {
    let side = if angle_deg.is_sign_negative() {
        -1.0
    } else {
        1.0
    };
    let (sin_t, cos_t) = angle_deg.abs().to_radians().sin_cos();
    let normal = DVec3::new(sin_t, side * cos_t, 0.0);
    let first = normal * mast;
    let stretch = |point: DVec3| DVec3::new(point.x, point.y * factor, point.z);
    let q0 = stretch(first);
    let q1 = stretch(first + DVec3::Z);
    let q2 = stretch(first + DVec3::new(-side * cos_t, sin_t, 0.0));
    let cross = (q1 - q0).cross(q2 - q0).normalize();
    let outward = if cross.dot(normal) < 0.0 {
        -cross
    } else {
        cross
    };
    let angle = outward.x.atan2(outward.y.abs()).to_degrees();
    (angle.copysign(angle_deg), outward.dot(q0))
}

fn assert_plane(design: &Design, tier: usize, (angle, mast): (f64, f64)) {
    let actual = design.tiers[tier].angle_deg;
    assert!(
        (actual - angle).abs() < 1e-9,
        "tier {tier}: {actual} / {angle}"
    );
    assert_eq!(actual.is_sign_negative(), angle.is_sign_negative());
    let pinned = pinned_mast(design, tier);
    assert!(
        (pinned - mast).abs() < 1e-9,
        "tier {tier}: {pinned} / {mast}"
    );
}

/// Fails when the normal is transformed like a direction, the depth is not normalised,
/// or the table or culet changes its side. Identity and inverse return the original planes.
#[test]
fn an_axial_stretch_moves_every_plane_and_its_inverse_returns_it() {
    let design = brilliant();
    let factor = 1.25;
    let preferred = axial_preference(&design, factor).expect("a preference");
    for (tier, authored) in design.tiers.iter().enumerate() {
        let mast = pinned_mast(&design, tier);
        assert_plane(
            &preferred,
            tier,
            stretched(authored.angle_deg, mast, factor),
        );
    }
    // By hand: the table's depth is a height, the girdle's a radius.
    assert_plane(&preferred, 0, (0.0, 0.4));
    assert_plane(&preferred, 4, (90.0, 1.0));
    assert_plane(&preferred, 7, (-0.0, 1.1));

    let identity = axial_preference(&design, 1.0).expect("a preference");
    let back = axial_preference(&preferred, factor.recip()).expect("a preference");
    for (tier, authored) in design.tiers.iter().enumerate() {
        let original = (authored.angle_deg, pinned_mast(&design, tier));
        assert_plane(&identity, tier, original);
        assert_plane(&back, tier, original);
    }
    for invalid in [0.0, -0.0, -1.25, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(axial_preference(&design, invalid), None, "{invalid}");
    }
    assert_eq!(design, brilliant());
}

/// The brilliant with `followers` as `(tier, relation, authored angle)`.
fn related(followers: &[(usize, &str, f64)]) -> Design {
    let mut design = brilliant();
    design.ensure_tier_ids();
    for &(tier, text, angle_deg) in followers {
        let relation = design.parse_relation(text).expect("the relation reads");
        let id = design.tier_ids[tier];
        design.tier_relations.insert(id, relation);
        design.tiers[tier].angle_deg = angle_deg;
    }
    design
}

/// Fails when a driven tier keeps the angle of its own plane instead of its relation's,
/// or a targeted tier's stored depth moves.
#[test]
fn targeted_depths_stay_and_driven_angles_follow_their_driver() {
    let mut design = related(&[(LOWER_GIRDLE, "[Pavilion Main] + 10", -51.0)]);
    let id = design.tier_ids[UPPER_GIRDLE];
    design.tier_targets.insert(id, TierTarget::DepthMm(2.2));
    let before = design.clone();
    let preferred = axial_preference(&design, 1.25).expect("a preference");
    assert_eq!(design, before);

    let driver = stretched(-PAVILION_DEG, PAVILION_MAST, 1.25);
    assert_plane(&preferred, PAVILION_MAIN, driver);
    // The follower's own plane would give another angle than the relation does.
    let own = stretched(-51.0, 0.68, 1.25);
    assert!((own.0 - (driver.0 - 10.0)).abs() > 0.1);
    assert_plane(&preferred, LOWER_GIRDLE, (driver.0 - 10.0, own.1));
    assert_plane(
        &preferred,
        UPPER_GIRDLE,
        (stretched(41.0, 0.67, 1.25).0, 0.67),
    );
}

/// Fails when a chain is not followed to its end, or an unsafe follower still yields a
/// design.
#[test]
fn a_relation_chain_settles_and_an_unsafe_one_is_refused() {
    let chain = related(&[
        (UPPER_GIRDLE, "[Crown Main] + 6.5", 41.0),
        (STAR, "[Upper Girdle] - 10", 31.0),
    ]);
    let preferred = axial_preference(&chain, 1.25).expect("a preference");
    let crown = stretched(34.5, 0.59, 1.25).0;
    let upper = preferred.tiers[UPPER_GIRDLE].angle_deg;
    let star = preferred.tiers[STAR].angle_deg;
    assert!((upper - (crown + 6.5)).abs() < 1e-9, "{upper}");
    assert!((star - (crown - 3.5)).abs() < 1e-9, "{star}");

    // 41 + 42.5 = 83.5 is safe; the stretched driver (47.4) puts the follower past 89.5.
    let steep = related(&[(LOWER_GIRDLE, "[Pavilion Main] + 42.5", -83.5)]);
    let before = steep.clone();
    assert!(axial_preference(&steep, 1.0).is_some());
    assert_eq!(axial_preference(&steep, 1.25), None);
    assert_eq!(steep, before);
}

/// Fails when the hinge's new height is ignored or a depth at or behind the axis is
/// written.
#[test]
fn an_anchored_height_change_moves_the_depth_or_writes_nothing() {
    let point = hinge(0.0);
    let space = pavilion_space(point);
    assert_eq!(space.hinge_height(PAVILION_MAIN), Some(point.y));
    assert_eq!(space.hinge_height(CROWN_MAIN), None);
    let design = brilliant();

    let mut lowered = design.clone();
    assert!(space.pin_at_hinge_height(&mut lowered, PAVILION_MAIN, 0.0));
    let mast = pinned_mast(&lowered, PAVILION_MAIN);
    let moved = DVec3::new(point.x, 0.0, point.z);
    assert!(
        (mast - depth_through(-PAVILION_DEG, moved)).abs() < 1e-6,
        "{mast}"
    );

    let mut refused = design.clone();
    assert!(!space.pin_at_hinge_height(&mut refused, PAVILION_MAIN, 2.0));
    assert_eq!(refused, design);
    assert!(space.pin_at_hinge_height(&mut refused, CROWN_MAIN, 2.0));
    assert_eq!(refused, design);

    // At 5 degrees the plane through the hinge lies behind the axis.
    assert!(depth_through(-5.0, point) < 0.0);
    assert_eq!(
        candidate::apply_free_angles(&design, &[PAVILION_MAIN], &[-5.0], &space),
        None
    );
    assert_eq!(design, brilliant());
}

/// Fails when the depth floor becomes inclusive, the stored sign is lost or an unusable
/// stored pin is overwritten.
#[test]
fn a_hinge_depth_is_written_only_above_the_floor_and_keeps_the_sign() {
    let write = |stored: f64, depth: f64| {
        let mut constraint = MeetConstraint::ScaleReference(stored);
        let written = write_hinge_depth(&mut constraint, depth);
        let MeetConstraint::ScaleReference(now) = constraint else {
            panic!("the constraint stays a pin");
        };
        (written, now.to_bits())
    };
    let above = MIN_HINGE_MAST.next_up();
    assert_eq!(write(0.5, above), (true, above.to_bits()));
    assert_eq!(write(-0.5, 0.7), (true, (-0.7_f64).to_bits()));
    for depth in [MIN_HINGE_MAST, 0.0, -0.7, f64::NAN, f64::INFINITY] {
        assert_eq!(write(0.5, depth), (false, 0.5_f64.to_bits()), "{depth}");
    }
    for stored in [0.0, f64::NAN] {
        assert_eq!(write(stored, 0.7), (false, stored.to_bits()));
    }
    let mut meets = MeetConstraint::MeetExisting;
    assert!(!write_hinge_depth(&mut meets, 0.7));
    assert_eq!(meets, MeetConstraint::MeetExisting);
}
