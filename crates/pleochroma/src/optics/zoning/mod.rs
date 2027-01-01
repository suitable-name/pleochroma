//! Color zoning: absorption that changes from place to place inside one stone or rough.
//!
//! A [`ZonedAbsorption`] is a base zone plus up to [`MAX_ZONES`] shaped zones. Each zone has its
//! own [`AbsorptionTensor`] in per-millimetre units ([`ZoneAbsorption`]). Later zones override
//! earlier ones where they overlap, and zone 0 (the base) fills everything else. Zones share the
//! refractive index, so path geometry is unchanged; only the optical depth of a straight
//! segment changes, from `alpha(lambda) * length` to `sum_z alpha_z(lambda) * length_z`.
//!
//! # Units and frames
//!
//! * All geometry (offsets, radii, axis points, mesh vertices, the softness width) is in
//!   millimetres in the zone's own frame. [`ZonedAbsorption::frame`] maps that frame into the
//!   frame of the segments you ask about (rough frame, then stone frame after
//!   [`ZonedAbsorption::transformed`]). A segment is always given in the OUTER frame.
//! * The tracer works in model units. Convert points to millimetres before calling the kernels,
//!   or use [`ZonedAbsorption::scaled`] to bring the geometry into model units. Absorption
//!   coefficients are per millimetre and `scaled` never touches them.
//!
//! # Contents
//!
//! * the zone types and [`ZonedAbsorption::validate`];
//! * path-length kernels: [`zone_lengths`] (f64 reference), [`zone_lengths_f32`] (the f32 twin
//!   whose operation order a WGSL port copies), and the reusable [`ZoneKernel`] /
//!   [`ZoneKernelF32`] that skip the per-call set-up;
//! * [`segment_optical_depth`], the optical depth of one straight segment.

#[cfg(test)]
mod alpha_tests;
#[cfg(test)]
mod band_validation_tests;
mod errors;
mod frame;
#[cfg(test)]
mod hand_computed_tests;
mod kernels;
mod mesh;
#[cfg(test)]
mod mesh_tests;
mod point;
#[cfg(test)]
mod point_tests;
#[cfg(test)]
mod softness_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod validate;
#[cfg(test)]
mod validation_tests;

pub use errors::{MeshProblem, ZoningError};
pub use frame::ZoneFrame;
#[cfg(test)]
pub(crate) use kernels::FLIGHT_GEOMETRY_PASSES;
/// The span cap is read only by the GPU backend's zoned tests.
#[cfg(all(test, feature = "gpu"))]
pub(crate) use kernels::SPAN_CAP;
pub use kernels::{
    ExportedKernel, ExportedZone, ZoneKernel, ZoneKernelF32, axis_reference, zone_lengths,
    zone_lengths_f32,
};
/// The kind constants and the subdivision count are read only by the GPU zone table's tests
/// (`renderer::buffers::zoning`).
#[cfg(test)]
pub(crate) use kernels::{K_CYL, K_HALF, K_NONE, K_PRISM, K_SECTOR, K_SLAB, SOFT_SUBDIV};
pub(crate) use kernels::{ProfilePanel, SegmentProfile};

use crate::optics::{
    absorption::AbsorptionTensor, birefringence::AbsorptionTensor3, materials::AbsorptionUnit,
    raytracer::spectral_absorption,
};
use glam::{DVec3, Vec3};

/// The most shaped zones (besides the base) a [`ZonedAbsorption`] may hold.
pub const MAX_ZONES: usize = 4;
/// The fewest sides of a [`ZoneShape::CoaxialPrism`].
pub const MIN_PRISM_SIDES: u32 = 3;
/// The most sides of a [`ZoneShape::CoaxialPrism`].
pub const MAX_PRISM_SIDES: u32 = 12;
/// The smallest nonzero boundary softness, mm: below it the reciprocal width overflows `f32`
/// arithmetic of the blend.
pub const MIN_SOFTNESS_MM: f32 = 1e-6;
/// The largest boundary softness, mm.
pub const MAX_SOFTNESS_MM: f32 = 1e3;
/// The most triangles a [`ZoneShape::MeshShell`] may hold. Shells are tested by brute force,
/// which is cheap at this size compared with building a BVH.
pub const MAX_MESH_TRIANGLES: usize = 512;

/// The geometry of one zone, in the zone frame ([`ZonedAbsorption::frame`]), millimetres.
///
/// Directions (`normal`, `axis_dir`) must be unit vectors ([`ZonedAbsorption::validate`]
/// checks; the kernels do not normalise).
///
/// "Inside" is where the zone applies:
///
/// * `HalfSpace`: `normal . p >= offset`;
/// * `Slab`: `offset_min <= normal . p <= offset_max`;
/// * `CoaxialCylinder`: `r_in <= r <= r_out`, `r` the distance from the axis (`r_in = 0` is a
///   solid rod, `r_in > 0` a tube wall); infinite along the axis;
/// * `CoaxialPrism`: the same with the regular `n_sides`-gon whose apothem (centre to side
///   distance) is the radius, so `r_in`/`r_out` are apothems; infinite along the axis. The
///   side normals point at angles `phase + 2 pi k / n_sides` about the axis, measured from
///   the reference direction of the axis (see below);
/// * `Sector`: the wedge swept counter-clockwise (about `axis_dir`) from `angle_from` to
///   `angle_to`, radians, measured from the reference direction of the axis; unbounded in
///   radius and along the axis. A span of `2 pi` is all space;
/// * `MeshShell`: the inside of the closed triangle shell.
///
/// The reference direction `u` of an axis is deterministic: take the world X axis (the Y axis
/// when `|axis_dir.x| > 0.9`), remove its component along `axis_dir`, normalise. The second
/// direction is `v = axis_dir x u`. Angles and `phase` are measured from `u` towards `v`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ZoneShape {
    /// Everything on the `normal` side of a plane (layers, bicolor).
    HalfSpace {
        /// Unit normal.
        normal: DVec3,
        /// Plane offset along the normal, mm.
        offset: f64,
    },
    /// The band between two parallel planes.
    Slab {
        /// Unit normal.
        normal: DVec3,
        /// Lower plane offset, mm.
        offset_min: f64,
        /// Upper plane offset, mm.
        offset_max: f64,
    },
    /// A round tube or rod around an axis (round watermelon).
    CoaxialCylinder {
        /// A point of the axis, mm.
        axis_point: DVec3,
        /// Unit axis direction.
        axis_dir: DVec3,
        /// Inner radius, mm (0 for a solid rod).
        r_in: f64,
        /// Outer radius, mm.
        r_out: f64,
    },
    /// A regular prism around an axis (trigonal or hexagonal watermelon, tourmaline).
    CoaxialPrism {
        /// A point of the axis, mm.
        axis_point: DVec3,
        /// Unit axis direction.
        axis_dir: DVec3,
        /// Number of sides, 3 to 12.
        n_sides: u32,
        /// Inner apothem, mm (0 for a solid prism).
        r_in: f64,
        /// Outer apothem, mm.
        r_out: f64,
        /// Angle of the first side normal from the reference direction, radians.
        phase: f64,
    },
    /// A wedge around an axis (ametrine, trapiche).
    Sector {
        /// A point of the axis, mm.
        axis_point: DVec3,
        /// Unit axis direction.
        axis_dir: DVec3,
        /// Start angle, radians.
        angle_from: f64,
        /// End angle, radians (greater than `angle_from`, at most a full turn later).
        angle_to: f64,
    },
    /// A freeform closed triangle shell (sharp edge only, f64 only).
    MeshShell {
        /// Vertex positions, mm.
        vertices: Vec<[f64; 3]>,
        /// Triangles as vertex indices, consistently wound (closed, watertight).
        triangles: Vec<[u32; 3]>,
    },
}

/// The absorption of one zone: a tensor of absorption bands in per-millimetre units.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ZoneAbsorption {
    /// Band sets per eigenmode, as for [`GemMaterial::absorption`](crate::optics::GemMaterial).
    pub tensor: AbsorptionTensor,
    /// Must be [`AbsorptionUnit::PerMm`] (zoned materials are always physical).
    pub unit: AbsorptionUnit,
}

/// How a pleochroic zone tensor is evaluated along a segment.
///
/// The assigned eigenmode's E-field direction and the host crystal axes, the inputs the tracer
/// gives `birefringence::assigned_mode_alpha` (see
/// `raytracer::absorption::channel_absorption_alphas_solved`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PleochroicMode {
    /// The assigned eigenmode's world-space E-field direction (unit).
    pub e_mode_hat: Vec3,
    /// The crystal's optical (gamma) axis (unit).
    pub c_axis: Vec3,
    /// The crystal's alpha axis (`GemMaterial::alpha_axis`) when the host states its second
    /// direction; only a biaxial tensor reads it. `None` is the gamma-only completion.
    pub alpha_axis: Option<Vec3>,
    /// Whether the host is biaxial. Only then is a zone tensor's `beta_ray` read, as in the
    /// tracer (`channel_tensors` in `raytracer::zoned`); on any other host it is ignored.
    pub is_biaxial: bool,
}

impl ZoneAbsorption {
    /// A per-millimetre zone absorption.
    #[must_use]
    pub const fn per_mm(tensor: AbsorptionTensor) -> Self {
        Self {
            tensor,
            unit: AbsorptionUnit::PerMm,
        }
    }

    /// The absorption coefficient at `lambda_nm`, per millimetre.
    ///
    /// * `mode == Some`: exactly the evaluation of the tracer (`channel_tensors` in
    ///   `raytracer::zoned`): `AbsorptionTensor3::{uniaxial, biaxial_oriented}(..., c_axis)`
    ///   then `.quadratic_form(e_mode_hat)`. The `beta_ray` is read only when
    ///   [`PleochroicMode::is_biaxial`] is set, and there is no `is_pleochroic` gate (a tensor
    ///   read from a file has `o_ray == e_ray` and no `beta_ray` when it is not pleochroic, see
    ///   `AbsorptionTensor::from_parts`, so it gives its `o_ray` sum).
    /// * `mode == None` and not pleochroic: the `o_ray` band sum.
    /// * `mode == None` and pleochroic: the orientation mean of the principal coefficients,
    ///   `(2 o + e) / 3` (no `beta_ray`) or `(o + beta + e) / 3`, the value for a randomly
    ///   oriented crystal or an unpolarised average; the host is not known, so a `beta_ray`
    ///   is always read. The tracer passes `Some`.
    ///
    /// Bands are evaluated in `f32`, like the tracer.
    #[must_use]
    pub fn alpha(&self, lambda_nm: f64, mode: Option<&PleochroicMode>) -> f64 {
        // The f32 rounding of the wavelength (a few hundred nm), without a cast.
        let lambda = DVec3::splat(lambda_nm).as_vec3().x;
        let tensor = &self.tensor;
        let o = spectral_absorption(&tensor.o_ray, lambda);
        let Some(m) = mode else {
            if !tensor.pleochroic() {
                return f64::from(o);
            }
            let e = spectral_absorption(&tensor.e_ray, lambda);
            let mean = tensor.beta_ray.as_ref().map_or_else(
                || 2.0f32.mul_add(o, e) / 3.0,
                |bands| (o + spectral_absorption(bands, lambda) + e) / 3.0,
            );
            return f64::from(mean);
        };
        let e = spectral_absorption(&tensor.e_ray, lambda);
        let beta = tensor
            .beta_ray
            .as_ref()
            .filter(|_| m.is_biaxial)
            .map(|bands| spectral_absorption(bands, lambda));
        let tensor3 = beta.map_or_else(
            || AbsorptionTensor3::uniaxial(o, e, m.c_axis),
            |b| AbsorptionTensor3::biaxial_oriented(o, b, e, m.c_axis, m.alpha_axis),
        );
        f64::from(tensor3.quadratic_form(m.e_mode_hat))
    }

    /// The tracer's branch for an isotropic-by-symmetry host (`!ctx.is_anisotropic`): the
    /// midpoint of the quadratic forms of the two eigen directions. For a non-pleochroic
    /// tensor this equals [`Self::alpha`].
    #[must_use]
    pub fn alpha_midpoint(
        &self,
        lambda_nm: f64,
        eigen_a: Vec3,
        eigen_b: Vec3,
        c_axis: Vec3,
    ) -> f64 {
        self.alpha_midpoint_oriented(lambda_nm, eigen_a, eigen_b, c_axis, None)
    }

    /// [`Self::alpha_midpoint`] for a host that states its second crystal direction
    /// (`alpha_axis`, the `n_alpha` axis of a biaxial tensor); `None` is exactly
    /// `alpha_midpoint`.
    #[must_use]
    pub fn alpha_midpoint_oriented(
        &self,
        lambda_nm: f64,
        eigen_a: Vec3,
        eigen_b: Vec3,
        c_axis: Vec3,
        alpha_axis: Option<Vec3>,
    ) -> f64 {
        let lambda = crate::cast::f64_to_f32(lambda_nm);
        let tensor = &self.tensor;
        let o = spectral_absorption(&tensor.o_ray, lambda);
        if !tensor.pleochroic() {
            return f64::from(o);
        }
        let e = spectral_absorption(&tensor.e_ray, lambda);
        let tensor3 = tensor
            .beta_ray
            .as_ref()
            .map(|bands| spectral_absorption(bands, lambda))
            .map_or_else(
                || AbsorptionTensor3::uniaxial(o, e, c_axis),
                |b| AbsorptionTensor3::biaxial_oriented(o, b, e, c_axis, alpha_axis),
            );
        f64::from(f32::midpoint(
            tensor3.quadratic_form(eigen_a),
            tensor3.quadratic_form(eigen_b),
        ))
    }

    fn validate(&self, zone: Option<usize>) -> Result<(), ZoningError> {
        if self.unit != AbsorptionUnit::PerMm {
            return Err(ZoningError::NotPerMm { zone });
        }
        let bad_band = |bands: &[crate::optics::absorption::AbsorptionBand]| {
            bands.iter().any(|b| {
                !(b.center_nm.is_finite()
                    && b.center_nm > 0.0
                    && b.width_nm.is_finite()
                    && b.width_nm > 0.0
                    && b.peak.is_finite()
                    && b.peak >= 0.0)
            })
        };
        let t = &self.tensor;
        if bad_band(&t.o_ray)
            || bad_band(&t.e_ray)
            || t.beta_ray.as_ref().is_some_and(|b| bad_band(b))
        {
            return Err(ZoningError::BadBands { zone });
        }
        Ok(())
    }
}

/// One shaped zone: where ([`ZoneShape`]) and what ([`ZoneAbsorption`]).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Zone {
    /// Where the zone applies.
    pub shape: ZoneShape,
    /// What the zone absorbs.
    pub absorption: ZoneAbsorption,
}

/// Color zoning of one stone or rough: a base zone plus ordered, overriding zones.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
pub struct ZonedAbsorption {
    /// Zone geometry frame relative to the stone or rough frame the segments are given in.
    pub frame: ZoneFrame,
    /// The outermost / default zone (zone index 0 in length arrays).
    pub base: ZoneAbsorption,
    /// Ordered zones (indices 1.. in length arrays); later ones override earlier ones.
    pub zones: Vec<Zone>,
    /// 0 for sharp boundaries; otherwise the width in mm of the smoothstep blend centred on
    /// each boundary. Must be 0 when a [`ZoneShape::MeshShell`] is present.
    pub boundary_softness_mm: f32,
    /// Whether the pattern follows the stone's Crystal Axis. The application then turns
    /// [`Self::frame`] onto the axis wherever it resolves the axis; the renderers never read
    /// this flag. Human-readable formats omit it when `false`, so existing files stay
    /// byte-identical; postcard always writes it. Declared last, as the custom `Serialize`
    /// below writes it last.
    #[cfg_attr(feature = "serde", serde(default))]
    pub follows_axis: bool,
}

#[cfg(feature = "serde")]
impl serde::Serialize for ZonedAbsorption {
    /// Field-by-field, like the derive, except that a human-readable format leaves out a
    /// `false` [`Self::follows_axis`]. A fixed-layout format (postcard) cannot omit a field, so
    /// it always writes it.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let with_flag = self.follows_axis || !serializer.is_human_readable();
        let mut state =
            serializer.serialize_struct("ZonedAbsorption", 4 + usize::from(with_flag))?;
        state.serialize_field("frame", &self.frame)?;
        state.serialize_field("base", &self.base)?;
        state.serialize_field("zones", &self.zones)?;
        state.serialize_field("boundary_softness_mm", &self.boundary_softness_mm)?;
        if with_flag {
            state.serialize_field("follows_axis", &self.follows_axis)?;
        }
        state.end()
    }
}

impl ZonedAbsorption {
    /// One zone (the base) and nothing else: identity frame, sharp, no shaped zones.
    #[must_use]
    pub const fn new(base: ZoneAbsorption) -> Self {
        Self {
            frame: ZoneFrame::IDENTITY,
            base,
            zones: Vec::new(),
            boundary_softness_mm: 0.0,
            follows_axis: false,
        }
    }

    /// The absorption of zone `index` in length-array order (0 is the base).
    #[must_use]
    pub fn zone_absorption(&self, index: usize) -> Option<&ZoneAbsorption> {
        if index == 0 {
            Some(&self.base)
        } else {
            self.zones.get(index - 1).map(|z| &z.absorption)
        }
    }

    /// Checks the zone count, finiteness, shape parameters, the closed and consistently
    /// wound mesh shells, the softness rule and the per-millimetre unit of every zone.
    ///
    /// The kernels assume this passed. They do not panic on a mesh shell whose triangle index is
    /// out of range (such a triangle is skipped), but their results are then unspecified.
    ///
    /// # Errors
    /// The first problem found, see [`ZoningError`].
    pub fn validate(&self) -> Result<(), ZoningError> {
        if self.zones.len() > MAX_ZONES {
            return Err(ZoningError::TooManyZones {
                count: self.zones.len(),
            });
        }
        let softness = self.boundary_softness_mm;
        if softness != 0.0 && !(MIN_SOFTNESS_MM..=MAX_SOFTNESS_MM).contains(&softness) {
            return Err(ZoningError::BadSoftness);
        }
        let q = self.frame.rotation;
        if !q.is_finite() || (q.length() - 1.0).abs() > 1e-6 || !self.frame.translation.is_finite()
        {
            return Err(ZoningError::BadFrame);
        }
        self.base.validate(None)?;
        for (i, zone) in self.zones.iter().enumerate() {
            zone.absorption.validate(Some(i + 1))?;
            zone.shape.validate(i + 1)?;
        }
        let has_mesh = self
            .zones
            .iter()
            .any(|z| matches!(z.shape, ZoneShape::MeshShell { .. }));
        if has_mesh && self.boundary_softness_mm > 0.0 {
            return Err(ZoningError::SoftMeshShell);
        }
        Ok(())
    }

    /// The same zoning expressed in a frame that sits `rigid` away: `rigid` maps the current
    /// outer frame (the rough frame) into the new one (the stone frame). Only the zone frame
    /// changes (`new = rigid o old`), so lengths of a segment moved by `rigid` are unchanged.
    #[must_use]
    pub fn transformed(&self, rigid: &ZoneFrame) -> Self {
        let mut out = self.clone();
        out.frame = rigid.compose(&self.frame);
        out
    }

    /// The same zoning with every length multiplied by `factor` (frame translation, offsets,
    /// radii, axis points, mesh vertices and the softness width). Library materials store their
    /// geometry for a unit-width stone and scale it by the stone width. Angles and the
    /// per-millimetre coefficients are unchanged.
    /// `factor` must be finite and positive ([`Self::validate`] catches the negative radii
    /// that a bad factor produces).
    #[must_use]
    pub fn scaled(&self, factor: f64) -> Self {
        debug_assert!(
            factor.is_finite() && factor > 0.0,
            "ZonedAbsorption::scaled needs a finite positive factor, got {factor}"
        );
        let mut out = self.clone();
        out.frame.translation *= factor;
        let softness = crate::cast::f64_to_f32(f64::from(self.boundary_softness_mm) * factor);
        out.boundary_softness_mm = softness;
        for zone in &mut out.zones {
            match &mut zone.shape {
                ZoneShape::HalfSpace { offset, .. } => *offset *= factor,
                ZoneShape::Slab {
                    offset_min,
                    offset_max,
                    ..
                } => {
                    *offset_min *= factor;
                    *offset_max *= factor;
                }
                ZoneShape::CoaxialCylinder {
                    axis_point,
                    r_in,
                    r_out,
                    ..
                }
                | ZoneShape::CoaxialPrism {
                    axis_point,
                    r_in,
                    r_out,
                    ..
                } => {
                    *axis_point *= factor;
                    *r_in *= factor;
                    *r_out *= factor;
                }
                ZoneShape::Sector { axis_point, .. } => *axis_point *= factor,
                ZoneShape::MeshShell { vertices, .. } => {
                    for v in vertices.iter_mut() {
                        for c in v.iter_mut() {
                            *c *= factor;
                        }
                    }
                }
            }
        }
        out
    }
}

/// The optical depth of the straight segment `from` to `to` (outer-frame points, in the
/// units of the zone geometry, mm): `sum_z alpha_z(lambda) * length_z`.
///
/// This is the isotropic / orientation-mean form, [`ZoneAbsorption::alpha`] with
/// `mode = None`. For a pleochroic tensor along a ray whose eigenmode is known use
/// [`segment_optical_depth_mode`].
///
/// This is the reference path: it builds a [`ZoneKernel`] per call. To query many segments build
/// the kernel once and pass its lengths to [`optical_depth_from_lengths`]; the tracer does.
#[must_use]
pub fn segment_optical_depth(z: &ZonedAbsorption, from: DVec3, to: DVec3, lambda_nm: f64) -> f64 {
    segment_optical_depth_mode(z, from, to, lambda_nm, None)
}

/// As [`segment_optical_depth`], with the pleochroic evaluation the tracer uses
/// (`mode = Some`, see [`ZoneAbsorption::alpha`]).
#[must_use]
pub fn segment_optical_depth_mode(
    z: &ZonedAbsorption,
    from: DVec3,
    to: DVec3,
    lambda_nm: f64,
    mode: Option<&PleochroicMode>,
) -> f64 {
    optical_depth_from_lengths(z, &zone_lengths(z, from, to), lambda_nm, mode)
}

/// `sum_z alpha_z(lambda) * lengths[z]` for lengths already computed (by [`ZoneKernel`], say).
#[must_use]
pub fn optical_depth_from_lengths(
    z: &ZonedAbsorption,
    lengths: &[f64; MAX_ZONES + 1],
    lambda_nm: f64,
    mode: Option<&PleochroicMode>,
) -> f64 {
    let mut depth = z.base.alpha(lambda_nm, mode) * lengths[0];
    for (i, zone) in z.zones.iter().take(MAX_ZONES).enumerate() {
        depth = f64::mul_add(
            zone.absorption.alpha(lambda_nm, mode),
            lengths[i + 1],
            depth,
        );
    }
    depth
}
