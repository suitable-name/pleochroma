//! The move library (blueprint 3.1 and 3.5): twelve families of pure, deterministic generators.
//!
//! A [`Move`] says whether it applies to a base design ([`Move::applies`], cheap, reads only the
//! [`BaseAnalysis`]) and emits its candidate designs in a fixed order ([`Move::seeds`]). Each seed
//! is a complete, unsolved [`Design`] plus the tiers a local refinement may vary afterwards. Every
//! seed goes through the gate ([`super::gate::check`]) before anything else sees it, so a move never
//! has to prove its own validity; it has to try to build designs that pass.
//!
//! # The files
//!
//! One file per family, each with one unit struct that implements [`Move`] and one `build` function
//! that makes a single seed from a params struct (for the manual commands and for tests):
//!
//! | File | Unit struct | Family |
//! |---|---|---|
//! | `culet.rs` | `CuletFacets` | `Culet` |
//! | `split.rs` | `PavilionSplit` | `Split` |
//! | `table.rs` | `TableSize` | `Table` |
//! | `star.rs` | `StarTier` | `Star` |
//! | `crown.rs` | `CrownAngles` | `Crown` |
//! | `pavilion.rs` | `PavilionAngles` | `Pavilion` |
//! | `break_facets.rs` | `BreakFacets` | `BreakFacets` |
//! | `girdle.rs` | `GirdleFacets` | `Girdle` |
//! | `merge.rs` | `TierMerge` | `Merge` |
//! | `remove.rs` | `WeakTierRemoval` | `Remove` |
//! | `pair.rs` | `TierPairShift` | `Pair` |
//! | `turn.rs` | `IndexTurn` | `Turn` |
//!
//! [`builtin_moves`] lists them in the order of [`MoveFamily`]. [`MoveProposer`] is the one
//! extension point: seeds from a proposer pass the same gate, scoring, guards and selection.

use super::{
    base::BaseAnalysis,
    types::{ExploreOptions, GateFailure, MoveFamily, MoveParams, WeaknessKind},
};
use crate::design::Design;
use std::collections::BTreeSet;

pub mod break_facets;
pub mod crown;
pub mod culet;
pub mod girdle;
pub mod merge;
pub mod pair;
pub mod pavilion;
pub mod remove;
pub mod split;
pub mod star;
pub mod table;
pub mod turn;

/// Why a move applies to a design: the weaknesses it can help with.
///
/// A move that applies to every design (the three controls) says so with `control`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applicability {
    /// The fired weaknesses the move is tried for, in the order of [`WeaknessKind`].
    pub addresses: Vec<WeaknessKind>,
    /// Whether the move is one of the controls that every run includes.
    pub control: bool,
}

/// What a move may emit in one call: how many seeds, and the options of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedLimits {
    /// The most seeds the move may return, from the budget's seeds per family.
    pub max_seeds: usize,
    /// The options of the run (the block restriction, the outline and meet switches).
    pub options: ExploreOptions,
}

impl SeedLimits {
    /// Limits of `max_seeds` seeds under the default options.
    #[must_use]
    pub fn new(max_seeds: usize) -> Self {
        Self {
            max_seeds,
            options: ExploreOptions::default(),
        }
    }
}

/// One candidate of a move: a complete design that is not yet solved, and what was done.
#[derive(Debug, Clone, PartialEq)]
pub struct Seed {
    /// The candidate, not yet solved or gated.
    pub design: Design,
    /// What the move did, for the explanation and the cache key.
    pub params: MoveParams,
    /// The tiers a local refinement may vary afterwards: the new or changed tiers and their direct
    /// meet partners, as positions in `design`.
    pub refine_tiers: BTreeSet<usize>,
    /// The pinned tiers (positions in `design`) the builder turned into picked meets with zero
    /// geometric change (H2).
    pub adopts: Vec<usize>,
}

impl Seed {
    /// A seed of `design` made by `params`, with no refinable tier and no adoption.
    #[must_use]
    pub const fn new(design: Design, params: MoveParams) -> Self {
        Self {
            design,
            params,
            refine_tiers: BTreeSet::new(),
            adopts: Vec::new(),
        }
    }

    /// The family of the move that made the seed.
    #[must_use]
    pub const fn family(&self) -> MoveFamily {
        self.params.family
    }
}

/// Why a builder could not make a seed. The editor crate turns it into the blueprint's sentences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildRefusal {
    /// The gate refused the design the builder made; the failure says which step and which tiers.
    Gate(GateFailure),
    /// The family's structural precondition does not hold for this design.
    NotApplicable,
    /// The index sets of the design and the gear offer no set for the new tier.
    NoIndexSet,
    /// No corner of the stone as cut offers a depth for the new facets ("No corner on the stone as cut").
    NoCorner,
    /// The angle asked for is not safe or not allowed for this tier.
    AngleNotAllowed,
    /// No neighbouring tier of the block can be merged with the tier asked for.
    NoMergePartner,
    /// The builder's own edits did not apply to the design.
    EditRefused,
}

impl From<GateFailure> for BuildRefusal {
    fn from(failure: GateFailure) -> Self {
        Self::Gate(failure)
    }
}

/// A family of structural moves (blueprint 3.1).
pub trait Move: Sync {
    /// The family this move belongs to.
    fn family(&self) -> MoveFamily;

    /// Why the move applies to this design, or `None` when it does not.
    ///
    /// Cheap: reads the design and the base analysis only, and runs no optics. When the base has
    /// been sensed (`base.sense`), the fired weaknesses may decide; without it only the structure.
    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability>;

    /// The discrete seeds, in a fixed order, at most `limits.max_seeds`.
    ///
    /// Each seed is a complete candidate [`Design`] plus the tiers the local refinement may vary.
    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed>;
}

/// The one extension point (blueprint 7.7): a source of seeds besides the built-in moves.
///
/// Seeds from a proposer go through the same gate, scoring, guards and selection as built-in seeds,
/// so nothing it proposes can skip a check. It has no UI, no setting and no site text.
pub trait MoveProposer: Sync {
    /// The seeds this proposer offers for `base`, in a fixed order.
    fn propose(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed>;
}

/// The twelve built-in moves, M1 to M12, in the order of [`MoveFamily`].
#[must_use]
pub fn builtin_moves() -> Vec<Box<dyn Move>> {
    vec![
        Box::new(culet::CuletFacets),
        Box::new(split::PavilionSplit),
        Box::new(table::TableSize),
        Box::new(star::StarTier),
        Box::new(crown::CrownAngles),
        Box::new(pavilion::PavilionAngles),
        Box::new(break_facets::BreakFacets),
        Box::new(girdle::GirdleFacets),
        Box::new(merge::TierMerge),
        Box::new(remove::WeakTierRemoval),
        Box::new(pair::TierPairShift),
        Box::new(turn::IndexTurn),
    ]
}
