//! Tests for the three-phase pipeline: phase-1 rank-1/named-meet selection,
//! determinism, and progress reporting. The cancellation and refusal contracts
//! live in `tests_refusal`.

use std::collections::BTreeMap;

use glam::DVec3;

use super::{
    super::{
        MeetConstraint, MeetTierInput, SolveControl, SolvePhase, SolveProgress, SolveStrategy,
        SolvedTierFacts, solve_meet_points_verified,
    },
    context::SolveContext,
    exceeds_plane_cap,
    pipeline::block_estimate,
    solve_meet_points, solve_meet_points_with, solve_meet_points_with_facts,
};
use crate::geometry::stone_metrics::ExternalProportions;
use pleochroma_vault::test_designs::{self, TestDesign};

/// Hand-verifiable case: a square girdle wall plus flat table/culet (all three
/// given as scale references) fully cap a box `[-1,1] x [-0.6,0.6] x [-1,1]`. A
/// fourth facet at 45 degrees, azimuth 45 degrees (pointed straight at one of
/// the box's corner edges) must land on a *vertex level* of the box's corner
/// arrangement. Under the rank-1 prior that is the second-highest corner value
/// in its normal direction: for unit normal `n = (0.5, 1/sqrt2, 0.5)` the box
/// corners give values `+-0.5 +- 0.6/sqrt2 +- 0.5`, whose distinct levels are
/// `1 + 0.6/sqrt2` (first touch), then `1 - 0.6/sqrt2` (the rank-1 level this
/// solver must select), then lower ones.
#[test]
fn selects_the_rank1_vertex_level_against_a_capped_box() {
    let gear = 4;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];

    let solved = solve_meet_points(gear, &tiers);
    assert_eq!(solved.len(), 4);
    for s in &solved[..3] {
        assert_eq!(s.strategy, SolveStrategy::ScaleReference);
    }
    assert_eq!(
        solved[3].strategy,
        SolveStrategy::DependencyOrder,
        "detail: {}",
        solved[3].detail
    );
    let expected = std::f64::consts::FRAC_1_SQRT_2.mul_add(-0.6, 1.0);
    assert!(
        (solved[3].mast - expected).abs() < 1e-6,
        "expected the rank-1 vertex level {expected}, solver produced {} (detail: {})",
        solved[3].mast,
        solved[3].detail
    );
}

/// A committed level override (`overrides` of `run_pipeline`, the move of the repair
/// search) forces the tier onto that vertex level: level 0 of the capped box is the
/// first-touch level, not the rank-1 one, and phase 3 keeps it there.
#[test]
fn a_level_override_forces_the_tier_onto_that_vertex_level() {
    let gear = 4;
    let anchor = |angle_deg: f64, indices: Vec<f64>, mast: f64| MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    };
    let tiers = vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, vec![], 0.6),
        anchor(-0.0, vec![], 0.6),
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let ctx = SolveContext::new(gear, &tiers);
    let control = SolveControl::default();
    let default_run = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("an unused control never cancels");
    assert_eq!(default_run.last_pick[3].map(|(li, _)| li), Some(1));

    let forced = ctx
        .run_pipeline(&BTreeMap::from([(3, 0)]), &BTreeMap::new(), &control)
        .expect("an unused control never cancels");
    assert_eq!(forced.last_pick[3].map(|(li, _)| li), Some(0));
    let first_touch = std::f64::consts::FRAC_1_SQRT_2.mul_add(0.6, 1.0);
    assert!(
        (forced.mast[3] - first_touch).abs() < 1e-6,
        "forced mast {} vs the first-touch level {first_touch}",
        forced.mast[3]
    );
    assert!(forced.mast[3] > default_run.mast[3]);
}

/// The report text of a rank-1 tier names the refinement sweep count and how the sweeps ended.
#[test]
fn the_detail_names_the_refinement_sweep_count_and_its_outcome() {
    let anchor = |angle_deg: f64, indices: Vec<f64>, mast: f64| MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    };
    let tiers = vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, vec![], 0.6),
        anchor(-0.0, vec![], 0.6),
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let ctx = SolveContext::new(4, &tiers);
    let run = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("an unused control never cancels");
    let outcome = if run.converged {
        "converged"
    } else {
        "sweep cap"
    };
    let want = format!(
        "after {} refinement sweep(s) ({outcome})",
        run.refine_sweeps
    );
    let solved = ctx.to_solved(&run);
    assert!(
        solved[3].detail.contains(&want),
        "detail {:?} lacks {want:?}",
        solved[3].detail
    );
}

/// Two non-collinear members recover the exact `a*cos + b*sin` fit; identical members fall
/// back to the `b`-only fit; a lone shallow member cannot support an estimate.
#[test]
fn block_estimate_fits_then_falls_back() {
    let (a, b) = (0.4_f64, 0.9_f64);
    let member = |c: f64, s: f64| (c, s, a.mul_add(c, b * s));
    let (cos_t, sin_t) = (0.5_f64, 0.75_f64.sqrt());
    let fitted = block_estimate(&[member(0.8, 0.6), member(0.6, 0.8)], cos_t, sin_t)
        .expect("independent members");
    let want = a.mul_add(cos_t, b * sin_t);
    assert!((fitted - want).abs() < 1e-12, "{fitted} vs {want}");

    let same = (0.6_f64, 0.8_f64, 1.0_f64);
    let b_only = block_estimate(&[same, same], 0.8, 0.6).expect("sine-only fit");
    assert!(1.25_f64.mul_add(-0.6, b_only).abs() < 1e-12, "{b_only}");

    assert_eq!(block_estimate(&[(1.0, 0.05, 1.0)], 0.5, 0.5), None);
}

/// A stated `"Meet <names>"` reference must override the rank-1 prior: the tier
/// must land exactly on the vertex where its named references meet, even when
/// that is not the rank-1 level of its own arrangement.
#[test]
fn a_stated_named_meet_overrides_the_rank1_prior() {
    // Box as above, plus Y (a 60-degree facet solved by rank-1 first), plus X,
    // which names Y + girdle + table: X must pass through the vertex where those
    // three planes meet.
    let gear = 4;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec!["girdle".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec!["table".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec!["culet".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetNamed(vec![
                "Y".to_string(),
                "girdle".to_string(),
                "table".to_string(),
            ]),
            names: vec!["X".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 60.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec!["Y".to_string()],
            pick: None,
        },
    ];

    // The report text names the named tiers as a suffix after its prose ("constructive named
    // vertex incidence"); the use of the named references is the
    // structured fact `used_named`, which is what this asserts.
    let (solved, facts) = solve_meet_points_with_facts(gear, &tiers, &SolveControl::default())
        .expect("under MAX_PLANES");
    assert_eq!(solved.len(), 5);
    let x = &solved[3];
    assert_eq!(
        x.strategy,
        SolveStrategy::DependencyOrder,
        "X should have solved exactly, got {:?}: {}",
        x.strategy,
        x.detail
    );
    assert!(
        facts[3].used_named,
        "X should have used its stated named references, facts: {:?}, detail: {}",
        facts[3], x.detail
    );

    // Verify the incidence directly: X's plane must pass through a point that
    // also lies on Y's plane, a girdle plane, and the table plane.
    let y = &solved[4];
    let theta_x = 45.0_f64.to_radians();
    let theta_y = 60.0_f64.to_radians();
    let phi = std::f64::consts::FRAC_PI_4; // index 0.5 on a 4-tooth gear
    let n_x = DVec3::new(
        theta_x.sin() * phi.cos(),
        theta_x.cos(),
        theta_x.sin() * phi.sin(),
    );
    let n_y = DVec3::new(
        theta_y.sin() * phi.cos(),
        theta_y.cos(),
        theta_y.sin() * phi.sin(),
    );
    // Vertex of {Y, girdle at azimuth 0 (n = +x), table (n = +y)}:
    let m = glam::DMat3::from_cols(n_y, DVec3::X, DVec3::Y).transpose();
    let v = m.inverse() * DVec3::new(y.mast, 1.0, 0.6);
    assert!(
        (n_x.dot(v) - x.mast).abs() < 1e-6,
        "X's mast {} should equal n_x . v = {} at the named meet vertex",
        x.mast,
        n_x.dot(v)
    );
}

/// `solve_meet_points_with_facts` returns the same tiers as `solve_meet_points_with` and
/// reports the named-rule use as data: the facts agree with the prose of `detail`, so
/// a caller never has to parse it.
#[test]
fn the_facts_say_which_tier_used_its_named_references() {
    let gear = 4;
    let anchor = |angle_deg: f64, indices: Vec<f64>, mast: f64, name: &str| MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![name.to_string()],
        pick: None,
    };
    let tiers = vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        anchor(0.0, vec![], 0.6, "table"),
        anchor(-0.0, vec![], 0.6, "culet"),
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetNamed(vec![
                "Y".to_string(),
                "girdle".to_string(),
                "table".to_string(),
            ]),
            names: vec!["X".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 60.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec!["Y".to_string()],
            pick: None,
        },
    ];
    let control = SolveControl::default();
    let (solved, facts) =
        solve_meet_points_with_facts(gear, &tiers, &control).expect("under MAX_PLANES");
    let plain = solve_meet_points_with(gear, &tiers, &control).expect("under MAX_PLANES");
    assert_eq!(solved.len(), facts.len());
    for (a, b) in solved.iter().zip(&plain) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
        assert_eq!(a.detail, b.detail);
    }
    for (i, (s, f)) in solved.iter().zip(&facts).enumerate() {
        // The prose names the named-vertex rule exactly where the fact says it was used.
        assert_eq!(
            f.used_named,
            s.detail.contains("constructive named vertex incidence"),
            "tier {i}: {}",
            s.detail
        );
        assert_eq!(
            f.named_fallback.is_some(),
            s.detail.contains("named fallback"),
            "tier {i}: {}",
            s.detail
        );
    }
    assert!(facts[3].used_named, "X used its named references");
    assert!(!facts[4].used_named && facts[4].named_fallback.is_none());
    assert_eq!(
        facts[0],
        SolvedTierFacts {
            constructive: crate::geometry::meet_solver::ConstructiveConstraints {
                cause: crate::geometry::meet_solver::ConstructiveCause::Anchor,
                ..Default::default()
            },
            ..SolvedTierFacts::default()
        },
    );
}

/// A refused solve names its reason: a NaN angle on a 6-plane-sized design is not the
/// plane cap, and a non-finite anchor does not come back as a given scale reference.
#[test]
fn a_refused_solve_names_the_reason_not_always_the_plane_cap() {
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(f64::NAN),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: f64::NAN,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let solved = solve_meet_points(4, &tiers);
    assert_eq!(solved.len(), 2);
    for s in &solved {
        assert_eq!(s.strategy, SolveStrategy::Failed, "{}", s.detail);
        assert!(!s.detail.contains("plane cap"), "{}", s.detail);
        assert!(s.detail.contains("non-finite"), "{}", s.detail);
        assert!(s.mast.is_finite());
    }
    let (verified, _report) =
        solve_meet_points_verified(4, &tiers, &ExternalProportions::default(), &[]);
    assert!(verified.iter().all(|s| !s.detail.contains("plane cap")));

    // The over-cap refusal keeps its wording, which callers key on.
    let indices: Vec<f64> = (0..401).map(f64::from).collect();
    let over = vec![MeetTierInput {
        angle_deg: 90.0,
        indices,
        constraint: MeetConstraint::MeetExisting,
        names: vec![],
        pick: None,
    }];
    let capped = solve_meet_points(400, &over);
    assert!(
        capped[0].detail.contains("400-plane cap"),
        "{}",
        capped[0].detail
    );
    // Callers ask the input, not the prose.
    assert!(exceeds_plane_cap(&over));
    assert!(!exceeds_plane_cap(&tiers));
}

/// A square column of half width 1 with a four-sided roof on each end, and a shallow
/// four-sided facet set on the crown that the solve has to place itself.
const GENERATED_DESIGN: &str = "GemCad 5.0\n\
    g 4 0.0\n\
    y 1 n\n\
    I 1.54\n\
    a 90.0 1.0 1 2 3 4\n\
    a -45.0 1.0606601717798212 1 2 3 4\n\
    a 45.0 1.0606601717798212 1 2 3 4\n\
    a 20.0 1.0 1 2 3 4\n";

/// Runs `check` on [`GENERATED_DESIGN`], then on `RoundTrichecker12` when the library holds
/// it, each with its first three tiers as anchors (one per block).
fn on_generated_and_library(caller: &str, check: fn(u32, &[MeetTierInput])) {
    let run = |text: &str| {
        let schedule = pleochroma_formats::asc::parse_asc(text).expect("must parse");
        let mut tiers = super::super::meet_tier_inputs_from_asc(&schedule);
        for (tier, input) in schedule.tiers.iter().zip(&mut tiers).take(3) {
            input.constraint = MeetConstraint::ScaleReference(tier.mast);
        }
        assert!(tiers.len() > 3, "a tier is left to solve");
        check(schedule.gear_teeth_abs(), &tiers);
    };
    run(GENERATED_DESIGN);
    let Some(text) = test_designs::asc(TestDesign::RoundTrichecker12) else {
        test_designs::report_skip(&format!("{caller}: not run on the library design"));
        return;
    };
    run(&text);
}

/// Two identical calls produce byte-identical results.
#[test]
fn solving_is_deterministic() {
    on_generated_and_library("solving_is_deterministic", check_determinism);
}

fn check_determinism(gear: u32, tiers: &[MeetTierInput]) {
    let a = solve_meet_points(gear, tiers);
    let b = solve_meet_points(gear, tiers);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!(
            x.mast.to_bits() == y.mast.to_bits(),
            "nondeterministic mast"
        );
        assert_eq!(x.strategy, y.strategy);
        assert_eq!(x.detail, y.detail);
    }
}

/// The progress callback must report [`SolvePhase::Constructive`] before
/// [`SolvePhase::LeastSquares`] before [`SolvePhase::Refine`] (the fixed
/// phase order the module docs describe), `sweep` must never decrease
/// within one phase's own run of reports, and the constructive and refinement phases
/// must reach `blocks_done == blocks_total` at least once. The least-squares phase
/// reports `0` of the total once and is not asserted to reach it.
#[test]
fn solve_meet_points_with_reports_monotonic_progress_reaching_every_phases_total() {
    on_generated_and_library(
        "solve_meet_points_with_reports_monotonic_progress_reaching_every_phases_total",
        check_progress,
    );
}

fn check_progress(gear: u32, tiers: &[MeetTierInput]) {
    let reports: std::cell::RefCell<Vec<SolveProgress>> = std::cell::RefCell::new(Vec::new());
    let record = |p: SolveProgress| reports.borrow_mut().push(p);
    let control = SolveControl::default().reporting(&record);
    let _ = solve_meet_points_with(gear, tiers, &control)
        .expect("under MAX_PLANES, never cancelled");

    let reports = reports.into_inner();
    assert!(!reports.is_empty(), "no progress reported at all");

    // Fixed phase order, no phase revisited once left.
    let phase_rank = |p: SolvePhase| match p {
        SolvePhase::Constructive => 0,
        SolvePhase::LeastSquares => 1,
        SolvePhase::Refine => 2,
    };
    let mut last_rank = 0;
    let mut last_sweep_in_phase = 0u32;
    let mut reached_total: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    for r in &reports {
        let rank = phase_rank(r.phase);
        assert!(
            rank >= last_rank,
            "phase went backwards: {:?} after rank {last_rank}",
            r.phase
        );
        if rank != last_rank {
            last_sweep_in_phase = 0;
        }
        assert!(
            r.sweep >= last_sweep_in_phase,
            "sweep decreased within {:?}: {} after {last_sweep_in_phase}",
            r.phase,
            r.sweep
        );
        last_sweep_in_phase = r.sweep;
        last_rank = rank;
        assert!(
            r.blocks_done <= r.blocks_total,
            "blocks_done exceeded blocks_total: {r:?}"
        );
        assert_eq!(
            r.blocks_total,
            u32::try_from(tiers.len()).expect("the tier count fits u32")
        );
        if r.blocks_done == r.blocks_total {
            reached_total.insert(rank);
        }
    }
    assert!(
        reached_total.contains(&0),
        "Constructive phase never reported blocks_done == blocks_total: {reports:?}"
    );
    assert!(
        reached_total.contains(&2),
        "Refine phase never reported blocks_done == blocks_total: {reports:?}"
    );
}

/// Solved masts scale exactly with the absolute `ScaleReference` anchors, and every tier
/// keeps its [`SolveStrategy`] at any absolute scale. The geometric thresholds are tuned
/// for masts of order 1, so this guards `SolveContext::scale_norm`'s normalisation.
#[test]
fn solve_meet_points_scales_masts_proportionally_with_scale_reference() {
    const GIRDLE: [f64; 16] = [
        0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0,
        90.0,
    ];
    const BREAK: [f64; 16] = [
        95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0,
        85.0,
    ];
    const MAIN: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    const STAR: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];

    let rbc = |k: f64| -> Vec<MeetTierInput> {
        let t = |angle_deg: f64, indices: &[f64], constraint: MeetConstraint| MeetTierInput {
            angle_deg,
            indices: indices.to_vec(),
            constraint,
            names: vec![],
            pick: None,
        };
        vec![
            t(0.0, &[], MeetConstraint::ScaleReference(0.32 * k)),
            t(15.0, &STAR, MeetConstraint::MeetExisting),
            t(34.5, &MAIN, MeetConstraint::MeetExisting),
            t(41.0, &BREAK, MeetConstraint::MeetExisting),
            t(90.0, &GIRDLE, MeetConstraint::ScaleReference(1.0 * k)),
            t(-41.0, &MAIN, MeetConstraint::MeetExisting),
            t(-42.5, &BREAK, MeetConstraint::MeetExisting),
            t(-0.0, &[], MeetConstraint::ScaleReference(0.88 * k)),
        ]
    };

    let gear = 96;
    let baseline = solve_meet_points(gear, &rbc(1.0));
    for &k in &[0.001, 0.01, 0.1, 10.0, 20.0, 40.0, 70.0, 100.0] {
        let solved = solve_meet_points(gear, &rbc(k));
        assert_eq!(solved.len(), baseline.len());
        for (i, (s, b)) in solved.iter().zip(&baseline).enumerate() {
            assert_eq!(
                s.strategy, b.strategy,
                "tier {i}: strategy changed at k={k} ({:?} vs baseline {:?})",
                s.strategy, b.strategy
            );
            let rel = (s.mast / k - b.mast).abs() / b.mast.abs().max(1e-9);
            assert!(
                rel < 1e-6,
                "tier {i}: mast/k {} vs baseline {} at k={k} (rel {rel})",
                s.mast / k,
                b.mast
            );
        }
    }
}
