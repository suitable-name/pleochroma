//! An untouched import's own `G`-field notes survive a solve/export round
//! trip verbatim, also through the design file a save writes and an open reads.

use super::fixtures::reopen;
use crate::{design::Design, preform::PreformSpec};
use pleochroma_vault::test_designs::{self, TestDesign};

/// The tiers of "PC 46.019 For Fun" (`pc46019.asc`) by Michiko Huyhn that carry its G-field
/// notes (`"Cut to mast depth X."`, `"Set girdle width."`), which must survive an import,
/// solve and export unchanged. The lines come from the design library
/// (`pleochroma_vault::test_designs`); `None` when it is missing, and the test skips itself.
fn asc_for_fun() -> Option<String> {
    let text = test_designs::asc(TestDesign::ForFun)?;
    test_designs::pick_lines(
        &text,
        &[
            "GemCad 5.0",
            "g 96 0.0",
            "y 1 y",
            "I 1.54",
            "H PC 46.019",
            "H by Michiko Huyhn",
            "a -44.864054",
            "a -90.000000 0.78956831",
            "a 54.575729",
            "a 0.000000 0.44755829",
            "F Also USFG",
        ],
    )
}

/// The tiers of "PC 42.060 Large Texas Star" (`pc42060.asc`) by Charles `McCoy`, taken from the
/// library for the same reason as [`asc_for_fun`]. They cover the bare `"TCP"` instruction and a
/// note this crate does not classify (`"Make table large enough to show all of the star"`).
fn asc_large_texas_star() -> Option<String> {
    let text = test_designs::asc(TestDesign::LargeTexasStar)?;
    test_designs::pick_lines(
        &text,
        &[
            "GemCad 5.0",
            "g 80 0.0",
            "y 5 y",
            "I 1.61",
            "H PC 42.060",
            "H by Charles McCoy",
            "a -40.000000",
            "a 40.000000",
            "a 0.000000",
            "F Leave #4 frosted",
        ],
    )
}

/// Imports `asc_text` untouched, solves and re-exports it, and asserts every tier's
/// `G`-field text came back exactly as the file stated it, verbatim across the
/// round trip. The same holds for the design after a save and an open.
fn assert_untouched_import_preserves_notes_on_export(asc_text: &str) {
    let schedule = pleochroma_formats::asc::parse_asc(asc_text).expect("fixture must parse");
    let design = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    let reopened = reopen(&design).design;
    for (label, design) in [("imported", &design), ("reopened", &reopened)] {
        let solved = design
            .solve()
            .expect("every tier is import-pinned to a ScaleReference, so this always solves");
        let exported = design.to_asc_schedule_from_solved(&solved);

        assert_eq!(exported.tiers.len(), schedule.tiers.len(), "{label}");
        for (original, exported_tier) in schedule.tiers.iter().zip(&exported.tiers) {
            assert_eq!(
                exported_tier.notes,
                original.notes,
                "{label} tier {:?}: an untouched import's G-field text must survive export verbatim",
                original.name()
            );
        }
    }
}

/// The native path itself (`design_to_string`, then `design_from_str`) keeps every tier's
/// `original_notes` and the exported `G` text, with a fixture that needs no design library.
#[test]
fn original_notes_survive_the_design_file_without_the_library() {
    let canonical = super::fixtures::FULLY_CANONICAL_ASC;
    let schedule = pleochroma_formats::asc::parse_asc(canonical).expect("fixture parses");
    let design = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    let reopened = reopen(&design).design;
    for (before, after) in design.tiers.iter().zip(&reopened.tiers) {
        assert_eq!(
            before.original_notes, after.original_notes,
            "{}",
            before.name
        );
    }
    assert_untouched_import_preserves_notes_on_export(canonical);
}

#[test]
fn untouched_import_preserves_g_field_notes_on_export_for_fun() {
    let Some(text) = asc_for_fun() else {
        return;
    };
    assert_untouched_import_preserves_notes_on_export(&text);
}

#[test]
fn untouched_import_preserves_g_field_notes_on_export_large_texas_star() {
    let Some(text) = asc_large_texas_star() else {
        return;
    };
    assert_untouched_import_preserves_notes_on_export(&text);
}
