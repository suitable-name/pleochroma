//! The tier each cutting row names.

use crate::view_model::yield_report::cutting_instructions_rows;
use pleochroma_cut_core::{Design, design::TierRef};

/// The notes cell is the `.asc` note followed by the typed note; a blank note changes nothing.
#[test]
fn a_typed_note_follows_the_instruction_in_the_notes_column() {
    let mut design = crate::test_support::brilliant_session().design;
    let solved = design.solve().expect("the masts solve");
    design.tier_notes.clear();
    let plain = cutting_instructions_rows(&design, &solved);
    design.tier_notes.insert(0, "   ".to_owned());
    assert_eq!(cutting_instructions_rows(&design, &solved), plain);

    design.tier_notes.insert(0, " Polish twice ".to_owned());
    let noted = cutting_instructions_rows(&design, &solved);
    assert_eq!(noted.len(), plain.len());
    for (row, before) in noted.iter().zip(&plain) {
        let expected = if row.table_row == 0 {
            pleochroma_cut_core::with_typed_note(&before.notes, Some("Polish twice"))
        } else {
            before.notes.clone()
        };
        assert_eq!(row.notes, expected, "{row:?}");
    }
    assert!(
        noted
            .iter()
            .any(|row| row.table_row == 0 && row.notes.ends_with("Polish twice"))
    );
}

/// A cutting row carries the row of its own tier in the tier table: the flat tiers first, the
/// concave tiers after them.
#[test]
fn every_cutting_row_names_its_tier_table_row() {
    let concave = Design::concave_fixture();
    let brilliant = crate::test_support::brilliant_session().design;
    for design in [&concave, &brilliant] {
        let solved = design.solve().expect("the masts solve");
        let rows = cutting_instructions_rows(design, &solved);
        let order = design.cutting_order();
        assert_eq!(rows.len(), order.len());
        for (row, tier_ref) in rows.iter().zip(order) {
            let expected = match tier_ref {
                TierRef::Flat(i) => i,
                TierRef::Concave(i) => design.tiers.len() + i,
            };
            assert_eq!(row.table_row, expected, "{row:?}");
        }
        assert_eq!(cutting_instructions_rows(design, &[]), Vec::new());
    }
    let solved = brilliant.solve().expect("the masts solve");
    assert!(
        cutting_instructions_rows(&brilliant, &solved)
            .iter()
            .any(|row| usize::try_from(row.order_idx) != Ok(row.table_row)),
        "the round brilliant is not stored in cutting order"
    );
}
