//! One unnamed or old-style tier reads the same way in every editor message.

use super::*;
use crate::{
    EditorSession,
    adoption::{AdoptionBaseline, kept_pinned, refusal},
    session::{ClearedRelation, nudge_stop_message},
    test_support::{imported, named, tier, tier_with_indices},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, EditRefusal, PreformSpec};
use std::time::Duration;

fn blank_crown_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    let blank = tier("", 40.0, MeetConstraint::ScaleReference(0.6));
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: blank,
        })
        .unwrap();
    session
}

fn copy_remove_and_detach_messages() {
    let mut session = blank_crown_session();
    let copy = session.duplicate_tier(0).unwrap().unwrap();
    assert_eq!(copy.source_label, "C1");
    assert_eq!(copy.duplicate_label, "C2");
    session.undo().unwrap().unwrap();
    assert_eq!(session.remove_tier(0).unwrap().name, "C1");
    session.undo().unwrap().unwrap();
    let detach = session.toggle_detach(0).unwrap().unwrap();
    assert_eq!(detach.label, "tier 1 (C1)");
}

fn named_dependant_refusal_message() {
    let mut session = EditorSession::fresh();
    // The first tier's old-style name is what the meet below points at; the table shows it
    // by its code, and the nameless dependant by its row and code.
    let source = tier("1", -40.0, MeetConstraint::ScaleReference(0.6));
    let dependant = tier("", -42.0, named(&["1"]));
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: source,
        })
        .unwrap();
    session
        .apply(Edit::AddTier {
            index: 1,
            tier: dependant,
        })
        .unwrap();
    assert_eq!(
        session.remove_tier(0).unwrap_err().to_string(),
        "Cannot remove P1: still named as a meet target by tier 2 (P2). Change those tiers \
         first, or confirm the removal to clear the references."
    );
}

fn imported_tier(name: &str, angle_deg: f64, mast: f64) -> ConstraintTier {
    imported(
        tier_with_indices(
            name,
            angle_deg,
            &[0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(mast),
        ),
        MeetConstraint::MeetExisting,
    )
}

fn adoption_design(tiers: Vec<ConstraintTier>) -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers = tiers;
    design
}

fn adoption_messages() {
    // A nameless tier adopts a stated depth of 0.9 from its pinned 1.0.
    let mut stated = imported_tier("", -43.0, 1.0);
    stated.imported_meet = Some(MeetConstraint::ScaleReference(0.9));
    let mut design = adoption_design(vec![stated]);
    let baseline = AdoptionBaseline::capture(&design, None);
    design.tiers[0].constraint = MeetConstraint::ScaleReference(0.9);
    let report = baseline
        .report(&design, &[])
        .expect("the adopted tier is compared");
    assert_eq!(report.shifts[0].label, "tier 1 (P1)");
    assert_eq!(
        report.sentence(),
        "tier 1 (P1)'s meet lands 0.1000 in mast units deeper than its pinned depth."
    );

    // The refusal that keeps the nameless girdle tier's depth names it the same way.
    let design = adoption_design(vec![
        imported_tier("P1", -43.0, 1.0),
        imported_tier("", 90.0, 1.0),
    ]);
    let both = refusal(&design, &kept_pinned(&design, None)).expect("both blocks keep a depth");
    assert_eq!(both.reason, EditRefusal::LastFixedDepth);
    assert_eq!(
        both.to_string(),
        "Nothing is adopted: P1 and tier 2 (G1) are the only fixed depths of their blocks, and \
         every block needs one."
    );
}

fn nudge_message() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("", 90.0, MeetConstraint::ScaleReference(0.95)),
        })
        .unwrap();
    session
        .apply(Edit::AddTier {
            index: 1,
            tier: tier("P1", -40.0, MeetConstraint::ScaleReference(0.5)),
        })
        .unwrap();
    let outcome = session
        .nudge_angles(&[0], 1.0, Duration::ZERO)
        .unwrap()
        .unwrap();
    assert_eq!(outcome.stops.len(), 1);
    assert_eq!(outcome.stops[0].label, "tier 1 (G1)");
    assert_eq!(
        nudge_stop_message(&outcome).unwrap(),
        "tier 1 (G1) stopped at 90° -- a facet angle is at most 90°."
    );
}

fn named_driver_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("C1", 40.0, MeetConstraint::ScaleReference(0.6)),
        })
        .unwrap();
    session
        .apply(Edit::AddTier {
            index: 1,
            tier: tier("", 38.0, MeetConstraint::ScaleReference(0.7)),
        })
        .unwrap();
    session
}

fn relation_messages() {
    let mut session = named_driver_session();
    session.set_tier_relation(1, "C1 - 2").unwrap();
    let follows = "This angle follows a relation (tier 2 (C2) = C1 - 2). Edit the relation or \
                   remove it.";
    let refusal = session.set_tier_angle(1, 30.0, Duration::ZERO).unwrap_err();
    assert_eq!(refusal.reason, EditRefusal::FollowsRelation);
    assert_eq!(refusal.to_string(), follows);
    let typed = session
        .try_apply(Edit::ModifyTier {
            index: 1,
            tier: tier("", 30.0, MeetConstraint::ScaleReference(0.7)),
        })
        .unwrap_err();
    assert_eq!(typed.to_string(), follows);

    let mut moved = named_driver_session();
    moved.set_tier_relation(1, "C1 + 46").unwrap();
    let typed = moved
        .try_apply(Edit::RetargetAngles {
            changes: vec![(0, 40.0, 45.0)],
        })
        .unwrap_err();
    assert_eq!(
        typed.to_string(),
        "tier 2 (C2) would come out at 91.00°. A relation must give an angle greater than 0° and \
         less than 90°, outside the girdle tolerance."
    );

    let mut freed = named_driver_session();
    freed.set_tier_relation(1, "C1 - 2").unwrap();
    freed.remove_tier(0).unwrap();
    let notice = freed.take_relation_notice().expect("a notice");
    assert_eq!(
        notice.cleared,
        vec![ClearedRelation {
            tier: "tier 2 (C2)".into(),
            relation: "C1 - 2".into(),
        }]
    );
    assert_eq!(
        notice.to_string(),
        "tier 2 (C2) (was tier 2 (C2) = C1 - 2) no longer follows a relation because a tier it \
         read was removed. It keeps its current angle."
    );

    let mut girdle = EditorSession::fresh();
    girdle
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("C1", 40.0, MeetConstraint::ScaleReference(0.6)),
        })
        .unwrap();
    girdle
        .apply(Edit::AddTier {
            index: 1,
            tier: tier("", 90.0, MeetConstraint::ScaleReference(0.95)),
        })
        .unwrap();
    assert_eq!(
        girdle.set_tier_relation(1, "C1").unwrap_err().to_string(),
        "tier 2 (G1) is a girdle facet (90°), so its angle cannot follow a relation."
    );
}

fn blank_concave_copy() {
    let design = Design::concave_fixture();
    let mut session = EditorSession::with_history(design, pleochroma_cut_core::History::default());
    session.design.concave_tiers[0].name.clear();
    let copy = session.duplicate_concave_tier(0).unwrap().unwrap();
    assert_eq!(copy.source_label, "P3");
    assert_eq!(copy.duplicate_label, "");
    assert_eq!(session.design.concave_tiers[copy.new_index].name, "");
}

fn compound_names_and_code_collisions() {
    let mut session = EditorSession::fresh();
    let specs = [
        ("", -40.0, MeetConstraint::ScaleReference(0.5)),
        ("Rim/Main", -41.0, MeetConstraint::ScaleReference(0.5)),
        ("P1", -42.0, MeetConstraint::ScaleReference(0.5)),
    ];
    for (index, (name, angle, constraint)) in specs.into_iter().enumerate() {
        let tier = tier_with_indices(name, angle, &[0.0, 24.0], constraint);
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    let design = session.design.clone();
    // The blank first row shows `P1`; the last row's real name is `P1` as well, so both
    // read `P1`, while their message labels keep the first row's position.
    assert_eq!(shown_tier_names(&design), ["P1", "Rim/Main", "P1"]);
    assert_eq!(message_tier_label(&design, 0), "tier 1 (P1)");
    assert_eq!(message_tier_label(&design, 1), "Rim/Main");
    assert_eq!(message_tier_label(&design, 2), "P1");
    let copy = session.duplicate_tier(1).unwrap().unwrap();
    assert_eq!(copy.source_label, "Rim/Main");
    assert_eq!(copy.duplicate_label, "Rim (2)/Main (2)");
}

fn bulk_display_computes_labels_once() {
    let design = five_pavilion_tiers();
    let n_d = design.effective_refractive_index();
    let (names, computed) = probe::count_computations(|| shown_tier_names(&design));
    assert_eq!(names, ["P1", "P2", " Crown Main ", "P4", "P1"]);
    assert_eq!(computed, 1);
    let (rows, computed) =
        probe::count_computations(|| crate::view_model::rows::tier_items_stale(&design, n_d));
    assert_eq!(rows.len(), 5);
    assert_eq!(computed, 1);
    let (retarget, computed) =
        probe::count_computations(|| crate::retarget::plan::tier_display_names(&design));
    assert_eq!(retarget, names);
    assert_eq!(computed, 1);
}

#[test]
fn an_unnamed_tier_is_named_the_same_way_in_every_message() {
    copy_remove_and_detach_messages();
    named_dependant_refusal_message();
    adoption_messages();
    nudge_message();
    relation_messages();
    blank_concave_copy();
    compound_names_and_code_collisions();
    bulk_display_computes_labels_once();
}
