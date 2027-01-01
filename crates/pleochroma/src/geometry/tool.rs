//! Concave-facet tool volumes: the resolved primitives a stone is carved with.
//!
//! A concave (or "fantasy") facet is the surface a rotating or reciprocating
//! tool leaves behind. The kernel never sees a tier or a notation; it sees a
//! list of [`ToolPrimitive`]s, each a **convex** volume that is subtracted from
//! the flat stone. Convexity is what keeps ray intersection closed-form: every
//! primitive, swept or not, decomposes into a handful of convex pieces (ball,
//! cone frustum, wedge) whose union is itself convex, so the ray's interval
//! inside a tool is `[min c, max d]` over the pieces and no iterative solver is
//! needed.
//!
//! The layout is `repr(C)`, 80 bytes, 16-byte aligned and made only of
//! `u32`/`f32`, so it is [`bytemuck::Pod`] and mirrors the WGSL struct of the
//! same name byte for byte.

use crate::{cast::f64_to_f32, geometry::plane::GpuFacetPlane, optics::raytracer::camera::Ray};
use glam::Vec3;

mod interval;
mod pack;
mod piece;
mod prepared;
mod profile;

pub use pack::{
    GPU_MAX_TOOL_PRIMITIVES, TOOL_RECORD_VECS, pack_planes_and_tools, pack_tool_record,
    packed_entry_count,
};
use piece::{Piece, Pieces};
#[cfg(test)]
use prepared::reach;
pub use prepared::{PreparedTool, PreparedTools};
use profile::AxialProfile;

#[cfg(test)]
thread_local! {
    /// Test probe: how many times a tool decomposed into pieces on this thread.
    static PIECE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test probe: the number of piece decompositions this thread has built so far.
#[cfg(test)]
pub(crate) fn piece_builds() -> usize {
    PIECE_BUILDS.with(std::cell::Cell::get)
}

/// Upper bound on tool primitives in one stone.
///
/// One `pub const` so every validator and the shader loop bound agree. Each
/// index is one placement, not one tier; it also sizes the fixed boundary array
/// in `intersect_stone`, which is why that function never allocates.
pub const MAX_TOOL_PRIMITIVES: usize = 128;

/// Shape of a tool.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolKind {
    /// Sphere (`SPH`, a dimple).
    Ball = 0,
    /// Capped cylinder (`CYL`, and `CIR` as a short one).
    Cylinder = 1,
    /// Cone frustum (`CON`).
    Frustum = 2,
    /// Two frusta sharing a rim plane (`DSC`, a wheel with a bevelled rim).
    Bicone = 3,
}

impl TryFrom<u32> for ToolKind {
    type Error = u32;

    /// Decodes the wire/GPU value; an unknown value is returned as the error.
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Ball),
            1 => Ok(Self::Cylinder),
            2 => Ok(Self::Frustum),
            3 => Ok(Self::Bicone),
            other => Err(other),
        }
    }
}

/// How a tool moves while it cuts; the swept volume is what is subtracted.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolSweep {
    /// Pressed in without lateral motion.
    None = 0,
    /// Reciprocates along its own axis (Minkowski sum with an axial segment).
    AlongAxis = 1,
    /// Reciprocates across its axis along `sweep_dir` (Minkowski sum with a
    /// perpendicular segment).
    AcrossAxis = 2,
}

impl TryFrom<u32> for ToolSweep {
    type Error = u32;

    /// Decodes the wire/GPU value; an unknown value is returned as the error.
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::AlongAxis),
            2 => Ok(Self::AcrossAxis),
            other => Err(other),
        }
    }
}

/// A convex tool volume subtracted from the stone, in model units.
///
/// One primitive per placement. Its facet id is `planes.len() + k` where `k` is
/// its position in the slice, so the struct carries no facet bookkeeping.
///
/// `align(16)` matches the WGSL storage-buffer rule for a struct of `vec4`s, so a
/// host `&[ToolPrimitive]` uploads with no repacking (80 is a multiple of 16, so
/// the attribute adds no padding and `Pod` still holds).
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ToolPrimitive {
    /// `ToolKind as u32`: 0 ball, 1 capped cylinder, 2 cone frustum, 3 bicone.
    pub kind: u32,
    /// `ToolSweep as u32`: 0 none, 1 along `axis`, 2 across `axis`.
    pub sweep_kind: u32,
    /// Must be zero (keeps the GPU layout and the cache hash canonical). Stored under the key
    /// `_pad`, the name files written before the field was renamed carry.
    #[cfg_attr(feature = "serde", serde(rename = "_pad"))]
    pub pad: [u32; 2],
    /// Centre `xyz`; `w` = radius at the centre (ball, cylinder, bicone rim).
    pub origin: [f32; 4],
    /// Unit axis `xyz`; `w` = half-length along the axis (0 for a ball).
    pub axis: [f32; 4],
    /// `x` = radius at `-half_length`, `y` = radius at `+half_length`, `z` =
    /// sweep half-stroke, `w` = 0.
    pub profile: [f32; 4],
    /// Unit sweep direction `xyz` (read only when `sweep_kind == 2`), `w` = 0.
    pub sweep_dir: [f32; 4],
}

/// Why a [`ToolPrimitive`] failed [`ToolPrimitive::validate`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ToolPrimitiveError {
    /// Some float is NaN or infinite.
    NonFinite,
    /// A radius is negative, no radius is positive, or a length (half-length,
    /// half-stroke) is negative or, for a non-ball, zero.
    NonPositiveRadius,
    /// The axis, or the sweep direction when it is read, is not a unit vector
    /// to `1e-4` (or the sweep direction is not perpendicular to the axis).
    AxisNotUnit,
    /// `kind` is not a [`ToolKind`] value.
    UnknownKind(u32),
    /// `sweep_kind` is not a [`ToolSweep`] value.
    UnknownSweep(u32),
    /// A padding lane or a `w` lane that must be zero is not.
    PaddingNotZero,
    /// The radius lanes disagree for the kind: a lane the kind does not read
    /// differs from the radius it stands for, or a bicone's rim is smaller than
    /// the mean of its end radii (a non-convex shape).
    InconsistentRadii,
    /// The swept bounds cannot be represented in the GPU and CPU cutter geometry.
    UnrepresentableExtent,
}

impl std::fmt::Display for ToolPrimitiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFinite => f.write_str("tool primitive has a non-finite value"),
            Self::NonPositiveRadius => {
                f.write_str("tool primitive has an invalid radius or length")
            }
            Self::AxisNotUnit => f.write_str("tool primitive axis is not a unit vector"),
            Self::UnknownKind(k) => write!(f, "unknown tool kind {k}"),
            Self::UnknownSweep(k) => write!(f, "unknown tool sweep {k}"),
            Self::PaddingNotZero => f.write_str("tool primitive padding is not zero"),
            Self::InconsistentRadii => {
                f.write_str("tool primitive radius lanes are inconsistent for its kind")
            }
            Self::UnrepresentableExtent => {
                f.write_str("tool primitive extent exceeds the supported coordinates")
            }
        }
    }
}

impl std::error::Error for ToolPrimitiveError {}

/// The planes and tools that together bound a stone.
///
/// The single gate every "convex shortcut" tests via [`Self::is_convex`].
#[derive(Debug, Clone, Copy)]
pub struct StoneGeometry<'a> {
    /// The flat facets; `n . x + d <= 0` inside.
    pub planes: &'a [GpuFacetPlane],
    /// Convex volumes subtracted from the polyhedron the planes define.
    pub tools: &'a [ToolPrimitive],
}

impl<'a> StoneGeometry<'a> {
    /// A stone with no tools: every plane-only API wraps its slice in this.
    #[must_use]
    pub const fn planes_only(planes: &'a [GpuFacetPlane]) -> Self {
        Self { planes, tools: &[] }
    }

    /// `true` when there are no tools, i.e. the stone is the convex polyhedron.
    #[must_use]
    pub const fn is_convex(&self) -> bool {
        self.tools.is_empty()
    }

    /// Plane count plus tool count; tool `k` has facet id `planes.len() + k`.
    #[must_use]
    pub const fn facet_count(&self) -> usize {
        self.planes.len() + self.tools.len()
    }
}

impl ToolPrimitive {
    const fn base(
        kind: ToolKind,
        centre: Vec3,
        axis: Vec3,
        rim: f32,
        half_length: f32,
        r: [f32; 2],
    ) -> Self {
        Self {
            kind: kind as u32,
            sweep_kind: ToolSweep::None as u32,
            pad: [0; 2],
            origin: [centre.x, centre.y, centre.z, rim],
            axis: [axis.x, axis.y, axis.z, half_length],
            profile: [r[0], r[1], 0.0, 0.0],
            sweep_dir: [0.0; 4],
        }
    }

    /// A sphere. Its axis is `+Z` so an along-axis sweep has a direction.
    #[must_use]
    pub const fn ball(centre: Vec3, radius: f32) -> Self {
        Self::base(
            ToolKind::Ball,
            centre,
            Vec3::Z,
            radius,
            0.0,
            [radius, radius],
        )
    }

    /// A capped cylinder of `radius` and total length `2 * half_length`.
    #[must_use]
    pub const fn cylinder(centre: Vec3, axis: Vec3, radius: f32, half_length: f32) -> Self {
        Self::base(
            ToolKind::Cylinder,
            centre,
            axis,
            radius,
            half_length,
            [radius, radius],
        )
    }

    /// A cone frustum with radius `r_neg` at `-half_length` and `r_pos` at
    /// `+half_length`.
    #[must_use]
    pub fn frustum(centre: Vec3, axis: Vec3, r_neg: f32, r_pos: f32, half_length: f32) -> Self {
        // Plain f32 `0.5 * (r_neg + r_pos)`: `f32::midpoint` widens through f64.
        let radius_sum = r_neg + r_pos;
        Self::base(
            ToolKind::Frustum,
            centre,
            axis,
            0.5 * radius_sum,
            half_length,
            [r_neg, r_pos],
        )
    }

    /// Two frusta sharing a rim of `rim_radius` at the centre, tapering to a
    /// point at each end (`r_neg = r_pos = 0`).
    #[must_use]
    pub const fn bicone(centre: Vec3, axis: Vec3, rim_radius: f32, half_length: f32) -> Self {
        Self::base(
            ToolKind::Bicone,
            centre,
            axis,
            rim_radius,
            half_length,
            [0.0, 0.0],
        )
    }

    /// Returns the tool with a sweep applied: a half-stroke along the axis, or
    /// across it along `dir` (which must be a unit vector perpendicular to the
    /// axis; ignored for [`ToolSweep::AlongAxis`] and [`ToolSweep::None`]).
    #[must_use]
    pub fn with_sweep(mut self, sweep: ToolSweep, half_stroke: f32, dir: Vec3) -> Self {
        self.sweep_kind = sweep as u32;
        // No sweep, no stroke: a leftover stroke lane would only loosen the GPU bounds.
        self.profile[2] = if sweep == ToolSweep::None {
            0.0
        } else {
            half_stroke
        };
        self.sweep_dir = if sweep == ToolSweep::AcrossAxis {
            [dir.x, dir.y, dir.z, 0.0]
        } else {
            [0.0; 4]
        };
        self
    }

    /// The decoded shape, `None` for an unknown `kind`.
    #[must_use]
    pub fn kind(&self) -> Option<ToolKind> {
        ToolKind::try_from(self.kind).ok()
    }

    /// The decoded sweep, `None` for an unknown `sweep_kind`.
    #[must_use]
    pub fn sweep(&self) -> Option<ToolSweep> {
        ToolSweep::try_from(self.sweep_kind).ok()
    }

    /// Checks everything a producer must guarantee: every float finite, radii
    /// `>= 0` with one `> 0`, lengths `>= 0` (`> 0` for a non-ball), axis (and
    /// the sweep direction when read) unit to `1e-4` and perpendicular, pad and
    /// `w` lanes zero, kinds known, and radius lanes consistent for the kind (a
    /// lane the kind does not read is zero or equals the radius it stands for; a
    /// bicone's rim reaches the mean of its end radii, so the pieces are a convex
    /// union). The stroke lane is ignored under [`ToolSweep::None`].
    ///
    /// # Errors
    ///
    /// The first violated rule, as a [`ToolPrimitiveError`].
    pub fn validate(&self) -> Result<(), ToolPrimitiveError> {
        let all = self
            .origin
            .iter()
            .chain(&self.axis)
            .chain(&self.profile)
            .chain(&self.sweep_dir);
        if !all.into_iter().all(|v| v.is_finite()) {
            return Err(ToolPrimitiveError::NonFinite);
        }
        let kind = ToolKind::try_from(self.kind).map_err(ToolPrimitiveError::UnknownKind)?;
        let sweep =
            ToolSweep::try_from(self.sweep_kind).map_err(ToolPrimitiveError::UnknownSweep)?;
        // The two padding words are words 2 and 3 of the 80-byte layout; read through the
        // bytes so the underscore field is not named here.
        let words: &[u32; 20] = bytemuck::cast_ref(self);
        if words[2] != 0 || words[3] != 0 || self.profile[3] != 0.0 || self.sweep_dir[3] != 0.0 {
            return Err(ToolPrimitiveError::PaddingNotZero);
        }
        let radii = [self.origin[3], self.profile[0], self.profile[1]];
        let hl = self.axis[3];
        let stroke = self.profile[2];
        if radii.iter().any(|&r| r < 0.0)
            || radii.iter().all(|&r| r <= 0.0)
            || hl < 0.0
            || (kind != ToolKind::Ball && hl <= 0.0)
            || (kind == ToolKind::Ball && hl != 0.0)
            || stroke < 0.0
        {
            return Err(ToolPrimitiveError::NonPositiveRadius);
        }
        // A lane the kind does not read is zero or equals the radius it stands for.
        let agrees = |lane: f32, radius: f32| lane == 0.0 || (lane - radius).abs() <= 1e-6 * radius;
        let radii_consistent = match kind {
            ToolKind::Ball | ToolKind::Cylinder => {
                agrees(self.profile[0], self.origin[3]) && agrees(self.profile[1], self.origin[3])
            }
            ToolKind::Frustum => agrees(2.0 * self.origin[3], self.profile[0] + self.profile[1]),
            // The pieces of a bicone are a convex union only when the rim reaches the
            // mean of the end radii.
            ToolKind::Bicone => {
                let (rn, rp) = (f64::from(self.profile[0]), f64::from(self.profile[1]));
                rn.min(rp) <= 2.0_f64.mul_add(f64::from(self.origin[3]), -rn.max(rp))
            }
        };
        if !radii_consistent {
            return Err(ToolPrimitiveError::InconsistentRadii);
        }
        let axis = self.axis_vec();
        if (axis.length() - 1.0).abs() > 1e-4 {
            return Err(ToolPrimitiveError::AxisNotUnit);
        }
        if sweep == ToolSweep::AcrossAxis {
            let dir = self.sweep_dir_vec();
            if (dir.length() - 1.0).abs() > 1e-4 || dir.dot(axis).abs() > 1e-4 {
                return Err(ToolPrimitiveError::AxisNotUnit);
            }
        }
        if !self.has_representable_bounds(kind, sweep) {
            return Err(ToolPrimitiveError::UnrepresentableExtent);
        }
        Ok(())
    }

    fn has_representable_bounds(&self, kind: ToolKind, sweep: ToolSweep) -> bool {
        let centre = self.centre().as_dvec3().abs();
        let axis = self.axis_vec().as_dvec3().normalize();
        let radius = f64::from(self.origin[3].max(self.profile[0]).max(self.profile[1]));
        let stroke = f64::from(self.profile[2]);
        let guide = match sweep {
            ToolSweep::None => glam::DVec3::ZERO,
            ToolSweep::AlongAxis => axis,
            ToolSweep::AcrossAxis => self.across_dir(axis),
        };
        let reach = if kind == ToolKind::Ball {
            glam::DVec3::splat(radius)
        } else {
            let radial = (glam::DVec3::ONE - axis * axis).max(glam::DVec3::ZERO);
            let radial = glam::DVec3::new(radial.x.sqrt(), radial.y.sqrt(), radial.z.sqrt());
            axis.abs() * f64::from(self.axis[3]) + radial * radius
        };
        let extent = centre + reach + guide.abs() * stroke;
        extent.max_element() <= f64::from(f32::MAX)
    }

    const fn centre(&self) -> Vec3 {
        Vec3::new(self.origin[0], self.origin[1], self.origin[2])
    }

    const fn axis_vec(&self) -> Vec3 {
        Vec3::new(self.axis[0], self.axis[1], self.axis[2])
    }

    const fn sweep_dir_vec(&self) -> Vec3 {
        Vec3::new(self.sweep_dir[0], self.sweep_dir[1], self.sweep_dir[2])
    }

    /// Decomposes the (swept) tool into convex pieces whose union it is.
    ///
    /// Along-axis: the radius profile of a Minkowski sum with an axial segment
    /// is the sliding-window maximum of a concave profile, i.e. each rising run
    /// shifted by `-stroke`, each falling run by `+stroke`, and a cylinder of
    /// half-length `stroke` on the peak. Across-axis: every cross-section
    /// circle becomes a stadium, i.e. two shifted copies plus the wedge between
    /// them.
    #[cfg(test)]
    fn pieces(&self) -> Option<Pieces> {
        self.pieces_for_profile(&self.cutting_profile())
    }

    fn pieces_for_profile(&self, profile: &AxialProfile) -> Option<Pieces> {
        #[cfg(test)]
        PIECE_BUILDS.with(|n| n.set(n.get() + 1));
        let kind = self.kind()?;
        let sweep = self.sweep()?;
        let axis = self.axis_vec().as_dvec3().normalize();
        let stroke = f64::from(self.profile[2]);
        let mut out = Pieces::new();
        let swept = sweep != ToolSweep::None && stroke > 0.0;
        let guide = if swept && sweep == ToolSweep::AcrossAxis {
            self.across_dir(axis)
        } else {
            axis
        };
        if kind == ToolKind::Ball {
            let r = self.origin[3];
            if swept {
                out.push(Piece::Ball {
                    c: -guide * stroke,
                    r,
                });
                out.push(Piece::Ball {
                    c: guide * stroke,
                    r,
                });
                out.push(Piece::Frustum {
                    c: glam::DVec3::ZERO,
                    a: guide,
                    hl: stroke,
                    r0: r,
                    r1: r,
                });
            } else {
                out.push(Piece::Ball {
                    c: glam::DVec3::ZERO,
                    r,
                });
            }
            return Some(out);
        }
        for pair in profile.as_ref().windows(2) {
            let [(lo, r0), (hi, r1)] = [pair[0], pair[1]];
            let c = axis * f64::midpoint(lo, hi);
            let hl = (hi - lo) * 0.5;
            let (r0, r1) = (f64_to_f32(r0), f64_to_f32(r1));
            let frustum = |c| Piece::Frustum {
                c,
                a: axis,
                hl,
                r0,
                r1,
            };
            if swept && sweep == ToolSweep::AcrossAxis {
                out.push(frustum(c - guide * stroke));
                out.push(frustum(c + guide * stroke));
                out.push(Piece::Wedge {
                    c,
                    a: axis,
                    d: guide,
                    hl,
                    s: stroke,
                    r0,
                    r1,
                });
            } else {
                out.push(frustum(c));
            }
        }
        Some(out)
    }

    /// Analytic inside test, used by tests and debug assertions.
    ///
    /// # Preconditions
    ///
    /// Assumes [`Self::validate`] is `Ok`. An unknown kind or sweep gives `false`; other
    /// invalid lanes give unspecified, possibly NaN, results.
    ///
    /// Decomposes the tool on every call; per-ray code uses [`PreparedTools`].
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        PreparedTool::new(*self).contains(p)
    }

    /// Smallest `|signed distance estimate|` over the pieces: never larger than
    /// the true distance to a piece surface, so a point with a large gap is
    /// safely away from every boundary. Test support.
    #[cfg(test)]
    fn boundary_gap(&self, p: Vec3) -> f32 {
        let local = p.as_dvec3() - self.centre().as_dvec3();
        self.pieces().map_or(0.0, |ps| {
            ps.as_slice()
                .iter()
                .map(|pc| pc.sd_normal(local).0.abs())
                .fold(f32::INFINITY, f32::min)
        })
    }

    /// Outward normal of the TOOL at a surface point (callers negate it for the
    /// stone: the tool's outward normal points into the stone material, the
    /// stone's outward normal into the cavity).
    ///
    /// The physical end caps and the sides of the tool's continuous profile
    /// contribute surface normals. An unknown kind or sweep gives `Vec3::Z`.
    ///
    /// # Preconditions
    ///
    /// Assumes [`Self::validate`] is `Ok`; other invalid lanes give unspecified, possibly
    /// NaN, results.
    ///
    /// Decomposes the tool on every call; per-ray code uses [`PreparedTools`].
    #[must_use]
    pub fn outward_normal(&self, p: Vec3) -> Vec3 {
        PreparedTool::new(*self).outward_normal(p)
    }

    /// Entry/exit parameters of the ray inside the tool, or `None`.
    ///
    /// `[min c, max d]` over the convex pieces; valid because the union of the
    /// pieces is convex (a Minkowski sum of a convex tool with a segment).
    ///
    /// # Preconditions
    ///
    /// Assumes [`Self::validate`] is `Ok`. An unknown kind or sweep gives `None`; other
    /// invalid lanes give unspecified, possibly NaN, results.
    ///
    /// Decomposes the tool on every call; per-ray code uses [`PreparedTools`]. This one has no
    /// bounding reject: a ray that passes far from the tool gets the same answer, `None`.
    #[must_use]
    pub fn ray_interval(&self, ray: Ray) -> Option<(f32, f32)> {
        PreparedTool::new(*self).ray_interval_unrejected(ray)
    }
}

#[cfg(test)]
pub(crate) mod cutter_regressions;
#[cfg(test)]
mod gpu_twin_tests;
#[cfg(test)]
mod prepared_tests;
#[cfg(test)]
mod signed_distance_tests;
#[cfg(test)]
mod tests;
