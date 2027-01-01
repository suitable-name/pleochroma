//! M6, pavilion depth and angles: a control that shows what angles alone can do.
//!
//! Every pavilion facet tier gets its tangent multiplied by one factor (the axial stretch of the
//! pavilion), clamped at the critical angle plus the safety margin. The pinned tiers cut after the
//! first changed tier become picked meets first, so they follow the change; the changed tiers that
//! stay pinned turn about their girdle hinge (`mast_through`), so the girdle outline does not move.

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{Design, TierRef, mast_through},
    edit::Edit,
    explore::{
        base::{BaseAnalysis, tier_codes},
        helpers::{adopt_in_place, angle_is_safe, settle_relations},
        types::{GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind},
    },
    optics_hints::SAFE_MARGIN_DEG,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveStrategy};
use std::collections::BTreeSet;

/// The factors on the tangent of the pavilion angles, in the order they are tried.
///
/// Start values until the calibration sessions.
pub const PAVILION_FACTORS: [f64; 4] = [0.94, 0.97, 1.03, 1.06];

/// How far above the critical angle a pavilion that sits just under it is taken at least when it
/// is steepened, in degrees: a smaller step stays inside the cutting error guard 4 tests (0.3).
///
/// Start value until the calibration.
pub const PAVILION_CLEAR_OF_CRITICAL_DEG: f64 = 0.75;

/// "Just under": at most this many degrees below the cleared angle.
const NEAR_CRITICAL_DEG: f64 = 1.5;

/// The smallest mast a hinge may give; a hinge behind the plane (or on the axis) gives less.
const MIN_MAST: f64 = 1e-9;

/// An angle that moves less than this, in degrees, is unchanged.
const MIN_CHANGE_DEG: f64 = 1e-6;

/// The weaknesses M6 is tried for: the center ones, small tilt and depth.
const ADDRESSED: [WeaknessKind; 6] = [
    WeaknessKind::ViewerReflection,
    WeaknessKind::OneNoteCenter,
    WeaknessKind::CoarseCenter,
    WeaknessKind::SmallTiltWindow,
    WeaknessKind::YieldOrDepth,
    WeaknessKind::DarkCenter,
];

/// M6: the pavilion angles by a common factor on their tangents.
#[derive(Debug, Clone, Copy, Default)]
pub struct PavilionAngles;

/// One pavilion candidate: the factor on the tangent of every pavilion facet angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PavilionParams {
    /// The factor on the tangent of each angle; below one makes the pavilion shallower.
    pub factor: f64,
}

/// A planned angle change: the tier, its angle now and its new angle, both signed.
type Change = (usize, f64, f64);

/// The pavilion facet tiers of the base (the pavilion block without the culet), ascending.
fn pavilion_facets(base: &BaseAnalysis) -> Vec<usize> {
    base.tiers_of_block(Block::Pavilion)
        .into_iter()
        .filter(|&tier| {
            base.design
                .tiers
                .get(tier)
                .is_some_and(|held| held.angle_deg.abs() > MIN_CHANGE_DEG)
        })
        .collect()
}

/// The weaknesses of `ADDRESSED` that fired, in the order of [`WeaknessKind`].
fn fired(base: &BaseAnalysis) -> Vec<WeaknessKind> {
    let Some(sense) = &base.sense else {
        return Vec::new();
    };
    let mut kinds: Vec<WeaknessKind> = sense
        .weaknesses
        .iter()
        .map(|weakness| weakness.kind)
        .filter(|kind| ADDRESSED.contains(kind))
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// The flat tiers of the base in the order they are cut.
fn flat_order(base: &BaseAnalysis) -> Vec<usize> {
    base.cutting_order
        .iter()
        .filter_map(|tier_ref| match tier_ref {
            TierRef::Flat(index) => Some(*index),
            TierRef::Concave(_) => None,
        })
        .collect()
}

/// The tiers whose angle the move changes, with their new angles.
///
/// A tier that follows a relation is left to its relation. A pinned tier without a hinge cannot turn
/// and is left alone. With a factor below one a tier already under the critical angle plus the safety
/// margin keeps its angle, and no tier goes below that floor. With a factor above one a tier just
/// under the critical angle goes at least [`PAVILION_CLEAR_OF_CRITICAL_DEG`] above it.
fn planned_changes(base: &BaseAnalysis, factor: f64) -> Result<Vec<Change>, BuildRefusal> {
    let facets = pavilion_facets(base);
    if facets.is_empty() {
        return Err(BuildRefusal::NotApplicable);
    }
    let floor = ((base.material.critical_angle_deg + SAFE_MARGIN_DEG) * 100.0).ceil() / 100.0;
    let clear = ((base.material.critical_angle_deg + PAVILION_CLEAR_OF_CRITICAL_DEG) * 100.0)
        .ceil()
        / 100.0;
    let mut changes = Vec::new();
    for tier in facets {
        let Some(held) = base.design.tiers.get(tier) else {
            continue;
        };
        let pinned = matches!(held.constraint, MeetConstraint::ScaleReference(_));
        if base.design.is_tier_driven(tier) || (pinned && !base.hinges.contains_key(&tier)) {
            continue;
        }
        let magnitude = held.angle_deg.abs();
        let scaled = (factor * magnitude.to_radians().tan()).atan().to_degrees();
        let wanted = if factor < 1.0 {
            if magnitude < floor {
                continue;
            }
            scaled.max(floor)
        } else if magnitude < clear && clear - magnitude <= NEAR_CRITICAL_DEG {
            scaled.max(clear)
        } else {
            scaled
        };
        let rounded = (wanted * 100.0).round() / 100.0;
        if (rounded - magnitude).abs() < MIN_CHANGE_DEG {
            continue;
        }
        let signed = rounded.copysign(held.angle_deg);
        if !angle_is_safe(held.angle_deg, signed) {
            return Err(BuildRefusal::AngleNotAllowed);
        }
        changes.push((tier, held.angle_deg, signed));
    }
    if changes.is_empty() {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    Ok(changes)
}

/// Turns the pinned pavilion tiers cut after the first changed tier into picked meets where they
/// stand on a corner, in `design`. Returns the positions adopted, ascending.
fn adopt_dependants(
    base: &BaseAnalysis,
    design: &mut Design,
    changes: &[Change],
) -> Result<Vec<usize>, BuildRefusal> {
    let order = flat_order(base);
    let first = order
        .iter()
        .position(|tier| changes.iter().any(|&(changed, _, _)| changed == *tier))
        .ok_or(BuildRefusal::NotApplicable)?;
    let mut adopted = Vec::new();
    for &tier in order.iter().skip(first + 1) {
        let eligible = base.block_of(tier) == Some(Block::Pavilion)
            && design
                .tiers
                .get(tier)
                .is_some_and(|held| matches!(held.constraint, MeetConstraint::ScaleReference(_)));
        if !eligible {
            continue;
        }
        if let Some(edit) = adopt_in_place(design, &base.solved, tier) {
            design
                .apply_edit(edit)
                .map_err(|_| BuildRefusal::EditRefused)?;
            adopted.push(tier);
        }
    }
    adopted.sort_unstable();
    Ok(adopted)
}

/// Applies the angle changes to `design` as one edit, with the hinge mast for every changed tier that
/// is still pinned, and settles the relations.
fn apply_turns(
    base: &BaseAnalysis,
    design: &mut Design,
    changes: &[Change],
) -> Result<(), BuildRefusal> {
    let mut edits = vec![Edit::RetargetAngles {
        changes: changes.to_vec(),
    }];
    for &(tier, _, new_deg) in changes {
        let pinned = design
            .tiers
            .get(tier)
            .is_some_and(|held| matches!(held.constraint, MeetConstraint::ScaleReference(_)));
        if !pinned {
            continue;
        }
        let hinge = base
            .hinges
            .get(&tier)
            .ok_or(BuildRefusal::AngleNotAllowed)?;
        let mast = mast_through(new_deg, hinge.azimuth_rad, hinge.side, hinge.point);
        if !mast.is_finite() || mast <= MIN_MAST {
            return Err(BuildRefusal::AngleNotAllowed);
        }
        edits.push(Edit::SetConstraint {
            index: tier,
            constraint: MeetConstraint::ScaleReference(mast),
        });
    }
    design
        .apply_edit(Edit::Batch(edits))
        .map_err(|_| BuildRefusal::EditRefused)?;
    if settle_relations(design) {
        Ok(())
    } else {
        Err(BuildRefusal::AngleNotAllowed)
    }
}

/// What the move did, for the sentence and the cache key.
fn move_params(
    base: &BaseAnalysis,
    params: PavilionParams,
    changes: &[Change],
    adopted: &[usize],
) -> MoveParams {
    let codes = tier_codes(&base.design);
    let mut record = MoveParams::new(MoveFamily::Pavilion);
    record.tiers = changes.iter().map(|&(tier, _, _)| tier).collect();
    record.tier_codes = record
        .tiers
        .iter()
        .filter_map(|&tier| codes.get(tier).cloned())
        .collect();
    record.amount = Some(params.factor);
    if let Some(&(_, old_deg, new_deg)) = changes.first() {
        // A tier taken clear of the critical angle moved further than the factor asked for.
        let ratio = new_deg.abs().to_radians().tan() / old_deg.abs().to_radians().tan();
        if (ratio - params.factor).abs() > 0.005 {
            record.amount = Some(ratio);
        }
        record.angle_deg = Some(new_deg.abs());
        record.angle_offset_deg = Some(new_deg.abs() - old_deg.abs());
    }
    record.extra = vec![("adopted", adopted.len() as f64)];
    record
}

/// Builds one pavilion-angle candidate. It does not run the gate.
///
/// Each pavilion facet tier gets `atan(factor * tan(angle))`, rounded to 0.01 degree and clamped at
/// the critical angle plus the safety margin when the factor is below one. The seed's `refine_tiers`
/// are the changed tiers and the adopted ones; `adopts` lists the tiers turned from a pinned depth
/// into a picked meet, and the design is solved once to check that it solves.
///
/// # Errors
///
/// - `NotApplicable` when the design has no pavilion facet tier;
/// - `AngleNotAllowed` when the factor is not a positive number, when no tier changes (all are held
///   at the floor, or follow a relation), when an angle is not safe, or when a hinge gives no mast;
/// - `EditRefused` when an edit does not apply, and `Gate(Solve)` when the design does not solve.
pub fn build(base: &BaseAnalysis, params: &PavilionParams) -> Result<Seed, BuildRefusal> {
    if !params.factor.is_finite() || params.factor <= 0.0 {
        return Err(BuildRefusal::AngleNotAllowed);
    }
    let changes = planned_changes(base, params.factor)?;
    let mut design = base.design.clone();
    let adopted = adopt_dependants(base, &mut design, &changes)?;
    apply_turns(base, &mut design, &changes)?;
    let solves = design.solve().is_ok_and(|solved| {
        solved.len() == design.tiers.len()
            && solved
                .iter()
                .all(|tier| tier.strategy != SolveStrategy::Failed)
    });
    if !solves {
        return Err(BuildRefusal::Gate(GateFailure::whole(
            GateFailureKind::Solve,
        )));
    }
    let record = move_params(base, *params, &changes, &adopted);
    let mut seed = Seed::new(design, record);
    seed.refine_tiers = changes
        .iter()
        .map(|&(tier, _, _)| tier)
        .chain(adopted.iter().copied())
        .collect::<BTreeSet<usize>>();
    seed.adopts = adopted;
    Ok(seed)
}

impl Move for PavilionAngles {
    fn family(&self) -> MoveFamily {
        MoveFamily::Pavilion
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        if pavilion_facets(base).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired(base),
            control: true,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let mut seeds = Vec::new();
        if limits.options.block == Some(Block::Crown) {
            return seeds;
        }
        for &factor in &PAVILION_FACTORS {
            if seeds.len() >= limits.max_seeds {
                break;
            }
            let Ok(mut seed) = build(base, &PavilionParams { factor }) else {
                continue;
            };
            seed.params.ordinal = seeds.len();
            seeds.push(seed);
        }
        seeds
    }
}
