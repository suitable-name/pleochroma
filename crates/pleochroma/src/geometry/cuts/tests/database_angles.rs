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

/// The sign votes "pavilion" and the geometry uses the magnitude (taper offset, normal
/// azimuth), so a signed row equals its labelled positive twin.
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

/// A `-90.00` row takes the girdle radius 1, not the table or culet offset.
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

/// An `"N girdle facets"` count above the gear bound skips its row, so the text of a
/// mirrored site cannot ask for billions of planes.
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

#[test]
fn explicit_girdle_counts_and_omitted_table_and_culet_orientations_are_distinct() {
    use crate::geometry::cuts::DatabaseAnglesError;

    let table = row("T", "0", "tAbLe");
    let culet = row("P0", "0", "CuLeT");
    let defaults = StandardGemCuts::try_from_database_angles(&[table.clone(), culet.clone()], 96)
        .expect("valid omissions");
    assert_eq!(defaults.len(), 2);
    assert_eq!(defaults[0].normal, [0.0, 1.0, 0.0]);
    assert_eq!(defaults[1].normal, [0.0, -1.0, 0.0]);

    for malformed in [
        "0 girdle facets",
        "401 girdle facets",
        "-2 girdle facets",
        "5.5 girdle facets",
        "girdle facets 24",
        "3 girdle facet extras",
    ] {
        let tiers = [table.clone(), culet.clone(), row("G", "90", malformed)];
        assert_eq!(
            StandardGemCuts::try_from_database_angles(&tiers, 96),
            Err(DatabaseAnglesError::InvalidGirdleCount { row: 2 }),
        );
        assert_eq!(StandardGemCuts::from_database_angles(&tiers, 96), defaults);
        assert_eq!(
            StandardGemCuts::from_database_angles(&tiers[2..], 96),
            [] as [GpuFacetPlane; 0]
        );
    }
    for (count, spelling) in [
        (1, "1 girdle facet"),
        (96, "96 girdle facets"),
        (400, "400 girdle facets"),
    ] {
        let tiers = [table.clone(), culet.clone(), row("G", "90", spelling)];
        let planes = StandardGemCuts::try_from_database_angles(&tiers, 96).expect("valid count");
        assert_eq!(planes.len(), count + 2);
    }
}

#[test]
fn database_indices_preserve_sign_exponents_and_large_valid_gear_positions() {
    use crate::geometry::cuts::{DatabaseAnglesError, GearAngleError, MAX_GEAR_TEETH};

    let normals = |indices: &str, teeth| {
        StandardGemCuts::try_from_database_angles(&[row("G", "90", indices)], teeth)
            .expect("valid gear positions")
    };
    assert_eq!(
        normals("-12, 1e-3, 96-12-24", 96),
        normals("84 0.001 0 12 24", 96)
    );
    let large = normals("15000001 -15000001", MAX_GEAR_TEETH);
    for plane in large {
        let [x, y, z] = plane.normal;
        assert!(x.is_finite() && y.is_finite() && z.is_finite());
        assert!((x.mul_add(x, y.mul_add(y, z * z)) - 1.0).abs() <= 2.0 * f32::EPSILON);
    }
    for invalid in ["1e38", "-1e38", "1e308", "4503599627370496"] {
        let rows = [row("G", "90", invalid)];
        assert_eq!(
            StandardGemCuts::try_from_database_angles(&rows, 96),
            Err(DatabaseAnglesError::Index {
                row: 0,
                source: GearAngleError::IndexPrecision
            }),
        );
        assert_eq!(
            StandardGemCuts::from_database_angles(&rows, 96),
            [] as [GpuFacetPlane; 0]
        );
    }
    assert!(matches!(
        StandardGemCuts::try_from_database_angles(&[row("C1", "1e999", "12")], 96),
        Err(DatabaseAnglesError::InvalidAngle { row: 0 }),
    ));
}
