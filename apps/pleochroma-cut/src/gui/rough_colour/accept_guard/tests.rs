//! The Accept checks: another rough or plan, or a gone or foreign stored plan, stores
//! nothing.

use super::{accept_refusal, check_plan_mesh};
use crate::gui::rough_plan::StoredPlan;

/// Accept goes on only when the planner holds the rough and plan that were fitted; scan B
/// replacing A, the planner gone, or another plan each refuse: a fit stored without the check
/// would keep the retained plan id of A.
#[test]
fn accept_refuses_a_rough_or_plan_other_than_the_fitted_one() {
    let fitted = Some((1, Some(7)));
    assert_eq!(accept_refusal(fitted, Some((1, Some(7)))), None);
    assert!(
        accept_refusal(fitted, Some((2, Some(7)))).is_some(),
        "scan B replaced A"
    );
    assert!(
        accept_refusal(fitted, Some((1, Some(8)))).is_some(),
        "another plan"
    );
    assert!(
        accept_refusal(fitted, Some((1, None))).is_some(),
        "the plan is not shown any more"
    );
    assert!(
        accept_refusal(fitted, None).is_some(),
        "the planner is gone"
    );
    // Nothing fitted yet: the existing "save the plan first" answer is the wizard's.
    assert_eq!(accept_refusal(None, Some((1, None))), None);
    // A plan saved while the window was open (the fit had no plan id) is taken, not refused.
    assert_eq!(accept_refusal(Some((1, None)), Some((1, Some(7)))), None);
}

/// The stored plan read under the library lock must exist and be the plan of the fitted
/// mesh; a plan replaced by another scan's, or deleted, stores nothing.
#[test]
fn the_stored_plan_must_be_the_plan_of_the_fitted_mesh() {
    assert_eq!(check_plan_mesh(StoredPlan::Mesh(5), 5), Ok(()));
    assert!(
        check_plan_mesh(StoredPlan::Mesh(6), 5).is_err(),
        "another scan's plan"
    );
    assert!(
        check_plan_mesh(StoredPlan::NotMesh, 5).is_err(),
        "not an imported mesh"
    );
    assert!(
        check_plan_mesh(StoredPlan::Gone, 5).is_err(),
        "the plan is gone"
    );
}
