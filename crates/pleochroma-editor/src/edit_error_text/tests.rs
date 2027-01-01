//! Editor wording for edit refusals counts tiers from one and names existing tiers.

use super::*;
use crate::{
    EditorSession,
    manipulate::dependents::MeetPlanError,
    session::{MirrorTierError, RemoveTierError, SessionEditError},
    test_support::{tier, tier_with_indices},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design, Edit, EditError, EditRefusal, History, PreformSpec, ScheduleState,
    optimize::MaterializeError,
};

fn named_design() -> Design {
    let mut session = EditorSession::fresh();
    for (index, (name, angle, mast)) in [
        ("Crown Main", 40.0, 0.6),
        ("Pavilion Main", -41.0, 0.5),
        ("Girdle", 90.0, 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        let tier = tier_with_indices(
            name,
            angle,
            &[0.0, 12.0],
            MeetConstraint::ScaleReference(mast),
        );
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    session.design
}

fn missing_positions_count_from_one() {
    let mut design = named_design();
    let before = design.clone();
    let error = design
        .apply_edit(Edit::RemoveTier { index: 3 })
        .unwrap_err();
    assert_eq!(error, EditError::at(3, 3));
    assert_eq!(error.index, 3);
    assert_eq!(
        error.to_string(),
        "tier index 3 out of range (the design has 3 tier(s))"
    );
    assert_eq!(
        edit_error_text(&design, &error),
        "Tier 4 is out of range: the design has 3 tiers."
    );
    assert_eq!(design, before, "a refused edit changes nothing");

    let error = design
        .apply_edit(Edit::RemoveTier { index: usize::MAX })
        .unwrap_err();
    assert_eq!(error.index, usize::MAX);
    assert_eq!(
        edit_error_text(&design, &error),
        format!(
            "Tier {} is out of range: the design has 3 tiers.",
            usize::MAX
        )
    );
    assert_eq!(
        edit_error_text_without_design(&error),
        format!(
            "Tier {} is out of range: the design has 3 tiers.",
            usize::MAX
        )
    );

    let mut single = EditorSession::fresh();
    single
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("Solo", 40.0, MeetConstraint::ScaleReference(0.6)),
        })
        .unwrap();
    let mut one = single.design.clone();
    let error = one.apply_edit(Edit::RemoveTier { index: 1 }).unwrap_err();
    assert_eq!(error.index, 1);
    assert_eq!(
        edit_error_text(&single.design, &error),
        "Tier 2 is out of range: the design has 1 tier."
    );
}

fn name_clashes_name_the_existing_tier() {
    let mut design = Design::concave_fixture();
    design.tiers[0].name = "Crown Base".into();
    let mut renamed = design.tiers[0].clone();
    renamed.name = "Groove".into();
    let error = design
        .apply_edit(Edit::ModifyTier {
            index: 0,
            tier: renamed,
        })
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::NameClash);
    assert_eq!(error.index, 0, "the typed error keeps its zero-based index");
    assert_eq!(error.tier_count, design.tiers.len());
    assert_eq!(
        edit_error_text(&design, &error),
        "The name of tier 1 (Crown Base) clashes with a tier of the other kind."
    );

    let mut concave_design = Design::concave_fixture();
    concave_design.tiers[1].name = "Flat Wing".into();
    let mut candidate = concave_design.concave_tiers[0].clone();
    candidate.name = "Flat Wing".into();
    let error = concave_design
        .apply_edit(Edit::ModifyConcaveTier {
            index: 0,
            tier: candidate,
        })
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::NameClash);
    assert_eq!(error.index, 0);
    assert_eq!(error.tier_count, concave_design.concave_tiers.len());
    assert_eq!(
        edit_error_text(&concave_design, &error),
        "The name of tier 1 (Groove) clashes with a tier of the other kind."
    );
}

fn value_position_and_concave_refusals() {
    let mut design = named_design();
    let mut bad = design.tiers[1].clone();
    bad.angle_deg = f64::NAN;
    let error = design
        .apply_edit(Edit::ModifyTier {
            index: 1,
            tier: bad,
        })
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::InvalidValue);
    assert_eq!(error.index, 1);
    assert_eq!(
        edit_error_text(&design, &error),
        "The value given for tier 2 (Pavilion Main) cannot be used."
    );

    let error = design.remove_orbit_member(1, 99.0).unwrap_err();
    assert_eq!(error.reason, EditRefusal::PositionNotInTier);
    assert_eq!(error.index, 1);
    assert_eq!(
        edit_error_text(&design, &error),
        "Tier 2 (Pavilion Main) has no facet at that index-wheel position."
    );

    let mut concave = Design::concave_fixture();
    let mut doubled = concave.concave_tiers[0].clone();
    doubled.indices = vec![0.0, 0.0];
    let error = concave
        .apply_edit(Edit::ModifyConcaveTier {
            index: 0,
            tier: doubled,
        })
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::ConcaveTier);
    assert_eq!(error.index, 0);
    assert_eq!(
        edit_error_text(&concave, &error),
        "Concave tier 1 (Groove) would not be valid: two of its positions are the same tooth \
         (the design has 2 concave tiers)."
    );
    let bare = EditError::at(1, 2).because(EditRefusal::ConcaveTier);
    assert_eq!(
        edit_error_text(&concave, &bare),
        "Concave tier 2 (Dimple) would not be valid (the design has 2 concave tiers)."
    );

    let error = concave
        .apply_edit(Edit::RemoveConcaveTier { index: 5 })
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::ConcaveOutOfRange);
    assert_eq!(error.index, 5);
    assert_eq!(
        edit_error_text(&concave, &error),
        "Concave tier 6 is out of range: the design has 2 concave tiers."
    );

    let mut one = Design::concave_fixture();
    one.concave_tiers.pop();
    one.concave_tier_ids.pop();
    let error = one
        .apply_edit(Edit::RemoveConcaveTier { index: 1 })
        .unwrap_err();
    assert_eq!(error, EditError::concave_at(1, 1));
    assert_eq!(
        edit_error_text(&one, &error),
        "Concave tier 2 is out of range: the design has 1 concave tier."
    );
}

fn relation_whole_and_non_positional_texts() {
    let design = named_design();
    let follows = "This angle follows a relation (Crown Main = Crown Main - 2). Edit the relation or \
         remove it.";
    let error = EditError::at(1, 3)
        .because(EditRefusal::FollowsRelation)
        .with_detail(follows);
    assert_eq!(edit_error_text(&design, &error), follows);
    assert_eq!(edit_error_text_without_design(&error), follows);
    let bare = EditError::at(1, 3).because(EditRefusal::FollowsRelation);
    assert_eq!(
        edit_error_text(&design, &bare),
        "Tier 2 (Pavilion Main) follows a relation, so its angle cannot be set directly."
    );

    let unsatisfied = EditError::whole_design(3).because(EditRefusal::RelationUnsatisfied);
    assert_eq!(
        edit_error_text(&design, &unsatisfied),
        "The relations between the tiers cannot be satisfied after this edit."
    );
    let with_detail = unsatisfied.with_detail("Crown Main would come out at 91.00°.");
    assert_eq!(
        edit_error_text(&design, &with_detail),
        "Crown Main would come out at 91.00°."
    );

    let pinned = EditError::at(0, 3).because(EditRefusal::LastFixedDepth);
    assert_eq!(
        edit_error_text(&design, &pinned),
        "Tier 1 (Crown Main) is the only fixed depth of its block, so it stays pinned."
    );
    let advertised = pinned.with_detail("Nothing is adopted: Crown Main stays pinned.");
    assert_eq!(
        edit_error_text(&design, &advertised),
        "Nothing is adopted: Crown Main stays pinned."
    );

    let mut gear_design = design.clone();
    let gear_error = gear_design
        .apply_edit(Edit::SetSchedule {
            gear_teeth: 0,
            symmetry_order: 4,
            mirror: false,
        })
        .unwrap_err();
    assert_eq!(gear_error.reason, EditRefusal::InvalidGear);
    assert_eq!(
        edit_error_text(&design, &gear_error),
        gear_error.to_string()
    );
    let remap = EditError::whole_design(3).because(EditRefusal::RemapMismatch);
    assert_eq!(edit_error_text(&design, &remap), remap.to_string());
    let whole = EditError::whole_design(3);
    assert_eq!(edit_error_text(&design, &whole), whole.to_string());

    let mut shape_design = design.clone();
    let shape_error = shape_design
        .apply_edit(Edit::SetPreform {
            preform: PreformSpec::block(f64::NAN, 1.0, 2.0),
        })
        .unwrap_err();
    assert_eq!(shape_error.reason, EditRefusal::WholeDesign);
    assert_eq!(
        edit_error_text(&design, &shape_error),
        shape_error.to_string()
    );

    let mut state = ScheduleState::of(&design);
    state.tier_notes.insert(5, "stray".into());
    let mut schedule_design = design.clone();
    let error = schedule_design
        .apply_edit(Edit::ReplaceSchedule(Box::new(state)))
        .unwrap_err();
    assert_eq!(error.reason, EditRefusal::InconsistentSchedule);
    assert_eq!(error.index, 5);
    assert_eq!(
        edit_error_text(&design, &error),
        "The replacement design does not hold together: refused at position 6."
    );
}

fn series_and_nested_typed_refusals() {
    let mut design = Design::concave_fixture();
    design.ensure_tier_ids();
    design.next_tier_id = u64::MAX - 1;
    let mut session = EditorSession::with_history(design, History::new());
    let before = session.design.clone();
    let message = session
        .generate_step_series("Step", "40", "2", 2, "0 12", "")
        .unwrap_err();
    assert_eq!(
        message,
        "Cannot allocate tier identities safely. Check the tier lists and the next tier \
         identity."
    );
    assert_eq!(session.design, before);

    let design = named_design();
    assert_eq!(
        MirrorTierError::from(EditError::at(9, 8)).to_string(),
        "Tier 10 is out of range: the design has 8 tiers."
    );
    assert_eq!(
        MeetPlanError::Edit(EditError::at(2, 4).because(EditRefusal::InvalidValue)).to_string(),
        "The value given for tier 3 cannot be used."
    );
    assert_eq!(
        RemoveTierError::Edit(SessionEditError::Edit(EditError::at(0, 2))).to_string(),
        "Tier 1 is out of range: the design has 2 tiers."
    );
    let mut session = EditorSession::with_history(design.clone(), History::new());
    assert_eq!(
        session.remove_tier(9).unwrap_err().to_string(),
        "Tier 10 is out of range: the design has 3 tiers."
    );
    let materialize = MaterializeError::Edit(EditError::at(7, design.tiers.len()));
    assert_eq!(
        materialize_error_text(&design, &materialize),
        "Tier 8 is out of range: the design has 3 tiers."
    );
    assert_eq!(
        session_edit_error_text(&design, &SessionEditError::Edit(EditError::at(3, 3))),
        "Tier 4 is out of range: the design has 3 tiers."
    );
}

#[test]
fn edit_errors_count_tiers_from_one() {
    missing_positions_count_from_one();
    name_clashes_name_the_existing_tier();
    value_position_and_concave_refusals();
    relation_whole_and_non_positional_texts();
    series_and_nested_typed_refusals();
}
