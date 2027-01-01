//! [`SolveContext`]: precomputed, immutable per-design solve state shared by
//! every pipeline run.

use glam::DVec3;

use super::super::{
    BLANK_DOMINATION_FACTOR, DEFAULT_PLAUSIBLE_SCALE, MAX_PLANES, MeetConstraint, MeetPick,
    MeetTierInput, PICK_INDEX_TOL, PICK_MIN_DET, SolveControl, SolveError, SolveStrategy,
    SolvedTier,
    blocks::{Block, classify_blocks, tier_sides},
    candidates::tier_normals,
    first_invalid_input,
    names::{MeetNameResolver, NamePartKind},
};
use crate::geometry::stone_metrics::pow2_scale_norm;

/// Precomputed, immutable per-design solve state: everything every pipeline run
/// shares (normals, block classification, name resolution, anchors, priors).
///
/// Built once per design; [`Self::run_pipeline`](super::pipeline) can then run
/// any number of times -- with different decision overrides -- without
/// re-deriving any of it. That reuse is what makes
/// [`solve_meet_points_verified`](super::super::solve_meet_points_verified)'s
/// externally-scored repair search affordable.
pub(in crate::geometry::meet_solver) struct SolveContext<'a> {
    pub(in crate::geometry::meet_solver) tiers: &'a [MeetTierInput],
    pub(super) normals: Vec<Vec<DVec3>>,
    pub(super) blocks: Vec<Block>,
    pub(super) resolved_named: Vec<Vec<usize>>,
    pub(super) unknown_named: Vec<Vec<String>>,
    pub(in crate::geometry::meet_solver) is_anchor: Vec<bool>,
    pub(super) scale_prior: f64,
    /// The design's absolute scale, rounded to the nearest power of two
    /// (`stone_metrics::pow2_scale_norm`, computed from the IEEE bits, so every platform
    /// rounds alike). The geometric thresholds of this module
    /// ([`super::super::EPS_FEAS`], [`super::super::LEVEL_TOL`] and others) are absolute
    /// and tuned for masts of order 1. `run_pipeline` therefore divides every anchor mast
    /// by this value, and `to_solved` multiplies the results back. A scale that rounds
    /// to `1.0` makes both steps exact no-ops.
    pub(super) scale_norm: f64,
    pub(super) domination_limit: f64,
    pub(in crate::geometry::meet_solver) total_planes: usize,
    /// Per tier: the three `(tier, instance)` planes of a usable pick, or `None`.
    pub(super) picks: Vec<Option<[(usize, usize); 3]>>,
    /// Per tier with a pick that is not usable: why, for the report.
    pub(super) pick_cause: Vec<Option<&'static str>>,
}

/// Why a pick that names a facet that is not in the input cannot be used.
pub(super) const PICK_CAUSE_MISSING: &str = "a picked facet does not exist";
/// Why a pick whose planes are (nearly) dependent cannot be used.
pub(super) const PICK_CAUSE_PARALLEL: &str = "the picked facets do not meet in one point";
/// Why a pick whose corner gives no usable mast cannot be used.
pub(super) const PICK_CAUSE_RANGE: &str = "the picked point is out of range";

/// The number of facet-plane instances the solver works with for `tiers`: the six
/// bounding-blank planes plus, per tier, one instance per index (a tier without indices has
/// the single instance `0`).
///
/// This is what [`SolveContext::prepare`] stores as its plane total and what the solver compares
/// with [`MAX_PLANES`](super::super::MAX_PLANES), so a caller can ask whether a design is over
/// the cap without solving it.
#[must_use]
pub fn plane_instance_count(tiers: &[MeetTierInput]) -> usize {
    tiers.iter().fold(6usize, |total, tier| {
        total.saturating_add(tier.indices.len().max(1))
    })
}

/// Whether `tiers` hold more plane instances than the solver takes
/// ([`SolveError::TooManyPlanes`]), decided from the input alone.
#[must_use]
pub fn exceeds_plane_cap(tiers: &[MeetTierInput]) -> bool {
    plane_instance_count(tiers) > MAX_PLANES
}

/// Finds the instance of tier `tier` whose index-wheel position is `index` (modulo the
/// gear). A tier without indices has the single instance `0`.
fn pick_instance(tier: &MeetTierInput, gear: f64, index: f64) -> Option<usize> {
    if tier.indices.is_empty() {
        return Some(0);
    }
    if super::super::super::cuts::gear::validate_index(index).is_err() {
        return None;
    }
    tier.indices.iter().position(|&candidate| {
        let diff = (candidate.rem_euclid(gear) - index.rem_euclid(gear)).rem_euclid(gear);
        diff.min(gear - diff) <= PICK_INDEX_TOL
    })
}

/// Resolves tier `i`'s pick to `(tier, instance)` planes, or the reason it is unusable.
fn resolve_pick(
    i: usize,
    pick: &MeetPick,
    tiers: &[MeetTierInput],
    normals: &[Vec<DVec3>],
    gear: f64,
) -> Result<[(usize, usize); 3], &'static str> {
    let mut planes = [(0usize, 0usize); 3];
    for (slot, plane) in planes.iter_mut().zip(&pick.planes) {
        if plane.tier >= tiers.len() || plane.tier == i {
            return Err(PICK_CAUSE_MISSING);
        }
        let instance =
            pick_instance(&tiers[plane.tier], gear, plane.index).ok_or(PICK_CAUSE_MISSING)?;
        *slot = (plane.tier, instance);
    }
    let [Some(a), Some(b), Some(c)] =
        planes.map(|(t, j)| normals.get(t).and_then(|row| row.get(j)).copied())
    else {
        return Err(PICK_CAUSE_MISSING);
    };
    let det = a.dot(b.cross(c)).abs();
    if det.is_nan() || det < PICK_MIN_DET {
        return Err(PICK_CAUSE_PARALLEL);
    }
    Ok(planes)
}

#[cfg(test)]
thread_local! {
    static PREPARATION_WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
pub(super) fn preparation_work() -> (usize, usize) {
    PREPARATION_WORK.with(std::cell::Cell::get)
}

impl<'a> SolveContext<'a> {
    /// Test convenience for a validated design and a non-cancelling control.
    #[cfg(test)]
    pub(in crate::geometry::meet_solver) fn new(
        gear_teeth_abs: u32,
        tiers: &'a [MeetTierInput],
    ) -> Self {
        Self::prepare(gear_teeth_abs, tiers, &SolveControl::default()).expect("valid test design")
    }

    /// Retains validation, size limit, then cancellation precedence. The first
    /// two checks scan input without allocating or preparing geometry.
    pub(in crate::geometry::meet_solver) fn prepare(
        gear_teeth_abs: u32,
        tiers: &'a [MeetTierInput],
        control: &SolveControl<'_>,
    ) -> Result<Self, SolveError> {
        if let Some(error) = first_invalid_input(gear_teeth_abs, tiers) {
            return Err(error);
        }
        let total_planes = plane_instance_count(tiers);
        if total_planes > MAX_PLANES {
            return Err(SolveError::TooManyPlanes {
                planes: total_planes,
                max: MAX_PLANES,
            });
        }
        if control.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        Self::build(gear_teeth_abs, tiers, total_planes, control)
    }

    /// Builds a new context, precomputing per-tier instance normals, block
    /// classification, resolved `"Meet <names>"` references, anchor flags, and
    /// the scale prior/domination limit -- see the type doc for why this is
    /// done once and reused.
    fn build(
        gear_teeth_abs: u32,
        tiers: &'a [MeetTierInput],
        total_planes: usize,
        control: &SolveControl<'_>,
    ) -> Result<Self, SolveError> {
        let sides = tier_sides(tiers);
        let mut normals = Vec::with_capacity(tiers.len());
        for (tier, crown) in tiers.iter().zip(sides) {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            normals.push(tier_normals(
                gear_teeth_abs,
                tier.angle_deg,
                &tier.indices,
                crown,
            ));
            #[cfg(test)]
            PREPARATION_WORK.with(|work| {
                let (normals, lookups) = work.get();
                work.set((normals + tier.indices.len().max(1), lookups));
            });
        }

        let blocks = classify_blocks(tiers);
        let NamedConstraints {
            resolved: resolved_named,
            unknown: unknown_named,
        } = resolve_named_constraints(tiers, &blocks, control)?;

        let is_anchor: Vec<bool> = tiers
            .iter()
            .map(|t| matches!(t.constraint, MeetConstraint::ScaleReference(_)))
            .collect();
        let scale_prior = scale_prior(tiers);
        let scale_norm = reconstruction_scale(scale_prior);
        let domination_limit = BLANK_DOMINATION_FACTOR * (scale_prior / scale_norm);

        debug_assert_eq!(
            total_planes,
            6 + normals.iter().map(Vec::len).sum::<usize>(),
            "the instance count is the number of normals built"
        );

        // A pick is honoured only for a tier that is solved by meets. An unusable one
        // leaves the tier solved as if it had none, and records why.
        let gear = f64::from(gear_teeth_abs);
        let mut picks: Vec<Option<[(usize, usize); 3]>> = vec![None; tiers.len()];
        let mut pick_cause: Vec<Option<&'static str>> = vec![None; tiers.len()];
        for (i, t) in tiers.iter().enumerate() {
            let Some(pick) = &t.pick else {
                continue;
            };
            if is_anchor[i] {
                continue;
            }
            match resolve_pick(i, pick, tiers, &normals, gear) {
                Ok(planes) => picks[i] = Some(planes),
                Err(cause) => pick_cause[i] = Some(cause),
            }
        }
        Ok(Self {
            tiers,
            normals,
            blocks,
            resolved_named,
            unknown_named,
            is_anchor,
            scale_prior,
            scale_norm,
            domination_limit,
            total_planes,
            picks,
            pick_cause,
        })
    }
}

// Lift subnormals before the common normal-range rounding and scale them back.
fn reconstruction_scale(prior: f64) -> f64 {
    const LIFT: f64 = 4_503_599_627_370_496.0;
    if prior < f64::MIN_POSITIVE {
        pow2_scale_norm(prior * LIFT) / LIFT
    } else {
        pow2_scale_norm(prior)
    }
}

struct NamedConstraints {
    resolved: Vec<Vec<usize>>,
    unknown: Vec<Vec<String>>,
}

fn resolve_named_constraints(
    tiers: &[MeetTierInput],
    blocks: &[Block],
    control: &SolveControl<'_>,
) -> Result<NamedConstraints, SolveError> {
    let mut resolved = vec![Vec::new(); tiers.len()];
    let mut unknown = vec![Vec::new(); tiers.len()];
    if !tiers
        .iter()
        .any(|tier| matches!(tier.constraint, MeetConstraint::MeetNamed(_)))
    {
        return Ok(NamedConstraints { resolved, unknown });
    }
    let name_resolver = MeetNameResolver::with_blocks(tiers, blocks, control)?;
    for (i, tier) in tiers.iter().enumerate() {
        let MeetConstraint::MeetNamed(names) = &tier.constraint else {
            continue;
        };
        #[cfg(test)]
        PREPARATION_WORK.with(|work| {
            let (normals, lookups) = work.get();
            work.set((normals, lookups + 1));
        });
        let result = name_resolver.resolve_names_with(names, control)?;
        resolved[i] = result.refs;
        resolved[i].retain(|&index| index != i);
        unknown[i] = result
            .parts
            .into_iter()
            .filter_map(|part| match part.kind {
                NamePartKind::Unknown => Some(part.text),
                NamePartKind::Tier(index) if index == i => Some(part.text),
                _ => None,
            })
            .collect();
    }
    Ok(NamedConstraints { resolved, unknown })
}

fn scale_prior(tiers: &[MeetTierInput]) -> f64 {
    let prior = tiers
        .iter()
        .filter_map(|t| match &t.constraint {
            MeetConstraint::ScaleReference(v) if v.is_finite() => Some(v.abs()),
            _ => None,
        })
        .fold(0.0, f64::max);
    if prior > 0.0 {
        prior
    } else {
        DEFAULT_PLAUSIBLE_SCALE
    }
}

/// Forms the legacy placeholders without enumerating normals or resolving
/// picks from input the checked solve already refused.
pub(in crate::geometry::meet_solver) fn refused_tiers(
    tiers: &[MeetTierInput],
    error: &SolveError,
) -> Vec<SolvedTier> {
    let reason = match error {
        SolveError::TooManyPlanes { planes, max } => format!(
            "design has {planes} planes, above the {max}-plane cap for candidate-vertex enumeration"
        ),
        SolveError::Cancelled => "solve cancelled".to_string(),
        SolveError::NonFiniteInput { .. } | SolveError::InvalidGear { .. } => {
            format!("not solved: {error}")
        }
    };
    tiers
        .iter()
        .map(|t| match &t.constraint {
            MeetConstraint::ScaleReference(v) if v.is_finite() => SolvedTier::given(v.abs()),
            _ => SolvedTier {
                mast: 0.0,
                strategy: SolveStrategy::Failed,
                detail: reason.clone(),
            },
        })
        .collect()
}

#[cfg(test)]
mod pick_bound_tests;
#[cfg(test)]
mod scale_tests;
