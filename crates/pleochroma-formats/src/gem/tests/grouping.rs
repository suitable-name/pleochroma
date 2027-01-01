//! Tests for how `gem_to_asc_schedule` groups facets into tiers.

use super::{GemDesign, GemFacet, facet, gem_to_asc_schedule};
use crate::gem::convert::{Setting, group_tiers_by};
use std::cell::Cell;

/// Facets of one tier number with different settings split into separate tiers in
/// file order, however the tier numbers interleave.
#[test]
fn interleaved_tier_numbers_group_in_order_of_first_appearance() {
    let mut facets = Vec::new();
    for (number, angle, teeth) in [
        (1, 40.0, 12.0),
        (2, 30.0, 12.0),
        (1, 40.0, 36.0),
        (1, 45.0, 60.0),
        (2, 30.0, 84.0),
    ] {
        facets.push(GemFacet {
            tier: number,
            ..facet(angle, 0.8, teeth, 96, 0.0)
        });
    }
    let design = GemDesign {
        facets,
        gear: 96,
        symmetry: 1,
        refractive_index: 1.54,
        ..GemDesign::default()
    };
    let schedule = gem_to_asc_schedule(&design);
    assert_eq!(schedule.tiers.len(), 3);
    assert_eq!(schedule.tiers[0].indices, [12.0, 36.0]);
    assert_eq!(schedule.tiers[1].indices, [12.0, 84.0]);
    assert_eq!(schedule.tiers[2].indices, [60.0]);
}

/// Tiers group by a map from the setting's grid cell, not by a scan of every group. Many
/// distinct tiers keep their order of first appearance, and each tier gets exactly its own
/// facets.
#[test]
fn many_distinct_tiers_group_in_order_of_first_appearance() {
    let mut facets = Vec::new();
    for k in 0..300_u32 {
        let angle = f64::from(k).mul_add(0.25, 1.0);
        for teeth in [12.0, 36.0] {
            facets.push(GemFacet {
                tier: i32::try_from(k % 3).expect("small"),
                ..facet(angle, 0.8, teeth, 96, 0.0)
            });
        }
    }
    let design = GemDesign {
        facets,
        gear: 96,
        symmetry: 1,
        refractive_index: 1.54,
        ..GemDesign::default()
    };
    let schedule = gem_to_asc_schedule(&design);
    assert_eq!(schedule.tiers.len(), 300);
    for (k, tier) in schedule.tiers.iter().enumerate() {
        let expected = f64::from(u32::try_from(k).expect("small")).mul_add(0.25, 1.0);
        assert!((tier.angle_deg - expected).abs() < 1e-6, "tier {k}");
        assert_eq!(tier.indices, [12.0, 36.0], "tier {k}");
    }
}

/// Grouping compares a facet only with the groups in its own and the neighboring grid
/// cells, so the number of setting comparisons stays a small multiple of the facet count
/// (a scan of every group would make about `facets * tiers / 2` of them here).
#[test]
fn grouping_makes_a_bounded_number_of_setting_comparisons() {
    let mut facets = Vec::new();
    for k in 0..300_u32 {
        let angle = f64::from(k).mul_add(0.25, 1.0);
        for teeth in [12.0, 36.0] {
            facets.push(GemFacet {
                tier: 1,
                ..facet(angle, 0.8, teeth, 96, 0.0)
            });
        }
    }
    let compares = Cell::new(0_usize);
    let groups = group_tiers_by(&facets, |a: Setting, b: Setting| {
        compares.set(compares.get() + 1);
        a.matches(b)
    });
    assert_eq!(groups.len(), 300);
    assert!(
        compares.get() <= 2 * facets.len(),
        "{} comparisons for {} facets",
        compares.get(),
        facets.len()
    );
}

/// Two facets whose settings differ by less than the tolerance but straddle a grid-cell
/// boundary still share a tier (the lookup visits the neighboring cells).
#[test]
fn settings_across_a_cell_boundary_share_a_tier() {
    let near = |angle: f64, teeth: f64| GemFacet {
        tier: 1,
        ..facet(angle, 0.8, teeth, 96, 0.0)
    };
    // The grid has a line at 40 + 1e-9 degrees (`SAME_TIER_EPS`): the two angles lie 2e-10 on
    // either side of it, so they are 4e-10 apart (inside the tolerance) in different cells.
    let line = 40.0 + 1e-9;
    let design = GemDesign {
        facets: vec![near(line - 2e-10, 12.0), near(line + 2e-10, 36.0)],
        gear: 96,
        symmetry: 1,
        refractive_index: 1.54,
        ..GemDesign::default()
    };
    let schedule = gem_to_asc_schedule(&design);
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].indices, [12.0, 36.0]);
}
