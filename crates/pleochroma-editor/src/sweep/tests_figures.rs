//! The sweep table names and reads its figures as the Trials table does, and its CSV
//! defuses formula-like text and counts its problem facets in words. A scored row carries the
//! figures of its table-up pose.

use super::{
    csv::escape,
    rows::count_warnings,
    test_support::{
        LOWER_GIRDLE, PAVILION_MAIN, diamond, figures, options, range, rbc, session_of,
    },
    *,
};
use crate::solve_policy::design_to_gpu_planes_from_solved;
use pleochroma::{
    color::metrics::{
        FinishedStone, canonical_environment, evaluate_gem_optical_metrics,
        evaluate_gem_optical_metrics_finished,
    },
    geometry::StoneGeometry,
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Edit, ManufacturabilityWarning, TierFrosting, TierId};

/// The five table-up figures of `design` rated on a stone built here.
fn face_rating_bits(design: &Design) -> [u32; 5] {
    let solved = design.solve().expect("the angle solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let finishes = design.facet_finishes_from_solved(&solved, &planes);
    let rating = evaluate_gem_optical_metrics_finished(
        FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    assert!(rating.measured && rating.fire_and_scintillation_measured);
    [
        rating.brilliance_pct,
        rating.windowing_pct,
        rating.extinction_pct,
        rating.fire_index,
        rating.scintillation_pct,
    ]
    .map(f32::to_bits)
}

/// Fails when a row is not the face-grid rating of the stone at its own angle, or a row
/// without a stone takes over the figures of the one before.
#[test]
fn every_row_is_a_face_grid_rating() {
    let mut design = rbc();
    design
        .apply_edit(Edit::SetTierFrosting {
            index: PAVILION_MAIN,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let plan = plan_sweep(&design, PAVILION_MAIN, range(40.0, 42.0, 1.0)).expect("a plan");
    let cancel = AtomicBool::new(false);
    let sweep = |design: &Design, plan: &SweepPlan| {
        sweep_tier_angle(
            design,
            plan,
            &diamond(),
            &options(1, false),
            &cancel,
            &|_, _| {},
        )
    };
    let outcome = sweep(&design, &plan);
    assert_eq!((plan.angles.len(), outcome.rows.len()), (3, 3));

    let mut seen = Vec::new();
    for (row, angle) in outcome.rows.iter().zip(&plan.angles) {
        assert_eq!(row.angle_deg.to_bits(), angle.to_bits());
        let figures = row.metrics.expect("a measured row");
        let mut at_angle = design.clone();
        at_angle.tiers[PAVILION_MAIN].angle_deg = *angle;
        let shown = [
            figures.brilliance_pct,
            figures.windowing_pct,
            figures.extinction_pct,
            figures.fire_index,
            figures.scintillation_pct,
        ]
        .map(f32::to_bits);
        assert_eq!(shown, face_rating_bits(&at_angle), "at {angle}");
        assert!(!seen.contains(&shown), "the three settings rate apart");
        seen.push(shown);
    }

    // A setting that drives a follower past 90 degrees has no stone: its row stays empty.
    // With the crown main at 34.5 the follower is the pavilion main plus 2.5 degrees: 43.5
    // at 41, and 90.5 at 88.
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + [Crown Main] - 32")
        .expect("a relation");
    let refused =
        plan_sweep(&session.design, PAVILION_MAIN, range(41.0, 88.0, 47.0)).expect("a plan");
    let outcome = sweep(&session.design, &refused);
    assert_eq!(outcome.rows.len(), 2);
    assert!(
        outcome.rows[0].metrics.is_some(),
        "{:?}",
        outcome.rows[0].notes
    );
    assert!(outcome.rows[1].metrics.is_none());
    assert_ne!(outcome.rows[1].notes, [] as [String; 0]);
}

/// Fails when a scored row drops a figure of its table-up pose, or takes it from another
/// pose, material or lighting.
#[test]
fn a_row_carries_the_budget_of_its_table_up_pose() {
    let design = rbc();
    let cancel = AtomicBool::new(false);
    let outcome = score_design(&design, None, &diamond(), &options(1, false), &cancel);
    let Ok(ScoreOutcome::Scored(scored)) = outcome else {
        panic!("the template scores: {outcome:?}");
    };
    let row = scored.metrics;
    let solved = design.solve().expect("the template solves");
    let pose = evaluate_gem_optical_metrics(
        &design_to_gpu_planes_from_solved(&design, &solved),
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );

    // Present before they are compared: two absent values are equal too.
    assert!(row.active_energy.is_some_and(|energy| energy.samples > 0));
    assert!(row.budget.is_some() && row.appearance.is_some() && row.ladder.is_some());
    assert!(row.fire_unpaired_pct.is_some());
    assert!(row.fire_spread_deg.is_some());
    assert!(row.rock_difference.is_some());

    assert_eq!(row.active_energy, pose.active_energy);
    assert_eq!(row.budget, pose.budget);
    assert_eq!(row.appearance, pose.appearance);
    assert_eq!(row.ladder, pose.ladder);
    let bits = |figures: [Option<f32>; 3]| figures.map(|figure| figure.map(f32::to_bits));
    assert_eq!(
        bits([
            row.fire_unpaired_pct,
            row.fire_spread_deg,
            row.rock_difference
        ]),
        bits([
            pose.fire_unpaired_pct,
            pose.fire_spread_deg,
            pose.rock_difference
        ])
    );
}

/// The colors of the dialog's figures are picked by these numbers.
#[test]
fn the_sweep_colors_follow_the_order_of_the_figures() {
    let numbered = [
        SweepMetric::Brilliance,
        SweepMetric::TiltBrilliance,
        SweepMetric::TiltWindowing,
        SweepMetric::TiltExtinction,
        SweepMetric::Contrast,
    ]
    .map(SweepMetric::index);
    assert_eq!(numbered, [0, 6, 7, 8, 9]);
    for index in 0..10 {
        assert_eq!(
            SweepMetric::from_index(index),
            SweepMetric::ALL.get(index).copied()
        );
        assert_eq!(
            SweepMetric::from_index(index).map(SweepMetric::index),
            Some(index)
        );
    }
    assert_eq!(SweepMetric::from_index(10), None);
}

#[test]
fn the_sweep_labels_are_the_trials_labels() {
    assert_eq!(SweepMetric::TiltBrilliance.label(), "Tilt Brilliance");
    assert_eq!(SweepMetric::TiltWindowing.label(), "Tilt Windowing");
    assert_eq!(SweepMetric::TiltExtinction.label(), "Tilt Extinction");
    let metrics = RowMetrics {
        brilliance_pct: 50.0,
        windowing_pct: 5.0,
        extinction_pct: 10.0,
        fire_index: 20.0,
        scintillation_pct: 30.0,
        yield_pct: Some(40.0),
        warning_count: 2,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: Some(TiltAverages {
            brilliance_pct: 45.0,
            windowing_pct: 6.0,
            extinction_pct: 11.0,
        }),
        aset: Some(AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast: 27.5,
        }),
    };
    for metric in SweepMetric::ALL {
        let figure = metric.figure();
        assert_eq!(metric.label(), figure.label(), "{metric:?}");
        assert_eq!(
            metric.higher_is_better(),
            figure.higher_is_better(),
            "{metric:?}"
        );
        assert_eq!(metric.is_tilt(), figure.is_tilt(), "{metric:?}");
        assert_eq!(
            metric.value_of(Some(&metrics)),
            figure.value(&metrics),
            "{metric:?}"
        );
        assert_eq!(metric.value_of(None), None, "{metric:?}");
    }
}

#[test]
fn a_field_that_looks_like_a_formula_is_defused() {
    assert_eq!(escape("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
    assert_eq!(escape("-1"), "\"'-1\"");
    assert_eq!(escape("Pavilion Main"), "Pavilion Main");
    for guarded in ["+SUM(A1)", "@cmd", "\tnote", "\rcr"] {
        assert!(escape(guarded).starts_with("\"'"), "{guarded:?}");
    }
    let rows = vec![
        SweepRow {
            angle_deg: -41.0,
            is_current: true,
            metrics: None,
            notes: Vec::new(),
        },
        SweepRow {
            angle_deg: -40.0,
            is_current: false,
            metrics: Some(figures(80.0, 3.0)),
            notes: vec!["=1+1 is not a note".to_owned()],
        },
    ];
    let outcome = SweepOutcome {
        tier: 0,
        tier_name: "=1+1".to_owned(),
        current_deg: -41.0,
        requested: rows.len(),
        cancelled: false,
        tilt_average: false,
        rows,
    };
    let text = sweep_csv(&outcome);
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines.len(), 4, "{text:?}");
    assert!(
        lines[1].starts_with("\"'=1+1\",41.0000,yes,no,"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].starts_with("\"'=1+1\",40.0000,no,yes,"),
        "{}",
        lines[2]
    );
    assert!(
        lines[2].contains("\"'=1+1 is not a note\""),
        "a note is defused too: {}",
        lines[2]
    );
}

#[test]
fn the_problem_facet_notes_are_singular_and_plural() {
    let vanishing = |vanished: usize| ManufacturabilityWarning::VanishingFacet {
        tier_index: 0,
        tier_id: TierId(0),
        tier_name: "P1".to_owned(),
        vanished,
        total: 8,
    };
    let undersized = ManufacturabilityWarning::UndersizedFacet {
        tier_index: 0,
        tier_id: TierId(0),
        tier_name: "P1".to_owned(),
        facet_plane_index: 0,
        area: 0.01,
        threshold: 0.04,
        width_axis: 1.0,
    };
    let notes = |warnings: &[ManufacturabilityWarning]| {
        let mut notes = Vec::new();
        let count = count_warnings(warnings, "at this angle", &mut notes);
        (count, notes)
    };
    assert_eq!(
        notes(&[vanishing(1)]),
        (1, vec!["1 facet vanishes.".to_owned()])
    );
    assert_eq!(
        notes(&[vanishing(2)]),
        (2, vec!["2 facets vanish.".to_owned()])
    );
    assert_eq!(
        notes(std::slice::from_ref(&undersized)),
        (1, vec!["1 facet is very small.".to_owned()])
    );
    assert_eq!(
        notes(&[undersized.clone(), undersized]),
        (2, vec!["2 facets are very small.".to_owned()])
    );
}
