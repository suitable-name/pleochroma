//! Facet shares and the share gate on hand-drawn rings of known area (no solver).

mod limits;
mod order;

use super::*;
use crate::{
    design::{ConstraintTier, ScheduleMeta},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// One pinned tier per `(angle_deg, index)`, each with a single plane of its own.
pub(super) fn design_of(tiers: &[(f64, f64)]) -> Design {
    let tiers = tiers
        .iter()
        .enumerate()
        .map(|(i, &(angle_deg, index))| ConstraintTier {
            angle_deg,
            name: format!("T{i}"),
            indices: vec![index],
            constraint: MeetConstraint::ScaleReference(if angle_deg.abs() >= 90.0 {
                1.0
            } else {
                0.6
            }),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::default(),
        tiers,
    )
}

/// The pinned masts of `design`, without a solve.
pub(super) fn solved_of(design: &Design) -> Vec<SolvedTier> {
    design
        .tiers
        .iter()
        .map(|tier| match tier.constraint {
            MeetConstraint::ScaleReference(mast) => SolvedTier::given(mast),
            _ => unreachable!("every tier of these designs is pinned"),
        })
        .collect()
}

/// The plane index of each tier of `design`; every tier has exactly one plane.
pub(super) fn plane_of_tiers(design: &Design) -> Vec<usize> {
    let solved = solved_of(design);
    let masts = AlignedMasts::new(design, &solved).expect("one mast per tier");
    let ranges = tier_plane_ranges_aligned(design, &masts);
    assert_eq!(ranges.len(), design.tiers.len());
    assert!(
        ranges.iter().all(|range| range.len() == 1),
        "one plane per tier: {ranges:?}"
    );
    ranges.iter().map(|range| range.start).collect()
}

/// A mesh that holds `rings` as `(tier, ring)` and nothing else.
pub(super) fn mesh_of(design: &Design, rings: &[(usize, Vec<DVec3>)]) -> SolidMesh {
    let planes = plane_of_tiers(design);
    SolidMesh {
        rings: rings
            .iter()
            .map(|(tier, ring)| (planes[*tier], ring.clone()))
            .collect(),
        ..SolidMesh::default()
    }
}

/// A ring from plain coordinates.
pub(super) fn ring(points: &[[f64; 3]]) -> Vec<DVec3> {
    points.iter().map(|&p| DVec3::from_array(p)).collect()
}

/// A flat triangle of area `base / 2`, the same seen from above.
pub(super) fn flat(base: f64) -> Vec<DVec3> {
    ring(&[[0.0, 0.0, 0.0], [base, 0.0, 0.0], [0.0, 0.0, 1.0]])
}

/// Proportions that no test of the shares reads.
pub(super) const SHAPE: ShapeMeasures = ShapeMeasures {
    aspect: 1.0,
    table_percent: Some(55.0),
    crown: Some(0.16),
    pavilion: Some(0.43),
    girdle: Some(0.02),
};

fn wrong_share(found: &[Option<f64>], expected: &[Option<f64>]) -> Option<usize> {
    assert_eq!(found.len(), expected.len());
    found
        .iter()
        .zip(expected)
        .position(|(found, expected)| match (found, expected) {
            (Some(a), Some(b)) => (a - b).abs().partial_cmp(&1e-12) != Some(std::cmp::Ordering::Less),
            _ => found != expected,
        })
}

fn assert_shares(found: &[Option<f64>], expected: &[Option<f64>]) {
    assert_eq!(
        wrong_share(found, expected),
        None,
        "found {found:?}, expected {expected:?}"
    );
}

// --- Known ring areas by tier, zone and view ---

/// Two crown, two pavilion and two girdle tiers and one pavilion tier (6) with no facet.
fn zoned_design() -> Design {
    design_of(&[
        (30.0, 0.0),
        (40.0, 24.0),
        (-40.0, 48.0),
        (-45.0, 36.0),
        (90.0, 72.0),
        (90.0, 6.0),
        (-50.0, 12.0),
    ])
}

/// Triangles on 3-4-5 slopes and two vertical rectangles. True areas 7.5, 2.5 (crown), 5, 6
/// (pavilion), 2, 6 (girdle); seen from above 4.5, 2, 4, 6 and nothing for the girdle.
fn zoned_rings() -> Vec<(usize, Vec<DVec3>)> {
    vec![
        (
            0,
            ring(&[[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 4.0, 3.0]]),
        ),
        (
            1,
            ring(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 3.0, 4.0]]),
        ),
        (
            2,
            ring(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, -3.0, 4.0]]),
        ),
        (
            3,
            ring(&[[0.0, 0.0, 0.0], [6.0, 0.0, 0.0], [0.0, 0.0, 2.0]]),
        ),
        (
            4,
            ring(&[
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 2.0],
                [1.0, 0.0, 2.0],
            ]),
        ),
        (
            5,
            ring(&[
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [2.0, 2.0, 3.0],
                [2.0, 0.0, 3.0],
            ]),
        ),
    ]
}

const TOP: [Option<f64>; 7] = [
    Some(9.0 / 13.0),
    Some(4.0 / 13.0),
    Some(0.4),
    Some(0.6),
    Some(0.25),
    Some(0.75),
    None,
];

const FULL: [Option<f64>; 7] = [
    Some(0.75),
    Some(0.25),
    Some(5.0 / 11.0),
    Some(6.0 / 11.0),
    Some(0.25),
    Some(0.75),
    None,
];

/// The measured baseline of `design` with `rings` as its facets.
pub(super) fn measured(design: &Design, rings: &[(usize, Vec<DVec3>)]) -> LookBaseline {
    LookBaseline::measure(
        design,
        &solved_of(design),
        &[],
        &mesh_of(design, rings),
        SHAPE,
    )
}

/// Fails when shares are normalized across zones, the girdle is
/// projected (its top share would be absent) or the crown and pavilion are measured by true
/// area in the top view.
#[test]
fn each_tier_takes_its_share_of_its_own_zone_in_both_views() {
    let design = zoned_design();
    let look = measured(&design, &zoned_rings());
    assert_eq!(
        look.zones(),
        [
            Zone::Crown,
            Zone::Crown,
            Zone::Pavilion,
            Zone::Pavilion,
            Zone::Girdle,
            Zone::Girdle,
            Zone::Pavilion
        ]
    );
    let top = look.shares_in(ShareView::TopView);
    let full = look.shares_in(ShareView::TrueArea);
    assert_shares(top, &TOP);
    assert_shares(full, &FULL);

    let mut projected = top.to_vec();
    projected[0] = full[0];
    assert_eq!(
        wrong_share(&projected, &TOP),
        Some(0),
        "using the real true-area share in the top view fails at tier 0"
    );
}

/// Fails when the area keeps the sign of the winding.
#[test]
fn reversing_the_winding_of_every_ring_keeps_the_shares() {
    let design = zoned_design();
    let reversed: Vec<_> = zoned_rings()
        .into_iter()
        .map(|(tier, mut ring)| {
            ring.reverse();
            (tier, ring)
        })
        .collect();
    let look = measured(&design, &reversed);
    assert_shares(look.shares_in(ShareView::TopView), &TOP);
    assert_shares(look.shares_in(ShareView::TrueArea), &FULL);
}

/// Fails when a two-point ring makes a dead tier live, or a ring of
/// the rough's own planes or past the last tier is charged to a tier.
#[test]
fn short_and_unmapped_rings_change_no_share() {
    let design = zoned_design();
    let planes = plane_of_tiers(&design);
    let mut mesh = mesh_of(&design, &zoned_rings());
    mesh.rings
        .push((planes[6], ring(&[[0.0, 0.0, 0.0], [9.0, 0.0, 9.0]])));
    let big = ring(&[[0.0, 0.0, 0.0], [90.0, 0.0, 0.0], [0.0, 0.0, 90.0]]);
    assert!(planes[0] > 0, "the rough has planes of its own");
    mesh.rings.push((0, big.clone()));
    mesh.rings.push((planes[6] + 5, big));
    let areas = tier_areas(&design, &solved_of(&design), &mesh);
    assert_eq!(areas.len(), 7);
    assert!(!areas[6].live, "a ring of two points is no facet");
    let zones = measured(&design, &zoned_rings()).zones().to_vec();
    assert_shares(&shares(&zones, &areas, ShareView::TopView), &TOP);
    assert_shares(&shares(&zones, &areas, ShareView::TrueArea), &FULL);
}

/// Fails when masts of another design are accepted, or when a tier
/// is measured although no area was read for it.
#[test]
fn misaligned_masts_give_no_share_at_all() {
    let design = zoned_design();
    let solved = solved_of(&design);
    let mesh = mesh_of(&design, &zoned_rings());
    assert_eq!(tier_areas(&design, &solved, &mesh).len(), 7, "control");
    let areas = tier_areas(&design, &solved[1..], &mesh);
    assert_eq!(areas.len(), 0);
    let zones = measured(&design, &zoned_rings()).zones().to_vec();
    assert_shares(&shares(&zones, &areas, ShareView::TopView), &[None; 7]);
}

/// Fails when a zone whose total is zero yields `0 / 0` or a
/// fabricated share, or takes another zone's total.
#[test]
fn a_zone_with_no_area_has_absent_shares_and_leaves_the_other_zones_alone() {
    let design = zoned_design();
    let line = ring(&[[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]]);
    // The girdle rings are three points on a line; the crown rings stand upright, so they
    // have a true area of 1 and 3 but none seen from above.
    let upright = |height: f64| ring(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, height, 0.0]]);
    let mut rings = zoned_rings();
    rings[0].1 = upright(1.0);
    rings[1].1 = upright(3.0);
    rings[4].1.clone_from(&line);
    rings[5].1 = line;
    let look = measured(&design, &rings);
    let pavilion = |a: f64, b: f64| [Some(a), Some(b)];
    let top = look.shares_in(ShareView::TopView);
    assert_shares(&top[0..2], &[None, None]);
    assert_shares(&top[2..4], &pavilion(0.4, 0.6));
    assert_shares(&top[4..6], &[None, None]);
    let full = look.shares_in(ShareView::TrueArea);
    assert_shares(&full[0..2], &[Some(0.25), Some(0.75)]);
    assert_shares(&full[4..6], &[None, None]);
}

// --- Share tolerance and disappearance ---

/// Shares of two crown tiers read in the top view with a tolerance of a quarter.
const QUARTER: LookGuard = LookGuard {
    share_tolerance: 0.25,
    share_floor: 0.015_625,
    keep_row_order: false,
    share_view: ShareView::TopView,
};

fn two_crown() -> Design {
    design_of(&[(30.0, 0.0), (40.0, 24.0)])
}

/// Flat crown rings of the given bases (`None`: no facet).
fn crown_rings(bases: [Option<f64>; 2]) -> Vec<(usize, Vec<DVec3>)> {
    bases
        .into_iter()
        .enumerate()
        .filter_map(|(tier, base)| base.map(|base| (tier, flat(base))))
        .collect()
}

/// The fast verdict and the full report of going from `before` to `after`.
fn judged(
    before: [Option<f64>; 2],
    after: [Option<f64>; 2],
    guard: &LookGuard,
) -> (bool, LookReport) {
    let design = two_crown();
    let solved = solved_of(&design);
    let look = measured(&design, &crown_rings(before));
    let mesh = mesh_of(&design, &crown_rings(after));
    let fast = look.kept_fast(guard, &design, &solved, &[], &mesh);
    let report = look.report(guard, &design, &solved, Some(SHAPE), &mesh, None);
    (fast, report)
}

/// Fails when `<=` becomes `<` in `share_passes`, or the allowance
/// stops being a fraction of the tier's own share. Areas are binary fractions, so the change
/// is exactly the limit.
#[test]
fn a_share_change_passes_exactly_at_the_relative_limit_and_fails_just_past_it() {
    let start = [Some(1.0), Some(1.0)];
    let step = 1.0 / 262_144.0;
    for (first, expected) in [
        (1.25, true),
        (0.75, true),
        (1.25 - step, true),
        (1.25 + step, false),
        (0.75 - step, false),
    ] {
        let (fast, report) = judged(start, [Some(first), Some(2.0 - first)], &QUARTER);
        assert_eq!(fast, expected, "base {first}");
        assert_eq!(report.kept, expected, "base {first}");
        assert_eq!(report.shares_and_order_kept(), expected, "base {first}");
    }
}

/// Fails when the report's worst tier is not the largest ratio
/// (both tiers move by the same amount here, the small one further past its own limit).
#[test]
fn the_report_names_the_tier_furthest_past_its_own_allowance() {
    let (fast, report) = judged([Some(0.5), Some(1.5)], [Some(0.75), Some(1.25)], &QUARTER);
    assert!(!fast);
    let change = report
        .largest_share_change
        .expect("both tiers are measured");
    assert_eq!(change.tier, 0);
    assert_eq!(change.before.to_bits(), 0.25_f64.to_bits());
    assert_eq!(change.after.to_bits(), 0.375_f64.to_bits());
    assert_eq!(change.ratio.to_bits(), 2.0_f64.to_bits());
    assert_eq!(change.relative().to_bits(), 0.5_f64.to_bits());
}

/// Fails when the floor no longer controls a tiny share, or the
/// relative term no longer controls a large one, in either direction.
#[test]
fn the_floor_controls_a_tiny_share_and_the_tolerance_a_large_one() {
    let tiny = 1.0 / 1024.0;
    let floor = QUARTER.share_floor;
    assert_eq!(
        share_ratio(tiny, tiny + floor, &QUARTER).to_bits(),
        1.0_f64.to_bits()
    );
    assert!(share_passes(share_ratio(tiny, tiny + floor, &QUARTER)));
    assert!(!share_passes(share_ratio(
        tiny,
        tiny + floor + 1.0 / 1_073_741_824.0,
        &QUARTER
    )));
    // A tiny tier may vanish inside the floor, a large one may not.
    assert!((share_ratio(tiny, 0.0, &QUARTER) - 0.0625).abs() < 1e-15);
    assert_eq!(share_ratio(0.5, 0.0, &QUARTER).to_bits(), 4.0_f64.to_bits());
    assert_eq!(
        share_ratio(0.5, 0.625, &QUARTER).to_bits(),
        1.0_f64.to_bits()
    );
}

/// Fails when a tier that had a facet and lost it is skipped: it is
/// the only one past its allowance here.
#[test]
fn a_vanished_tier_alone_fails_the_gate_and_is_reported_at_zero() {
    let (fast, report) = judged([Some(0.25), Some(1.75)], [None, Some(1.75)], &QUARTER);
    assert!(!fast);
    assert!(!report.kept);
    let change = report.largest_share_change.expect("measured at the start");
    assert_eq!(change.tier, 0);
    assert_eq!(change.after.to_bits(), 0.0_f64.to_bits());
    assert_eq!(change.ratio.to_bits(), 4.0_f64.to_bits());
}

/// Control for the vanished tier: one with no facet at the start is
/// never judged, even though it has a share now.
#[test]
fn a_tier_without_a_facet_at_the_start_is_not_judged_when_it_appears() {
    let (fast, report) = judged([None, Some(2.0)], [Some(1.0 / 32.0), Some(2.0)], &QUARTER);
    assert!(fast);
    assert!(report.kept);
    assert_eq!(
        report.largest_share_change.map(|change| change.tier),
        Some(1)
    );
}

/// Fails when a ratio that is not a number passes, or reads as
/// anything but infinite in the report.
#[test]
fn a_zero_allowance_with_no_change_is_an_undefined_ratio_that_fails() {
    let none = LookGuard {
        share_tolerance: 0.0,
        share_floor: 0.0,
        ..QUARTER
    };
    assert!(share_ratio(0.5, 0.5, &none).is_nan());
    assert!(!share_passes(share_ratio(0.5, 0.5, &none)));
    assert_eq!(share_change(3, 0.5, 0.5, &none).ratio, f64::INFINITY);
    assert_eq!(share_change(3, 0.5, 0.75, &none).ratio, f64::INFINITY);
    let same = [Some(1.0), Some(1.0)];
    let (fast, report) = judged(same, same, &none);
    assert!(!fast);
    assert!(!report.kept);
    let (control_fast, control) = judged(same, same, &QUARTER);
    assert!(control_fast && control.kept);
}

/// Fails when a setting that is not a finite non-negative number is
/// kept (every comparison would be false), or zero is replaced.
#[test]
fn invalid_settings_take_the_default_and_zero_stays() {
    let with = |share_tolerance: f64, share_floor: f64| {
        LookGuard {
            share_tolerance,
            share_floor,
            ..QUARTER
        }
        .sanitised()
    };
    for (given, tolerance, floor) in [
        (with(f64::NAN, -1.0), 0.20, 0.002),
        (with(f64::INFINITY, f64::NAN), 0.20, 0.002),
        (with(-0.25, f64::INFINITY), 0.20, 0.002),
        (with(0.0, 0.0), 0.0, 0.0),
    ] {
        assert_eq!(given.share_tolerance.to_bits(), f64::to_bits(tolerance));
        assert_eq!(given.share_floor.to_bits(), f64::to_bits(floor));
        assert!(!given.keep_row_order, "the other settings stay");
    }
    let same = [Some(1.0), Some(1.0)];
    let broken = LookGuard {
        share_tolerance: f64::NAN,
        share_floor: f64::NAN,
        ..QUARTER
    };
    assert!(
        !judged(same, same, &broken).0,
        "unsanitised, nothing passes"
    );
    assert!(judged(same, same, &broken.sanitised()).0);
}

/// Fails when a design with another number of tiers is judged,
/// whatever its facets are.
#[test]
fn a_design_with_another_tier_count_never_passes_the_gate() {
    let look = measured(&two_crown(), &crown_rings([Some(1.0), Some(1.0)]));
    let larger = design_of(&[(30.0, 0.0), (40.0, 24.0), (45.0, 48.0)]);
    let solved = solved_of(&larger);
    let mesh = mesh_of(&larger, &crown_rings([Some(1.0), Some(1.0)]));
    assert!(!look.kept_fast(&QUARTER, &larger, &solved, &[], &mesh));
    assert_eq!(look.report_for_solved(&QUARTER, &larger, &solved), None);
    let own = two_crown();
    assert!(look.kept_fast(
        &QUARTER,
        &own,
        &solved_of(&own),
        &[],
        &mesh_of(&own, &crown_rings([Some(1.0), Some(1.0)]))
    ));
}
