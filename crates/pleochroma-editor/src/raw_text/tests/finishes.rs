//! Facet finishes live outside ASC. A surviving tier can still lose a finished facet.

use super::*;
use crate::session::EditorSession;
use pleochroma_cut_core::{
    History, SurfaceFinish, SurfaceGrade, TierFrosting, TierId, TierSurface,
};
use std::collections::BTreeMap;

const FINE: SurfaceFinish = SurfaceFinish::of_grade(SurfaceGrade::GroundFine);
const COARSE: SurfaceFinish = SurfaceFinish::of_grade(SurfaceGrade::GroundCoarse);

fn marked_crown(facets: &[(f64, SurfaceFinish)]) -> Design {
    let mut design = fixture();
    let id = design.tier_ids[1];
    let positions = facets.iter().map(|&(at, _)| at).collect();
    design
        .tier_frosting
        .insert(id, TierFrosting::Facets(positions));
    design.tier_surfaces.insert(
        id,
        TierSurface {
            finish: SurfaceFinish::IDEAL,
            facets: facets.to_vec(),
        },
    );
    design
}

fn replace_72(design: &Design) -> ApplyPlan {
    let base = text_of(design);
    let edited = base.replace("n C1 24 48 72", "n C1 24 48 70");
    let plan = plan_apply(design, &base, &edited, &[]).expect("plans the replacement");
    assert_eq!(plan.state.tier_ids[1], design.tier_ids[1]);
    assert_eq!(plan.state.tiers[1].indices, [0.0, 24.0, 48.0, 70.0]);
    plan
}

fn commit(session: &mut EditorSession, plan: ApplyPlan) {
    apply_plan(session, plan)
        .expect("the session accepts the plan")
        .expect("the text changes the schedule");
}

// Inspect storage, since a lookup on live facets alone would hide a stale 72.
fn assert_only_24(state: &ScheduleState, id: TierId) {
    assert_eq!(state.tier_ids[1], id);
    assert_eq!(
        state.tier_frosting,
        BTreeMap::from([(id, TierFrosting::Facets(vec![24.0]))])
    );
    let surface = TierSurface {
        finish: SurfaceFinish::IDEAL,
        facets: vec![(24.0, FINE)],
    };
    assert_eq!(state.tier_surfaces, BTreeMap::from([(id, surface)]));
}

#[test]
fn replacing_a_facet_keeps_only_the_surviving_marks_in_the_plan_and_session() {
    let design = marked_crown(&[(24.0, FINE), (72.0, COARSE)]);
    let id = design.tier_ids[1];
    let plan = replace_72(&design);
    assert_only_24(&plan.state, id);
    let [loss] = plan.report.lost.as_slice() else {
        panic!("expected a single loss for C1, got {:?}", plan.report);
    };
    assert!(loss.contains("C1"), "{loss}");
    assert!(loss.contains("1 frosting mark"), "{loss}");
    assert!(loss.contains("1 surface override"), "{loss}");

    let mut session = EditorSession::with_history(design, History::new());
    commit(&mut session, plan);
    assert_eq!(session.design.tiers[1].indices, [0.0, 24.0, 48.0, 70.0]);
    assert_only_24(&ScheduleState::of(&session.design), id);
}

#[test]
fn adding_72_back_in_text_does_not_restore_its_marks() {
    let design = marked_crown(&[(24.0, FINE), (72.0, COARSE)]);
    let id = design.tier_ids[1];
    let first = replace_72(&design);
    let mut session = EditorSession::with_history(design, History::new());
    commit(&mut session, first);
    assert_eq!(session.design.tiers[1].indices, [0.0, 24.0, 48.0, 70.0]);

    let base = text_of(&session.design);
    let edited = base.replace("n C1 24 48 70", "n C1 24 48 70 72");
    let second = plan_apply(&session.design, &base, &edited, &[]).expect("plans the addition");
    assert!(second.report.lost.is_empty(), "{:?}", second.report);
    commit(&mut session, second);
    assert_eq!(
        session.design.tiers[1].indices,
        [0.0, 24.0, 48.0, 70.0, 72.0]
    );
    assert_only_24(&ScheduleState::of(&session.design), id);
}

#[test]
fn undoing_the_replacement_restores_both_original_finishes_and_frosting() {
    let before = marked_crown(&[(24.0, FINE), (72.0, COARSE)]);
    let mut session = EditorSession::with_history(before.clone(), History::new());
    commit(&mut session, replace_72(&before));
    assert_only_24(&ScheduleState::of(&session.design), before.tier_ids[1]);

    assert!(session.undo().expect("undoes the replacement").is_some());
    assert_eq!(session.design, before);
    assert_eq!(
        ScheduleState::of(&session.design),
        ScheduleState::of(&before)
    );
    assert!(session.undo().expect("one step only").is_none());
}

#[test]
fn changing_the_indices_drops_frosting_and_finishes_of_facets_that_are_gone() {
    let design = marked_crown(&[(72.0, COARSE)]);
    let id = design.tier_ids[1];
    assert_eq!(design.tier_frosting[&id], TierFrosting::Facets(vec![72.0]));
    assert_eq!(design.tier_surfaces[&id].facets, [(72.0, COARSE)]);

    let plan = replace_72(&design);
    assert!(plan.state.tier_frosting.is_empty());
    assert!(plan.state.tier_surfaces.is_empty());
    assert_eq!(
        plan.report.lost,
        ["The index changes remove 1 frosting mark and 1 surface override from C1."]
    );

    let mut session = EditorSession::with_history(design, History::new());
    commit(&mut session, plan);
    assert_eq!(session.design.tier_ids[1], id);
    assert_eq!(session.design.tiers[1].indices, [0.0, 24.0, 48.0, 70.0]);
    assert!(session.design.tier_frosting.is_empty());
    assert!(session.design.tier_surfaces.is_empty());
}

#[test]
fn deleting_the_last_marked_facet_removes_both_map_entries() {
    let design = marked_crown(&[(72.0, COARSE)]);
    let base = text_of(&design);
    let edited = base.replace("n C1 24 48 72", "n C1 24 48");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans the deletion");
    assert_eq!(plan.state.tier_ids[1], design.tier_ids[1]);
    assert_eq!(plan.state.tiers[1].indices, [0.0, 24.0, 48.0]);
    assert!(plan.state.tier_surfaces.is_empty());
    assert!(plan.state.tier_frosting.is_empty());
}

#[test]
fn losing_a_surface_override_keeps_the_tier_finish_and_whole_tier_frosting() {
    let mut design = marked_crown(&[(72.0, COARSE)]);
    let id = design.tier_ids[1];
    design.tier_frosting.insert(id, TierFrosting::Tier);
    design
        .tier_surfaces
        .get_mut(&id)
        .expect("C1 surface")
        .finish = FINE;

    let plan = replace_72(&design);
    assert_eq!(plan.state.tier_frosting[&id], TierFrosting::Tier);
    assert_eq!(plan.state.tier_surfaces[&id], TierSurface::of_tier(FINE));
    let [loss] = plan.report.lost.as_slice() else {
        panic!("expected only a surface loss for C1, got {:?}", plan.report);
    };
    assert!(
        loss.contains("C1") && loss.contains("1 surface override"),
        "{loss}"
    );
    assert!(!loss.contains("frosting"), "{loss}");
}

#[test]
fn two_replacements_report_losses_by_tier_and_discard_an_old_orphan() {
    let mut design = fixture();
    let crown = design.tier_ids[1];
    let pavilion = design.tier_ids[3];
    // C1 has no 70 yet. An old mark stored there must not attach to the new facet.
    design
        .tier_frosting
        .insert(crown, TierFrosting::Facets(vec![24.0, 70.0, 72.0]));
    design.tier_surfaces.insert(
        pavilion,
        TierSurface {
            finish: SurfaceFinish::IDEAL,
            facets: vec![(48.0, FINE), (72.0, COARSE)],
        },
    );

    let base = text_of(&design);
    let edited = base
        .replace("n C1 24 48 72", "n C1 24 48 70")
        .replace("n P1 24 48 72", "n P1 24 48 70");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans both replacements");
    assert_eq!(plan.state.tier_ids, design.tier_ids);
    for tier in [1, 3] {
        assert_eq!(plan.state.tiers[tier].indices, [0.0, 24.0, 48.0, 70.0]);
    }
    assert_eq!(
        plan.state.tier_frosting,
        BTreeMap::from([(crown, TierFrosting::Facets(vec![24.0]))])
    );
    let surface = TierSurface {
        finish: SurfaceFinish::IDEAL,
        facets: vec![(48.0, FINE)],
    };
    assert_eq!(
        plan.state.tier_surfaces,
        BTreeMap::from([(pavilion, surface)])
    );

    let lost = &plan.report.lost;
    assert_eq!(lost.len(), 2, "{lost:?}");
    assert!(
        any_line(lost, "remove 2 frosting marks from C1."),
        "{lost:?}"
    );
    assert!(
        any_line(lost, "remove 1 surface override from P1."),
        "{lost:?}"
    );
}

#[test]
fn marks_spelled_96_stay_on_zero_when_72_is_replaced() {
    let design = marked_crown(&[(96.0, FINE)]);
    let id = design.tier_ids[1];
    let plan = replace_72(&design);
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);
    let TierFrosting::Facets(positions) = &plan.state.tier_frosting[&id] else {
        panic!("only the facet at zero should be frosted");
    };
    assert!(matches!(positions.as_slice(), [0.0 | 96.0]));
    let surface = &plan.state.tier_surfaces[&id];
    assert!(matches!(surface.facets.as_slice(), [(0.0 | 96.0, finish)] if *finish == FINE));
}

#[test]
fn on_a_larger_gear_the_old_zero_mark_does_not_move_to_a_new_96() {
    let design = marked_crown(&[(96.0, FINE)]);
    let id = design.tier_ids[1];
    let base = text_of(&design);
    let edited = base
        .replace("g 96 0", "g 120 0")
        .replace("n C1 24 48 72", "n C1 24 48 72 96");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans the larger gear");
    assert_eq!(plan.state.meta.gear_teeth, 120);
    assert_eq!(plan.state.tier_ids[1], id);
    assert_eq!(plan.state.tiers[1].indices, [0.0, 24.0, 48.0, 72.0, 96.0]);
    assert_eq!(
        plan.state.tier_frosting[&id],
        TierFrosting::Facets(vec![0.0])
    );
    assert_eq!(plan.state.tier_surfaces[&id].facets, [(0.0, FINE)]);
    assert!(!any_line(&plan.report.lost, "C1"), "{:?}", plan.report);
}
