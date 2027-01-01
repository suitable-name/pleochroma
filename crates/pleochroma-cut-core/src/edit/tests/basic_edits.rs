//! Basic per-field edit/undo round-trips: `AddTier`, `RemoveTier`,
//! `ModifyTier`, `SetConstraint`, `SetPreform`, `SetGirdleDiameterMm`,
//! `SetMaterial`, `SetDesignText`, `SetGearIndexOffset`.

use super::fixtures::{fresh_design, tier};
use crate::{
    edit::{Edit, History},
    material::MaterialSelection,
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

#[test]
fn add_tier_then_undo_round_trips() {
    let mut design = fresh_design();
    let mut history = History::new();
    let before = design.clone();

    history
        .apply(
            &mut design,
            Edit::AddTier {
                index: 0,
                tier: tier("T", 0.0, MeetConstraint::ScaleReference(0.32), &[]),
            },
        )
        .expect("add must apply");
    assert_eq!(design.tiers.len(), 1);
    assert!(history.can_undo());
    assert!(!history.can_redo());

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert!(!history.can_undo());
    assert!(history.can_redo());

    assert!(history.redo(&mut design).unwrap());
    assert_eq!(design.tiers.len(), 1);
    assert!(!history.can_redo());
}

#[test]
fn remove_tier_then_undo_restores_it_at_the_same_position() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("A", 10.0, MeetConstraint::ScaleReference(0.5), &[1.0]));
    design
        .tiers
        .push(tier("B", 20.0, MeetConstraint::MeetExisting, &[2.0]));
    design
        .tiers
        .push(tier("C", 30.0, MeetConstraint::MeetExisting, &[3.0]));
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(&mut design, Edit::RemoveTier { index: 1 })
        .expect("remove must apply");
    assert_eq!(
        design
            .tiers
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "C"]
    );

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert_eq!(
        design
            .tiers
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "B", "C"]
    );
}

#[test]
fn modify_tier_then_undo_restores_the_old_values() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("T", 0.0, MeetConstraint::ScaleReference(0.30), &[]));
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("T", 0.0, MeetConstraint::ScaleReference(0.45), &[]),
            },
        )
        .expect("modify must apply");
    assert_eq!(
        design.tiers[0].constraint,
        MeetConstraint::ScaleReference(0.45)
    );

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert_eq!(
        design.tiers[0].constraint,
        MeetConstraint::ScaleReference(0.30)
    );
}

/// `SetConstraint` changes only the constraint, leaving angle/name/indices
/// alone -- the property that distinguishes it from `ModifyTier`.
#[test]
fn set_constraint_then_undo_touches_only_the_constraint_field() {
    let mut design = fresh_design();
    design.tiers.push(tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.0],
    ));
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::SetConstraint {
                index: 0,
                constraint: MeetConstraint::MeetNamed(vec!["G1".to_string()]),
            },
        )
        .expect("set constraint must apply");
    assert_eq!(
        design.tiers[0].constraint,
        MeetConstraint::MeetNamed(vec!["G1".to_string()])
    );
    assert_eq!(design.tiers[0].angle_deg, -41.0);
    assert_eq!(design.tiers[0].name, "P1");
    assert_eq!(design.tiers[0].indices, vec![0.0, 24.0]);

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
}

#[test]
fn set_preform_then_undo_restores_the_old_preform() {
    let mut design = fresh_design();
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::SetPreform {
                preform: PreformSpec::cylinder(96, 1.2, 1.0, 0.9),
            },
        )
        .expect("set preform must apply");
    assert_ne!(design.preform, before.preform);

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
}

/// `SetGirdleDiameterMm` then undo must restore the previous scale anchor (`None`, for a
/// fresh design) exactly.
#[test]
fn set_girdle_diameter_mm_then_undo_restores_the_old_value() {
    let mut design = fresh_design();
    assert_eq!(design.girdle_diameter_mm, None);
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.2),
            },
        )
        .expect("set girdle width must apply");
    assert_eq!(design.girdle_diameter_mm, Some(8.2));

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert_eq!(design.girdle_diameter_mm, None);
}

/// `SetMaterial` then undo must restore the previous material
/// selection wholesale.
#[test]
fn set_material_then_undo_restores_the_old_selection() {
    let mut design = fresh_design();
    assert_eq!(design.material, MaterialSelection::none());
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::SetMaterial {
                material: Box::new(MaterialSelection {
                    name: Some("Diamond".to_string()),
                    ..MaterialSelection::none()
                }),
            },
        )
        .expect("set material must apply");
    assert_eq!(design.material.name.as_deref(), Some("Diamond"));

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
}

/// Each of the two detail edits applies, names itself and undoes to the old values, and none
/// of the fields feeds `solve_meet_points`, so the masts stay.
#[test]
fn the_two_edits_swap_their_values_and_name_themselves() {
    let fresh = fresh_design();
    assert_eq!(fresh.meta.headers, Vec::<String>::new());
    assert_eq!(fresh.meta.footnotes, Vec::<String>::new());
    assert_eq!(fresh.meta.gear_index_offset, 0.0);
    let masts = |design: &crate::design::Design| -> Vec<u64> {
        let solved = design.solve().expect("the design must solve");
        solved.iter().map(|tier| tier.mast.to_bits()).collect()
    };
    let text = Edit::SetDesignText {
        headers: vec!["My Design".to_string()],
        footnotes: vec!["Cut for a client".to_string()],
    };
    let offset = Edit::SetGearIndexOffset { teeth: 1.5 };
    let mut with_text = fresh.meta.clone();
    with_text.headers = vec!["My Design".to_string()];
    with_text.footnotes = vec!["Cut for a client".to_string()];
    let mut with_offset = fresh.meta.clone();
    with_offset.gear_index_offset = 1.5;

    for (edit, label, applied) in [
        (text, "Change design details", with_text),
        (offset, "Set index offset to 1.5", with_offset),
    ] {
        let mut design = fresh.clone();
        let mut history = History::new();
        assert_eq!(edit.describe(&design), label);
        history
            .apply(&mut design, edit.clone())
            .expect("the edit applies");
        assert_eq!(design.meta, applied, "{edit:?}");
        assert_eq!(masts(&design), masts(&fresh), "{edit:?}");

        assert!(history.undo(&mut design).unwrap());
        assert_eq!(design, fresh);
    }
}

/// `SetRiRangeChoice` then undo and redo moves the choice both ways, and applying it never
/// forces a re-solve: the masts come back untouched.
#[test]
fn set_ri_range_choice_then_undo_and_redo_moves_the_choice_and_keeps_the_masts() {
    use crate::native::RiRangeChoice;

    let mut design = fresh_design();
    assert_eq!(design.ri_range_choice, RiRangeChoice::Off);
    let before = design.clone();
    let before_solved = design.solve().expect("fresh design must solve");
    let mut history = History::new();
    let chosen = RiRangeChoice::Designer {
        low: 1.63,
        high: None,
    };

    let edit = Edit::SetRiRangeChoice { choice: chosen };
    history
        .apply(&mut design, edit.clone())
        .expect("set RI range choice must apply");
    assert_eq!(design.ri_range_choice, chosen);
    assert_ne!(design, before, "the choice is authored content");
    assert_eq!(edit.describe(&design), "Change RI range");
    let resolved = crate::resolve::resolve_after_edit(&design, &before_solved, &edit)
        .expect("a range-only edit resolves");
    assert_eq!(resolved.len(), before_solved.len());
    for (kept, original) in resolved.iter().zip(&before_solved) {
        assert_eq!(kept.mast.to_bits(), original.mast.to_bits());
    }

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert_eq!(design.ri_range_choice, RiRangeChoice::Off);

    assert!(history.redo(&mut design).unwrap());
    assert_eq!(design.ri_range_choice, chosen);
}
