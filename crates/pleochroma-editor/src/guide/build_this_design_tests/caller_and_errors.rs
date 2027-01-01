//! Lessons planned from the caller's side: a design with a tier target is rebuilt from the
//! depths its target resolves to.

use super::{follow_to_the_end, plan_of, rbc, reference_design};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::TierTarget;

#[test]
fn a_target_with_a_tier_target_is_rebuilt_from_its_solved_depths() {
    let mut target = rbc();
    target.ensure_tier_ids();
    let at = target
        .tiers
        .iter()
        .position(|tier| tier.name == "Table")
        .expect("the round brilliant has a table");
    let id = target.tier_id_at(at).expect("the table has an id");
    // The editor authors a target tier as a zero placeholder; the target holds its depth.
    target.tiers[at].constraint = MeetConstraint::ScaleReference(0.0);
    target.girdle_diameter_mm = Some(6.5);
    target
        .tier_targets
        .insert(id, TierTarget::TableWidthMm(3.5));
    let solved = target.solve().expect("the target resolves and solves");
    let table_mast = solved[at].mast;
    assert!(
        table_mast > 0.0,
        "the table target resolved to a real depth"
    );

    let plan = plan_of(&target);
    let original = reference_design(&plan.guide).expect("the lesson holds its original");
    assert_eq!(original.masts.len(), target.tiers.len());
    assert_eq!(
        original.masts[at], table_mast,
        "the lesson plans the table from its solved target depth, not the zero placeholder"
    );
    assert!(
        original.design.tier_targets.is_empty(),
        "the original compares depths, not the target"
    );
    follow_to_the_end(&target);
}
