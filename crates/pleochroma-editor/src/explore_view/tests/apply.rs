//! Applying a path: one edit, one undo step.

use super::{brilliant, culet_params, path_of, steps_path};
use crate::{
    EditorSession,
    explore_view::apply::{ApplyError, apply_label, apply_step_label, plan_apply, plan_apply_step},
    trials::TrialOrigin,
};
use pleochroma_cut_core::{
    History,
    explore::{MoveFamily, MoveParams, WeaknessKind},
};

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
fn a_step_is_applied_up_to_here_under_the_chain_up_to_it() {
    let path = steps_path();
    assert_eq!(
        apply_step_label(&path, 1),
        "Apply Design Path \"Culet facets\""
    );
    assert_eq!(
        apply_step_label(&path, 2),
        "Apply Design Path \"Culet facets, then smaller table\""
    );
    assert_eq!(
        apply_step_label(&path, 3),
        "Apply Design Path \"Culet facets, then smaller table, then deeper pavilion\""
    );
    assert_eq!(apply_step_label(&path, 3), apply_label(&path));

    let current = brilliant();
    let plan = plan_apply_step(&current, &path, 2).expect("step 2 can be put in place");
    assert_eq!(
        plan.label,
        "Apply Design Path \"Culet facets, then smaller table\""
    );
    assert_eq!(plan.before_origin, TrialOrigin::BeforePaths);
    assert_eq!(plan.applied_origin, TrialOrigin::PathCandidate);
    let mut session = EditorSession::with_history(current.clone(), History::new());
    session
        .try_apply_mapped(plan.edit, Some(&plan.label))
        .expect("the session takes the edit");
    assert_eq!(session.design, path.steps[1].design);
    assert_eq!(session.history_entries().len(), 1, "one step");
    session
        .undo()
        .expect("undo works")
        .expect("a step was undone");
    assert_eq!(session.design, current, "undo is exact");
}

#[test]
fn the_label_of_a_step_counts_the_explore_further_prefix() {
    let mut path = steps_path();
    path.chain.insert(0, MoveParams::new(MoveFamily::Crown));
    assert_eq!(
        apply_step_label(&path, 1),
        "Apply Design Path \"Crown angles, then culet facets\""
    );
    assert_eq!(apply_step_label(&path, 3), apply_label(&path));
}

#[test]
fn the_last_step_is_the_plan_of_the_whole_path() {
    let path = steps_path();
    let current = brilliant();
    assert_eq!(
        plan_apply_step(&current, &path, 3),
        plan_apply(&current, &path)
    );
}

#[test]
fn a_step_out_of_range_is_refused_and_the_same_design_has_nothing_to_apply() {
    let path = steps_path();
    let current = brilliant();
    for step in [0, 4, 99] {
        let error = plan_apply_step(&current, &path, step).expect_err("no such step");
        assert_eq!(
            error,
            ApplyError::Refused("This step is not part of the path.".to_owned())
        );
        assert_eq!(error.message(), "This step is not part of the path.");
    }
    // Step 1 leaves the brilliant as it is: nothing to apply.
    assert_eq!(
        plan_apply_step(&current, &path, 1),
        Err(ApplyError::SameDesign)
    );
    // Standing on step 2, step 2 is the same design and step 3 still applies.
    let on_step_two = path.steps[1].design.clone();
    assert_eq!(
        plan_apply_step(&on_step_two, &path, 2),
        Err(ApplyError::SameDesign)
    );
    assert!(plan_apply_step(&on_step_two, &path, 3).is_ok());
}

#[test]
fn the_same_design_has_nothing_to_apply() {
    let path = path_of(1, culet_params(), WeaknessKind::Static);
    let error = plan_apply(&brilliant(), &path).expect_err("nothing differs");
    assert_eq!(error, ApplyError::SameDesign);
    assert_eq!(error.message(), "This path is already your design.");
}
