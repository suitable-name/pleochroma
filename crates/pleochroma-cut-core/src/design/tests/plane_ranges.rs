//! Two queries of a design: the plane-to-tier query and the
//! solve counter.

use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta, SurfaceFinish, SurfaceGrade, TierSurface,
        hinge::tier_plane_ranges,
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::SolveControl;
use std::collections::BTreeSet;

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    design
}

/// The plane-to-tier query reads the tiers' plane ranges, which are built from a
/// bare schedule (angle, mast, indices; no material table lookup), and runs no solve: every
/// range's first and last plane map to its tier, and the query leaves the solve counter alone.
#[test]
fn tier_for_plane_index_answers_from_the_plane_ranges_without_a_solve() {
    let design = round_brilliant();
    let solved = design.solve().expect("the standard round brilliant solves");
    let ranges = tier_plane_ranges(&design, &solved);
    assert_eq!(ranges.len(), design.tiers.len());
    let before = Design::solve_call_count();
    let mut checked = 0;
    for (tier, range) in ranges.iter().enumerate() {
        if range.is_empty() {
            continue;
        }
        assert_eq!(
            design.tier_for_plane_index(&solved, range.start),
            Some(tier)
        );
        assert_eq!(
            design.tier_for_plane_index(&solved, range.end - 1),
            Some(tier)
        );
        checked += 1;
    }
    assert!(checked > 0, "no tier contributed a plane");
    assert_eq!(
        design.tier_for_plane_index(&solved, 0),
        None,
        "a preform plane"
    );
    let past = ranges.last().map_or(0, |range| range.end);
    assert_eq!(design.tier_for_plane_index(&solved, past), None);
    assert_eq!(
        Design::solve_call_count(),
        before,
        "the plane-to-tier query ran a solve"
    );
}

/// The mechanism of the plane-to-tier query. `tier_plane_ranges` and
/// `tier_for_plane_index` build the bare schedule (no names, notes, headers) and neither build
/// a full schedule nor look up a material (the test-only counters of the full-schedule builder
/// stay where they were), and the ranges equal those counted from the full schedule's planes.
#[test]
fn the_plane_ranges_come_from_a_bare_schedule_and_equal_the_full_schedules_counts() {
    let design = round_brilliant();
    let solved = design.solve().expect("the standard round brilliant solves");
    let bare = super::super::hinge::bare_schedule(&design, &solved);
    assert!(bare.headers.is_empty() && bare.footnotes.is_empty());
    assert!(bare.tiers.iter().all(|tier| tier.name().is_empty()));
    assert_eq!(bare.tiers.len(), design.tiers.len());

    let (builds, lookups) = (
        Design::full_schedule_build_count(),
        Design::index_lookup_count(),
    );
    let ranges = tier_plane_ranges(&design, &solved);
    for plane in 0..ranges.last().map_or(0, |range| range.end) {
        let _ = design.tier_for_plane_index(&solved, plane);
    }
    assert_eq!(
        Design::full_schedule_build_count(),
        builds,
        "a full schedule was built"
    );
    assert_eq!(
        Design::index_lookup_count(),
        lookups,
        "a material was looked up"
    );

    let full = design.to_asc_schedule_from_solved(&solved);
    let preform_len = design.preform.plane_count();
    let mut start = 0;
    let from_full: Vec<_> = crate::manufacturability::facet_plane_boundaries(&design, &full)
        .iter()
        .map(|&end| {
            let range = preform_len + start..preform_len + end;
            start = end;
            range
        })
        .collect();
    assert_eq!(ranges, from_full);
    assert!(
        Design::full_schedule_build_count() > builds,
        "the counter counts"
    );
}

/// `Design::solve_call_count` counts `solve`, `solve_with` and both
/// `resolve_dirty` entry points, one each.
#[test]
fn the_solve_counter_counts_solve_solve_with_and_resolve_dirty() {
    let design = round_brilliant();
    let dirty = BTreeSet::from([0]);
    let control = SolveControl::default();

    let before = Design::solve_call_count();
    let solved = design.solve().expect("solves");
    assert_eq!(Design::solve_call_count() - before, 1, "solve");
    design.solve_with(&control).expect("solves");
    assert_eq!(Design::solve_call_count() - before, 2, "solve_with");
    design.resolve_dirty(&solved, &dirty).expect("solves");
    assert_eq!(Design::solve_call_count() - before, 3, "resolve_dirty");
    design
        .resolve_dirty_with(&solved, &dirty, &control)
        .expect("solves");
    assert_eq!(Design::solve_call_count() - before, 4, "resolve_dirty_with");
}

/// A stored surface that names one facet twice, as `0` and as the gear, is one
/// entry once it is normalised on its wheel (the later, the one at the gear, wins and the entry
/// keeps the position `0`); without the wheel the two stay apart, as before.
///
/// The wheel-blind `normalised` is not the one a gear-aware path calls.
#[test]
fn normalised_on_gear_merges_the_gear_and_zero_into_one_entry() {
    let fine = SurfaceFinish::of_grade(SurfaceGrade::Fine);
    let mirror = SurfaceFinish::of_grade(SurfaceGrade::Mirror);
    let prepolish = SurfaceFinish::of_grade(SurfaceGrade::Prepolish);
    let stored = TierSurface {
        finish: fine,
        facets: vec![(0.0, prepolish), (96.0, mirror)],
    };

    let blind = stored.clone().normalised().expect("states a finish");
    assert_eq!(blind.facets.len(), 2, "no wheel: the two stay apart");

    let merged = stored.normalised_on_gear(96.0).expect("states a finish");
    assert_eq!(merged.facets, vec![(0.0, mirror)]);
    assert_eq!(merged.finish_at_on_gear(0.0, 96.0), &mirror);
    assert_eq!(merged.finish_at_on_gear(96.0, 96.0), &mirror);

    // The later entry has the tier's own finish: it states nothing, and neither does the merge.
    let back_to_tier = TierSurface {
        finish: fine,
        facets: vec![(0.0, prepolish), (96.0, fine)],
    };
    assert_eq!(
        back_to_tier.normalised_on_gear(96.0),
        Some(TierSurface::of_tier(fine))
    );

    // Entries that are different facets are left alone.
    let apart = TierSurface {
        finish: fine,
        facets: vec![(0.0, prepolish), (48.0, mirror)],
    };
    assert_eq!(
        apart.clone().normalised_on_gear(96.0).expect("states"),
        apart.normalised().expect("states")
    );
}

/// A gear change that lands two facets on `0` and on the new gear leaves one
/// entry when the positions are mapped on the new wheel (the gear-less mapping keeps both).
#[test]
fn mapping_positions_onto_a_wheel_merges_what_lands_on_zero_and_the_gear() {
    let fine = SurfaceFinish::of_grade(SurfaceGrade::Fine);
    let mirror = SurfaceFinish::of_grade(SurfaceGrade::Mirror);
    let prepolish = SurfaceFinish::of_grade(SurfaceGrade::Prepolish);
    let stored = TierSurface {
        finish: fine,
        facets: vec![(0.0, prepolish), (48.0, mirror)],
    };
    // 48 teeth of 96 mapped onto a wheel of 48: the position 48 is the position 0.
    let map = |position: f64| position;
    assert_eq!(
        stored
            .with_positions_mapped(map)
            .expect("states")
            .facets
            .len(),
        2
    );
    let merged = stored
        .with_positions_mapped_on_gear(48.0, map)
        .expect("states");
    assert_eq!(merged.facets, vec![(0.0, mirror)]);
}
