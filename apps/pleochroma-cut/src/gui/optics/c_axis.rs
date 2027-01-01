//! Angle -> vector conversion for the Stone tab's crystal-axis orientation
//! override.
//!
//! `GemMaterial::c_axis` is a raw `Vec3`, but a *direction* only has two degrees of
//! freedom -- three free `f32` sliders would over-parameterize it and admit invalid
//! states (zero-length, non-unit). So the Stone tab drags two angles instead,
//! like the light-position controls (`light_yaw_deg`/`light_pitch_deg`):
//!
//! - `tilt_deg` (theta): angle from the table normal (`+Y`), 0-90 degrees -- how
//!   lapidaries describe a cut-orientation choice (see the Tourmaline and Aquamarine
//!   `c_axis: Vec3::X` comments in `crates/pleochroma/src/optics/materials/`).
//! - `azimuth_deg` (phi): rotation around `+Y`, 0-360 degrees.
//!
//! `c_axis = (sin(theta)*cos(phi), cos(theta), sin(theta)*sin(phi))`.
//!
//! The way back (angles from a direction) is the shared
//! `pleochroma_cut_core::CrystalAxis::from_direction`, used by the shared Crystal Axis rules.
//!
//! No Slint dependency: pure trigonometry, exercised directly by the unit tests without
//! a UI.

use glam::Vec3;

/// The direction for a tilt from `+Y` and an azimuth around it:
/// `(sin(theta)*cos(phi), cos(theta), sin(theta)*sin(phi))` (see the module doc).
///
/// The angles are not clamped: the Stone tab's sliders already limit them (0-90, 0-360),
/// and any real input gives a direction, so an out-of-range value from a hand-edited settings
/// file resolves to the direction the formula gives.
///
/// `tilt_deg = 0.0` gives `Vec3::Y` for any `azimuth_deg`, because `sin(0)` is exactly zero
/// and both X and Z terms vanish in `f32`. This is the default of most built-ins; those with the
/// axis in the table plane (e.g. Tourmaline, Aquamarine) default to `Vec3::X` (`tilt_deg = 90.0`,
/// `azimuth_deg = 0.0`, to within `f32` trig precision).
///
/// A thin wrapper over `pleochroma_cut_core::CrystalAxis::slider_direction`, the formula the
/// desktop, web and mobile UIs share. It is not canonicalised: storage and comparison use the
/// canonical form, so every slider position keeps its exact vector.
#[must_use]
pub fn angles_to_c_axis(tilt_deg: f32, azimuth_deg: f32) -> Vec3 {
    pleochroma_cut_core::CrystalAxis::slider_direction(tilt_deg, azimuth_deg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tilt_deg = 0.0` must reproduce the default `c_axis` of the built-ins whose axis is the
    /// table normal exactly, for any azimuth -- `sin(0.0.to_radians()) == 0.0`
    /// exactly in `f32`, so both X and Z terms are an exact `0.0 * anything == 0.0`, not merely
    /// close.
    #[test]
    fn tilt_zero_reproduces_default_y_axis_exactly_for_any_azimuth() {
        for azimuth_deg in [0.0, 45.0, 90.0, 123.4, 270.0, 359.9] {
            assert_eq!(
                angles_to_c_axis(0.0, azimuth_deg),
                Vec3::Y,
                "azimuth_deg={azimuth_deg}"
            );
        }
    }

    /// `tilt_deg = 90.0, azimuth_deg = 0.0` must reproduce the built-ins' in-plane
    /// `c_axis: Vec3::X` (Tourmaline, Aquamarine). Not bit-exact -- `90.0f32.to_radians()`
    /// approximates pi/2, so `cos(theta)` lands at roughly `-4.4e-7` -- but well within a tolerance
    /// many orders of magnitude tighter than anything visually or physically meaningful.
    #[test]
    fn tilt_ninety_azimuth_zero_matches_tourmaline_x_axis() {
        let axis = angles_to_c_axis(90.0, 0.0);
        assert!(
            (axis - Vec3::X).length() < 1e-6,
            "expected ~=Vec3::X, got {axis:?}"
        );
    }
}
