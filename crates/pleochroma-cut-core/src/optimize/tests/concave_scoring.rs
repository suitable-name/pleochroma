//! The optimizer scores the stone WITH its concave tools (the Compare window's stone),
//! and a flat design is scored on exactly its planes, bit for bit as before.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, ObjectiveWeights, OptimizeConfig,
        OptimizeOptions, ScoringSetup, SearchHooks, apply_optimize_candidate, candidate,
        evaluate_objective, objective, optimize_design_with, score_finished_design,
    },
    anchored::anchored_options,
    fixtures::{rbc_445, yield_only_weights},
    open_carve::open_carve_design,
    stand_ins::{imported, on_each},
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
    on_each(imported(), rbc_445(), check_flat_planes);
}

fn check_flat_planes(design: &Design) {
    assert!(design.concave_tiers.is_empty(), "the case is a flat design");
    let material = GemMaterial::diamond();
    let solved = design.solve().expect("the design must solve");
    let planes = design.planes_from_solved(&solved);
    let stone = candidate::ScoredStone::of(design, &solved, &planes);
    assert!(stone.geometry().is_convex(), "a flat design has no tools");

    let (via_stone, tone, _) = candidate::measure_with_tone(
        stone.finished(),
        &material,
        &ObjectiveWeights::default(),
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    );
    let direct = evaluate_objective(
        &objective::to_gpu_planes(&planes),
        &material,
        ObjectiveFidelity::Fast,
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
    let shell = evaluate_objective(
        &objective::to_gpu_planes(&planes),
        &material,
        ObjectiveFidelity::Fast,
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
        &candidate::Scoring::for_test(
            &material,
            &weights,
            &baseline,
            CANONICAL_LIGHTING_PRESET,
            None,
            None,
            candidate::preform_volume(candidate_design),
        ),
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
        &candidate::Scoring::for_test(
            &material,
            &ObjectiveWeights::default(),
            &counts,
            CANONICAL_LIGHTING_PRESET,
            None,
            None,
            candidate::preform_volume(&design),
        ),
    );
    assert!(matches!(
        outcome,
        candidate::CandidateOutcome::Accepted { .. }
    ));
}

/// A candidate whose carve stops closing is refused by the candidate path when the start's
/// carve closed, and accepted when none was recorded, so the refusal is the carve gate's alone
/// (deleting the `carve_regressed` gate of `evaluate_candidate_controlled` fails the first
/// assertion).
#[test]
fn a_candidate_whose_carve_stops_closing_is_refused_by_the_candidate_path() {
    let start = Design::concave_fixture();
    let start_solved = start.solve().expect("the fixture pins every mast");
    let recorded = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &start,
        &start_solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let closed_at_start = recorded.with_carve_closed(true);
    let open = open_carve_design();
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let evaluate = |counts: &candidate::BaselineWarningCounts| {
        candidate::evaluate_candidate(
            &open,
            &candidate::Scoring::for_test(
                &material,
                &weights,
                counts,
                CANONICAL_LIGHTING_PRESET,
                None,
                None,
                candidate::preform_volume(&open),
            ),
        )
    };
    assert!(
        matches!(
            evaluate(&recorded),
            candidate::CandidateOutcome::Accepted { .. }
        ),
        "with no carve recorded nothing else refuses the open-carve candidate"
    );
    assert!(
        matches!(
            evaluate(&closed_at_start),
            candidate::CandidateOutcome::Rejected
        ),
        "a carve that closed at the start must keep closing"
    );
}

/// A search on a concave design scores the carved stone, and everything it returns keeps the
/// carve closed: the baseline records that the tools leave a closed stone, and every candidate,
/// applied, still does. The run must find at least one candidate, so the loop below
/// bites (a run that returned nothing would pass it vacuously, and a search that could
/// return an unclosed state would go unnoticed).
///
/// The search drifts the tier the groove sits on, which the final gate refuses
/// whole; `search::result::revert` puts that tier back so the other moves are still offered.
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
        max_evaluations: 60,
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
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(result.outcome.after_score <= result.outcome.before_score);
    assert!(result.outcome.provenance.is_some(), "the result is stamped");
    assert!(
        !result.candidates.is_empty(),
        "the search finds a state that beats the start, so the checks below are not vacuous"
    );
    // No returned state has more warnings of any variant, tool variants included, than
    // the start.
    let start_solved = design.solve().expect("the fixture pins every mast");
    let start_counts = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &start_solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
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
        assert!(
            !candidate::manufacturability_regressed(
                &start_counts,
                &check_manufacturability(&applied, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2),
            ),
            "a candidate has no more warnings of any variant than the start"
        );
    }
}

/// Each of the seven concave tool warning variants is counted on its own, and a state
/// with more of any one than the start is a manufacturability regression, while the start's
/// own count and a variant the start has more of are not. Fails when a tool variant
/// falls into an empty match arm, where no count can regress.
#[test]
fn a_state_with_more_tool_warnings_of_any_variant_than_the_start_is_refused() {
    use crate::manufacturability::ManufacturabilityWarning as W;
    let variants = [
        W::ToolMissesStone {
            tier: 0,
            placement: 0,
        },
        W::ToolBreaksThrough {
            tier: 0,
            placement: 0,
            facet: 0,
        },
        W::ToolRemovesMeet {
            tier: 0,
            placement: 0,
            vertex: 0,
        },
        W::ToolsOverlap { a: 0, b: 1 },
        W::ConcaveSliver { facet: 0 },
        W::ToolRemovesHullVertex {
            tier: 0,
            placement: 0,
        },
        W::ToolEnclosed {
            tier: 0,
            placement: 0,
        },
    ];
    let clean = candidate::BaselineWarningCounts::default();
    for (index, variant) in variants.iter().enumerate() {
        let one = std::slice::from_ref(variant);
        assert!(
            candidate::manufacturability_regressed(&clean, one),
            "{variant:?} against a clean start"
        );
        let start = candidate::BaselineWarningCounts::count(one);
        assert!(
            !candidate::manufacturability_regressed(&start, one),
            "the start's own count is not a regression"
        );
        assert!(
            candidate::manufacturability_regressed(&start, &[variant.clone(), variant.clone()]),
            "a second {variant:?}"
        );
        let other = &variants[(index + 1) % variants.len()];
        assert!(
            candidate::manufacturability_regressed(&start, std::slice::from_ref(other)),
            "{other:?} is a different variant from {variant:?}: counts are per variant"
        );
    }
    assert!(
        !candidate::manufacturability_regressed(&clean, &[]),
        "no warnings, no regression"
    );
}

/// A flat design's metrics reach the yield term untouched.
fn check_flat_metrics(flat_design: &Design) {
    let flat_solved = flat_design.solve().expect("the design must solve");
    let flat_planes = flat_design.planes_from_solved(&flat_solved);
    let flat_metrics = measure_solid(&flat_planes);
    assert!(flat_metrics.is_some(), "the flat stone measures");
    let flat_stone = candidate::ScoredStone::of(flat_design, &flat_solved, &flat_planes);
    assert_eq!(
        flat_stone.yield_metrics(&flat_planes, flat_metrics.as_ref()),
        flat_metrics,
        "no tools: the very metrics the optimizer always read"
    );
}

/// The yield term reads the carved volume (a groove costs material), and a flat design's
/// metrics reach it untouched. The shape penalty reads no volume, so it has nothing to move.
#[test]
fn the_yield_term_reads_the_carved_volume_and_a_flat_design_is_untouched() {
    on_each(imported(), rbc_445(), check_flat_metrics);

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

/// A candidate of a concave design pays for the flat checks 1 to 5 only. The concave-tool
/// check (check 6, many plane-arrangement meshes) is outside the optimizer's gate, and every
/// candidate is a new stone that would never hit its cache. The probe counts the requests this
/// thread made to check 6: the editor's full entry point makes one, the candidate path none.
#[test]
fn a_candidate_of_a_concave_design_never_asks_the_concave_tool_check() {
    use crate::manufacturability::concave_check_requests;
    let design = Design::concave_fixture();
    let material = GemMaterial::diamond();
    let solved = design.solve().expect("the fixture pins every mast");
    let baseline = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ));
    let after_full = concave_check_requests();
    assert!(
        after_full >= 1,
        "the probe sees the full entry point ask check 6"
    );
    let outcome = candidate::evaluate_candidate(
        &design,
        &candidate::Scoring::for_test(
            &material,
            &ObjectiveWeights::default(),
            &baseline,
            CANONICAL_LIGHTING_PRESET,
            None,
            None,
            candidate::preform_volume(&design),
        ),
    );
    assert!(matches!(
        outcome,
        candidate::CandidateOutcome::Accepted { .. }
    ));
    assert_eq!(
        concave_check_requests(),
        after_full,
        "the candidate path must not run check 6"
    );
}
