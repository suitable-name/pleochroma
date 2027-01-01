//! The free functions at the tail of the tree builder: the next node of a child, the fold test of
//! the octahedral map and the leaf of a node. A child module of `build`, so it reads the private
//! `Node`, `Leaf` and constants of its parent.

use glam::{Vec2, Vec3};

#[cfg(test)]
use super::Tree;
use super::{BRANCH_SIG_SEED, Leaf, Node, RESTART, StokesVector};
use crate::{
    optics::raytracer::Ray,
    renderer::path_cache::{
        bounce::{Child, EventKind, PathState},
        record::{
            BOUNCE_SHIFT, COMB_LEN, DEPTH_LEN, ExitRecord, FLAG_DIRECT, FLAG_EXTRAORDINARY,
            FLAG_GLARE, FLAG_TIR_DOMINATED,
        },
        signature::{branch_step, fold_sig},
    },
};

/// The root node of a tree: the camera ray, outside the stone, with the unpolarized unit Stokes
/// vector in every comb channel.
pub(super) const fn root_node(primary: Ray) -> Node {
    Node {
        id: 0,
        ray: primary,
        state: PathState {
            k: primary.dir,
            inside: false,
            is_ext: false,
            stokes: [StokesVector::unpolarized(1.0); COMB_LEN],
            hero_mode: None,
        },
        prev_plane: None,
        depth: 0,
        sig: 0,
        branch: BRANCH_SIG_SEED,
        diverged: false,
        glare: false,
        total_reflections: 0,
        partial_reflections: 0,
        optical: [0.0; DEPTH_LEN],
    }
}

/// The one direct-view record of a camera ray that misses the stone, as the reference tree's
/// root leaf would give it (merged, flag direct, unit weights), without tracing a tree.
pub(super) fn miss_record(primary: Ray) -> ExitRecord {
    let root = root_node(primary);
    let leaf = leaf_of(&root, root.state.stokes.map(|s| s.intensity()));
    ExitRecord::new(
        leaf.dir,
        Vec2::ZERO,
        leaf.smooth,
        leaf.flags,
        fold_sig(leaf.branch),
    )
    .with_depth(leaf.depth)
}

/// The signature of the branch that goes on from `parent` through `facet`.
fn mix_sig(parent: u64, facet: usize, kind: EventKind, is_ext: bool) -> u64 {
    let word = ((facet as u64) << 8) | (kind.code() << 1) | u64::from(is_ext);
    let mixed = (parent ^ word.wrapping_mul(0x9E37_79B9_7F4A_7C15)).rotate_left(23);
    mixed.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (mixed >> 29)
}

#[cfg(test)]
impl Tree {
    /// The facet a refracted leaf of this tree crossed last, on a stone of `facet_count`
    /// surfaces (plane facets and tool surfaces together).
    ///
    /// A leaf carries the signature of its node, and a transmission made that node, so the
    /// facet is the one whose step from the parent's signature gives the leaf's. `None` where
    /// no surface or more than one does, and for a leaf of the root node.
    pub(crate) fn exit_facet(&self, leaf: &Leaf, facet_count: usize) -> Option<usize> {
        let node = self.nodes.get(leaf.node as usize)?;
        // The root's parent index is past every node.
        let parent = self.nodes.get(node.parent as usize)?;
        let is_ext = leaf.flags & FLAG_EXTRAORDINARY != 0;
        let mut facets = (0..facet_count)
            .filter(|&facet| mix_sig(parent.sig, facet, EventKind::Transmit, is_ext) == leaf.sig);
        let facet = facets.next()?;
        facets.next().is_none().then_some(facet)
    }
}

/// The next node of `child`, before its id is assigned.
///
/// `optical` is the parent's optical-depth coefficients plus the segment that ended at this
/// bounce.
pub(super) fn successor(
    node: &Node,
    child: &Child,
    facet: usize,
    (hit_point, plane_normal): (Vec3, Vec3),
    optical: [f32; DEPTH_LEN],
) -> Node {
    let interior = child.state.inside && child.kind != EventKind::Transmit;
    Node {
        id: 0,
        ray: Ray {
            origin: hit_point + child.s * RESTART,
            dir: child.s,
        },
        state: child.state,
        prev_plane: Some(plane_normal),
        depth: node.depth + 1,
        sig: mix_sig(node.sig, facet, child.kind, child.state.is_ext),
        branch: branch_step(
            node.branch,
            u32::try_from(facet).unwrap_or(u32::MAX),
            child.kind,
            child.state.is_ext,
        ),
        diverged: node.diverged || child.diverged,
        glare: node.depth == 0 && child.kind == EventKind::Reflect && !child.state.inside,
        total_reflections: node
            .total_reflections
            .saturating_add(u8::from(interior && child.kind == EventKind::TotalReflect)),
        partial_reflections: node
            .partial_reflections
            .saturating_add(u8::from(interior && child.kind == EventKind::Reflect)),
        optical,
    }
}

/// `true` when the octahedral positions of two exit directions are not continuous between them.
///
/// For `z < 0` the encoding folds, and its position jumps across `x = 0` and `y = 0`: two nearby
/// directions on either side of such a plane have positions far apart, and their difference is no
/// slope. A pair that has a direction on the folded half and differs in the sign of `x` or `y`
/// counts as crossing, so its branch gets per-bin records.
#[must_use]
pub fn crosses_oct_seam(a: Vec3, b: Vec3) -> bool {
    (a.z < 0.0 || b.z < 0.0) && (a.x * b.x < 0.0 || a.y * b.y < 0.0)
}

/// The leaf a node ends in, with its flags (direct, glare, extraordinary, total-reflection
/// dominated, bounce count).
pub(super) fn leaf_of(node: &Node, weight: [f32; COMB_LEN]) -> Leaf {
    let mut flags = 0;
    if node.depth == 0 {
        flags |= FLAG_DIRECT;
    }
    if node.glare {
        flags |= FLAG_GLARE;
    }
    if node.state.is_ext {
        flags |= FLAG_EXTRAORDINARY;
    }
    if node.total_reflections > 0 && node.partial_reflections == 0 {
        flags |= FLAG_TIR_DOMINATED;
    }
    let bounces = node
        .total_reflections
        .saturating_add(node.partial_reflections);
    flags |= u32::from(bounces) << BOUNCE_SHIFT;
    Leaf {
        node: node.id,
        sig: node.sig,
        branch: node.branch,
        dir: node.ray.dir.normalize_or_zero(),
        weight,
        smooth: node.state.stokes.map(|s| s.intensity()),
        depth: node.optical,
        flags,
    }
}
