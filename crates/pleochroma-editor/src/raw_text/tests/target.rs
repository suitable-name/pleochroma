//! Applying raw text that edits a tier whose depth is set by a target.

use super::*;
use crate::{
    session::EditorSession,
    test_support::{PAVILION_MAIN, brilliant_session, with_target},
};
use pleochroma::{
    geometry::{meet_solver::MeetConstraint, stone_metrics::measure_solid},
    render_setup::anchor_width_of,
};
use pleochroma_cut_core::TierTarget;

const TARGET_DEPTH_MM: f64 = 2.8;
const ORIGINAL_INSTRUCTION: &str = "Prepolish the mains";
const EDITED_INSTRUCTION: &str = "Polish the mains";

fn target_session() -> EditorSession {
    let mut session = brilliant_session();
    with_target(
        &mut session,
        PAVILION_MAIN,
        TierTarget::DepthMm(TARGET_DEPTH_MM),
    );
    session.design.tiers[PAVILION_MAIN].original_notes = Some(ORIGINAL_INSTRUCTION.to_owned());
    session
        .design
        .tier_notes
        .insert(PAVILION_MAIN, "Check the girdle first".to_owned());
    session
}

fn target_text(design: &Design) -> TextBase {
    let solved = design.solve().expect("the depth target solves");
    assert!(solved[PAVILION_MAIN].mast > 0.0);
    TextBase::generate(design, &solved, &[]).expect("the solved design writes")
}

fn instruction_edit(design: &Design, base: &TextBase) -> ApplyPlan {
    let edited = base
        .text()
        .replacen(ORIGINAL_INSTRUCTION, EDITED_INSTRUCTION, 1);
    assert_ne!(edited, base.text());
    base.plan_apply(design, &edited, &[]).expect("plans")
}

fn assert_target_depth(design: &Design) {
    let solved = design.solve().expect("the depth target solves");
    let planes = design.planes_from_solved(&solved);
    let solid = measure_solid(&planes).expect("the stone is closed");
    let width = anchor_width_of(&solid).expect("the stone has a caliper width");
    let size_mm = design.girdle_diameter_mm.expect("the stone is sized");
    let depth_mm = solved[PAVILION_MAIN].mast * size_mm / width;
    assert!(
        (depth_mm - TARGET_DEPTH_MM).abs() <= 1e-6,
        "measured depth {depth_mm:.7} mm, expected {TARGET_DEPTH_MM} mm"
    );
}

fn assert_undo_restores(session: &mut EditorSession, before: &ScheduleState) {
    assert_eq!(session.history().len_undo(), 1);
    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(&ScheduleState::of(&session.design), before);
}

#[test]
fn instruction_edit_keeps_a_resolved_depth_target() {
    let mut session = target_session();
    let before = ScheduleState::of(&session.design);
    let base = target_text(&session.design);
    let plan = instruction_edit(&session.design, &base);
    assert!(any_line(&plan.report.changed, "Instruction text"));
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);

    let applied = apply_plan(&mut session, plan).expect("the session takes the instruction edit");
    assert!(applied.is_some());
    let design = &session.design;
    assert_eq!(design.tier_ids, before.tier_ids);
    assert_eq!(design.tier_targets, before.tier_targets);
    assert_eq!(design.tier_notes, before.tier_notes);
    let tier = &design.tiers[PAVILION_MAIN];
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.0));
    assert_eq!(tier.original_notes.as_deref(), Some(EDITED_INSTRUCTION));
    assert_target_depth(design);

    assert_undo_restores(&mut session, &before);
    assert_target_depth(&session.design);
}

#[test]
fn explicit_depth_edit_replaces_a_resolved_depth_target() {
    const NEW_MAST: f64 = 0.6;
    let mut session = target_session();
    let before = ScheduleState::of(&session.design);
    let base = target_text(&session.design);
    let mut schedule = parse_text(base.text())
        .expect("the generated text parses")
        .schedule;
    assert_ne!(
        schedule.tiers[PAVILION_MAIN].mast.to_bits(),
        NEW_MAST.to_bits()
    );
    schedule.tiers[PAVILION_MAIN].mast = NEW_MAST;
    let edited = schedule_text(schedule).expect("the new depth writes");
    let plan = base
        .plan_apply(&session.design, &edited, &[])
        .expect("plans");
    assert!(any_line(&plan.report.changed, "Cut depth"));
    assert!(any_line(&plan.report.lost, "depth target"));

    let applied = apply_plan(&mut session, plan).expect("the session takes the depth edit");
    assert!(applied.is_some());
    let design = &session.design;
    assert_eq!(design.tier_ids, before.tier_ids);
    assert!(design.tier_targets.is_empty());
    assert_eq!(design.tier_notes, before.tier_notes);
    let tier = &design.tiers[PAVILION_MAIN];
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(NEW_MAST));
    assert_eq!(tier.original_notes.as_deref(), Some(ORIGINAL_INSTRUCTION));
    let solved = design.solve().expect("the pinned depth solves");
    assert_eq!(solved[PAVILION_MAIN].mast.to_bits(), NEW_MAST.to_bits());

    assert_undo_restores(&mut session, &before);
    assert_target_depth(&session.design);
}

#[test]
fn instruction_edit_normalizes_a_stale_target_pin() {
    let mut session = target_session();
    session.design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.67);
    let before = ScheduleState::of(&session.design);
    let base = target_text(&session.design);

    let unchanged = base
        .plan_apply(&session.design, base.text(), &[])
        .expect("unchanged text plans");
    assert!(
        apply_plan(&mut session, unchanged)
            .expect("the unchanged text applies")
            .is_none()
    );
    assert_eq!(ScheduleState::of(&session.design), before);
    assert!(!session.history().can_undo());

    let plan = instruction_edit(&session.design, &base);
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);
    let applied = apply_plan(&mut session, plan).expect("the session takes the instruction edit");
    assert!(applied.is_some());
    let mut expected = before.clone();
    let tier = &mut expected.tiers[PAVILION_MAIN];
    tier.constraint = MeetConstraint::ScaleReference(0.0);
    tier.original_notes = Some(EDITED_INSTRUCTION.to_owned());
    tier.imported_meet = Some(MeetConstraint::MeetExisting);
    assert_eq!(ScheduleState::of(&session.design), expected);
    assert_target_depth(&session.design);

    assert_undo_restores(&mut session, &before);
}
