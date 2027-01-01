//! The gate: every candidate, at every stage, passes all ten steps or is dropped.
//!
//! [`check`] takes the [`BaseAnalysis`] of the run, a candidate design and the family of the move
//! that made it. The steps, in order:
//!
//! 1. the design solves;
//! 2. the solid closes;
//! 3. no more tiers without a meet point than the base has (a snap of explicit depths is tried once);
//! 4. the girdle is level when the base's is;
//! 5. the girdle band keeps [`GATE_MIN_GIRDLE_FRACTION`] of the base's overall and at its thinnest
//!    point, loses no wall, and the outline is unchanged unless the move is of the girdle family;
//! 6. no new undersized or vanished facet, no index off the gear, every tier's index set a complete
//!    orbit (or already incomplete in the base);
//! 7. no angle changes sign or leaves the safe range, no new or changed pavilion tier sits within
//!    the safety margin of the critical angle;
//! 8. no tier meets a tier cut later;
//! 9. the relations settle;
//! 10. a new tier has a name and a code of its own.
//!
//! A tier of the candidate is the same tier as one of the base when it has the same `TierId`. A
//! tier that has no counterpart is new, and held to the stricter rules.
//!
//! The step functions are `pub(super)` so the tests can call each one on a hand-made design.

use super::{
    base::{
        BaseAnalysis, Reading, floating_tiers, girdle_state_of, measure_shape, outline_equal,
        outline_of, planes_hash, read_stone, tier_codes, warning_counts,
    },
    helpers::{angle_is_safe, new_angle_is_safe, relations_hold},
    types::{
        GateFailure, GateFailureKind, GateRules, Gated, GatedStone, GirdleState, MoveFamily,
        WarningCounts,
    },
};
use crate::{
    design::{
        AlignedMasts, CutMeet, CutMeetAnchor, CutMeets, DEFAULT_SNAP_MAX_MOVE_FRACTION, Design,
        SnapMove, girdle_band_in, girdle_level::GirdleLevel, tier_plane_ranges_aligned,
    },
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning,
        check_manufacturability_flat_with_geometry,
    },
    optics_hints::SAFE_MARGIN_DEG,
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy, SolvedTier, classify_blocks};
use std::{collections::BTreeMap, ops::Range};

/// The share of the base's girdle band a candidate must keep, overall and at its thinnest point.
///
/// The same 80 percent as Optimize's "Keep the Girdle". A start value until the calibration.
pub const GATE_MIN_GIRDLE_FRACTION: f64 = 0.8;

/// A candidate solved and read: the design, its masts, its stone and its plane ranges.
struct Work {
    /// The candidate; replaced by a snapped copy when the snap moves a depth.
    design: Design,
    /// Its solve.
    solved: Vec<SolvedTier>,
    /// Its planes, closed mesh and measurements.
    reading: Reading,
    /// The planes each tier contributes.
    ranges: Vec<Range<usize>>,
}

/// What step 3 found.
struct Found {
    /// The meets of the design as gated.
    meets: CutMeets,
    /// The floating tiers in cutting order.
    floating: Vec<usize>,
    /// The depths the snap moved.
    snapped: Vec<SnapMove>,
}

/// Steps 1 and 2: solves `design` and reads its closed stone.
fn solve_candidate(design: Design) -> Result<Work, GateFailure> {
    let Ok(solved) = design.solve() else {
        return Err(GateFailure::whole(GateFailureKind::Solve));
    };
    if solved.len() != design.tiers.len()
        || solved
            .iter()
            .any(|tier| tier.strategy == SolveStrategy::Failed)
    {
        return Err(GateFailure::whole(GateFailureKind::Solve));
    }
    work_from_solved(design, solved)
}

/// Step 2: reads the closed stone of a design and its solve, without solving again.
fn work_from_solved(design: Design, solved: Vec<SolvedTier>) -> Result<Work, GateFailure> {
    let Some(reading) = read_stone(&design, &solved) else {
        return Err(GateFailure::whole(GateFailureKind::NotClosed));
    };
    let Some(masts) = AlignedMasts::new(&design, &solved) else {
        return Err(GateFailure::whole(GateFailureKind::NotClosed));
    };
    let ranges = tier_plane_ranges_aligned(&design, &masts);
    drop(masts);
    Ok(Work {
        design,
        solved,
        reading,
        ranges,
    })
}

/// The meets of a solved candidate and the tiers that float.
fn measure_meets(work: &Work) -> Result<(CutMeets, Vec<usize>), GateFailure> {
    let meets = work
        .design
        .cut_meets(&work.solved)
        .ok_or_else(|| GateFailure::whole(GateFailureKind::NotClosed))?;
    let floating = floating_tiers(&meets, &work.design);
    Ok((meets, floating))
}

/// Step 3: the floating tiers of the candidate may not outnumber the base's.
///
/// When they do, one snap of the explicit depths onto the nearest meet point is tried (the default
/// 2 percent of the stone's size); what still floats is counted and named. With
/// `rules.keep_meet_points` off the count is reported and not refused.
fn meets_step(
    base: &BaseAnalysis,
    work: &mut Work,
    rules: GateRules,
) -> Result<Found, GateFailure> {
    let (mut meets, mut floating) = measure_meets(work)?;
    let mut snapped = Vec::new();
    if floating.len() > base.floating.len() {
        let mut moved = work.design.clone();
        let max_move = DEFAULT_SNAP_MAX_MOVE_FRACTION * meets.size;
        if let Some(report) = moved.snap_depths_to_meets(&work.solved, max_move)
            && !report.moved.is_empty()
        {
            *work = solve_candidate(moved)?;
            (meets, floating) = measure_meets(work)?;
            snapped = report.moved;
        }
    }
    if rules.keep_meet_points && floating.len() > base.floating.len() {
        return Err(GateFailure::new(
            GateFailureKind::MoreFloatingTiers,
            floating,
        ));
    }
    Ok(Found {
        meets,
        floating,
        snapped,
    })
}

/// Step 4: the girdle is level when the base's is. Returns the reading for the badge.
fn level_step(
    base: &BaseAnalysis,
    work: &Work,
) -> Result<(GirdleState, Option<GirdleLevel>), GateFailure> {
    let level = work.design.girdle_level_in(
        &work.solved,
        &work.reading.planes,
        &work.reading.mesh,
        &work.reading.metrics,
    );
    let state = girdle_state_of(level.as_ref());
    if base.girdle_state() == GirdleState::Level && state != GirdleState::Level {
        let cut_in = level.as_ref().map_or_default(|held| held.cut_in.clone());
        return Err(GateFailure::new(GateFailureKind::GirdleNotLevel, cut_in));
    }
    Ok((state, level))
}

/// Step 5: the girdle band, its walls and the outline. Returns whether the outline changed.
fn band_step(base: &BaseAnalysis, work: &Work, family: MoveFamily) -> Result<bool, GateFailure> {
    band_checks(base, work, family.changes_outline())
}

/// The checks of step 5, with the outline allowed to change or not.
fn band_checks(
    base: &BaseAnalysis,
    work: &Work,
    outline_may_change: bool,
) -> Result<bool, GateFailure> {
    let overall = work.reading.metrics.girdle_thickness;
    if let Some(start) = base.girdle_thickness.filter(|start| *start > 0.0)
        && !overall.is_some_and(|now| now > 0.0 && now >= GATE_MIN_GIRDLE_FRACTION * start)
    {
        return Err(GateFailure::whole(GateFailureKind::GirdleBandThinner));
    }
    let band = girdle_band_in(
        &work.design,
        &work.ranges,
        &work.reading.planes,
        &work.reading.mesh,
    );
    if let Some(start) = base.girdle_band {
        let Some(now) = band else {
            return Err(GateFailure::whole(GateFailureKind::GirdleWallLost));
        };
        if now.live_walls < start.live_walls {
            return Err(GateFailure::whole(GateFailureKind::GirdleWallLost));
        }
        let thin = now.is_knife_edge()
            || now.min_thickness < GATE_MIN_GIRDLE_FRACTION * start.min_thickness;
        if !start.is_knife_edge() && thin {
            return Err(GateFailure::whole(GateFailureKind::GirdleThinnestPoint));
        }
    }
    let changed = !outline_equal(&base.outline, &outline_of(&work.design, &work.solved));
    if changed && !outline_may_change {
        return Err(GateFailure::whole(GateFailureKind::OutlineChanged));
    }
    Ok(changed)
}

/// The tier of the base the candidate tier at `index` is, by `TierId`; `None` for a new tier.
pub(super) fn matched_base_tier(
    base: &BaseAnalysis,
    design: &Design,
    index: usize,
) -> Option<usize> {
    design
        .tier_id_at(index)
        .and_then(|id| base.design.index_of_tier_id(id))
}

/// Picks one kind of warning count out of a tier's [`WarningCounts`].
type WarningSelect = fn(&WarningCounts) -> usize;

/// The positions of the tiers whose count of one kind of warning is above the base's for the same
/// tier (a new tier has a base count of zero).
fn tiers_over(
    base: &BaseAnalysis,
    design: &Design,
    counts: &BTreeMap<crate::design::TierId, WarningCounts>,
    select: WarningSelect,
) -> Vec<usize> {
    (0..design.tiers.len())
        .filter(|&index| {
            let id = design.tier_id_at_or_synthetic(index);
            let now = counts.get(&id).map_or(0, select);
            let before = base.warning_counts.get(&id).map_or(0, select);
            now > before
        })
        .collect()
}

/// Step 6, the first half: a vanished or undersized facet, or an index off the gear, that the
/// base did not have on the same tier.
pub(super) fn facet_failure(
    base: &BaseAnalysis,
    design: &Design,
    warnings: &[ManufacturabilityWarning],
) -> Option<GateFailure> {
    let counts = warning_counts(warnings);
    let checks: [(GateFailureKind, WarningSelect); 3] = [
        (GateFailureKind::VanishedFacet, |held| held.vanishing),
        (GateFailureKind::UndersizedFacet, |held| held.undersized),
        (GateFailureKind::OffGear, |held| held.fractional),
    ];
    checks.into_iter().find_map(|(kind, select)| {
        let tiers = tiers_over(base, design, &counts, select);
        (!tiers.is_empty()).then_some(GateFailure::new(kind, tiers))
    })
}

/// Step 6, the second half: a tier whose index set is not a complete orbit under the symmetry and
/// mirror, unless the same tier of the base was incomplete already.
pub(super) fn orbit_failure(base: &BaseAnalysis, design: &Design) -> Option<GateFailure> {
    let tiers: Vec<usize> = design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(index, tier)| {
            let complete = orbit_units(&tier.indices, &design.meta)
                .iter()
                .all(OrbitUnit::is_complete);
            let was_incomplete = matched_base_tier(base, design, index)
                .and_then(|at| base.orbit_complete.get(at))
                .is_some_and(|held| !held);
            !complete && !was_incomplete
        })
        .map(|(index, _)| index)
        .collect();
    (!tiers.is_empty()).then_some(GateFailure::new(GateFailureKind::IncompleteOrbit, tiers))
}

/// Step 7: an angle that changes sign or leaves the safe range, or a new or changed pavilion tier
/// within [`SAFE_MARGIN_DEG`] of the critical angle of the material.
///
/// A tier that keeps its angle bit for bit is not looked at. A pavilion tier that changed may be
/// steeper than it was without reaching the margin.
pub(super) fn angle_failure(base: &BaseAnalysis, design: &Design) -> Option<GateFailure> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    let mut unsafe_tiers = Vec::new();
    let mut shallow_tiers = Vec::new();
    for (index, tier) in design.tiers.iter().enumerate() {
        let original = matched_base_tier(base, design, index)
            .and_then(|at| base.design.tiers.get(at))
            .map(|held| held.angle_deg);
        if original.is_some_and(|angle| angle.to_bits() == tier.angle_deg.to_bits()) {
            continue;
        }
        let safe = original.map_or_else(
            || new_angle_is_safe(tier.angle_deg),
            |angle| angle_is_safe(angle, tier.angle_deg),
        );
        if !safe {
            unsafe_tiers.push(index);
            continue;
        }
        let magnitude = tier.angle_deg.abs();
        let judged = blocks.get(index) == Some(&Block::Pavilion)
            && !crate::design::is_horizontal_angle(tier.angle_deg)
            && !crate::design::is_girdle_angle(tier.angle_deg);
        let steeper = original.is_some_and(|angle| magnitude >= angle.abs());
        if judged && magnitude < floor && !steeper {
            shallow_tiers.push(index);
        }
    }
    if !unsafe_tiers.is_empty() {
        return Some(GateFailure::new(GateFailureKind::UnsafeAngle, unsafe_tiers));
    }
    (!shallow_tiers.is_empty()).then_some(GateFailure::new(
        GateFailureKind::BelowCriticalAngle,
        shallow_tiers,
    ))
}

/// Step 8: a tier whose meet names a tier cut later, that the base did not have on the same tier.
pub(super) fn order_failure(
    base: &BaseAnalysis,
    design: &Design,
    warnings: &[ManufacturabilityWarning],
) -> Option<GateFailure> {
    let counts = warning_counts(warnings);
    let tiers = tiers_over(base, design, &counts, |held| held.out_of_order);
    (!tiers.is_empty()).then_some(GateFailure::new(GateFailureKind::OutOfOrder, tiers))
}

/// Step 9: the relations evaluate and every follower holds the angle its relation gives.
pub(super) fn relations_failure(design: &Design) -> Option<GateFailure> {
    match relations_hold(design) {
        Ok(()) => None,
        Err(Some(position)) => Some(GateFailure::new(GateFailureKind::Relations, vec![position])),
        Err(None) => Some(GateFailure::whole(GateFailureKind::Relations)),
    }
}

/// Step 10: a new tier shares no name with another tier, and no two tiers share a code.
pub(super) fn name_failure(base: &BaseAnalysis, design: &Design) -> Option<GateFailure> {
    let codes = tier_codes(design);
    let mut clashes = Vec::new();
    for (index, tier) in design.tiers.iter().enumerate() {
        let is_new = matched_base_tier(base, design, index).is_none();
        let names = tier.names();
        let name_clash = design.tiers.iter().enumerate().any(|(other, held)| {
            other != index
                && held
                    .names()
                    .iter()
                    .any(|name| names.iter().any(|mine| mine.eq_ignore_ascii_case(name)))
        });
        let code_clash = codes.get(index).is_some_and(|code| {
            codes
                .iter()
                .enumerate()
                .any(|(other, held)| other != index && held == code)
        });
        if code_clash || (is_new && name_clash) {
            clashes.push(index);
        }
    }
    (!clashes.is_empty()).then_some(GateFailure::new(GateFailureKind::DuplicateName, clashes))
}

/// Turns the first failure found into an `Err`.
fn fail_with(found: Option<GateFailure>) -> Result<(), GateFailure> {
    found.map_or(Ok(()), Err)
}

/// Steps 6 to 10, which read the finished design and its warnings.
fn design_steps(base: &BaseAnalysis, work: &Work) -> Result<(), GateFailure> {
    let warnings = check_manufacturability_flat_with_geometry(
        &work.design,
        &work.solved,
        Some(&work.reading.mesh),
        Some(&work.reading.metrics),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    fail_with(facet_failure(base, &work.design, &warnings))?;
    fail_with(orbit_failure(base, &work.design))?;
    fail_with(angle_failure(base, &work.design))?;
    fail_with(order_failure(base, &work.design, &warnings))?;
    fail_with(relations_failure(&work.design))?;
    fail_with(name_failure(base, &work.design))
}

/// The gate with its switches and the stone behind the facts.
///
/// Runs the ten steps of the module docs on `candidate`. The returned [`GatedStone`] holds the
/// design as gated (a snap may have moved explicit depths, listed in [`Gated::snapped`]), its solve
/// and the facts.
///
/// # Errors
///
/// The [`GateFailure`] of the first step the candidate fails.
pub fn check_stone(
    base: &BaseAnalysis,
    candidate: &Design,
    family: MoveFamily,
    rules: GateRules,
) -> Result<GatedStone, GateFailure> {
    let mut work = solve_candidate(candidate.clone())?;
    let found = meets_step(base, &mut work, rules)?;
    let (girdle, level) = level_step(base, &work)?;
    let outline_changed = band_step(base, &work, family)?;
    design_steps(base, &work)?;
    let shape = measure_shape(&work.design, &work.reading, &work.ranges, level.as_ref());
    let table_set_by_size = found
        .meets
        .tiers
        .iter()
        .any(|meet| matches!(meet, CutMeet::Anchor(CutMeetAnchor::SetTableSize)));
    let gated = Gated {
        meets: found.meets,
        floating: found.floating,
        girdle,
        table_set_by_size,
        outline_changed,
        snapped: found.snapped,
        shape,
        planes_hash: planes_hash(&work.reading.planes),
    };
    Ok(GatedStone {
        gated,
        design: work.design,
        solved: work.solved,
    })
}

/// Gate steps 3 to 5 of a stone that passed the gate against its parent, held against the run's
/// base: no slow drift over several steps.
///
/// Step 3 compares the floating tiers the stone holds with the base's (no second snap: the stone is
/// already gated), step 4 the girdle state, step 5 rebuilds the stone's reading from its design and
/// solve (no new solve) and runs the band checks against `root`. The outline may change only when
/// `chain_has_girdle_move`.
///
/// # Errors
///
/// The [`GateFailure`] of the first step the stone fails against `root`.
pub(super) fn root_guard(
    root: &BaseAnalysis,
    stone: &GatedStone,
    rules: GateRules,
    chain_has_girdle_move: bool,
) -> Result<(), GateFailure> {
    if rules.keep_meet_points && stone.gated.floating.len() > root.floating.len() {
        return Err(GateFailure::new(
            GateFailureKind::MoreFloatingTiers,
            stone.gated.floating.clone(),
        ));
    }
    let work = work_from_solved(stone.design.clone(), stone.solved.clone())?;
    if root.girdle_state() == GirdleState::Level && stone.gated.girdle != GirdleState::Level {
        let level = work.design.girdle_level_in(
            &work.solved,
            &work.reading.planes,
            &work.reading.mesh,
            &work.reading.metrics,
        );
        let cut_in = level.as_ref().map_or_default(|held| held.cut_in.clone());
        return Err(GateFailure::new(GateFailureKind::GirdleNotLevel, cut_in));
    }
    band_checks(root, &work, chain_has_girdle_move).map(|_| ())
}

/// [`check`] with the switches of a run: `rules.keep_meet_points` off lets a candidate float more
/// tiers than the base (the badge then names them).
///
/// # Errors
///
/// The [`GateFailure`] of the first step the candidate fails.
pub fn check_with(
    base: &BaseAnalysis,
    candidate: &Design,
    family: MoveFamily,
    rules: GateRules,
) -> Result<Gated, GateFailure> {
    check_stone(base, candidate, family, rules).map(|stone| stone.gated)
}

/// The gate: all ten steps, with the meet points kept.
///
/// `family` is the family of the move that made `candidate`; only the girdle family may change the
/// outline. The candidate is not changed: where the gate's snap would move a depth, the facts are
/// those of the snapped copy, which [`check_stone`] returns.
///
/// # Errors
///
/// The [`GateFailure`] of the first step the candidate fails.
pub fn check(
    base: &BaseAnalysis,
    candidate: &Design,
    family: MoveFamily,
) -> Result<Gated, GateFailure> {
    check_with(base, candidate, family, GateRules::default())
}
