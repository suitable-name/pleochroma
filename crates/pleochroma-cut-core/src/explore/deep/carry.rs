//! The chain utility against the run's base, and the carry rule between two steps.

use super::super::{
    plan::default_target,
    types::{MoveFamily, SenseInputs, WeaknessKind},
    utility::{Utility, path_utility},
};
use std::collections::{BTreeMap, BTreeSet};

/// How far the screening chain utility of a carried child may fall below its parent's.
///
/// Start value until the calibration.
pub const DIP_ALLOWANCE: f32 = 0.10;

/// How far below the run's base the screening chain utility of a carried child may be.
///
/// Start value until the calibration.
pub const ROOT_DIP_FLOOR: f32 = 0.25;

/// The most children of one last-move family carried on after one step.
///
/// Start value until the calibration.
pub const CARRY_PER_FAMILY: usize = 2;

// ---------------------------------------------------------------------------------------------
// Chain utility and the carry rule
// ---------------------------------------------------------------------------------------------

/// What a design is worth against the run's base: the weakness it serves best and its utility.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainUtility {
    /// The target with the best utility: the path's `addresses`.
    pub addresses: WeaknessKind,
    /// The path utility for that target, the other fired weaknesses guarded.
    pub utility: Utility,
}

/// The chain utility of `candidate` against `base`, both at one fidelity.
///
/// Every weakness of `fired` (the base's, most severe first) is tried as the target with the others
/// guarded; when nothing fired, the default targets of `families` (the chain's) are tried with
/// nothing guarded. The best [`path_utility`] wins; a tie keeps the earlier target. `None` when
/// there is no target at all.
#[must_use]
pub fn chain_utility(
    base: &SenseInputs,
    candidate: &SenseInputs,
    fired: &[WeaknessKind],
    families: &BTreeSet<MoveFamily>,
) -> Option<ChainUtility> {
    let mut targets: Vec<WeaknessKind> = fired.to_vec();
    if targets.is_empty() {
        for &family in families {
            let target = default_target(family);
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    let mut best: Option<ChainUtility> = None;
    for target in targets {
        let others: Vec<WeaknessKind> = fired
            .iter()
            .copied()
            .filter(|&kind| kind != target)
            .collect();
        let utility = path_utility(base, candidate, target, &others);
        if best
            .as_ref()
            .is_none_or(|held| utility.utility > held.utility.utility)
        {
            best = Some(ChainUtility {
                addresses: target,
                utility,
            });
        }
    }
    best
}

/// A child as the carry rule sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarryEntry {
    /// The expansion that made it, counted over the run (the base's is 0).
    pub node: usize,
    /// Its job number in that expansion.
    pub job: usize,
    /// The family of its last move.
    pub family: MoveFamily,
    /// Its screening chain utility.
    pub utility: f32,
    /// Its parent's screening chain utility; 0 for a child of the base.
    pub parent_utility: f32,
}

/// Whether the carry rule admits `entry`: at least its parent's utility minus [`DIP_ALLOWANCE`],
/// and at least minus [`ROOT_DIP_FLOOR`].
#[must_use]
pub const fn admits(entry: &CarryEntry) -> bool {
    entry.utility >= entry.parent_utility - DIP_ALLOWANCE && entry.utility >= -ROOT_DIP_FLOOR
}

/// The places in `entries` of the children carried on, best first.
///
/// The admitted ones ([`admits`]) go by utility descending, ties to the lower node and then the
/// lower job, at most [`CARRY_PER_FAMILY`] per family and at most `count` in all.
#[must_use]
pub fn carried(entries: &[CarryEntry], count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len())
        .filter(|&at| admits(&entries[at]))
        .collect();
    order.sort_by(|&a, &b| {
        let (first, second) = (&entries[a], &entries[b]);
        second
            .utility
            .total_cmp(&first.utility)
            .then_with(|| first.node.cmp(&second.node))
            .then_with(|| first.job.cmp(&second.job))
    });
    let mut per_family: BTreeMap<MoveFamily, usize> = BTreeMap::new();
    let mut chosen: Vec<usize> = Vec::new();
    for at in order {
        if chosen.len() >= count {
            break;
        }
        let taken = per_family.entry(entries[at].family).or_insert(0);
        if *taken < CARRY_PER_FAMILY {
            *taken += 1;
            chosen.push(at);
        }
    }
    chosen
}
