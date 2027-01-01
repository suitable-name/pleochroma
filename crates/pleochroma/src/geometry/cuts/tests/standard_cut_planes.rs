//! The standard cuts build their planes from constants with the
//! crate-private constructor; this pins that every such plane is valid.

use glam::Vec3;

use crate::geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane};

/// Every plane of `planes` has a finite unit normal and a finite offset, and the public typed
/// entry accepts that normal and returns the same plane (to the rounding of a second
/// normalization).
fn assert_valid_planes(label: &str, planes: &[GpuFacetPlane]) {
    assert!(!planes.is_empty(), "{label}: no planes");
    for (index, plane) in planes.iter().enumerate() {
        let normal = Vec3::from_array(plane.normal);
        assert!(
            normal.is_finite() && plane.d.is_finite(),
            "{label}[{index}]: {plane:?}"
        );
        assert!(
            (normal.length() - 1.0).abs() < 1e-6,
            "{label}[{index}]: length {}",
            normal.length()
        );
        let typed = GpuFacetPlane::try_new(normal, plane.d)
            .unwrap_or_else(|error| panic!("{label}[{index}]: try_new refused {plane:?}: {error}"));
        assert_eq!(typed.d, plane.d, "{label}[{index}]");
        assert!(
            (Vec3::from_array(typed.normal) - normal)
                .abs()
                .max_element()
                < 1e-6,
            "{label}[{index}]: {typed:?} vs {plane:?}"
        );
    }
}

/// The round brilliant (74 planes) and the emerald cut, both built from
/// constants, hold only valid planes, so the crate-private constructor never hides a NaN normal.
#[test]
fn every_standard_cut_plane_is_valid_and_accepted_by_try_new() {
    let round = StandardGemCuts::standard_round_brilliant();
    assert_eq!(round.len(), 74);
    assert_valid_planes("round brilliant", &round);
    let emerald = StandardGemCuts::emerald_cut();
    assert_eq!(emerald.len(), 34);
    assert_valid_planes("emerald", &emerald);
}
