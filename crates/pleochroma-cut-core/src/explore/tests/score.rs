//! Tests of the scoring: the final-scoring seam, the screening score, the facts of a candidate and
//! the robustness test of guard 4. Traces are on the standard round brilliant and are few.

use super::{
    GIRDLE, PAVILION_MAIN, brilliant, brilliant_base, diamond, gated_brilliant,
    utility::healthy_inputs,
};
use crate::explore::{
    score::{
        FinalScorer, LocalScorer, Perturbed, ROBUSTNESS_KEEP_FRACTION, ROBUSTNESS_STEP_DEG,
        ScoreFailure, ScreenKind, candidate_facts, candidate_inputs, final_figures, gain_survives,
        perturbed_design, screen_design, screen_sensed, screening_inputs, solve_closed,
    },
    sense::{MeasuredFigures, SensedStone},
    types::{GatedStone, ScoredOn},
};
use pleochroma::{
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicUsize, Ordering},
};

/// A scorer that is never available and counts its calls.
struct Offline {
    calls: AtomicUsize,
}

impl FinalScorer for Offline {
    fn measure(
        &self,
        _stone: &GatedStone,
        _material: &GemMaterial,
        _tilt_rating_range_deg: u16,
        _cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Err(ScoreFailure::Unavailable)
    }

    fn place(&self) -> ScoredOn {
        ScoredOn::Worker("offline".to_string())
    }
}

#[test]
fn a_changed_tier_moves_by_the_step_on_its_own_side_of_the_girdle() {
    let design = brilliant();
    let original = design.tiers[PAVILION_MAIN].angle_deg;
    let tiers = BTreeSet::from([PAVILION_MAIN]);
    let Perturbed::Design(steeper) = perturbed_design(&design, &tiers, ROBUSTNESS_STEP_DEG) else {
        panic!("the pavilion mains can move");
    };
    let moved = steeper.tiers[PAVILION_MAIN].angle_deg;
    assert_eq!(moved.is_sign_negative(), original.is_sign_negative());
    assert!((moved.abs() - original.abs() - ROBUSTNESS_STEP_DEG).abs() < 1e-9);
    let Perturbed::Design(shallower) = perturbed_design(&design, &tiers, -ROBUSTNESS_STEP_DEG)
    else {
        panic!("the pavilion mains can move");
    };
    let moved = shallower.tiers[PAVILION_MAIN].angle_deg;
    assert!((original.abs() - moved.abs() - ROBUSTNESS_STEP_DEG).abs() < 1e-9);
    assert_eq!(
        design.tiers[PAVILION_MAIN].angle_deg.to_bits(),
        original.to_bits(),
        "the design handed in is not changed"
    );
}

#[test]
fn a_girdle_tier_has_no_angle_to_move_and_an_unknown_tier_cannot_be_tested() {
    let design = brilliant();
    assert_eq!(
        perturbed_design(&design, &BTreeSet::from([GIRDLE]), ROBUSTNESS_STEP_DEG),
        Perturbed::NoVariableTier
    );
    assert_eq!(
        perturbed_design(&design, &BTreeSet::new(), ROBUSTNESS_STEP_DEG),
        Perturbed::NoVariableTier
    );
    assert_eq!(
        perturbed_design(&design, &BTreeSet::from([999]), ROBUSTNESS_STEP_DEG),
        Perturbed::Unsettled
    );
}

#[test]
fn guard_4_a_gain_must_keep_half_its_size_at_both_moved_angles() {
    assert!(gain_survives(0.4, &[0.2, 0.3]));
    assert!(
        !gain_survives(0.4, &[0.2, 0.19]),
        "just under half at one angle"
    );
    assert!(!gain_survives(0.4, &[0.4, -0.1]), "gone at the other");
    assert!(gain_survives(0.4, &[]), "nothing was moved");
    assert!(
        gain_survives(0.0, &[-1.0]),
        "a path without a gain has nothing to keep"
    );
    assert!(gain_survives(-0.2, &[-1.0]));
    const {
        assert!(ROBUSTNESS_KEEP_FRACTION > 0.0 && ROBUSTNESS_KEEP_FRACTION < 1.0);
    }
}

#[test]
fn a_moved_design_is_solved_and_checked_to_close() {
    let design = brilliant();
    let solved = solve_closed(&design).expect("the brilliant solves and closes");
    assert_eq!(solved.len(), design.tiers.len());
    let tiers = BTreeSet::from([PAVILION_MAIN]);
    let Perturbed::Design(moved) = perturbed_design(&design, &tiers, ROBUSTNESS_STEP_DEG) else {
        panic!("the pavilion mains can move");
    };
    assert!(
        solve_closed(&moved).is_some(),
        "a cutting error of 0.3 degrees still closes the brilliant"
    );
}

#[test]
fn screening_reports_missing_geometry_without_placeholder_means() {
    let figures = screen_sensed(
        &SensedStone::without_geometry(),
        &diamond(),
        ScreenKind::default(),
        Some(1),
        &|| false,
    );
    assert_eq!(
        figures,
        Err(ObservationStatus::Unavailable(
            ObservationReason::NoGeometry
        ))
    );
}

#[test]
fn the_screening_score_reads_like_the_figures_the_detectors_take() {
    let base = brilliant_base();
    let kind = ScreenKind::default();
    let figures = screen_design(
        &base.design,
        &base.solved,
        &diamond(),
        kind,
        Some(1),
        &|| false,
    )
    .expect("not cancelled");
    assert!(figures.table_up.brilliance_pct > 0.0 && figures.table_up.brilliance_pct <= 100.0);
    assert!(
        !figures.table_up.fire_and_scintillation_measured,
        "the core pass has no fire"
    );
    assert!(figures.region_lightness.is_none());
    let [five, ten, fifteen, twenty] = figures.small_tilt_windowing_pct;
    assert!(
        (five - ten).abs() < 1e-6,
        "5 degrees reads the 10 degree pose"
    );
    assert!((fifteen - f32::midpoint(ten, twenty)).abs() < 1e-5);
    assert!(figures.tilt_means.brilliance.is_finite());

    let path = figures.path_figures(base.shape, 30);
    assert_eq!(path.pattern, path.pattern_second_grid);
    assert!(
        path.tilt.axes.is_empty(),
        "a screening score holds no profile entries"
    );
    assert_eq!(path.tilt_rating_range_deg, 30);
    assert_eq!(path.tilt.max_tilt_deg, 30);
    assert_eq!(
        path.small_tilt_windowing_pct,
        Some([five, ten, fifteen, twenty])
    );

    let full = ScreenKind {
        full_table_up: true,
        region_lightness: false,
    };
    let with_fire = screen_design(
        &base.design,
        &base.solved,
        &diamond(),
        full,
        Some(1),
        &|| false,
    )
    .expect("not cancelled");
    assert!(with_fire.table_up.fire_and_scintillation_measured);
    assert_eq!(
        with_fire.table_up.brilliance_pct.to_bits(),
        figures.table_up.brilliance_pct.to_bits(),
        "the core pass and the full pass count the same brilliance"
    );
}

#[test]
fn a_cancelled_screening_gives_nothing() {
    let base = brilliant_base();
    assert!(
        screen_design(
            &base.design,
            &base.solved,
            &diamond(),
            ScreenKind::default(),
            Some(1),
            &|| true
        )
        .is_none()
    );
}

#[test]
fn the_facts_of_a_candidate_come_from_its_own_stone() {
    let base = brilliant_base();
    let stone = gated_brilliant();
    let facts = candidate_facts(&stone, None).expect("a gated stone closes");
    assert_eq!(facts.shape.facet_count, base.shape.facet_count);
    assert_eq!(facts.warnings.len(), base.warnings.len());
    assert_eq!(
        facts.shape.volumetric_yield.is_some(),
        base.shape.volumetric_yield.is_some()
    );

    let template = healthy_inputs();
    let figures = screen_design(
        &stone.design,
        &stone.solved,
        &diamond(),
        ScreenKind::default(),
        Some(1),
        &|| false,
    )
    .expect("not cancelled");
    let inputs = screening_inputs(&template, &stone.gated.meets, &facts, &figures, 30);
    assert_eq!(inputs.material, template.material);
    assert_eq!(inputs.reference_fire_index, template.reference_fire_index);
    assert_eq!(inputs.figures.shape, facts.shape);
    assert_eq!(inputs.warnings, facts.warnings);
}

#[test]
fn invalid_local_masts_fail_without_reporting_cancellation() {
    let mut stone = gated_brilliant();
    stone.solved.clear();
    assert_eq!(
        LocalScorer.measure(&stone, &diamond(), 30, &|| false),
        Err(ScoreFailure::InvalidStone),
    );
    assert_eq!(
        LocalScorer.measure(&stone, &diamond(), 30, &|| true),
        Err(ScoreFailure::Cancelled),
    );
}

#[test]
fn the_local_scorer_measures_on_this_computer_and_a_remote_one_names_its_place() {
    let stone = gated_brilliant();
    let material = diamond();
    assert_eq!(LocalScorer.place(), ScoredOn::ThisComputer);
    let measured = LocalScorer
        .measure(&stone, &material, 30, &|| false)
        .expect("measured");
    assert_eq!(measured.tilt.max_tilt_deg, 30);
    assert!(
        measured.region_lightness.is_none(),
        "a colorless stone has no region lightness"
    );
    let threaded = LocalScorer
        .measure_with_threads(&stone, &material, 30, Some(1), &|| false)
        .expect("measured");
    assert_eq!(measured, threaded, "the thread count changes no figure");
    assert_eq!(
        LocalScorer.measure(&stone, &material, 30, &|| true),
        Err(ScoreFailure::Cancelled)
    );

    let facts = candidate_facts(&stone, None).expect("a gated stone closes");
    let (figures, region) = final_figures(measured, &facts).expect("a complete measurement");
    assert_eq!(figures.shape, facts.shape);
    assert_eq!(figures.tilt_rating_range_deg, 30);
    assert!(region.is_none());
    let template = healthy_inputs();
    let inputs = candidate_inputs(&template, &stone.gated.meets, &facts, figures, region);
    assert_eq!(inputs.region_lightness, None);
    assert_eq!(inputs.yield_report, facts.yield_report);

    let offline = Offline {
        calls: AtomicUsize::new(0),
    };
    assert_eq!(offline.place(), ScoredOn::Worker("offline".to_string()));
    offline.gave_up();
    assert_eq!(
        offline.measure_with_threads(&stone, &material, 30, Some(2), &|| false),
        Err(ScoreFailure::Unavailable),
        "the default hands the stone to `measure`"
    );
    assert_eq!(offline.calls.load(Ordering::Relaxed), 1);
}
