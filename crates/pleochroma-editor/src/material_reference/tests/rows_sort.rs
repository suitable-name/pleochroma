//! Tests of the table's sort: every column and direction, ties, missing values and pinned ends.

use crate::material_reference::{
    CleavageStrength, Column, DispersionScale, ReferenceRow, sort_rows, text::NONE_TEXT,
};

use super::rows::{built_in_rows, row};

const ALL_COLUMNS: [Column; 10] = [
    Column::Name,
    Column::CrystalSystem,
    Column::OpticCharacter,
    Column::Ri,
    Column::Birefringence,
    Column::Dispersion,
    Column::SpecificGravity,
    Column::Hardness,
    Column::Toughness,
    Column::Cleavage,
];

/// The sort key of `row` in `column` as the table prints it, `None` where the row has no value.
/// The Birefringence cell "None" of an isotropic stone is a printed zero.
fn printed_key(row: &ReferenceRow, column: Column) -> Option<f64> {
    let parse = |text: &str| text.parse::<f64>().ok();
    match column {
        Column::Ri => parse(&row.ri_text),
        Column::Birefringence => {
            if row.birefringence_text == NONE_TEXT {
                Some(0.0)
            } else {
                parse(&row.birefringence_text)
            }
        }
        Column::Dispersion => parse(&row.dispersion_bg_text),
        Column::SpecificGravity => parse(&row.sg_text),
        Column::Hardness => row.gem.hardness_range.map(|(_, high)| f64::from(high)),
        Column::Toughness => row.gem.toughness_rank.map(f64::from),
        Column::Cleavage => row.gem.cleavage_strength.map(CleavageStrength::sort_key),
        Column::Name | Column::CrystalSystem | Column::OpticCharacter => None,
    }
}

fn text_key(row: &ReferenceRow, column: Column) -> String {
    match column {
        Column::CrystalSystem => row.crystal_system.to_lowercase(),
        Column::OpticCharacter => row.optic_character.to_lowercase(),
        _ => row.name.to_lowercase(),
    }
}

/// Every column, both directions: ordered, rows without a value last, ties by name.
#[test]
fn sort_orders_every_column_both_ways_with_missing_last() {
    let original = built_in_rows();
    for column in ALL_COLUMNS {
        for descending in [false, true] {
            let mut rows = original.clone();
            sort_rows(&mut rows, column, descending, DispersionScale::BG);
            assert_eq!(rows.len(), original.len());
            if matches!(
                column,
                Column::Name | Column::CrystalSystem | Column::OpticCharacter
            ) {
                for pair in rows.windows(2) {
                    let (a, b) = (text_key(&pair[0], column), text_key(&pair[1], column));
                    assert!(
                        if descending { a >= b } else { a <= b },
                        "{column:?} descending {descending}: {a} then {b}"
                    );
                }
                continue;
            }
            let keys: Vec<Option<f64>> = rows.iter().map(|r| printed_key(r, column)).collect();
            let present = keys.iter().take_while(|key| key.is_some()).count();
            assert!(
                keys[present..].iter().all(Option::is_none),
                "{column:?} descending {descending}: a missing value precedes a present one"
            );
            for pair in keys[..present].windows(2) {
                let (a, b) = (pair[0].unwrap_or(0.0), pair[1].unwrap_or(0.0));
                assert!(
                    if descending { a >= b } else { a <= b },
                    "{column:?} descending {descending}: {a} then {b}"
                );
            }
        }
    }
}

/// The sort is deterministic whatever order the rows come in, and ties fall to the name.
#[test]
fn sort_is_deterministic_and_breaks_ties_by_name() {
    let mut forward = built_in_rows();
    let mut backward = built_in_rows();
    backward.reverse();
    for column in ALL_COLUMNS {
        for descending in [false, true] {
            sort_rows(&mut forward, column, descending, DispersionScale::BG);
            sort_rows(&mut backward, column, descending, DispersionScale::BG);
            assert_eq!(forward, backward, "{column:?} descending {descending}");
        }
    }
    let mut rows = built_in_rows();
    sort_rows(&mut rows, Column::CrystalSystem, false, DispersionScale::BG);
    for pair in rows.windows(2) {
        if pair[0].crystal_system == pair[1].crystal_system {
            assert!(pair[0].name.to_lowercase() <= pair[1].name.to_lowercase());
        }
    }
}

/// Pinned ends of the hardness and toughness sorts.
#[test]
fn hardness_and_toughness_sorts_start_where_expected() {
    let mut rows = built_in_rows();
    sort_rows(&mut rows, Column::Hardness, true, DispersionScale::BG);
    assert_eq!(rows[0].name, "Diamond");
    sort_rows(&mut rows, Column::Hardness, false, DispersionScale::BG);
    let softest = rows
        .iter()
        .filter_map(|r| r.gem.hardness_range.map(|(_, high)| high))
        .fold(f32::INFINITY, f32::min);
    assert!((rows[0].gem.hardness_range.expect("graded").1 - softest).abs() < f32::EPSILON);
    sort_rows(&mut rows, Column::Toughness, true, DispersionScale::BG);
    let last = rows.last().expect("rows");
    assert_eq!(last.gem.toughness_rank, None);
    // Benitoite, Titanite and Nanosital carry no toughness grade and stay behind every graded row.
    assert!(row(&rows, "Benitoite").gem.toughness.is_none());
}

/// The Dispersion sort orders the rows by the figure the Dispersion column shows.
#[test]
fn the_dispersion_sort_follows_the_shown_scale() {
    let rows = built_in_rows();
    let mut a = row(&rows, "Diamond").clone();
    let mut b = row(&rows, "Sapphire").clone();
    a.sort.dispersion_bg = Some(0.01);
    a.sort.dispersion_fc = Some(0.03);
    b.sort.dispersion_bg = Some(0.02);
    b.sort.dispersion_fc = Some(0.02);

    let mut by_fc = vec![a.clone(), b.clone()];
    sort_rows(&mut by_fc, Column::Dispersion, false, DispersionScale::FC);
    assert_eq!(
        by_fc.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["Sapphire", "Diamond"]
    );

    let mut by_bg = vec![a, b];
    sort_rows(&mut by_bg, Column::Dispersion, false, DispersionScale::BG);
    assert_eq!(
        by_bg.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["Diamond", "Sapphire"]
    );
}

/// "None" is weaker than every cleavage quality, so stones without cleavage come first
/// under weakest cleavage first; only rows whose cleavage is not recorded come last.
#[test]
fn stones_without_cleavage_come_first_under_weakest_cleavage() {
    let mut rows = built_in_rows();
    sort_rows(&mut rows, Column::Cleavage, false, DispersionScale::BG);
    let first = rows.first().expect("rows");
    assert_eq!(first.gem.cleavage.as_deref(), Some("None"));
    assert_eq!(
        first.gem.cleavage_strength,
        Some(CleavageStrength::NoCleavage)
    );
    let no_cleavage = |row: &ReferenceRow| row.gem.cleavage.as_deref() == Some("None");
    let ranked = |row: &ReferenceRow| {
        matches!(
            row.gem.cleavage_strength,
            Some(CleavageStrength::Quality(_))
        )
    };
    let last_no_cleavage = rows
        .iter()
        .rposition(no_cleavage)
        .expect("a built-in has no cleavage");
    let first_ranked = rows
        .iter()
        .position(ranked)
        .expect("a built-in has a ranked cleavage");
    assert_eq!(
        first_ranked,
        last_no_cleavage + 1,
        "every no-cleavage row comes before every ranked row"
    );
    for row in &rows[..first_ranked] {
        assert_eq!(
            row.gem.cleavage_strength,
            Some(CleavageStrength::NoCleavage),
            "{}",
            row.name
        );
    }
    let first_unrecorded = rows
        .iter()
        .position(|row| row.gem.cleavage_strength.is_none())
        .expect("a built-in has no recorded cleavage");
    assert!(first_ranked < first_unrecorded);
    for row in &rows[first_unrecorded..] {
        assert_eq!(
            row.gem.cleavage_strength, None,
            "{} is unrecorded and stays last",
            row.name
        );
    }
    let key = |row: &ReferenceRow| row.gem.cleavage_strength.map(CleavageStrength::sort_key);
    for pair in rows.windows(2) {
        if let (Some(a), Some(b)) = (key(&pair[0]), key(&pair[1])) {
            assert!(a <= b, "{} ({a}) then {} ({b})", pair[0].name, pair[1].name);
        }
    }
}

/// An isotropic stone's birefringence is recorded as zero: the cell reads "None", the sort key
/// is `Some(0.0)`, and the lowest-birefringence-first order starts with the isotropic stones.
#[test]
fn an_isotropic_birefringence_reads_none() {
    let mut rows = built_in_rows();
    let diamond = row(&rows, "Diamond");
    assert_eq!(diamond.birefringence_text, NONE_TEXT);
    assert_eq!(diamond.sort.birefringence, Some(0.0));
    sort_rows(&mut rows, Column::Birefringence, false, DispersionScale::BG);
    let at = |name: &str| {
        rows.iter()
            .position(|row| row.name == name)
            .unwrap_or_else(|| panic!("no row named {name}"))
    };
    let diamond_at = at("Diamond");
    let sapphire_at = at("Sapphire");
    assert!(
        diamond_at < sapphire_at,
        "Diamond at {diamond_at} comes before Sapphire at {sapphire_at}"
    );
    assert_eq!(rows[0].sort.birefringence, Some(0.0));
}
