use glam::{DVec3, Vec3};

/// `true` when a tier at `angle_deg` sits on the crown side (its facet normal
/// points up), `false` for the pavilion side.
///
/// The one side rule every plane builder shares
/// (`StandardGemCuts::from_asc_schedule`, the meet solver's `tier_sides`, and
/// `pleochroma-solid`'s facet map).
///
/// Decided from the angle's sign ALONE: a positive angle is crown, a negative one
/// pavilion, and a zero angle is crown (the table) unless it is a sign-negative
/// zero (the culet). The `GemCAD` manual states the culet as angle `0` with a
/// negative distance ("This number will be positive unless the facet is a culet
/// (0° pavilion) facet", Windows manual p.21);
/// `pleochroma_formats::asc::parse_asc` turns that into a sign-negative zero
/// angle, and the editor authors culets as `-0.0`.
///
/// File order is never consulted: an unsigned zero must not inherit a neighbouring
/// tier's side, since the sign of a zero is the only way to tell a culet from a
/// table.
///
/// A NaN angle fails every comparison and is classified pavilion (`false`);
/// parsers reject non-finite angles.
#[must_use]
pub const fn tier_is_crown_side(angle_deg: f64) -> bool {
    angle_deg > 0.0 || (angle_deg == 0.0 && !angle_deg.is_sign_negative())
}

/// A facet plane in the `n . x + d <= 0` (origin-interior) half-space convention,
/// `#[repr(C)]` so it can be uploaded to the GPU verbatim.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GpuFacetPlane {
    /// Outward unit normal `n` of the facet (unit length is required by every
    /// consumer; [`GpuFacetPlane::try_new`] normalises it).
    pub normal: [f32; 3],
    /// Offset `d` in `n . x + d <= 0`: the negated distance of the plane from the
    /// origin along `normal`, negative when the origin is inside.
    pub d: f32,
}

/// Invalid coefficients supplied to [`GpuFacetPlane::try_new`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FacetPlaneError {
    /// At least one coefficient is NaN or infinite.
    NonFinite,
    /// The normal has no direction.
    ZeroNormal,
}

impl std::fmt::Display for FacetPlaneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NonFinite => "facet plane coefficients must be finite",
            Self::ZeroNormal => "facet plane normal must be nonzero",
        })
    }
}

impl std::error::Error for FacetPlaneError {}

impl GpuFacetPlane {
    /// Builds a plane from a CONSTANT normal and offset, normalizing `normal`
    /// first.
    ///
    /// Crate-private on purpose: the one public entry is
    /// [`Self::try_new`], which returns a typed error. This form is for inputs
    /// that are valid by construction, the constant tiers of the standard cuts
    /// (`StandardGemCuts::standard_round_brilliant`, `emerald_cut`) and the fixed
    /// planes of this crate's own tests. A test builds every standard cut and
    /// checks that each plane has a finite unit normal that `try_new` accepts.
    /// Every input that comes from a file, a design or a caller goes through
    /// [`Self::try_new`].
    ///
    /// `d` is the offset along the **unit** normal.
    #[must_use]
    pub(crate) fn new(normal: Vec3, d: f32) -> Self {
        Self::try_new(normal, d).unwrap_or(Self {
            normal: [f32::NAN; 3],
            d,
        })
    }

    /// Normalizes a finite normal while preserving the offset in unit-normal
    /// distance units.
    ///
    /// # Errors
    ///
    /// A zero normal or any non-finite coefficient is rejected.
    pub fn try_new(normal: Vec3, d: f32) -> Result<Self, FacetPlaneError> {
        if !normal.is_finite() || !d.is_finite() {
            return Err(FacetPlaneError::NonFinite);
        }
        let wide = normal.as_dvec3();
        let scale = wide.abs().max_element();
        if scale == 0.0 {
            return Err(FacetPlaneError::ZeroNormal);
        }
        // Keep the existing f32 rounding for ordinary directions. In this
        // interval the largest square and their sum are far from range limits.
        let n = if (0.5..=1.0).contains(&scale) {
            normal.normalize()
        } else {
            (wide / scale).normalize().as_vec3()
        };
        Ok(Self {
            normal: n.to_array(),
            d,
        })
    }

    /// Converts a whole arrangement of `n . x <= m` half-spaces (the design's plane form) to
    /// tracer planes, `d = -m` narrowed to `f32`.
    ///
    /// All or none: the first plane that [`Self::try_new`] refuses (a zero or non-finite normal,
    /// an offset beyond `f32`) is the error, because dropping one plane would let the tracer
    /// measure a different stone.
    ///
    /// # Errors
    ///
    /// [`FacetPlaneError`] of the first refused plane.
    pub fn try_from_halfspaces_f64(planes: &[(DVec3, f64)]) -> Result<Vec<Self>, FacetPlaneError> {
        planes
            .iter()
            .map(|&(normal, m)| Self::try_new(normal.as_vec3(), crate::cast::f64_to_f32(-m)))
            .collect()
    }

    /// Converts to the `n . x <= m` half-space convention used by
    /// [`super::stone_metrics::measure_solid`] and
    /// [`super::stone_metrics::build_solid_mesh`], widening to `f64`.
    ///
    /// This crate has two conventions for the same plane: the GPU/tracer and
    /// `GemPolyhedron::from_planes` inputs use `n . x + d <= 0` with `d < 0`
    /// (origin strictly interior); the SIMD feasibility scan uses `n . x <=
    /// m` with `m` the positive offset along the outward normal, i.e.
    /// `m = -d`. This is the sign flip between them, so callers can hand the
    /// same planes to either path.
    #[must_use]
    pub fn to_halfspace_f64(self) -> (DVec3, f64) {
        (
            DVec3::new(
                f64::from(self.normal[0]),
                f64::from(self.normal[1]),
                f64::from(self.normal[2]),
            ),
            -f64::from(self.d),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The side comes from the sign alone, including the sign of a zero.
    #[test]
    fn tier_is_crown_side_reads_the_sign_of_zero() {
        assert!(tier_is_crown_side(41.0));
        assert!(tier_is_crown_side(90.0));
        assert!(tier_is_crown_side(0.0), "a positive zero is the table");
        assert!(
            !tier_is_crown_side(-0.0),
            "a sign-negative zero is the culet"
        );
        assert!(!tier_is_crown_side(-41.0));
        assert!(!tier_is_crown_side(-90.0));
        assert!(!tier_is_crown_side(f64::NAN));
    }

    /// The constant-input constructor agrees bit for bit with
    /// the public typed entry for every direction the crate builds from constants.
    #[test]
    fn the_constant_constructor_equals_try_new_for_valid_directions() {
        for normal in [
            Vec3::X,
            Vec3::NEG_Y,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.3, 0.9, -0.1),
            Vec3::new(2.0, -4.0, 8.0),
        ] {
            let constant = GpuFacetPlane::new(normal, -0.5);
            assert_eq!(
                Ok(constant),
                GpuFacetPlane::try_new(normal, -0.5),
                "{normal:?}"
            );
        }
    }

    /// The public entry returns a typed error for a degenerate
    /// plane and never a plane with a NaN normal.
    #[test]
    fn a_degenerate_plane_is_a_typed_error_at_the_public_entry() {
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::ZERO, -1.0),
            Err(FacetPlaneError::ZeroNormal)
        );
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::NAN, -1.0),
            Err(FacetPlaneError::NonFinite)
        );
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::X, f32::INFINITY),
            Err(FacetPlaneError::NonFinite)
        );
    }

    /// The whole-arrangement conversion is all or none and keeps the
    /// `d = -m` convention of [`GpuFacetPlane::to_halfspace_f64`].
    #[test]
    fn the_arrangement_conversion_is_all_or_none() {
        let good = (DVec3::Y, 0.5);
        let planes = GpuFacetPlane::try_from_halfspaces_f64(&[good, (DVec3::X, 2.0)])
            .expect("valid half-spaces");
        assert_eq!(planes.len(), 2);
        let (n, m) = planes[0].to_halfspace_f64();
        assert!((n - DVec3::Y).length() < 1e-12 && (m - 0.5).abs() < 1e-12);
        assert_eq!(
            GpuFacetPlane::try_from_halfspaces_f64(&[good, (DVec3::ZERO, 1.0)]),
            Err(FacetPlaneError::ZeroNormal)
        );
        assert_eq!(
            GpuFacetPlane::try_from_halfspaces_f64(&[good, (DVec3::NAN, 1.0)]),
            Err(FacetPlaneError::NonFinite)
        );
        assert_eq!(
            GpuFacetPlane::try_from_halfspaces_f64(&[good, (DVec3::Y, f64::MAX)]),
            Err(FacetPlaneError::NonFinite)
        );
    }

    /// `new` normalises the normal and leaves `d` as given.
    #[test]
    fn new_normalises_the_normal_and_keeps_d() {
        let plane = GpuFacetPlane::new(Vec3::new(2.0, 0.0, 0.0), -1.0);
        assert_eq!(plane.normal, [1.0, 0.0, 0.0]);
        assert_eq!(plane.d, -1.0);
    }

    #[test]
    fn plane_normalization_spans_the_f32_exponents() {
        let expected = DVec3::new(1.0, -2.0, 3.0) / 14.0_f64.sqrt();
        let normal = Vec3::new(0.25, -0.5, 0.75);
        let ordinary = GpuFacetPlane::try_new(normal, -0.75).expect("valid direction");
        assert_eq!(ordinary.normal, normal.normalize().to_array());
        for exponent in -149..=125 {
            let scale = crate::cast::f64_to_f32(2.0_f64.powi(exponent));
            let plane = GpuFacetPlane::try_new(Vec3::new(scale, -2.0 * scale, 3.0 * scale), -0.75)
                .expect("finite representable direction");
            let direction = Vec3::from_array(plane.normal).as_dvec3();
            assert!(
                (direction - expected).length() <= 2.0 * f64::from(f32::EPSILON),
                "exponent {exponent}: {direction:?}"
            );
            assert_eq!(plane.d, -0.75);
        }
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::ZERO, 0.0),
            Err(FacetPlaneError::ZeroNormal)
        );
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::splat(f32::INFINITY), 0.0),
            Err(FacetPlaneError::NonFinite)
        );
        assert_eq!(
            GpuFacetPlane::try_new(Vec3::Y, f32::NAN),
            Err(FacetPlaneError::NonFinite)
        );
    }

    /// Locks in that `to_halfspace_f64` inverts `from_asc_schedule`'s
    /// `d = -mast.abs()` convention (expect `m = mast`). A wrong sign would
    /// silently mirror the solid through the origin -- vertices and faces
    /// would still all close, so only comparing against the known mast value
    /// catches it.
    #[test]
    fn to_halfspace_f64_inverts_the_gpu_facet_plane_sign_convention() {
        let mast = 0.6_f32;
        let plane = GpuFacetPlane::new(Vec3::Y, -mast);
        let (n, m) = plane.to_halfspace_f64();
        assert!((n - DVec3::Y).length() < 1e-12);
        assert!((m - f64::from(mast)).abs() < 1e-12);
    }

    /// A TOML round trip of a plane returns an equal plane. `serde_json` is not a dependency of
    /// this crate, so `toml` (a regular dependency) carries the struct.
    #[cfg(feature = "serde")]
    #[test]
    fn a_plane_survives_a_serde_round_trip() {
        for plane in [
            GpuFacetPlane::new(Vec3::Y, -0.6),
            GpuFacetPlane::new(Vec3::new(1.0, -2.0, 0.5), -0.85),
        ] {
            let text = toml::to_string(&plane).expect("a plane serialises to TOML");
            let back: GpuFacetPlane = toml::from_str(&text).expect("the TOML text parses back");
            assert_eq!(back, plane, "{text}");
        }
    }
}
