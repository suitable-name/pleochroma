//! Applying a path: one edit, one undo step.

use super::{brilliant, culet_params, path_of};
use crate::{
    EditorSession,
    explore_view::apply::{ApplyError, plan_apply},
    trials::TrialOrigin,
};
use pleochroma_cut_core::{History, explore::WeaknessKind};

fn steeper_crown() -> pleochroma_cut_core::Design {
    let mut design = brilliant();
    design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the brilliant has a Crown Main")
        .angle_deg = 37.0;
    design
}

#[test]
fn a_path_is_one_undoable_edit_with_the_trial_origins() {
    let current = brilliant();
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.design = steeper_crown();
    let plan = plan_apply(&current, &path).expect("the path can be put in place");
    assert_eq!(plan.label, "Apply Design Path \"Culet facets\"");
    assert_eq!(plan.before_origin, TrialOrigin::BeforePaths);
    assert_eq!(plan.applied_origin, TrialOrigin::PathCandidate);
    assert_eq!(plan.before_origin.label(), "Before Design Paths");
    assert_eq!(plan.applied_origin.label(), "Design Path");

    let mut session = EditorSession::with_history(current.clone(), History::new());
    session
        .try_apply_mapped(plan.edit, Some(&plan.label))
        .expect("the session takes the edit");
    assert_eq!(session.design, path.design);
    assert_eq!(session.history_entries().len(), 1, "one step");
    session
        .undo()
        .expect("undo works")
        .expect("a step was undone");
    assert_eq!(session.design, current, "undo is exact");
}

#[test]
fn the_same_design_has_nothing_to_apply() {
    let path = path_of(1, culet_params(), WeaknessKind::Static);
    let error = plan_apply(&brilliant(), &path).expect_err("nothing differs");
    assert_eq!(error, ApplyError::SameDesign);
    assert_eq!(error.message(), "This path is already your design.");
}
