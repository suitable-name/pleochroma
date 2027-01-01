//! What an opened plan says about its list.

use super::{
    open::{opened_list, prepare_open, saved_summary},
    tests_replace::{library_with_designs, save_fresh},
};
use crate::gui::{
    rough_colour::{store::PoseChoices, test_store::save_wizard_poses},
    rough_plan::axis::PoseSignature,
};
use pleochroma_cut_core::rough_plan::orientation::PlanSettingsOverrides;

#[test]
fn the_summary_of_a_saved_plan_counts_its_layouts() {
    assert_eq!(saved_summary(1), "1 saved layout");
    assert_eq!(saved_summary(4), "4 saved layouts");

    let db = library_with_designs();
    let id = save_fresh(&db, "Plan");
    let list = opened_list(1, prepare_open(&db, id).expect("opens"));
    assert_eq!(list.plan.summary, "1 saved layout");
}

#[test]
fn an_opened_plan_brings_the_wizards_poses_with_its_list() {
    let db = library_with_designs();
    let turned = save_fresh(&db, "Turned");
    save_wizard_poses(&db.lock().expect("lock"), turned, 0, &[1, 0, 0]);
    let plain = save_fresh(&db, "Plain");

    let list = opened_list(1, prepare_open(&db, turned).expect("opens"));
    assert_eq!(list.plan.color.poses(), &PoseChoices::from([((0, 0), 1)]));
    assert!(list.plan.color.inputs().is_none());
    assert!(!list.plan.color.is_reading());
    assert!(
        list.plan.basis.poses
            == PoseSignature::of(&PlanSettingsOverrides::default(), list.plan.color.poses())
    );

    let list = opened_list(2, prepare_open(&db, plain).expect("opens"));
    assert!(list.plan.color.poses().is_empty());
}
