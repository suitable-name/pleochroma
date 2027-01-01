use super::*;

/// The alternatives of a tier follow the phase-1 pick: levels 0, 2, 3 when phase 1 picked
/// level 1 of four or more, whatever index phase 3 ended on (it never enters), and only
/// the levels that exist in phase 1's list.
#[test]
fn the_repair_alternatives_follow_the_phase_1_pick() {
    let levels = |pick: Option<(usize, usize)>| -> Vec<usize> {
        level_moves(5, pick)
            .into_iter()
            .map(|mv| match mv {
                RepairMove::Level(tier, alt) => {
                    assert_eq!(tier, 5);
                    alt
                }
                RepairMove::Anchor(..) => unreachable!("level moves only"),
            })
            .collect()
    };
    assert_eq!(levels(Some((1, 4))), [0, 2, 3]);
    assert_eq!(levels(Some((1, 3))), [0, 2]);
    assert_eq!(levels(Some((0, 4))), [2, 3]);
    assert_eq!(levels(Some((2, 4))), [0, 3]);
    assert_eq!(levels(Some((0, 1))), Vec::<usize>::new());
    assert_eq!(levels(None), Vec::<usize>::new());
}

/// The search takes its alternatives from the phase-1 pick even when phase 3 ended on
/// another index of its own list: with phase 1 on level 1 and the final pick rewritten
/// to level 0 of a single level, tier 3 still gets the alternative level 0.
#[test]
fn candidate_moves_ignore_the_final_phase_3_pick() {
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
    let targets = ExternalProportions::default();
    let mut search = VerifiedSearch::start(&ctx, &targets, &[], &SolveControl::default())
        .expect("an unused control never cancels");
    assert_eq!(search.best.phase1_pick[3].map(|(li, _)| li), Some(1));
    search.best.last_pick[3] = Some((0, 1));
    let alternatives: Vec<usize> = search
        .candidate_moves()
        .into_iter()
        .filter_map(|mv| match mv {
            RepairMove::Level(3, alt) => Some(alt),
            _ => None,
        })
        .collect();
    assert!(alternatives.contains(&0));
    assert!(!alternatives.contains(&1));
}

/// The repair search commits a level override when the printed figures are those of the
/// forced level: the capped box of the pipeline tests with its 45 degree facet on the
/// first-touch level (level 0) instead of the rank-1 one.
#[test]
fn the_repair_search_commits_a_level_override_that_matches_the_printed_figures() {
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
    let control = SolveControl::default();
    let forced = ctx
        .run_pipeline(&BTreeMap::from([(3, 0)]), &BTreeMap::new(), &control)
        .expect("an unused control never cancels");
    let planes: Vec<(glam::DVec3, f64)> = super::super::try_tier_instance_normals(4, &tiers)
        .expect("valid tier inputs")
        .iter()
        .zip(&forced.mast)
        .flat_map(|(normals, &mast)| normals.iter().map(move |&n| (n, mast)))
        .collect();
    let metrics = crate::geometry::stone_metrics::measure_solid(&planes)
        .expect("the forced configuration is a closed solid");
    let w = metrics.width_axis;
    let targets = ExternalProportions {
        vol_w3: Some(metrics.volume / (w * w * w)),
        lw: Some(metrics.length_axis / w),
        hw: Some(metrics.total_height / w),
        ..Default::default()
    };

    let (solved, report) = solve_meet_points_verified(4, &tiers, &targets, &[]);
    assert!(report.overrides_applied >= 1, "report: {report:?}");
    assert!(report.accepted, "report: {report:?}");
    assert_eq!(solved[3].mast.to_bits(), forced.mast[3].to_bits());
}

/// The calibrated search must recover a corrupted *estimated* anchor from
/// printed figures alone: a hip-roofed stone whose crown-roof anchor starts
/// 29% low gets pulled back to ~its true mast by matching the measured
/// `H/W` against the printed one. (True roof mast `1/sqrt(2)`: apex at
/// `y = 1`, floor at `-0.5`, width 2, so printed `H/W = 0.75`.)
#[test]
fn verified_search_calibrates_an_estimated_anchor() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.5),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            // Estimated anchor, deliberately 29% below the true mast `s`.
            constraint: MeetConstraint::ScaleReference(0.5),
            names: vec![],
            pick: None,
        },
    ];
    let targets = ExternalProportions {
        hw: Some(0.75),
        ..Default::default()
    };
    let (solved, report) = solve_meet_points_verified(4, &tiers, &targets, &[2]);
    assert!(report.accepted, "report: {report:?}");
    assert!(report.anchor_moves_applied >= 1, "report: {report:?}");
    assert!(
        report.score_after_calibration < report.initial_score,
        "calibration must have improved the score: {report:?}"
    );
    // Fixed anchors must be untouched; the adjustable one must land within
    // the grid's resolution of the true mast.
    assert!((solved[0].mast - 1.0).abs() < 1e-12);
    assert!((solved[1].mast - 0.5).abs() < 1e-12);
    let rel = (solved[2].mast - s).abs() / s;
    assert!(
        rel < 0.02,
        "calibrated roof mast {} vs true {s} (rel {rel})",
        solved[2].mast
    );
}

/// An empty `adjustable_anchors` list must leave `solve_meet_points_verified`
/// byte-identical to the plain solve when the targets already match (no
/// spurious moves committed on an already-verified configuration).
#[test]
fn verified_search_accepts_a_matching_config_without_searching() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.5),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(s),
            names: vec![],
            pick: None,
        },
    ];
    let targets = ExternalProportions {
        hw: Some(0.75),
        ..Default::default()
    };
    let (solved, report) = solve_meet_points_verified(4, &tiers, &targets, &[]);
    assert!(report.accepted);
    assert_eq!(report.pipeline_runs, 1);
    assert_eq!(report.overrides_applied, 0);
    assert_eq!(report.anchor_moves_applied, 0);
    let plain = super::super::solve_meet_points(4, &tiers);
    for (a, b) in solved.iter().zip(&plain) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
    }
}

/// An infinite score stops the search only when no printed figure exists to score
/// against. A solid that could not be measured while figures are printed is a wrong
/// solve the search still tries to repair; NaN, an accepted score and a spent run
/// budget stop it in every case.
#[test]
fn an_unmeasured_solve_is_not_done_while_figures_are_printed() {
    let anchor = |angle_deg: f64, indices: Vec<f64>, mast: f64| MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    };
    let tiers = vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(-0.0, vec![], 0.6),
    ];
    let ctx = SolveContext::new(4, &tiers);
    let search = |targets: &ExternalProportions, best_score: f64, runs: usize| -> bool {
        let mut state = VerifiedSearch::start(&ctx, targets, &[], &SolveControl::default())
            .expect("an unused control never cancels");
        state.max_runs = 10;
        state.runs = runs;
        state.best_score = VerificationScore {
            masts: ObservationCoverage::new(ObservationStatus::Measured, 2, 2),
            proportions: if best_score.is_nan() {
                Observation::new(
                    None,
                    ObservationCoverage::new(
                        ObservationStatus::Failed(ObservationReason::NonFinite),
                        0,
                        1,
                    ),
                )
            } else if best_score.is_finite() {
                Observation::new(
                    Some(best_score),
                    ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
                )
            } else {
                Observation::unavailable(ObservationReason::NoGeometry, 1)
            },
        };
        state.done()
    };
    let figures = ExternalProportions {
        hw: Some(0.75),
        ..Default::default()
    };
    let none = ExternalProportions::default();
    assert!(!search(&figures, f64::INFINITY, 1));
    assert!(search(&none, f64::INFINITY, 1));
    assert!(search(&figures, f64::INFINITY, 10));
    assert!(search(&figures, f64::NAN, 1));
    assert!(search(&figures, 0.005, 1));
    assert!(!search(&figures, 0.5, 1));
}

#[test]
fn estimated_zero_cannot_verify_or_displace_a_complete_score() {
    let measured = ObservationCoverage::new(ObservationStatus::Measured, 2, 2);
    let partial = VerificationScore {
        proportions: Observation::new(
            Some(0.0),
            ObservationCoverage::new(
                ObservationStatus::Estimated(ObservationReason::PartialCoverage),
                1,
                2,
            ),
        ),
        masts: measured,
    };
    let complete = VerificationScore {
        proportions: Observation::new(Some(0.25), measured),
        masts: measured,
    };
    let zero = VerificationScore {
        proportions: Observation::new(Some(0.0), measured),
        masts: measured,
    };
    assert!(!accepts(partial));
    assert!(!improves(partial, complete, 0.0));
    assert!(accepts(zero));
    assert!(improves(zero, partial, 0.0));
}
