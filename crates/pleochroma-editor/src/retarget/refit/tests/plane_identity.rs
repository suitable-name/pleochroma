//! An earlier table can own the moving table's plane. Its old slot then belongs to
//! the culet, which has a live facet even when the moving table has none.

use super::*;
use pleochroma_cut_core::design::tier_plane_ranges;

const FIRST: usize = 0;
const TABLE: usize = 1;
const CULET: usize = 2;
const METHODS: [AreaMethod; 2] = [AreaMethod::Clipped, AreaMethod::FullMesh];

fn two_tables(first: f64, table: f64) -> Design {
    let mut design = brilliant();
    let culet = tier_named(&design, "Culet");
    let culet = design.tiers.remove(culet);
    let mut other = design.tiers[tier_named(&design, "Table")].clone();
    other.name = "First table".to_string();
    other.constraint = MeetConstraint::ScaleReference(first);
    design.tiers.insert(FIRST, other);
    design.tiers.insert(CULET, culet);
    assert_eq!(tier_named(&design, "Table"), TABLE);
    design.tiers[TABLE].constraint = MeetConstraint::ScaleReference(table);
    design.ensure_tier_ids();
    design
}

/// Rebuild the full mesh and recompute tier ranges for this mast independently
/// of the probe's provenance lookup. A duplicate has no slot, while an emitted
/// plane with no ring has zero area.
pub(super) fn direct_mesh_area(
    design: &Design,
    solved: &[SolvedTier],
    tier: usize,
    mast: f64,
) -> Option<(usize, f64)> {
    let mut at_mast = solved.to_vec();
    at_mast[tier].mast = mast;
    let range = &tier_plane_ranges(design, &at_mast)[tier];
    if range.is_empty() {
        return None;
    }
    assert_eq!(range.len(), 1);
    let index = range.start;
    let planes = design.planes_from_solved(&at_mast);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("open fixture at tier {tier}, mast {mast}");
    };
    let area = mesh
        .rings
        .iter()
        .filter(|(plane, _)| *plane == index)
        .map(|(_, ring)| polygon_area(ring))
        .sum();
    Some((index, area))
}

fn refits(
    method: AreaMethod,
    design: &Design,
    candidate: &StoneAnalysis,
    original: &StoneAnalysis,
) -> Vec<FlatRefit> {
    assert!(design.tier_ids_eq(original.authored().unwrap()));
    match method {
        AreaMethod::Clipped => refit_flats(design, candidate, original, &|| false),
        AreaMethod::FullMesh => refit_flats_by(method, design, candidate, original, &|| false),
    }
}

#[test]
fn a_missing_table_never_borrows_the_culet_in_its_slot() {
    let design = two_tables(0.35, 0.2);
    let candidate = analyze(&design, false).unwrap();
    let slot = candidate.ranges[TABLE].start;
    assert_eq!(candidate.ranges[CULET].start, slot + 1);
    let mut coincident = candidate.solved.clone();
    coincident[TABLE].mast = 0.35;
    let (shifted, culet_area) =
        direct_mesh_area(&design, &coincident, CULET, coincident[CULET].mast).unwrap();
    assert_eq!(shifted, slot);
    assert!(culet_area > 0.0);
    assert_eq!(
        direct_mesh_area(&design, &candidate.solved, TABLE, 0.35),
        None
    );

    for method in METHODS {
        let mut work = candidate.solved.clone();
        let mut probes = Probes::new(&design, TABLE, method);
        for mast in [0.1, 0.2, 0.32, 0.4, 0.35] {
            let measured = probes.area(&mut work, mast);
            let one_shot = flat_area_at(method, &design, &candidate, TABLE, mast);
            assert_eq!(work[TABLE].mast, candidate.solved[TABLE].mast);
            assert_eq!(probes.patch, Patch::Off);
            if mast == 0.35 {
                assert_eq!(measured, None, "{method:?} measured a duplicate");
                assert_eq!(one_shot, 0.0);
                continue;
            }
            let (_, expected) = direct_mesh_area(&design, &candidate.solved, TABLE, mast).unwrap();
            if mast < 0.35 {
                assert!(expected > culet_area);
            } else {
                assert_eq!(expected, 0.0);
            }
            assert_same_area(measured.unwrap(), expected, 1.0, "table probe");
            assert_same_area(one_shot, expected, 1.0, "one-shot table probe");
        }
    }
}

#[test]
fn an_empty_candidate_range_is_skipped_even_when_a_move_would_restore_it() {
    let original = analyze(&two_tables(0.45, 0.32), false).unwrap();
    let design = two_tables(0.45, 0.45);
    let candidate = analyze(&design, false).unwrap();
    assert!(candidate.ranges[TABLE].is_empty());
    assert_eq!(candidate.ranges[TABLE].start, candidate.ranges[CULET].start);
    let (_, restored) = direct_mesh_area(&design, &candidate.solved, TABLE, 0.32).unwrap();
    assert!(restored > 0.0);
    assert!(original.flats.iter().any(|flat| flat.tier_index == TABLE));
    for method in METHODS {
        AREA_PROBES.with(|count| count.set(0));
        assert_eq!(
            refits(method, &design, &candidate, &original),
            [] as [FlatRefit; 0]
        );
        assert_eq!(AREA_PROBES.with(std::cell::Cell::get), 0);
        assert_eq!(flat_area_at(method, &design, &candidate, TABLE, 0.32), 0.0);
    }
}

#[test]
fn the_culet_is_measured_in_its_new_slot_after_two_tables_merge() {
    let design = two_tables(0.35, 0.2);
    let candidate = analyze(&design, false).unwrap();
    let mut work = candidate.solved.clone();
    // An earlier refit changed the work masts after candidate analysis.
    work[TABLE].mast = work[FIRST].mast;
    for method in METHODS {
        let mut probes = Probes::new(&design, CULET, method);
        for mast in [0.65, 0.75, 0.88] {
            let (index, expected) = direct_mesh_area(&design, &work, CULET, mast).unwrap();
            assert_eq!(index + 1, candidate.ranges[CULET].start);
            assert!(expected > 0.0);
            let area = probes.area(&mut work, mast).unwrap();
            assert_eq!(probes.plane_index, index);
            assert_same_area(area, expected, 1.0, "shifted culet");
        }
    }
}

#[test]
fn a_missing_plane_at_either_endpoint_or_midpoint_aborts_the_bisection() {
    let baseline = two_tables(0.45, 0.32);
    let original = analyze(&baseline, false).unwrap();
    let (_, target) = direct_mesh_area(&baseline, &original.solved, TABLE, 0.32).unwrap();
    assert!(target > 0.0);
    // Set a bracket whose high endpoint and first midpoint both lie beyond
    // the target mast. Neither a zero area nor the culet would prevent a fit there.
    let scale = 0.8 / BRACKET_HIGH_FRACTION;
    let low = scale * BRACKET_LOW_FRACTION;
    let high = scale * BRACKET_HIGH_FRACTION;
    for (duplicate, expected_probes) in [(low, 1), (high, 2), (f64::midpoint(low, high), 3)] {
        let design = two_tables(duplicate, 0.2);
        let candidate = analyze(&design, false).unwrap();
        assert_eq!(candidate.ranges[TABLE].len(), 1);
        assert_eq!(
            direct_mesh_area(&design, &candidate.solved, TABLE, duplicate),
            None
        );
        for method in METHODS {
            let mut work = candidate.solved.clone();
            AREA_PROBES.with(|count| count.set(0));
            let result = bisect_mast(
                Probes::new(&design, TABLE, method),
                &mut work,
                target,
                scale,
                &[],
                &|| false,
            );
            assert_eq!(result, None, "{method:?} at {duplicate}");
            assert_eq!(AREA_PROBES.with(std::cell::Cell::get), expected_probes);
            assert_eq!(work[TABLE].mast, candidate.solved[TABLE].mast);
        }
    }
}

#[test]
fn an_area_jump_with_no_matching_table_is_refused_even_when_bracketed() {
    // The moving table comes first and always owns a plane, including at the
    // collision. Its facet jumps from a large table to nothing across the other.
    let baseline = two_tables(0.32, 0.45);
    let original = analyze(&baseline, false).unwrap();
    let (_, target) = direct_mesh_area(&baseline, &original.solved, FIRST, 0.32).unwrap();
    let design = two_tables(0.15, 0.22);
    let candidate = analyze(&design, false).unwrap();
    let (_, last) = direct_mesh_area(&design, &candidate.solved, FIRST, 0.22).unwrap();
    let (_, gone) = direct_mesh_area(&design, &candidate.solved, FIRST, 0.23).unwrap();
    assert!(target > 0.0 && last > 1.1 * target);
    assert_eq!(gone, 0.0);
    for method in METHODS {
        AREA_PROBES.with(|count| count.set(0));
        assert_eq!(
            refits(method, &design, &candidate, &original),
            [] as [FlatRefit; 0]
        );
        assert!(AREA_PROBES.with(std::cell::Cell::get) > 2);
    }
}

#[test]
fn a_reachable_second_table_is_refitted_to_within_two_percent_in_length() {
    let baseline = two_tables(0.45, 0.32);
    let original = analyze(&baseline, false).unwrap();
    let (_, target) = direct_mesh_area(&baseline, &original.solved, TABLE, 0.32).unwrap();
    let design = two_tables(0.45, 0.2);
    let candidate = analyze(&design, false).unwrap();
    let (_, grown) = direct_mesh_area(&design, &candidate.solved, TABLE, 0.2).unwrap();
    assert!(target > 0.0 && grown > 1.1 * target);
    for method in METHODS {
        let fitted = refits(method, &design, &candidate, &original);
        assert_eq!(fitted.len(), 1, "{method:?}");
        assert_eq!(fitted[0].tier_index, TABLE);
        let mast = fitted[0].new_mast;
        assert!((mast - 0.32).abs() < 1e-3);
        let (_, area) = direct_mesh_area(&design, &candidate.solved, TABLE, mast).unwrap();
        let error = ((area / target).sqrt() - 1.0).abs();
        assert!(error <= 0.02, "{method:?}: {area} vs {target}");
    }
}

#[test]
fn bracket_endpoints_are_inclusive_but_the_next_area_outside_is_refused() {
    // Both endpoints cut real table facets. A second table disables patching
    // so both methods see the exact mesh areas, even at the high endpoint.
    let design = two_tables(0.45, 0.2);
    let candidate = analyze(&design, false).unwrap();
    let scale = 0.32 / BRACKET_HIGH_FRACTION;
    let low = scale * BRACKET_LOW_FRACTION;
    let high = scale * BRACKET_HIGH_FRACTION;
    let (_, largest) = direct_mesh_area(&design, &candidate.solved, TABLE, low).unwrap();
    let (_, smallest) = direct_mesh_area(&design, &candidate.solved, TABLE, high).unwrap();
    assert!(largest > smallest && smallest > 0.0);
    for method in METHODS {
        let fit = |target| {
            let mut work = candidate.solved.clone();
            bisect_mast(
                Probes::new(&design, TABLE, method),
                &mut work,
                target,
                scale,
                &[],
                &|| false,
            )
        };
        assert_eq!(fit(largest), Some(flat_offset(low)));
        assert_eq!(fit(smallest), Some(flat_offset(high)));
        assert_eq!(fit(largest.next_up()), None);
        assert_eq!(fit(smallest.next_down()), None);
    }
}

#[test]
fn refitting_the_first_table_shifts_the_culet_and_both_keep_their_area() {
    // At first the duplicate contributes no plane. Restoring the first
    // table separates the two planes, shifting the culet one slot later.
    let baseline = two_tables(0.2, 0.32);
    let original = analyze(&baseline, false).unwrap();
    let mut design = two_tables(0.32, 0.32);
    design.tiers[CULET].constraint = MeetConstraint::ScaleReference(0.75);
    let candidate = analyze(&design, false).unwrap();
    assert!(candidate.ranges[TABLE].is_empty());
    assert_eq!(
        candidate.ranges[CULET].start + 1,
        original.ranges[CULET].start
    );
    for method in METHODS {
        let fitted = refits(method, &design, &candidate, &original);
        assert_eq!(fitted.len(), 2, "{method:?}: {fitted:?}");
        assert_eq!(fitted[0].tier_index, FIRST);
        assert_eq!(fitted[1].tier_index, CULET);
        let mut applied = design.clone();
        for change in fitted {
            applied.tiers[change.tier_index].constraint =
                MeetConstraint::ScaleReference(change.new_mast);
        }
        let result = analyze(&applied, false).unwrap();
        assert_eq!(result.ranges[CULET], original.ranges[CULET]);
        for tier in [FIRST, CULET] {
            let (_, target) = direct_mesh_area(
                &baseline,
                &original.solved,
                tier,
                original.solved[tier].mast,
            )
            .unwrap();
            let (_, area) =
                direct_mesh_area(&applied, &result.solved, tier, result.solved[tier].mast).unwrap();
            assert!(target > 0.0);
            let error = ((area / target).sqrt() - 1.0).abs();
            assert!(error <= 0.02, "{method:?} tier {tier}: {area} vs {target}");
        }
    }
}
