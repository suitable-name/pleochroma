//! Which tiers a refinement touches.
//!
//! The touched blocks, the tiers it may vary, its pattern term and the tiers the cutting-error
//! test moves.

use super::super::{
    base::BaseAnalysis,
    moves::Seed,
    select::BLOCK_SLOTS,
    types::{GatedStone, RefineScope, WeaknessKind},
};
use super::{Job, REFINE_PATTERN_WEIGHT_START, pattern_goal_for};
use crate::{
    design::Design,
    optimize::{PatternTerm, angle_is_variable},
};
use pleochroma::{
    color::metrics::PatternRequest,
    geometry::meet_solver::{Block, classify_blocks},
};
use std::collections::BTreeSet;

/// The slot of a block in a block mask: crown 0, pavilion 1, girdle 2.
const fn block_slot(block: Block) -> usize {
    match block {
        Block::Crown => 0,
        Block::Pavilion => 1,
        Block::Girdle => 2,
    }
}

/// The blocks a candidate touches against the base: those of its new or changed tiers and of the
/// tiers it removed.
pub(in crate::explore) fn touched_blocks(
    base: &BaseAnalysis,
    candidate: &Design,
) -> [bool; BLOCK_SLOTS] {
    let blocks = classify_blocks(&candidate.meet_tier_inputs());
    let mut touched = [false; BLOCK_SLOTS];
    for (at, tier) in candidate.tiers.iter().enumerate() {
        let old = candidate
            .tier_id_at(at)
            .and_then(|id| base.design.index_of_tier_id(id))
            .and_then(|from| base.design.tiers.get(from));
        let changed = old.is_none_or(|held| {
            held.angle_deg.to_bits() != tier.angle_deg.to_bits() || held.indices != tier.indices
        });
        if changed && let Some(&block) = blocks.get(at) {
            touched[block_slot(block)] = true;
        }
    }
    for (at, &block) in base.blocks.iter().enumerate() {
        let kept = base
            .design
            .tier_id_at(at)
            .is_some_and(|id| candidate.index_of_tier_id(id).is_some());
        if !kept {
            touched[block_slot(block)] = true;
        }
    }
    touched
}

/// The pattern term a refinement of a path that addresses `kind` carries.
pub(super) fn pattern_term_for(kind: WeaknessKind) -> Option<PatternTerm> {
    pattern_goal_for(kind).map(|goal| PatternTerm {
        goal,
        weight: REFINE_PATTERN_WEIGHT_START,
        request: PatternRequest::screening(),
    })
}

/// The tiers a refinement of `seed` may vary under `scope`, as positions in the seed's design.
///
/// `Seed` is the seed's `refine_tiers`. `Blocks` adds every variable tier whose block is one the move
/// touched ([`touched_blocks`] against `base`). `Stone` is every variable tier.
#[must_use]
pub(in crate::explore) fn refine_tier_set(
    scope: RefineScope,
    base: &BaseAnalysis,
    seed: &Seed,
) -> BTreeSet<usize> {
    let mut tiers = seed.refine_tiers.clone();
    let design = &seed.design;
    match scope {
        RefineScope::Seed => {}
        RefineScope::Blocks => {
            let touched = touched_blocks(base, design);
            let blocks = classify_blocks(&design.meet_tier_inputs());
            for (at, tier) in design.tiers.iter().enumerate() {
                let in_touched = blocks
                    .get(at)
                    .is_some_and(|&block| touched[block_slot(block)]);
                if in_touched && angle_is_variable(tier.angle_deg) {
                    tiers.insert(at);
                }
            }
        }
        RefineScope::Stone => {
            for (at, tier) in design.tiers.iter().enumerate() {
                if angle_is_variable(tier.angle_deg) {
                    tiers.insert(at);
                }
            }
        }
    }
    tiers
}

/// The positions of the tiers whose angle differs, by bits, between `before` and `after`.
///
/// A refinement changes angles only, so the positions of the two designs match.
#[must_use]
pub(in crate::explore) fn changed_tiers(before: &Design, after: &Design) -> BTreeSet<usize> {
    before
        .tiers
        .iter()
        .zip(&after.tiers)
        .enumerate()
        .filter(|(_, (old, new))| old.angle_deg.to_bits() != new.angle_deg.to_bits())
        .map(|(at, _)| at)
        .collect()
}

/// The tiers the cutting-error test moves: the seed's `refine_tiers`, and with a scope wider than
/// `Seed` and a refinement that ran, every tier whose angle the refinement changed.
#[must_use]
pub(super) fn robustness_tiers(
    scope: RefineScope,
    job: &Job,
    seed_stone: &GatedStone,
    stone: &GatedStone,
    refined: bool,
) -> BTreeSet<usize> {
    let mut tiers = job.seed.refine_tiers.clone();
    if refined && scope != RefineScope::Seed {
        tiers.extend(changed_tiers(&seed_stone.design, &stone.design));
    }
    tiers
}
