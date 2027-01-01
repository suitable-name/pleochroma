//! The optimizer scores the stone WITH its frosted facets and frosted girdle, and an unfrosted
//! design is scored on exactly the polished stone, bit for bit as before.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, ObjectiveWeights, OptimizeConfig,
        ScoringSetup, SearchHooks, apply_optimize_candidate, candidate, evaluate_objective,
        evaluate_objective_finished, objective, optimize_design, optimize_design_with,
        score_finished_design,
    },
    anchored::anchored_options,
    fixtures::{component_bits as bits, rbc_445},
    stand_ins::{meet_derived, on_each},
};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta, TierFrosting},
    edit::{Edit, History},
    preform::PreformSpec,
};
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{GpuFacetPlane, StoneGeometry, meet_solver::SolvedTier},
    optics::{materials::GemMaterial, raytracer::FacetFinish},
};

/// `design` with its pavilion mains frosted: the first tier below the girdle, in RBC-445 and
/// in the stand-in alike, whose facets are real stone faces.
fn frosted_of(design: &Design) -> Design {
    let mut design = design.clone();
    let index = design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg < 0.0)
        .expect("the design has a pavilion tier");
    design
        .apply_edit(Edit::SetTierFrosting {
            index,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the tier exists");
    assert!(design.has_frosting());
    design
}

fn solved_and_planes(design: &Design) -> (Vec<SolvedTier>, Vec<(glam::DVec3, f64)>) {
    let solved = design.solve().expect("the design must solve");
    let planes = design.planes_from_solved(&solved);
    (solved, planes)
}

#[test]
fn an_unfrosted_design_has_no_finishes_and_scores_the_polished_stone_bit_for_bit() {
    on_each(meet_derived(), rbc_445(), check_unfrosted);
}

fn check_unfrosted(design: &Design) {
    let material = GemMaterial::diamond();
    let (solved, planes) = solved_and_planes(design);
    let gpu = objective::to_gpu_planes(&planes);
    assert!(
        design.facet_finishes_from_solved(&solved, &gpu).is_empty(),
        "an unfrosted design is the documented all-polished list"
    );

    let stone = candidate::ScoredStone::of(design, &solved, &planes);
    assert_eq!(stone.finished().finishes(), [] as [FacetFinish; 0]);
    let (via_stone, _, _) = candidate::measure_with_tone(
        stone.finished(),
        &material,
        &ObjectiveWeights::default(),
        ObjectiveFidelity::Fast,
        CANONICAL_LIGHTING_PRESET,
    );
    let direct =
        evaluate_objective(&gpu, &material, ObjectiveFidelity::Fast).expect("a stone has planes");
    assert_eq!(bits(&via_stone), bits(&direct));
}

#[test]
fn the_finishes_of_a_frosted_design_mark_exactly_the_frosted_planes() {
    on_each(meet_derived(), rbc_445(), check_finishes);
}

fn check_finishes(design: &Design) {
    let design = frosted_of(design);
    let (solved, planes) = solved_and_planes(&design);
    let gpu = objective::to_gpu_planes(&planes);
    let finishes = design.facet_finishes_from_solved(&solved, &gpu);
    assert_eq!(finishes.len(), gpu.len(), "one finish per plane");

    let frosted = design.frosted_planes_from_solved(&solved);
    assert!(!frosted.is_empty(), "the pavilion mains frost real planes");
    for (index, finish) in finishes.iter().enumerate() {
        let expected = if frosted.contains(&u32::try_from(index).expect("small")) {
            FacetFinish::Frosted
        } else {
            FacetFinish::Polished
        };
        assert_eq!(*finish, expected, "plane {index}");
    }
}

#[test]
fn the_frosted_girdle_flag_frosts_the_girdle_band_on_top_of_the_facets() {
    on_each(meet_derived(), rbc_445(), check_girdle_flag);
}

fn check_girdle_flag(polished: &Design) {
    let mut design = polished.clone();
    let (solved, planes) = solved_and_planes(&design);
    let gpu = objective::to_gpu_planes(&planes);
    design.render_effects.girdle_frosted = true;
    let girdle_only = design.facet_finishes_from_solved(&solved, &gpu);
    assert!(girdle_only.contains(&FacetFinish::Frosted));
    assert!(girdle_only.contains(&FacetFinish::Polished));

    let mut both = frosted_of(polished);
    both.render_effects.girdle_frosted = true;
    let with_both = both.facet_finishes_from_solved(&solved, &gpu);
    let frosted_count =
        |list: &[FacetFinish]| list.iter().filter(|f| **f == FacetFinish::Frosted).count();
    assert!(frosted_count(&with_both) > frosted_count(&girdle_only));
}

#[test]
fn a_frosted_design_is_scored_differently_from_the_polished_one_and_repeatably() {
    on_each(meet_derived(), rbc_445(), check_scored_differently);
}

fn check_scored_differently(polished: &Design) {
    let frosted = frosted_of(polished);
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let score = |design: &Design| {
        let (solved, planes) = solved_and_planes(design);
        score_finished_design(
            design,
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
    };
    let polished_score = score(polished);
    let frosted_score = score(&frosted);
    assert_ne!(
        bits(&polished_score.after),
        bits(&frosted_score.after),
        "frosted facets scatter the traced light"
    );
    assert_eq!(
        bits(&score(&frosted).after),
        bits(&frosted_score.after),
        "a frosted score repeats exactly"
    );
}

#[test]
fn the_design_score_equals_the_direct_finished_stone_call() {
    on_each(meet_derived(), rbc_445(), check_direct_call);
}

fn check_direct_call(design: &Design) {
    let design = frosted_of(design);
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let (solved, planes) = solved_and_planes(&design);
    let gpu = objective::to_gpu_planes(&planes);
    let finishes = design.facet_finishes_from_solved(&solved, &gpu);
    let tools = design.tools_for_scoring(&planes);
    let geom = pleochroma::geometry::StoneGeometry {
        planes: &gpu,
        tools: &tools,
    };
    let direct = evaluate_objective_finished(
        FinishedStone::new(geom, &finishes),
        &material,
        ObjectiveFidelity::Fast,
    );
    let scored = score_finished_design(
        &design,
        &solved,
        &planes,
        &material,
        ScoringSetup {
            weights: &weights,
            fidelity: ObjectiveFidelity::Fast,
            lighting: CANONICAL_LIGHTING_PRESET,
        },
        None,
    );
    assert_eq!(bits(&scored.after), bits(&direct));
}

#[test]
fn a_candidate_of_a_frosted_design_scores_the_frosted_stone() {
    on_each(meet_derived(), rbc_445(), check_candidate);
}

fn check_candidate(polished: &Design) {
    let frosted = frosted_of(polished);
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let score_of = |design: &Design| {
        let (solved, _) = solved_and_planes(design);
        let baseline = candidate::BaselineWarningCounts::count(
            &crate::manufacturability::check_manufacturability(
                design,
                &solved,
                crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
            ),
        );
        match candidate::evaluate_candidate(
            design,
            &candidate::Scoring::for_test(
                &material,
                &weights,
                &baseline,
                CANONICAL_LIGHTING_PRESET,
                None,
                None,
                candidate::preform_volume(design),
            ),
        ) {
            candidate::CandidateOutcome::Accepted { score, .. } => score,
            candidate::CandidateOutcome::Rejected => panic!("the fixture must be accepted"),
        }
    };
    let frosted_score = score_of(&frosted);
    assert_ne!(frosted_score.to_bits(), score_of(polished).to_bits());
    assert_eq!(frosted_score.to_bits(), score_of(&frosted).to_bits());
}

/// The pavilion mains among the tiers of [`tiny_frosted`].
const TINY_PAVILION: usize = 3;

/// A table, four crown mains, a square girdle and four pavilion mains: the brilliant's own
/// tiers, four facets each, with the pavilion frosted.
fn tiny_frosted() -> Design {
    let round = ConstraintTier::standard_round_brilliant();
    let mut tiers: Vec<ConstraintTier> = [0, 2, 4, 5].map(|i| round[i].clone()).to_vec();
    for tier in &mut tiers[1..] {
        tier.indices = vec![0.0, 24.0, 48.0, 72.0];
    }
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    frosted_of(&design)
}

/// The finishes written out from the angle: the planes `pavilion_deg` below the girdle plane are
/// the frosted pavilion mains (-41 degrees as authored; a run may turn them).
fn finishes_by_hand(
    gpu: &[GpuFacetPlane],
    planes: &[(glam::DVec3, f64)],
    pavilion_deg: f64,
) -> Vec<FacetFinish> {
    let pavilion_y = -pavilion_deg.to_radians().cos();
    let finishes: Vec<FacetFinish> = planes
        .iter()
        .map(|(normal, _)| {
            if (normal.y - pavilion_y).abs() < 1e-4 {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    assert_eq!(finishes.len(), gpu.len());
    let frosted = finishes.iter().filter(|&&f| f == FacetFinish::Frosted);
    assert_eq!(frosted.count(), 4, "the four pavilion mains");
    finishes
}

/// The objective figures of `design` traced here, with the hand-written finishes and without
/// any.
fn traced_by_hand(design: &Design, fidelity: ObjectiveFidelity) -> ([u32; 3], [u32; 3]) {
    let (_, planes) = solved_and_planes(design);
    let gpu = objective::to_gpu_planes(&planes);
    let finishes = finishes_by_hand(&gpu, &planes, design.tiers[TINY_PAVILION].angle_deg);
    let geometry = StoneGeometry::planes_only(&gpu);
    let trace = |stone: FinishedStone<'_>| {
        bits(&evaluate_objective_finished(
            stone,
            &GemMaterial::diamond(),
            fidelity,
        ))
    };
    (
        trace(FinishedStone::new(geometry, &finishes)),
        trace(FinishedStone::polished(geometry)),
    )
}

/// The always-on frosted run. The start, a candidate and the returned
/// result carry the figures of an independently configured frosted trace, which differ from
/// the polished ones, and a second run decides the same. It fails when any scoring path strips
/// the finishes, even if two such runs agree with each other.
#[test]
fn a_bounded_run_on_a_frosted_design_moves_and_scores_the_frosted_stone() {
    let design = tiny_frosted();
    let material = GemMaterial::diamond();
    let (frosted_full, polished_full) = traced_by_hand(&design, ObjectiveFidelity::Full);
    assert_ne!(frosted_full, polished_full, "the finish is measurable");
    let config = OptimizeConfig {
        seed: 42,
        starts: 1,
        max_evaluations: 4,
        polish_start_step_deg: None,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let run = || {
        optimize_design_with(
            &design,
            &material,
            &config,
            &anchored_options(&design),
            &SearchHooks::default(),
        )
        .expect("the frosted design solves")
    };
    let first = run();
    assert!(first.outcome.evaluations > 0, "the run tried a move");
    assert_eq!(bits(&first.outcome.before), frosted_full);
    if let Some(best) = first.best_candidate() {
        let mut applied = design.clone();
        apply_optimize_candidate(&mut History::new(), &mut applied, best)
            .expect("the result applies to its source");
        let (expected, _) = traced_by_hand(&applied, ObjectiveFidelity::Full);
        assert_eq!(bits(&best.after), expected);
    } else {
        assert_eq!(bits(&first.outcome.after), frosted_full);
    }
    let second = run();
    assert_eq!(first.outcome, second.outcome);
    assert_eq!(first.mast_changes, second.mast_changes);

    // The `Fast` candidate path, whose figures the search decides on.
    let (solved, _) = solved_and_planes(&design);
    let weights = ObjectiveWeights::default();
    let baseline = candidate::BaselineWarningCounts::count(
        &crate::manufacturability::check_manufacturability(
            &design,
            &solved,
            crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
    );
    let outcome = candidate::evaluate_candidate(
        &design,
        &candidate::Scoring::for_test(
            &material,
            &weights,
            &baseline,
            CANONICAL_LIGHTING_PRESET,
            None,
            None,
            candidate::preform_volume(&design),
        ),
    );
    let candidate::CandidateOutcome::Accepted { score, .. } = outcome else {
        panic!("the fixture must be accepted");
    };
    let (_, planes) = solved_and_planes(&design);
    let gpu = objective::to_gpu_planes(&planes);
    let finishes = finishes_by_hand(&gpu, &planes, design.tiers[TINY_PAVILION].angle_deg);
    let hand = evaluate_objective_finished(
        FinishedStone::new(StoneGeometry::planes_only(&gpu), &finishes),
        &material,
        ObjectiveFidelity::Fast,
    );
    assert_eq!(score.to_bits(), weights.score(&hand).to_bits());
}

/// A whole run on a frosted design: it starts from the frosted stone's score, is
/// deterministic and never worse than its start. Frosted
/// `Full` sweeps are slow unoptimised, so this runs with `--release --ignored`, like the
/// polished acceptance gate.
#[test]
#[ignore = "frosted Full sweeps, see doc comment -- run with --release --ignored"]
fn an_optimizer_run_on_a_frosted_design_is_deterministic() {
    on_each(meet_derived(), rbc_445(), check_frosted_run);
}

fn check_frosted_run(polished: &Design) {
    let design = frosted_of(polished);
    let material = GemMaterial::diamond();
    let config = OptimizeConfig {
        seed: 42,
        max_evaluations: 12,
        ..OptimizeConfig::default()
    };
    let run = |design: &Design| {
        optimize_design(design, &material, &config, &SearchHooks::default())
            .expect("the design solves")
    };
    let first = run(&design);
    let second = run(&design);
    assert_ne!(
        first.before_score.to_bits(),
        run(polished).before_score.to_bits(),
        "the run scores the frosted finish"
    );
    assert_eq!(first.before_score.to_bits(), second.before_score.to_bits());
    assert_eq!(first.after_score.to_bits(), second.after_score.to_bits());
    assert_eq!(first.evaluations, second.evaluations);
    assert!(first.evaluations > 0, "the run tried the frosted stone");
    assert!(first.after_score <= first.before_score + 1e-4);
}
