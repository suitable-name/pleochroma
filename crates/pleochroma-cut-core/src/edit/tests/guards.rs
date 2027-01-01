//! Edits that refuse a value the design cannot hold, and the facet positions a replaced tier
//! leaves behind.

use super::fixtures::{fresh_design, groove, tier};
use crate::{
    design::{SurfaceFinish, SurfaceGrade, TierFrosting, TierSurface, TierTarget},
    edit::{Edit, EditError, EditRefusal, History},
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// A preform with a size that is not a finite number above zero is refused.
#[test]
fn a_preform_with_an_unusable_size_is_refused_and_leaves_the_design_alone() {
    let mut design = fresh_design();
    let before = design.clone();
    for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
        let mut preform = design.preform.clone();
        preform.half_width = bad;
        let result = History::new().apply(&mut design, Edit::SetPreform { preform });
        assert_eq!(result, Err(EditError::whole_design(0)), "half width {bad}");
        assert_eq!(design, before);
    }
}

/// `Edit::SetTierTarget` refuses a target value that is not a finite number above zero.
#[test]
fn a_tier_target_that_cannot_be_aimed_at_is_refused() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("A", 40.0, MeetConstraint::MeetExisting, &[0.0]));
    design.ensure_tier_ids();
    let before = design.clone();
    for bad in [f64::NAN, 0.0, -0.5, f64::INFINITY] {
        let result = History::new().apply(
            &mut design,
            Edit::SetTierTarget {
                index: 0,
                target: Some(TierTarget::DepthMm(bad)),
            },
        );
        assert_eq!(
            result,
            Err(EditError::at(0, 1).because(EditRefusal::InvalidValue)),
            "target {bad}"
        );
        assert_eq!(design, before);
    }
    History::new()
        .apply(
            &mut design,
            Edit::SetTierTarget {
                index: 0,
                target: Some(TierTarget::DepthMm(1.5)),
            },
        )
        .expect("a positive finite target applies");
}

/// Every refusal carries its cause, and each cause reads differently.
#[test]
fn a_refusal_says_its_cause() {
    let mut design = fresh_design();
    let range = design.apply_edit(Edit::RemoveTier { index: 9 });
    assert_eq!(range, Err(EditError::at(9, 0)));
    assert_eq!(range.unwrap_err().reason, EditRefusal::OutOfRange);
    let value = design.apply_edit(Edit::SetPreformYOffset { y_offset: f64::NAN });
    assert_eq!(value.unwrap_err().reason, EditRefusal::WholeDesign);
    // Each cause reads differently, and only the position error keeps the old sentence.
    let texts: Vec<String> = [
        EditRefusal::OutOfRange,
        EditRefusal::InvalidValue,
        EditRefusal::NameClash,
        EditRefusal::ConcaveTier,
        EditRefusal::InconsistentSchedule,
        EditRefusal::WholeDesign,
        EditRefusal::InvalidGear,
        EditRefusal::RemapMismatch,
        EditRefusal::ConcaveOutOfRange,
        EditRefusal::PositionNotInTier,
        EditRefusal::FollowsRelation,
        EditRefusal::RelationUnsatisfied,
    ]
    .into_iter()
    .map(|reason| EditError::at(2, 3).because(reason).to_string())
    .collect();
    assert_eq!(
        texts[0],
        "tier index 2 out of range (the design has 3 tier(s))"
    );
    assert_eq!(
        EditError::at(5, 3)
            .because(EditRefusal::InconsistentSchedule)
            .to_string(),
        "the replacement design does not hold together (refused at position 5)"
    );
    for (i, text) in texts.iter().enumerate() {
        assert!(texts[..i].iter().all(|earlier| earlier != text), "{text}");
    }
}

/// The two relation causes say the sentence they were given, and a plain one of their own
/// when they were given none.
#[test]
fn relation_refusals_say_their_detail_or_a_sentence_of_their_own() {
    let sentence = "This angle follows a relation (P2 = P1 - 2). Edit the relation or remove it.";
    for reason in [
        EditRefusal::FollowsRelation,
        EditRefusal::RelationUnsatisfied,
    ] {
        let with = EditError::at(1, 4).because(reason).with_detail(sentence);
        assert_eq!(with.to_string(), sentence);
        let without = EditError::at(1, 4).because(reason).to_string();
        assert!(!without.contains("out of range"), "{without}");
        assert_ne!(without, "");
    }
    assert_eq!(
        EditError::at(1, 4)
            .because(EditRefusal::FollowsRelation)
            .to_string(),
        "the angle of tier 1 follows a relation, so the edit cannot set it"
    );
    assert_eq!(
        EditError::at(0, 4)
            .because(EditRefusal::RelationUnsatisfied)
            .to_string(),
        "the relations between the tiers cannot be satisfied after this edit"
    );
}

/// A concave position past the concave list says so in concave numbers, a concave tier that
/// breaks a rule carries the rule, and a schedule without a gear names the gear.
#[test]
fn concave_and_gear_refusals_name_their_own_cause() {
    let mut design = fresh_design();
    let range = design
        .apply_edit(Edit::RemoveConcaveTier { index: 3 })
        .unwrap_err();
    assert_eq!(range, EditError::concave_at(3, 0));
    assert_eq!(range.reason, EditRefusal::ConcaveOutOfRange);
    assert_eq!(
        range.to_string(),
        "concave tier index 3 out of range (the design has 0 concave tier(s))"
    );

    let mut broken = groove(&[0.0, 24.0]);
    broken.diameter_ratio = f64::NAN;
    let invalid = design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: broken,
        })
        .unwrap_err();
    assert_eq!(invalid.reason, EditRefusal::ConcaveTier);
    let detail = invalid.detail.as_deref().expect("the broken rule is named");
    assert!(
        invalid.to_string().ends_with(detail),
        "the sentence ends with the rule: {invalid}"
    );

    let gearless = design
        .apply_edit(Edit::SetSchedule {
            gear_teeth: 0,
            symmetry_order: 4,
            mirror: false,
        })
        .unwrap_err();
    assert_eq!(gearless.reason, EditRefusal::InvalidGear);
}

/// A replaced tier drops the frosting and surface facet positions its new indices no
/// longer name (the gear position is the position 0), and undo restores them.
#[test]
fn replacing_a_tier_drops_the_facets_its_new_indices_no_longer_name() {
    let mut design = fresh_design();
    design.tiers.push(tier(
        "A",
        40.0,
        MeetConstraint::MeetExisting,
        &[0.0, 24.0, 48.0, 72.0],
    ));
    design.ensure_tier_ids();
    let mut history = History::new();
    let ground = SurfaceFinish::of_grade(SurfaceGrade::GroundFine);
    history
        .apply(
            &mut design,
            Edit::SetTierFrosting {
                index: 0,
                frosting: Some(TierFrosting::Facets(vec![0.0, 24.0, 96.0])),
            },
        )
        .expect("frosting applies");
    history
        .apply(
            &mut design,
            Edit::SetTierSurface {
                index: 0,
                surface: Some(TierSurface {
                    finish: SurfaceFinish::default(),
                    facets: vec![(24.0, ground), (48.0, ground)],
                }),
            },
        )
        .expect("surface applies");
    let before = design.clone();

    let mut replaced = design.tiers[0].clone();
    replaced.indices = vec![0.0, 48.0];
    history
        .apply(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: replaced,
            },
        )
        .expect("modify applies");
    // 24 is no longer a facet; 96 is the wheel's own position 0, which still is.
    assert_eq!(
        design.tier_frosting(0),
        Some(&TierFrosting::Facets(vec![0.0, 96.0]))
    );
    let surface = design.tier_surface(0).expect("the finish at 48 stays");
    assert_eq!(
        surface.facets.iter().map(|f| f.0).collect::<Vec<_>>(),
        vec![48.0]
    );

    assert!(history.undo(&mut design).expect("undo applies"));
    assert_eq!(design, before);
}
