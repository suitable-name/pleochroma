//! M5, crown height and angles: every crown tier turned by one factor on tan(angle) (blueprint 3.5).
//!
//! The move is a control: it changes angles only and applies to every design with a crown tier. A
//! crown tier pinned to a depth turns about its hinge on the girdle (the same rule Optimize's
//! "Vary Anchored Tiers" uses), so the girdle edge stays where it was; a tier that meets a corner
//! keeps its meet and its depth follows. The table follows through H2: a pinned table is first
//! turned into a picked meet at the corner it already passes through, which moves no plane.

use super::{
    Applicability, BuildRefusal, Move, Seed, SeedLimits,
    star::{codes_of, crown_tiers, fired_among, table_of},
};
use crate::{
    design::{Design, mast_through},
    explore::{
        base::BaseAnalysis,
        helpers::{adopt_in_place, angle_is_safe, settle_relations},
        types::{MoveFamily, MoveParams, WeaknessKind},
    },
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use std::collections::BTreeSet;

/// The factors on tan(angle) of the crown tiers, in the order the seeds are emitted, a start value.
///
/// A start value until the owner's calibration sessions.
pub const CROWN_FACTORS: [f64; 4] = [0.85, 0.92, 1.08, 1.15];

/// The smallest mast a hinge may give; a hinge behind the plane gives a mast at or below this.
const MIN_MAST: f64 = 1e-9;

/// The weaknesses M5 is tried for (blueprint 3.6): S6, S8 and S10.
const CROWN_ADDRESSES: [WeaknessKind; 3] = [
    WeaknessKind::DarkPocket,
    WeaknessKind::WeakFire,
    WeaknessKind::YieldOrDepth,
];

/// M5: crown height and angles, a control.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrownAngles;

/// What one crown seed is built from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrownParams {
    /// The factor on tan(angle) that every crown tier is turned by.
    pub factor: f64,
}

/// Turns the angle of crown tier `tier` of `design` to the factor's angle, from the base's angle.
fn turn_angle(
    base: &BaseAnalysis,
    design: &mut Design,
    tier: usize,
    factor: f64,
) -> Result<(), BuildRefusal> {
    let original = base
        .design
        .tiers
        .get(tier)
        .ok_or(BuildRefusal::NotApplicable)?
        .angle_deg;
    let turned = (factor * original.to_radians().tan()).atan().to_degrees();
    if !angle_is_safe(original, turned) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    design
        .tiers
        .get_mut(tier)
        .ok_or(BuildRefusal::NotApplicable)?
        .angle_deg = turned;
    Ok(())
}

/// Gives a tier that the base pins to a depth the mast that keeps its girdle edge in place.
///
/// A tier that is not pinned keeps its constraint: its depth follows its meets.
fn hold_girdle_edge(
    base: &BaseAnalysis,
    design: &mut Design,
    tier: usize,
) -> Result<(), BuildRefusal> {
    let pinned = base
        .design
        .tiers
        .get(tier)
        .is_some_and(|held| matches!(held.constraint, MeetConstraint::ScaleReference(_)));
    if !pinned {
        return Ok(());
    }
    let hinge = base.hinges.get(&tier).ok_or(BuildRefusal::NotApplicable)?;
    let held = design
        .tiers
        .get_mut(tier)
        .ok_or(BuildRefusal::NotApplicable)?;
    let mast = mast_through(held.angle_deg, hinge.azimuth_rad, hinge.side, hinge.point);
    if !(mast.is_finite() && mast > MIN_MAST) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    held.constraint = MeetConstraint::ScaleReference(mast);
    Ok(())
}

/// Builds the one crown seed that `params` describes.
///
/// Every crown tier except the table is turned to the angle whose tangent is `params.factor` times
/// its own; a pinned table is adopted first (H2) so that it follows. The gate is not run; the caller
/// runs it.
///
/// # Errors
///
/// `NotApplicable` for a design without a crown tier, or a pinned crown tier without a hinge on the
/// girdle; `AngleNotAllowed` for a factor that is not positive and finite, an angle that is not
/// safe, relations that cannot be settled, or a hinge that gives no depth; `EditRefused` when the
/// adoption of the table does not apply.
pub fn build(base: &BaseAnalysis, params: &CrownParams) -> Result<Seed, BuildRefusal> {
    let factor = params.factor;
    if !(factor.is_finite() && factor > 0.0) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let crown = crown_tiers(base);
    if crown.is_empty() {
        return Err(BuildRefusal::NotApplicable);
    }
    let table = table_of(base);
    let mut design = base.design.clone();
    let mut adopts = Vec::new();
    if let Some(position) = table
        && let Some(edit) = adopt_in_place(&base.design, &base.solved, position)
    {
        design
            .apply_edit(edit)
            .map_err(|_| BuildRefusal::EditRefused)?;
        adopts.push(position);
    }
    for &tier in &crown {
        turn_angle(base, &mut design, tier, factor)?;
    }
    if !settle_relations(&mut design) {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    for &tier in &crown {
        hold_girdle_edge(base, &mut design, tier)?;
    }
    let mut tiers = crown.clone();
    tiers.extend(adopts.iter().copied());
    tiers.sort_unstable();
    let mut moved = MoveParams::new(MoveFamily::Crown);
    moved.tiers = tiers;
    moved.tier_codes = codes_of(base, &crown);
    moved.amount = Some(factor);
    Ok(Seed {
        design,
        params: moved,
        refine_tiers: crown.into_iter().collect::<BTreeSet<usize>>(),
        adopts,
    })
}

impl Move for CrownAngles {
    fn family(&self) -> MoveFamily {
        MoveFamily::Crown
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        if crown_tiers(base).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired_among(base, &CROWN_ADDRESSES),
            control: true,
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
        for factor in CROWN_FACTORS {
            if seeds.len() >= limits.max_seeds {
                break;
            }
            if let Ok(mut seed) = build(base, &CrownParams { factor }) {
                seed.params.ordinal = seeds.len();
                seeds.push(seed);
            }
        }
        seeds
    }
}
