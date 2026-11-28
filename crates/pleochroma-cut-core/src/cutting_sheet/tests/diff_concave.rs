//! Tests of the tier diff and of the concave rows of the cutting sheet.

use super::*;

/// The concave line sits under the facet line's columns: the tool code in the
/// name column, θ's last digit under φ's, the displacement under `indices`.
#[test]
fn cutting_sheet_text_for_concave_fixture_matches_expected_string() {
    let sheet = CuttingSheet {
        header: vec!["Material: Test".to_string()],
        rows: vec![flat_row(1), cylinder_row(2)],
        orientation: None,
    };
    // The label column holds the code (16 wide), the instruction starts with the tier's
    // descriptive name, the indices are dash-separated and zero-padded.
    let expected = "Material: Test\n\
\n\
\x20 1. P1               angle  42.00 deg  indices [00-04]  mast   0.6000  meet: Pavilion Main: Meet P1\n\
\x20 2. P2               angle  42.00 deg  indices [00-04]  mast        -  meet: Groove: cut to depth\n\
\x20    CYL                   +90.00°      X = 0.000, Y = 0.120, Z = 0.050     D/W = 0.250, reciprocating\n";
    assert_eq!(sheet.to_text(), expected);
}

/// A planar row prints with positive angle, its code in the label column and its own name in
/// front of the instruction.
#[test]
fn cutting_sheet_text_for_planar_fixture_prints_code_and_dashed_indices() {
    let sheet = CuttingSheet {
        header: Vec::new(),
        rows: vec![flat_row(1)],
        orientation: None,
    };
    assert_eq!(
        sheet.to_text(),
        "  1. P1               angle  42.00 deg  indices [00-04]  mast   0.6000  meet: Pavilion Main: Meet P1\n"
    );
}

#[test]
fn cutting_sheet_line_count_is_flat_rows_plus_two_per_concave_row() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let text = sheet.to_text();
    let flat = design.tiers.len();
    let concave = design.concave_tiers.len();
    assert_eq!(sheet.rows.len(), flat + concave);
    // Header block, one blank line, then one line per tier plus one tool line
    // per concave tier.
    assert_eq!(
        text.lines().count(),
        sheet.header.len() + 1 + flat + 2 * concave
    );

    // Rows follow `cutting_order`, numbered across both kinds.
    let order = design.cutting_order();
    for (position, (row, tier_ref)) in sheet.rows.iter().zip(&order).enumerate() {
        assert_eq!(row.sequence, position + 1);
        match *tier_ref {
            TierRef::Flat(i) => {
                assert_eq!(row.name, design.tiers[i].name);
                assert_eq!(row.code, design.tier_codes().flat[i].code);
            }
            TierRef::Concave(i) => {
                assert_eq!(row.name, design.concave_tiers[i].name);
                assert_eq!(row.code, design.tier_codes().concave[i].code);
                let info = row
                    .concave
                    .as_ref()
                    .expect("a concave row carries its tool");
                assert_eq!(
                    info.second_line_fields(),
                    design.concave_tiers[i].second_line_fields()
                );
                assert_eq!(row.mast, 0.0);
            }
        }
    }
    // The fixture has no table, so the crown-side tool line closes the sheet.
    assert_eq!(order.last(), Some(&TierRef::Concave(1)));
}

/// A concave tier has no mast: its printed facet line shows a dash, never the `0.0000`
/// placeholder that reads as a depth of zero -- and every flat line still shows its figure.
#[test]
fn a_concave_row_prints_a_dash_where_a_flat_row_prints_its_mast() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let text = sheet.to_text();
    let facet_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("  indices ["))
        .collect();
    assert_eq!(facet_lines.len(), sheet.rows.len());
    assert!(sheet.rows.iter().any(|row| row.concave.is_some()));
    for (line, row) in facet_lines.iter().zip(&sheet.rows) {
        assert_eq!(
            line.contains("mast        -"),
            row.concave.is_some(),
            "{line}"
        );
    }
}

#[test]
fn diff_concave_tiers_reports_added_removed_and_changed_positions() {
    let tiers = Design::concave_fixture().concave_tiers;
    let (a, b) = (tiers[0].clone(), tiers[1].clone());
    assert_eq!(
        diff_concave_tiers(&tiers, &tiers),
        [] as [ConcaveTierDelta; 0]
    );

    let mut moved = a.clone();
    moved.tool_azimuth_deg = 15.0;
    let deltas = diff_concave_tiers(&[a.clone(), b.clone()], &[moved.clone()]);
    assert_eq!(deltas.len(), 2);
    assert_eq!(deltas[0].position, 0);
    assert!(deltas[0].changed());
    assert_eq!(deltas[0].before.as_ref(), Some(&a));
    assert_eq!(deltas[0].after.as_ref(), Some(&moved));
    assert_eq!(deltas[1].position, 1);
    assert_eq!(
        (deltas[1].before.as_ref(), deltas[1].after.as_ref()),
        (Some(&b), None)
    );
    assert!(!deltas[1].changed());

    let added = diff_concave_tiers(&[], std::slice::from_ref(&a));
    assert_eq!(added.len(), 1);
    assert!(added[0].before.is_none() && added[0].after.as_ref() == Some(&a));
}

/// The round brilliant with its lower girdle (tier 6) cut to a corner of the girdle (tier 4) and
/// the pavilion mains (tier 5), solved.
fn brilliant_with_a_picked_lower_girdle() -> (Design, Vec<SolvedTier>) {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let corner = design
        .pick_corners(&solved, 6)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [4, 5])
        .expect("the girdle and the pavilion mains form a corner");
    let edit = design
        .meet_pick_edit(6, &corner)
        .expect("every tier at the corner is named");
    design.apply_edit(edit).expect("the batch applies");
    let solved = design.solve().expect("the picked design solves");
    (design, solved)
}

/// The sheet's instruction for a tier cut to a picked corner names the tiers at that corner,
/// by their codes.
#[test]
fn the_instruction_of_a_picked_tier_names_the_corners_tiers() {
    let (design, solved) = brilliant_with_a_picked_lower_girdle();
    let codes = compute_tier_labels(&design.tiers);
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let row = sheet
        .rows
        .iter()
        .find(|row| row.code == codes[6].code)
        .expect("the lower girdle has a row");
    assert_eq!(
        row.meet_instruction,
        format!("Meet {}, {}", codes[4].code, codes[5].code)
    );
}
/// `diff_tiers` must report a changed angle for a common position, and
/// mark a tier past either list's end as added/removed.
#[test]
fn diff_tiers_reports_changes_and_added_removed_positions() {
    let before = design_of(vec![
        named_tier("Table", 0.0, MeetConstraint::ScaleReference(0.3)),
        named_tier("Star", 15.0, MeetConstraint::ScaleReference(0.4)),
    ]);
    let mut after = before.clone();
    after.tiers[1].angle_deg = 16.0;
    after.tiers.push(named_tier(
        "Main",
        34.5,
        MeetConstraint::ScaleReference(0.5),
    ));

    let deltas = diff_tiers(&before, None, &after, None);
    assert_eq!(deltas.len(), 3);
    assert!(!deltas[0].angle_changed());
    assert!(deltas[1].angle_changed());
    assert!(!deltas[1].added());
    assert!(!deltas[1].removed());
    assert!(deltas[2].added());
    assert!(!deltas[2].removed());
}

/// A mismatched `solved` length must be treated as "no solved masts",
/// not a panic.
#[test]
fn diff_tiers_ignores_a_mismatched_solved_length() {
    let before = design_of(vec![named_tier(
        "Table",
        0.0,
        MeetConstraint::ScaleReference(0.3),
    )]);
    let after = before.clone();
    let bogus_solved = [];
    let deltas = diff_tiers(&before, Some(&bogus_solved), &after, None);
    assert_eq!(deltas.len(), 1);
    assert!(deltas[0].mast_before.is_none());
    assert!(deltas[0].mast_after.is_none());
}

/// The same facets in another order are no change of the index list, and a rename, a changed
/// constraint, a detached set, a cheater offset, a note or a frosting is reported on the delta.
#[test]
fn diff_tiers_compares_indices_as_a_set_and_reports_the_details() {
    use crate::{design::TierFrosting, edit::Edit};
    let mut before = round_brilliant_design();
    let mut after = before.clone();
    before.tiers[1].indices = vec![0.0, 24.0, 48.0];
    after.tiers[1].indices = vec![48.0, 0.0, 24.0];
    let deltas = diff_tiers(&before, None, &after, None);
    assert!(deltas.iter().all(|delta| !delta.indices_changed()));
    assert!(
        deltas.iter().all(|delta| !delta.details_changed()),
        "a reordered index list is no detail change"
    );

    after.tiers[2].name = "Renamed".to_string();
    after.tiers[3].constraint = MeetConstraint::MeetExisting;
    after.cheater_offsets_deg.insert(4, 0.5);
    after.tier_notes.insert(5, "note".to_string());
    after.tiers[6].detached = vec![12.0];
    after
        .apply_edit(Edit::SetTierFrosting {
            index: 7,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the tier exists");
    let deltas = diff_tiers(&before, None, &after, None);
    let changed: Vec<usize> = deltas
        .iter()
        .filter(|delta| delta.details_changed())
        .map(|delta| delta.index)
        .collect();
    assert_eq!(changed, [2, 3, 4, 5, 6, 7]);
    assert!(deltas[2].name_changed && !deltas[2].constraint_changed);
    assert!(deltas[3].constraint_changed);
    assert!(deltas[4].cheater_changed);
    assert!(deltas[5].note_changed);
    assert!(deltas[6].detached_changed);
    assert!(deltas[7].frosting_changed);
}
