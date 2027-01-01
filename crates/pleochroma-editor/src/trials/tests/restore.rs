//! Restoring an editor trial uses the same checked replacement as opening a variant.

use super::{TrialList, draft, rbc, restore_edit};
use crate::EditorSession;
use pleochroma_cut_core::{
    CrystalAxisPlan, History, OrientationRule, OrientationRuleKind, PlanRuleOrigin, RuleStrength,
    design::ConcaveFrame,
    native::{DesignExtras, RiRangeChoice, design_to_string},
};

#[test]
fn restoring_a_trial_restores_its_index_range_and_crystal_axis_plan_in_one_step() {
    let current = rbc();
    let mut saved = current.clone();
    saved.ri_range_choice = RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    };
    saved.crystal_axis_plan = Some(CrystalAxisPlan {
        rule: Some(OrientationRule {
            kind: OrientationRuleKind::InTablePlane,
            tolerance_deg: 20.0,
            strength: RuleStrength::Required,
        }),
        origin: PlanRuleOrigin::Design,
        reason: "keeps the best color".to_owned(),
    });
    let mut list = TrialList::new();
    let number = list.push(draft(&saved, None, 1));
    let trial = list.get(number).expect("trial in list");
    let edit = restore_edit(&current, trial, 1)
        .expect("trial of this design")
        .expect("the settings changed");
    let mut session = EditorSession::with_history(current.clone(), History::new());
    session
        .try_apply_mapped(edit, Some("Restore Trial 1"))
        .expect("restore");
    assert_eq!(session.history_entries().len(), 1);
    assert_eq!(session.design.ri_range_choice, saved.ri_range_choice);
    assert_eq!(session.design.crystal_axis_plan, saved.crystal_axis_plan);
    assert_eq!(
        design_to_string(&session.design, None, &DesignExtras::default()).expect("restored"),
        design_to_string(&saved, None, &DesignExtras::default()).expect("saved")
    );
    assert!(session.undo().expect("undo").is_some());
    assert_eq!(session.design, current);
    assert!(session.redo().expect("redo").is_some());
    assert_eq!(session.design, saved);
}

#[test]
fn restoring_a_trial_preserves_the_concave_frame_refusal() {
    let current = rbc();
    let mut saved = current.clone();
    assert_eq!(current.concave_frame, ConcaveFrame::V1);
    saved.concave_frame = ConcaveFrame::V0;
    let mut list = TrialList::new();
    let number = list.push(draft(&saved, None, 1));
    let trial = list.get(number).expect("trial in list");
    assert_eq!(
        restore_edit(&current, trial, 1),
        Err("The concave frame differs, so nothing was changed.".to_owned())
    );
}

#[test]
fn a_trial_on_a_design_out_of_identities_is_refused_in_the_trials_words() {
    let mut current = rbc();
    current.ensure_tier_ids();
    current.next_tier_id = u64::MAX;
    let mut saved = current.clone();
    let tier = saved.tiers[0].clone();
    saved.tiers.push(tier);
    let mut list = TrialList::new();
    let number = list.push(draft(&saved, None, 1));
    let trial = list.get(number).expect("trial in list");
    assert_eq!(
        restore_edit(&current, trial, 1),
        Err(
            "The design has used up its tier identities, so nothing was changed. Save it, close \
             it and open it again."
                .to_owned()
        )
    );
}
