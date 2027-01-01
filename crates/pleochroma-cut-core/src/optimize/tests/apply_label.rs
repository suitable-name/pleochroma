//! The name an applied Optimize result carries in the history, whichever front end applies it.

use super::super::{
    CANONICAL_LIGHTING_PRESET, ObjectivePreset, OptimizeConfig, OptimizeOptions, OptimizeResult,
    SearchHooks, apply_optimize_candidate, apply_optimize_outcome, apply_optimize_result,
    free_tier_indices_with, optimize_design_with, optimize_label,
};
use crate::{
    design::{Design, tier_hinge_points},
    edit::History,
    templates::TEMPLATES,
};
use pleochroma::optics::materials::GemMaterial;

/// The Rich Teaching Design (template 5) in Quartz: in the crate, so the test always runs.
fn rich_in_quartz() -> Design {
    let spec = &TEMPLATES[4];
    let mut design = Design::fresh_from_spec(spec.fresh_spec(spec.default_material_selection()));
    design.tiers = spec.tiers();
    design.ensure_tier_ids();
    design
}

/// A short Low Windowing run on the Rich Teaching Design, with the settings of the
/// `rich_quartz` lesson (which is known to end with a candidate).
fn lesson_result(design: &Design) -> OptimizeResult {
    let solved = design.solve().expect("the stone solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(design, &solved),
        keep_candidates: 2,
        candidate_separation_deg: Some(0.5),
        min_girdle_fraction: Some(0.5),
        ..OptimizeOptions::default()
    };
    for index in free_tier_indices_with(design, &options) {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - 5.0, angle + 5.0));
    }
    let config = OptimizeConfig {
        weights: ObjectivePreset::LowWindowing.weights(),
        seed: 0,
        max_evaluations: 100,
        starts: 8,
        max_lanes: 1,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz resolves");
    optimize_design_with(design, &quartz, &config, &options, &SearchHooks::default())
        .expect("the lesson's stone optimizes")
}

/// The words are `Optimize 1 tier` / `Optimize N tiers`, spelled once, in the core.
#[test]
fn the_optimize_label_counts_tiers_in_words() {
    assert_eq!(optimize_label(1), "Optimize 1 tier");
    assert_eq!(optimize_label(2), "Optimize 2 tiers");
    assert_eq!(optimize_label(3), "Optimize 3 tiers");
}

/// An applied optimize result is listed as "Optimize N tier(s)", not by the edit's own
/// words ("Change angles of N tiers" / "N combined edits"), through the outcome, the rich
/// result (angles and masts) and a ranked candidate alike. N is the count the call returns
/// and is at least one. Runs on the in-crate Rich Teaching Design.
#[test]
fn an_applied_optimize_result_is_listed_as_optimize() {
    let design = rich_in_quartz();
    let result = lesson_result(&design);
    assert!(
        !result.outcome.changes.is_empty() && !result.candidates.is_empty(),
        "the lesson's run must change something to apply"
    );

    let mut applied = design.clone();
    let mut history = History::new();
    let count = apply_optimize_outcome(&mut history, &mut applied, &result.outcome)
        .expect("certified outcome applies");
    assert!(count >= 1);
    assert_eq!(history.undo_label(), Some(optimize_label(count).as_str()));

    let mut applied = design.clone();
    let mut history = History::new();
    let count = apply_optimize_result(&mut history, &mut applied, &result)
        .expect("certified result applies");
    assert!(count >= 1);
    assert_eq!(history.undo_label(), Some(optimize_label(count).as_str()));

    let mut applied = design;
    let mut history = History::new();
    let count = apply_optimize_candidate(&mut history, &mut applied, &result.candidates[0])
        .expect("certified candidate applies");
    assert!(count >= 1);
    assert_eq!(history.undo_label(), Some(optimize_label(count).as_str()));
}
