//! The deterministic branch tree of one camera ray, and its conversion to exit records.
//!
//! A tree is traced for one hero wavelength of the comb: the geometry follows the hero, and the
//! Stokes vector of all eight comb channels rides along, as in the path tracer's own bounce loop.
//! Each node also sums the optical-depth coefficients of its interior segments. The Stokes
//! vectors are absorption-free and a node's absorbed intensity per channel is the Stokes
//! intensity times `exp(-tau)`; the absorbed intensity decides the pruning and the residual, the
//! absorption-free intensity is what a leaf's record stores (`record` says why). The cache needs
//! three kinds of tree per position:
//!
//! - the **reference** tree at 560 nm, whose leaves become merged records (one direction, eight
//!   weights);
//! - the **neighbour** trees at 510 and 610 nm, whose matching leaves give the dispersion
//!   derivative of the direction and the wavelength trend of the weights (`trended_weights`);
//! - **per-bin** trees, one per comb wavelength, for the branches whose facet sequence is not the
//!   same at all three (these become `PER_BIN` records, one wavelength each). They prune like the
//!   reference tree, by the heaviest channel, so every bin of a branch that survives in any bin
//!   has its record and the cover test finds the branch whatever bin its hero falls in.
//!
//! Two leaves are the same branch when their signatures agree: the hash of the ordered facet ids,
//! event kinds and eigenmode labels. A branch is merged only if every ancestor and the leaf itself
//! exist in both neighbour trees and no channel took a different total-reflection decision than
//! the hero anywhere on the way. Branches whose weight is within a factor of
//! [`NEAR_CUTOFF_FACTOR`] of the cutoff are exempt from the presence test, since a branch that
//! just fell under the cutoff in a neighbour tree is not a dispersion split.

use glam::{Vec2, Vec3};

use super::{
    bounce::{Child, PathState, expand_counted, prepare_bounce_input, segment_principal_depths},
    eligibility::{PathCacheOff, check_material},
    record::{
        COMB_LEN, COMB_NM, DEPTH_LEN, DispersionShift, ExitRecord, REFERENCE_SLOT, depth_dot,
        oct_encode,
    },
    signature::{BRANCH_SIG_SEED, fold_sig},
};
mod merged;
mod nodes;
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            FieldSolveFailures, Ray,
            absorption::spectral_absorption,
            camera::HitRecord,
            intersect_stone::intersect_stone_soa_side,
            refraction::{RayMaterialContext, RayWavelengthCache},
            transport::PreparedMaterial,
        },
    },
    simd::PlanesSoA32,
};
pub(super) use merged::{Covered, Merge, per_bin_records};
pub use nodes::crosses_oct_seam;
use nodes::{leaf_of, miss_record, root_node, successor};

#[cfg(test)]
thread_local! {
    /// Trees traced on this thread: the probe of the tests that a miss traces none.
    pub(super) static TREES_TRACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The first hit of a camera ray against the stone and whether it enters, if any.
type FirstHit = Option<(HitRecord, Option<bool>)>;

/// Dispersion (`n_G - n_B`, gemological) above which every branch gets per-bin records.
pub const DISPERSION_GATE_BG: f32 = 0.030;

/// Slot of the lower derivative wavelength (510 nm).
pub const LOWER_SLOT: usize = REFERENCE_SLOT - 1;
/// Slot of the upper derivative wavelength (610 nm).
pub const UPPER_SLOT: usize = REFERENCE_SLOT + 1;

/// A branch lighter than this many cutoffs may be missing from a neighbour tree.
pub const NEAR_CUTOFF_FACTOR: f32 = 4.0;

/// Largest octahedral step between the neighbour directions that still counts as smooth.
const MAX_OCT_STEP: f32 = 0.25;

/// Smallest factor the wavelength trend may apply to a merged record's weight.
///
/// The trend is a small correction; a factor below this bound means the linear model does not
/// describe the branch.
const MIN_WEIGHT_TREND: f32 = 0.5;

/// Largest factor the wavelength trend may apply to a merged record's weight.
///
/// The trend is a small correction; a factor above this bound means the linear model does not
/// describe the branch.
const MAX_WEIGHT_TREND: f32 = 2.0;

/// Hard cap on the nodes of one tree; the rest of the energy goes to the residual.
pub const MAX_NODES_PER_TREE: usize = 4096;

/// Offset of a restarted ray along its direction, as in the path tracer's bounce loop.
const RESTART: f32 = 1.0e-4;

const NO_PARENT: u32 = u32::MAX;

/// Gemological dispersion `|n(430.8 nm) - n(686.7 nm)|` of a material.
#[must_use]
pub fn dispersion_b_minus_g(material: &GemMaterial) -> f32 {
    (material.dispersion.evaluate(430.8) - material.dispersion.evaluate(686.7)).abs()
}

/// `true` when the material's indices differ between 510 and 610 nm.
#[must_use]
pub fn is_dispersive(material: &GemMaterial) -> bool {
    let (n_lo, n_hi) = (
        material.dispersion.evaluate(510.0),
        material.dispersion.evaluate(610.0),
    );
    let (e_lo, e_hi) = (
        material.extraordinary_index_at(510.0, n_lo),
        material.extraordinary_index_at(610.0, n_hi),
    );
    (n_lo - n_hi).abs() > 1.0e-6 || (e_lo - e_hi).abs() > 1.0e-6
}

/// The principal absorption coefficients of `material` at each of `lambdas`: the band sums the
/// tracer's wavelength cache builds its tensors from.
///
/// Slots `DEPTH_O` (the `o_ray` bands), `DEPTH_E` (`e_ray`) and `DEPTH_BETA` (`beta_ray`, zero
/// without one) of `record`.
#[must_use]
pub fn principal_alphas(
    material: &GemMaterial,
    lambdas: &[f32; COMB_LEN],
) -> [[f32; DEPTH_LEN]; COMB_LEN] {
    let absorption = &material.absorption;
    std::array::from_fn(|k| {
        let lambda = lambdas[k];
        [
            spectral_absorption(&absorption.o_ray, lambda),
            spectral_absorption(&absorption.e_ray, lambda),
            absorption
                .beta_ray
                .as_deref()
                .map_or(0.0, |bands| spectral_absorption(bands, lambda)),
        ]
    })
}

/// `true` when a band of `material` has a peak that is not zero: the material absorbs somewhere.
///
/// A colorless stone (no bands, or only zero-peak bands, as `GemMaterial::new_custom` makes)
/// has no optical depth, so its records carry zero depth.
fn absorbs(material: &GemMaterial) -> bool {
    let absorption = &material.absorption;
    absorption
        .o_ray
        .iter()
        .chain(&absorption.e_ray)
        .chain(absorption.beta_ray.iter().flatten())
        .any(|band| band.peak.abs() > 0.0)
}

/// The weights of a merged record with the wavelength trend the neighbour trees show.
///
/// `reference` is the reference leaf's weights. `own_lower` is the lower neighbour leaf's weight
/// for its own wavelength (`LOWER_SLOT`) and `own_upper` the upper neighbour leaf's weight for its
/// own wavelength (`UPPER_SLOT`). A tree traced at another wavelength meets the facets at slightly
/// different angles, so it gives its own wavelength a weight that differs from the reference
/// tree's by a factor that is linear in the index shift. The ratios of the own weights to the
/// reference weights at the two neighbour slots differ by the slope of that line (the two shifts
/// differ by one), and each weight is scaled by `1 + slope * shift`, limited to
/// [`MIN_WEIGHT_TREND`] .. [`MAX_WEIGHT_TREND`]. The weight at the reference slot is unchanged.
///
/// `reference` comes back unchanged when a reference weight at a neighbour slot is not a positive
/// finite number or a ratio is not finite.
pub(super) fn trended_weights(
    reference: &[f32; COMB_LEN],
    (own_lower, own_upper): (f32, f32),
    shifts: &[f32; COMB_LEN],
) -> [f32; COMB_LEN] {
    let reference_lower = reference[LOWER_SLOT];
    let reference_upper = reference[UPPER_SLOT];
    let usable = |weight: f32| weight.is_finite() && weight > 0.0;
    if !usable(reference_lower) || !usable(reference_upper) {
        return *reference;
    }
    let slope = own_upper / reference_upper - own_lower / reference_lower;
    if !slope.is_finite() {
        return *reference;
    }
    std::array::from_fn(|k| {
        let factor = shifts[k]
            .mul_add(slope, 1.0)
            .clamp(MIN_WEIGHT_TREND, MAX_WEIGHT_TREND);
        reference[k] * factor
    })
}

/// The path tracer's material context and wavelength cache for one hero wavelength of the comb.
pub struct HeroContext<'a> {
    /// The per-ray material context (comb wavelengths, hero slot).
    pub(crate) ctx: RayMaterialContext<'a>,
    /// Quantities cached per comb (indices, absorption tensors, zone tables).
    pub(crate) cache: RayWavelengthCache,
}

#[derive(Clone, Copy)]
struct Node {
    id: u32,
    ray: Ray,
    state: PathState,
    prev_plane: Option<Vec3>,
    depth: u32,
    sig: u64,
    branch: [u32; 2],
    diverged: bool,
    glare: bool,
    total_reflections: u8,
    partial_reflections: u8,
    optical: [f32; DEPTH_LEN],
}

/// What a tree remembers of each node.
#[derive(Clone, Copy, Debug)]
pub struct NodeInfo {
    /// Signature of the facet sequence up to and including this node.
    pub sig: u64,
    /// Index of the parent node (`u32::MAX` for the root).
    pub parent: u32,
    /// A channel took a different total-reflection decision than the hero on the way here.
    pub diverged: bool,
    /// Largest channel intensity when the node was created.
    pub weight: f32,
}

/// A branch that left the stone (or the camera ray that never entered it).
#[derive(Clone, Copy, Debug)]
pub struct Leaf {
    /// Index of the node that exits.
    pub node: u32,
    /// Branch signature.
    pub sig: u64,
    /// The two-lane branch signature (the tracer's, `signature::branch_step`).
    pub branch: [u32; 2],
    /// Exit direction at the tree's hero wavelength.
    pub dir: Vec3,
    /// Stokes intensity of every comb channel, absorption included.
    pub weight: [f32; COMB_LEN],
    /// Stokes intensity of every comb channel without the absorption the optical-depth
    /// coefficients describe: what a record stores. Equal to `weight` where nothing is carried as
    /// optical depth.
    pub smooth: [f32; COMB_LEN],
    /// The branch's optical-depth coefficients (`bounce::segment_principal_depths`, summed).
    pub depth: [f32; DEPTH_LEN],
    /// Record flags (without the bin).
    pub flags: u32,
}

/// A branch dropped under the cutoff.
#[derive(Clone, Copy, Debug)]
pub struct Pruned {
    /// Node the dropped branch would have been a child of.
    pub parent: u32,
    /// Signature of the dropped child (the parent's own signature for a ray that leaks out of
    /// the stone without a facet: the tracer resolves such a ray through `interior_exit_hit` or
    /// ends it without radiance, so the residual counts its energy).
    pub child_sig: u64,
    /// Mean of the eight channel intensities.
    pub mean: f32,
    /// Intensity of the tree's hero channel.
    pub hero: f32,
}

/// The branch tree of one ray at one hero wavelength.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// Every node, parents before children.
    pub nodes: Vec<NodeInfo>,
    /// Every leaf, in discovery order.
    pub leaves: Vec<Leaf>,
    /// Every dropped branch.
    pub pruned: Vec<Pruned>,
    /// Spectral-mean weight of the branches that reached the bounce cap still inside the stone.
    ///
    /// The path tracer loses the same energy, so it is neither a record nor a residual.
    pub truncated: f32,
    /// Child branches dropped because the weight judged for pruning was NaN.
    ///
    /// They are neither a leaf nor a residual: a NaN would poison the residual sum.
    pub non_finite_dropped: u32,
    /// The crystal field solves that failed while the tree was traced.
    pub field_solve_failures: FieldSolveFailures,
    node_sigs: Vec<u64>,
    leaf_index: Vec<(u64, u32)>,
}

impl Tree {
    pub(super) fn finish(&mut self) {
        self.node_sigs = self.nodes.iter().map(|n| n.sig).collect();
        self.node_sigs.sort_unstable();
        self.node_sigs.dedup();
        self.leaf_index = self
            .leaves
            .iter()
            .enumerate()
            .map(|(i, leaf)| (leaf.sig, u32::try_from(i).unwrap_or(u32::MAX)))
            .collect();
        self.leaf_index.sort_unstable();
    }

    /// `true` when a node with this signature exists.
    #[must_use]
    pub fn has_node(&self, sig: u64) -> bool {
        self.node_sigs.binary_search(&sig).is_ok()
    }

    /// The leaf with this signature, if any.
    #[must_use]
    pub fn find_leaf(&self, sig: u64) -> Option<&Leaf> {
        let at = self
            .leaf_index
            .binary_search_by_key(&sig, |&(s, _)| s)
            .ok()?;
        self.leaves.get(self.leaf_index[at].1 as usize)
    }

    /// The signature of the leaf carrying the most energy (0 when there is none).
    #[must_use]
    pub fn dominant_signature(&self) -> u64 {
        self.leaves
            .iter()
            .filter(|leaf| mean_of(&leaf.weight).is_finite())
            .max_by(|a, b| mean_of(&a.weight).total_cmp(&mean_of(&b.weight)))
            .map_or(0, |leaf| leaf.sig)
    }
}

fn mean_of(weights: &[f32; COMB_LEN]) -> f32 {
    weights.iter().sum::<f32>() / COMB_LEN as f32
}

/// What one position produces.
#[derive(Clone, Debug)]
pub struct PositionOutput {
    /// The exit records, merged first, then per-bin by wavelength.
    pub records: Vec<ExitRecord>,
    /// Summed spectral-mean weight of the dropped branches.
    pub residual: f32,
    /// Signature of the dominant branch (0 for a camera ray that misses the stone).
    pub signature: u64,
    /// The failed field solves of the position's trees: its records are then incomplete.
    pub field_solve_failures: FieldSolveFailures,
}

/// What a bounce expanded into, with the geometry the children need.
struct Expanded {
    children: Vec<Child>,
    failed: FieldSolveFailures,
    hit_point: Vec3,
    plane_normal: Vec3,
    segment: [f32; DEPTH_LEN],
}

/// Everything a tree trace reads.
pub struct TraceKit<'s, 'a> {
    planes: &'s [GpuFacetPlane],
    plane_soa: &'s PlanesSoA32,
    heroes: [HeroContext<'a>; COMB_LEN],
    max_bounces: u32,
    cutoff: f32,
    dispersive: bool,
    all_per_bin: bool,
    /// The material absorbs: the nodes' Stokes vectors are absorption-free and the absorption is
    /// the optical-depth coefficients' (`exp(-tau)` per channel).
    absorbs: bool,
    comb_alphas: [[f32; DEPTH_LEN]; COMB_LEN],
    /// The dispersion index shift at each comb wavelength (zero at the reference slot).
    comb_shifts: [f32; COMB_LEN],
}

impl<'s, 'a> TraceKit<'s, 'a> {
    /// Builds the eight hero contexts of the material's comb.
    ///
    /// `dispersion_gate` is the gemological dispersion above which every branch gets per-bin
    /// records ([`DISPERSION_GATE_BG`]).
    ///
    /// # Errors
    ///
    /// Returns the reason when the material is one the cache does not trace: color zones, a
    /// scattering medium, oriented inclusions or a play-of-color look
    /// ([`check_material`]).
    pub fn new(
        planes: &'s [GpuFacetPlane],
        plane_soa: &'s PlanesSoA32,
        prepared: &PreparedMaterial<'a>,
        (max_bounces, cutoff): (u32, f32),
        dispersion_gate: f32,
    ) -> Result<Self, PathCacheOff> {
        check_material(prepared.material())?;
        let heroes = std::array::from_fn(|hero| {
            let (ctx, cache) = prepared.ray_context(COMB_NM, hero);
            HeroContext { ctx, cache }
        });
        let shift = DispersionShift::new(prepared.material());
        Ok(Self {
            planes,
            plane_soa,
            heroes,
            max_bounces,
            cutoff,
            dispersive: is_dispersive(prepared.material()),
            all_per_bin: dispersion_b_minus_g(prepared.material()) > dispersion_gate,
            absorbs: absorbs(prepared.material()),
            comb_alphas: principal_alphas(prepared.material(), &COMB_NM),
            comb_shifts: COMB_NM.map(|lambda| shift.at(lambda)),
        })
    }

    /// The absorbed intensity of every comb channel of `stokes`, a branch with the optical-depth
    /// coefficients `optical`.
    fn absorbed(
        &self,
        stokes: &[StokesVector; COMB_LEN],
        optical: &[f32; DEPTH_LEN],
    ) -> [f32; COMB_LEN] {
        std::array::from_fn(|k| {
            let free = stokes[k].intensity();
            if self.absorbs {
                free * (-depth_dot(optical, &self.comb_alphas[k])).exp()
            } else {
                free
            }
        })
    }

    /// `true` when every branch gets per-bin records (the material gate).
    #[must_use]
    pub const fn all_per_bin(&self) -> bool {
        self.all_per_bin
    }

    /// A record's comb weights with its absorption applied at the comb wavelengths: what the tree
    /// carried for the branch.
    ///
    /// For the position probe and tests; phase B evaluates the absorption at the sample's
    /// wavelengths instead.
    #[must_use]
    pub fn comb_weights(&self, record: &ExitRecord) -> [f32; COMB_LEN] {
        let smooth = record.weights();
        if !record.has_depth() {
            return smooth;
        }
        std::array::from_fn(|k| smooth[k] * (-record.optical_depth(self.comb_alphas[k])).exp())
    }

    /// Traces the branch tree of `primary` for the hero wavelength in comb slot `hero`; a branch
    /// is followed while the heaviest absorbed channel intensity reaches the cutoff.
    #[must_use]
    pub fn trace(&self, primary: Ray, hero: usize) -> Tree {
        self.trace_pruned(primary, hero, false, None)
    }

    /// [`Self::trace`] that judges a branch by the absorbed intensity of the hero's own bin.
    #[cfg(test)]
    #[must_use]
    pub(super) fn trace_pruned_by_own_bin(&self, primary: Ray, hero: usize) -> Tree {
        self.trace_pruned(primary, hero, true, None)
    }

    /// The tree of [`Self::trace`]; `own_bin` judges a branch by the hero channel instead of the
    /// heaviest one. `first` is the already known primary hit of `primary` (it does not depend on
    /// the wavelength), so the trees of one position intersect the camera ray once.
    fn trace_pruned(&self, primary: Ray, hero: usize, own_bin: bool, first: FirstHit) -> Tree {
        #[cfg(test)]
        TREES_TRACED.with(|count| count.set(count.get() + 1));
        let mut tree = Tree::default();
        tree.nodes.push(NodeInfo {
            sig: 0,
            parent: NO_PARENT,
            diverged: false,
            weight: 1.0,
        });
        let mut stack = vec![root_node(primary)];
        while let Some(node) = stack.pop() {
            if node.depth >= self.max_bounces {
                tree.truncated += mean_of(&self.absorbed(&node.state.stokes, &node.optical));
                continue;
            }
            let hit = match first {
                Some(known) if node.depth == 0 => Some(known),
                _ => self.intersect(node.ray),
            };
            let Some((hit, entering)) = hit else {
                let weight = self.absorbed(&node.state.stokes, &node.optical);
                if node.state.inside {
                    // A ray inside the stone that meets no facet: the tracer resolves it through
                    // `interior_exit_hit` or ends it without radiance, so the residual counts
                    // its energy.
                    tree.pruned.push(Pruned {
                        parent: node.id,
                        child_sig: node.sig,
                        mean: mean_of(&weight),
                        hero: weight[hero],
                    });
                } else {
                    tree.leaves.push(leaf_of(&node, weight));
                }
                continue;
            };
            let facet = hit.facet_idx;
            let Expanded {
                children,
                failed,
                hit_point,
                plane_normal,
                segment,
            } = self.expand_node(&node, hit, entering, hero);
            tree.field_solve_failures.merge(failed);
            let optical: [f32; DEPTH_LEN] = std::array::from_fn(|p| node.optical[p] + segment[p]);
            self.record_boundary_loss(&mut tree, &node, &children, &optical, hero);
            for child in children {
                let mut next = successor(&node, &child, facet, (hit_point, plane_normal), optical);
                // Edge rounding only, as the tracer: a bent normal can send the ray through
                // the facet it left.
                next.ray = crate::optics::raytracer::restart_before_crossed_facet(
                    next.ray,
                    next.state.inside,
                    self.plane_soa,
                    self.heroes[hero].ctx.material.edge_rounding_radius,
                    facet,
                );
                let weights = self.absorbed(&next.state.stokes, &next.optical);
                let heaviest = weights.iter().fold(0.0_f32, |a, &w| a.max(w));
                let hero_weight = weights[hero];
                let judged = if own_bin { hero_weight } else { heaviest };
                if judged.is_nan() {
                    tree.non_finite_dropped = tree.non_finite_dropped.saturating_add(1);
                    continue;
                }
                if judged < self.cutoff || tree.nodes.len() >= MAX_NODES_PER_TREE {
                    tree.pruned.push(Pruned {
                        parent: node.id,
                        child_sig: next.sig,
                        mean: mean_of(&weights),
                        hero: hero_weight,
                    });
                    continue;
                }
                let id = u32::try_from(tree.nodes.len()).unwrap_or(u32::MAX);
                tree.nodes.push(NodeInfo {
                    sig: next.sig,
                    parent: node.id,
                    diverged: next.diverged,
                    weight: heaviest,
                });
                stack.push(Node { id, ..next });
            }
        }
        tree.finish();
        tree
    }

    fn record_boundary_loss(
        &self,
        tree: &mut Tree,
        node: &Node,
        children: &[Child],
        optical: &[f32; DEPTH_LEN],
        hero: usize,
    ) {
        // A companion-only outgoing channel must trigger per-bin retrace even if all the
        // hero's outgoing branches are pruned. A failed hero has no usable direction.
        if children.iter().all(|child| child.diverged) {
            tree.nodes[node.id as usize].diverged = true;
        }
        if children.is_empty() {
            let weights = self.absorbed(&node.state.stokes, optical);
            tree.pruned.push(Pruned {
                parent: node.id,
                child_sig: node.sig,
                mean: mean_of(&weights),
                hero: weights[hero],
            });
        }
    }

    /// One facet event: the path tracer's per-hit set-up, then the physics of the bounce.
    fn expand_node(
        &self,
        node: &Node,
        hit: HitRecord,
        entering: Option<bool>,
        hero: usize,
    ) -> Expanded {
        let hit_point = node.ray.origin + hit.t * node.ray.dir;
        let input = prepare_bounce_input(
            &self.heroes[hero],
            self.planes,
            node.state,
            node.ray,
            &hit,
            entering,
            node.prev_plane,
        );
        let (children, failed) = expand_counted(&input);
        Expanded {
            children,
            failed,
            hit_point,
            plane_normal: input.plane_normal,
            segment: if self.absorbs {
                segment_principal_depths(&self.heroes[hero], &node.state, entering, hit.t)
            } else {
                [0.0; DEPTH_LEN]
            },
        }
    }

    /// The first facet hit of `ray` against the stone.
    fn intersect(&self, ray: Ray) -> FirstHit {
        intersect_stone_soa_side(
            ray,
            self.plane_soa,
            self.planes.len(),
            crate::geometry::tool::PreparedTools::none(),
        )
    }

    /// The records, residual and dominant signature of one camera ray.
    ///
    /// The primary intersection does not depend on the wavelength, so it is made once: a ray that
    /// misses the stone is one direct-view record with no tree traced, at any dispersion; a ray
    /// that hits gives its hit to every tree of the position.
    #[must_use]
    pub fn position(&self, primary: Ray) -> PositionOutput {
        let Some(first) = self.intersect(primary) else {
            return PositionOutput {
                records: vec![miss_record(primary)],
                residual: 0.0,
                signature: 0,
                field_solve_failures: FieldSolveFailures::NONE,
            };
        };
        let first = Some(first);
        if self.all_per_bin {
            return self.per_bin_only(primary, first);
        }
        let reference = self.trace_pruned(primary, REFERENCE_SLOT, false, first);
        let neighbours = self.dispersive.then(|| {
            (
                self.trace_pruned(primary, LOWER_SLOT, false, first),
                self.trace_pruned(primary, UPPER_SLOT, false, first),
            )
        });
        let mut failed = reference.field_solve_failures;
        if let Some((lower, upper)) = &neighbours {
            failed.merge(lower.field_solve_failures);
            failed.merge(upper.field_solve_failures);
        }
        let merge = self.merge(&reference, neighbours.as_ref());
        let mut records = merge.records;
        let mut residual = merge.residual;
        if merge.bins_needed {
            for hero in 0..COMB_LEN {
                let tree = self.trace_pruned(primary, hero, false, first);
                failed.merge(tree.field_solve_failures);
                residual += per_bin_records(
                    &tree,
                    hero,
                    Covered {
                        leaves: &merge.ok_leaf_sigs,
                        nodes: &merge.ok_node_sigs,
                        unmerged: &merge.unmerged_node_sigs,
                    },
                    &mut records,
                );
            }
        }
        PositionOutput {
            records,
            residual,
            signature: reference.dominant_signature(),
            field_solve_failures: failed,
        }
    }

    /// Every branch as per-bin records (the dispersion gate): no merging, no neighbour trees.
    fn per_bin_only(&self, primary: Ray, first: FirstHit) -> PositionOutput {
        let mut records = Vec::new();
        let mut residual = 0.0;
        let mut signature = 0;
        let mut failed = FieldSolveFailures::NONE;
        for hero in 0..COMB_LEN {
            let tree = self.trace_pruned(primary, hero, false, first);
            failed.merge(tree.field_solve_failures);
            if hero == REFERENCE_SLOT {
                signature = tree.dominant_signature();
            }
            residual += per_bin_records(&tree, hero, Covered::default(), &mut records);
        }
        PositionOutput {
            records,
            residual,
            signature,
            field_solve_failures: failed,
        }
    }

    /// Merged records of the reference tree, and which branches still need per-bin records.
    pub(super) fn merge(&self, reference: &Tree, neighbours: Option<&(Tree, Tree)>) -> Merge {
        let near = NEAR_CUTOFF_FACTOR * self.cutoff;
        let mut node_ok = vec![true; reference.nodes.len()];
        for (i, info) in reference.nodes.iter().enumerate() {
            let parent_ok = if info.parent == NO_PARENT {
                true
            } else {
                node_ok[info.parent as usize]
            };
            let present =
                neighbours.is_none_or(|(lo, hi)| lo.has_node(info.sig) && hi.has_node(info.sig));
            node_ok[i] = parent_ok && !info.diverged && (present || info.weight < near);
        }

        let mut records = Vec::new();
        let mut ok_leaf_sigs = Vec::new();
        let mut bins_needed = node_ok.iter().any(|&ok| !ok);
        for leaf in &reference.leaves {
            let mut ok = node_ok[leaf.node as usize];
            let mut ddir = Vec2::ZERO;
            let mut weights = leaf.smooth;
            if ok && let Some((lo, hi)) = neighbours {
                match (lo.find_leaf(leaf.sig), hi.find_leaf(leaf.sig)) {
                    (Some(a), Some(b)) => {
                        let step = oct_encode(b.dir) - oct_encode(a.dir);
                        if crosses_oct_seam(a.dir, b.dir) || step.abs().max_element() > MAX_OCT_STEP
                        {
                            ok = false;
                        } else {
                            ddir = step;
                            weights = trended_weights(
                                &leaf.smooth,
                                (a.smooth[LOWER_SLOT], b.smooth[UPPER_SLOT]),
                                &self.comb_shifts,
                            );
                        }
                    }
                    _ => ok = reference.nodes[leaf.node as usize].weight < near,
                }
            }
            if ok {
                // The weights are the reference tree's, with the wavelength trend of the
                // neighbour trees where both neighbour leaves exist.
                records.push(
                    ExitRecord::new(leaf.dir, ddir, weights, leaf.flags, fold_sig(leaf.branch))
                        .with_depth(leaf.depth),
                );
                ok_leaf_sigs.push(leaf.sig);
            } else {
                bins_needed = true;
            }
        }
        ok_leaf_sigs.sort_unstable();

        let mut ok_node_sigs: Vec<u64> = reference
            .nodes
            .iter()
            .zip(&node_ok)
            .filter(|&(_, &ok)| ok)
            .map(|(info, _)| info.sig)
            .collect();
        ok_node_sigs.sort_unstable();
        let mut unmerged_node_sigs: Vec<u64> = reference
            .nodes
            .iter()
            .zip(&node_ok)
            .filter(|&(_, &ok)| !ok)
            .map(|(info, _)| info.sig)
            .collect();
        unmerged_node_sigs.sort_unstable();
        let residual: f32 = reference
            .pruned
            .iter()
            .filter(|p| node_ok[p.parent as usize])
            .map(|p| p.mean)
            .sum();
        Merge {
            records,
            residual,
            ok_leaf_sigs,
            ok_node_sigs,
            unmerged_node_sigs,
            bins_needed,
        }
    }
}
