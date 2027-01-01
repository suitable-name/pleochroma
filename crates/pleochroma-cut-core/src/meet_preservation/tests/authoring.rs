//! `same_authoring`: the comparison by reference answers as the normalizing form it replaced.

use super::*;
use crate::{
    design::{TierFrosting, TierTarget},
    meet_preservation::provenance::{same_authoring, same_authoring_by_normalizing},
};

/// The standard round brilliant with every tier pinned, and its tier ids set.
fn brilliant_pinned() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::ScaleReference(0.5);
    }
    design.ensure_tier_ids();
    design
}

/// The octahedron whose second crown facet follows the first one by a relation.
fn octahedron_with_a_relation() -> Design {
    let mut design = octahedron();
    design.ensure_tier_ids();
    let relation = design.parse_relation("C0 + 0").expect("the relation reads");
    design.tier_relations.insert(design.tier_ids[1], relation);
    design
}

/// Both forms give `expected` for `candidate` against `original`.
fn both_forms_say(original: &Design, candidate: &Design, expected: bool, what: &str) {
    assert_eq!(
        same_authoring_by_normalizing(original, candidate),
        expected,
        "{what}: the normalizing form"
    );
    assert_eq!(
        same_authoring(original, candidate),
        expected,
        "{what}: the form by reference"
    );
}

/// One mutation: its name, how it changes a design, and whether `same_authoring` still holds.
type AuthoringCase = (&'static str, fn(&mut Design), bool);

/// For single mutations of the brilliant and of a design with a relation, the form by
/// reference (no copy of the candidate) gives the answer of the normalizing form, and the
/// expected answer is written out per case: an angle, a pinned mast, the material and the
/// schedule's refractive index may change; every other authored field may not.
#[test]
fn same_authoring_by_reference_answers_as_the_normalizing_form() {
    let cases: [AuthoringCase; 18] = [
        ("nothing changed", |_| {}, true),
        ("an angle", |d| d.tiers[1].angle_deg += 1.0, true),
        (
            "a pinned mast",
            |d| d.tiers[1].constraint = MeetConstraint::ScaleReference(0.4),
            true,
        ),
        (
            "a pinned mast turned into a meet",
            |d| d.tiers[1].constraint = MeetConstraint::MeetExisting,
            false,
        ),
        ("a tier name", |d| d.tiers[1].name.push('x'), false),
        ("an index list", |d| d.tiers[1].indices.push(1.0), false),
        (
            "a cheater",
            |d| {
                d.cheater_offsets_deg.insert(1, 0.5);
            },
            false,
        ),
        (
            "a note",
            |d| {
                d.tier_notes.insert(1, "n".to_owned());
            },
            false,
        ),
        (
            "a target",
            |d| {
                let id = d.tier_ids[1];
                d.tier_targets.insert(id, TierTarget::DepthMm(2.0));
            },
            false,
        ),
        (
            "frosting",
            |d| {
                let id = d.tier_ids[1];
                d.tier_frosting.insert(id, TierFrosting::Tier);
            },
            false,
        ),
        ("a tier id", |d| d.tier_ids[1] = d.tier_ids[0], false),
        (
            "the preform",
            |d| d.preform = PreformSpec::block(3.0, 3.0, 3.0),
            false,
        ),
        (
            "the girdle width",
            |d| d.girdle_diameter_mm = Some(6.5),
            false,
        ),
        ("the meta title", |d| d.meta.gemcad_version.push('x'), false),
        (
            "the meta refractive index",
            |d| d.meta.refractive_index += 0.1,
            true,
        ),
        (
            "the material",
            |d| d.material.name = Some("Ruby".to_owned()),
            true,
        ),
        (
            "one tier more",
            |d| {
                let tier = d.tiers[0].clone();
                d.tiers.push(tier);
            },
            false,
        ),
        (
            "a cheater on another tier",
            |d| {
                d.cheater_offsets_deg.insert(0, 0.5);
            },
            false,
        ),
    ];
    for original in [brilliant_pinned(), octahedron_with_a_relation()] {
        for (what, mutate, expected) in cases {
            let mut candidate = original.clone();
            mutate(&mut candidate);
            both_forms_say(&original, &candidate, expected, what);
        }
    }
}

/// A meet that is turned into a mast is a change of authoring, a pinned mast that moves
/// is not, and a relation added or dropped changes the authoring, in both forms.
#[test]
fn same_authoring_by_reference_tells_a_meet_from_a_mast_and_sees_relations() {
    let mut meet = brilliant_pinned();
    meet.tiers[1].constraint = MeetConstraint::MeetExisting;
    let mut mast = meet.clone();
    mast.tiers[1].constraint = MeetConstraint::ScaleReference(0.4);
    both_forms_say(&meet, &meet.clone(), true, "the same meet");
    both_forms_say(&meet, &mast, false, "a meet turned into a mast");
    both_forms_say(&mast, &meet, false, "a mast turned into a meet");

    let plain = {
        let mut design = octahedron();
        design.ensure_tier_ids();
        design
    };
    let related = octahedron_with_a_relation();
    both_forms_say(&related, &related.clone(), true, "the same relation");
    both_forms_say(&plain, &related, false, "a relation added");
    both_forms_say(&related, &plain, false, "a relation dropped");
}
