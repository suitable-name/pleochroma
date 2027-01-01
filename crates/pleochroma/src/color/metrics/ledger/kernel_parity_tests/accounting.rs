//! What the comparison counts: the leaves of both walkers in one form, the verdict on a cell,
//! the pairing of leaves, the energy bins and the Brightness.
//!
//! The tree's side is read from the tree alone and the chain's side from the ledger alone.
//! Both sides' leaves then go through the same functions.

use glam::Vec3;
use std::collections::BTreeMap;

use super::super::{
    super::model::{CHAIN_CUTOFF, DOWN_FACING_Y, STANDARD_HEAD_DEG},
    CellRecord, Head, LeafKind, Ledger, Sky,
};
use crate::{
    geometry::plane::GpuFacetPlane,
    renderer::path_cache::{
        build::{MAX_NODES_PER_TREE, Tree},
        record::{FLAG_DIRECT, FLAG_GLARE, REFERENCE_SLOT},
    },
};

/// How far the direction and the weight of two leaves of one branch may be apart.
pub(super) const LEAF_TOLERANCE: f64 = 1.0e-4;

/// Where the energy of a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Bin {
    /// Reflected off the outside.
    Glare,
    /// Left the stone through this surface.
    Facet(usize),
    /// A refracted escape whose surface is not known.
    NoFacet,
    /// Reached no leaf.
    Unresolved,
}

/// One leaf of either walker.
#[derive(Clone, Copy, Debug)]
pub(super) struct Way {
    pub(super) bin: Bin,
    pub(super) dir: Vec3,
    pub(super) down_facing: bool,
    /// The share of the cell's light at the wavelength of the comparison.
    pub(super) weight: f64,
}

/// What one walker says of one cell.
#[derive(Clone, Debug, Default)]
pub(super) struct Side {
    /// The cell's ray meets the stone.
    pub(super) hit: bool,
    pub(super) ways: Vec<Way>,
    /// The energy that reached no leaf.
    pub(super) unresolved: f64,
    /// The energy the walker cut off at its depth limit.
    pub(super) truncated: f64,
    /// The walker stopped at its node limit.
    pub(super) node_limit: bool,
    /// Branches dropped as not finite.
    pub(super) dropped: u32,
}

impl Side {
    fn is_finite(&self) -> bool {
        self.dropped == 0
            && self.unresolved.is_finite()
            && self.truncated.is_finite()
            && self
                .ways
                .iter()
                .all(|way| way.weight.is_finite() && way.dir.is_finite())
    }

    const fn cut_short(&self) -> bool {
        self.truncated > 0.0 || self.node_limit
    }
}

/// The chain's side of `cell` of `ledger`.
pub(super) fn chain_side(ledger: &Ledger, cell: &CellRecord) -> Side {
    let ways = ledger
        .leaves_of(cell)
        .iter()
        .map(|leaf| Way {
            bin: match leaf.kind {
                LeafKind::Glare => Bin::Glare,
                LeafKind::Refracted => Bin::Facet(usize::from(leaf.exit_facet)),
            },
            dir: leaf.dir,
            down_facing: leaf.down_facing,
            weight: f64::from(leaf.weight),
        })
        .collect();
    Side {
        hit: cell.on_stone,
        ways,
        unresolved: f64::from(cell.unresolved),
        ..Side::default()
    }
}

/// The tree's side of a cell of the stone of `planes`; `entry_down` says that the surface the
/// camera ray meets first faces down, which is the surface of the glare leaf.
///
/// A tree whose only leaf is its root's is a camera ray that misses the stone. Weights are the
/// absorption-free ones of the reference slot, and the energy without a leaf is the pruned
/// power of the same slot.
pub(super) fn tree_side(tree: &Tree, planes: &[GpuFacetPlane], entry_down: bool) -> Side {
    let miss = matches!(&tree.leaves[..], [leaf] if leaf.flags & FLAG_DIRECT != 0);
    let ways = tree
        .leaves
        .iter()
        .filter(|_| !miss)
        .map(|leaf| {
            let (bin, down_facing) = if leaf.flags & FLAG_GLARE != 0 {
                (Bin::Glare, entry_down)
            } else {
                tree.exit_facet(leaf, planes.len())
                    .map_or((Bin::NoFacet, false), |facet| {
                        let down = planes[facet].normal[1] < DOWN_FACING_Y;
                        (Bin::Facet(facet), down)
                    })
            };
            Way {
                bin,
                dir: leaf.dir,
                down_facing,
                weight: f64::from(leaf.smooth[REFERENCE_SLOT]),
            }
        })
        .collect();
    Side {
        hit: !miss,
        ways,
        unresolved: tree.pruned.iter().map(|p| f64::from(p.hero)).sum(),
        truncated: f64::from(tree.truncated),
        node_limit: tree.nodes.len() >= MAX_NODES_PER_TREE,
        dropped: tree.non_finite_dropped,
    }
}

/// Why a cell is a failure of the comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    /// One walker hits the stone and the other misses it.
    HitMask,
    /// A walker dropped a branch as not finite, or holds a number that is not finite.
    NotFinite,
    /// A refracted leaf of the tree has no surface.
    NoFacet,
}

/// What is done with a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Both walkers miss: the cell is in no bin.
    Miss,
    /// The leaves and the bins are compared.
    Compare,
    /// The tree was cut short: the cell is left out and counted.
    Truncated,
    Fault(Fault),
}

/// The verdict on a cell: the hit masks first, then what is not finite, then the missing
/// surfaces, and only then the exclusion of a tree that was cut short.
pub(super) fn judge(chain: &Side, tree: &Side) -> Verdict {
    if chain.hit != tree.hit {
        return Verdict::Fault(Fault::HitMask);
    }
    if !chain.is_finite() || !tree.is_finite() {
        return Verdict::Fault(Fault::NotFinite);
    }
    if !chain.hit {
        return Verdict::Miss;
    }
    if tree.ways.iter().any(|way| way.bin == Bin::NoFacet) {
        return Verdict::Fault(Fault::NoFacet);
    }
    if chain.cut_short() || tree.cut_short() {
        return Verdict::Truncated;
    }
    Verdict::Compare
}

/// The number of cells per verdict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) misses: u32,
    pub(super) compared: u32,
    pub(super) truncated: u32,
    pub(super) mask_faults: u32,
    pub(super) not_finite: u32,
    pub(super) no_facet: u32,
}

impl Counts {
    pub(super) const fn add(&mut self, verdict: Verdict) {
        let count = match verdict {
            Verdict::Miss => &mut self.misses,
            Verdict::Compare => &mut self.compared,
            Verdict::Truncated => &mut self.truncated,
            Verdict::Fault(Fault::HitMask) => &mut self.mask_faults,
            Verdict::Fault(Fault::NotFinite) => &mut self.not_finite,
            Verdict::Fault(Fault::NoFacet) => &mut self.no_facet,
        };
        *count += 1;
    }

    /// The cells with a fault: hit mask, not finite, no surface.
    pub(super) const fn faults(&self) -> [u32; 3] {
        [self.mask_faults, self.not_finite, self.no_facet]
    }

    /// At most a tenth of the eligible hit cells were left out.
    pub(super) const fn exclusion_within_limit(&self) -> bool {
        self.truncated * 10 <= self.compared + self.truncated
    }
}

/// Whether a leaf is heavy enough that the other walker must hold it too.
pub(super) fn is_required(way: &Way) -> bool {
    way.weight >= 2.0 * f64::from(CHAIN_CUTOFF)
}

/// Pairs the leaves of one cell one-to-one by direction and weight and returns how many
/// required leaves of the tree and of the chain found no partner.
///
/// A leaf below twice the cutoff need not have a partner and may be one.
pub(super) fn unpaired(tree: &[Way], chain: &[Way]) -> [usize; 2] {
    let mut candidates = Vec::new();
    for (t, ours) in tree.iter().enumerate() {
        for (c, theirs) in chain.iter().enumerate() {
            let turn = f64::from((ours.dir - theirs.dir).length());
            let share = (ours.weight - theirs.weight).abs();
            if turn <= LEAF_TOLERANCE && share <= LEAF_TOLERANCE {
                let required = u8::from(is_required(ours)) + u8::from(is_required(theirs));
                candidates.push((required, turn + share, t, c));
            }
        }
    }
    // Pairs of two required leaves first, then the closest.
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let mut tree_used = vec![false; tree.len()];
    let mut chain_used = vec![false; chain.len()];
    for (_, _, t, c) in candidates {
        if !tree_used[t] && !chain_used[c] {
            tree_used[t] = true;
            chain_used[c] = true;
        }
    }
    let left = |ways: &[Way], used: &[bool]| {
        ways.iter()
            .zip(used)
            .filter(|&(way, &used)| !used && is_required(way))
            .count()
    };
    [left(tree, &tree_used), left(chain, &chain_used)]
}

/// Half the sum of the differences of the two walkers' energy over the bins, from 0 to 1.
pub(super) fn bin_distance(chain: &Side, tree: &Side) -> f64 {
    let mut bins: BTreeMap<Bin, f64> = BTreeMap::new();
    for (side, sign) in [(chain, 1.0), (tree, -1.0)] {
        for way in &side.ways {
            let signed = sign * way.weight;
            *bins.entry(way.bin).or_default() += signed;
        }
        let signed = sign * side.unresolved;
        *bins.entry(Bin::Unresolved).or_default() += signed;
    }
    0.5 * bins.values().copied().map(f64::abs).sum::<f64>()
}

/// The Brightness of one cell in points: what the eye gets of its leaves under the standard
/// sky with the standard head.
pub(super) fn brightness(ways: &[Way], eye: Vec3) -> f64 {
    let sky = Sky::standard();
    let head = Head::soft(STANDARD_HEAD_DEG);
    let seen: f64 = ways
        .iter()
        .map(|way| {
            let light = sky.light_toward(way.dir, way.down_facing, eye, eye, head);
            way.weight * f64::from(light.seen)
        })
        .sum();
    100.0 * seen
}
