//! Tests for the plane provenance entry point and the aligned-masts proof.

use super::{AlignedMasts, PlaneSource};
use crate::{
    design::{ConstraintTier, Design, FacetSide, ScheduleMeta},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// A design in the corners the facet numbering has to survive: an index offset, a
/// negative gear and a cheater offset on a tier with several facets.
fn awkward() -> Design {
    let mut design = round_brilliant();
    design.meta.gear_index_offset = 2.5;
    design.meta.gear_teeth = -design.meta.gear_teeth.abs();
    design.cheater_offsets_deg.insert(2, 0.75);
    design
}

fn same_bits(a: &[(glam::DVec3, f64)], b: &[(glam::DVec3, f64)]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.0.x.to_bits() == y.0.x.to_bits()
                && x.0.y.to_bits() == y.0.y.to_bits()
                && x.0.z.to_bits() == y.0.z.to_bits()
                && x.1.to_bits() == y.1.to_bits()
        })
}

/// `planes_from_solved` is the entry point's planes, in the same order, bit for bit.
#[test]
fn planes_from_solved_is_the_provenance_entry_point_bit_for_bit() {
    for design in [round_brilliant(), awkward()] {
        let solved = design.solve().expect("every tier is pinned");
        let masts = AlignedMasts::new(&design, &solved).expect("aligned");
        let with_provenance = design.planes_with_provenance(&masts);
        assert!(same_bits(
            &with_provenance.halfspaces(),
            &design.planes_from_solved(&solved)
        ));
        assert_eq!(
            with_provenance.preform_count(),
            design.preform.plane_count()
        );
    }
}

/// Every cut plane's provenance names the tier `tier_for_plane_index` gives, and a preform
/// plane names none.
#[test]
fn provenance_agrees_with_tier_for_plane_index_on_every_plane() {
    for design in [round_brilliant(), awkward()] {
        let solved = design.solve().expect("every tier is pinned");
        let masts = AlignedMasts::new(&design, &solved).expect("aligned");
        let planes = design.planes_with_provenance(&masts);
        for (i, plane) in planes.as_slice().iter().enumerate() {
            let expected = design.tier_for_plane_index(&solved, i);
            assert_eq!(plane.cut().map(|c| c.tier), expected, "plane {i}");
            assert_eq!(
                matches!(plane.source, PlaneSource::Preform),
                i < planes.preform_count(),
                "plane {i}"
            );
        }
    }
}

/// `tier_for_plane_index` takes an index into the combined arrangement
/// (the preform's planes first) and subtracts no plane count: the tiers' plane ranges start
/// after the preform's planes, so the first plane of the first cutting tier is that tier's and
/// the last preform plane, and an index past the end, belong to none.
#[test]
fn tier_for_plane_index_reads_the_combined_index_without_subtracting() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let preform = design.preform.plane_count();
    assert!(preform > 0, "the block preform has planes");
    let ranges = crate::design::tier_plane_ranges(&design, &solved);
    let first = ranges
        .iter()
        .position(|range| !range.is_empty())
        .expect("a tier cuts planes");
    assert_eq!(
        ranges[first].start, preform,
        "the ranges start after the preform"
    );
    assert_eq!(design.tier_for_plane_index(&solved, preform - 1), None);
    assert_eq!(design.tier_for_plane_index(&solved, preform), Some(first));
    let total = design.planes_from_solved(&solved).len();
    assert_eq!(design.tier_for_plane_index(&solved, total), None);
}

/// The index is the authored value (exact, fractional or negative as written), absent for
/// the table, the culet and the preform; the side follows the angle; the cheater offset is
/// the one the plane was rotated by.
#[test]
fn provenance_carries_the_exact_index_the_side_and_the_cheater_offset() {
    let mut design = awkward();
    // Main tier: a fractional and a negative index.
    design.tiers[2].indices = vec![11.5, -3.0, 36.0];
    let solved = design.solve().expect("every tier is pinned");
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    let planes = design.planes_with_provenance(&masts);

    let mains: Vec<_> = planes
        .as_slice()
        .iter()
        .filter_map(|p| p.cut().filter(|c| c.tier == 2))
        .collect();
    let indices: Vec<Option<f64>> = mains.iter().map(|c| c.index_on_gear).collect();
    assert_eq!(indices, vec![Some(11.5), Some(-3.0), Some(36.0)]);
    assert!(mains.iter().all(|c| c.side == FacetSide::Crown));
    assert!(
        mains
            .iter()
            .all(|c| c.cheater_offset_deg.to_bits() == 0.75_f64.to_bits())
    );

    for plane in planes.as_slice() {
        match plane.cut() {
            None => {}
            Some(cut) if design.tiers[cut.tier].indices.is_empty() => {
                assert_eq!(cut.index_on_gear, None, "tier {}", cut.tier);
            }
            Some(cut) => {
                if cut.tier != 2 {
                    assert_eq!(cut.cheater_offset_deg, 0.0, "tier {}", cut.tier);
                }
            }
        }
    }
    let table = design
        .tiers
        .iter()
        .position(|t| t.angle_deg == 0.0 && !t.angle_deg.is_sign_negative())
        .expect("a table tier");
    let table_plane = planes
        .as_slice()
        .iter()
        .find_map(|p| p.cut().filter(|c| c.tier == table))
        .expect("the table's plane");
    assert_eq!(table_plane.index_on_gear, None);
}

/// `tier_for_plane_index` reads the boundaries of the schedule's own reference
/// angle (the design's gear index offset), the same planes the provenance names.
/// The per-tier plane ranges are the counts of the planes the provenance names, with
/// a gear index offset and with a tier that duplicates an earlier one (it contributes no
/// planes). The ranges follow the design's offset, not index offset 0.
#[test]
fn tier_plane_ranges_are_the_provenance_counts_under_an_index_offset() {
    for reference in [0.0, 2.5, -1.25] {
        let mut design = awkward();
        design.meta.gear_index_offset = reference;
        // A tier's cheater turn lives outside the tier. The unturned copy owns its
        // planes, while the copy with the same turn repeats the original tier.
        let copy = design.tiers[2].clone();
        let unturned = design.tiers.len();
        design.tiers.push(copy.clone());
        let turned = design.tiers.len();
        design.tiers.push(copy);
        design.ensure_tier_ids();
        let turn = design
            .cheater_offset_deg(2)
            .expect("the fixture turns tier 2");
        design.cheater_offsets_deg.insert(turned, turn);
        let solved = design.solve().expect("every tier is pinned");
        let masts = AlignedMasts::new(&design, &solved).expect("aligned");
        let planes = design.planes_with_provenance(&masts);
        let ranges = crate::design::hinge::tier_plane_ranges(&design, &solved);
        assert_eq!(ranges.len(), design.tiers.len());
        let mut at = planes.preform_count();
        for (tier, range) in ranges.iter().enumerate() {
            let named = planes
                .as_slice()
                .iter()
                .filter(|p| p.cut().is_some_and(|c| c.tier == tier))
                .count();
            assert_eq!(
                range.start, at,
                "reference {reference}: tier {tier} starts here"
            );
            assert_eq!(range.len(), named, "reference {reference}: tier {tier}");
            at = range.end;
        }
        assert_eq!(
            at,
            planes.len(),
            "reference {reference}: the ranges cover every plane"
        );
        assert!(!ranges[2].is_empty());
        assert_eq!(ranges[unturned].len(), ranges[2].len());
        assert!(
            ranges.last().is_some_and(std::ops::Range::is_empty),
            "the copy with the original turn adds none"
        );
    }
}

/// A tier of 45 degrees without an index (its plane faces azimuth 90 degrees, the index
/// offset is not applied to an absent index) and one at 45 degrees with index 24 on a gear
/// of 96 (azimuth 90 degrees only at index offset 0), both at the same mast.
fn index_offset_pair(gear_index_offset: f64) -> Design {
    let tier = |name: &str, indices: Vec<f64>| ConstraintTier {
        angle_deg: 45.0,
        name: name.to_string(),
        indices,
        constraint: MeetConstraint::ScaleReference(0.8),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut meta = ScheduleMeta::standard_round_brilliant();
    meta.gear_teeth = 96;
    meta.gear_index_offset = gear_index_offset;
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        meta,
        vec![tier("A", Vec::new()), tier("B", vec![24.0])],
    )
}

/// The plane ranges follow the design's own gear index offset. At offset 2.5
/// tier B's plane (index 24 on the shifted wheel) is not tier A's, so each tier owns one
/// plane and the lookup of the second plane names tier 1; at offset 0 the two coincide, B
/// adds none and its range is empty. `tier_plane_ranges` built for offset 0 gives the empty
/// second range for both.
#[test]
fn tier_plane_ranges_use_the_index_offset_where_a_tier_only_differs_by_it() {
    let design = index_offset_pair(2.5);
    let solved = design.solve().expect("both tiers are pinned");
    let p = design.preform.plane_count();
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    let planes = design.planes_with_provenance(&masts);
    assert_eq!(planes.len(), p + 2, "both tiers keep a plane");
    assert_eq!(
        crate::design::hinge::tier_plane_ranges(&design, &solved),
        vec![p..p + 1, p + 1..p + 2]
    );
    assert_eq!(design.tier_for_plane_index(&solved, p), Some(0));
    assert_eq!(design.tier_for_plane_index(&solved, p + 1), Some(1));
    let owned_by_b = planes
        .as_slice()
        .iter()
        .filter(|plane| plane.cut().is_some_and(|cut| cut.tier == 1))
        .count();
    assert_eq!(owned_by_b, 1);

    let design = index_offset_pair(0.0);
    let solved = design.solve().expect("both tiers are pinned");
    assert_eq!(
        crate::design::hinge::tier_plane_ranges(&design, &solved),
        vec![p..p + 1, p + 1..p + 1],
        "without the offset tier B repeats tier A's plane"
    );
    assert_eq!(design.tier_for_plane_index(&solved, p + 1), None);
}

/// Two tiers at 45 degrees with index 24 and the same mast, the second one turned by
/// `cheater_deg` when it is given.
fn cheater_pair(cheater_deg: Option<f64>) -> Design {
    let tier = |name: &str| ConstraintTier {
        angle_deg: 45.0,
        name: name.to_string(),
        indices: vec![24.0],
        constraint: MeetConstraint::ScaleReference(0.8),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut meta = ScheduleMeta::standard_round_brilliant();
    meta.gear_teeth = 96;
    meta.gear_index_offset = 0.0;
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        meta,
        vec![tier("A"), tier("B")],
    );
    if let Some(degrees) = cheater_deg {
        design.cheater_offsets_deg.insert(1, degrees);
    }
    design
}

/// Tiers with the same angle, mast and index that differ only by a cheater offset are two
/// planes (the second is drawn at another azimuth); without the offset the second is a true
/// duplicate and adds none. The old dedup ran on the unturned planes and dropped the turned
/// tier's plane.
#[test]
fn tiers_that_differ_only_by_their_cheater_offsets_keep_both_planes() {
    let design = cheater_pair(Some(1.0));
    let solved = design.solve().expect("both tiers are pinned");
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    let planes = design.planes_with_provenance(&masts);
    let p = design.preform.plane_count();
    assert_eq!(planes.len(), p + 2);
    let owners: Vec<usize> = planes
        .as_slice()
        .iter()
        .filter_map(|plane| plane.cut().map(|cut| cut.tier))
        .collect();
    assert_eq!(owners, vec![0, 1]);
    let (a, b) = (planes.as_slice()[p], planes.as_slice()[p + 1]);
    assert!(
        (a.normal - b.normal).length() > 0.005,
        "the turned plane faces another azimuth"
    );
    assert_eq!(design.planes_from_solved(&solved).len(), p + 2);

    let plain = cheater_pair(None);
    let solved = plain.solve().expect("both tiers are pinned");
    let masts = AlignedMasts::new(&plain, &solved).expect("aligned");
    assert_eq!(
        plain.planes_with_provenance(&masts).len(),
        p + 1,
        "without the offset the second tier repeats the first"
    );
}

/// The doc of `concave_tools_through_tier` names the control that walks the steps by its
/// name, the Cut slider; the tier-cutoff slider it once named is gone.
#[test]
fn the_concave_tools_doc_names_the_cut_slider() {
    let source = include_str!("../concave.rs");
    assert!(!source.contains("tier-cutoff slider"));
    assert!(source.contains("the Cut slider. `through` itself"));
}

/// A mast list that is short, empty or from a design with another tier count cannot
/// be turned into the proof; a solve returns one directly.
#[test]
fn aligned_masts_cannot_be_built_from_a_misaligned_list() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    assert!(AlignedMasts::new(&design, &solved).is_some());
    assert!(AlignedMasts::new(&design, &solved[..solved.len() - 1]).is_none());
    assert!(AlignedMasts::new(&design, &[]).is_none());
    assert!(AlignedMasts::from_vec(&design, solved[..2].to_vec()).is_err());

    let mut shorter = design.clone();
    shorter.tiers.pop();
    assert!(
        AlignedMasts::new(&shorter, &solved).is_none(),
        "the masts of a design with one more tier are not this design's"
    );
    let mismatch = AlignedMasts::try_new(&design, &solved[..3]).expect_err("short");
    assert_eq!(mismatch.expected_tiers, design.tiers.len());
    assert_eq!(mismatch.got_tiers, 3);

    let aligned = design.solve_aligned().expect("solves");
    assert_eq!(aligned.as_slice().len(), design.tiers.len());
}
