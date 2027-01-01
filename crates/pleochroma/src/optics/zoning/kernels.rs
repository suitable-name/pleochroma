//! Path-length kernels: how much of a straight segment lies in each zone.
//!
//! # One source, two precisions
//!
//! The kernel code is written once, in the macro `zone_kernel_impl!` (in the child module
//! `kernel_macro`), and instantiated twice: `k64` (f64, the reference) and `k32` (f32, the GPU
//! reference). Both therefore have
//! the identical operation order, the same fixed-size arrays and no heap use, which is what a
//! WGSL port copies. Operation order notes for the port:
//!
//! * no fused multiply-add anywhere (plain `a * b + c`);
//! * a segment is `p(t) = p0 + t * dv`, `t` in `[0, 1]`, in the zone frame (the segment is
//!   moved there with the transposed frame rotation, rows `rows[i]`, minus `origin`);
//! * every interval routine returns at most [`SPAN_CAP`] sorted spans in `t`;
//! * sorting is a fixed insertion sort; Gauss-Legendre rules are the 8-point constants below;
//! * all lengths are reported as fractions of `t` times `|dv|`.
//!
//! # Semantics
//!
//! Zones override in order: at each point the LAST zone containing it wins, else the base.
//! The lengths therefore partition the segment and sum to its length.
//!
//! * Sharp (`boundary_softness_mm == 0`): the segment is cut at the exact endpoints of every
//!   zone's span set (segment intersect shape, solved analytically per shape) and each piece
//!   goes to the last zone whose spans contain its midpoint.
//! * Soft (`> 0`): each zone has a smoothstep weight `w_z(p) = S(clamp(sd_z(p) / width + 0.5))`
//!   with `S(x) = 3x^2 - 2x^3` and `sd_z` the signed depth into the zone (positive inside, zero
//!   on the sharp boundary). Weights are applied in order, `m = (1 - w) m_prev + w e_z`, so
//!   the weight of zone `j` is `w_j * prod_{k > j} (1 - w_k)` and the base gets
//!   `prod (1 - w_z)`; they sum to 1. The integral over the segment is Gauss-Legendre (8
//!   points) over sub-intervals cut at every point where some zone's weight starts or stops
//!   changing (the span ends of `sd >= -width/2` and `sd >= +width/2`, found analytically,
//!   plus the slab mid-plane and the cylinder closest approach, where `sd` has a kink). Inside
//!   a band the sub-intervals are further cut into [`SOFT_SUBDIV`] equal parts. For planes
//!   (half space, slab) the integrand on each piece is a polynomial of degree 3 per zone
//!   (at most 12 for the product of four), so the 8-point rule is exact to rounding, which
//!   equals the closed form; the tests compare against it. For cylinders, prisms and sectors
//!   `sd` is not linear in `t` (cylinder: square root; prism and sector: kinks) and the rule
//!   is an approximation with the error bound given by the tests.
//! * `sd` for a prism uses the polygon gauge (the largest side-normal projection), i.e. the
//!   distance measured along side normals; near a prism corner it is not the Euclidean
//!   distance. For a sector it is the distance to the nearer of the two bounding planes of the
//!   wedge (exact inside a convex wedge).
//! * Mesh shells are sharp only and f64 only (validation rejects softness with a mesh). The
//!   shell is tested by brute force over at most 512 triangles: the whole LINE through the
//!   segment is intersected with every triangle, crossings closer than 1e-12 in `t` are
//!   merged (so a line through a shared edge counts once), and the line is inside between the
//!   1st and 2nd crossing, 3rd and 4th, and so on. A line that exactly grazes a vertex of the
//!   shell without crossing is counted as a crossing; that degenerate case is not handled.

use super::{
    MAX_PRISM_SIDES, MAX_ZONES, ZoneShape, ZonedAbsorption,
    mesh::{self, MeshData, SpanList},
};
use glam::{DVec3, Vec3};

// The macro must be declared before its two instantiations below.
#[macro_use]
mod kernel_macro;
mod flight;

#[cfg(test)]
pub use flight::FLIGHT_GEOMETRY_PASSES;
pub use flight::{ProfilePanel, SegmentProfile};

// The shape discriminants are also the GPU zone table's `kind` values
// (`renderer/shaders/zoning/*.wgsl` repeats them; `renderer::buffers::zoning` tests them).
pub const K_NONE: u32 = 0;
pub const K_HALF: u32 = 1;
pub const K_SLAB: u32 = 2;
pub const K_CYL: u32 = 3;
pub const K_PRISM: u32 = 4;
pub const K_SECTOR: u32 = 5;

/// The most spans one zone's intersection with a segment can have in the analytic shapes
/// (a tube wall, or the complement of a convex wedge, gives two).
pub const SPAN_CAP: usize = 2;
/// How many equal parts a Gauss-Legendre piece inside a boundary band is cut into.
pub const SOFT_SUBDIV: usize = 16;

/// One flattened zone as plain `f32` rows: what the GPU zone table
/// (`renderer::buffers::GpuZoneTable`) is filled from.
///
/// The field meanings are those of the kernel's private `Flat` (see `zone_kernel_impl!`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportedZone {
    /// `K_*` discriminant (0 = unused slot).
    pub kind: u32,
    /// Prism side count.
    pub n_sides: u32,
    /// Sector: the span is above pi (the wedge is the complement of a convex one).
    pub wide: bool,
    /// Sector: the span is a full turn.
    pub full: bool,
    /// Axis point.
    pub p: [f32; 3],
    /// Plane normal or axis direction.
    pub d: [f32; 3],
    /// Axis reference direction `u`.
    pub u: [f32; 3],
    /// Axis reference direction `v`.
    pub v: [f32; 3],
    /// Half space: offset. Slab: `offset_min`, `offset_max`. Tube/prism: `r_in`, `r_out`,
    /// prism `phase`.
    pub x: [f32; 3],
    /// Sector: unit direction of `angle_from` in the `(u, v)` plane.
    pub e0: [f32; 2],
    /// Sector: unit direction of `angle_to` in the `(u, v)` plane.
    pub e1: [f32; 2],
    /// Prism: the `(cos, sin)` of the side normal angles `phase + 2 pi k / n_sides`, as the
    /// kernel evaluates them once when it is built (`Flat::from_shape`); the GPU zone table
    /// carries them, so the shader never calls `sin` or `cos`. Entries from `n_sides` on, and
    /// every entry of another shape, are zero.
    pub sides: [[f32; 2]; MAX_PRISM_SIDES as usize],
}

/// The whole flattened kernel set as plain `f32` data (see [`ExportedZone`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportedKernel {
    /// The shaped zones, in order (unused slots have `kind == 0`).
    pub zones: [ExportedZone; MAX_ZONES],
    /// How many of `zones` are used.
    pub count: usize,
    /// Boundary softness in mm (0 = sharp).
    pub softness: f32,
    /// Rows of the transposed frame rotation: `local_i = rows[i] . (p - origin)`.
    pub rows: [[f32; 3]; 3],
    /// Frame translation (the zone frame's origin in the segments' frame).
    pub origin: [f32; 3],
}

/// The reference directions `(u, v)` of a zone's axis.
///
/// `u` is the X axis (the Y axis when `|axis.x| > 0.9`) without its part along the axis,
/// normalised, and `v = axis x u`. Angles and phases are measured from `u` towards `v`.
#[must_use]
pub fn axis_reference(axis: DVec3) -> (DVec3, DVec3) {
    let a = if axis.x.abs() > 0.9 {
        DVec3::Y
    } else {
        DVec3::X
    };
    let u = (a - axis * axis.dot(a)).normalize_or_zero();
    (u, axis.cross(u))
}

/// Narrowing from the `f64` zone data to a kernel instantiation's float type: the identity for
/// the `f64` kernel, the (intended) rounding to `f32` for the single-precision kernel.
trait FromF64 {
    fn from_f64(value: f64) -> Self;
}

impl FromF64 for f64 {
    fn from_f64(value: f64) -> Self {
        value
    }
}

impl FromF64 for f32 {
    fn from_f64(value: f64) -> Self {
        crate::cast::f64_to_f32(value)
    }
}

/// A kernel float at the `f32` precision of the exported GPU zone table: the identity for the
/// `f32` kernel, the rounding to `f32` for the `f64` kernel.
trait ToF32 {
    fn to_f32(self) -> f32;
}

impl ToF32 for f32 {
    fn to_f32(self) -> f32 {
        self
    }
}

impl ToF32 for f64 {
    fn to_f32(self) -> f32 {
        crate::cast::f64_to_f32(self)
    }
}

// The f64 instantiation: the reference. Only it hands out the sharp spans (for the mesh path).
zone_kernel_impl!(
    k64,
    f64,
    std::f64::consts::PI,
    [
        -0.960_289_856_497_536_3,
        -0.796_666_477_413_626_7,
        -0.525_532_409_916_329,
        -0.183_434_642_495_649_8,
        0.183_434_642_495_649_8,
        0.525_532_409_916_329,
        0.796_666_477_413_626_7,
        0.960_289_856_497_536_3,
    ],
    [
        0.101_228_536_290_376_3,
        0.222_381_034_453_374_5,
        0.313_706_645_877_887_3,
        0.362_683_783_378_362,
        0.362_683_783_378_362,
        0.313_706_645_877_887_3,
        0.222_381_034_453_374_5,
        0.101_228_536_290_376_3,
    ],
    {
        pub(super) struct SoftLine<'a> {
            kernel: &'a Kernel,
            p0: V3,
            dv: V3,
            projected: [([F; 2], [F; 2]); MAX_ZONES],
        }

        impl SoftLine<'_> {
            pub(super) fn weights(&self, t: F) -> [F; MAX_ZONES + 1] {
                let mut weights = [0.0; MAX_ZONES + 1];
                let mut rest = 1.0;
                for j in (0..self.kernel.count).rev() {
                    let depth = depth_with(
                        &self.kernel.zones[j],
                        self.p0,
                        self.dv,
                        self.projected[j],
                        t,
                    );
                    let weight = smoothstep_weight(depth, self.kernel.softness.recip());
                    weights[j + 1] = weight * rest;
                    rest *= 1.0 - weight;
                }
                weights[0] = rest;
                weights
            }
        }

        impl Kernel {
            pub(super) fn soft_line(&self, p0: V3, dv: V3) -> SoftLine<'_> {
                SoftLine {
                    kernel: self,
                    p0,
                    dv,
                    projected: std::array::from_fn(|j| segment_q(&self.zones[j], p0, dv)),
                }
            }

            /// The spans of zone `j` (0-based among the shaped zones) and their count, in a
            /// fixed array (no allocation).
            pub(super) fn zone_spans_arr(
                &self,
                j: usize,
                p0: V3,
                dv: V3,
            ) -> ([(F, F); SPAN_CAP], usize) {
                let s = zone_spans(&self.zones[j], p0, dv, 0.0);
                (s.s.map(<(F, F)>::from), s.n)
            }

            /// The side normals zone `j` holds, built once with the kernel (empty unless the
            /// zone is a prism).
            #[cfg(test)]
            pub(super) fn side_normals_at(&self, j: usize) -> &[[F; 2]] {
                self.zones[j].side_normals()
            }
        }
    }
);
// The f32 instantiation: the GPU twin. Only it exports the flattened zone table.
zone_kernel_impl!(
    k32,
    f32,
    std::f32::consts::PI,
    [
        -0.960_289_84,
        -0.796_666_5,
        -0.525_532_4,
        -0.183_434_64,
        0.183_434_64,
        0.525_532_4,
        0.796_666_5,
        0.960_289_84,
    ],
    [
        0.101_228_535,
        0.222_381_04,
        0.313_706_64,
        0.362_683_77,
        0.362_683_77,
        0.313_706_64,
        0.222_381_04,
        0.101_228_535,
    ],
    {
        use super::{ExportedKernel, ExportedZone, ToF32};

        impl Kernel {
            /// The flattened kernel as plain `f32` data, for the GPU zone table.
            pub(super) fn export(&self) -> ExportedKernel {
                let v = |a: V3| [a[0].to_f32(), a[1].to_f32(), a[2].to_f32()];
                let mut zones = [ExportedZone {
                    kind: K_NONE,
                    n_sides: 0,
                    wide: false,
                    full: false,
                    p: [0.0; 3],
                    d: [0.0; 3],
                    u: [0.0; 3],
                    v: [0.0; 3],
                    x: [0.0; 3],
                    e0: [0.0; 2],
                    e1: [0.0; 2],
                    sides: [[0.0; 2]; MAX_SIDES],
                }; MAX_ZONES];
                for i in 0..self.count {
                    let z = &self.zones[i];
                    zones[i] = ExportedZone {
                        kind: z.kind,
                        n_sides: z.n_sides,
                        wide: z.wide,
                        full: z.full,
                        p: v(z.p),
                        d: v(z.d),
                        u: v(z.u),
                        v: v(z.v),
                        x: [z.x0.to_f32(), z.x1.to_f32(), z.x2.to_f32()],
                        e0: [z.e0[0].to_f32(), z.e0[1].to_f32()],
                        e1: [z.e1[0].to_f32(), z.e1[1].to_f32()],
                        sides: z.sides.map(|s| [s[0].to_f32(), s[1].to_f32()]),
                    };
                }
                ExportedKernel {
                    zones,
                    count: self.count,
                    softness: self.softness.to_f32(),
                    rows: [v(self.rows[0]), v(self.rows[1]), v(self.rows[2])],
                    origin: v(self.origin),
                }
            }
        }
    }
);

/// Partition of `[0, 1]` for the dynamic sharp path (used when a mesh shell is present):
/// `spans[j]` are the sorted spans of shaped zone `j`, all inside `[0, 1]`.
fn visit_partition(spans: &[&[(f64, f64)]], mut visit: impl FnMut(f64, f64, usize)) {
    // A sweep over the zone lists (each is sorted and disjoint): from `pos`, the next breakpoint
    // is the nearest span start or end ahead of it, so no buffer of all breakpoints is needed.
    let mut cursor = [0_usize; MAX_ZONES];
    let mut pos = 0.0_f64;
    loop {
        if pos.is_nan() || pos >= 1.0 {
            break;
        }
        let mut next = 1.0_f64;
        let mut idx = 0;
        for (j, (zone, at)) in spans.iter().zip(cursor.iter_mut()).enumerate() {
            let list = *zone;
            while list.get(*at).is_some_and(|&(_, hi)| hi <= pos) {
                *at += 1;
            }
            if let Some(&(lo, hi)) = list.get(*at) {
                if lo > pos {
                    next = next.min(lo);
                } else {
                    next = next.min(hi);
                    idx = j + 1; // the span covers the whole piece `pos..next`
                }
            }
        }
        visit(pos, next, idx);
        pos = next;
    }
}

/// The f64 reference kernel for one [`ZonedAbsorption`], built once and queried per segment.
///
/// Building flattens the zones (and copies mesh shells); querying does no allocation.
/// Assumes [`ZonedAbsorption::validate`] passed.
#[derive(Clone)]
pub struct ZoneKernel {
    flat: k64::Kernel,
    meshes: Vec<Option<MeshData>>,
    has_mesh: bool,
}

impl ZoneKernel {
    /// Flattens `z`. Zones beyond [`MAX_ZONES`] are ignored.
    #[must_use]
    pub fn new(z: &ZonedAbsorption) -> Self {
        let meshes: Vec<Option<MeshData>> = z
            .zones
            .iter()
            .take(MAX_ZONES)
            .map(|zone| match &zone.shape {
                ZoneShape::MeshShell {
                    vertices,
                    triangles,
                } => Some(MeshData::new(vertices.clone(), triangles.clone())),
                _ => None,
            })
            .collect();
        let has_mesh = meshes.iter().any(Option::is_some);
        Self {
            flat: k64::Kernel::new(z),
            meshes,
            has_mesh,
        }
    }

    /// Length of the segment `from` to `to` (outer frame) inside each zone: index 0 is the
    /// base zone, then the shaped zones in order. Entries are non-negative and sum to the
    /// segment length.
    #[must_use]
    pub fn lengths(&self, from: DVec3, to: DVec3) -> [f64; MAX_ZONES + 1] {
        let a = from.to_array();
        let b = to.to_array();
        if !self.has_mesh {
            return self.flat.lengths(a, b);
        }
        let (p0, dv) = self.flat.local(a, b);
        let len = f64::mul_add(dv[2], dv[2], f64::mul_add(dv[1], dv[1], dv[0] * dv[0])).sqrt();
        let mut out = [0.0; MAX_ZONES + 1];
        if len <= 0.0 || len.is_nan() {
            return out;
        }
        let spans = self.sharp_spans(p0, dv);
        let slices: [&[(f64, f64)]; MAX_ZONES] = std::array::from_fn(|j| spans[j].as_slice());
        visit_partition(&slices[..self.meshes.len()], |a, b, slot| {
            out[slot] = (b - a).mul_add(len, out[slot]);
        });
        out
    }

    fn sharp_spans(&self, p0: [f64; 3], dv: [f64; 3]) -> [SpanList; MAX_ZONES] {
        let mut spans: [SpanList; MAX_ZONES] = std::array::from_fn(|_| SpanList::EMPTY);
        for (j, (slot, mesh_data)) in spans.iter_mut().zip(&self.meshes).enumerate() {
            *slot = mesh_data.as_ref().map_or_else(
                || {
                    let (pairs, count) = self.flat.zone_spans_arr(j, p0, dv);
                    let mut list = SpanList::EMPTY;
                    for &(lo, hi) in &pairs[..count] {
                        list.push(lo, hi);
                    }
                    list
                },
                |m| mesh::line_spans(m, p0, dv),
            );
        }
        spans
    }

    // Point queries, used by `zoning::point::zone_index_at`.
    pub(super) const fn zone_count(&self) -> usize {
        self.flat.zone_count()
    }

    pub(super) const fn softness(&self) -> f64 {
        self.flat.softness()
    }

    pub(super) fn depth_at(&self, j: usize, p: DVec3) -> f64 {
        self.flat.depth_at(j, p.to_array())
    }

    /// The side normals shaped zone `j` holds since the kernel was built.
    #[cfg(test)]
    pub(super) fn side_normals_at(&self, j: usize) -> &[[f64; 2]] {
        self.flat.side_normals_at(j)
    }

    /// `Some(inside)` when shaped zone `j` is a mesh shell, `None` for the analytic shapes.
    pub(super) fn mesh_contains(&self, j: usize, p: DVec3) -> Option<bool> {
        let mesh_data = self.meshes.get(j)?.as_ref()?;
        let (p0, _) = self.flat.local(p.to_array(), p.to_array());
        Some(mesh::contains_point(mesh_data, p0))
    }
}

/// The f32 twin of [`ZoneKernel`]: the GPU reference. Same code, single precision, no
/// allocation, no mesh shells.
#[derive(Clone, Copy)]
pub struct ZoneKernelF32 {
    flat: k32::Kernel,
}

impl ZoneKernelF32 {
    /// The Gauss-Legendre nodes (ascending, on [-1, 1]) of the soft boundary integration, as
    /// this kernel holds them in f32. They are uploaded in `GpuZoneTable::gauss`, and the WGSL
    /// kernel reads them from the table.
    pub const GAUSS_NODES: [f32; 8] = k32::GL_X;

    /// The matching Gauss-Legendre weights (sum 2), uploaded next to the nodes in
    /// `GpuZoneTable::gauss`.
    pub const GAUSS_WEIGHTS: [f32; 8] = k32::GL_W;

    /// `None` when `z` has a [`ZoneShape::MeshShell`] (f64 only).
    #[must_use]
    pub fn new(z: &ZonedAbsorption) -> Option<Self> {
        if z.zones
            .iter()
            .any(|zone| matches!(zone.shape, ZoneShape::MeshShell { .. }))
        {
            return None;
        }
        Some(Self {
            flat: k32::Kernel::new(z),
        })
    }

    /// As [`ZoneKernel::lengths`], in `f32`.
    #[must_use]
    pub fn lengths(&self, from: Vec3, to: Vec3) -> [f32; MAX_ZONES + 1] {
        self.flat.lengths(from.to_array(), to.to_array())
    }

    // Point queries, used by `zoning::point::zone_index_at`.
    pub(super) const fn zone_count(&self) -> usize {
        self.flat.zone_count()
    }

    pub(super) const fn softness(&self) -> f32 {
        self.flat.softness()
    }

    pub(super) fn depth_at(&self, j: usize, p: Vec3) -> f32 {
        self.flat.depth_at(j, p.to_array())
    }

    /// The flattened zones, frame and softness as plain `f32` data: what the GPU zone table
    /// (`renderer::buffers::GpuZoneTable`) is encoded from, so the GPU kernel works from the
    /// very numbers this kernel does.
    #[must_use]
    pub fn export(&self) -> ExportedKernel {
        self.flat.export()
    }
}

/// Length of the segment `from` to `to` inside each zone of `z`, f64 reference.
///
/// Index 0 is the base zone, then the shaped zones in order. Non-negative and summing to the
/// segment length. Builds a [`ZoneKernel`] per call; build one yourself when querying many segments.
#[must_use]
pub fn zone_lengths(z: &ZonedAbsorption, from: DVec3, to: DVec3) -> [f64; MAX_ZONES + 1] {
    ZoneKernel::new(z).lengths(from, to)
}

/// The f32 twin of [`zone_lengths`] with the exact operation order a WGSL port copies (see the
/// module notes). `None` when `z` contains a mesh shell, which only the f64 path supports.
#[must_use]
pub fn zone_lengths_f32(z: &ZonedAbsorption, from: Vec3, to: Vec3) -> Option<[f32; MAX_ZONES + 1]> {
    ZoneKernelF32::new(z).map(|k| k.lengths(from, to))
}
