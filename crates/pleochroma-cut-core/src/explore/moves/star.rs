//! M4, the star tier: a new crown tier between the table and the lowest crown tier (blueprint 3.5).
//!
//! The tier is appended to the design, so it is cut after the crown tiers there are and before the
//! table (the table is always cut last). Its depth is never a free number: it is cut to a corner of
//! the crown that the stone cut so far offers (H1), and a table that is a picked meet is picked
//! again afterwards, because the new tier may cut its corner away.
//!
//! This file also holds the few helpers the other two builders of this package share (`crown.rs` and
//! `break_facets.rs`), as `pub(super)` items.

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{ConstraintTier, Design, PickCorner, is_girdle_angle, is_horizontal_angle},
    edit::Edit,
    explore::{
        base::BaseAnalysis,
        helpers::{
            adopt_in_place, depth_candidates, index_candidates, new_angle_is_safe, next_free_name,
        },
        types::{GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier};
use std::collections::BTreeSet;

/// The fractions of the lowest crown angle that the star tier's angle takes, a start value.
///
/// The row says "between the table and the lowest crown tier in 3 steps": a quarter, a half and
/// three quarters of the way from the table (0 degrees) to the lowest crown tier. A start value
/// until the owner's calibration sessions.
pub const STAR_ANGLE_FRACTIONS: [f64; 3] = [0.25, 0.5, 0.75];

/// A crown with at most this many tiers besides the table asks for a star tier, a start value.
///
/// The row's precondition "crown has at most 2 tiers besides the table". A start value until the
/// owner's calibration sessions.
pub const STAR_MAX_CROWN_TIERS: usize = 2;

/// The corners per index set and angle that a tier-adding builder tries, shallowest first.
///
/// A start value until the owner's calibration sessions.
pub const MAX_CORNERS_PER_SET: usize = 2;

/// The weaknesses M4 is tried for (blueprint 3.6): S3, S7, S8 and S9.
const STAR_ADDRESSES: [WeaknessKind; 4] = [
    WeaknessKind::Static,
    WeaknessKind::LowContrast,
    WeaknessKind::WeakFire,
    WeaknessKind::WeakSparkle,
];

/// M4: a star or upper crown tier, added.
#[derive(Debug, Clone, Copy, Default)]
pub struct StarTier;

/// What one star-tier seed is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct StarParams {
    /// The index set of the new tier: a complete orbit on the gear (blueprint 3.4).
    pub index_set: Vec<f64>,
    /// The angle of the new tier, in degrees above the horizontal.
    pub angle_deg: f64,
    /// Which corner of the crown the tier is cut to: the position among the offered corners,
    /// shallowest first, counted from 0.
    pub corner_rank: usize,
}

/// A design with one new tier appended and solved, and the corners that tier can be cut to.
pub(super) struct Staged {
    /// The base design with the new tier last, its constraint `MeetExisting`.
    pub(super) design: Design,
    /// The position of the new tier.
    pub(super) position: usize,
    /// The corners of the stone cut before the new tier (H1), shallowest mast first.
    pub(super) corners: Vec<PickCorner>,
}

/// The crown tiers of the base other than the table, as positions, ascending.
pub(super) fn crown_tiers(base: &BaseAnalysis) -> Vec<usize> {
    base.tiers_of_block(Block::Crown)
        .into_iter()
        .filter(|&tier| {
            base.design
                .tiers
                .get(tier)
                .is_some_and(|held| !is_horizontal_angle(held.angle_deg))
        })
        .collect()
}

/// The position of the table: the first horizontal tier on the crown side.
pub(super) fn table_of(base: &BaseAnalysis) -> Option<usize> {
    base.design
        .tiers
        .iter()
        .position(|held| is_horizontal_angle(held.angle_deg) && held.angle_deg.is_sign_positive())
}

/// The members of `kinds` that fired in the base's sensing, in the order of `kinds`.
///
/// Empty when the base has not been sensed.
pub(super) fn fired_among(base: &BaseAnalysis, kinds: &[WeaknessKind]) -> Vec<WeaknessKind> {
    let Some(sense) = &base.sense else {
        return Vec::new();
    };
    kinds
        .iter()
        .copied()
        .filter(|kind| {
            sense
                .weaknesses
                .iter()
                .any(|weakness| weakness.kind == *kind)
        })
        .collect()
}

/// Whether the base was sensed and no detector fired (the run of "what else could this be").
pub(super) fn nothing_fired(base: &BaseAnalysis) -> bool {
    base.sense
        .as_ref()
        .is_some_and(|sense| sense.weaknesses.is_empty())
}

/// The codes of `tiers` in the base, in the order given; a tier without a code is left out.
pub(super) fn codes_of(base: &BaseAnalysis, tiers: &[usize]) -> Vec<String> {
    tiers
        .iter()
        .filter_map(|&tier| base.code_of(tier))
        .map(str::to_owned)
        .collect()
}

/// The members of `tiers` a refinement may turn: not the table and not a girdle tier.
pub(super) fn refinable(base: &BaseAnalysis, tiers: &[usize]) -> Vec<usize> {
    tiers
        .iter()
        .copied()
        .filter(|&tier| {
            base.design.tiers.get(tier).is_some_and(|held| {
                !is_horizontal_angle(held.angle_deg) && !is_girdle_angle(held.angle_deg)
            })
        })
        .collect()
}

/// Whether `indices` is a non-empty complete orbit under the base's symmetry and mirror.
pub(super) fn orbit_is_complete(base: &BaseAnalysis, indices: &[f64]) -> bool {
    !indices.is_empty()
        && orbit_units(indices, &base.design.meta)
            .iter()
            .all(OrbitUnit::is_complete)
}

/// The refusal for an intermediate design that does not solve.
pub(super) const fn solve_refusal() -> BuildRefusal {
    BuildRefusal::Gate(GateFailure::whole(GateFailureKind::Solve))
}

/// Solves `design`; `Err` when it does not solve or a tier's solve failed.
pub(super) fn solve_checked(design: &Design) -> Result<Vec<SolvedTier>, BuildRefusal> {
    let solved = design.solve().map_err(|_| solve_refusal())?;
    if solved
        .iter()
        .any(|held| held.strategy == SolveStrategy::Failed)
    {
        return Err(solve_refusal());
    }
    Ok(solved)
}

/// A new tier named `name` at `angle_deg` on `indices`, meeting an unspecified vertex.
pub(super) fn new_tier(name: String, angle_deg: f64, indices: &[f64]) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name,
        indices: indices.to_vec(),
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// Appends `tier` to the base design, solves that, and lists the corners the tier can be cut to.
///
/// The tier is appended through an edit, so it gets a fresh id and every old tier keeps its own.
pub(super) fn stage_tier(
    base: &BaseAnalysis,
    tier: ConstraintTier,
) -> Result<Staged, BuildRefusal> {
    let mut design = base.design.clone();
    let position = design.tiers.len();
    design
        .apply_edit(Edit::AddTier {
            index: position,
            tier,
        })
        .map_err(|_| BuildRefusal::EditRefused)?;
    let solved = solve_checked(&design)?;
    let corners = depth_candidates(&design, &solved, position);
    Ok(Staged {
        design,
        position,
        corners,
    })
}

/// The staged design with its new tier cut to `corner` (a meet by name and a pick).
pub(super) fn cut_to_corner(staged: &Staged, corner: &PickCorner) -> Result<Design, BuildRefusal> {
    let edit = staged
        .design
        .meet_pick_edit(staged.position, corner)
        .ok_or(BuildRefusal::NoCorner)?;
    let mut design = staged.design.clone();
    design
        .apply_edit(edit)
        .map_err(|_| BuildRefusal::EditRefused)?;
    Ok(design)
}

/// The lowest crown tier of `crown`: the one with the smallest angle.
fn lowest_crown_tier(base: &BaseAnalysis, crown: &[usize]) -> Option<usize> {
    let angle = |tier: usize| {
        base.design
            .tiers
            .get(tier)
            .map_or(f64::INFINITY, |held| held.angle_deg)
    };
    crown
        .iter()
        .copied()
        .min_by(|&left, &right| angle(left).total_cmp(&angle(right)))
}

/// The angle of the lowest crown tier, `None` for a design without a crown tier.
fn lowest_crown_angle(base: &BaseAnalysis) -> Option<f64> {
    let crown = crown_tiers(base);
    let lowest = lowest_crown_tier(base, &crown)?;
    base.design.tiers.get(lowest).map(|held| held.angle_deg)
}

/// Whether `angle_deg` is an angle a new crown tier may have.
fn crown_angle_allowed(angle_deg: f64) -> bool {
    angle_deg.is_finite()
        && angle_deg > 0.0
        && new_angle_is_safe(angle_deg)
        && !is_girdle_angle(angle_deg)
        && !is_horizontal_angle(angle_deg)
}

/// What `prepare` found out: the staged design, the new tier's name and the lowest crown tier.
struct Prepared {
    /// The staged design.
    staged: Staged,
    /// The name of the new tier.
    name: String,
    /// The lowest crown tier of the base, whose angle the grid is measured against.
    lowest: usize,
}

/// Checks the structure, the index set and the angle, and stages the design.
fn prepare(base: &BaseAnalysis, params: &StarParams) -> Result<Prepared, BuildRefusal> {
    let crown = crown_tiers(base);
    let Some(lowest) = lowest_crown_tier(base, &crown) else {
        return Err(BuildRefusal::NotApplicable);
    };
    if !orbit_is_complete(base, &params.index_set) {
        return Err(BuildRefusal::NoIndexSet);
    }
    if !crown_angle_allowed(params.angle_deg) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let name = next_free_name(&base.design, Block::Crown);
    let tier = new_tier(name.clone(), params.angle_deg, &params.index_set);
    let staged = stage_tier(base, tier)?;
    Ok(Prepared {
        staged,
        name,
        lowest,
    })
}

/// The corners the new tier may be cut to: those where only crown tiers meet.
fn eligible_corners<'a>(base: &BaseAnalysis, staged: &'a Staged) -> Vec<&'a PickCorner> {
    staged
        .corners
        .iter()
        .filter(|corner| {
            !corner.tiers.is_empty()
                && corner
                    .tiers
                    .iter()
                    .all(|&tier| base.block_of(tier) == Some(Block::Crown))
        })
        .collect()
}

/// Picks the table again when it is a picked meet: the new tier may have cut its corner away.
///
/// The pick is cleared, the stone is solved, and the table takes the corner it now passes through
/// (H2's rule). `Ok(false)` when the table has no pick or passes through no named corner.
fn repick_table(design: &mut Design, table: usize) -> Result<bool, BuildRefusal> {
    if design.tier_meet_pick(table).is_none() {
        return Ok(false);
    }
    design
        .apply_edit(Edit::SetTierMeetPick {
            index: table,
            pick: None,
        })
        .map_err(|_| BuildRefusal::EditRefused)?;
    let solved = solve_checked(design)?;
    let Some(edit) = adopt_in_place(design, &solved, table) else {
        return Ok(false);
    };
    design
        .apply_edit(edit)
        .map_err(|_| BuildRefusal::EditRefused)?;
    Ok(true)
}

/// Cuts the staged tier to the corner of `rank` and fills in the seed.
fn finish(
    base: &BaseAnalysis,
    params: &StarParams,
    prepared: &Prepared,
    rank: usize,
) -> Result<Seed, BuildRefusal> {
    let staged = &prepared.staged;
    let corners = eligible_corners(base, staged);
    let corner = corners.get(rank).copied().ok_or(BuildRefusal::NoCorner)?;
    let mut design = cut_to_corner(staged, corner)?;
    let table = table_of(base);
    let repicked = match table {
        Some(position) => repick_table(&mut design, position)?,
        None => false,
    };
    let mut refine: BTreeSet<usize> = refinable(base, &corner.tiers).into_iter().collect();
    refine.insert(staged.position);
    let mut tiers = corner.tiers.clone();
    tiers.push(prepared.lowest);
    if repicked && let Some(position) = table {
        tiers.push(position);
    }
    tiers.sort_unstable();
    tiers.dedup();
    let mut tier_codes = vec![prepared.name.clone()];
    tier_codes.extend(codes_of(base, &corner.tiers));
    let mut index_set = params.index_set.clone();
    index_set.sort_by(f64::total_cmp);
    let mut moved = MoveParams::new(MoveFamily::Star);
    moved.tiers = tiers;
    moved.tier_codes = tier_codes;
    moved.index_set = index_set;
    moved.angle_deg = Some(params.angle_deg);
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

/// Builds the one star-tier seed that `params` describes.
///
/// The new tier is named with the next free crown code, appended to the base design, solved and cut
/// to the corner of rank `params.corner_rank` among the corners where only crown tiers meet. The
/// gate is not run; the caller runs it.
///
/// # Errors
///
/// `NotApplicable` for a design without a crown tier, `NoIndexSet` for an index set that is empty
/// or not a complete orbit, `AngleNotAllowed` for an angle that is not a safe crown angle,
/// `NoCorner` when the stone offers no such corner, and `EditRefused` or `Gate` (the solve) when
/// an intermediate design does not apply or solve.
pub fn build(base: &BaseAnalysis, params: &StarParams) -> Result<Seed, BuildRefusal> {
    let prepared = prepare(base, params)?;
    finish(base, params, &prepared, params.corner_rank)
}

impl Move for StarTier {
    fn family(&self) -> MoveFamily {
        MoveFamily::Star
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        let crown = crown_tiers(base);
        if crown.is_empty() || base.design.meta.gear_teeth_abs() == 0 {
            return None;
        }
        let addresses = fired_among(base, &STAR_ADDRESSES);
        let sparse = crown.len() <= STAR_MAX_CROWN_TIERS;
        if base.sense.is_some() && !sparse && addresses.is_empty() && !nothing_fired(base) {
            return None;
        }
        Some(Applicability {
            addresses,
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let mut seeds = Vec::new();
        if limits
            .options
            .block
            .is_some_and(|block| block != Block::Crown)
        {
            return seeds;
        }
        let Some(lowest) = lowest_crown_angle(base) else {
            return seeds;
        };
        let sets = index_candidates(base, Block::Crown, &crown_tiers(base));
        for fraction in STAR_ANGLE_FRACTIONS {
            for set in &sets {
                if seeds.len() >= limits.max_seeds {
                    return seeds;
                }
                let params = StarParams {
                    index_set: set.clone(),
                    angle_deg: lowest * fraction,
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
        seeds
    }
}
