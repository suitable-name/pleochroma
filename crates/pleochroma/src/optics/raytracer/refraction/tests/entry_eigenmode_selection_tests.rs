//! [`entry_eigenmode_selection`]'s polarization-weighted probability and eigenmode
//! azimuth.

use super::*;

/// Unpolarized (and negligibly-polarized) light must reduce EXACTLY to a
/// blanket 50/50 -- i.e. `entry_eigenmode_selection` returns `None`, telling
/// callers to skip both the weighted draw and the eigenmode projection.
#[test]
fn unpolarized_light_returns_none() {
    let c_axis = Vec3::Y;
    let current_plane_normal = Vec3::X;
    let k_hat = Vec3::NEG_Z;
    let stokes = StokesVector::unpolarized(1.0);
    assert!(
        entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes).is_none(),
        "unpolarized light must not be weighted -- it must fall back to flat 50/50"
    );
}

/// A degenerate plane of incidence (near-normal incidence, `current_plane_normal`
/// near zero) must also fall back to `None` regardless of polarization -- there is
/// no well-defined frame to express `psi_o` in.
#[test]
fn degenerate_plane_of_incidence_returns_none() {
    let c_axis = Vec3::Y;
    let current_plane_normal = Vec3::ZERO;
    let k_hat = Vec3::NEG_Z;
    let stokes = StokesVector::new(1.0, 1.0, 0.0, 0.0);
    assert!(entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes).is_none());
}

/// Light fully linearly polarized EXACTLY along the ordinary eigenaxis must select
/// the ordinary mode with probability 1 (`p_o == 1.0`), and its doubled azimuth
/// must be `(cos, sin) == (1, 0)` (`psi_o == 0` in this frame by construction).
#[test]
fn fully_polarized_along_ordinary_axis_gives_p_o_one() {
    let c_axis = Vec3::Y;
    let k_hat = Vec3::NEG_Z;
    // Ordinary eigenaxis for this (k_hat, c_axis) pair is `k_hat x c_axis`,
    // normalized -- here that's exactly +X (see `ordinary_eigen_polarization`'s
    // doc comment). Using it directly as `current_plane_normal` (the Stokes
    // frame's own s_axis) makes psi_o == 0 in this frame by construction.
    let current_plane_normal = Vec3::X;
    let stokes = StokesVector::new(1.0, 1.0, 0.0, 0.0); // fully linear along s_axis
    let (p_o, cos_2psi_o, sin_2psi_o) =
        entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes)
            .expect("polarized light with a well-defined frame must select Some");
    assert!((p_o - 1.0).abs() < 1e-4, "p_o should be ~1.0, got {p_o}");
    assert!((cos_2psi_o - 1.0).abs() < 1e-4, "got {cos_2psi_o}");
    assert!(sin_2psi_o.abs() < 1e-4, "got {sin_2psi_o}");
}

/// Light fully linearly polarized PERPENDICULAR to the ordinary eigenaxis (i.e.
/// along the extraordinary one) must select the ordinary mode with probability 0.
#[test]
fn fully_polarized_along_extraordinary_axis_gives_p_o_zero() {
    let c_axis = Vec3::Y;
    let k_hat = Vec3::NEG_Z;
    let current_plane_normal = Vec3::X;
    let stokes = StokesVector::new(1.0, -1.0, 0.0, 0.0); // fully linear along p_axis
    let (p_o, ..) = entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes)
        .expect("polarized light with a well-defined frame must select Some");
    assert!(p_o.abs() < 1e-4, "p_o should be ~0.0, got {p_o}");
}
