//! Tests that apply results and candidates through `History`, plus the hinge helper check.

use super::*;

// --- applying results and candidates (no search) ---

/// The stand-in's pavilion main and crown main, and the library design's counterparts.
const PAVILION: (usize, usize) = (5, 0);
const CROWN: (usize, usize) = (2, 8);

/// Runs `check` on a pinned tier of the stand-in and of the library design.
fn on_tier(tiers: (usize, usize), check: fn(&Design, usize)) {
    on_each(
        (imported(), tiers.0),
        imported_rbc().map(|design| (design, tiers.1)),
        |(design, index): &(Design, usize)| check(design, *index),
    );
}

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
    on_tier(PAVILION, |original, index| {
        let result = result_for(original, index, 1.25, 0.015);
        let mut design = original.clone();
        let mut history = History::new();
        assert!(apply_optimize_result(&mut history, &mut design, &result).is_err());
        assert_eq!(&design, original);
        assert!(!history.can_undo());
    });
}

#[test]
fn an_uncertified_ranked_alternative_is_rejected() {
    on_tier(CROWN, |original, index| {
        let result = result_for(original, index, -0.75, -0.01);
        let candidate = uncertified_candidate(
            result.outcome.changes.clone(),
            result.mast_changes.clone(),
            result.outcome.after,
            result.outcome.after_score,
        );
        let mut design = original.clone();
        let mut history = History::new();
        assert!(apply_optimize_candidate(&mut history, &mut design, &candidate).is_err());
        assert_eq!(&design, original);
        assert!(!history.can_undo());
    });
}

/// The tests build a hand-made ranked alternative with the one fixture
/// `uncertified_candidate` (no provenance, no baseline, no tone, no look, zero yield loss) and
/// spell no `OptimizeCandidate` literal of their own; applying it is refused.
#[test]
fn the_uncertified_candidate_fixture_carries_no_provenance_and_cannot_apply() {
    // The fixture's fields and the structure rule need no design.
    let after = crate::optimize::ObjectiveComponents {
        windowing_pct: 1.0,
        extinction_pct: 2.0,
        tilt_brilliance_pct: 3.0,
    };
    let changes = vec![AngleChange {
        index: 8,
        from_deg: 41.0,
        to_deg: 40.5,
    }];
    let candidate = uncertified_candidate(changes.clone(), Vec::new(), after, 2.5);
    assert!(candidate.provenance.is_none() && candidate.preservation_baseline.is_none());
    assert_eq!((candidate.changes, candidate.after), (changes, after));
    assert!((candidate.score - 2.5).abs() < f32::EPSILON);
    assert!(candidate.yield_loss_pct.abs() < f32::EPSILON);
    assert!(candidate.tone.is_none() && candidate.look.is_none());

    // The literal is searched with every whitespace run removed, so rustfmt's indent and line
    // breaks do not matter.
    let literal = ["Optimize", "Candidate", "{provenance"].concat();
    for (name, text) in [
        ("driven.rs", include_str!("../driven.rs")),
        ("apply.rs", include_str!("apply.rs")),
    ] {
        let squeezed: String = text.split_whitespace().collect();
        assert!(
            !squeezed.contains(&literal),
            "{name} builds its own candidate literal"
        );
    }

    on_each(imported(), imported_rbc(), |original| {
        let mut design = original.clone();
        let mut history = History::new();
        let again = uncertified_candidate(Vec::new(), Vec::new(), after, 2.5);
        assert!(apply_optimize_candidate(&mut history, &mut design, &again).is_err());
        assert_eq!(&design, original);
        assert!(!history.can_undo());
    });
}

#[test]
fn an_uncertified_mast_only_result_is_rejected() {
    on_tier(PAVILION, |original, index| {
        let mut result = result_for(original, index, 0.0, 0.02);
        result.outcome.changes.clear();
        let mut design = original.clone();
        let mut history = History::new();
        assert!(apply_optimize_result(&mut history, &mut design, &result).is_err());
        assert_eq!(&design, original);
        assert!(!history.can_undo());
    });
}

#[test]
fn a_stale_mast_is_rejected_without_touching_the_design() {
    on_tier(PAVILION, |original, index| {
        let mut result = result_for(original, index, 1.0, 0.01);
        result.mast_changes[0].from_mast += 1e-9;
        let mut design = original.clone();
        let mut history = History::new();
        let error = apply_optimize_result(&mut history, &mut design, &result)
            .expect_err("a mast that no longer matches is stale");
        assert_eq!(error.index, index);
        assert_eq!(&design, original, "all or nothing");
        assert!(!history.undo(&mut design).expect("undo"));
    });
}

#[test]
fn a_mast_change_on_a_tier_that_is_not_anchored_is_rejected() {
    // Tier 1 of both is derived from a meet, not a ScaleReference.
    on_each(meet_derived(), rbc_445(), |original| {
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
        assert_eq!(&design, original);
    });
}

#[test]
fn a_mast_change_past_the_last_tier_is_rejected() {
    on_each(imported(), imported_rbc(), |original| {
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
        let mut design = original.clone();
        let mut history = History::new();
        let error =
            apply_optimize_result(&mut history, &mut design, &result).expect_err("no such tier");
        assert_eq!(error.index, tier_count + 2);
        assert_eq!(error.tier_count, tier_count);
    });
}

#[test]
fn an_empty_result_applies_nothing_and_records_no_edit() {
    on_each(imported(), imported_rbc(), |original| {
        let mut design = original.clone();
        let result = optimize_design_with(
            &design,
            &GemMaterial::diamond(),
            &small_config(0),
            &OptimizeOptions::default(),
            &SearchHooks::default(),
        )
        .expect("a fully pinned source returns a certified unchanged result");
        assert_eq!(result.outcome.evaluations, 0, "nothing is free to search");
        assert_eq!(result.outcome.changes.len(), 0);
        assert_eq!(result.mast_changes.len(), 0);
        let mut history = History::new();
        assert_eq!(
            apply_optimize_result(&mut history, &mut design, &result).expect("applies"),
            0
        );
        assert_eq!(&design, original);
        assert!(!history.undo(&mut design).expect("undo"));
    });
}

#[test]
fn an_uncertified_outcome_cannot_apply_only_the_angles() {
    on_tier(PAVILION, |original, index| {
        let result = result_for(original, index, 1.0, 0.05);
        let mut design = original.clone();
        let mut history = History::new();
        assert!(apply_optimize_outcome(&mut history, &mut design, &result.outcome).is_err());
        assert_eq!(&design, original);
        assert!(!history.can_undo());
    });
}

#[test]
fn a_certified_outcome_applies_the_same_masts_as_the_rich_result() {
    on_anchored_runs(|run| {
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
    });
}

// --- the hinge helper agrees with the search space about what is free ---

#[test]
fn the_run_options_hold_a_hinge_for_every_tier_the_run_may_change() {
    on_anchored_runs(|run| {
        let hinges = hinge_points(&run.design);
        assert_eq!(run.options.anchor_hinges, hinges);
        assert_ne!(hinges.len(), 0);
        assert_eq!(
            free_tier_indices_with(&run.design, &run.options),
            hinges.keys().copied().collect::<Vec<_>>()
        );
    });
}
