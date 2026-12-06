//! `from_database_angles`: signed (`GemCad` pavilion convention) angles and the
//! girdle facet count.

use crate::geometry::{
    cuts::{FacetSpec, StandardGemCuts},
    plane::GpuFacetPlane,
};

const FOUR_INDICES: &str = "12, 36, 60, 84";

fn row(facet: &str, angle: &str, index: &str) -> FacetSpec {
    FacetSpec {
        facet: facet.to_owned(),
        angle: angle.to_owned(),
        index: index.to_owned(),
        notes: String::new(),
    }
}

/// Two labelled pavilion rows, then `last`. Without a label or a sign the last row of
/// three is guessed to be a crown tier.
fn last_row_planes(last: FacetSpec) -> Vec<GpuFacetPlane> {
    let rows = [
        row("P1", "41.00", FOUR_INDICES),
        row("P2", "42.00", FOUR_INDICES),
        last,
    ];
    let planes = StandardGemCuts::from_database_angles(&rows, 96);
    assert_eq!(planes.len(), 12);
    planes[8..].to_vec()
}

#[test]
fn a_negative_angle_is_the_same_pavilion_tier_as_its_positive_labelled_twin() {
    let signed = last_row_planes(row("", "-41.00", FOUR_INDICES));
    let labelled = last_row_planes(row("P3", "41.00", FOUR_INDICES));
    assert_eq!(signed, labelled);
    assert!(
        signed.iter().all(|p| p.normal[1] < 0.0 && p.d < -0.6),
        "{signed:?}"
    );
}

#[test]
fn a_negative_ninety_degree_row_is_a_girdle_plane() {
    for plane in last_row_planes(row("", "-90.00", FOUR_INDICES)) {
        assert!((plane.d + 1.0).abs() < 1e-6, "{plane:?}");
        assert!(plane.normal[1].abs() < 1e-6, "{plane:?}");
    }
}

#[test]
fn an_angle_above_ninety_degrees_is_a_girdle_plane() {
    for angle in ["95.00", "-95.00"] {
        for plane in last_row_planes(row("", angle, FOUR_INDICES)) {
            assert!((plane.d + 1.0).abs() < 1e-6, "{angle}: {plane:?}");
            assert!(plane.normal[1].abs() < 1e-6, "{angle}: {plane:?}");
        }
    }
}

#[test]
fn an_absurd_girdle_facet_count_does_not_allocate_that_many_planes() {
    let rows = [
        row("P1", "41.00", FOUR_INDICES),
        row("G", "90.00", "4000000000 girdle facets"),
    ];
    let planes = StandardGemCuts::from_database_angles(&rows, 96);
    // The out-of-range count skips its row: only the four P1 planes remain.
    assert_eq!(planes.len(), 4);
}

#[test]
fn non_finite_index_tokens_are_ignored() {
    let rows = [
        row("P1", "41.00", FOUR_INDICES),
        row("P2", "42.00", "inf, 12, NaN"),
    ];
    // "inf" and "NaN" are dropped, leaving the single index 12.
    assert_eq!(StandardGemCuts::from_database_angles(&rows, 96).len(), 5);
}

#[test]
fn a_girdle_facet_count_within_the_limit_yields_that_many_planes() {
    let rows = [
        row("P1", "41.00", FOUR_INDICES),
        row("G", "90.00", "96 girdle facets"),
    ];
    assert_eq!(StandardGemCuts::from_database_angles(&rows, 96).len(), 100);
}
