//! The optimizer scores the stone WITH its concave tools (the Compare window's stone),
//! and a flat design is scored on exactly its planes, bit for bit as before.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, ObjectiveWeights, OptimizeConfig,
        OptimizeOptions, ScoringSetup, SearchHooks, apply_optimize_candidate, candidate,
        evaluate_objective_under, objective, optimize_design_with, score_finished_design,
    },
    anchored::anchored_options,
    fixtures::{rbc_445, yield_only_weights},
};
use crate::{
    design::Design,
    edit::History,
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
};
use pleochroma::{
    geometry::stone_metrics::{SolidMetrics, measure_solid},
    optics::materials::GemMaterial,
};

/// `design` with its concave tiers removed: the flat shell.
fn without_tools(design: &Design) -> Design {
    let mut flat = design.clone();
    flat.concave_tiers.clear();
    flat.concave_tier_ids.clear();
    flat
}

#[test]
fn a_flat_design_is_scored_on_exactly_its_planes() {
    let Some(design) = rbc_445() else {
        return;
    };
    let material = GemMaterial::diamond();
    let solved = design.solve().expect("RBC-445 must solve");
    let planes = design.planes_from_solved(&solved);
    let stone = candidate::ScoredStone::of(&design, &solved, &planes);
    assert!(stone.geometry().is_convex(), "a flat design has no tools");

    let (via_stone, tone, _) = candidate::measure_with_tone(
        stone.finished(),
        &material,
        &ObjectiveWeights::default(),
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    );
    let direct = evaluate_objective_under(
        &objective::to_gpu_planes(&planes),
        &material,
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    )
    .expect("a stone has planes");
    assert_eq!(via_stone, direct);
    assert!(tone.is_none(), "an unweighted Fast score measures no tone");
}

#[test]
fn a_concave_design_is_scored_on_the_stone_with_its_tools() {
    let design = Design::concave_fixture();
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);

    let stone = candidate::ScoredStone::of(&design, &solved, &planes);
    assert!(!stone.geometry().is_convex());
    assert_eq!(
        stone.geometry().tools.len(),
        design.concave_placement_count(),
        "one tool per placement"
    );
    let (with_tools, _, _) = candidate::measure_with_tone(
        stone.finished(),
        &material,
        &weights,
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    );
    let shell = evaluate_objective_under(
        &objective::to_gpu_planes(&planes),
        &material,
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    )
    .expect("a stone has planes");
    assert_ne!(
        with_tools, shell,
        "the grooves and dimples change the figures"
    );

    // The public scorer the Retarget report uses measures the same stone.
    let flat_design = without_tools(&design);
    let setup = ScoringSetup {
        weights: &weights,
        fidelity: ObjectiveFidelity::Fast,
        lighting: CANONICAL_LIGHTING_PRESET,
    };
    let carved = score_finished_design(&design, &solved, &planes, &material, setup, None);
    let flat = score_finished_design(&flat_design, &solved, &planes, &material, setup, None);
    assert_eq!(carved.after, with_tools);
    assert_eq!(flat.after, shell);

    // And so does every candidate of the search.
    let baseline = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let score_of = |candidate_design: &Design| match candidate::evaluate_candidate(
        candidate_design,
        &material,
        &weights,
        &baseline,
        CANONICAL_LIGHTING_PRESET,
        None,
        None,
        candidate::preform_volume(candidate_design),
    ) {
        candidate::CandidateOutcome::Accepted { score, .. } => score,
        candidate::CandidateOutcome::Rejected => panic!("the fixture must be accepted"),
    };
    let carved_score = score_of(&design);
    assert_ne!(carved_score.to_bits(), score_of(&flat_design).to_bits());
    assert_eq!(
        carved_score.to_bits(),
        score_of(&design).to_bits(),
        "scoring is deterministic"
    );
}

/// A carve that closed at the start must keep closing: the gate reads it from the stone, and
/// a baseline that recorded a closed carve refuses a candidate whose carve does not close,
/// while one that recorded none refuses nothing.
#[test]
fn a_carve_that_closed_at_the_start_must_keep_closing() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let flat = measure_solid(&planes);
    let stone = candidate::ScoredStone::of(&design, &solved, &planes);
    let (_, closes) = stone.yield_metrics_checked(&planes, flat.as_ref());
    assert!(closes, "the fixture's tools leave a closed stone");

    let flat_stone = candidate::ScoredStone::of(&without_tools(&design), &solved, &planes);
    assert!(
        flat_stone.yield_metrics_checked(&planes, flat.as_ref()).1,
        "a stone without tools has no carve to lose"
    );

    let counts = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ))
    .with_carve_closed(true);
    assert!(counts.carve_regressed(false));
    assert!(!counts.carve_regressed(true));
    assert!(
        !candidate::BaselineWarningCounts::default().carve_regressed(false),
        "no recorded carve, nothing to hold a candidate to"
    );

    // The closed carve of the start passes the candidate path with the carve recorded.
    let material = GemMaterial::diamond();
    let outcome = candidate::evaluate_candidate(
        &design,
        &material,
        &ObjectiveWeights::default(),
        &counts,
        CANONICAL_LIGHTING_PRESET,
        None,
        None,
        candidate::preform_volume(&design),
    );
    assert!(matches!(
        outcome,
        candidate::CandidateOutcome::Accepted { .. }
    ));
}

/// A search on a concave design scores the carved stone, and everything it returns keeps the
/// carve closed: the baseline records that the tools leave a closed stone, and every candidate,
/// applied, still does. The run may find nothing to change; what it must do is finish with a
/// stamped result that reads no worse than the start.
#[test]
fn a_search_on_a_concave_design_returns_only_states_whose_carve_closes() {
    let design = Design::concave_fixture();
    let options = OptimizeOptions {
        keep_candidates: 2,
        ..anchored_options(&design)
    };
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        seed: 3,
        max_evaluations: 6,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let result = optimize_design_with(
        &design,
        &GemMaterial::diamond(),
        &config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the concave fixture solves");
    assert!(result.outcome.after_score <= result.outcome.before_score);
    assert!(result.outcome.provenance.is_some(), "the result is stamped");
    for kept in &result.candidates {
        let mut applied = design.clone();
        apply_optimize_candidate(&mut History::new(), &mut applied, kept)
            .expect("a candidate applies to the design it was computed from");
        let solved = applied.solve().expect("the applied design solves");
        let planes = applied.planes_from_solved(&solved);
        let flat = measure_solid(&planes);
        let stone = candidate::ScoredStone::of(&applied, &solved, &planes);
        assert!(
            stone.yield_metrics_checked(&planes, flat.as_ref()).1,
            "a candidate's carve closes, as the start's does"
        );
    }
}

/// The yield term reads the carved volume (a groove costs material), and a flat design's
/// metrics reach it untouched. The shape penalty reads no volume, so it has nothing to move.
#[test]
fn the_yield_term_reads_the_carved_volume_and_a_flat_design_is_untouched() {
    let Some(flat_design) = rbc_445() else {
        return;
    };
    let flat_solved = flat_design.solve().expect("RBC-445 must solve");
    let flat_planes = flat_design.planes_from_solved(&flat_solved);
    let flat_metrics = measure_solid(&flat_planes);
    let flat_stone = candidate::ScoredStone::of(&flat_design, &flat_solved, &flat_planes);
    assert_eq!(
        flat_stone.yield_metrics(&flat_planes, flat_metrics.as_ref()),
        flat_metrics,
        "no tools: the very metrics the optimizer always read"
    );

    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let flat_of_fixture = measure_solid(&planes).expect("the flat stone measures");
    let stone = candidate::ScoredStone::of(&design, &solved, &planes);
    let carved = stone
        .yield_metrics(&planes, Some(&flat_of_fixture))
        .expect("the tools leave a stone");
    assert!(
        carved.volume < flat_of_fixture.volume,
        "carved {} flat {}",
        carved.volume,
        flat_of_fixture.volume
    );
    assert_eq!(
        SolidMetrics {
            volume: flat_of_fixture.volume,
            ..carved
        },
        flat_of_fixture,
        "only the volume differs: widths, heights and the table stay the flat stone's"
    );

    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let score = |scored: &Design| {
        score_finished_design(
            scored,
            &solved,
            &planes,
            &material,
            ScoringSetup {
                weights: &weights,
                fidelity: ObjectiveFidelity::Fast,
                lighting: CANONICAL_LIGHTING_PRESET,
            },
            None,
        )
        .yield_loss_pct
    };
    assert!(
        score(&design) > score(&without_tools(&design)),
        "the carved stone yields less of the same rough"
    );
    assert_eq!(
        score(&design).to_bits(),
        candidate::yield_loss_pct(&design, Some(&carved)).to_bits()
    );
}

/// Meet preservation judges the planar shell and leaves the tools alone: a concave design
/// is captured, validates against its own capture with nothing to correct, is still scored
/// as the carved stone, and a candidate that touches a tool is a different design (stale),
/// not a meet violation.
#[test]
fn a_concave_design_preserves_its_planar_meets_and_keeps_its_tools_fixed() {
    use crate::meet_preservation::{
        MeetPreservationBaseline, PreservationPolicy, PreservationViolation,
    };
    let design = Design::concave_fixture();
    let baseline = MeetPreservationBaseline::capture(&design)
        .expect("the planar shell of a concave design has a capturable network");
    let facts = baseline
        .validate(&design, PreservationPolicy::OPTIMIZE)
        .expect("an unchanged concave design validates against its own capture");
    assert!(facts.original_meets > 0);
    assert_eq!(facts.added_meets, 0);

    // Every residual of the unchanged design is zero: the projection has nothing to correct.
    let residuals = baseline
        .residuals(
            &design,
            &pleochroma::geometry::meet_solver::SolveControl::default(),
        )
        .expect("the residuals of a concave design form");
    assert!(residuals.iter().all(|r| r.abs() < 2e-6));

    // The scored stone is still the carved one.
    let solved = design.solve().expect("the design solves");
    let planes = design.planes_from_solved(&solved);
    assert!(
        !candidate::ScoredStone::of(&design, &solved, &planes)
            .geometry()
            .is_convex()
    );

    // A tool is not something a search may edit: that is another design.
    let mut edited = design;
    edited.concave_tiers[0].diameter_ratio = 0.3;
    assert!(matches!(
        baseline.validate(&edited, PreservationPolicy::OPTIMIZE),
        Err(PreservationViolation::StaleCandidate)
    ));
}

/// Tiers that do not resolve leave the flat stone to score, as every display path draws
/// it: a half-resolved set of tools would measure a stone nobody holds.
#[test]
fn tiers_that_do_not_resolve_are_scored_as_the_flat_stone() {
    let mut design = Design::concave_fixture();
    design.concave_tiers[1].diameter_ratio = 0.0;
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let stone = candidate::ScoredStone::of(&design, &solved, &planes);
    assert!(stone.geometry().is_convex());
}
