//! The per-frame prepared form of a stone's tools: each tool's convex pieces built once,
//! plus the bounding sphere the ray scans reject with.
//!
//! [`ToolPrimitive`] is the 80-byte `Pod` record the GPU reads, so it carries no derived data.
//! The CPU ray paths intersect every tool on every ray; building the pieces per call would make
//! one ray against `T` tools cost `T` decompositions on every bounce. A frame builds one
//! [`PreparedTools`] beside its plane arena and passes it down, as it does the arena.
//!
//! The CPU and WGSL rejects use the same geometric reach. The CPU evaluates
//! the line distance in f64 and WGSL pads its f32 evaluation for cancellation.

use super::{AxialProfile, ToolPrimitive, piece::Pieces};
use crate::{cast::f64_to_f32, optics::raytracer::camera::Ray};
use glam::{DVec3, Vec3};

/// Radius of the sphere around a tool's centre that contains the tool and its sweep, with the
/// slack of the WGSL `ct_reach`: `sqrt(ext_a^2 + ext_r^2) * 1.001 + 1e-4`, where `ext_a` is the
/// half-length plus the half-stroke and `ext_r` the largest radius plus the half-stroke.
///
/// Mirrors the WGSL twin bit for bit: the same one fused product, the rest plain.
#[must_use]
pub fn reach(t: &ToolPrimitive) -> f32 {
    let rmax = t.origin[3].max(t.profile[0].max(t.profile[1]));
    let stroke = t.profile[2].max(0.0);
    let ext_a = t.axis[3] + stroke;
    let ext_r = rmax + stroke;
    let sum_squares = ext_a.mul_add(ext_a, ext_r * ext_r);
    let scaled = sum_squares.sqrt() * 1.001;
    scaled + 1e-4
}

/// One tool with its pieces and bounding sphere built.
pub struct PreparedTool {
    primitive: ToolPrimitive,
    /// `None` for an unknown kind or sweep.
    pieces: Option<Pieces>,
    profile: AxialProfile,
    centre: Vec3,
    reach_sq: f32,
}

impl PreparedTool {
    /// Builds the pieces and the bounding sphere of `primitive`.
    #[must_use]
    pub fn new(primitive: ToolPrimitive) -> Self {
        let r = reach(&primitive);
        let profile = primitive.cutting_profile();
        Self {
            primitive,
            pieces: primitive.pieces_for_profile(&profile),
            profile,
            centre: primitive.centre(),
            reach_sq: r * r,
        }
    }

    /// The tool this was built from.
    #[must_use]
    pub const fn primitive(&self) -> &ToolPrimitive {
        &self.primitive
    }

    /// `false` when the ray certainly misses the tool: its line passes farther from the centre
    /// than the bounding sphere reaches, or the tool has no pieces. Written with the negated `>`
    /// so a NaN ray is never rejected.
    #[must_use]
    pub fn ray_may_hit(&self, ray: Ray) -> bool {
        if self.pieces.is_none() {
            return false;
        }
        let dir = ray.dir.as_dvec3();
        let w = (ray.origin.as_dvec3() - self.centre.as_dvec3()).cross(dir);
        let spread = w.dot(w);
        let limit = f64::from(self.reach_sq) * dir.dot(dir);
        spread.partial_cmp(&limit) != Some(std::cmp::Ordering::Greater)
    }

    /// Entry/exit parameters of the ray inside the tool, or `None`: the interval of
    /// [`Self::ray_interval_unrejected`] unless the bounding reject rules the tool out first.
    #[must_use]
    pub fn ray_interval(&self, ray: Ray) -> Option<(f32, f32)> {
        self.ray_interval_precise(ray)
            .map(|(lo, hi)| (f64_to_f32(lo), f64_to_f32(hi)))
    }

    /// `[min c, max d]` over the stored pieces, without the bounding reject.
    #[must_use]
    pub(crate) fn ray_interval_unrejected(&self, ray: Ray) -> Option<(f32, f32)> {
        self.interval_hull(ray)
            .map(|(lo, hi)| (f64_to_f32(lo), f64_to_f32(hi)))
    }

    /// Preserves the ordering of distinct boundaries that round to the same hit distance.
    pub(crate) fn ray_interval_precise(&self, ray: Ray) -> Option<(f64, f64)> {
        if !self.ray_may_hit(ray) {
            return None;
        }
        self.interval_hull(ray)
    }

    fn interval_hull(&self, ray: Ray) -> Option<(f64, f64)> {
        let ps = self.pieces.as_ref()?;
        let origin = ray.origin.as_dvec3() - self.centre.as_dvec3();
        let dir = ray.dir.as_dvec3();
        let mut hull: Option<(f64, f64)> = None;
        for pc in ps.as_slice() {
            if let Some((c, d)) = pc.interval(origin, dir) {
                hull = Some(hull.map_or((c, d), |(lo, hi)| (lo.min(c), hi.max(d))));
            }
        }
        hull
    }

    /// Outward normal of the tool at a surface point; see [`ToolPrimitive::outward_normal`].
    #[must_use]
    pub fn outward_normal(&self, p: Vec3) -> Vec3 {
        self.relative_normal(p.as_dvec3() - self.centre.as_dvec3())
    }

    pub(crate) fn ray_boundary_normal(&self, ray: Ray, t: f64) -> Vec3 {
        let local = ray.origin.as_dvec3() - self.centre.as_dvec3();
        self.relative_normal(super::interval::at(local, ray.dir.as_dvec3(), t))
    }

    fn relative_normal(&self, p: DVec3) -> Vec3 {
        if self.pieces.is_none() {
            return Vec3::Z;
        }
        self.primitive.surface(&self.profile, p).1
    }

    /// Analytic inside test; see [`ToolPrimitive::contains`].
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        let local = p.as_dvec3() - self.centre.as_dvec3();
        self.pieces.is_some() && self.primitive.surface(&self.profile, local).0 <= 0.0
    }
}

/// The prepared tools of one stone, in facet order: tool `k` has facet id `planes.len() + k`.
///
/// Built once per frame beside the plane arena (see the module doc) and passed by reference.
pub struct PreparedTools {
    tools: Vec<PreparedTool>,
}

/// The prepared form of a stone without tools.
static NO_TOOLS: PreparedTools = PreparedTools::empty();

impl PreparedTools {
    /// Prepares every tool of `tools`.
    #[must_use]
    pub fn new(tools: &[ToolPrimitive]) -> Self {
        Self {
            tools: tools.iter().copied().map(PreparedTool::new).collect(),
        }
    }

    /// [`Self::new`] with the bounding-sphere reject off, so every ray scans every tool: the
    /// reference the reject is compared with on the same scan.
    #[cfg(test)]
    #[must_use]
    pub(super) fn without_reject(tools: &[ToolPrimitive]) -> Self {
        let mut prepared = Self::new(tools);
        for tool in &mut prepared.tools {
            tool.reach_sq = f32::INFINITY;
        }
        prepared
    }

    /// No tools.
    #[must_use]
    pub const fn empty() -> Self {
        Self { tools: Vec::new() }
    }

    /// A shared empty set, for a stone without tools.
    #[must_use]
    pub fn none() -> &'static Self {
        &NO_TOOLS
    }

    /// The number of tools.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.tools.len()
    }

    /// `true` when there are no tools.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// The tools this was built from, in order.
    pub fn primitives(&self) -> impl Iterator<Item = &ToolPrimitive> {
        self.tools.iter().map(PreparedTool::primitive)
    }

    /// Tool `k`.
    ///
    /// # Panics
    ///
    /// When `k` is not below [`Self::len`].
    #[must_use]
    pub fn get(&self, k: usize) -> &PreparedTool {
        &self.tools[k]
    }

    /// All tools, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[PreparedTool] {
        &self.tools
    }
}
