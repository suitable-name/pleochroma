//! Tests for picked corners (`MeetTierInput::pick`) and for the stop predicate of a control.
//! They share one fixture; the file was split off `tests.rs` to keep both under the
//! 800-line limit.

use std::{collections::BTreeMap, sync::atomic::AtomicBool};

use glam::{DMat3, DVec3};

use super::{
    super::{
        MeetConstraint, MeetPick, MeetPickPlane, MeetTierInput, SolveControl, SolveError,
        SolvePhase, SolveProgress, SolveStrategy, solve_meet_points_verified,
        try_tier_instance_normals,
    },
    context::SolveContext,
    solve_meet_points, solve_meet_points_with, solve_meet_points_with_facts,
};
use crate::geometry::stone_metrics::ExternalProportions;

const PICK_GEAR: u32 = 8;
const PICK_G1: usize = 0;
const PICK_P1: usize = 1;
const PICK_P2: usize = 2;
const PICK_P3: usize = 3;

/// A girdle `G1` (8 indices, scale `scale`), two pavilion tiers `P1` (even indices) and `P2`
/// (odd indices) anchored at `0.8 * scale`, and a pavilion tier `P3` that meets both.
fn pick_fixture(
    scale: f64,
    p2_angle: f64,
    p3_indices: &[f64],
    pick: Option<MeetPick>,
) -> Vec<MeetTierInput> {
    let tier =
        |angle_deg: f64, indices: &[f64], constraint: MeetConstraint, name: &str| MeetTierInput {
            angle_deg,
            indices: indices.to_vec(),
            constraint,
            names: vec![name.to_string()],
            pick: None,
        };
    vec![
        tier(
            90.0,
            &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            MeetConstraint::ScaleReference(scale),
            "G1",
        ),
        tier(
            -40.0,
            &[0.0, 2.0, 4.0, 6.0],
            MeetConstraint::ScaleReference(0.8 * scale),
            "P1",
        ),
        tier(
            p2_angle,
            &[1.0, 3.0, 5.0, 7.0],
            MeetConstraint::ScaleReference(0.8 * scale),
            "P2",
        ),
        MeetTierInput {
            pick,
            ..tier(
                -60.0,
                p3_indices,
                MeetConstraint::MeetNamed(vec!["P1".to_string(), "P2".to_string()]),
                "P3",
            )
        },
    ]
}

/// A pick of three `(tier position, index)` planes.
fn pick_of(planes: [(usize, f64); 3]) -> MeetPick {
    MeetPick {
        planes: planes.map(|(tier, index)| MeetPickPlane { tier, index }),
    }
}

/// The corner where the three anchored planes `planes` meet, solved with a matrix inverse
/// independent of the solver's own formula.
fn pick_corner(tiers: &[MeetTierInput], planes: [(usize, f64); 3]) -> DVec3 {
    let normals = try_tier_instance_normals(PICK_GEAR, tiers).expect("valid tier inputs");
    let rows = planes.map(|(t, index)| {
        let instance = tiers[t]
            .indices
            .iter()
            .position(|&i| (i - index).abs() < 1e-9)
            .expect("the plane's index exists");
        let MeetConstraint::ScaleReference(mast) = tiers[t].constraint else {
            panic!("a corner plane of the fixture is anchored");
        };
        (normals[t][instance], mast)
    });
    let matrix = DMat3::from_cols(rows[0].0, rows[1].0, rows[2].0).transpose();
    matrix.inverse() * DVec3::new(rows[0].1, rows[1].1, rows[2].1)
}

/// The mast of `P3` through `corner`: the deepest of its instances.
fn pick_mast_through(tiers: &[MeetTierInput], corner: DVec3) -> f64 {
    try_tier_instance_normals(PICK_GEAR, tiers).expect("valid tier inputs")[PICK_P3]
        .iter()
        .map(|n| n.dot(corner))
        .fold(f64::NEG_INFINITY, f64::max)
}

const P3_ALL: [f64; 4] = [0.0, 2.0, 4.0, 6.0];
const GIRDLE_CORNER: [(usize, f64); 3] = [(PICK_P1, 0.0), (PICK_P2, 1.0), (PICK_G1, 0.0)];
const CULET_CORNER: [(usize, f64); 3] = [(PICK_P1, 0.0), (PICK_P2, 1.0), (PICK_P1, 2.0)];

/// A control built with `with_stop` stops a whole solve, in phase 1's cache update and in
/// the refinement sweeps, not only a control carrying a cancel flag.
#[test]
fn a_stop_predicate_cancels_a_whole_solve() {
    let tiers = pick_fixture(1.0, -40.0, &P3_ALL, None);
    let polls = std::cell::Cell::new(0usize);
    let stop_after = 3usize;
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() > stop_after
    };
    let result = solve_meet_points_with(PICK_GEAR, &tiers, &SolveControl::with_stop(&stop));
    assert!(matches!(result, Err(SolveError::Cancelled)), "{result:?}");
    assert!(polls.get() > stop_after);
}

/// A refinement sweep polls the control once per tier (anchors included) on top of
/// the enumeration's polls (once per outer plane and once per middle plane). The stop
/// predicate never fires; the progress reports of phase 3 delimit each sweep, so the polls
/// between its start and end report must be exactly the enumeration's count plus the tier
/// count. Without the per-tier poll in `refine_sweep` the difference is the tier count short.
#[test]
fn a_refinement_sweep_polls_the_control_once_per_tier() {
    let tiers = pick_fixture(1.0, -40.0, &P3_ALL, None);
    let ctx = SolveContext::new(PICK_GEAR, &tiers);
    let polls = std::cell::Cell::new(0usize);
    let stop = || {
        polls.set(polls.get() + 1);
        false
    };
    let marks = std::cell::RefCell::new(Vec::<(u32, usize)>::new());
    let progress = |report: SolveProgress| {
        if report.phase == SolvePhase::Refine {
            marks.borrow_mut().push((report.blocks_done, polls.get()));
        }
    };
    let control = SolveControl::with_stop(&stop).reporting(&progress);
    let result = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("a stop predicate that never fires never cancels");
    assert!(result.refine_sweeps >= 1);

    let tier_count = tiers.len();
    let plane_count = 6 + try_tier_instance_normals(PICK_GEAR, &tiers)
        .expect("valid tier inputs")
        .iter()
        .map(Vec::len)
        .sum::<usize>();
    // The enumeration scans `a` over the real planes (after the six blank ones) and `b`
    // over every later plane: one poll per `a` and one per `(a, b)` pair.
    let real = plane_count - 6;
    let enumeration_polls = real * (real + 1) / 2;
    let marks = marks.into_inner();
    assert_eq!(marks.len(), 2 * result.refine_sweeps);
    for pair in marks.chunks(2) {
        assert_eq!(pair[0].0, 0, "a sweep starts with blocks_done 0");
        assert_eq!(usize::try_from(pair[1].0).expect("fits"), tier_count);
        assert_eq!(
            pair[1].1 - pair[0].1,
            enumeration_polls + tier_count,
            "one poll per tier on top of the enumeration's"
        );
    }
}

/// Without a pick the tier takes the shallowest vertex its named facets share (the girdle
/// corner here). A pick at the girdle gives that same mast, a pick at the culet gives a
/// different one, and each is the mast at which the tier's plane passes through the corner.
#[test]
fn a_picked_corner_sets_the_mast_where_the_shallowest_rule_would_not() {
    let plain = solve_meet_points(PICK_GEAR, &pick_fixture(1.0, -40.0, &P3_ALL, None));
    let reference = pick_fixture(1.0, -40.0, &P3_ALL, None);

    let girdle_corner = pick_corner(&reference, GIRDLE_CORNER);
    let culet_corner = pick_corner(&reference, CULET_CORNER);
    let girdle_mast = pick_mast_through(&reference, girdle_corner);
    let culet_mast = pick_mast_through(&reference, culet_corner);
    assert!(
        (girdle_mast - culet_mast).abs() > 0.1,
        "the two corners must give different masts ({girdle_mast} vs {culet_mast})"
    );
    assert!(
        (plain[PICK_P3].mast - girdle_mast).abs() < 1e-6,
        "without a pick the shallowest level is the girdle corner: {} vs {girdle_mast} ({})",
        plain[PICK_P3].mast,
        plain[PICK_P3].detail
    );

    for (planes, expected, label) in [
        (GIRDLE_CORNER, girdle_mast, "(P1@0, P2@1, G1@0)"),
        (CULET_CORNER, culet_mast, "(P1@0, P2@1, P1@2)"),
    ] {
        let tiers = pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(planes)));
        let (solved, facts) =
            solve_meet_points_with_facts(PICK_GEAR, &tiers, &SolveControl::default())
                .expect("under MAX_PLANES");
        let p3 = &solved[PICK_P3];
        assert_eq!(p3.strategy, SolveStrategy::DependencyOrder, "{}", p3.detail);
        assert!(
            (p3.mast - expected).abs() < 1e-9,
            "picked {label}: mast {} vs expected {expected}",
            p3.mast
        );
        // Every tier with named references also reports them as a suffix of
        // its text; the picked corner is the text's head, and the facts say that the named
        // vertex rule enforced nothing for this tier.
        assert!(
            p3.detail.starts_with(&format!("picked corner {label}")),
            "{}",
            p3.detail
        );
        assert_eq!(facts[PICK_P3].resolved_named, [PICK_P1, PICK_P2]);
        assert!(
            facts[PICK_P3].constructive.enforced_named.is_empty(),
            "{:?}",
            facts[PICK_P3]
        );
    }
}

/// A pick whose indices are shifted by a whole turn of the gear names the same facets: the
/// solve is bit-identical to the unshifted pick.
#[test]
fn a_pick_shifted_by_a_whole_gear_turn_solves_identically() {
    let plain = solve_meet_points(
        PICK_GEAR,
        &pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER))),
    );
    let turn = f64::from(PICK_GEAR);
    for shift in [turn, -turn] {
        let shifted = GIRDLE_CORNER.map(|(tier, index)| (tier, index + shift));
        let solved = solve_meet_points(
            PICK_GEAR,
            &pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(shifted))),
        );
        for (i, (a, b)) in plain.iter().zip(&solved).enumerate() {
            assert_eq!(
                a.mast.to_bits(),
                b.mast.to_bits(),
                "shift {shift}, tier {i}"
            );
            assert_eq!(a.strategy, b.strategy, "shift {shift}, tier {i}");
        }
    }
}

/// A picked corner follows its planes: after an angle of a picked facet's tier changes, the
/// tier's plane still passes through the recomputed corner.
#[test]
fn a_picked_corner_follows_its_planes_when_an_angle_changes() {
    for p2_angle in [-40.0, -37.0, -35.0] {
        let tiers = pick_fixture(1.0, p2_angle, &P3_ALL, Some(pick_of(GIRDLE_CORNER)));
        let corner = pick_corner(&tiers, GIRDLE_CORNER);
        let solved = solve_meet_points(PICK_GEAR, &tiers);
        let mast = solved[PICK_P3].mast;
        let on_plane = try_tier_instance_normals(PICK_GEAR, &tiers).expect("valid tier inputs")
            [PICK_P3]
            .iter()
            .any(|n| (n.dot(corner) - mast).abs() < 1e-9);
        assert!(
            on_plane,
            "P2 at {p2_angle}: no P3 instance passes through the corner (mast {mast}, {})",
            solved[PICK_P3].detail
        );
        assert!((mast - pick_mast_through(&tiers, corner)).abs() < 1e-9);
    }
}

/// A pick that cannot be used solves exactly like the same input without a pick, and the
/// tier's `detail` names the cause.
#[test]
fn an_unusable_pick_solves_as_if_there_were_none() {
    /// A case name, the tier angles, the three picked facets and the expected refusal.
    type Case<'a> = (&'a str, Vec<f64>, [(usize, f64); 3], &'a str);
    let missing = "a picked facet does not exist";
    let parallel = "the picked facets do not meet in one point";
    let range = "the picked point is out of range";
    let cases: Vec<Case> = vec![
        (
            "tier out of range",
            P3_ALL.to_vec(),
            [(9, 0.0), (PICK_P2, 1.0), (PICK_G1, 0.0)],
            missing,
        ),
        (
            "self reference",
            P3_ALL.to_vec(),
            [(PICK_P3, 0.0), (PICK_P2, 1.0), (PICK_G1, 0.0)],
            missing,
        ),
        (
            "missing index",
            P3_ALL.to_vec(),
            [(PICK_P1, 3.0), (PICK_P2, 1.0), (PICK_G1, 0.0)],
            missing,
        ),
        (
            "parallel planes",
            P3_ALL.to_vec(),
            [(PICK_P1, 0.0), (PICK_P1, 0.0), (PICK_P2, 1.0)],
            parallel,
        ),
        (
            "non-positive target",
            vec![0.0],
            [(PICK_P1, 4.0), (PICK_P2, 5.0), (PICK_G1, 4.0)],
            range,
        ),
    ];
    for (label, p3_indices, planes, cause) in cases {
        let control = SolveControl::default();
        let (plain, plain_facts) = solve_meet_points_with_facts(
            PICK_GEAR,
            &pick_fixture(1.0, -40.0, &p3_indices, None),
            &control,
        )
        .expect("under MAX_PLANES");
        let (picked, picked_facts) = solve_meet_points_with_facts(
            PICK_GEAR,
            &pick_fixture(1.0, -40.0, &p3_indices, Some(pick_of(planes))),
            &control,
        )
        .expect("under MAX_PLANES");
        for (i, (a, b)) in plain.iter().zip(&picked).enumerate() {
            assert_eq!(a.mast.to_bits(), b.mast.to_bits(), "{label}: tier {i} mast");
            assert_eq!(a.strategy, b.strategy, "{label}: tier {i} strategy");
        }
        // The solve is the unpicked one in every fact; the text differs by the
        // refusal note, which sits between the solve's prose and the named-tiers suffix.
        assert_eq!(picked_facts, plain_facts, "{label}");
        let note = format!(" (picked corner not usable: {cause})");
        assert!(
            picked[PICK_P3].detail.contains(&note),
            "{label}: {}",
            picked[PICK_P3].detail
        );
        assert_eq!(
            picked[PICK_P3].detail.replacen(&note, "", 1),
            plain[PICK_P3].detail,
            "{label}"
        );
    }
}

/// A picked tier that comes before one of its corner's tiers in file order waits for it and
/// then settles on the pick.
#[test]
fn a_picked_tier_waits_for_later_tiers_of_its_corner() {
    let tier =
        |angle_deg: f64, indices: &[f64], constraint: MeetConstraint, name: &str| MeetTierInput {
            angle_deg,
            indices: indices.to_vec(),
            constraint,
            names: vec![name.to_string()],
            pick: None,
        };
    let tiers = vec![
        tier(
            90.0,
            &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            MeetConstraint::ScaleReference(1.0),
            "G1",
        ),
        tier(
            -40.0,
            &[0.0, 2.0, 4.0, 6.0],
            MeetConstraint::ScaleReference(0.8),
            "P1",
        ),
        MeetTierInput {
            pick: Some(pick_of([(1, 0.0), (3, 1.0), (0, 0.0)])),
            ..tier(
                -60.0,
                &P3_ALL,
                MeetConstraint::MeetNamed(vec!["P1".to_string(), "P2".to_string()]),
                "P3",
            )
        },
        tier(
            -40.0,
            &[1.0, 3.0, 5.0, 7.0],
            MeetConstraint::MeetExisting,
            "P2",
        ),
    ];
    let (solved, facts) = solve_meet_points_with_facts(PICK_GEAR, &tiers, &SolveControl::default())
        .expect("under MAX_PLANES");
    assert_eq!(solved[2].strategy, SolveStrategy::DependencyOrder);
    // The picked corner heads the text; the named tiers are the facts.
    assert!(
        solved[2]
            .detail
            .starts_with("picked corner (P1@0, P2@1, G1@0)"),
        "{}",
        solved[2].detail
    );
    assert_eq!(facts[2].resolved_named, [1, 3]);
    assert!(
        facts[2].constructive.enforced_named.is_empty(),
        "{:?}",
        facts[2]
    );
    assert!(solved[2].mast.is_finite() && solved[2].mast > 0.0);
}

/// The repair search never overrides a picked tier: its phase-1 pick is not a vertex level.
#[test]
fn the_repair_search_leaves_a_picked_tier_alone() {
    let tiers = pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER)));
    let ctx = SolveContext::new(PICK_GEAR, &tiers);
    let result = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("an unused control never cancels");
    assert!(
        result.last_pick[PICK_P3].is_none(),
        "a picked tier carries no vertex-level pick"
    );

    // A closed stone (a flat table on top) and a printed figure the plain solve misses, so
    // the score is finite, not accepted, and the search really runs: its only
    // meet-derived tier is the picked one, which carries no level to move.
    let mut closed = tiers;
    closed.push(MeetTierInput {
        angle_deg: 0.0,
        indices: vec![],
        constraint: MeetConstraint::ScaleReference(0.4),
        names: vec!["T".to_string()],
        pick: None,
    });
    let targets = ExternalProportions {
        hw: Some(5.0),
        ..Default::default()
    };
    let (solved, report) = solve_meet_points_verified(PICK_GEAR, &closed, &targets, &[]);
    assert!(
        report.initial_score.is_finite() && !report.accepted,
        "the search must have something to repair: {report:?}"
    );
    assert_eq!(report.overrides_applied, 0, "{report:?}");
    let plain = solve_meet_points(PICK_GEAR, &closed);
    assert_eq!(
        solved[PICK_P3].mast.to_bits(),
        plain[PICK_P3].mast.to_bits()
    );
}

/// Scaling every anchor by 8 scales the picked tier's mast by 8.
#[test]
fn a_picked_mast_scales_with_the_anchors() {
    let base = solve_meet_points(
        PICK_GEAR,
        &pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER))),
    );
    let scaled = solve_meet_points(
        PICK_GEAR,
        &pick_fixture(8.0, -40.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER))),
    );
    for (i, (a, b)) in base.iter().zip(&scaled).enumerate() {
        assert!(
            a.mast.mul_add(8.0, -b.mast).abs() < 1e-9 * b.mast.abs().max(1.0),
            "tier {i}: {} * 8 vs {}",
            a.mast,
            b.mast
        );
    }
}

/// A cancel flag that is already set stops a solve that carries picks.
#[test]
fn a_cancelled_solve_with_picks_returns_cancelled() {
    let tiers = pick_fixture(1.0, -40.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER)));
    let cancel = AtomicBool::new(true);
    let result = solve_meet_points_with(PICK_GEAR, &tiers, &SolveControl::with_cancel(&cancel));
    assert!(matches!(result, Err(SolveError::Cancelled)), "{result:?}");
}

/// Two runs over the same picked input are bit-identical.
#[test]
fn two_picked_solves_are_bit_identical() {
    let tiers = pick_fixture(1.0, -37.0, &P3_ALL, Some(pick_of(GIRDLE_CORNER)));
    let first = solve_meet_points(PICK_GEAR, &tiers);
    let second = solve_meet_points(PICK_GEAR, &tiers);
    for (a, b) in first.iter().zip(&second) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
        assert_eq!(a.strategy, b.strategy);
        assert_eq!(a.detail, b.detail);
    }
}
