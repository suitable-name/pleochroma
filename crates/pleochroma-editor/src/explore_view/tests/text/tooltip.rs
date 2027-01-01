//! The tooltip of the measured values of a weakness: plain units per detector.

use crate::explore_view::text::weakness_tooltip;
use pleochroma_cut_core::explore::{Region, Weakness, WeaknessKind, WeaknessValue};

#[test]
fn the_cuttability_tooltip_reads_in_plain_units() {
    let cuttability = Weakness {
        kind: WeaknessKind::Cuttability,
        region: Region::Face,
        severity: 0.4,
        values: vec![
            (WeaknessValue::Measured, 2.0),
            (WeaknessValue::SmallestFacetFraction, 0.00024),
            (WeaknessValue::Limit, 0.0003),
            (WeaknessValue::FacetCount, 57.0),
        ],
    };
    assert_eq!(
        weakness_tooltip(&cuttability),
        "Cutting issues: 2\nSmallest facet: 80 % of the comfortable size\nFacets: 57"
    );
    // Under any other detector Measured and Limit keep their generic names with one decimal.
    let other = Weakness {
        kind: WeaknessKind::DarkPocket,
        region: Region::Center,
        severity: 0.2,
        values: vec![(WeaknessValue::Measured, 2.0), (WeaknessValue::Limit, 3.0)],
    };
    assert_eq!(weakness_tooltip(&other), "Measured: 2.0\nLimit: 3.0");
}
