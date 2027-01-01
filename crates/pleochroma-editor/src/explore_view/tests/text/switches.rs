//! The reasons for the move types a run did not try, and two number texts.

use crate::explore_view::text::{disabled_while, factor_percent, tried_rows, whole_f64};
use pleochroma_cut_core::explore::{FamilyTried, MoveFamily, NotTried, TriedSummary};

#[test]
fn every_switch_names_its_reason() {
    let rows = tried_rows(&TriedSummary {
        families: MoveFamily::ALL
            .iter()
            .map(|&family| FamilyTried::skipped(family, NotTried::OptionOff))
            .collect(),
    });
    let texts: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.family.as_str(), row.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("Culet facets", "not tried, Add Facets is off"),
            ("Split tier", "not tried, Add Facets is off"),
            ("Table size", "not tried, Change the Table and Crown is off"),
            ("Star tier", "not tried, Add Facets is off"),
            ("Crown angles", "not tried, an option is off"),
            ("Pavilion angles", "not tried, an option is off"),
            ("Break facets", "not tried, Add Facets is off"),
            ("Girdle facets", "not tried, Keep the Outline is on"),
            ("Merged tiers", "not tried, Remove or Merge Tiers is off"),
            ("Removed tier", "not tried, Remove or Merge Tiers is off"),
            ("Tier pair", "not tried, an option is off"),
            ("Index turn", "not tried, an option is off"),
        ]
    );
}

#[test]
fn whole_numbers_of_f64_have_no_minus_zero() {
    assert_eq!(factor_percent(1.0), "0");
    assert_eq!(whole_f64(-0.4), "0");
    assert_eq!(whole_f64(1e12), "1000000000000");
}

#[test]
fn a_disabled_control_names_the_running_job() {
    assert_eq!(
        disabled_while("Design Paths"),
        "Disabled while Design Paths is running."
    );
}
