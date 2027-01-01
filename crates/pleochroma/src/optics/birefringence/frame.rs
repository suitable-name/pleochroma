//! The full crystal frame of a biaxial material.
//!
//! The second principal direction (`alpha`) beside the `gamma` axis, and the framed
//! constructors of [`BiaxialIndicatrix`] and [`AbsorptionTensor3`] that take it.
//!
//! Without a stated alpha direction, the frame is completed from `gamma` alone with
//! `stable_orthonormal_basis`. The constructors here are used when `GemMaterial::alpha_axis`
//! is `Some`.

use super::{
    absorption_tensor::AbsorptionTensor3, biaxial::BiaxialIndicatrix,
    helpers::stable_orthonormal_basis,
};
use glam::{Mat3, Vec3};

/// The alpha direction for a gamma axis turned by `turn_deg` about it.
///
/// Turn `0.0` is exactly the alpha direction of the gamma-only completion
/// (`stable_orthonormal_basis(gamma).0`, as used by `BiaxialIndicatrix::from_gamma_axis`).
/// A positive turn is a right-handed rotation about `gamma`. A turn of 180 degrees gives
/// the negated vector, the same line, since the indicatrix is symmetric under `alpha -> -alpha`.
///
/// `gamma` need not be normalised; the result is a unit vector perpendicular to it.
#[must_use]
pub fn alpha_axis_from_turn(gamma: Vec3, turn_deg: f32) -> Vec3 {
    let g = gamma.normalize_or_zero();
    let (alpha0, _) = stable_orthonormal_basis(g);
    if turn_deg == 0.0 {
        // The exact completion, no rotation arithmetic (`x * 1 + y * 0` could turn a
        // `-0.0` component into `0.0`).
        return alpha0;
    }
    let (sin, cos) = turn_deg.to_radians().sin_cos();
    // Rodrigues' rotation of `alpha0` about the unit axis `g`.
    let rotated = alpha0 * cos + g.cross(alpha0) * sin + g * (g.dot(alpha0) * (1.0 - cos));
    rotated.normalize_or_zero()
}

/// The turn in degrees, 0 to 180, that [`alpha_axis_from_turn`] needs for the line `alpha` about
/// `gamma`.
///
/// 0 when `alpha` has no part across `gamma`, and for a zero `gamma`.
#[must_use]
pub fn turn_of_alpha_axis(gamma: Vec3, alpha: Vec3) -> f32 {
    let g = gamma.normalize_or_zero();
    if g == Vec3::ZERO {
        return 0.0;
    }
    let zero = alpha_axis_from_turn(gamma, 0.0);
    let across = alpha - g * g.dot(alpha);
    if across.length_squared() <= 1e-10 {
        return 0.0;
    }
    g.cross(zero)
        .dot(across)
        .atan2(zero.dot(across))
        .to_degrees()
        .rem_euclid(180.0)
}

/// The orthonormal frame columns `(alpha, beta, gamma)` for a gamma axis and a requested
/// alpha direction.
///
/// An `alpha_axis` that is already unit and perpendicular to `gamma_axis` (within `1e-6`, as
/// [`alpha_axis_from_turn`] returns) is used as given. Anything else is projected
/// perpendicular to gamma and renormalised, so a stale direction still yields an orthonormal
/// frame. A request parallel to gamma, or zero, falls back to the gamma-only completion.
/// Beta is `gamma x alpha`, as in `stable_orthonormal_basis`.
fn framed_axes(gamma_axis: Vec3, alpha_axis: Vec3) -> Mat3 {
    let g = gamma_axis.normalize_or_zero();
    let along = g.dot(alpha_axis);
    let alpha = if along.abs() < 1e-6 && (alpha_axis.length_squared() - 1.0).abs() < 1e-6 {
        alpha_axis
    } else {
        let projected = alpha_axis - g * along;
        if projected.length_squared() > 1e-10 {
            projected.normalize()
        } else {
            stable_orthonormal_basis(g).0
        }
    };
    Mat3::from_cols(alpha, g.cross(alpha), g)
}

impl BiaxialIndicatrix {
    /// Builds a biaxial indicatrix in the full crystal frame, from the three principal
    /// indices, the `n_gamma` axis and the `n_alpha` direction. The counterpart of
    /// [`Self::from_gamma_axis`] for a material that states its second direction.
    #[must_use]
    pub fn from_frame(
        n_alpha: f32,
        n_beta: f32,
        n_gamma: f32,
        gamma_axis: Vec3,
        alpha_axis: Vec3,
    ) -> Self {
        Self::new(
            n_alpha,
            n_beta,
            n_gamma,
            framed_axes(gamma_axis, alpha_axis),
        )
    }

    /// [`Self::from_frame`] when `alpha_axis` is `Some`, else exactly
    /// [`Self::from_gamma_axis`].
    #[must_use]
    pub fn from_oriented_frame(
        n_alpha: f32,
        n_beta: f32,
        n_gamma: f32,
        gamma_axis: Vec3,
        alpha_axis: Option<Vec3>,
    ) -> Self {
        alpha_axis.map_or_else(
            || Self::from_gamma_axis(n_alpha, n_beta, n_gamma, gamma_axis),
            |alpha| Self::from_frame(n_alpha, n_beta, n_gamma, gamma_axis, alpha),
        )
    }
}

impl AbsorptionTensor3 {
    /// [`Self::biaxial`] with the alpha principal axis given rather than completed from
    /// gamma. The frame comes from the same `framed_axes` as [`BiaxialIndicatrix::from_frame`],
    /// so the tensor and index frames stay identical, which the eigenmodes depend on.
    #[must_use]
    pub fn biaxial_framed(
        alpha: f32,
        beta: f32,
        gamma: f32,
        gamma_axis: Vec3,
        alpha_axis: Vec3,
    ) -> Self {
        Self {
            alpha: Vec3::new(alpha, beta, gamma),
            axes: framed_axes(gamma_axis, alpha_axis),
        }
    }

    /// [`Self::biaxial_framed`] when `alpha_axis` is `Some`, else exactly
    /// [`Self::biaxial`].
    #[must_use]
    pub fn biaxial_oriented(
        alpha: f32,
        beta: f32,
        gamma: f32,
        gamma_axis: Vec3,
        alpha_axis: Option<Vec3>,
    ) -> Self {
        alpha_axis.map_or_else(
            || Self::biaxial(alpha, beta, gamma, gamma_axis),
            |a| Self::biaxial_framed(alpha, beta, gamma, gamma_axis, a),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_read_back_from_its_axis() {
        for gamma in [Vec3::Y, Vec3::X, Vec3::new(1.0, 1.0, 0.5)] {
            for turn in [0.0_f32, 30.0, 90.0, 135.0, 179.0] {
                let alpha = alpha_axis_from_turn(gamma, turn);
                for line in [alpha, -alpha] {
                    let read = turn_of_alpha_axis(gamma, line);
                    // The line 0 may read as a value near 180.
                    let gap = (read - turn).abs();
                    assert!(
                        gap.min(180.0 - gap) < 1e-3,
                        "{gamma:?} at {turn}: {read}"
                    );
                }
            }
        }
        for (gamma, alpha) in [
            (Vec3::Y, Vec3::Y),
            (Vec3::Y, Vec3::ZERO),
            (Vec3::ZERO, Vec3::X),
        ] {
            assert_eq!(turn_of_alpha_axis(gamma, alpha).to_bits(), 0.0_f32.to_bits());
        }
    }
}
