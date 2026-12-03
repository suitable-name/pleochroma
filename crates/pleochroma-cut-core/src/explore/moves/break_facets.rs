//! M7, break facets: a new tier between the girdle and the mains, on the crown or the pavilion side
//! (blueprint 3.5).
//!
//! The tier is appended to its block and cut to a corner on the girdle line (H1): a corner where a
//! girdle tier meets tiers of the tier's own side. That keeps the girdle level; steps 4 and 5 of
//! the gate are the test, and a break that scallops the girdle is dropped there.

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    star::{
        MAX_CORNERS_PER_SET, Staged, codes_of, cut_to_corner, fired_among, new_tier, nothing_fired,
        orbit_is_complete, refinable, stage_tier,
    },
};
use crate::{
    design::{PickCorner, is_girdle_angle, is_horizontal_angle},
    explore::{
        base::BaseAnalysis,
        helpers::{index_candidates, new_angle_is_safe, next_free_name},
        types::{MoveFamily, MoveParams, WeaknessKind},
    },
    optics_hints::SAFE_MARGIN_DEG,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::Block;
use std::collections::BTreeSet;

/// The angle steps of the break tier from its main tier, in degrees of steepness, in grid order.
///
/// The row says "main plus or minus 4 and 8": a positive step makes the break steeper than the
/// main (closer to the girdle), a negative step shallower. A start value until the owner's
/// calibration sessions.
pub const BREAK_ANGLE_STEPS_DEG: [f64; 4] = [4.0, 8.0, -4.0, -8.0];

/// The least share of the outline that a main tier's facet takes for the tier to be wide, a start value.
///
/// A tier of `n` facets has the share `1 / n` of the outline. The row's "a facet wider than a set
/// share of the outline"; a start value until the owner's calibration sessions.
pub const BREAK_MIN_MAIN_SHARE: f64 = 0.10;

/// A point is on a girdle wall when its distance from the wall plane is at most this, in design units.
const GIRDLE_TOUCH_TOLERANCE: f64 = 1e-4;

/// The weaknesses M7 is tried for (blueprint 3.6): S3, S5, S6 and S9.
const BREAK_ADDRESSES: [WeaknessKind; 4] = [
    WeaknessKind::Static,
    WeaknessKind::SmallTiltWindow,
    WeaknessKind::DarkPocket,
    WeaknessKind::WeakSparkle,
];

/// M7: break facets between the girdle and the mains.
#[derive(Debug, Clone, Copy, Default)]
pub struct BreakFacets;

/// What one break-facet seed is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakParams {
    /// The side of the girdle the new tier is on: the crown or the pavilion.
    pub block: Block,
    /// The index set of the new tier: a complete orbit on the gear (blueprint 3.4).
    pub index_set: Vec<f64>,
    /// The angle of the new tier, signed: positive on the crown, negative on the pavilion.
    pub angle_deg: f64,
    /// Which corner on the girdle line the tier is cut to: the position among the offered corners,
    /// shallowest first, counted from 0.
    pub corner_rank: usize,
}

/// The tiers of the base that are girdle tiers, as positions.
fn girdle_tiers(base: &BaseAnalysis) -> Vec<usize> {
    base.tiers_of_block(Block::Girdle)
}

/// Whether `point` lies on the wall of a girdle tier of the base.
fn reaches_girdle(base: &BaseAnalysis, point: DVec3) -> bool {
    girdle_tiers(base)
        .into_iter()
        .filter_map(|tier| base.plane_ranges.get(tier))
        .cloned()
        .flatten()
        .filter_map(|plane| base.planes.get(plane))
        .any(|&(normal, offset)| (normal.dot(point) - offset).abs() <= GIRDLE_TOUCH_TOLERANCE)
}

/// The main tier of `block` that reaches the girdle with the widest facets, `None` when there is none.
///
/// A main tier reaches the girdle when its first live facet has an edge on a girdle wall or its
/// hinge lies on one, and it is wide when its facets are at least [`BREAK_MIN_MAIN_SHARE`] of the
/// outline each. The widest wins; of equal tiers, the one cut first.
fn wide_main(base: &BaseAnalysis, block: Block) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for tier in base.tiers_of_block(block) {
        let Some(held) = base.design.tiers.get(tier) else {
            continue;
        };
        if held.indices.is_empty()
            || is_horizontal_angle(held.angle_deg)
            || is_girdle_angle(held.angle_deg)
        {
            continue;
        }
        let Some(hinge) = base.hinges.get(&tier) else {
            continue;
        };
        if !(hinge.wall_edge || reaches_girdle(base, hinge.point)) {
            continue;
        }
        let share = 1.0 / held.indices.len() as f64;
        if share < BREAK_MIN_MAIN_SHARE {
            continue;
        }
        if best.is_none_or(|(_, widest)| share > widest) {
            best = Some((tier, share));
        }
    }
    best.map(|(tier, _)| tier)
}

/// Whether `angle_deg` is an angle a new tier of `block` may have in `base`.
///
/// The sign must match the side, the angle must be safe, and on the pavilion it must stand at
/// least [`SAFE_MARGIN_DEG`] above the critical angle of the material.
fn angle_allowed(base: &BaseAnalysis, block: Block, angle_deg: f64) -> bool {
    let on_side = if block == Block::Crown {
        angle_deg > 0.0
    } else {
        angle_deg < 0.0
    };
    on_side
        && angle_deg.is_finite()
        && new_angle_is_safe(angle_deg)
        && !is_girdle_angle(angle_deg)
        && !is_horizontal_angle(angle_deg)
        && (block == Block::Crown
            || angle_deg.abs() >= base.material.critical_angle_deg + SAFE_MARGIN_DEG)
}

/// What `prepare` found out: the staged design, the new tier's name and the main tier it breaks from.
struct Prepared {
    /// The staged design.
    staged: Staged,
    /// The name of the new tier.
    name: String,
    /// The main tier of the side, whose facets the break tier sits beside.
    main_tier: usize,
}

/// Checks the structure, the index set and the angle, and stages the design.
fn prepare(base: &BaseAnalysis, params: &BreakParams) -> Result<Prepared, BuildRefusal> {
    if !matches!(params.block, Block::Crown | Block::Pavilion) || girdle_tiers(base).is_empty() {
        return Err(BuildRefusal::NotApplicable);
    }
    let Some(main_tier) = wide_main(base, params.block) else {
        return Err(BuildRefusal::NotApplicable);
    };
    if !orbit_is_complete(base, &params.index_set) {
        return Err(BuildRefusal::NoIndexSet);
    }
    if !angle_allowed(base, params.block, params.angle_deg) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let name = next_free_name(&base.design, params.block);
    let tier = new_tier(name.clone(), params.angle_deg, &params.index_set);
    let staged = stage_tier(base, tier)?;
    Ok(Prepared {
        staged,
        name,
        main_tier,
    })
}

/// The corners on the girdle line: a girdle tier meets tiers of `block`, and nothing else.
fn eligible_corners<'a>(
    base: &BaseAnalysis,
    staged: &'a Staged,
    block: Block,
) -> Vec<&'a PickCorner> {
    staged
        .corners
        .iter()
        .filter(|corner| {
            let blocks: Vec<Option<Block>> = corner
                .tiers
                .iter()
                .map(|&tier| base.block_of(tier))
                .collect();
            blocks.contains(&Some(Block::Girdle))
                && blocks.contains(&Some(block))
                && blocks
                    .iter()
                    .all(|&held| held == Some(block) || held == Some(Block::Girdle))
        })
        .collect()
}

/// Cuts the staged tier to the corner of `rank` and fills in the seed.
fn finish(
    base: &BaseAnalysis,
    params: &BreakParams,
    prepared: &Prepared,
    rank: usize,
) -> Result<Seed, BuildRefusal> {
    let staged = &prepared.staged;
    let corners = eligible_corners(base, staged, params.block);
    let corner = corners.get(rank).copied().ok_or(BuildRefusal::NoCorner)?;
    let design = cut_to_corner(staged, corner)?;
    let mut refine: BTreeSet<usize> = refinable(base, &corner.tiers).into_iter().collect();
    refine.insert(staged.position);
    let mut tiers = corner.tiers.clone();
    tiers.push(prepared.main_tier);
    tiers.sort_unstable();
    tiers.dedup();
    let others: Vec<usize> = corner
        .tiers
        .iter()
        .copied()
        .filter(|&tier| tier != prepared.main_tier)
        .collect();
    let mut tier_codes = vec![prepared.name.clone()];
    tier_codes.extend(codes_of(base, &[prepared.main_tier]));
    tier_codes.extend(codes_of(base, &others));
    let main_deg = base
        .design
        .tiers
        .get(prepared.main_tier)
        .map_or(0.0, |held| held.angle_deg);
    let mut index_set = params.index_set.clone();
    index_set.sort_by(f64::total_cmp);
    let mut moved = MoveParams::new(MoveFamily::BreakFacets);
    moved.tiers = tiers;
    moved.tier_codes = tier_codes;
    moved.index_set = index_set;
    moved.angle_deg = Some(params.angle_deg);
    moved.angle_offset_deg = Some(params.angle_deg.abs() - main_deg.abs());
    moved.corner_tiers.clone_from(&corner.tiers);
    moved.count_change = Some(1);
    moved.extra = vec![("facets", params.index_set.len() as f64)];
    Ok(Seed {
        design,
        params: moved,
        refine_tiers: refine,
        adopts: Vec::new(),
    })
}

/// Builds the one break-facet seed that `params` describes.
///
/// The new tier is named with the next free code of its block, appended to the base design, solved
/// and cut to the corner of rank `params.corner_rank` among the corners on the girdle line. Its
/// `angle_offset_deg` is its steepness minus its main tier's. The gate is not run; the caller runs
/// it.
///
/// # Errors
///
/// `NotApplicable` for a block that is not the crown or the pavilion, a design without a girdle
/// tier, or a side without a wide main tier that reaches the girdle; `NoIndexSet` for an index set
/// that is empty or not a complete orbit; `AngleNotAllowed` for an angle on the wrong side, not
/// safe, or on the pavilion below the critical angle plus the safe margin; `NoCorner` when the
/// stone offers no corner on the girdle line; `EditRefused` or `Gate` (the solve) when an
/// intermediate design does not apply or solve.
pub fn build(base: &BaseAnalysis, params: &BreakParams) -> Result<Seed, BuildRefusal> {
    let prepared = prepare(base, params)?;
    finish(base, params, &prepared, params.corner_rank)
}

/// The sides to try, each with its main tier and its index sets, honouring the block restriction.
fn side_plans(base: &BaseAnalysis, limits: &SeedLimits) -> Vec<(Block, usize, Vec<Vec<f64>>)> {
    let girdle = girdle_tiers(base);
    [Block::Crown, Block::Pavilion]
        .into_iter()
        .filter(|&block| limits.options.block.is_none_or(|only| only == block))
        .filter_map(|block| {
            let main_tier = wide_main(base, block)?;
            Some((block, main_tier, index_candidates(base, block, &girdle)))
        })
        .collect()
}

impl Move for BreakFacets {
    fn family(&self) -> MoveFamily {
        MoveFamily::BreakFacets
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        if base.design.meta.gear_teeth_abs() == 0 || girdle_tiers(base).is_empty() {
            return None;
        }
        if wide_main(base, Block::Crown).is_none() && wide_main(base, Block::Pavilion).is_none() {
            return None;
        }
        let addresses = fired_among(base, &BREAK_ADDRESSES);
        if base.sense.is_some() && addresses.is_empty() && !nothing_fired(base) {
            return None;
        }
        Some(Applicability {
            addresses,
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let mut seeds = Vec::new();
        let plans = side_plans(base, limits);
        for step in BREAK_ANGLE_STEPS_DEG {
            for (block, main_tier, sets) in &plans {
                let Some(main_deg) = base.design.tiers.get(*main_tier).map(|held| held.angle_deg)
                else {
                    continue;
                };
                let angle_deg = main_deg.signum() * (main_deg.abs() + step);
                for set in sets {
                    if seeds.len() >= limits.max_seeds {
                        return seeds;
                    }
                    let params = BreakParams {
                        block: *block,
                        index_set: set.clone(),
                        angle_deg,
                        corner_rank: 0,
                    };
                    let Ok(prepared) = prepare(base, &params) else {
                        continue;
                    };
                    for rank in 0..MAX_CORNERS_PER_SET {
                        if seeds.len() >= limits.max_seeds {
                            return seeds;
                        }
                        match finish(base, &params, &prepared, rank) {
                            Ok(mut seed) => {
                                seed.params.ordinal = seeds.len();
                                seeds.push(seed);
                            }
                            Err(BuildRefusal::NoCorner) => break,
                            Err(_) => {}
                        }
                    }
                }
            }
        }
        seeds
    }
}
