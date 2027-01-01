//! Tests for the smaller points of the solver: the progress counts the module docs
//! promise, the bit-level scale normalisation and the repair search of an unmeasured solve.

use std::cell::RefCell;

use super::{
    super::{
        MeetConstraint, MeetTierInput, SolveControl, SolvePhase, SolveProgress,
        solve_meet_points_verified,
    },
    context::SolveContext,
    solve_meet_points_with,
};
use crate::geometry::stone_metrics::ExternalProportions;

fn anchor(angle_deg: f64, indices: Vec<f64>, mast: f64) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    }
}

/// A girdle wall and a flat culet as anchors, plus one 45 degree facet solved by its meet:
/// the box has no table; the 45 degree crown facet alone bounds its top.
fn open_box() -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(-0.0, vec![], 0.6),
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ]
}

/// `blocks_done` counts what the docs of `SolveProgress` say: phase 1 reports the
/// tiers settled so far (never fewer than before, the whole design when everything
/// settles), phase 2 reports `0` once, phase 3 reports `0` at the start of a sweep and the
/// total at its end.
#[test]
fn blocks_done_follows_the_documented_count_of_each_phase() {
    // The capped box of the pipeline tests: a flat table closes the top, and the 45 degree
    // facet settles in phase 1.
    let mut tiers = open_box();
    tiers.insert(1, anchor(0.0, vec![], 0.6));
    let total = u32::try_from(tiers.len()).expect("the tier count fits u32");
    let reports: RefCell<Vec<SolveProgress>> = RefCell::new(Vec::new());
    let record = |p: SolveProgress| reports.borrow_mut().push(p);
    let control = SolveControl::default().reporting(&record);
    solve_meet_points_with(4, &tiers, &control).expect("under MAX_PLANES, never cancelled");
    let reports = reports.into_inner();
    let of = |phase: SolvePhase| -> Vec<u32> {
        reports
            .iter()
            .filter(|r| r.phase == phase)
            .map(|r| r.blocks_done)
            .collect()
    };

    let constructive = of(SolvePhase::Constructive);
    assert!(
        constructive.windows(2).all(|pair| pair[0] <= pair[1]),
        "phase 1 settled count fell: {constructive:?}"
    );
    assert_eq!(constructive.last(), Some(&total), "{constructive:?}");
    assert_eq!(of(SolvePhase::LeastSquares), [0], "phase 2 reports 0 once");
    let refine = of(SolvePhase::Refine);
    assert!(!refine.is_empty(), "no refinement report");
    for pair in refine.chunks(2) {
        assert_eq!(pair, [0, total], "{refine:?}");
    }
}

/// The scale the solve normalises by is the bit-level power of two of
/// `stone_metrics`: a scale rounds up from `sqrt(2) * 2^k` exactly, and one ulp below it
/// rounds down, whatever the platform's `log2` says.
#[test]
fn the_scale_norm_rounds_at_sqrt_2_by_the_bits() {
    let norm = |scale: f64| {
        let tiers = vec![anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], scale)];
        SolveContext::new(4, &tiers).scale_norm
    };
    let sqrt_2 = std::f64::consts::SQRT_2;
    let below = f64::from_bits(sqrt_2.to_bits() - 1);
    assert_eq!(norm(sqrt_2).to_bits(), 2.0_f64.to_bits());
    assert_eq!(norm(below).to_bits(), 1.0_f64.to_bits());
    assert_eq!(norm(sqrt_2 * 8.0).to_bits(), 16.0_f64.to_bits());
    assert_eq!(norm(below * 8.0).to_bits(), 8.0_f64.to_bits());
}

/// A plain solve that cannot be measured (no plane closes the top, so the solid is
/// unbounded) while a figure is printed is not given up: the repair search still spends trial
/// runs, here on the adjustable culet anchor. An infinite score must not end it at once.
#[test]
fn the_repair_search_runs_on_a_solve_that_cannot_be_measured() {
    // The 45 degree facet moves to the pavilion: no plane faces up, so the solid is unbounded.
    let mut tiers = open_box();
    tiers[2].angle_deg = -45.0;
    let targets = ExternalProportions {
        hw: Some(5.0),
        ..Default::default()
    };
    let (_, report) = solve_meet_points_verified(4, &tiers, &targets, &[1]);
    assert!(report.initial_score.is_infinite(), "{report:?}");
    assert!(report.pipeline_runs > 1, "{report:?}");

    // Without a printed figure there is nothing to score, and the search stops at once.
    let (_, none) = solve_meet_points_verified(4, &tiers, &ExternalProportions::default(), &[1]);
    assert_eq!(none.pipeline_runs, 1, "{none:?}");
}
