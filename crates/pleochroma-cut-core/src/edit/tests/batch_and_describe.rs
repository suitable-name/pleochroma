//! `Edit::Batch`: applying/undoing every sub-edit as one step, rejecting a
//! partially-invalid batch without mutating the design, and `describe`'s
//! cutter-facing sentences across representative variants.

use super::fixtures::{fresh_design, tier};
use crate::{
    edit::{Edit, EditError, History, RemapRounding},
    material::MaterialSelection,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

#[test]
fn batch_applies_every_sub_edit_and_undoes_them_all_in_one_step() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let before = design.clone();
    let mut history = History::new();

    history
        .apply(
            &mut design,
            Edit::Batch(vec![
                Edit::RetargetAngles {
                    changes: vec![(0, -40.0, -42.0)],
                },
                Edit::SetMaterial {
                    material: Box::new(MaterialSelection {
                        name: Some("Quartz".to_string()),
                        ..MaterialSelection::none()
                    }),
                },
            ]),
        )
        .expect("batch must apply");
    assert_eq!(design.tiers[0].angle_deg, -42.0);
    assert_eq!(design.material.name.as_deref(), Some("Quartz"));
    assert!(history.can_undo());

    // One atomic undo step reverts BOTH sub-edits at once.
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert!(!history.can_undo());

    assert!(history.redo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -42.0);
    assert_eq!(design.material.name.as_deref(), Some("Quartz"));
}

#[test]
fn batch_rejects_a_partially_invalid_batch_without_mutating_the_design() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let before = design.clone();

    // The first sub-edit is valid on its own; the second names a tier index the
    // design doesn't have. A naive "apply each in turn against `self`" implementation
    // would leave the first sub-edit's effect in place -- this must not happen.
    let err = design
        .apply_edit(Edit::Batch(vec![
            Edit::RetargetAngles {
                changes: vec![(0, -40.0, -42.0)],
            },
            Edit::RemoveTier { index: 5 },
        ]))
        .expect_err("index 5 is out of range");
    assert_eq!(err, EditError::at(5, 1));
    assert_eq!(
        design, before,
        "a batch that fails partway must not leave the design half-applied"
    );
}

#[test]
fn describe_reads_as_a_cutters_sentence_for_representative_variants() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    design
        .tiers
        .push(tier("C1", 30.0, MeetConstraint::ScaleReference(0.5), &[]));

    assert_eq!(
        Edit::RetargetAngles {
            changes: vec![(0, -40.0, -41.0)],
        }
        .describe(&design),
        // The tier is stored at -41; the sentence reads the plain number.
        "Set P1 angle to 41.0 degrees"
    );
    assert_eq!(
        Edit::RemapIndices {
            from_gear: 96,
            to_gear: 80,
            rounding: RemapRounding::Nearest,
        }
        .describe(&design),
        "Remap gear 96 to 80"
    );
    assert_eq!(
        Edit::RemoveTier { index: 1 }.describe(&design),
        "Remove tier C1"
    );
    let optimize_changes: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, 1.0)).collect();
    assert_eq!(
        Edit::RetargetAngles {
            changes: optimize_changes,
        }
        .describe(&design),
        "Change angles of 12 tiers"
    );
    // The undo of removing a tier that carried a note: the add and what it brings back.
    assert_eq!(
        Edit::Batch(vec![
            Edit::AddTier {
                index: 1,
                tier: tier("C1", 30.0, MeetConstraint::ScaleReference(0.5), &[]),
            },
            Edit::RestoreTierId {
                index: 1,
                id: crate::design::TierId(7),
            },
            Edit::SetTierNote {
                index: 1,
                note: Some("check".to_owned()),
            },
        ])
        .describe(&design),
        "Add tier C1"
    );
    // The undo of a removal as `RemoveTier` records it: the tier comes back under its own id.
    assert_eq!(
        Edit::Batch(vec![
            Edit::InsertTier {
                index: 1,
                tier: tier("C1", 30.0, MeetConstraint::ScaleReference(0.5), &[]),
                id: crate::design::TierId(7),
            },
            Edit::SetTierNote {
                index: 1,
                note: Some("check".to_owned()),
            },
        ])
        .describe(&design),
        "Add tier C1"
    );
    assert_eq!(
        Edit::Batch(vec![
            Edit::RetargetAngles {
                changes: vec![(0, -40.0, -41.0)],
            },
            Edit::SetMaterial {
                material: Box::new(MaterialSelection {
                    name: Some("Quartz".to_string()),
                    ..MaterialSelection::none()
                })
            },
        ])
        .describe(&design),
        "Retarget for Quartz"
    );
}

/// Taking a tier's frosting and its surface finish away together reads as polishing that tier;
/// any other mix is counted.
#[test]
fn a_polish_batch_has_one_name() {
    use crate::design::TierFrosting;
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    design
        .tiers
        .push(tier("P2", -43.0, MeetConstraint::ScaleReference(0.5), &[]));
    let frosting = |frosting| Edit::SetTierFrosting { index: 0, frosting };
    let surface = |index| Edit::SetTierSurface {
        index,
        surface: None,
    };
    let cases = [
        (vec![frosting(None), surface(0)], "Polish tier P1"),
        (vec![surface(0), frosting(None)], "Polish tier P1"),
        (vec![frosting(None), surface(1)], "2 combined edits"),
        (
            vec![frosting(Some(TierFrosting::Tier)), surface(0)],
            "2 combined edits",
        ),
        (
            vec![frosting(None), surface(0), surface(1)],
            "3 combined edits",
        ),
    ];
    for (edits, name) in cases {
        assert_eq!(Edit::Batch(edits).describe(&design), name);
    }
}

/// The undo of removing a tier that carried a cheater offset, a note, a target, a
/// frosting and a surface reads "Add tier X" (not "N combined edits"), and a multi-tier nudge
/// reads "Change angles of N tiers" (not "Optimize N tiers").
#[test]
fn the_undo_of_a_removal_with_settings_reads_as_adding_the_tier() {
    use crate::design::{SurfaceFinish, SurfaceGrade, TierFrosting, TierSurface, TierTarget};
    let mut design = super::fixtures::three_tier_design();
    let id = design.tier_ids[2];
    design.tier_targets.insert(id, TierTarget::DepthMm(2.0));
    design.tier_frosting.insert(id, TierFrosting::Tier);
    design.tier_surfaces.insert(
        id,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Mirror)),
    );
    let inverse = design
        .apply_edit(Edit::RemoveTier { index: 2 })
        .expect("the tier goes");
    assert!(
        matches!(&inverse, Edit::Batch(steps) if steps.len() > 3),
        "the inverse carries the settings: {inverse:?}"
    );
    assert_eq!(inverse.describe(&design), "Add tier C1");

    let nudge = Edit::RetargetAngles {
        changes: vec![(0, -41.0, -40.0), (1, -35.0, -34.0), (2, 30.0, 31.0)],
    };
    assert_eq!(nudge.describe(&design), "Change angles of 3 tiers");
}

/// An old-style tier name (`1`, `A`) reads as the standard code the tier table shows, and a
/// pavilion angle reads as a plain number, in every sentence that names a tier.
#[test]
fn describe_uses_the_standard_code_for_an_old_style_name_and_a_positive_angle() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    design
        .tiers
        .push(tier("C1", 30.0, MeetConstraint::ScaleReference(0.5), &[]));
    let codes = crate::design::compute_tier_labels(&design.tiers);
    let code = codes[0].code.as_str();
    // A pavilion tier named by an old-style digit is a P tier.
    assert!(code.starts_with('P'), "{code}");

    assert_eq!(
        Edit::RetargetAngles {
            changes: vec![(0, -40.0, -41.5)],
        }
        .describe(&design),
        format!("Set {code} angle to 41.5 degrees")
    );
    assert_eq!(
        Edit::RemoveTier { index: 0 }.describe(&design),
        format!("Remove tier {code}")
    );
    // Two changes to the same tier read as one sentence, with the final angle.
    assert_eq!(
        Edit::Batch(vec![
            Edit::RetargetAngles {
                changes: vec![(0, -40.0, -41.0)],
            },
            Edit::RetargetAngles {
                changes: vec![(0, -41.0, -42.0)],
            },
        ])
        .describe(&design),
        format!("Set {code} angle to 42.0 degrees")
    );
    // A crown tier keeps its C code in the sentence.
    assert_eq!(
        Edit::RetargetAngles {
            changes: vec![(1, 30.0, 31.0)],
        }
        .describe(&design),
        "Set C1 angle to 31.0 degrees"
    );
}

/// A body-color override is named in the undo label: the preset's own label when
/// the triple matches one, "custom color" otherwise, and nothing extra when unset.
#[test]
fn describe_names_a_body_color_override() {
    let design = fresh_design();
    let yellow = pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[5];
    let sapphire = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let describe = |material: MaterialSelection| {
        Edit::SetMaterial {
            material: Box::new(material),
        }
        .describe(&design)
    };
    assert_eq!(describe(sapphire.clone()), "Set material to Sapphire");
    assert_eq!(
        describe(
            sapphire
                .clone()
                .with_body_color(Some(yellow.absorption_rgb))
        ),
        "Set material to Sapphire (Yellow)"
    );
    assert_eq!(
        describe(sapphire.with_body_color(Some([0.5, 0.5, 0.5]))),
        "Set material to Sapphire (custom color)"
    );
}

/// A step that changes only the stone's color pattern says so, so the history does not read
/// "Set material to Ametrine" for a step that left the material as it was.
#[test]
fn describe_names_a_pattern_only_material_change() {
    use crate::material::pattern::{PatternAxis, TemplateId, template};
    let pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    let named = |name: &str| MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    };
    let describe = |design: &crate::design::Design, material: MaterialSelection| {
        Edit::SetMaterial {
            material: Box::new(material),
        }
        .describe(design)
    };

    let mut design = fresh_design();
    design.material = named("Ametrine");
    assert_eq!(
        describe(
            &design,
            named("Ametrine").with_color_pattern(Some(pattern.clone()))
        ),
        "Set material to Ametrine (Color Pattern)"
    );
    // Nothing changed, or the name changed as well: the plain sentence.
    assert_eq!(
        describe(&design, named("Ametrine")),
        "Set material to Ametrine"
    );
    assert_eq!(
        describe(
            &design,
            named("Quartz").with_color_pattern(Some(pattern.clone()))
        ),
        "Set material to Quartz"
    );
    // Taking the pattern away again is a pattern-only change too (the undo of the first).
    design.material = named("Ametrine").with_color_pattern(Some(pattern));
    assert_eq!(
        describe(&design, named("Ametrine")),
        "Set material to Ametrine (Color Pattern)"
    );
}
