//! The restore path of undo and redo, and the gaps in what a new edit is checked for.
//!
//! An inverse puts back a state the design held, so it is not refused for a rule that state never
//! had to pass, and it writes a value as stored rather than in its canonical form.

use super::fixtures::{fresh_design, groove, three_tier_design, tier};
use crate::{
    design::{StoneRenderEffects, TierFrosting, TierId, TierTarget},
    edit::{Edit, EditRefusal, History, RemapRounding, ScheduleState},
};
use pleochroma::geometry::meet_solver::MeetConstraint;

fn usable_schedule() -> Edit {
    Edit::SetSchedule {
        gear_teeth: 96,
        symmetry_order: 4,
        mirror: false,
    }
}

/// A design made before the gear was bounded has no gear: the inverse of the first schedule it
/// is given names that zero gear, which a new edit would be refused.
#[test]
fn undoing_a_schedule_change_over_a_zero_gear_applies() {
    let mut design = three_tier_design();
    design.meta.gear_teeth = 0;
    design.meta.symmetry_order = 0;
    let before = design.clone();
    let mut history = History::new();
    history
        .apply(&mut design, usable_schedule())
        .expect("a usable schedule applies");

    assert!(history.undo(&mut design).expect("the undo is not refused"));
    assert_eq!((design.meta.gear_teeth, design.meta.symmetry_order), (0, 0));
    assert_eq!(design, before);
    assert!(history.redo(&mut design).expect("the redo applies"));
    assert_eq!(design.meta.gear_teeth, 96);
}

/// The same for a whole replacement: the state it replaced had no gear.
#[test]
fn undoing_a_replacement_over_a_zero_gear_applies() {
    let mut design = three_tier_design();
    design.meta.gear_teeth = 0;
    design.meta.symmetry_order = 0;
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    state.meta.gear_teeth = 96;
    state.meta.symmetry_order = 4;
    let mut history = History::new();
    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state)))
        .expect("a usable state applies");

    assert!(history.undo(&mut design).expect("the undo is not refused"));
    assert_eq!(design, before);
}

/// A design that lists an id no tier holds can have a replacement undone, and the undo gives the
/// id list back as it was.
#[test]
fn undoing_a_replacement_over_an_id_list_longer_than_the_tiers_applies() {
    let mut design = three_tier_design();
    design.tier_ids.push(TierId(77));
    let ids_before = design.tier_ids.clone();
    let before = design.clone();
    let mut state = ScheduleState::of(&design);
    state.tier_ids.pop();
    state.tiers[0].angle_deg = -42.0;
    let mut history = History::new();
    history
        .apply(&mut design, Edit::ReplaceSchedule(Box::new(state)))
        .expect("a state of consistent ids applies");
    assert_eq!(design.tier_ids.len(), 3);

    assert!(history.undo(&mut design).expect("the undo is not refused"));
    assert_eq!(design, before);
    assert_eq!(design.tier_ids, ids_before);
}

/// The undo restores the frosting that was stored, not its canonical form.
#[test]
fn undo_gives_back_a_frosting_that_was_not_in_canonical_form() {
    let mut design = three_tier_design();
    let id = design.tier_ids[0];
    let stored = TierFrosting::Facets(vec![24.0, 0.0]);
    design.tier_frosting.insert(id, stored.clone());
    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::SetTierFrosting {
                index: 0,
                frosting: Some(TierFrosting::Tier),
            },
        )
        .expect("frosting applies");
    assert_eq!(design.tier_frosting.get(&id), Some(&TierFrosting::Tier));

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design.tier_frosting.get(&id),
        Some(&stored),
        "facet positions come back in the order they were stored"
    );
}

/// The same for the render effects, which a new edit sanitises on the way in.
#[test]
fn undo_gives_back_render_effects_that_were_not_sanitised() {
    let mut design = three_tier_design();
    let stored = StoneRenderEffects {
        c_axis_azimuth_deg: 400.0,
        ..StoneRenderEffects::default()
    };
    design.render_effects = stored;
    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::SetRenderEffects {
                effects: StoneRenderEffects::default(),
            },
        )
        .expect("effects apply");
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design.render_effects.c_axis_azimuth_deg.to_bits(),
        400.0_f64.to_bits(),
        "the azimuth is not wrapped onto a turn"
    );
}

/// A new edit is still refused for these rules: only an inverse is exempt.
#[test]
fn a_new_edit_is_still_held_to_the_rules_an_inverse_skips() {
    let mut design = three_tier_design();
    let before = design.clone();
    let zero_gear = Edit::SetSchedule {
        gear_teeth: 0,
        symmetry_order: 0,
        mirror: false,
    };
    let refused = design
        .apply_edit(zero_gear)
        .expect_err("no gear is refused");
    assert_eq!(refused.reason, EditRefusal::InvalidGear);
    assert_eq!(design, before);
}

/// `Batch[RemapIndices, Batch[SetSchedule]]` that grows the gear has an inverse that applies:
/// a nested batch is opened up, so the concave check runs once on the final state instead of on
/// the inner batch while the indices are still the grown ones.
#[test]
fn the_inverse_of_a_nested_batch_that_grows_the_gear_applies() {
    let mut design = three_tier_design();
    design.meta.gear_teeth = 48;
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(&[0.0, 44.0]),
        })
        .expect("44 fits a gear of 48 teeth");
    let before = design.clone();
    let grow = Edit::Batch(vec![
        Edit::RemapIndices {
            from_gear: 48,
            to_gear: 96,
            rounding: RemapRounding::Nearest,
        },
        Edit::Batch(vec![usable_schedule()]),
    ]);

    let inverse = design.apply_edit(grow).expect("the batch applies");
    assert_eq!(design.meta.gear_teeth, 96);
    assert_eq!(design.concave_tiers[0].indices, vec![0.0, 88.0]);
    assert!(
        matches!(&inverse, Edit::Batch(steps) if steps.iter().all(|step| !matches!(step, Edit::Batch(_)))),
        "the inverse is one flat batch, got {inverse:?}"
    );
    design
        .apply_edit(inverse)
        .expect("the inverse applies as a new edit too");
    assert_eq!(design, before);
}

/// A tier pushed onto the list without an id gets one when an id-keyed edit names it, as it does
/// for the other four id-keyed edits; a position past the last tier is refused and heals nothing.
#[test]
fn a_target_heals_the_missing_ids_after_the_bounds_check() {
    let mut design = fresh_design();
    for name in ["P1", "P2"] {
        design.tiers.push(tier(
            name,
            -41.0,
            MeetConstraint::ScaleReference(0.5),
            &[0.0],
        ));
    }
    let refused = design
        .apply_edit(Edit::SetTierTarget {
            index: 5,
            target: Some(TierTarget::DepthMm(1.0)),
        })
        .expect_err("there is no tier 5");
    assert_eq!(refused.reason, EditRefusal::OutOfRange);
    assert!(design.tier_ids.is_empty(), "a refused edit heals nothing");

    design
        .apply_edit(Edit::SetTierTarget {
            index: 1,
            target: Some(TierTarget::DepthMm(1.0)),
        })
        .expect("the ids are healed first");
    assert_eq!(design.tier_ids.len(), 2);
    assert_eq!(design.tier_target(1), Some(TierTarget::DepthMm(1.0)));
}

/// A remap onto a wheel of no teeth, or from a gear the design does not have, is refused even
/// when no concave tier is there to object, and says why.
#[test]
fn a_remap_is_refused_for_its_gears_and_the_design_stays() {
    let mut design = three_tier_design();
    let before = design.clone();
    let remap = |from_gear, to_gear| Edit::RemapIndices {
        from_gear,
        to_gear,
        rounding: RemapRounding::Nearest,
    };
    let to_nothing = design.apply_edit(remap(96, 0)).expect_err("no wheel");
    assert_eq!(to_nothing.reason, EditRefusal::InvalidGear);
    let from_elsewhere = design.apply_edit(remap(48, 96)).expect_err("not the gear");
    assert_eq!(from_elsewhere.reason, EditRefusal::RemapMismatch);
    assert_eq!(design, before);
    // A reversed wheel names the same gear.
    design
        .apply_edit(remap(-96, 48))
        .expect("the sign of the gear does not matter");
}
