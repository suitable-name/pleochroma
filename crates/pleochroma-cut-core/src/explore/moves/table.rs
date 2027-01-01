//! M3, table size: a smaller or a larger table that stays on a real corner.
//!
//! Three ways, tried in this order for each target width. `TurnCrown` turns one crown tier about its
//! girdle hinge (`mast_through`) and searches its angle until the table has the target width: the
//! pinned tiers cut after it first become picked meets, so they follow the turn. `Repick` cuts
//! the table to another corner of the crown whose table is nearest the target. `SetSize` is the
//! one exception to "no free depths": the table is pinned (`ScaleReference`) at the depth
//! that gives the width, which the gate reports as `table_set_by_size` when the stone has no crown
//! vertex a table could meet, and as a floating table otherwise.

use super::{Applicability, BuildRefusal, Move, Seed, SeedLimits};
use crate::{
    design::{
        AlignedMasts, CutMeet, Design, PickCorner, TierHinge, TierRef, is_girdle_angle,
        mast_through, tier_plane_ranges_aligned,
    },
    edit::Edit,
    explore::{
        base::{BaseAnalysis, measure_shape, read_stone, tier_codes},
        helpers::{adopt_in_place, angle_is_safe, depth_candidates, settle_relations},
        types::{GateFailure, GateFailureKind, MoveFamily, MoveParams, WeaknessKind},
    },
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier};
use std::collections::BTreeSet;

/// The changes of the table width, in percent of the base width, in the order they are tried.
///
/// Start values until the calibration sessions.
pub const TABLE_WIDTH_CHANGES_PCT: [f64; 4] = [-8.0, -15.0, -22.0, 8.0];

/// How many crown tiers are tried as the one to turn, best candidate first.
///
/// A start value until the calibration sessions.
pub const TABLE_TURN_CANDIDATES: usize = 3;

/// The width of one step of the angle scan, in degrees.
const TURN_STEP_DEG: f64 = 1.0;

/// How many steps the angle scan takes on each side of the tier's angle.
const TURN_MAX_STEPS: u32 = 8;

/// How many times the bracket of the angle is halved.
const TURN_BISECTIONS: u32 = 14;

/// How far the table width after a turn may be from the target, in points of the stone's width.
///
/// A start value until the calibration sessions.
pub const TABLE_WIDTH_TOLERANCE_POINTS: f64 = 0.5;

/// The share of the asked change within which a re-picked table must land on the target.
///
/// A start value until the calibration sessions.
pub const TABLE_REPICK_SHARE: f64 = 0.35;

/// The step of the depth scan of `SetSize`, as a share of the table's own depth.
///
/// A start value until the calibration sessions.
pub const TABLE_SIZE_STEP_FRACTION: f64 = 0.01;

/// How many steps the depth scan of `SetSize` takes.
const TABLE_SIZE_STEPS: u32 = 60;

/// How many times the depth bracket of `SetSize` is halved.
const TABLE_SIZE_BISECTIONS: u32 = 30;

/// Two corner depths closer than this, in design units, are one depth.
const SAME_MAST: f64 = 1e-6;

/// The smallest mast a hinge may give; a hinge behind the plane (or on the axis) gives less.
const MIN_MAST: f64 = 1e-9;

/// The weaknesses M3 is tried for: viewer's reflection, contrast, fire, depth.
const ADDRESSED: [WeaknessKind; 4] = [
    WeaknessKind::ViewerReflection,
    WeaknessKind::LowContrast,
    WeaknessKind::WeakFire,
    WeaknessKind::YieldOrDepth,
];

/// M3: a smaller or larger table.
#[derive(Debug, Clone, Copy, Default)]
pub struct TableSize;

/// How the table is brought to the target width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMethod {
    /// Turn one crown tier about its girdle hinge until the table has the target width.
    TurnCrown,
    /// Cut the table to another corner of the crown.
    Repick,
    /// Pin the table to the depth that gives the width: "Table set by size".
    SetSize,
}

/// One table-size candidate: how much wider or narrower, and by which method.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableParams {
    /// The change of the table width in percent of the base width (negative: smaller).
    pub width_change_pct: f64,
    /// How the table gets that width.
    pub method: TableMethod,
}

/// The table tier: the horizontal tier on the crown side.
fn table_tier(base: &BaseAnalysis) -> Option<usize> {
    base.design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg == 0.0 && tier.angle_deg.is_sign_positive())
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

/// The tiers whose facets form the corners the table of the base meets; empty when it meets none.
fn meet_partners(base: &BaseAnalysis, table: usize) -> Vec<usize> {
    base.cut_meets
        .tiers
        .get(table)
        .and_then(|meet| match meet {
            CutMeet::Meets(tiers) => Some(tiers.clone()),
            CutMeet::Anchor(_) | CutMeet::Floats { .. } => None,
        })
        .unwrap_or_default()
}

/// The solve of `design`, or the gate's own refusal when it does not solve.
fn solve_design(design: &Design) -> Result<Vec<SolvedTier>, BuildRefusal> {
    match design.solve() {
        Ok(solved)
            if solved.len() == design.tiers.len()
                && solved
                    .iter()
                    .all(|tier| tier.strategy != SolveStrategy::Failed) =>
        {
            Ok(solved)
        }
        _ => Err(BuildRefusal::Gate(GateFailure::whole(
            GateFailureKind::Solve,
        ))),
    }
}

/// The width of the table of `design` in percent of the stone's width, or `None` when the design
/// does not solve, does not close or has no table facet.
fn table_width_pct(design: &Design) -> Option<f64> {
    let solved = solve_design(design).ok()?;
    let reading = read_stone(design, &solved)?;
    let masts = AlignedMasts::new(design, &solved)?;
    let ranges = tier_plane_ranges_aligned(design, &masts);
    measure_shape(design, &reading, &ranges, None).table_width_pct
}

/// One crown tier turned about its girdle hinge, searched in a working design.
struct Turn<'a> {
    /// The design the turn is applied to (the base with the pinned dependants adopted).
    design: &'a Design,
    /// The tier that turns.
    tier: usize,
    /// Its hinge on the girdle, measured on the base.
    hinge: &'a TierHinge,
    /// Its angle magnitude before the turn, in degrees.
    start_deg: f64,
}

impl Turn<'_> {
    /// The working design with the tier at `magnitude_deg`: a pinned tier keeps its hinge, a derived
    /// tier only changes its angle. `None` when the angle or the mast is not usable.
    fn design_at(&self, magnitude_deg: f64) -> Option<Design> {
        let current = self.design.tiers.get(self.tier)?;
        let signed = magnitude_deg.copysign(current.angle_deg);
        if !angle_is_safe(current.angle_deg, signed) {
            return None;
        }
        let mut edits = vec![Edit::RetargetAngles {
            changes: vec![(self.tier, current.angle_deg, signed)],
        }];
        if matches!(current.constraint, MeetConstraint::ScaleReference(_)) {
            let mast = mast_through(
                signed,
                self.hinge.azimuth_rad,
                self.hinge.side,
                self.hinge.point,
            );
            if !mast.is_finite() || mast <= MIN_MAST {
                return None;
            }
            edits.push(Edit::SetConstraint {
                index: self.tier,
                constraint: MeetConstraint::ScaleReference(mast),
            });
        }
        let mut trial = self.design.clone();
        trial.apply_edit(Edit::Batch(edits)).ok()?;
        settle_relations(&mut trial).then_some(trial)
    }

    /// The table width in percent with the tier at `magnitude_deg`.
    fn width_at(&self, magnitude_deg: f64) -> Option<f64> {
        table_width_pct(&self.design_at(magnitude_deg)?)
    }
}

/// Halves the bracket between `near` (not yet past the target) and `far` (past it), as offsets from
/// the start angle, and returns the angle magnitude in between. `None` when a width cannot be read.
fn bisect(turn: &Turn<'_>, mut near: f64, mut far: f64, past: &dyn Fn(f64) -> bool) -> Option<f64> {
    for _ in 0..TURN_BISECTIONS {
        let middle = f64::midpoint(near, far);
        let width = turn.width_at(turn.start_deg + middle)?;
        if past(width) {
            far = middle;
        } else {
            near = middle;
        }
    }
    Some(turn.start_deg + f64::midpoint(near, far))
}

/// The angle magnitude at which the table has the `target` width, found by scanning outward from the
/// tier's angle in one-degree steps for the first crossing and halving it. `None` when the scan
/// finds no crossing.
fn find_angle(turn: &Turn<'_>, before: f64, target: f64) -> Option<f64> {
    let side = before - target;
    let past = |width: f64| (width - target) * side <= 0.0;
    for step in 1..=TURN_MAX_STEPS {
        for direction in [1.0_f64, -1.0] {
            let reached = f64::from(step) * TURN_STEP_DEG * direction;
            let Some(width) = turn.width_at(turn.start_deg + reached) else {
                continue;
            };
            if past(width) {
                let near = f64::mul_add(direction, -TURN_STEP_DEG, reached);
                return bisect(turn, near, reached, &past);
            }
        }
    }
    None
}

/// The crown tiers that may be turned, best first: those the table meets, those that touch the
/// girdle with a whole edge, then stored order. A tier needs a hinge, no relation and no target.
fn turn_candidates(base: &BaseAnalysis, table: usize) -> Vec<usize> {
    let meets = meet_partners(base, table);
    let mut tiers: Vec<usize> = base
        .tiers_of_block(Block::Crown)
        .into_iter()
        .filter(|&tier| {
            tier != table
                && base.hinges.contains_key(&tier)
                && !base.design.is_tier_driven(tier)
                && base.design.tier_target(tier).is_none()
        })
        .collect();
    tiers.sort_by_key(|&tier| {
        let wall_edge = base.hinges.get(&tier).is_some_and(|hinge| hinge.wall_edge);
        (!meets.contains(&tier), !wall_edge, tier)
    });
    tiers.truncate(TABLE_TURN_CANDIDATES);
    tiers
}

/// The base with every pinned tier cut after `turned` adopted as a picked meet where it can be,
/// and the positions that were adopted, ascending. `None` when an adoption does not apply.
fn adopt_dependants(base: &BaseAnalysis, turned: usize) -> Option<(Design, Vec<usize>)> {
    let order = flat_order(base);
    let from = order.iter().position(|&tier| tier == turned)?;
    let mut design = base.design.clone();
    let mut adopted = Vec::new();
    for &tier in order.iter().skip(from + 1) {
        let pinned = design.tiers.get(tier).is_some_and(|held| {
            matches!(held.constraint, MeetConstraint::ScaleReference(_))
                && !is_girdle_angle(held.angle_deg)
        });
        if !pinned {
            continue;
        }
        if let Some(edit) = adopt_in_place(&design, &base.solved, tier) {
            design.apply_edit(edit).ok()?;
            adopted.push(tier);
        }
    }
    adopted.sort_unstable();
    Some((design, adopted))
}

/// What a method built, before the record of what was done is made.
struct Built {
    /// The candidate.
    design: Design,
    /// The table tier.
    table: usize,
    /// The turned crown tier, for `TurnCrown`.
    turned: Option<usize>,
    /// The tiers of the base that form the corner the table meets.
    corner_tiers: Vec<usize>,
    /// The pinned tiers adopted as picked meets.
    adopted: Vec<usize>,
    /// The table width of the base, in percent of the stone's width.
    before: f64,
    /// The table width of the candidate, in percent of the stone's width.
    after: f64,
}

/// The seed of a built candidate, with its record.
fn seed_of(base: &BaseAnalysis, params: &TableParams, built: Built) -> Seed {
    let codes = tier_codes(&base.design);
    let mut record = MoveParams::new(MoveFamily::Table);
    record.tiers = std::iter::once(built.table).chain(built.turned).collect();
    record.tiers.sort_unstable();
    record.tier_codes = std::iter::once(built.table)
        .chain(built.turned)
        .filter_map(|tier| codes.get(tier).cloned())
        .collect();
    record.amount = Some(params.width_change_pct);
    if let Some(tier) = built.turned
        && let (Some(old), Some(new)) = (base.design.tiers.get(tier), built.design.tiers.get(tier))
    {
        record.angle_deg = Some(new.angle_deg.abs());
        record.angle_offset_deg = Some(new.angle_deg.abs() - old.angle_deg.abs());
    }
    record.corner_tiers.clone_from(&built.corner_tiers);
    let method = match params.method {
        TableMethod::TurnCrown => 0.0,
        TableMethod::Repick => 1.0,
        TableMethod::SetSize => 2.0,
    };
    record.extra = vec![
        ("width_before_pct", built.before),
        ("width_after_pct", built.after),
        ("method", method),
    ];
    let mut refine: BTreeSet<usize> = BTreeSet::from([built.table]);
    refine.extend(built.turned);
    refine.extend(built.corner_tiers.iter().copied());
    let mut seed = Seed::new(built.design, record);
    seed.refine_tiers = refine;
    seed.adopts = built.adopted;
    seed
}

/// `TurnCrown`: the first candidate tier whose turn gives the table the target width.
fn turn_seed(
    base: &BaseAnalysis,
    params: &TableParams,
    table: usize,
    before: f64,
    target: f64,
) -> Result<Seed, BuildRefusal> {
    for tier in turn_candidates(base, table) {
        let Some(hinge) = base.hinges.get(&tier) else {
            continue;
        };
        let Some((working, adopted)) = adopt_dependants(base, tier) else {
            continue;
        };
        let Some(start) = working.tiers.get(tier).map(|held| held.angle_deg.abs()) else {
            continue;
        };
        let turn = Turn {
            design: &working,
            tier,
            hinge,
            start_deg: start,
        };
        let Some(angle) = find_angle(&turn, before, target) else {
            continue;
        };
        let rounded = (angle * 100.0).round() / 100.0;
        let Some(design) = turn.design_at(rounded) else {
            continue;
        };
        let Some(after) = table_width_pct(&design) else {
            continue;
        };
        if (after - target).abs() > TABLE_WIDTH_TOLERANCE_POINTS {
            continue;
        }
        let built = Built {
            design,
            table,
            turned: Some(tier),
            corner_tiers: meet_partners(base, table),
            adopted,
            before,
            after,
        };
        return Ok(seed_of(base, params, built));
    }
    Err(BuildRefusal::AngleNotAllowed)
}

/// `Repick`: the corner of the crown whose table is nearest the target width, if it is near enough.
fn repick_seed(
    base: &BaseAnalysis,
    params: &TableParams,
    table: usize,
    before: f64,
    target: f64,
) -> Result<Seed, BuildRefusal> {
    let current_mast = base
        .solved
        .get(table)
        .map(|tier| tier.mast.abs())
        .ok_or(BuildRefusal::NotApplicable)?;
    let mut corners = depth_candidates(&base.design, &base.solved, table);
    corners.dedup_by(|a, b| (a.mast - b.mast).abs() <= SAME_MAST);
    let mut best: Option<(f64, PickCorner, Design, f64)> = None;
    for corner in corners {
        if (corner.mast - current_mast).abs() <= SAME_MAST {
            continue;
        }
        let Some(edit) = base.design.meet_pick_edit(table, &corner) else {
            continue;
        };
        let mut trial = base.design.clone();
        if trial.apply_edit(edit).is_err() {
            continue;
        }
        let Some(width) = table_width_pct(&trial) else {
            continue;
        };
        let miss = (width - target).abs();
        if best.as_ref().is_none_or(|(least, _, _, _)| miss < *least) {
            best = Some((miss, corner, trial, width));
        }
    }
    let (miss, corner, design, after) = best.ok_or(BuildRefusal::NoCorner)?;
    if miss > TABLE_REPICK_SHARE * (target - before).abs() {
        return Err(BuildRefusal::NoCorner);
    }
    let built = Built {
        design,
        table,
        turned: None,
        corner_tiers: corner.tiers,
        adopted: Vec::new(),
        before,
        after,
    };
    Ok(seed_of(base, params, built))
}

/// The base with the table pinned at `mast`: its constraint becomes an explicit depth, and a target
/// or a pick it had is cleared so the depth decides. The tier keeps its id.
fn size_design(base: &BaseAnalysis, table: usize, mast: f64) -> Option<Design> {
    let mut edits = vec![Edit::SetConstraint {
        index: table,
        constraint: MeetConstraint::ScaleReference(mast),
    }];
    if base.design.tier_target(table).is_some() {
        edits.push(Edit::SetTierTarget {
            index: table,
            target: None,
        });
    }
    if base.design.tier_meet_pick(table).is_some() {
        edits.push(Edit::SetTierMeetPick {
            index: table,
            pick: None,
        });
    }
    let mut design = base.design.clone();
    design.apply_edit(Edit::Batch(edits)).ok()?;
    Some(design)
}

/// The table width in percent with the table pinned at `mast`.
fn width_at_mast(base: &BaseAnalysis, table: usize, mast: f64) -> Option<f64> {
    table_width_pct(&size_design(base, table, mast)?)
}

/// `SetSize`: the table pinned at the depth that gives the target width.
///
/// A higher table is a smaller one, so the depth is scanned from the table's own depth in one
/// direction, in steps of [`TABLE_SIZE_STEP_FRACTION`], to the first depth past the target, then
/// halved. A table that vanishes counts as past the target for a smaller table.
fn size_seed(
    base: &BaseAnalysis,
    params: &TableParams,
    table: usize,
    before: f64,
    target: f64,
) -> Result<Seed, BuildRefusal> {
    let start = base
        .solved
        .get(table)
        .map(|tier| tier.mast.abs())
        .filter(|mast| mast.is_finite() && *mast > MIN_MAST)
        .ok_or(BuildRefusal::NotApplicable)?;
    let direction = if target < before { 1.0 } else { -1.0 };
    let side = before - target;
    let past =
        |width: Option<f64>| width.map_or(direction > 0.0, |held| (held - target) * side <= 0.0);
    let at = |step: u32| {
        start * f64::mul_add(direction * f64::from(step), TABLE_SIZE_STEP_FRACTION, 1.0)
    };
    for step in 1..=TABLE_SIZE_STEPS {
        let reached = at(step);
        if reached <= MIN_MAST {
            break;
        }
        if !past(width_at_mast(base, table, reached)) {
            continue;
        }
        let (mut near, mut far) = (at(step - 1), reached);
        for _ in 0..TABLE_SIZE_BISECTIONS {
            let middle = f64::midpoint(near, far);
            if past(width_at_mast(base, table, middle)) {
                far = middle;
            } else {
                near = middle;
            }
        }
        let mast = (f64::midpoint(near, far) * 1e5).round() / 1e5;
        let design = size_design(base, table, mast).ok_or(BuildRefusal::EditRefused)?;
        let after = table_width_pct(&design).ok_or(BuildRefusal::NoCorner)?;
        if (after - target).abs() > TABLE_WIDTH_TOLERANCE_POINTS {
            return Err(BuildRefusal::NoCorner);
        }
        let built = Built {
            design,
            table,
            turned: None,
            corner_tiers: Vec::new(),
            adopted: Vec::new(),
            before,
            after,
        };
        return Ok(seed_of(base, params, built));
    }
    Err(BuildRefusal::NoCorner)
}

/// Builds one table-size candidate. It does not run the gate.
///
/// The target width is the base width changed by `params.width_change_pct`. With `TurnCrown` the
/// seed holds the design with one crown tier turned about its girdle hinge, the pinned tiers cut
/// after it adopted as picked meets, and the table at the target width within
/// [`TABLE_WIDTH_TOLERANCE_POINTS`]. With `Repick` it holds the design with the table cut to the
/// corner of the crown whose table is nearest the target (within [`TABLE_REPICK_SHARE`] of the change).
///
/// # Errors
///
/// - `NotApplicable` when the design has no table, its width cannot be read, or the change is not a
///   finite number other than zero that leaves a table;
/// - `AngleNotAllowed` (`TurnCrown`) when no candidate tier reaches the target width within eight
///   degrees of its angle;
/// - `NoCorner` (`Repick`) when no corner of the crown gives a table near the target, and
///   (`SetSize`) when no depth within 60 percent of the table's own depth gives the width;
/// - `Gate(Solve)` when a design does not solve.
pub fn build(base: &BaseAnalysis, params: &TableParams) -> Result<Seed, BuildRefusal> {
    let table = table_tier(base).ok_or(BuildRefusal::NotApplicable)?;
    let before = base
        .shape
        .table_width_pct
        .filter(|width| width.is_finite() && *width > 0.0)
        .ok_or(BuildRefusal::NotApplicable)?;
    let change = params.width_change_pct;
    if !change.is_finite() || change.abs() < 1e-9 || change <= -100.0 {
        return Err(BuildRefusal::NotApplicable);
    }
    let target = before * (1.0 + change / 100.0);
    match params.method {
        TableMethod::TurnCrown => turn_seed(base, params, table, before, target),
        TableMethod::Repick => repick_seed(base, params, table, before, target),
        TableMethod::SetSize => size_seed(base, params, table, before, target),
    }
}

impl Move for TableSize {
    fn family(&self) -> MoveFamily {
        MoveFamily::Table
    }

    fn applies(&self, base: &BaseAnalysis) -> Option<Applicability> {
        let table = table_tier(base)?;
        base.shape.table_width_pct?;
        if turn_candidates(base, table).is_empty() && base.corners_of(table).is_empty() {
            return None;
        }
        Some(Applicability {
            addresses: fired(base),
            control: false,
        })
    }

    fn seeds(&self, base: &BaseAnalysis, limits: &SeedLimits) -> Vec<Seed> {
        let mut seeds = Vec::new();
        if limits.options.block == Some(Block::Pavilion) {
            return seeds;
        }
        for &width_change_pct in &TABLE_WIDTH_CHANGES_PCT {
            if seeds.len() >= limits.max_seeds {
                break;
            }
            let turn = TableParams {
                width_change_pct,
                method: TableMethod::TurnCrown,
            };
            let repick = TableParams {
                method: TableMethod::Repick,
                ..turn
            };
            let size = TableParams {
                method: TableMethod::SetSize,
                ..turn
            };
            let Ok(mut seed) = build(base, &turn)
                .or_else(|_| build(base, &repick))
                .or_else(|_| build(base, &size))
            else {
                continue;
            };
            seed.params.ordinal = seeds.len();
            seeds.push(seed);
        }
        seeds
    }
}
