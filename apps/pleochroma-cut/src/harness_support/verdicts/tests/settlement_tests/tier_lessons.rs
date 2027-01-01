//! Authored tier edits and the exact missing-anchor or restored-solve evidence they require.

use super::{DEBOUNCE, MARK, Script, failed_with, finished};
use crate::harness_support::verdicts::{
    SettleFacts, SettleMark, SettleNeed, SolveBadge, TierLessonNeed, TierLessonReadback, TraceState,
    authored_tier_need, settle_step,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use pleochroma_cut_core::{
    ConstraintTier, Design, DesignSolveError, PreformSpec, ScheduleMeta, templates::TEMPLATES,
};
use pleochroma_editor::{guide::{GuideCatalog, Perform}, view_model::solid_status::status_text_and_is_problem};
use std::time::Duration;

#[test]
fn tier_lessons_bind_solver_expectations_to_exact_step_recipes() {
    let catalog = GuideCatalog::new();
    for (name, needs) in [
        ("tiers-add-a-tier", [
            None, None, Some(TierLessonNeed::AddPavilion),
            Some(TierLessonNeed::AddCrown { star: false }),
            Some(TierLessonNeed::ReadThreeTiers { star: false }),
        ]),
        ("tiers-index-shorthands", [
            None, None, Some(TierLessonNeed::AddPavilion),
            Some(TierLessonNeed::AddCrown { star: true }),
            Some(TierLessonNeed::ReadThreeTiers { star: true }),
        ]),
        ("tiers-edit-a-tier", [
            None, None, Some(TierLessonNeed::EditPavilionMeet),
            Some(TierLessonNeed::RestorePavilion), None,
        ]),
    ] {
        let guide = catalog.get(name).expect("the lesson is authored");
        for (index, need) in needs.into_iter().enumerate() {
            assert_eq!(authored_tier_need(guide, index), Ok(need.map_or(SettleNeed::Observe, SettleNeed::TierLesson)));
        }
        let mut changed = guide.clone();
        changed.steps[2].perform = Some(Perform::solve());
        assert!(authored_tier_need(&changed, 2).is_err());
        let mut changed = guide.clone();
        changed.steps[3].title.push('!');
        assert!(authored_tier_need(&changed, 3).is_err());
        changed.id = "unrelated".to_owned();
        assert_eq!(authored_tier_need(&changed, 3), Ok(SettleNeed::Observe));
    }
}

fn ring(start: u32) -> Vec<f64> {
    (0..8).map(|offset| f64::from((start + 12 * offset) % 96)).collect()
}

fn tier(name: &str, angle_deg: f64, start: u32, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        name: name.to_owned(),
        angle_deg,
        indices: ring(start),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

fn built_tiers(crown: Option<u32>) -> Design {
    let mut tiers = vec![
        tier("G1", 90.0, 0, MeetConstraint::ScaleReference(1.0)),
        tier("P1", -41.0, 12, MeetConstraint::MeetNamed(vec!["G1".to_owned()])),
    ];
    if let Some(start) = crown {
        tiers.push(tier("C1", 34.5, start, MeetConstraint::MeetNamed(vec!["G1".to_owned()])));
    }
    Design::new(PreformSpec::block(1.5, 1.0, 2.5), ScheduleMeta::standard_round_brilliant(), tiers)
}

fn readback(design: &Design, need: TierLessonNeed) -> TierLessonReadback {
    let (text, problem) = status_text_and_is_problem(design);
    let facets = if problem { 0 } else { 1 };
    TierLessonReadback::from_window(need, Some(design), problem, &text, facets)
}

#[test]
fn tier_lesson_readback_requires_real_missing_blocks_and_authored_tiers() {
    for (crown, need, blocks) in [
        (None, TierLessonNeed::AddPavilion, vec![Block::Pavilion]),
        (Some(0), TierLessonNeed::AddCrown { star: false }, vec![Block::Crown, Block::Pavilion]),
        (Some(6), TierLessonNeed::AddCrown { star: true }, vec![Block::Crown, Block::Pavilion]),
    ] {
        let mut design = built_tiers(crown);
        let Err(DesignSolveError::MissingAnchor(error)) = design.solve() else {
            panic!("the authored addition must leave an anchor missing");
        };
        assert_eq!(error.blocks, blocks);
        assert_eq!(readback(&design, need), TierLessonReadback::Matched);
        for (problem, status, facets) in [
            (true, "The solver did not finish.".to_owned(), 0),
            (false, error.to_string(), 0),
            (true, error.to_string(), 1),
            (true, format!("{error} Girdle has no anchor."), 0),
        ] {
            assert_eq!(
                TierLessonReadback::from_window(need, Some(&design), problem, &status, facets),
                TierLessonReadback::WrongStatus,
            );
        }
        design.tiers[1].constraint = MeetConstraint::MeetNamed(vec!["other".to_owned()]);
        assert_eq!(readback(&design, need), TierLessonReadback::WrongTiers);
        design.tiers[1].constraint = MeetConstraint::MeetNamed(vec!["G1".to_owned()]);
        design.tiers[1].indices[0] = 2.0;
        assert_eq!(readback(&design, need), TierLessonReadback::WrongTiers);
    }
    let star = built_tiers(Some(6));
    assert_eq!(
        readback(&star, TierLessonNeed::AddCrown { star: false }),
        TierLessonReadback::WrongTiers,
    );
}

#[test]
fn tier_lesson_undo_restores_the_original_pavilion_anchor_and_closes() {
    let spec = TEMPLATES.iter().find(|spec| spec.name == "Rich Teaching Design").expect("lesson template");
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    let index = design.tiers.iter().position(|tier| tier.name == "Pavilion Main").expect("pavilion");
    design.tiers[index].name = "P1".to_owned();
    design.tiers[index].angle_deg = -41.0;
    let original = design.tiers[index].constraint.clone();
    design.tiers[index].constraint = MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]);
    assert_eq!(readback(&design, TierLessonNeed::EditPavilionMeet), TierLessonReadback::Matched);
    assert_eq!(readback(&design, TierLessonNeed::RestorePavilion), TierLessonReadback::WrongTiers);
    design.tiers[index].constraint = original;
    assert_eq!(readback(&design, TierLessonNeed::RestorePavilion), TierLessonReadback::Matched);
    design.tiers[index].constraint = MeetConstraint::ScaleReference(0.0);
    assert_eq!(readback(&design, TierLessonNeed::RestorePavilion), TierLessonReadback::WrongTiers);
}

fn settle(need: SettleNeed, before: SettleMark, facts: SettleFacts) -> Result<SettleMark, &'static str> {
    settle_step(&mut Script { at: Duration::ZERO, facts: |_| facts }, before, need, DEBOUNCE)
}

#[test]
fn tier_lessons_reject_stale_wrong_or_unscoped_solve_receipts() {
    let before = SettleMark { epoch: Some(8), ..MARK };
    let mut valid = finished();
    valid.render.expected = false;
    valid.solve.epoch = before.epoch;
    valid.solve.badge = SolveBadge::Failed;
    valid.solve.tier_lesson = TierLessonReadback::Matched;
    let need = SettleNeed::TierLesson(TierLessonNeed::AddPavilion);
    assert!(settle(need, before, valid).is_ok());
    failed_with(settle(SettleNeed::Observe, before, valid), "solve failed");

    let mut wrong = valid;
    wrong.solve.generation = before.solve;
    failed_with(settle(need, before, wrong), "required solve did not land");
    wrong = valid;
    wrong.solve.epoch = Some(9);
    failed_with(settle(need, before, wrong), "wrong editor revision");
    wrong = valid;
    wrong.solve.canceled = true;
    failed_with(settle(need, before, wrong), "expected solve outcome");
    wrong = valid;
    wrong.solve.tier_lesson = TierLessonReadback::WrongStatus;
    failed_with(settle(need, before, wrong), "exact solver outcome");
    wrong = valid;
    wrong.render.expected = true;
    wrong.render.trace = TraceState::Refused;
    failed_with(settle(need, before, wrong), "tracer refused the scene");

    let reader = SettleNeed::TierLesson(TierLessonNeed::ReadThreeTiers { star: false });
    let after = valid.mark();
    assert!(settle(reader, after, valid).is_ok());
    failed_with(settle(reader, before, valid), "wrong editor revision");
    wrong = valid;
    wrong.solve.generation += 1;
    failed_with(settle(reader, after, wrong), "expected solve outcome");

    let undo = SettleNeed::TierLesson(TierLessonNeed::RestorePavilion);
    failed_with(settle(undo, before, valid), "exact solver outcome");
    valid.solve.badge = SolveBadge::Solved;
    assert!(settle(undo, before, valid).is_ok());
}
