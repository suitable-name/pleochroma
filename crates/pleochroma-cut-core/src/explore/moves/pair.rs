//! M11, the angle shift of one tier pair (blueprint 3.5), the control that every run includes.
//!
//! The pair is the crown tier and the pavilion tier with the largest face area. Each angle magnitude
//! moves by plus or minus one or two degrees. The deformation goes through the meet-preserving
//! projection of Optimize with pinned tiers turning about their girdle hinge, exactly as M5 and M6
//! do, so the junction network of the stone holds. Pinned tiers that met either tier are adopted
//! first (H2), so their depths follow the shift instead of floating.

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    remove::{
        TierArea, addressed, adopt_dependants, code_of, number_seeds, plain_angle, positions_of,
        refine_set, tier_areas, touches_relation,
    },
};
use crate::{
    design::{Design, TierId},
    edit::Edit,
    explore::{
        base::BaseAnalysis,
        helpers::{angle_is_safe, settle_relations},
        types::{MoveFamily, MoveParams, WeaknessKind},
    },
    meet_preservation::MeetPreservationBaseline,
    optics_hints::SAFE_MARGIN_DEG,
    optimize::{OptimizeOptions, project_preserved_design},
};
use pleochroma::geometry::meet_solver::Block;
use std::{collections::BTreeSet, sync::Arc};

/// The shifts of the crown angle and the pavilion angle, in degrees of angle magnitude, in the
/// order of the seeds: the small shifts first, then the mixed ones, then both by two.
///
/// A start value until the calibration.
pub const PAIR_SHIFTS_DEG: [(f64, f64); 16] = [
    (1.0, 1.0),
    (1.0, -1.0),
    (-1.0, 1.0),
    (-1.0, -1.0),
    (1.0, 2.0),
    (-1.0, 2.0),
    (1.0, -2.0),
    (-1.0, -2.0),
    (2.0, 1.0),
    (2.0, -1.0),
    (-2.0, 1.0),
    (-2.0, -1.0),
    (2.0, 2.0),
    (2.0, -2.0),
    (-2.0, 2.0),
    (-2.0, -2.0),
];

/// The shifts of one tier alone, used when the run is restricted to one block.
///
/// A start value until the calibration.
pub const SINGLE_SHIFTS_DEG: [f64; 4] = [1.0, -1.0, 2.0, -2.0];

/// A move of an angle changes less than this, in degrees, counts as no change.
const NO_CHANGE_DEG: f64 = 1e-6;

/// What M11 shifts: a crown tier and a pavilion tier of the base, each by an angle shift.
///
/// A shift is in degrees of angle magnitude: plus makes the facets steeper, minus shallower. A shift
/// of zero leaves that tier alone, but at least one shift must not be zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairParams {
    /// The crown tier, by position in the base.
    pub crown_tier: usize,
    /// The pavilion tier, by position in the base.
    pub pavilion_tier: usize,
    /// The shift of the crown tier's angle magnitude, in degrees.
    pub crown_shift_deg: f64,
    /// The shift of the pavilion tier's angle magnitude, in degrees.
    pub pavilion_shift_deg: f64,
}

/// M11: shifts the angles of the crown tier and the pavilion tier with the largest face area.
#[derive(Debug, Clone, Copy, Default)]
pub struct TierPairShift;

/// The base with the dependants of the pair adopted, and the meet network of that state.
struct Prepared {
    /// The base design with H2 applied; the planes are the base's own.
    design: Design,
    /// The ids of the adopted tiers.
    adopted: Vec<TierId>,
    /// The meet network the projection holds, captured once for all shifts of the pair.
    baseline: Option<Arc<MeetPreservationBaseline>>,
}

/// Adopts the dependants of the pair and captures the meet network.
fn prepare(base: &BaseAnalysis, crown: usize, pavilion: usize) -> Result<Prepared, BuildRefusal> {
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &[crown, pavilion])?;
    let baseline = MeetPreservationBaseline::capture(&design)
        .ok()
        .map(Arc::new);
    Ok(Prepared {
        design,
        adopted,
        baseline,
    })
}

/// The angle changes `(tier, old, new)` the params ask for, checked against the rules of the gate.
fn angle_changes(
    base: &BaseAnalysis,
    params: &PairParams,
) -> Result<Vec<(usize, f64, f64)>, BuildRefusal> {
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    let mut changes = Vec::with_capacity(2);
    for (tier, shift, block) in [
        (params.crown_tier, params.crown_shift_deg, Block::Crown),
        (
            params.pavilion_tier,
            params.pavilion_shift_deg,
            Block::Pavilion,
        ),
    ] {
        let held = base
            .design
            .tiers
            .get(tier)
            .ok_or(BuildRefusal::NotApplicable)?;
        if base.block_of(tier) != Some(block)
            || !plain_angle(held.angle_deg)
            || touches_relation(&base.design, tier)
        {
            return Err(BuildRefusal::NotApplicable);
        }
        if !shift.is_finite() {
            return Err(BuildRefusal::AngleNotAllowed);
        }
        if shift == 0.0 {
            continue;
        }
        let angle = held.angle_deg.signum() * (held.angle_deg.abs() + shift);
        let too_shallow =
            block == Block::Pavilion && angle.abs() < floor && angle.abs() < held.angle_deg.abs();
        if !angle_is_safe(held.angle_deg, angle) || too_shallow {
            return Err(BuildRefusal::AngleNotAllowed);
        }
        changes.push((tier, held.angle_deg, angle));
    }
    if changes.is_empty() {
        return Err(BuildRefusal::NotApplicable);
    }
    Ok(changes)
}

/// The shifted design, projected so the meet network of the prepared design holds.
fn project(
    base: &BaseAnalysis,
    prepared: &Prepared,
    changes: &[(usize, f64, f64)],
) -> Result<Design, BuildRefusal> {
    let mut proposed = prepared.design.clone();
    proposed
        .apply_edit(Edit::RetargetAngles {
            changes: changes.to_vec(),
        })
        .map_err(|_| BuildRefusal::EditRefused)?;
    if !settle_relations(&mut proposed) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let options = OptimizeOptions {
        preservation_baseline: prepared.baseline.clone(),
        vary_anchored: true,
        anchor_hinges: base
            .hinges
            .iter()
            .map(|(&tier, hinge)| (tier, hinge.point))
            .collect(),
        only_tiers: Some(
            changes
                .iter()
                .map(|&(tier, _, _)| tier)
                .collect::<BTreeSet<usize>>(),
        ),
        ..OptimizeOptions::default()
    };
    let projected = project_preserved_design(&prepared.design, &proposed, &options, None)
        .map_err(|_| BuildRefusal::EditRefused)?;
    let moved = changes.iter().any(|&(tier, old, _)| {
        projected
            .tiers
            .get(tier)
            .is_some_and(|held| (held.angle_deg - old).abs() > NO_CHANGE_DEG)
    });
    if moved {
        Ok(projected)
    } else {
        Err(BuildRefusal::EditRefused)
    }
}

/// The explanation record of a shift.
fn pair_record(base: &BaseAnalysis, params: &PairParams) -> MoveParams {
    let mut record = MoveParams::new(MoveFamily::Pair);
    record.tiers = vec![
        params.crown_tier.min(params.pavilion_tier),
        params.crown_tier.max(params.pavilion_tier),
    ];
    record.tier_codes = vec![
        code_of(base, params.crown_tier),
        code_of(base, params.pavilion_tier),
    ];
    record.extra = vec![
        ("crown_shift_deg", params.crown_shift_deg),
        ("pavilion_shift_deg", params.pavilion_shift_deg),
    ];
    record
}

/// Builds the seed of one shift on an already prepared base.
fn build_prepared(
    base: &BaseAnalysis,
    prepared: &Prepared,
    params: &PairParams,
) -> Result<Seed, BuildRefusal> {
    let changes = angle_changes(base, params)?;
    let design = project(base, prepared, &changes)?;
    let ids: Vec<TierId> = changes
        .iter()
        .filter_map(|&(tier, _, _)| design.tier_id_at(tier))
        .collect();
    Ok(Seed {
        refine_tiers: refine_set(&design, &ids),
        adopts: positions_of(&design, &prepared.adopted)
            .into_iter()
            .collect(),
        params: pair_record(base, params),
        design,
    })
}

/// Builds the seed that shifts the two tiers of `params` and projects the result.
///
/// Does not run the gate.
///
/// # Errors
///
/// [`BuildRefusal::NotApplicable`] when a tier is missing, is not of its block, is a table, culet or
/// girdle tier, is driven by or read by a relation, or both shifts are zero;
/// [`BuildRefusal::AngleNotAllowed`] for an angle that is not safe or a pavilion facet shallower than
/// two degrees above the critical angle; [`BuildRefusal::EditRefused`] when the meet-preserving
/// projection finds no state that keeps the junctions or the shift is projected away.
pub fn build(base: &BaseAnalysis, params: &PairParams) -> Result<Seed, BuildRefusal> {
    angle_changes(base, params)?;
    let prepared = prepare(base, params.crown_tier, params.pavilion_tier)?;
    build_prepared(base, &prepared, params)
}

/// The tier of `block` with the largest face area, the lowest position of equals.
fn largest_tier(base: &BaseAnalysis, areas: &[TierArea], block: Block) -> Option<usize> {
    let total = |tier: usize| areas.get(tier).map_or(0.0, |area| area.total);
    (0..base.tier_count())
        .filter(|&tier| usable(base, tier, block))
        .max_by(|&a, &b| total(a).total_cmp(&total(b)).then(b.cmp(&a)))
}

/// Whether `tier` is a plain tier of `block` that no relation drives or reads.
fn usable(base: &BaseAnalysis, tier: usize, block: Block) -> bool {
    base.block_of(tier) == Some(block)
        && base
            .design
            .tiers
            .get(tier)
            .is_some_and(|held| plain_angle(held.angle_deg))
        && !touches_relation(&base.design, tier)
}

/// The shifts of the seeds under the block restriction of the run, in order.
fn shift_grid(block: Option<Block>) -> Vec<(f64, f64)> {
    match block {
        None => PAIR_SHIFTS_DEG.to_vec(),
        Some(Block::Crown) => SINGLE_SHIFTS_DEG
            .iter()
            .map(|&shift| (shift, 0.0))
            .collect(),
        Some(Block::Pavilion) => SINGLE_SHIFTS_DEG
            .iter()
            .map(|&shift| (0.0, shift))
            .collect(),
        Some(Block::Girdle) => Vec::new(),
    }
}

impl Move for TierPairShift {
    fn family(&self) -> MoveFamily {
        MoveFamily::Pair
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        let has = |block: Block| (0..base.tier_count()).any(|tier| usable(base, tier, block));
        (has(Block::Crown) && has(Block::Pavilion)).then(|| Applicability {
            addresses: addressed(
                base,
                &[WeaknessKind::SmallTiltWindow, WeaknessKind::DarkPocket],
            ),
            control: true,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        if !limits.options.allows(MoveFamily::Pair) || limits.max_seeds == 0 {
            return Vec::new();
        }
        let Some(areas) = tier_areas(base) else {
            return Vec::new();
        };
        let (Some(crown), Some(pavilion)) = (
            largest_tier(base, &areas, Block::Crown),
            largest_tier(base, &areas, Block::Pavilion),
        ) else {
            return Vec::new();
        };
        let Ok(prepared) = prepare(base, crown, pavilion) else {
            return Vec::new();
        };
        let mut seeds = Vec::new();
        for (crown_shift_deg, pavilion_shift_deg) in shift_grid(limits.options.block) {
            if seeds.len() >= limits.max_seeds {
                break;
            }
            let params = PairParams {
                crown_tier: crown,
                pavilion_tier: pavilion,
                crown_shift_deg,
                pavilion_shift_deg,
            };
            if let Ok(seed) = build_prepared(base, &prepared, &params) {
                seeds.push(seed);
            }
        }
        number_seeds(seeds)
    }
}
