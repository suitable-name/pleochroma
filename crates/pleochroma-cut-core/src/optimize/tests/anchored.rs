//! Tests for varying `ScaleReference` tiers about a hinge, and for per-tier angle bounds.
//!
//! They check the plane geometry ([`super::super::space`]) checked against the planes
//! `Design::planes_from_solved` really builds, and the candidate builders that use it.

use super::{
    super::{
        OptimizeOptions, candidate, free_tier_indices_with,
        space::{SearchSpace, measure_anchors},
    },
    fixtures::{imported_rbc, pinned_mast, rbc_445},
    stand_ins::{imported, meet_derived, on_each},
};
use crate::design::{Design, mast_through, tier_hinges, tier_plane_ranges};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::MeetConstraint,
    stone_metrics::{SolidStatus, build_solid_mesh},
};
use std::collections::BTreeMap;

/// The search space a run over `design` with `options` would resolve (anchors measured on
/// the design's own solve), and the free tiers it searches.
pub(super) fn space_for(design: &Design, options: &OptimizeOptions) -> (SearchSpace, Vec<usize>) {
    let free = free_tier_indices_with(design, options);
    let solved = design.solve().expect("fixture must solve");
    let planes = design.planes_from_solved(&solved);
    let anchors = measure_anchors(design, options, &free, &solved, &planes);
    (SearchSpace::new(options, anchors), free)
}

/// A real hinge for every movable tier of `design`: the first vertex of the tier's
/// first facet in the solid, so the point lies on that facet's plane exactly like a
/// vertex a front end would pick.
pub(super) fn hinge_points(design: &Design) -> BTreeMap<usize, DVec3> {
    let solved = design.solve().expect("fixture must solve");
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("fixture must close into a solid");
    };
    let ranges = tier_plane_ranges(design, &solved);
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, tier)| candidate::angle_is_variable(tier.angle_deg))
        .filter_map(|(index, _)| {
            let first_plane = ranges[index].start;
            mesh.rings
                .iter()
                .find(|(plane_index, _)| *plane_index == first_plane)
                .and_then(|(_, ring)| ring.first().copied())
                .map(|vertex| (index, vertex))
        })
        .collect()
}

/// The options that let every hinge-carrying tier of `design` vary.
pub(super) fn anchored_options(design: &Design) -> OptimizeOptions {
    OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: hinge_points(design),
        ..OptimizeOptions::default()
    }
}

/// The first facet plane of tier `index` in the solid `design` bounds.
fn first_plane(design: &Design, index: usize) -> (DVec3, f64) {
    let solved = design.solve().expect("design must solve");
    let planes = design.planes_from_solved(&solved);
    let ranges = tier_plane_ranges(design, &solved);
    assert!(
        !ranges[index].is_empty(),
        "tier {index} must contribute a plane"
    );
    planes[ranges[index].start]
}

// --- the geometry ---

#[test]
fn the_fixture_gives_hinges_to_movable_tiers_only() {
    // The stand-in: star, crown main, both breaks and pavilion main are movable; the table
    // (0), the girdle (4) and the culet (7) are not.
    let movable: Vec<usize> = hinge_points(&imported()).into_keys().collect();
    assert_eq!(movable, [1, 2, 3, 5, 6]);

    let Some(design) = imported_rbc() else {
        return;
    };
    let hinges = hinge_points(&design);
    // RBC-445: tiers 0, 1, 4, 5, 6 (pavilion) and 7, 8, 9, 10 (crown) are movable; the
    // table (11) and the two -90 degree girdle facets (2, 3) never are. The later tests
    // lean on tiers 0 and 8.
    assert!(hinges.contains_key(&0) && hinges.contains_key(&8));
    for fixed in [2, 3, 11] {
        assert!(
            !hinges.contains_key(&fixed),
            "tier {fixed} must have no hinge"
        );
    }
}

/// With the angle left alone, a hinge that sits on the facet gives back the mast the
/// facet already has: the convention (side, azimuth, gear index offset) matches the
/// planes the solid is really built from.
#[test]
fn a_hinge_on_the_plane_gives_back_the_tiers_own_mast() {
    on_each(imported(), imported_rbc(), check_hinge_gives_own_mast);
}

fn check_hinge_gives_own_mast(design: &Design) {
    let options = anchored_options(design);
    let (space, free) = space_for(design, &options);
    assert_ne!(free.len(), 0);
    for index in free {
        let mut rewritten = design.clone();
        assert!(
            space.write_angle(&mut rewritten, index, design.tiers[index].angle_deg),
            "tier {index}: the hinge must give a usable mast"
        );
        let mast = pinned_mast(&rewritten, index).abs();
        let expected = pinned_mast(design, index).abs();
        assert!(
            (mast - expected).abs() < 1e-5,
            "tier {index}: hinge mast {mast} differs from the tier's mast {expected}"
        );
    }
}

/// The mast written for a turned anchored tier is `design::mast_through` with the hinge and
/// azimuth that `design::tier_hinges` reports for that tier.
#[test]
fn the_anchored_mast_is_the_retarget_hinge_mast() {
    on_each(imported(), imported_rbc(), check_retarget_hinge_mast);
}

fn check_retarget_hinge_mast(design: &Design) {
    let solved = design.solve().expect("fixture must solve");
    let hinges = tier_hinges(design, &solved);
    let (index, hinge) = hinges
        .iter()
        .find(|(index, _)| candidate::angle_is_variable(design.tiers[**index].angle_deg))
        .map(|(index, hinge)| (*index, *hinge))
        .expect("a movable tier has a hinge");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    options.anchor_hinges.insert(index, hinge.point);
    let (space, free) = space_for(design, &options);
    assert_eq!(free, vec![index]);

    // A smaller magnitude on the tier's own side is a turn.
    let angle_deg = design.tiers[index].angle_deg;
    let turned_deg = angle_deg.signum().mul_add(-1.5, angle_deg);
    let mut turned = design.clone();
    assert!(space.write_angle(&mut turned, index, turned_deg));

    let expected = mast_through(turned_deg, hinge.azimuth_rad, hinge.side, hinge.point);
    assert!(
        (pinned_mast(&turned, index) - expected).abs() < 1e-9,
        "optimizer mast {} differs from mast_through {expected}",
        pinned_mast(&turned, index)
    );
    assert!(
        (expected - pinned_mast(design, index).abs()).abs() > 1e-4,
        "turning 1.5 degrees must move the mast"
    );
}

/// The point of the whole feature: turn a tier, and its first facet still passes
/// through the hinge, with the mast moved to make it so.
#[test]
fn turning_an_anchored_tier_keeps_its_first_facet_on_the_hinge() {
    on_each(imported(), imported_rbc(), check_turn_keeps_hinge);
}

fn check_turn_keeps_hinge(design: &Design) {
    let options = anchored_options(design);
    let (space, free) = space_for(design, &options);
    assert_ne!(free.len(), 0);

    for &index in &free {
        let hinge = options.anchor_hinges[&index];
        let original_mast = pinned_mast(design, index);
        let turned_deg = design.tiers[index].angle_deg
            + if design.tiers[index].angle_deg > 0.0 {
                -1.5
            } else {
                1.5
            };
        let mut turned = design.clone();
        assert!(space.write_angle(&mut turned, index, turned_deg));
        assert_eq!(turned.tiers[index].angle_deg, turned_deg);

        let new_mast = pinned_mast(&turned, index);
        assert!(
            (new_mast - original_mast).abs() > 1e-4,
            "tier {index}: turning 1.5 degrees must move the mast ({original_mast} -> {new_mast})"
        );
        let (normal, offset) = first_plane(&turned, index);
        assert!(
            (normal.dot(hinge) - offset).abs() < 1e-5,
            "tier {index}: the turned facet must still pass through its hinge \
             (n.hinge {} vs offset {offset})",
            normal.dot(hinge)
        );
    }
}

#[test]
fn a_tier_without_a_hinge_keeps_its_mast_when_its_angle_is_written() {
    // The stand-in's star and RBC-445's tier 8 are meet-derived.
    on_each(
        (meet_derived(), 1, 17.5),
        rbc_445().map(|design| (design, 8, 27.5)),
        check_write_without_hinge,
    );
}

/// A meet-derived tier without a hinge: `write_angle` sets the angle and nothing else.
fn check_write_without_hinge((design, tier, angle_deg): &(Design, usize, f64)) {
    let (tier, angle_deg) = (*tier, *angle_deg);
    assert!(!matches!(
        design.tiers[tier].constraint,
        MeetConstraint::ScaleReference(_)
    ));
    assert_ne!(design.tiers[tier].angle_deg, angle_deg);
    let space = SearchSpace::default();
    let mut moved = design.clone();
    assert!(space.write_angle(&mut moved, tier, angle_deg));
    assert_eq!(moved.tiers[tier].angle_deg, angle_deg);
    assert_eq!(moved.tiers[tier].constraint, design.tiers[tier].constraint);
}

#[test]
fn a_hinge_behind_the_plane_gives_no_mast() {
    on_each(
        (imported(), 2),
        imported_rbc().map(|design| (design, 7)),
        check_hinge_behind_plane,
    );
}

/// For a crown tier, a point far below the girdle is behind its plane.
fn check_hinge_behind_plane((design, tier): &(Design, usize)) {
    let tier = *tier;
    assert!(design.tiers[tier].angle_deg > 0.0, "a crown tier");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    options
        .anchor_hinges
        .insert(tier, DVec3::new(0.0, -5.0, 0.0));
    let (space, free) = space_for(design, &options);
    assert_eq!(free, vec![tier]);
    let mut moved = design.clone();
    assert!(!space.write_angle(&mut moved, tier, 30.0));

    // A hinge that is not a finite point never frees the tier at all.
    options
        .anchor_hinges
        .insert(tier, DVec3::new(f64::NAN, 0.0, 0.0));
    assert_eq!(free_tier_indices_with(design, &options).len(), 0);
}

#[test]
fn a_cheater_offset_turns_the_normal_with_the_planes() {
    on_each(
        (imported(), 5),
        imported_rbc().map(|design| (design, 0)),
        check_cheater_offset,
    );
}

/// `tier` is a pavilion main.
fn check_cheater_offset((start, tier): &(Design, usize)) {
    let tier = *tier;
    let mut design = start.clone();
    design.cheater_offsets_deg.insert(tier, 2.0);
    let options = anchored_options(&design);
    assert!(
        options.anchor_hinges.contains_key(&tier),
        "the tier keeps a facet after a small turn"
    );
    let (space, free) = space_for(&design, &options);
    assert!(free.contains(&tier));
    let mut rewritten = design.clone();
    assert!(space.write_angle(&mut rewritten, tier, design.tiers[tier].angle_deg));
    assert!(
        (pinned_mast(&rewritten, tier).abs() - pinned_mast(&design, tier).abs()).abs() < 1e-5,
        "the hinge of a rotated facet must give the facet's own mast back"
    );
}

// --- candidate building ---

#[test]
fn select_candidate_directions_recomputes_the_mast_of_an_anchored_tier() {
    on_each(
        (imported(), 5),
        imported_rbc().map(|design| (design, 0)),
        check_directions_recompute_mast,
    );
}

fn check_directions_recompute_mast((design, index): &(Design, usize)) {
    let index = *index;
    let options = anchored_options(design);
    let (space, free) = space_for(design, &options);
    assert!(free.contains(&index), "the tier is an anchored variable");
    let original_deg = design.tiers[index].angle_deg;

    let survivors =
        candidate::select_candidate_directions(design, index, original_deg, 1.0, &space);
    assert_eq!(survivors.len(), 2, "a one degree step is safe both ways");
    let hinge = options.anchor_hinges[&index];
    for (deg, candidate_design) in &survivors {
        assert_eq!(candidate_design.tiers[index].angle_deg, *deg);
        let (normal, offset) = first_plane(candidate_design, index);
        assert!((normal.dot(hinge) - offset).abs() < 1e-5);
        assert!(
            (pinned_mast(candidate_design, index) - pinned_mast(design, index)).abs() > 1e-4,
            "the mast must follow the angle"
        );
    }
}

#[test]
fn build_free_angle_candidate_moves_masts_with_angles_and_leaves_other_tiers_alone() {
    // A crown and a pavilion tier: the two mains.
    on_each(
        (imported(), [2, 5]),
        imported_rbc().map(|design| (design, [0, 8])),
        check_built_candidate,
    );
}

fn check_built_candidate((design, pair): &(Design, [usize; 2])) {
    let mut options = anchored_options(design);
    options
        .anchor_hinges
        .retain(|index, _| pair.contains(index));
    let (space, free) = space_for(design, &options);
    assert_eq!(free, pair);
    let reference: Vec<f64> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
    let angles: Vec<f64> = reference.iter().map(|&a| a + 0.5).collect();
    // One tier is a pavilion tier (negative), one a crown tier: +0.5 stays on each side.
    let built = candidate::build_free_angle_candidate(design, &free, &reference, &angles, &space)
        .expect("a half degree nudge is safe");
    for (index, tier) in design.tiers.iter().enumerate() {
        if free.contains(&index) {
            assert_ne!(built.tiers[index].constraint, tier.constraint);
        } else {
            assert_eq!(built.tiers[index], *tier, "tier {index} must be untouched");
        }
    }
}

// --- angle bounds ---

fn bounded_space(tier: usize, low: f64, high: f64) -> SearchSpace {
    let mut options = OptimizeOptions::default();
    options.angle_bounds.insert(tier, (low, high));
    SearchSpace::new(&options, BTreeMap::new())
}

#[test]
fn a_step_that_overshoots_the_bounds_is_clamped_to_the_edge() {
    on_clamp_cases(|design, tier, angle| {
        // +/-2 would leave the range of half a degree either side.
        let (low, high) = (angle - 0.5, angle + 0.5);
        let mut degs = clamped_steps(design, tier, angle, (low, high));
        degs.sort_by(f64::total_cmp);
        assert_eq!(degs, vec![low, high]);
    });
}

/// A crown tier and its angle: the stand-in's upper girdle, RBC-445's tier 8 ("B").
fn on_clamp_cases(check: impl Fn(&Design, usize, f64)) {
    on_each(
        (meet_derived(), 3, 41.0),
        rbc_445().map(|design| (design, 8, 29.0)),
        |(design, tier, angle)| {
            assert_eq!(design.tiers[*tier].angle_deg, *angle);
            check(design, *tier, *angle);
        },
    );
}

/// The angles a step of 2 degrees either way proposes for `tier` inside `bounds`.
fn clamped_steps(design: &Design, tier: usize, angle: f64, bounds: (f64, f64)) -> Vec<f64> {
    let space = bounded_space(tier, bounds.0, bounds.1);
    candidate::select_candidate_directions(design, tier, angle, 2.0, &space)
        .iter()
        .map(|(deg, _)| *deg)
        .collect()
}

#[test]
fn a_step_that_clamps_back_onto_the_tier_is_dropped() {
    on_clamp_cases(|design, tier, angle| {
        // The lower bound IS the current angle: the minus step clamps to where the tier
        // already is, so only the plus step is a move.
        let degs = clamped_steps(design, tier, angle, (angle, angle + 2.0));
        assert_eq!(degs, vec![angle + 2.0]);
    });
}

#[test]
fn two_steps_that_clamp_to_the_same_angle_are_one_candidate() {
    on_clamp_cases(|design, tier, angle| {
        // The tier is below the allowed range: both steps clamp to its lower edge.
        let degs = clamped_steps(design, tier, angle, (angle + 4.0, angle + 6.0));
        assert_eq!(degs, vec![angle + 4.0]);
    });
}

#[test]
fn reversed_or_non_finite_bounds_are_read_sensibly() {
    let reversed = bounded_space(8, 29.5, 28.5);
    assert!(reversed.contains(8, 29.0));
    assert!(!reversed.contains(8, 30.0));
    let broken = bounded_space(8, f64::NAN, 29.5);
    assert!(broken.contains(8, 100.0), "a non-finite pair is ignored");
    assert_eq!(broken.clamp(8, 100.0), 100.0);
}

#[test]
fn a_polish_point_outside_the_bounds_is_rejected_not_clamped() {
    let stand_in = PolishCase {
        design: meet_derived(),
        free: [1, 3],
        reference: [15.0, 41.0],
        bounds: (40.8, 41.2),
        inside: [15.2, 41.1],
        outside: [15.2, 41.3],
    };
    let library = rbc_445().map(|design| PolishCase {
        design,
        free: [8, 9],
        reference: [29.0, 28.1],
        bounds: (27.9, 28.3),
        inside: [29.2, 28.2],
        outside: [29.2, 28.4],
    });
    on_each(stand_in, library, check_polish_bounds);
}

/// Two free tiers at `reference`, the second one bounded.
struct PolishCase {
    design: Design,
    free: [usize; 2],
    reference: [f64; 2],
    bounds: (f64, f64),
    inside: [f64; 2],
    outside: [f64; 2],
}

fn check_polish_bounds(case: &PolishCase) {
    assert_eq!(
        case.free.map(|tier| case.design.tiers[tier].angle_deg),
        case.reference
    );
    let mut options = OptimizeOptions::default();
    options.angle_bounds.insert(case.free[1], case.bounds);
    let space = SearchSpace::new(&options, BTreeMap::new());
    let build = |angles: &[f64]| {
        candidate::build_free_angle_candidate(
            &case.design,
            &case.free,
            &case.reference,
            angles,
            &space,
        )
    };
    assert!(build(&case.inside).is_some());
    assert!(
        build(&case.outside).is_none(),
        "past the second tier's upper bound"
    );
}

/// The solver reads a pinned depth by its magnitude, so a depth stored with a negative sign
/// is the same depth and the projection of the unchanged design still succeeds.
#[test]
fn a_pinned_depth_stored_with_a_negative_sign_still_projects() {
    on_each(imported(), imported_rbc(), check_negative_depth);
}

fn check_negative_depth(start: &Design) {
    let mut design = start.clone();
    let options = anchored_options(&design);
    let movable = *free_tier_indices_with(&design, &options)
        .first()
        .expect("the fixture has a movable tier");
    let mast = pinned_mast(&design, movable);
    design.tiers[movable].constraint = MeetConstraint::ScaleReference(-mast);

    let projected = super::super::project_preserved_design(&design, &design, &options, None)
        .expect("a negated pinned depth is the same depth");
    assert_eq!(
        projected.tiers[movable].constraint,
        MeetConstraint::ScaleReference(-mast),
        "an untouched depth keeps its stored value"
    );
}

/// A free tier whose start angle lies outside its own range would fail every projection
/// of the unchanged design; the request is made usable first (the range widened to hold the
/// start), after which the unchanged design projects.
#[test]
fn a_start_angle_outside_its_range_still_projects_once_the_request_is_made_usable() {
    on_each(imported(), imported_rbc(), check_start_outside_range);
}

fn check_start_outside_range(design: &Design) {
    let mut options = anchored_options(design);
    let movable = *free_tier_indices_with(design, &options)
        .first()
        .expect("the fixture has a movable tier");
    let start = design.tiers[movable].angle_deg;
    options
        .angle_bounds
        .insert(movable, (start + 1.0, start + 2.0));

    let usable = options.sanitised_for(design);
    assert_eq!(usable.angle_bounds[&movable], (start, start + 2.0));
    let projected = super::super::project_preserved_design(design, design, &usable, None)
        .expect("the unchanged design projects once the range holds its start angle");
    assert_eq!(
        projected.tiers[movable].angle_deg.to_bits(),
        start.to_bits(),
        "the unchanged tier keeps its angle"
    );
}

/// A tier is never stepped onto the angle that freezes it (89.5): the safe test and the
/// variable test share the bound.
#[test]
fn the_safe_angle_and_the_variable_angle_share_the_vertical_bound() {
    let bound = candidate::MAX_SAFE_CANDIDATE_ANGLE_DEG;
    assert!(!candidate::angle_is_variable(bound));
    assert!(!candidate::candidate_angle_is_safe(87.5, bound));
    assert!(candidate::candidate_angle_is_safe(87.5, bound - 0.01));
    assert!(candidate::angle_is_variable(bound - 0.01));
}
