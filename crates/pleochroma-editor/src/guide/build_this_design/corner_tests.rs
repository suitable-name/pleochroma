//! Tests of the order in which a lesson tries the corners a tier ends on.

use super::meets::{corner_rank, noted_tiers};
use crate::guide::{steps::EIGHT_FOLD_INDICES, tests::tier};
use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver, MeetTierInput};
use pleochroma_cut_core::ConstraintTier;

/// The solver's view of `tiers`: one meet input per tier.
///
/// The generator hands them to its [`MeetNameResolver`].
fn inputs_of(tiers: &[ConstraintTier]) -> Vec<MeetTierInput> {
    tiers
        .iter()
        .map(|tier| MeetTierInput {
            angle_deg: tier.angle_deg,
            indices: tier.indices.clone(),
            constraint: tier.constraint.clone(),
            names: tier.names().into_iter().map(str::to_owned).collect(),
            pick: None,
        })
        .collect()
}

/// The cutting positions of a design whose twenty tiers are stored in cutting order.
fn stored_in_cutting_order() -> Vec<usize> {
    (0..20).collect()
}

#[test]
fn the_corner_the_notes_name_is_taught_first() {
    let position = stored_in_cutting_order();
    let rank = |tiers: &[usize], noted: &[usize]| corner_rank(tiers, &position, noted);
    // A tier that ends on the corner of tiers 3, 9 and 10 and on the corner of tiers 8, 9 and
    // 12, in a file that says "Meet 3, 9, 10".
    assert!(rank(&[3, 9, 10], &[3, 9, 10]) < rank(&[8, 9, 12], &[3, 9, 10]));
    // Notes that list two corners list the designer's own first, whichever has fewer facets.
    let noted = [5, 11, 6, 7, 12, 16];
    assert!(rank(&[5, 11], &noted) < rank(&[6, 7, 11, 12, 16], &noted));
    let noted = [2, 7, 8, 9, 6, 11];
    assert!(rank(&[2, 7, 8, 9], &noted) < rank(&[6, 7, 11], &noted));
    // A corner with fewer facets does not come before the one the notes name.
    let noted = [0, 1, 2, 3, 6];
    assert!(rank(&[0, 1, 2, 3, 6], &noted) < rank(&[5, 6], &noted));
    // Notes that name only some of a corner's tiers do not name the corner.
    assert_eq!(rank(&[5, 6], &noted), rank(&[5, 6], &[]));
}

#[test]
fn without_notes_the_fewest_facets_come_first_then_the_earliest_cut() {
    let mut position = stored_in_cutting_order();
    assert!(corner_rank(&[5, 6], &position, &[]) < corner_rank(&[0, 1, 2], &position, &[]));
    assert!(corner_rank(&[2, 3, 7], &position, &[]) < corner_rank(&[4, 7, 8], &position, &[]));
    // The cutting order decides, not the order the tiers are stored in: tier 4 is now cut
    // third and tier 2 fifth.
    position.swap(2, 4);
    assert!(corner_rank(&[4, 7, 8], &position, &[]) < corner_rank(&[2, 3, 7], &position, &[]));
    // The order in which a corner lists its tiers changes nothing.
    assert_eq!(
        corner_rank(&[2, 3, 7], &position, &[]),
        corner_rank(&[7, 2, 3], &position, &[])
    );
}

#[test]
fn the_notes_of_a_file_are_read_as_the_tiers_they_name() {
    let tiers = [
        tier("P1/main cut", -41.0, &EIGHT_FOLD_INDICES),
        tier("P2/basic", -43.0, &EIGHT_FOLD_INDICES),
        tier("G1", 90.0, &EIGHT_FOLD_INDICES),
        tier("C1", 34.5, &EIGHT_FOLD_INDICES),
        tier("", 32.0, &EIGHT_FOLD_INDICES),
    ];
    let inputs = inputs_of(&tiers);
    let resolver = MeetNameResolver::new(&inputs);
    let names = |list: &[&str]| {
        MeetConstraint::MeetNamed(list.iter().map(|&name| name.to_owned()).collect())
    };
    // In the notes' order, each tier once; a name of no tier and the tier's own are left out.
    let note = names(&["G1", "Main Cut", "", "/", "X9", "C1", "P1", "G1"]);
    assert_eq!(noted_tiers(Some(&note), 3, &resolver), [2, 0]);
    let folded = names(&["MAIN CUT", "P2"]);
    assert_eq!(noted_tiers(Some(&folded), 3, &resolver), [0, 1]);
    // Notes that name no facets order nothing.
    assert_eq!(noted_tiers(None, 3, &resolver), [] as [usize; 0]);
    assert_eq!(
        noted_tiers(Some(&MeetConstraint::MeetExisting), 3, &resolver),
        [] as [usize; 0]
    );
}

#[test]
fn a_compound_note_orders_the_corner_it_names() {
    let mut p2 = tier("P2", -43.0, &EIGHT_FOLD_INDICES);
    p2.imported_meet = Some(MeetConstraint::MeetNamed(vec!["1-2-G1".to_owned()]));
    let tiers = [
        tier("1", -42.0, &EIGHT_FOLD_INDICES),
        tier("", 90.0, &EIGHT_FOLD_INDICES),
        tier("2", -44.0, &EIGHT_FOLD_INDICES),
        p2,
    ];
    let inputs = inputs_of(&tiers);
    let resolver = MeetNameResolver::new(&inputs);
    // "Meet 1-2-G1" in the file's notes reads as the token "1-2-G1": the pavilion tiers "1"
    // and "2" and the unnamed girdle, in the notes' order.
    let noted = noted_tiers(tiers[3].imported_meet.as_ref(), 3, &resolver);
    assert_eq!(noted, [0, 2, 1]);
    let position = (0..tiers.len()).collect::<Vec<_>>();
    // The corner those tiers form comes before one the notes do not name.
    assert!(corner_rank(&[0, 2, 1], &position, &noted) < corner_rank(&[0, 3], &position, &noted));
}

#[test]
fn a_bare_letter_and_a_plural_note_resolve_as_the_solver_resolves_them() {
    let mut p2 = tier("P2", -43.0, &EIGHT_FOLD_INDICES);
    p2.imported_meet = Some(MeetConstraint::MeetNamed(vec![
        "G".to_owned(),
        "Stars".to_owned(),
        "P1".to_owned(),
        "PCP".to_owned(),
        "X9".to_owned(),
    ]));
    let tiers = [
        tier("1", -42.0, &EIGHT_FOLD_INDICES),
        tier("", 90.0, &EIGHT_FOLD_INDICES),
        tier("Star", 20.0, &EIGHT_FOLD_INDICES),
        p2,
    ];
    let inputs = inputs_of(&tiers);
    let resolver = MeetNameResolver::new(&inputs);
    // "G" is the unnamed girdle, "Stars" the tier named "Star" and "P1" the pavilion tier
    // named "1"; the point reference and the unknown name add nothing.
    let noted = noted_tiers(tiers[3].imported_meet.as_ref(), 3, &resolver);
    assert_eq!(noted, [1, 2, 0]);
}
