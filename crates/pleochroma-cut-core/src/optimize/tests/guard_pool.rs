//! Tests for the girdle/table guard ([`super::super::guard`]) and for the bounded
//! candidate pool ([`super::super::pool`]).

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveWeights,
        candidate::{self, BaselineWarningCounts, CandidateOutcome},
        guard::{self, ShapeGuard},
        pool::{CandidatePool, PoolEntry},
    },
    fixtures::{brilliant, imported_rbc},
    stand_ins::{imported, on_each},
};
use crate::design::{
    Design, FacetSide, GirdleBand, KNIFE_EDGE_GAP, girdle_band_in, mast_through, tier_hinges,
    tier_plane_ranges,
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::{MeetConstraint, SolvedTier},
        stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh, measure_solid},
    },
    optics::materials::GemMaterial,
};

// --- girdle thickness rule (pure) ---

#[test]
fn a_design_with_no_girdle_has_nothing_to_keep() {
    assert!(guard::girdle_admits(None, 0.5, None));
    assert!(guard::girdle_admits(None, 0.5, Some(0.01)));
}

#[test]
fn a_vanished_girdle_is_rejected() {
    assert!(!guard::girdle_admits(Some(0.1), 0.5, None));
    assert!(!guard::girdle_admits(Some(0.1), 0.0, Some(0.0)));
}

#[test]
fn a_girdle_thinner_than_the_fraction_is_rejected_and_one_at_it_is_not() {
    assert!(!guard::girdle_admits(Some(0.1), 0.5, Some(0.049)));
    assert!(guard::girdle_admits(Some(0.1), 0.5, Some(0.05)));
    assert!(guard::girdle_admits(Some(0.1), 0.5, Some(0.2)));
}

// --- girdle thinnest-point rule (pure) ---

/// A measured band; with no live wall there is no band at all.
fn band(min_thickness: f64, live_walls: usize) -> Option<GirdleBand> {
    (live_walls > 0).then_some(GirdleBand {
        min_thickness,
        live_walls,
    })
}

#[test]
fn a_design_with_no_girdle_band_has_nothing_to_keep() {
    assert!(guard::band_admits(None, 0.5, None));
    assert!(guard::band_admits(None, 0.5, band(0.0, 3)));
}

#[test]
fn a_vanished_band_or_a_lost_wall_is_rejected() {
    assert!(!guard::band_admits(band(0.01, 16), 0.5, None));
    assert!(!guard::band_admits(band(0.01, 16), 0.5, band(0.01, 15)));
    assert!(guard::band_admits(band(0.01, 16), 0.5, band(0.01, 16)));
    assert!(guard::band_admits(band(0.01, 16), 0.5, band(0.01, 18)));
}

#[test]
fn a_band_that_runs_to_a_knife_edge_is_rejected_whatever_the_fraction() {
    assert!(!guard::band_admits(band(0.01, 16), 0.0, band(0.0, 16)));
    assert!(!guard::band_admits(
        band(0.01, 16),
        0.0,
        band(KNIFE_EDGE_GAP, 16)
    ));
}

#[test]
fn a_band_thinner_at_its_corners_than_the_fraction_is_rejected_and_one_at_it_is_not() {
    assert!(!guard::band_admits(band(0.01, 16), 0.5, band(0.0049, 16)));
    assert!(guard::band_admits(band(0.01, 16), 0.5, band(0.005, 16)));
    assert!(guard::band_admits(band(0.01, 16), 0.5, band(0.02, 16)));
}

#[test]
fn a_band_that_was_a_knife_edge_already_has_nothing_to_keep_but_its_walls() {
    assert!(guard::band_admits(band(0.0, 16), 0.5, band(0.0, 16)));
    assert!(!guard::band_admits(band(0.0, 16), 0.5, band(0.0, 12)));
}

// --- the guard against real solids ---

/// A solved, meshed design: what the guard measures and checks.
struct Measured {
    design: Design,
    solved: Vec<SolvedTier>,
    planes: Vec<(DVec3, f64)>,
    mesh: SolidMesh,
}

fn measured(design: Design) -> Measured {
    let solved = design.solve().expect("design must solve");
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("design must close");
    };
    Measured {
        design,
        solved,
        planes,
        mesh,
    }
}

fn guard_for(measured: &Measured, fraction: f64) -> ShapeGuard {
    ShapeGuard::measure(
        &measured.design,
        &measured.solved,
        &measured.planes,
        &measured.mesh,
        measure_solid(&measured.planes).as_ref(),
        fraction,
    )
}

fn admits(guard: &ShapeGuard, measured: &Measured) -> bool {
    guard.admits(
        &measured.design,
        &measured.solved,
        &measured.planes,
        &measured.mesh,
        measure_solid(&measured.planes).as_ref(),
    )
}

/// Runs `check` on the measured stand-in, then on the measured library design.
fn on_each_measured(check: impl Fn(&Design)) {
    on_each(imported(), imported_rbc(), check);
}

/// The fixture's girdle band must be live for the girdle tests below to mean anything.
fn assert_has_girdle(measured: &Measured) {
    let thickness = measure_solid(&measured.planes).and_then(|m| m.girdle_thickness);
    assert!(
        thickness.is_some_and(|t| t > 0.0),
        "the stone must have a live girdle band, got {thickness:?}"
    );
}

#[test]
fn the_starting_design_always_passes_its_own_guard() {
    on_each_measured(|design| {
        let start = measured(design.clone());
        assert_has_girdle(&start);
        let guard = guard_for(&start, 1.0);
        assert!(
            admits(&guard, &start),
            "a design is exactly as thick as itself"
        );
    });
}

#[test]
fn a_girdle_thinner_than_the_requested_fraction_of_the_start_is_rejected() {
    on_each_measured(|design| {
        let start = measured(design.clone());
        assert_has_girdle(&start);
        // Asking for 1.5 times the starting band means no design of the same thickness
        // qualifies, which is what a band that has thinned to two thirds looks like from
        // the other side.
        let strict = guard_for(&start, 1.5);
        assert!(!admits(&strict, &start));
        let lenient = guard_for(&start, 0.5);
        assert!(admits(&lenient, &start));
    });
}

/// `ShapeGuard::measure` reads the girdle thickness from the metrics the caller
/// holds and measures no solid of its own. A guard given no metrics has no girdle to keep and
/// admits the start at any fraction, while the same guard given the start's metrics holds it to
/// that fraction: were the metrics measured inside `measure`, the two guards would agree.
#[test]
fn the_guard_takes_the_girdle_from_the_metrics_it_is_given() {
    on_each_measured(check_guard_reads_given_metrics);
}

fn check_guard_reads_given_metrics(design: &Design) {
    let start = measured(design.clone());
    assert_has_girdle(&start);
    let measure = |metrics| {
        ShapeGuard::measure(
            &start.design,
            &start.solved,
            &start.planes,
            &start.mesh,
            metrics,
            1.5,
        )
        .with_thinnest_fraction(Some(0.0))
    };
    let held = measure_solid(&start.planes);
    assert!(!admits(&measure(held.as_ref()), &start));
    assert!(admits(&measure(None), &start));
}

#[test]
fn a_lost_table_facet_is_rejected() {
    // The table: tier 0 of the stand-in, tier 11 of RBC-445.
    on_each(
        (imported(), 0),
        imported_rbc().map(|design| (design, 11)),
        check_lost_table,
    );
}

fn check_lost_table((design, table): &(Design, usize)) {
    let table = *table;
    let start = measured(design.clone());
    assert_has_girdle(&start);
    let guard = guard_for(&start, 0.5);
    assert!(admits(&guard, &start));

    // Lift the +0.0 table's plane above the stone: the facet no longer reaches the solid,
    // so its ring is gone and the guard must say no.
    let mut lifted = start.design;
    assert_eq!(lifted.tiers[table].angle_deg.to_bits(), 0.0f64.to_bits());
    lifted.tiers[table].constraint = MeetConstraint::ScaleReference(9.0);
    let lifted = measured(lifted);
    assert!(
        !admits(&guard, &lifted),
        "a candidate without the table facet must be rejected"
    );
}

/// The girdle thickness `measure_solid` reports.
fn measured_thickness(measured: &Measured) -> f64 {
    measure_solid(&measured.planes)
        .and_then(|metrics| metrics.girdle_thickness)
        .expect("the stone has a girdle")
}

/// The pivot a break facet turns about to pinch the band: the extreme girdle-wall vertex of
/// the tier's first live facet (the highest for a crown facet, the lowest for a pavilion
/// facet), with tied vertices combined into the midpoint of their bounding box.
///
/// `design::tier_hinges` pivots on the girdle outline corner instead, which keeps the corner
/// and so cannot pinch the band. The guard must still refuse a band that runs out between
/// the walls, so the fixture builds this pivot itself. Turning about it moves the corners
/// while the overall extent stays.
fn extreme_wall_vertex(
    measured: &Measured,
    range: &std::ops::Range<usize>,
    side: FacetSide,
) -> DVec3 {
    let (_, ring) = range
        .clone()
        .find_map(|plane| {
            measured
                .mesh
                .rings
                .iter()
                .find(|(index, ring)| *index == plane && ring.len() >= 3)
        })
        .expect("the tier has a live facet");
    let on_wall: Vec<DVec3> = ring
        .iter()
        .copied()
        .filter(|vertex| {
            measured.planes.iter().any(|&(normal, offset)| {
                normal.y.abs() <= 1e-6 && (normal.dot(*vertex) - offset).abs() <= 1e-7
            })
        })
        .collect();
    let key = |vertex: &DVec3| match side {
        FacetSide::Crown => -vertex.y,
        FacetSide::Pavilion => vertex.y,
    };
    let best = on_wall.iter().map(key).fold(f64::INFINITY, f64::min);
    assert!(best.is_finite(), "the facet touches a girdle wall");
    let (low, high) = on_wall
        .iter()
        .filter(|vertex| key(vertex) <= best + 1e-6)
        .fold(
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
            |(low, high), vertex| (low.min(*vertex), high.max(*vertex)),
        );
    (low + high) * 0.5
}

/// The standard brilliant's two break facets (`start`'s Upper and Lower Girdle) turned
/// steeper about their extreme girdle-wall vertices (see [`extreme_wall_vertex`]), by `share`
/// of the full turn the pinch test below uses: `0.0` is `start` itself, `1.0` the angles 45.3
/// and -46.24.
fn pinch_turned(start: &Measured, share: f64) -> Measured {
    let hinges = tier_hinges(&start.design, &start.solved);
    let ranges = tier_plane_ranges(&start.design, &start.solved);
    let mut turned = start.design.clone();
    for (name, full_turn) in [("Upper Girdle", 45.3), ("Lower Girdle", -46.24)] {
        let index = turned
            .tiers
            .iter()
            .position(|tier| tier.name == name)
            .expect("the tier exists");
        let angle = start.design.tiers[index]
            .angle_deg
            .mul_add(1.0 - share, full_turn * share);
        let hinge = hinges[&index];
        let pivot = extreme_wall_vertex(start, &ranges[index], hinge.side);
        let mast = mast_through(angle, hinge.azimuth_rad, hinge.side, pivot);
        turned.tiers[index].angle_deg = angle;
        turned.tiers[index].constraint = MeetConstraint::ScaleReference(mast);
    }
    measured(turned)
}

/// The girdle band of a measured design: its thinnest point and live walls.
fn band_of(measured: &Measured) -> Option<GirdleBand> {
    let ranges = tier_plane_ranges(&measured.design, &measured.solved);
    girdle_band_in(&measured.design, &ranges, &measured.planes, &measured.mesh)
}

/// A facet turned about its extreme wall vertex leaves the overall girdle thickness unchanged,
/// so that figure cannot see the band pinch out between the walls. The guard measures the
/// thinnest point too and refuses it.
#[test]
fn a_band_that_pinches_at_its_corners_is_rejected_while_the_measured_thickness_stays() {
    let start = measured(brilliant());
    let guard = guard_for(&start, 0.5);
    assert!(admits(&guard, &start), "a design passes its own guard");

    // Both break facets turned steeper about their girdle edges.
    let turned = pinch_turned(&start, 1.0);

    let (before, after) = (measured_thickness(&start), measured_thickness(&turned));
    assert!(
        (before - after).abs() < 1e-6,
        "the measured thickness is {before} before and {after} after"
    );
    assert!(
        guard::girdle_admits(Some(before), 0.5, Some(after)),
        "the thickness check alone is blind to this"
    );
    assert!(
        !admits(&guard, &turned),
        "the band pinches out at the corners and must be refused"
    );
}

/// The pinch-turned brilliant whose band reads `target` times the start's thinnest point at its
/// corners, found by bisecting the share of the full turn (the corners close steadily as the
/// facets turn, and the girdle's extreme vertices, so its overall thickness, stay put).
///
/// The angles are not written down because they depend on the stone's geometry: the share is
/// the one that makes the corners read `target`, whatever the planes give.
fn pinched_to(start: &Measured, target: f64) -> Measured {
    let start_band = band_of(start).expect("the start has a girdle band");
    let keeps_walls_and_target = |turned: &Measured| {
        band_of(turned).is_some_and(|band| {
            band.live_walls >= start_band.live_walls
                && band.min_thickness >= target * start_band.min_thickness
        })
    };
    // `kept` always reads at least the target (the start itself does) and `lost` always less
    // (the full turn pinches the band out).
    let (mut kept, mut lost) = (0.0_f64, 1.0_f64);
    for _ in 0..16 {
        let middle = kept.midpoint(lost);
        if keeps_walls_and_target(&pinch_turned(start, middle)) {
            kept = middle;
        } else {
            lost = middle;
        }
    }
    pinch_turned(start, kept)
}

/// The guard's two floors, one for the overall girdle thickness and one for the band's thinnest
/// point, are each applied to their own figure and no other.
///
/// The candidate is a milder pinch than the one above: its overall thickness is the start's
/// (ratio 1.0) while its corners read about 0.7 of the start's, so the two figures differ. A
/// guard that took the stricter floor for both would answer every case below the way it
/// answers when the floors are the same, which is how this tells separate floors from one.
#[test]
fn the_overall_floor_and_the_thinnest_floor_are_independent() {
    let start = measured(brilliant());
    let turned = pinched_to(&start, 0.7);
    let overall = measured_thickness(&turned) / measured_thickness(&start);
    let thinnest = band_of(&turned).expect("a girdle band").min_thickness
        / band_of(&start).expect("a girdle band").min_thickness;
    assert!(
        (overall - 1.0).abs() < 1e-5,
        "the overall thickness must stay the start's, ratio {overall}"
    );
    assert!(
        (0.55..0.85).contains(&thinnest),
        "the corners must read between the two floors below, ratio {thinnest}"
    );
    let guard_with = |girdle_floor: f64, band_floor: f64| {
        guard_for(&start, girdle_floor).with_thinnest_fraction(Some(band_floor))
    };
    // The start is exactly as thick as itself in both figures, so floors of 1.0 let it through.
    assert!(admits(&guard_with(1.0, 1.0), &start));
    assert!(admits(&guard_with(0.5, 0.5), &start));
    // A strict floor on the overall figure and a lenient one on the corners admit the pinched
    // stone (its overall figure is the start's); the stricter-for-both reading refuses it.
    assert!(
        admits(&guard_with(0.9, 0.5), &turned),
        "ratios {overall}, {thinnest}"
    );
    assert!(!admits(&guard_with(0.9, 0.9), &turned));
    // The other way round: a strict floor on the corners refuses it, and a lenient overall
    // floor does not save it.
    assert!(
        !admits(&guard_with(0.5, 0.9), &turned),
        "ratios {overall}, {thinnest}"
    );
    assert!(admits(&guard_with(0.5, 0.5), &turned));
    // A floor above 1.0 on the overall figure refuses it though the corners' floor is lenient.
    assert!(!admits(&guard_with(1.5, 0.5), &turned));
    // Without a floor of its own the thinnest point takes the girdle fraction, as it always did.
    assert!(admits(
        &guard_for(&start, 0.5).with_thinnest_fraction(None),
        &turned
    ));
    assert!(!admits(
        &guard_for(&start, 0.9).with_thinnest_fraction(None),
        &turned
    ));
    assert!(!admits(
        &guard_for(&start, 1.5).with_thinnest_fraction(None),
        &start
    ));
}

#[test]
fn tier_plane_ranges_cover_every_tier_in_order_after_the_preform() {
    on_each_measured(|design| {
        let start = measured(design.clone());
        let ranges = tier_plane_ranges(&start.design, &start.solved);
        assert_eq!(ranges.len(), start.design.tiers.len());
        let preform_len = start.design.preform.planes().len();
        assert_eq!(ranges[0].start, preform_len);
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "ranges must be contiguous");
        }
        assert_eq!(ranges.last().map(|r| r.end), Some(start.planes.len()));
    });
}

/// The guard is wired into the candidate gate: the same design that is accepted
/// without a guard is rejected under a guard it cannot satisfy.
#[test]
fn evaluate_candidate_rejects_what_the_guard_rejects() {
    on_each_measured(check_candidate_gate_uses_guard);
}

fn check_candidate_gate_uses_guard(design: &Design) {
    let start = measured(design.clone());
    assert_has_girdle(&start);
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let baseline = BaselineWarningCounts::count(&crate::check_manufacturability(
        &start.design,
        &start.solved,
        crate::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let evaluate = |guard: Option<&ShapeGuard>| {
        candidate::evaluate_candidate(
            &start.design,
            &candidate::Scoring::for_test(
                &material,
                &weights,
                &baseline,
                CANONICAL_LIGHTING_PRESET,
                guard,
                None,
                candidate::preform_volume(&start.design),
            ),
        )
    };
    assert!(matches!(evaluate(None), CandidateOutcome::Accepted { .. }));
    let lenient = guard_for(&start, 0.5);
    assert!(matches!(
        evaluate(Some(&lenient)),
        CandidateOutcome::Accepted { .. }
    ));
    let strict = guard_for(&start, 1.5);
    assert!(matches!(
        evaluate(Some(&strict)),
        CandidateOutcome::Rejected
    ));
}

// --- the candidate pool ---

fn entry(angles: &[f64], score: f32) -> PoolEntry {
    PoolEntry {
        design: None,
        angles: angles.to_vec(),
        score,
        start: 0,
    }
}

fn kept(pool: &CandidatePool) -> Vec<PoolEntry> {
    pool.entries().to_vec()
}

#[test]
fn a_pool_of_one_is_disabled_and_keeps_nothing() {
    let mut pool = CandidatePool::new(1, 0.125);
    assert!(!pool.is_enabled());
    pool.offer(vec![0.0], 1.0);
    assert_eq!(kept(&pool).len(), 0);
    assert!(!CandidatePool::new(0, 0.125).is_enabled());
    assert!(CandidatePool::new(2, 0.125).is_enabled());
}

#[test]
fn the_pool_keeps_the_best_states_sorted_and_bounded() {
    let mut pool = CandidatePool::new(3, 0.5);
    for (angle, score) in [(0.0, 5.0), (1.0, 3.0), (2.0, 4.0), (3.0, 6.0), (4.0, 7.0)] {
        pool.offer(vec![angle], score);
    }
    // Capacity 3, so the three best states stay: 3.0, 4.0 and 5.0.
    assert_eq!(
        kept(&pool),
        vec![entry(&[1.0], 3.0), entry(&[2.0], 4.0), entry(&[0.0], 5.0)]
    );
}

#[test]
fn rivals_leave_out_the_best_state_and_keep_one_slot_free_for_it() {
    let mut pool = CandidatePool::new(3, 0.5);
    for (angle, score) in [(0.0, 5.0), (1.0, 3.0), (2.0, 4.0)] {
        pool.offer(vec![angle], score);
    }
    // The run's end point is the state at 1.0; the capacity of 3 means two rivals.
    let rivals = pool.rivals(&[1.0]);
    assert_eq!(rivals, vec![entry(&[2.0], 4.0), entry(&[0.0], 5.0)]);
}

#[test]
fn rivals_leave_out_anything_that_resembles_the_best_state() {
    let mut pool = CandidatePool::new(4, 0.5);
    pool.offer(vec![0.0], 1.0);
    pool.offer(vec![3.0], 2.0);
    // The end point sits a tenth of a degree from the first state: that state is the
    // end point for all practical purposes, not an alternative to it.
    let rivals = pool.rivals(&[0.1]);
    assert_eq!(rivals, vec![entry(&[3.0], 2.0)]);
}

/// A pool of three states at 0, 1 and 2 degrees, the best first.
fn three_states() -> CandidatePool {
    let mut pool = CandidatePool::new(3, 0.5);
    for (angle, score) in [(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)] {
        pool.offer(vec![angle], score);
    }
    pool
}

#[test]
fn the_lead_comes_first_among_the_rivals() {
    // The end point is the state at 0; the lead sits a tenth of a degree from the state at 2.
    let rivals = three_states().rivals_led_by_angles((&[0.0][..], None), (&[2.1][..], None));
    assert_eq!(rivals, vec![entry(&[2.0], 3.0), entry(&[1.0], 2.0)]);
}

#[test]
fn a_lead_beyond_the_cut_is_kept_and_comes_first() {
    // The end point resembles no kept state, so all three are rivals and the capacity of
    // three leaves room for two: without the lead the state at 2 would be cut.
    let rivals = three_states().rivals_led_by_angles((&[9.0][..], None), (&[2.0][..], None));
    assert_eq!(rivals, vec![entry(&[2.0], 3.0), entry(&[0.0], 1.0)]);
}

#[test]
fn a_lead_the_pool_does_not_hold_or_that_is_the_end_point_changes_nothing() {
    let plain = three_states().rivals(&[0.0]);
    assert_eq!(
        three_states().rivals_led_by_angles((&[0.0][..], None), (&[7.0][..], None)),
        plain,
        "no kept state resembles the lead"
    );
    assert_eq!(
        three_states().rivals_led_by_angles((&[0.0][..], None), (&[0.1][..], None)),
        plain,
        "the lead is the end point itself, which is no rival"
    );
}

#[test]
fn a_worse_look_alike_is_dropped_and_a_better_one_replaces_the_original() {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer(vec![1.0], 3.0);
    pool.offer(vec![1.2], 3.5);
    assert_eq!(
        kept(&pool),
        vec![entry(&[1.0], 3.0)],
        "1.2 is within half a degree of 1.0 and scores worse: dropped"
    );
    pool.offer(vec![1.2], 2.0);
    assert_eq!(
        kept(&pool),
        vec![entry(&[1.2], 2.0)],
        "a better look-alike evicts the state it resembles"
    );
}

#[test]
fn states_exactly_the_separation_apart_are_distinct() {
    let mut pool = CandidatePool::new(3, 0.125);
    pool.offer(vec![0.0], 1.0);
    pool.offer(vec![0.125], 2.0);
    pool.offer(vec![0.1], 3.0);
    assert_eq!(
        kept(&pool),
        vec![entry(&[0.0], 1.0), entry(&[0.125], 2.0)],
        "0.125 is distinct from 0.0; 0.1 resembles both and scores worse than both"
    );
}

#[test]
fn distinctness_is_over_the_whole_angle_vector() {
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer(vec![0.0, 0.0], 1.0);
    // One angle differs by a full degree: distinct, though the other matches.
    pool.offer(vec![0.0, 1.0], 2.0);
    // Both angles within the separation of the first state: a worse look-alike.
    pool.offer(vec![0.2, 0.2], 3.0);
    assert_eq!(
        kept(&pool),
        vec![entry(&[0.0, 0.0], 1.0), entry(&[0.0, 1.0], 2.0)]
    );
}

#[test]
fn equal_scores_keep_their_arrival_order_and_bad_scores_are_ignored() {
    let mut pool = CandidatePool::new(4, 0.5);
    pool.offer(vec![0.0], 1.0);
    pool.offer(vec![5.0], 1.0);
    pool.offer(vec![9.0], f32::NAN);
    pool.offer(vec![8.0], f32::INFINITY);
    assert_eq!(kept(&pool), vec![entry(&[0.0], 1.0), entry(&[5.0], 1.0)]);
}

/// States of a run with free angles are told apart by their angles alone. A turned anchored
/// tier's mast follows its hinge, so counting masts too would make a state a tenth of a degree
/// from another "distinct". A run with no free angle has only its masts to go by.
#[test]
fn a_run_with_free_angles_tells_states_apart_by_their_angles_alone() {
    // A pavilion main: tier 5 of the stand-in, tier 0 of RBC-445.
    on_each(
        (imported(), 5),
        imported_rbc().map(|design| (design, 0)),
        check_pool_tells_states_apart,
    );
}

fn check_pool_tells_states_apart((design, tier): &(Design, usize)) {
    let tier = *tier;
    let MeetConstraint::ScaleReference(mast) = design.tiers[tier].constraint else {
        panic!("an imported tier is pinned");
    };
    let mut nudged = design.clone();
    nudged.tiers[tier].angle_deg += 0.1;
    nudged.tiers[tier].constraint = MeetConstraint::ScaleReference(mast * 1.01);

    // The tier's angle is free: the nudged state is the same candidate, and the better score
    // of the two is what stays.
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_design(design, &[tier], 2.0);
    pool.offer_design(&nudged, &[tier], 1.0);
    let entries = kept(&pool);
    assert_eq!(entries.len(), 1, "a tenth of a degree is one candidate");
    assert_eq!(entries[0].score.to_bits(), 1.0f32.to_bits());
    assert!(
        pool.rivals_for_design(&nudged, &[tier]).is_empty(),
        "the end point's own look-alike is no rival"
    );

    // No angle is free: the masts are the state, and these two differ.
    let mut pool = CandidatePool::new(3, 0.5);
    pool.offer_design(design, &[], 2.0);
    pool.offer_design(&nudged, &[], 1.0);
    assert_eq!(kept(&pool).len(), 2, "a mast-only run keeps both");
}

/// A state keeps the start it was seen on through the pool: a pool offers its states on
/// the start it was told (a second descent numbers its starts after the first's), a
/// descent's states can be shifted behind the starts before it, and a state that evicts a
/// look-alike takes the look-alike's place with its own start.
#[test]
fn a_pool_state_keeps_the_start_it_was_seen_on() {
    let mut first = CandidatePool::new(4, 0.5);
    first.offer(vec![0.0], 1.0);
    assert_eq!(
        kept(&first)[0].start,
        0,
        "a pool offers on start 0 at first"
    );

    let mut second = CandidatePool::new(4, 0.5).offering_on_start(3);
    second.offer(vec![5.0], 2.0);
    assert_eq!(kept(&second)[0].start, 3);

    let shifted = second.shifted_starts(2);
    assert_eq!(
        kept(&shifted)[0].start,
        5,
        "raised behind the earlier starts"
    );

    let mut merged = shifted;
    for entry in first.into_entries() {
        merged.offer_entry(entry);
    }
    let starts: Vec<usize> = kept(&merged).iter().map(|entry| entry.start).collect();
    assert_eq!(
        starts,
        vec![0, 5],
        "each state keeps its own start, best first"
    );

    merged.offer_entry(entry(&[5.1], 0.5).on_start(7));
    let kept_now = kept(&merged);
    assert_eq!(
        kept_now[0].start, 7,
        "the better look-alike brings its own start"
    );
    assert_eq!(kept_now.len(), 2, "and evicted the state it resembles");
}

#[test]
fn a_zero_separation_is_raised_so_identical_states_are_never_distinct() {
    let mut pool = CandidatePool::new(3, 0.0);
    pool.offer(vec![1.0], 2.0);
    pool.offer(vec![1.0], 3.0);
    assert_eq!(kept(&pool), vec![entry(&[1.0], 2.0)]);
}
