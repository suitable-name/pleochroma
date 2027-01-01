//! Rows in cutting order, including their index codes and their concave tool lines.

use crate::view_model::rows::{concave_tool_line, tier_items, tier_items_stale};
use pleochroma_cut_core::{ConstraintTier, Design, Edit};

#[test]
fn cutting_rows_emit_second_lines_in_cutting_order() {
    use crate::view_model::yield_report::cutting_instructions_rows;
    use pleochroma_cut_core::design::TierRef;

    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let rows = cutting_instructions_rows(&design, &solved);
    let order = design.cutting_order();
    assert_eq!(rows.len(), order.len());
    for (position, (row, tier_ref)) in rows.iter().zip(&order).enumerate() {
        assert_eq!(
            row.order_idx,
            i32::try_from(position).expect("a test row position fits i32")
        );
        match *tier_ref {
            TierRef::Flat(_) => assert_eq!(row.second_line, None),
            TierRef::Concave(i) => assert_eq!(
                row.second_line,
                Some(design.concave_tiers[i].second_line_fields())
            ),
        }
    }
    assert_eq!(
        rows.iter().filter(|r| r.second_line.is_some()).count(),
        design.concave_tiers.len()
    );
    // The pavilion tool line follows the pavilion flat rows and precedes the first
    // flat crown row; the crown tool line closes the sheet (this fixture has no table
    // tier to sit above).
    let pavilion_tool = rows
        .iter()
        .position(|r| r.second_line.as_ref().is_some_and(|l| l[0] == "CYL"))
        .expect("the fixture has a pavilion tool");
    let first_crown = rows
        .iter()
        .position(|r| r.side == 1 && r.second_line.is_none())
        .expect("the fixture has a crown row");
    assert!(pavilion_tool < first_crown);
    assert!(
        rows.last()
            .is_some_and(|r| r.side == 1 && r.second_line.is_some())
    );
}

#[test]
fn unnamed_cutting_rows_are_labelled_by_their_tier_code() {
    use crate::view_model::yield_report::cutting_instructions_rows;

    let mut design = Design::concave_fixture();
    for index in 0..design.tiers.len() {
        let mut tier = design.tiers[index].clone();
        tier.name.clear();
        design
            .apply_edit(Edit::ModifyTier { index, tier })
            .expect("the name can be cleared");
    }
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let rows = cutting_instructions_rows(&design, &solved);
    let flat = rows.iter().filter(|r| r.second_line.is_none()).count();
    assert_eq!(flat, design.tiers.len());
    // An unnamed tier still shows its code, numbered in cutting order (the name is not needed).
    let codes = design.tier_codes();
    for (row, tier_ref) in rows.iter().zip(design.cutting_order()) {
        let expected = match tier_ref {
            pleochroma_cut_core::design::TierRef::Flat(i) => &codes.flat[i].code,
            pleochroma_cut_core::design::TierRef::Concave(i) => &codes.concave[i].code,
        };
        assert_eq!(&row.facet, expected);
    }
}

/// Every cutting row of a planar and a concave design carries a non-empty tier code from the
/// sheet, never an empty label or a `#N` placeholder.
#[test]
fn every_cutting_row_has_a_non_empty_code() {
    use crate::view_model::yield_report::cutting_instructions_rows;

    let concave = Design::concave_fixture();
    let concave_solved = concave.solve().expect("the fixture's flat tiers solve");
    let brilliant = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let brilliant_solved = brilliant.solve().expect("every tier is pinned");
    for rows in [
        cutting_instructions_rows(&concave, &concave_solved),
        cutting_instructions_rows(&brilliant, &brilliant_solved),
    ] {
        assert!(!rows.is_empty(), "the sheet has cutting rows");
        for row in rows {
            assert!(!row.facet.is_empty(), "{row:?}");
            assert!(!row.facet.starts_with('#'), "{row:?}");
        }
    }
}

/// Index 0 of the wheel is written as the tooth count, the way the printed
/// sheet writes it (never `00`).
#[test]
fn cutting_rows_write_index_zero_as_the_tooth_count() {
    use crate::view_model::yield_report::cutting_instructions_rows;

    let mut design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    for index in 0..design.tiers.len() {
        let detached = design.tiers[index].detached.clone();
        design
            .apply_edit(Edit::SetIndices {
                index,
                indices: vec![0.0],
                detached,
            })
            .expect("the index is finite");
    }
    let solved = design.solve().expect("every tier is pinned");
    let rows = cutting_instructions_rows(&design, &solved);
    let teeth = design.meta.gear_teeth_abs().to_string();
    assert!(rows.iter().any(|row| row.index_val == teeth), "{rows:?}");
    assert!(rows.iter().all(|row| row.index_val != "00"), "{rows:?}");
}

/// Each cutting row lists its indices one by one, as the printed text joins them.
#[test]
fn every_cutting_row_lists_its_indices_one_by_one() {
    use crate::view_model::{CuttingRow, yield_report::cutting_instructions_rows};
    use pleochroma_cut_core::design::TierRef;

    let mut design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    for (index, indices) in [
        (1, vec![24.0, 72.0]),
        (2, vec![3.5, 11.5, 19.5]),
        (3, vec![0.0]),
    ] {
        let detached = design.tiers[index].detached.clone();
        design
            .apply_edit(Edit::SetIndices {
                index,
                indices,
                detached,
            })
            .expect("the indices are finite");
    }
    let solved = design.solve().expect("every tier is pinned");
    let rows = cutting_instructions_rows(&design, &solved);
    let row = |facet: &str| {
        rows.iter()
            .find(|row| row.facet == facet)
            .unwrap_or_else(|| panic!("a row {facet}"))
    };
    for (facet, texts, printed) in [
        ("C1", vec!["24", "72"], "24-72"),
        ("C2", vec!["03.50", "11.50", "19.50"], "03.50-11.50-19.50"),
        ("C3", vec!["96"], "96"),
        ("T", Vec::new(), "-"),
        ("Culet", Vec::new(), "-"),
    ] {
        assert_eq!(row(facet).index_texts, texts, "{facet}");
        assert_eq!(row(facet).index_val, printed, "{facet}");
    }

    let concave = Design::concave_fixture();
    let concave_solved = concave.solve().expect("the fixture's flat tiers solve");
    let concave_rows = cutting_instructions_rows(&concave, &concave_solved);
    let consistent = |row: &CuttingRow| {
        if row.index_texts.is_empty() {
            row.index_val == "-"
        } else {
            row.index_texts.join("-") == row.index_val
        }
    };
    for row in rows.iter().chain(&concave_rows) {
        assert!(consistent(row), "{row:?}");
    }
    for (row, tier_ref) in concave_rows.iter().zip(concave.cutting_order()) {
        if let TierRef::Concave(i) = tier_ref {
            assert_eq!(
                row.index_texts.len(),
                concave.concave_tiers[i].indices.len()
            );
        }
    }
}

/// A planar design's schedule is in cutting order, not stored order: the fixture
/// is stored top-down (table first), the rows open with the girdle and the pavilion and close
/// with the table, each row's side the solver's classification of the tier it shows.
#[test]
fn cutting_rows_of_a_planar_design_follow_the_cutting_order() {
    use crate::view_model::yield_report::cutting_instructions_rows;

    let design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let rows = cutting_instructions_rows(&design, &solved);
    let facets: Vec<&str> = rows.iter().map(|row| row.facet.as_str()).collect();
    assert_eq!(facets, ["G1", "P1", "P2", "Culet", "C1", "C2", "C3", "T"]);
    // The index list is the printed sheet's dashed, zero-padded form, not a comma list.
    assert!(rows.iter().all(|row| !row.index_val.contains(", ")));
    let sides: Vec<i32> = rows.iter().map(|row| row.side).collect();
    assert_eq!(sides, [0, -1, -1, -1, 1, 1, 1, 1]);
    let positions: Vec<i32> = rows.iter().map(|row| row.order_idx).collect();
    assert_eq!(positions, [0, 1, 2, 3, 4, 5, 6, 7]);
}

/// The tier table keeps the stored order, but each row's code is the one the cutting order
/// gives it: the fixture is stored table first, so the table row reads `T` and the girdle
/// (stored fifth) reads `G1`; a concave tier's code continues its letter's count.
#[test]
fn tier_rows_carry_their_code_in_cutting_order() {
    let planar = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let rows = tier_items(&planar, planar.effective_refractive_index());
    let codes: Vec<&str> = rows.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(codes, ["T", "C1", "C2", "C3", "G1", "P1", "P2", "Culet"]);
    let stale = tier_items_stale(&planar, planar.effective_refractive_index());
    assert_eq!(
        stale
            .iter()
            .map(|row| row.code.as_str())
            .collect::<Vec<_>>(),
        codes,
        "the stale rows carry the same codes"
    );

    let concave = Design::concave_fixture();
    let rows = tier_items(&concave, concave.effective_refractive_index());
    let (flat, tools) = rows.split_at(concave.tiers.len());
    let flat_codes: Vec<&str> = flat.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(flat_codes, ["G1", "P1", "P2", "C1", "C2"]);
    let tool_codes: Vec<&str> = tools.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(
        tool_codes,
        ["P3", "C3"],
        "the groove follows the two flat pavilion tiers, the dimple the two crown tiers"
    );
}

#[test]
fn tier_rows_append_concave_rows_with_their_tool_line() {
    use crate::view_model::TierRowKind;

    let design = Design::concave_fixture();
    let rows = tier_items(&design, design.effective_refractive_index());
    assert_eq!(rows.len(), design.tiers.len() + design.concave_tiers.len());
    let (flat, concave) = rows.split_at(design.tiers.len());
    assert!(
        flat.iter()
            .all(|r| r.kind == TierRowKind::Flat && r.tool_line.is_empty())
    );
    for (i, row) in concave.iter().enumerate() {
        assert_eq!(row.kind, TierRowKind::Concave);
        assert_eq!(
            row.index,
            i32::try_from(i).expect("a test row index fits i32")
        );
        assert_eq!(row.tool_line, concave_tool_line(&design.concave_tiers[i]));
    }
    assert_eq!(concave[0].block, "Pavilion");
    assert_eq!(concave[1].block, "Crown");
}
