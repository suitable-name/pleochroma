//! Tests that apply results and candidates through `History`, plus the hinge helper check.

use super::*;

// --- applying results and candidates (no search) ---

fn result_for(design: &Design, index: usize, delta_deg: f64, mast_delta: f64) -> OptimizeResult {
    let from_deg = design.tiers[index].angle_deg;
    let from_mast = pinned_mast(design, index);
    OptimizeResult {
        outcome: uncertified_outcome(
            4,
            vec![AngleChange {
                index,
                from_deg,
                to_deg: from_deg + delta_deg,
            }],
        ),
        mast_changes: vec![MastChange {
            index,
            from_mast,
            to_mast: from_mast + mast_delta,
        }],
        candidates: Vec::new(),
        tone_before: None,
        tone_goal: None,
        lighting: crate::optimize::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    }
}

#[test]
fn an_uncertified_angle_and_depth_result_is_rejected() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let result = result_for(&original, 0, 1.25, 0.015);
    let mut design = original.clone();
    let mut history = History::new();
    assert!(apply_optimize_result(&mut history, &mut design, &result).is_err());
    assert_eq!(design, original);
    assert!(!history.can_undo());
}

#[test]
fn an_uncertified_ranked_alternative_is_rejected() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let result = result_for(&original, 8, -0.75, -0.01);
    let candidate = OptimizeCandidate {
        provenance: None,
        preservation_baseline: None,
        changes: result.outcome.changes.clone(),
        mast_changes: result.mast_changes.clone(),
        after: result.outcome.after,
        score: result.outcome.after_score,
        yield_loss_pct: 0.0,
        tone: None,
        look: None,
    };
    let mut design = original.clone();
    let mut history = History::new();
    assert!(apply_optimize_candidate(&mut history, &mut design, &candidate).is_err());
    assert_eq!(design, original);
    assert!(!history.can_undo());
}

#[test]
fn an_uncertified_mast_only_result_is_rejected() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let mut result = result_for(&original, 0, 0.0, 0.02);
    result.outcome.changes.clear();
    let mut design = original.clone();
    let mut history = History::new();
    assert!(apply_optimize_result(&mut history, &mut design, &result).is_err());
    assert_eq!(design, original);
    assert!(!history.can_undo());
}

#[test]
fn a_stale_mast_is_rejected_without_touching_the_design() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let mut result = result_for(&original, 0, 1.0, 0.01);
    result.mast_changes[0].from_mast += 1e-9;
    let mut design = original.clone();
    let mut history = History::new();
    let error = apply_optimize_result(&mut history, &mut design, &result)
        .expect_err("a mast that no longer matches is stale");
    assert_eq!(error.index, 0);
    assert_eq!(design, original, "all or nothing");
    assert!(!history.undo(&mut design).expect("undo"));
}

#[test]
fn a_mast_change_on_a_tier_that_is_not_anchored_is_rejected() {
    // Tier 1 of the meet-structure fixture is derived from a meet, not a ScaleReference.
    let Some(original) = rbc_445() else {
        return;
    };
    assert!(!matches!(
        original.tiers[1].constraint,
        MeetConstraint::ScaleReference(_)
    ));
    let result = OptimizeResult {
        outcome: uncertified_outcome(4, Vec::new()),
        mast_changes: vec![MastChange {
            index: 1,
            from_mast: 0.5,
            to_mast: 0.6,
        }],
        candidates: Vec::new(),
        tone_before: None,
        tone_goal: None,
        lighting: crate::optimize::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    };
    let mut design = original.clone();
    let mut history = History::new();
    assert!(apply_optimize_result(&mut history, &mut design, &result).is_err());
    assert_eq!(design, original);
}

#[test]
fn a_mast_change_past_the_last_tier_is_rejected() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let tier_count = original.tiers.len();
    let result = OptimizeResult {
        outcome: uncertified_outcome(4, Vec::new()),
        mast_changes: vec![MastChange {
            index: tier_count + 2,
            from_mast: 0.5,
            to_mast: 0.6,
        }],
        candidates: Vec::new(),
        tone_before: None,
        tone_goal: None,
        lighting: crate::optimize::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    };
    let mut design = original;
    let mut history = History::new();
    let error =
        apply_optimize_result(&mut history, &mut design, &result).expect_err("no such tier");
    assert_eq!(error.index, tier_count + 2);
    assert_eq!(error.tier_count, tier_count);
}

#[test]
fn an_empty_result_applies_nothing_and_records_no_edit() {
    let Some(mut design) = imported_rbc() else {
        return;
    };
    let original = design.clone();
    let result = optimize_design_with(
        &design,
        &GemMaterial::diamond(),
        &small_config(0),
        &OptimizeOptions::default(),
        &SearchHooks::default(),
    )
    .expect("a fully pinned source returns a certified unchanged result");
    assert_eq!(result.outcome.changes.len(), 0);
    assert_eq!(result.mast_changes.len(), 0);
    let mut history = History::new();
    assert_eq!(
        apply_optimize_result(&mut history, &mut design, &result).expect("applies"),
        0
    );
    assert_eq!(design, original);
    assert!(!history.undo(&mut design).expect("undo"));
}

#[test]
fn an_uncertified_outcome_cannot_apply_only_the_angles() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let result = result_for(&original, 0, 1.0, 0.05);
    let mut design = original.clone();
    let mut history = History::new();
    assert!(apply_optimize_outcome(&mut history, &mut design, &result.outcome).is_err());
    assert_eq!(design, original);
    assert!(!history.can_undo());
}

#[test]
fn a_certified_outcome_applies_the_same_masts_as_the_rich_result() {
    let Some(run) = anchored_run() else {
        return;
    };
    assert!(
        !run.result.mast_changes.is_empty(),
        "the regression must exercise depth changes"
    );
    let mut rich = run.design.clone();
    let mut legacy = run.design.clone();
    let mut rich_history = History::new();
    let mut legacy_history = History::new();
    let rich_count = apply_optimize_result(&mut rich_history, &mut rich, &run.result)
        .expect("certified rich result");
    let legacy_count =
        apply_optimize_outcome(&mut legacy_history, &mut legacy, &run.result.outcome)
            .expect("certified portable outcome");
    assert_eq!(legacy_count, rich_count);
    assert_eq!(legacy, rich);
    assert!(legacy_count > 0);
    assert!(legacy_history.undo(&mut legacy).unwrap());
    assert_eq!(legacy, run.design);
    assert!(!legacy_history.can_undo());
}

// --- the hinge helper agrees with the search space about what is free ---

#[test]
fn the_run_options_hold_a_hinge_for_every_tier_the_run_may_change() {
    let Some(run) = anchored_run() else {
        return;
    };
    let hinges = hinge_points(&run.design);
    assert_eq!(run.options.anchor_hinges, hinges);
    assert_eq!(
        free_tier_indices_with(&run.design, &run.options),
        hinges.keys().copied().collect::<Vec<_>>()
    );
}
