//! The stone as an owned value and its identity: [`StoneGeometryBuf`], the byte stream that
//! names a stone ([`stone_bytes`], one plane byte layout for every caller) and its FNV-1a hash.
//!
//! The lowest module of the crate: the mesh cache keys on it and the preview carries it, and it
//! imports neither, so the two stay free of each other.

use glam::Vec3;
use pleochroma::geometry::{GpuFacetPlane, StoneGeometry, ToolPrimitive};

/// The 64-bit FNV-1a hash of `bytes` (offset basis `0xcbf29ce484222325`, prime
/// `0x100000001b3`).
///
/// A fixed, fully-specified algorithm, so a hash is reproducible across runs and
/// machines. It consumes the bytes as a stream, so a caller hashing several fields
/// builds no intermediate buffer; a slice is passed as `bytes.iter().copied()`.
#[must_use]
pub fn fnv1a_64(bytes: impl IntoIterator<Item = u8>) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    bytes.into_iter().fold(FNV_OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    })
}

/// The four words of the plane `n . x <= offset`: `(nx, ny, nz, offset)`. The one plane layout
/// of the stone's byte stream, whichever way the caller holds its planes.
#[must_use]
pub const fn halfspace_words(normal: Vec3, offset: f32) -> [f32; 4] {
    [normal.x, normal.y, normal.z, offset]
}

/// The byte stream that identifies a stone: the plane count and the tool count (as
/// little-endian `u64`), then every plane's four `f32` words `(nx, ny, nz, m)`
/// ([`halfspace_words`]) as little-endian bit patterns, then every tool's `u32` words and `f32`
/// fields in `ToolPrimitive`'s field order.
///
/// The counts come first, so a stream can only be a prefix of another when both are the same
/// stone. Hashing it gives [`StoneGeometryBuf::cache_key`]; comparing it is the check a cache
/// hit has to pass.
pub(crate) fn stone_bytes<'a>(
    planes: impl ExactSizeIterator<Item = [f32; 4]> + Clone + 'a,
    tools: &'a [ToolPrimitive],
    preform_planes: usize,
) -> impl Iterator<Item = u8> + Clone + 'a {
    let count = |len: usize| u64::try_from(len).unwrap_or(u64::MAX);
    let counts = [count(planes.len()), count(tools.len())]
        .into_iter()
        .flat_map(u64::to_le_bytes);
    let plane_bytes = planes.flat_map(|words| {
        words
            .into_iter()
            .flat_map(|component| component.to_bits().to_le_bytes())
    });
    let tool_bytes = tools.iter().flat_map(|t| {
        let words = [t.kind, t.sweep_kind, t.pad[0], t.pad[1]]
            .into_iter()
            .flat_map(u32::to_le_bytes);
        let floats = t
            .origin
            .into_iter()
            .chain(t.axis)
            .chain(t.profile)
            .chain(t.sweep_dir)
            .flat_map(|component| component.to_bits().to_le_bytes());
        words.chain(floats)
    });
    // The preform count changes the mesh (which plane owns a shared face), so it is part of the
    // identity; absent when `0`, so a stone without one keeps the planar key. The counts fix
    // the length of everything before it, so the stream stays unambiguous.
    let preform_bytes = (preform_planes != 0)
        .then(|| count(preform_planes).to_le_bytes())
        .into_iter()
        .flatten();
    counts
        .chain(plane_bytes)
        .chain(tool_bytes)
        .chain(preform_bytes)
}

/// The words of each `n . x <= m` plane of a half-space list.
pub(crate) fn planar_words(
    planes: &[(Vec3, f32)],
) -> impl ExactSizeIterator<Item = [f32; 4]> + Clone + '_ {
    planes
        .iter()
        .map(|&(normal, offset)| halfspace_words(normal, offset))
}

/// An owning [`StoneGeometry`]: the planes, the concave tools subtracted from them
/// and the `(concave tier, placement)` each tool came from.
///
/// A redraw request has to own what it draws (it crosses a thread boundary on the
/// desktop), so it cannot carry the borrowed [`StoneGeometry`] the kernel takes.
/// `planes` use the kernel's `n . x + d <= 0` convention; the preview's own
/// `(normal, offset)` half-space tuples (`n . x <= m`) convert exactly, since
/// `d = -m` is a sign flip.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StoneGeometryBuf {
    /// The flat facets, `n . x + d <= 0` inside.
    pub planes: Vec<GpuFacetPlane>,
    /// Convex volumes subtracted from the polyhedron the planes define. Tool `k`
    /// is facet id `planes.len() + k`.
    pub tools: Vec<ToolPrimitive>,
    /// `(concave tier index, placement index)` of each tool, parallel to
    /// `tools` -- what `FacetMap` and the hover text read. It is bookkeeping, not
    /// geometry, so it is not part of [`Self::cache_key`].
    pub placements: Vec<(usize, usize)>,
    /// Indices into `planes` of the facets the design authors as frosted (ascending); empty
    /// for every design without frosting. Bookkeeping for the path tracer's finishes, not
    /// geometry, so it is not part of [`Self::cache_key`] and the raster ignores it.
    pub frosted: Vec<u32>,
    /// How many of `planes` (the leading ones) are the rough's own bounding planes. `0` (the
    /// default) is a stone with no preform to tell apart.
    ///
    /// The mesh is built with it ([`pleochroma::geometry::stone_metrics::build_solid_mesh_owned`]):
    /// a cut plane that lies in a preform wall owns that face, so it is drawn, picked and hovered
    /// as the cut. It changes the mesh, so it is part of [`Self::cache_key`] (only when not `0`,
    /// so a stone without it keeps the planar key).
    pub preform_plane_count: usize,
}

impl StoneGeometryBuf {
    /// A stone with no tools: what every flat-only caller builds.
    #[must_use]
    pub const fn planes_only(planes: Vec<GpuFacetPlane>) -> Self {
        Self {
            planes,
            tools: Vec::new(),
            placements: Vec::new(),
            frosted: Vec::new(),
            preform_plane_count: 0,
        }
    }

    /// `self` with the leading `count` planes marked as the preform's
    /// ([`Self::preform_plane_count`]).
    #[must_use]
    pub const fn with_preform_planes(mut self, count: usize) -> Self {
        self.preform_plane_count = count;
        self
    }

    /// A tool-free stone from the preview's own `n . x <= m` half-spaces.
    ///
    /// The conversion is bit-exact in both directions (`d = -m`, normals copied), so a
    /// tool-free stone renders byte-identically to its planar arrangement.
    #[must_use]
    pub fn from_halfspaces(planes: &[(Vec3, f32)]) -> Self {
        Self::planes_only(
            planes
                .iter()
                .map(|&(normal, m)| GpuFacetPlane {
                    normal: normal.to_array(),
                    d: -m,
                })
                .collect(),
        )
    }

    /// The planes as `(normal, offset)` with `n . x <= m`, the convention
    /// [`crate::mesh_cache::MeshCache`] and the planner use.
    #[must_use]
    pub fn halfspaces(&self) -> Vec<(Vec3, f32)> {
        self.planes
            .iter()
            .map(|p| (Vec3::from_array(p.normal), -p.d))
            .collect()
    }

    /// The borrowed view the kernel APIs take.
    #[must_use]
    pub fn as_geometry(&self) -> StoneGeometry<'_> {
        StoneGeometry {
            planes: &self.planes,
            tools: &self.tools,
        }
    }

    /// FNV-1a over [`Self::identity_bytes`]: the plane and tool counts, the planes' `f32`
    /// bits, then the tools' bytes.
    ///
    /// The plane part hashes `(nx, ny, nz, -d)`, the `n . x <= m` tuple that
    /// [`crate::mesh_cache::MeshCache`] keys on, so with no tools the key equals the
    /// planar one. The tool bytes follow in `ToolPrimitive`'s little-endian field order, so a
    /// stone that differs only in a tool gets its own key, and the counts keep a stone
    /// from sharing a key with a plane list that merely reads like it.
    #[must_use]
    pub fn cache_key(&self) -> u64 {
        fnv1a_64(self.identity_bytes())
    }

    /// The byte stream [`Self::cache_key`] hashes and a cache hit compares ([`stone_bytes`]).
    pub(crate) fn identity_bytes(&self) -> impl Iterator<Item = u8> + Clone + '_ {
        stone_bytes(
            self.planes
                .iter()
                .map(|p| halfspace_words(Vec3::from_array(p.normal), -p.d)),
            &self.tools,
            self.preform_plane_count,
        )
    }
}
