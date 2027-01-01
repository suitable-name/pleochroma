//! The census measurements.
//!
//! Raw shape deltas under `PreservationPolicy::CENSUS`, the baseline's structure counts and the
//! stable violation kinds. They measure; no verdict of `OPTIMIZE` or `RETARGET` depends on them.

use super::*;
use crate::{
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy, PreservationViolation},
    templates::TEMPLATES,
};

/// Every built-in template at its own schedule and preform, and the concave fixture.
fn census_designs() -> Vec<(String, Design)> {
    let mut designs: Vec<_> = TEMPLATES
        .iter()
        .map(|spec| {
            (
                spec.name.to_owned(),
                Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers()),
            )
        })
        .collect();
    designs.push(("octahedron".to_owned(), octahedron()));
    designs.push(("concave fixture".to_owned(), Design::concave_fixture()));
    designs
}

#[test]
fn measure_deltas_of_the_unchanged_design_is_zero_everywhere() {
    let mut measured = Vec::new();
    for (name, design) in census_designs() {
        let Ok(baseline) = MeetPreservationBaseline::capture(&design) else {
            continue;
        };
        let deltas = baseline
            .measure_deltas(&design)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(deltas.d_aspect.abs() < 1e-12, "{name}: {deltas:?}");
        for delta in [
            deltas.d_table_pts,
            deltas.d_crown,
            deltas.d_pavilion,
            deltas.d_girdle,
        ]
        .into_iter()
        .flatten()
        {
            assert!(delta.abs() < 1e-12, "{name}: {deltas:?}");
        }
        assert!(deltas.junction_disp.abs() < 1e-12, "{name}: {deltas:?}");
        assert_eq!(deltas.travel_width.to_bits(), 0.0_f64.to_bits(), "{name}");
        assert_eq!(deltas.travel_scale.to_bits(), 0.0_f64.to_bits(), "{name}");
        measured.push(name);
    }
    // A template that does not capture is a census row, not a failure here; these three must.
    for required in ["Standard Round Brilliant", "octahedron", "concave fixture"] {
        assert!(
            measured.iter().any(|name| name == required),
            "{required} did not capture: {measured:?}"
        );
    }
}

/// The excesses are bounded by a number (about zero for a pure hinge turn), not merely
/// finite. A ten-degree turn about the girdle outline moves the top apex by more than the constant
/// Retarget bound. The constant policy alone refuses it; the census policy measures it, and the
/// excess over the travel the gate would grant is the repair left after the turn (about zero
/// for a pure hinge turn).
#[test]
fn the_census_policy_accepts_what_the_constant_retarget_refuses_on_a_ten_degree_turn() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).unwrap();
    let turned = crown_turned(&design, 10.0);
    let constant = PreservationPolicy {
        bounds_follow_turn: false,
        ..PreservationPolicy::RETARGET
    };
    assert!(matches!(
        baseline.validate(&turned, constant),
        Err(PreservationViolation::ShapeLimit)
    ));
    baseline
        .validate(&turned, PreservationPolicy::CENSUS)
        .expect("the census limits admit the turned stone");
    let deltas = baseline.measure_deltas(&turned).unwrap();
    assert!(
        deltas.junction_disp > PreservationPolicy::RETARGET.max_junction_displacement,
        "{deltas:?}"
    );
    assert!((deltas.junction_disp - 0.214).abs() < 0.005, "{deltas:?}");
    assert!((deltas.travel_scale - 0.214).abs() < 0.005, "{deltas:?}");
    assert!(deltas.excess_junction().abs() < 0.01, "{deltas:?}");
    // The depth is measured in width units and the travel in the same units, so a pure hinge
    // turn leaves no excess there either.
    if let Some(excess) = deltas.excess_depth() {
        assert!(excess.abs() < 0.01, "{deltas:?}");
    }
}

#[test]
fn measure_deltas_refuses_a_split_apex_with_the_gates_violation() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).unwrap();
    let mut split = design;
    split.tiers[0].angle_deg += 1.0;
    let error = baseline.measure_deltas(&split).unwrap_err();
    assert!(
        ["detached_junction", "lost_facet", "collapsed_edge"].contains(&error.kind()),
        "{error}"
    );
}

#[test]
fn the_octahedron_baseline_reports_its_structure() {
    let baseline = MeetPreservationBaseline::capture(&octahedron()).unwrap();
    let structure = baseline.structure();
    assert_eq!(structure.junctions, 6);
    assert_eq!(structure.live_facets, 8);
    assert_eq!(structure.edges, 12);
    assert_eq!(structure.faces, 8);
    assert!(structure.reach_fallbacks_possible <= 8);
    // An exact design misses its own meets by rounding only.
    assert!(baseline.max_slack() <= 2e-6, "{}", baseline.max_slack());
    // The product identifies meets at three ten-thousandths of the stone.
    assert!((baseline.identify_radius() - 3e-4).abs() <= 1e-18);
    assert!(baseline.width() > 0.0);
    assert!(baseline.shape().aspect.is_finite());
}

/// A surface-annotated violation keeps the inner violation, so its census kind is the
/// inner kind whatever its text says; the kind never comes from parsing the `Display` text.
#[test]
fn kinds_are_stable_strings() {
    let every = [
        (PreservationViolation::Cancelled, "cancelled"),
        (
            PreservationViolation::GeometryIncomplete(
                pleochroma::geometry::stone_metrics::SolidIncompleteReason::ResourceLimit,
            ),
            "geometry_incomplete",
        ),
        (
            PreservationViolation::InvalidBaseline(String::new()),
            "invalid_baseline",
        ),
        (PreservationViolation::Relation(String::new()), "relation"),
        (
            PreservationViolation::TargetResolution(String::new()),
            "target_resolution",
        ),
        (
            PreservationViolation::CandidateTopology(String::new()),
            "candidate_topology",
        ),
        (PreservationViolation::StaleCandidate, "stale_candidate"),
        (
            PreservationViolation::DetachedJunction(0),
            "detached_junction",
        ),
        (PreservationViolation::LostFacet(0), "lost_facet"),
        (PreservationViolation::CollapsedEdge(0), "collapsed_edge"),
        (PreservationViolation::ShapeLimit, "shape_limit"),
        (
            PreservationViolation::GirdleGauge {
                reason: String::new(),
            },
            "girdle_gauge",
        ),
        (PreservationViolation::Unrepresentable, "unrepresentable"),
        (
            PreservationViolation::ProjectionFailed {
                stage: String::new(),
                reason: Box::new(PreservationViolation::ShapeLimit),
            },
            "projection_failed",
        ),
    ];
    let mut seen = Vec::new();
    for (violation, expected) in &every {
        assert_eq!(violation.kind(), *expected);
        assert!(!seen.contains(expected), "{expected} repeats");
        seen.push(*expected);
    }
    // The surface-annotated forms keep the kind of the failure they annotate, as `annotate`
    // wraps it, and print its text before the surface names.
    for wrapped in [
        PreservationViolation::DetachedJunction(0),
        PreservationViolation::LostFacet(0),
        PreservationViolation::CollapsedEdge(0),
    ] {
        let annotated = PreservationViolation::AtSurfaces {
            inner: Box::new(wrapped.clone()),
            surfaces: vec![AffectedSurface::Preform(1)],
        };
        assert_eq!(annotated.kind(), wrapped.kind(), "{wrapped}");
        assert_eq!(
            annotated.to_string(),
            format!("{wrapped} Affected surfaces: rough face 2."),
        );
    }
}

/// A phase is counted by its named slot, and the slot's number is its place in
/// `SearchDiagnostics::phase_calls`; no call site passes a bare literal.
#[test]
fn each_phase_slot_counts_into_its_own_place_in_the_diagnostics() {
    use crate::meet_preservation::telemetry::{PhaseSlot, Telemetry};
    let slots = [
        (PhaseSlot::Baseline, 0),
        (PhaseSlot::Projection, 1),
        (PhaseSlot::Solve, 2),
        (PhaseSlot::Validation, 3),
        (PhaseSlot::FastOptics, 4),
        (PhaseSlot::FullOptics, 5),
        (PhaseSlot::FinalChecks, 6),
    ];
    for (slot, place) in slots {
        let telemetry = Telemetry::default();
        drop(telemetry.phase_slot(slot));
        let mut expected = [0_u64; 7];
        expected[place] = 1;
        assert_eq!(telemetry.snapshot().phase_calls, expected, "{slot:?}");
    }
}

/// The counters of a shared baseline are cumulative, and a run reports its own share
/// with `SearchDiagnostics::since`: the counters after the run less those before it.
#[test]
fn a_run_reports_only_what_accumulated_since_its_start() {
    use crate::meet_preservation::{
        SearchDiagnostics,
        telemetry::{PhaseSlot, Telemetry},
    };
    let telemetry = Telemetry::default();
    drop(telemetry.phase_slot(PhaseSlot::Solve));
    telemetry.iteration();
    let start = telemetry.snapshot();
    drop(telemetry.phase_slot(PhaseSlot::Solve));
    drop(telemetry.phase_slot(PhaseSlot::Solve));
    telemetry.iteration();
    telemetry.rejected();
    let own = telemetry.snapshot().since(&start);
    assert_eq!(own.phase_calls[2], 2);
    assert_eq!(own.iterations, 1);
    assert_eq!(own.rejected, 1);
    // A snapshot taken after the counters were reset reports zero, never an underflow.
    assert_eq!(
        SearchDiagnostics::default().since(&start),
        SearchDiagnostics::default()
    );
}
