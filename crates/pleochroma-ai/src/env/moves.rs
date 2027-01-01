//! Which tiers the policy may move, and how an action becomes a candidate design.
//!
//! [`MoveSpace`] measures the movable set of a closed design (and the hinges anchored tiers
//! turn about); [`apply_action`] applies a per-tier action to a copy of a design, clamped to
//! the step limit and checked for safety. Both environments reach them through
//! [`super::common`].

use super::{
    action::ContinuousTierAction,
    design_features::{DesignFeatures, GlobalDesignFeatures, TierDesignFeatures},
    error::EnvError,
    observe::{PolicyCoordinate, policy_coordinate},
    traits::StepRejection,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{
    Design, OptimizeOptions,
    design::{FacetSide, TierHinge, mast_through, tier_hinges},
    free_tier_indices_with,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optimize::MAX_SAFE_CANDIDATE_ANGLE_DEG as CORE_MAX_SAFE_CANDIDATE_ANGLE_DEG,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[path = "moves_cpu_projection.rs"]
mod cpu_projection;
#[path = "moves_recovery.rs"]
mod recovery;

/// Smallest angle magnitude (degrees) a movable tier may be written at.
///
/// Below one degree a facet is practically horizontal: the meet solver loses the crown/pavilion
/// side and the plane approaches the degenerate table/culet plane.
pub const MIN_SAFE_CANDIDATE_ANGLE_DEG: f64 = 1.0;
/// Largest signed-angle magnitude accepted by cut-core's safe authoring range.
pub const MAX_SAFE_CANDIDATE_ANGLE_DEG: f64 = CORE_MAX_SAFE_CANDIDATE_ANGLE_DEG;

/// A hinge-anchored tier needs a mast above this to be a plane at all.
const MIN_HINGE_MAST: f64 = 1e-9;

/// Whether moving a tier from `old` to `new` degrees is safe: finite, its magnitude within
/// `[MIN_SAFE_CANDIDATE_ANGLE_DEG, MAX_SAFE_CANDIDATE_ANGLE_DEG]`, and on the same side of the
/// girdle (the sign bit decides crown or pavilion in the meet solver).
fn angle_is_safe(old: f64, new: f64) -> bool {
    new.is_finite()
        && (MIN_SAFE_CANDIDATE_ANGLE_DEG..=MAX_SAFE_CANDIDATE_ANGLE_DEG).contains(&new.abs())
        && new.is_sign_negative() == old.is_sign_negative()
}

/// The tiers the policy may move, and the hinges anchored tiers turn about.
#[derive(Debug, Clone)]
pub(super) struct MoveSpace {
    free: Vec<usize>,
    anchors: BTreeMap<usize, TierHinge>,
    baseline: Arc<MeetPreservationBaseline>,
    original: Design,
    original_solved: Arc<[SolvedTier]>,
    policy: PreservationPolicy,
    requested_bounds: BTreeMap<usize, (f64, f64)>,
    max_step_deg: f64,
    vary_anchored: bool,
    only_tiers: Option<BTreeSet<usize>>,
    features: DesignFeatures,
    gpu_geometry: Option<Arc<crate::gpu_geometry::GpuGeometry>>,
    gpu_projection: Option<Arc<crate::gpu_geometry::Projection>>,
    fallback_results: Arc<cpu_projection::FallbackCache>,
}

impl MoveSpace {
    /// Measures the movable set of the (closed) `design`.
    ///
    /// Every imported `.asc` design pins every tier to a `ScaleReference` mast, which only
    /// moves when it is varied as an anchored tier: with `vary_anchored` the tier turns about
    /// its measured hinge (its mast is recomputed so the plane keeps passing through it), the
    /// way the editor's Optimize does.
    #[cfg(test)]
    pub(super) fn measure(design: &Design, vary_anchored: bool) -> Result<Self, EnvError> {
        Self::measure_with(
            design,
            vary_anchored,
            None,
            PreservationPolicy::OPTIMIZE,
            &BTreeMap::new(),
            1.0,
        )
    }

    pub(super) fn measure_with(
        design: &Design,
        vary_anchored: bool,
        only_tiers: Option<&BTreeSet<usize>>,
        policy: PreservationPolicy,
        requested_bounds: &BTreeMap<usize, (f64, f64)>,
        max_step_deg: f64,
    ) -> Result<Self, EnvError> {
        let baseline = Arc::new(
            MeetPreservationBaseline::capture(design)
                .map_err(|error| EnvError::InvalidBaseline(error.to_string()))?,
        );
        let solved = design.solve().map_err(EnvError::Unsolvable)?;
        let hinges = if vary_anchored {
            tier_hinges(design, &solved)
        } else {
            BTreeMap::new()
        };
        let options = OptimizeOptions {
            vary_anchored,
            only_tiers: only_tiers.cloned(),
            anchor_hinges: hinges
                .iter()
                .map(|(&index, hinge)| (index, hinge.point))
                .collect(),
            ..OptimizeOptions::default()
        };
        let free = free_tier_indices_with(design, &options);
        if free.is_empty() {
            return Err(EnvError::NoMovableTiers);
        }
        let anchors: BTreeMap<_, _> = free
            .iter()
            .filter(|&&index| {
                matches!(
                    design.tiers[index].constraint,
                    MeetConstraint::ScaleReference(_)
                )
            })
            .filter_map(|&index| hinges.get(&index).map(|hinge| (index, *hinge)))
            .collect();
        let features = DesignFeatures::capture(design, &solved, &anchors, &baseline, policy)
            .map_err(EnvError::UnsupportedDesign)?;
        let space = Self {
            free,
            anchors,
            baseline,
            original: design.clone(),
            original_solved: solved.into(),
            policy,
            requested_bounds: requested_bounds.clone(),
            max_step_deg,
            vary_anchored,
            only_tiers: only_tiers.cloned(),
            features,
            gpu_geometry: None,
            gpu_projection: None,
            fallback_results: Arc::default(),
        };
        if !space.has_policy_tier(design) {
            return Err(EnvError::NoMovableTiers);
        }
        Ok(space)
    }

    /// The geometric coordinates the preservation projection may consider.
    pub(super) fn geometric_free(&self) -> &[usize] {
        &self.free
    }

    pub(super) fn coordinate(&self, design: &Design, index: usize) -> PolicyCoordinate {
        let angle = design
            .tiers
            .get(index)
            .map_or(f64::NAN, |tier| tier.angle_deg);
        let mut coordinate = policy_coordinate(
            angle,
            self.is_free(index),
            self.requested_bounds.get(&index).copied(),
            self.max_step_deg,
        );
        if coordinate.mobile
            && let Some(anchor) = self.anchors.get(&index)
        {
            let (lo, hi) = coordinate.physical;
            let represented = angle as f32;
            let viable = |next: f64| {
                (lo..=hi).contains(&next)
                    && next != angle
                    && (next - angle).abs() <= self.max_step_deg
                    && hinge_mast(anchor, next).is_some()
            };
            coordinate.mobile = (coordinate.min < represented && viable(angle.next_down()))
                || (coordinate.max > represented && viable(angle.next_up()));
        }
        coordinate
    }

    /// Sufficient proof that both contracts admit identical projection and
    /// teacher coordinates for all steps within the specified travel envelope.
    pub(super) fn legacy_search_equivalent(&self, design: &Design, steps: usize) -> bool {
        if !self.requested_bounds.is_empty() || self.max_step_deg < 1e-10 {
            return false;
        }
        let travel = steps as f64 * (self.max_step_deg + 1e-12);
        !self.free.is_empty()
            && self.free.iter().all(|&index| {
                let angle = design.tiers[index].angle_deg;
                let (lo, hi) = (angle - travel, angle + travel);
                if !(angle_is_safe(angle, lo)
                    && angle_is_safe(angle, hi)
                    && lo.abs() > MIN_SAFE_CANDIDATE_ANGLE_DEG
                    && hi.abs() > MIN_SAFE_CANDIDATE_ANGLE_DEG
                    && lo.abs() < MAX_SAFE_CANDIDATE_ANGLE_DEG
                    && hi.abs() < MAX_SAFE_CANDIDATE_ANGLE_DEG)
                {
                    return false;
                }
                self.anchors.get(&index).is_none_or(|anchor| {
                    // On an interval of less than 90 degrees whose endpoint masts
                    // are positive, the sinusoidal mast takes its minimum at an
                    // endpoint. A margin covers the projection's rounded hinge math.
                    let margin = anchor.point.length() * 1e-12;
                    [lo, hi].iter().all(|&end| {
                        hinge_mast(anchor, end).is_some_and(|mast| mast > MIN_HINGE_MAST + margin)
                    })
                })
            })
    }

    pub(super) fn has_policy_tier(&self, design: &Design) -> bool {
        self.free
            .iter()
            .any(|&index| self.coordinate(design, index).mobile)
    }

    pub(super) fn policy_tiers(&self, design: &Design) -> Vec<usize> {
        self.free
            .iter()
            .copied()
            .filter(|&index| self.coordinate(design, index).mobile)
            .collect()
    }

    /// Attach the owning run's CUDA service and prepare immutable episode geometry.
    pub(super) fn set_gpu_geometry(&mut self, backend: Arc<crate::gpu_geometry::GpuGeometry>) {
        if let Some(previous) = &self.gpu_geometry
            && self.gpu_projection.is_none()
        {
            previous.record_fallback_invalidation(
                crate::gpu_geometry::ProjectionMissReason::UnsupportedNetwork,
            );
        }
        self.fallback_results = Arc::default();
        self.gpu_projection =
            crate::gpu_geometry::Projection::prepare(crate::gpu_geometry::PrepareParams {
                original: &self.original,
                free: &self.free,
                anchors: &self.anchors.keys().copied().collect(),
                vary_anchored: self.vary_anchored,
                only_tiers: self.only_tiers.as_ref(),
                baseline: self.baseline.clone(),
                policy: self.policy,
                backend: backend.clone(),
                original_solved: Some(&self.original_solved),
            });
        self.gpu_geometry = Some(backend);
    }

    pub(super) fn is_free(&self, index: usize) -> bool {
        self.free.binary_search(&index).is_ok()
    }

    pub(super) fn requested_bounds(&self, index: usize) -> (f64, f64) {
        self.requested_bounds
            .get(&index)
            .copied()
            .unwrap_or((-MAX_SAFE_CANDIDATE_ANGLE_DEG, MAX_SAFE_CANDIDATE_ANGLE_DEG))
    }

    pub(super) fn certify(
        &self,
        design: &Design,
    ) -> Result<pleochroma_cut_core::meet_preservation::PreservationFacts, String> {
        if let Some(projection) = &self.gpu_projection {
            // Explicit certification also retains the exact authored solve, so a
            // CPU-fallback result does not lose its certificate before scoring.
            return projection.certify(design);
        }
        let started = std::time::Instant::now();
        let result = self.baseline.validate(design, self.policy);
        if let Some(backend) = &self.gpu_geometry {
            backend.record_cpu_gate(
                started,
                crate::gpu_geometry::GatePhase::ExplicitCertification,
                result.as_ref().err(),
            );
        }
        result.map_err(|error| error.to_string())
    }

    /// The exact solve returned by the immutable original-policy gate for this
    /// complete design state. A different angle, mast or authoring field misses.
    pub(super) fn certified_solve(&self, design: &Design) -> Option<Vec<SolvedTier>> {
        self.gpu_projection
            .as_ref()
            .and_then(|projection| projection.certified_solve(design))
    }

    pub(super) fn baseline(&self) -> Arc<MeetPreservationBaseline> {
        self.baseline.clone()
    }

    pub(super) fn tier_features(
        &self,
        index: usize,
        mast: f64,
        constraint: &MeetConstraint,
    ) -> TierDesignFeatures {
        let mut features = self.features.tiers[index].clone();
        features.current_mast = (mast / self.features.width) as f32;
        features.current_anchor = match constraint {
            MeetConstraint::ScaleReference(value) => (*value / self.features.width) as f32,
            _ => 0.0,
        };
        features
    }

    pub(super) fn global_features(
        &self,
        current_width: Option<f64>,
        original_width: Option<f64>,
    ) -> GlobalDesignFeatures {
        let mut features = self.features.global.clone();
        features.current_width_ratio = match (current_width, original_width) {
            (Some(current), Some(original)) if original > 0.0 => (current / original) as f32,
            _ => 0.0,
        };
        features
    }
}

/// Whether the default unbounded configuration is demonstrably compatible with
/// historical policy and teacher coordinates for this many steps.
#[must_use]
pub fn legacy_default_environment_compatible(
    design: &Design,
    max_steps: usize,
    max_step_deg: f64,
    policy: PreservationPolicy,
) -> bool {
    MoveSpace::measure_with(design, true, None, policy, &BTreeMap::new(), max_step_deg)
        .is_ok_and(|space| space.legacy_search_equivalent(design, max_steps))
}

/// Applies `action` to a copy of `design`.
///
/// The action is per tier (see [`ContinuousTierAction`]); only the movable tiers read their
/// entry, clamped to `+-max_step_deg`. Anchored tiers get the mast through their hinge, and
/// tiers that follow a relation are brought to the angle their relation gives. The proposal is
/// then projected onto the states that preserve the episode's original meets ([`project`]);
/// a proposal the projection cannot certify is [`StepRejection::PreservationViolation`].
pub(super) fn apply_action(
    space: &MoveSpace,
    design: &Design,
    action: &ContinuousTierAction,
    max_step_deg: f64,
) -> Result<Design, StepRejection> {
    let candidate = propose(space, design, action, max_step_deg, MoveContract::Current)?;
    if candidate == *design {
        return Ok(candidate);
    }
    project(
        space,
        design,
        &candidate,
        max_step_deg,
        MoveContract::Current,
    )
    .map_err(|_| StepRejection::PreservationViolation)
}

/// Why the meet-preserving projection of a proposal yielded no candidate.
#[derive(Debug)]
pub(super) enum ProjectionRefusal {
    /// The run's CUDA execution service failed; the owning runner reports this
    /// through its execution check before publishing a step or training update.
    GpuFailure(String),
    /// The gate refused every state the projection reached (the cut-core violation, kept for
    /// diagnosis: `apply_action` reports it only as a `PreservationViolation`).
    Gate(pleochroma_cut_core::meet_preservation::PreservationViolation),
    /// The accelerated meet-preservation projection search missed with a specific reason.
    AcceleratedMiss(crate::gpu_geometry::ProjectionMissReason),
    /// The projected state left the configured per-tier angle bounds.
    OutsideRequestedBounds,
    /// The projected state moved a free tier by more than the step limit.
    ExceedsStep,
    /// The projected design would leave the episode without any policy coordinate.
    NoMovableTiers,
}

impl std::fmt::Display for ProjectionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GpuFailure(reason) => write!(f, "CUDA geometry execution failed: {reason}"),
            Self::Gate(violation) => {
                write!(
                    f,
                    "meet-preserving gate ({}): {violation}",
                    violation.kind()
                )
            }
            Self::AcceleratedMiss(reason) => write!(
                f,
                "the accelerated meet-preservation search ended without a certified candidate ({}): {reason:?}",
                reason.label()
            ),
            Self::OutsideRequestedBounds => {
                f.write_str("the projected state leaves the configured angle bounds")
            }
            Self::ExceedsStep => {
                f.write_str("the projected state moves a free tier by more than the step limit")
            }
            Self::NoMovableTiers => {
                f.write_str("the projected state leaves no movable policy tier")
            }
        }
    }
}

/// Why `apply_action` refuses `action` at the projection stage, as text: the cut-core violation
/// or the post-check that failed. `None` when the projection is not what refuses it (the action
/// is accepted, is a no-op, or is refused before the projection).
#[cfg(test)]
pub(super) fn preservation_refusal(
    space: &MoveSpace,
    design: &Design,
    action: &ContinuousTierAction,
    max_step_deg: f64,
) -> Option<String> {
    let candidate = propose(space, design, action, max_step_deg, MoveContract::Current).ok()?;
    if candidate == *design {
        return None;
    }
    project(
        space,
        design,
        &candidate,
        max_step_deg,
        MoveContract::Current,
    )
    .err()
    .map(|refusal| refusal.to_string())
}

/// Historical witnesses use the original geometric coordinates and projection envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MoveContract {
    Historical,
    Current,
}

/// The proposal of `action` on `design` before the meet-preserving projection: the movable
/// tiers at their clamped new angles, with masts through their hinges and relations settled.
/// A zero action proposes `design` itself.
pub(super) fn propose(
    space: &MoveSpace,
    design: &Design,
    action: &ContinuousTierAction,
    max_step_deg: f64,
    contract: MoveContract,
) -> Result<Design, StepRejection> {
    if action.deltas_deg.len() != design.tiers.len() {
        return Err(StepRejection::WrongActionLength {
            expected: design.tiers.len(),
            got: action.deltas_deg.len(),
        });
    }
    if action.deltas_deg.iter().all(|delta| *delta == 0.0) {
        return Ok(design.clone());
    }
    let mut candidate = design.clone();
    for &index in &space.free {
        let coordinate = space.coordinate(design, index);
        if contract == MoveContract::Current && !coordinate.mobile {
            continue;
        }
        let delta = action.deltas_deg[index];
        if !delta.is_finite() {
            return Err(StepRejection::NonFiniteDelta);
        }
        let old = candidate.tiers[index].angle_deg;
        let (mut low, mut high) = space
            .requested_bounds
            .get(&index)
            .copied()
            .unwrap_or((-MAX_SAFE_CANDIDATE_ANGLE_DEG, MAX_SAFE_CANDIDATE_ANGLE_DEG));
        if low > high {
            std::mem::swap(&mut low, &mut high);
        }
        if delta == 0.0 {
            low = old;
            high = old;
        }
        let requested = (old + delta.clamp(-max_step_deg, max_step_deg)).clamp(low, high);
        let new = requested;
        if new.to_bits() == old.to_bits() {
            continue;
        }
        if !angle_is_safe(old, new)
            || (contract == MoveContract::Current
                && !(coordinate.physical.0..=coordinate.physical.1).contains(&new))
        {
            return Err(StepRejection::UnsafeAngle);
        }
        candidate.tiers[index].angle_deg = new;
        if let Some(anchor) = space.anchors.get(&index) {
            let mast = hinge_mast(anchor, new).ok_or(StepRejection::NoUsableMast)?;
            candidate.tiers[index].constraint = MeetConstraint::ScaleReference(mast);
        }
    }
    settle_relations(&mut candidate)?;
    Ok(candidate)
}

fn hinge_mast(anchor: &TierHinge, angle: f64) -> Option<f64> {
    let mast = mast_through(
        angle,
        anchor.azimuth_rad,
        FacetSide::of_angle_deg(angle),
        anchor.point,
    );
    (mast.is_finite() && mast > MIN_HINGE_MAST).then_some(mast)
}

fn step_bounds(angle: f64, limit: f64) -> std::ops::RangeInclusive<f64> {
    (angle - limit)..=(angle + limit)
}

/// Projects the proposal `candidate` (built from `design` by [`propose`]) onto the states that
/// preserve the meets of the episode's original design, with every free tier held within
/// `max_step_deg` of `design` and inside its configured bounds.
pub(super) fn project(
    space: &MoveSpace,
    design: &Design,
    candidate: &Design,
    max_step_deg: f64,
    contract: MoveContract,
) -> Result<Design, ProjectionRefusal> {
    let angle_bounds: BTreeMap<usize, (f64, f64)> = space
        .free
        .iter()
        .map(|&i| {
            let old = design.tiers[i].angle_deg;
            let step = step_bounds(old, max_step_deg);
            let requested = if contract == MoveContract::Historical {
                space.requested_bounds(i)
            } else {
                let coordinate = space.coordinate(design, i);
                if !coordinate.mobile {
                    return (i, (old, old));
                }
                coordinate.physical
            };
            let lo = step.start().max(requested.0);
            let hi = step.end().min(requested.1);
            (i, if lo <= hi { (lo, hi) } else { (old, old) })
        })
        .collect();
    let accelerated = space.gpu_projection.as_ref().map_or(
        Err(crate::gpu_geometry::ProjectionMissReason::UnsupportedNetwork),
        |projection| projection.project_classified(candidate, &angle_bounds),
    );
    let request = ProjectionRequest {
        parent: design,
        angle_bounds,
        max_step_deg,
        contract,
    };
    match accelerated {
        Ok(projected) => {
            request.check(space, &projected)?;
            Ok(projected)
        }
        Err(crate::gpu_geometry::ProjectionMissReason::UnsupportedNetwork) => {
            cpu_projection::project_cpu(space, candidate, &request)
        }
        Err(reason) => {
            if let Some(backend) = &space.gpu_geometry {
                backend
                    .check_work()
                    .map_err(ProjectionRefusal::GpuFailure)?;
            }
            if reason == crate::gpu_geometry::ProjectionMissReason::ExecutionFailure {
                return Err(ProjectionRefusal::GpuFailure(
                    "GPU geometry projection execution failure".into(),
                ));
            }
            Err(ProjectionRefusal::AcceleratedMiss(reason))
        }
    }
}

struct ProjectionRequest<'a> {
    parent: &'a Design,
    angle_bounds: BTreeMap<usize, (f64, f64)>,
    max_step_deg: f64,
    contract: MoveContract,
}

impl ProjectionRequest<'_> {
    fn check(&self, space: &MoveSpace, projected: &Design) -> Result<(), ProjectionRefusal> {
        let violates_requested = space.requested_bounds.iter().any(|(&i, &(lo, hi))| {
            projected
                .tiers
                .get(i)
                .is_none_or(|tier| !(lo..=hi).contains(&tier.angle_deg))
        });
        if violates_requested {
            return Err(ProjectionRefusal::OutsideRequestedBounds);
        }
        let exceeds_step = space.free.iter().any(|&i| {
            let old = self.parent.tiers[i].angle_deg;
            !step_bounds(old, self.max_step_deg).contains(&projected.tiers[i].angle_deg)
        });
        if exceeds_step {
            return Err(ProjectionRefusal::ExceedsStep);
        }
        if self.contract == MoveContract::Current {
            if self
                .angle_bounds
                .iter()
                .any(|(&i, &(lo, hi))| !(lo..=hi).contains(&projected.tiers[i].angle_deg))
            {
                return Err(ProjectionRefusal::OutsideRequestedBounds);
            }
            if !space.has_policy_tier(projected) {
                return Err(ProjectionRefusal::NoMovableTiers);
            }
        }
        Ok(())
    }
}

/// Moves every tier that follows a relation to the angle its relation gives now.
fn settle_relations(design: &mut Design) -> Result<(), StepRejection> {
    let updates = design
        .evaluate_relations()
        .map_err(|_| StepRejection::RelationsUnsolvable)?;
    for (position, angle) in updates {
        let Some(tier) = design.tiers.get_mut(position) else {
            return Err(StepRejection::RelationsUnsolvable);
        };
        if tier.angle_deg.to_bits() == angle.to_bits() {
            continue;
        }
        if !angle_is_safe(tier.angle_deg, angle) {
            return Err(StepRejection::RelationsUnsolvable);
        }
        tier.angle_deg = angle;
    }
    Ok(())
}

#[cfg(all(test, not(feature = "cuda")))]
#[path = "moves_cpu_projection_tests.rs"]
mod cpu_projection_tests;
#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
