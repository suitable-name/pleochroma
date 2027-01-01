//! Tests for the release of the named rule in phase 1: one stuck tier settles from
//! geometry alone, then the tiers wait for their references again.

use std::cell::RefCell;

use glam::DVec3;

use super::{
    super::{
        ConstructiveCause, MAX_CONSTRUCTIVE_SWEEPS, MeetConstraint, MeetPick, MeetPickPlane,
        MeetTierInput, NamedFallback, SolveControl, SolvePhase, SolveProgress, SolvedTierFacts,
    },
    pipeline::constructive_sweep_cap,
    solve_meet_points_with_facts,
};

fn anchor(angle_deg: f64, indices: Vec<f64>, mast: f64, name: &str) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![name.to_string()],
        pick: None,
    }
}

fn named(angle_deg: f64, name: &str, refs: &[&str]) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: vec![0.5],
        constraint: MeetConstraint::MeetNamed(refs.iter().map(|r| (*r).to_string()).collect()),
        names: vec![name.to_string()],
        pick: None,
    }
}

/// The box of the girdle, table and culet anchors plus a ring of three named tiers:
/// S names X, X names `x_refs`, Y names S.
fn ring(x_refs: &[&str]) -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        anchor(0.0, vec![], 0.6, "table"),
        anchor(-0.0, vec![], 0.6, "culet"),
        named(30.0, "S", &["X"]),
        named(45.0, "X", x_refs),
        named(60.0, "Y", &["S"]),
    ]
}

/// The release of the named rule lets one stuck tier settle from geometry alone;
/// afterwards the tiers wait for their references again.
#[test]
fn a_named_tier_waits_again_after_the_release_let_one_tier_settle() {
    let control = SolveControl::default();
    let tiers = ring(&["Y"]);
    let (_, facts) = solve_meet_points_with_facts(4, &tiers, &control).expect("under MAX_PLANES");
    assert_eq!(
        facts[3].named_fallback,
        Some(NamedFallback::RefsNotSettled),
        "S is the one tier the release forces"
    );
    assert_ne!(
        facts[4].named_fallback,
        Some(NamedFallback::RefsNotSettled),
        "X waits for Y after the release is used up"
    );
    assert_ne!(
        facts[5].named_fallback,
        Some(NamedFallback::RefsNotSettled),
        "Y settles with S settled"
    );

    let tiers = ring(&["Y", "girdle", "table"]);
    let (solved, _) = solve_meet_points_with_facts(4, &tiers, &control).expect("under MAX_PLANES");
    let (x, y) = (&solved[4], &solved[5]);
    let theta_x = 45.0_f64.to_radians();
    let theta_y = 60.0_f64.to_radians();
    let phi = std::f64::consts::FRAC_PI_4;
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
    let m = glam::DMat3::from_cols(n_y, DVec3::X, DVec3::Y).transpose();
    let v = m.inverse() * DVec3::new(y.mast, 1.0, 0.6);
    assert!(
        (n_x.dot(v) - x.mast).abs() < 1e-6,
        "X's mast {} should equal n_x . v = {} at the named meet vertex",
        x.mast,
        n_x.dot(v)
    );
}

/// The sweep bound of phase 1 grows with the tier count, because each release can
/// cost two sweeps.
#[test]
fn the_constructive_sweep_cap_grows_with_the_tier_count() {
    assert_eq!(constructive_sweep_cap(0), MAX_CONSTRUCTIVE_SWEEPS);
    assert_eq!(constructive_sweep_cap(31), MAX_CONSTRUCTIVE_SWEEPS);
    // 2 * 31 + 2 is the floor of 64; one tier more passes it by two.
    assert_eq!(constructive_sweep_cap(31), 64);
    assert_eq!(constructive_sweep_cap(32), 66);
    assert_eq!(constructive_sweep_cap(33), 68);
    assert_eq!(constructive_sweep_cap(100), 202);
}

/// The solve of `tiers` (gear 4) with the settled count of every constructive report.
fn traced(tiers: &[MeetTierInput]) -> (Vec<u32>, Vec<SolvedTierFacts>) {
    let counts = RefCell::new(Vec::new());
    let record = |p: SolveProgress| {
        if p.phase == SolvePhase::Constructive {
            assert_eq!(
                p.max_sweeps,
                u32::try_from(constructive_sweep_cap(tiers.len())).expect("small")
            );
            counts.borrow_mut().push(p.blocks_done);
        }
    };
    let control = SolveControl::with_progress(&record);
    let (_, facts) = solve_meet_points_with_facts(4, tiers, &control).expect("under MAX_PLANES");
    (counts.into_inner(), facts)
}

fn facet(angle_deg: f64, index: f64, name: &str, refs: &[&str]) -> MeetTierInput {
    MeetTierInput {
        indices: vec![index],
        ..named(angle_deg, name, refs)
    }
}

/// The three anchors of the box, then the chain `EE` -> `FF` -> `HH` -> girdle, listed
/// against the direction in which it can settle.
fn chain_box() -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        anchor(0.0, vec![], 0.6, "table"),
        anchor(-0.0, vec![], 0.6, "culet"),
        facet(-40.0, 0.5, "EE", &["FF"]),
        facet(-40.0, 1.5, "FF", &["HH"]),
        facet(-40.0, 2.5, "HH", &["girdle"]),
    ]
}

/// Two cycles with forward references, a pick waiting on one of
/// them and a reversed chain. Each stall releases one tier and the following dependent tiers
/// wait again. Fails when the release stays on after progress (the counts become
/// `3 4 5 6 6 11`) or when the first stall ends the phase (`3 4 5 6 6`).
#[test]
fn every_stall_releases_one_tier_and_the_others_wait_again() {
    let mut tiers = chain_box();
    // Chain at 3..=5 moves behind the two cycles.
    let chain: Vec<_> = tiers.drain(3..).collect();
    tiers.extend([
        facet(40.0, 0.5, "AA", &["BB"]),
        facet(40.0, 1.5, "BB", &["AA"]),
        facet(40.0, 2.5, "CC", &["DD"]),
        facet(40.0, 3.5, "DD", &["CC"]),
    ]);
    tiers.extend(chain);
    tiers.push(MeetTierInput {
        angle_deg: 45.0,
        indices: vec![0.5, 2.5],
        constraint: MeetConstraint::MeetExisting,
        names: vec!["PP".to_owned()],
        pick: Some(MeetPick {
            planes: [(3, 0.5), (1, 0.0), (0, 0.0)]
                .map(|(tier, index)| MeetPickPlane { tier, index }),
        }),
    });
    let (counts, facts) = traced(&tiers);
    assert_eq!(counts, [3, 4, 5, 6, 6, 9, 9, 11]);

    let released: Vec<usize> = (0..tiers.len())
        .filter(|&i| facts[i].constructive.released)
        .collect();
    assert_eq!(released, [3, 5], "AA and CC");
    let available: Vec<&[usize]> = facts
        .iter()
        .map(|f| f.constructive.available_named.as_slice())
        .collect();
    let expected: [&[usize]; 11] = [&[], &[], &[], &[], &[3], &[], &[5], &[8], &[9], &[0], &[]];
    assert_eq!(available, expected);
    assert_eq!(
        facts[10].constructive.cause,
        ConstructiveCause::PickedCorner
    );
    let settled = facts
        .iter()
        .filter(|f| f.constructive.cause != ConstructiveCause::Unsettled)
        .count();
    assert_eq!(settled, 11);
}

/// An acyclic chain finishes by itself, one tier per sweep, without any release.
#[test]
fn an_acyclic_chain_needs_no_release() {
    let (counts, facts) = traced(&chain_box());
    assert_eq!(counts, [3, 4, 5, 6]);
    assert_eq!(facts.len(), 6);
    assert!(facts.iter().all(|f| !f.constructive.released), "{facts:?}");
}

/// A cycle with no feasible level gets its release, settles nothing and ends after the
/// second stalled sweep. Fails when a settlement is invented or the sweeps go on to the cap.
#[test]
fn a_cycle_without_a_feasible_level_ends_after_two_sweeps() {
    // No anchor, so no corner exists.
    let bare = vec![
        facet(45.0, 2.5, "AA", &["BB"]),
        facet(40.0, 2.5, "BB", &["AA"]),
    ];
    // One corner (1, 0.6, 1), which both cycle facets face away from.
    let cornered = vec![
        anchor(0.0, vec![], 0.6, "table"),
        anchor(90.0, vec![0.0], 1.0, "east"),
        anchor(90.0, vec![1.0], 1.0, "north"),
        facet(45.0, 2.5, "AA", &["BB", "table"]),
        facet(40.0, 2.5, "BB", &["AA"]),
    ];
    let mut ran = 0;
    for (tiers, anchors, refs) in [(bare, 0, vec![]), (cornered, 3, vec![0])] {
        let (counts, facts) = traced(&tiers);
        let done = u32::try_from(anchors).expect("small");
        assert_eq!(counts, [done; 3], "two sweeps and the final report");
        for (i, fact) in facts.iter().enumerate().skip(anchors) {
            assert_eq!(
                fact.constructive.cause,
                ConstructiveCause::Unsettled,
                "tier {i}"
            );
            assert!(!fact.constructive.released, "tier {i}");
            assert!(fact.constructive.enforced_named.is_empty(), "tier {i}");
        }
        assert_eq!(facts[anchors].constructive.available_named, refs);
        assert_eq!(
            facts[anchors + 1].constructive.available_named,
            [] as [usize; 0]
        );
        ran += 1;
    }
    assert_eq!(ran, 2);
}

#[test]
fn released_subset_stays_partial_when_refinement_finds_the_full_named_corner() {
    let mut tiers = ring(&["Y"]);
    tiers[3].constraint = MeetConstraint::MeetNamed(vec!["X".to_owned(), "table".to_owned()]);
    // Coincident planes guarantee a shared final corner while preserving the name cycle.
    tiers[4].angle_deg = tiers[3].angle_deg;
    tiers[5].angle_deg = tiers[3].angle_deg;
    let (solved, facts) = solve_meet_points_with_facts(4, &tiers, &SolveControl::default())
        .expect("small capped ring");
    let start = &facts[3];
    assert_eq!(start.resolved_named, [1, 4]);
    assert_eq!(start.constructive.available_named, [1]);
    assert_eq!(start.constructive.enforced_named, [1]);
    assert_eq!(start.constructive.cause, ConstructiveCause::NamedLevel);
    assert_eq!(start.missing_named, [4]);
    assert!(start.constructive.released);
    assert_eq!(start.named_fallback, Some(NamedFallback::RefsNotSettled));
    assert!(!start.used_named);
    assert_eq!(start.final_incident_named, [1, 4]);
    assert!(start.final_named_complete);
    assert_eq!(facts[4].constructive.available_named, [5]);
    assert_eq!(facts[5].constructive.available_named, [3]);
    assert!(facts[4].used_named && facts[5].used_named);
    assert!(!facts[4].constructive.released && !facts[5].constructive.released);
    assert!(
        solved[3]
            .detail
            .contains("released from dependency waiting")
    );
    assert!(solved[3].detail.contains("enforced [2], waiting [5]"));
}

#[test]
fn picked_and_overridden_releases_record_the_constraints_they_actually_used() {
    use std::collections::BTreeMap;

    use super::context::SolveContext;

    let mut tiers = ring(&["Y"]);
    tiers[3].constraint = MeetConstraint::MeetNamed(vec!["X".to_owned(), "table".to_owned()]);
    let control = SolveControl::default();
    let overrides = BTreeMap::from([(3, 0)]);
    let context = SolveContext::new(4, &tiers);
    let run = context
        .run_pipeline(&overrides, &BTreeMap::new(), &control)
        .expect("forced level");
    let (_, facts) = context.finish(&run, &control).expect("report");
    assert_eq!(
        facts[3].constructive.cause,
        ConstructiveCause::RepairOverride
    );
    assert!(facts[3].constructive.released);
    assert_eq!(facts[3].constructive.available_named, [1]);
    assert_eq!(facts[3].missing_named, [4]);
    assert_eq!(facts[3].constructive.enforced_named, [] as [usize; 0]);
    assert!(!facts[3].used_named);

    tiers[3].pick = Some(MeetPick {
        planes: [
            MeetPickPlane {
                tier: 0,
                index: 0.0,
            },
            MeetPickPlane {
                tier: 0,
                index: 1.0,
            },
            MeetPickPlane {
                tier: 1,
                index: 0.0,
            },
        ],
    });
    let (_, facts) = solve_meet_points_with_facts(4, &tiers, &control).expect("picked corner");
    assert_eq!(facts[3].constructive.cause, ConstructiveCause::PickedCorner);
    assert_eq!(
        facts[3].constructive.picked_planes,
        Some([(0, 0), (0, 1), (1, 0)])
    );
    assert_eq!(facts[3].constructive.available_named, [1]);
    assert_eq!(facts[3].missing_named, [4]);
    assert!(facts[3].constructive.released);
    assert_eq!(facts[3].constructive.enforced_named, [] as [usize; 0]);
    assert!(!facts[3].used_named);
}
