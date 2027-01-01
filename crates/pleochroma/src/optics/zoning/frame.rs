//! The zone frame: a rigid transform between the zone frame and the frame of the segments.

use glam::{DQuat, DVec3};

/// A rigid transform: rotate by `rotation`, then add `translation` (millimetres).
///
/// `ZoneFrame::point(p) = rotation * p + translation`, the same convention as the rig `Rigid`
/// in `pleochroma-cut-core` (whose rotation vector converts with
/// [`ZoneFrame::from_rotation_vector`]).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ZoneFrame {
    /// Unit quaternion.
    pub rotation: DQuat,
    /// Translation in millimetres.
    pub translation: DVec3,
}

impl ZoneFrame {
    /// No rotation, no translation.
    pub const IDENTITY: Self = Self {
        rotation: DQuat::IDENTITY,
        translation: DVec3::ZERO,
    };

    /// The frame of zones that follow the crystal axis `c_axis` (a line in the stone frame,
    /// `+Y` the table normal): the zones' own `+Y` goes onto the axis, and their `+X` stays in
    /// the girdle plane.
    ///
    /// The turn about the axis is fixed so that a boundary in the zones' `x = 0` plane (an
    /// Ametrine split) contains both the axis and the table normal, so it runs along the axis
    /// when seen face up. The smallest turn would lay that boundary flat for an axis along `X`,
    /// and the two halves would blend face up.
    ///
    /// The sign of the line does not matter, a vector that is not a usable direction gives the
    /// table normal, and an axis through the table is the identity, exactly.
    #[must_use]
    pub fn along_axis(c_axis: DVec3) -> Self {
        // The same snap `CrystalAxis` uses, so "through the table" means the same here.
        const SNAP: f64 = 1e-12;
        if !c_axis.is_finite() || c_axis.length_squared() == 0.0 {
            return Self::IDENTITY;
        }
        // The canonical line of `CrystalAxis`: the upper hemisphere, and for an axis in the
        // girdle plane the azimuth folded into `[0, 180)`, so both signs give the same frame.
        let n = c_axis.normalize();
        let n = if n.y < 0.0 { -n } else { n };
        let flat = n.y.abs() < SNAP;
        let n = if flat && (n.z < -SNAP || (n.z.abs() < SNAP && n.x < 0.0)) {
            -n
        } else {
            n
        };
        let across = DVec3::Y.cross(n);
        if across.length() < SNAP {
            return Self::IDENTITY;
        }
        let x = across.normalize();
        let z = x.cross(n);
        Self {
            rotation: DQuat::from_mat3(&glam::DMat3::from_cols(x, n, z)).normalize(),
            translation: DVec3::ZERO,
        }
    }

    /// From a rotation vector (axis times angle, radians) and a translation, the layout the
    /// rig `Rigid` stores.
    #[must_use]
    pub fn from_rotation_vector(rotation_vector: [f64; 3], translation: [f64; 3]) -> Self {
        Self {
            rotation: DQuat::from_scaled_axis(DVec3::from_array(rotation_vector)),
            translation: DVec3::from_array(translation),
        }
    }

    /// A point of the inner frame in the outer frame.
    #[must_use]
    pub fn point(&self, p: DVec3) -> DVec3 {
        self.rotation * p + self.translation
    }

    /// A direction of the inner frame in the outer frame.
    #[must_use]
    pub fn direction(&self, d: DVec3) -> DVec3 {
        self.rotation * d
    }

    /// A point of the outer frame in the inner frame.
    #[must_use]
    pub fn inverse_point(&self, p: DVec3) -> DVec3 {
        self.rotation.inverse() * (p - self.translation)
    }

    /// The inverse transform.
    #[must_use]
    pub fn inverse(&self) -> Self {
        let rotation = self.rotation.inverse();
        Self {
            rotation,
            translation: -(rotation * self.translation),
        }
    }

    /// `self` after `inner`: `compose(a, b).point(p) == a.point(b.point(p))`.
    #[must_use]
    pub fn compose(&self, inner: &Self) -> Self {
        Self {
            rotation: (self.rotation * inner.rotation).normalize(),
            translation: self.rotation * inner.translation + self.translation,
        }
    }
}

impl Default for ZoneFrame {
    fn default() -> Self {
        Self::IDENTITY
    }
}
