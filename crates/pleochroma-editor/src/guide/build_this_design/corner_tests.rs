//! Tests of the order in which a lesson tries the corners a tier ends on.

use super::{corner_rank, noted_tiers};
use crate::guide::{steps::EIGHT_FOLD_INDICES, tests::tier};
use pleochroma::geometry::meet_solver::MeetConstraint;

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
        tier("P1", -41.0, &EIGHT_FOLD_INDICES),
        tier("P2", -43.0, &EIGHT_FOLD_INDICES),
        tier("G1", 90.0, &EIGHT_FOLD_INDICES),
        tier("C1", 34.5, &EIGHT_FOLD_INDICES),
    ];
    let names = |list: &[&str]| {
        MeetConstraint::MeetNamed(list.iter().map(|&name| name.to_owned()).collect())
    };
    // In the notes' order, each tier once; a name of no tier and the tier's own are left out.
    let note = names(&["G1", "p2", "X9", "C1", "P1", "G1"]);
    assert_eq!(noted_tiers(Some(&note), 3, &tiers), [2, 1, 0]);
    // Notes that name no facets order nothing.
    assert_eq!(noted_tiers(None, 3, &tiers), [] as [usize; 0]);
    assert_eq!(
        noted_tiers(Some(&MeetConstraint::MeetExisting), 3, &tiers),
        [] as [usize; 0]
    );
}
