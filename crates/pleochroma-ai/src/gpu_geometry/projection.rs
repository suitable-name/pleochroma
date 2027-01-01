//! Adapted from cut-core optimize/constrained.rs. Structural preparation is once
//! per episode; finite differences and line-search residuals are batched on CUDA.
use super::{
    GatePhase, GpuGeometry, ProjectionMissReason, RequestCache,
    certificate::{Certificates, requested_shape_holds},
    network::{Network, Probe, scratch_per_probe},
    projection_step,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{
    Design,
    meet_preservation::{MeetPreservationBaseline, PreservationFacts, PreservationPolicy},
};
#[cfg(feature = "cuda")]
use std::sync::{OnceLock, atomic::AtomicBool};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering},
};

#[path = "projection_batches.rs"]
mod batches;
#[cfg(all(test, not(feature = "cuda")))]
#[path = "projection_cache_tests.rs"]
mod cache_tests;
#[cfg(all(test, feature = "cuda"))]
#[path = "projection_control.rs"]
mod control;
#[cfg(feature = "cuda")]
#[path = "projection_proof.rs"]
mod proof;
#[path = "projection_search.rs"]
mod search;

pub struct Projection {
    backend: Arc<GpuGeometry>,
    network: Network,
    turn: Option<TurnBaseline>,
    original: Design,
    free: Vec<usize>,
    masts: Vec<usize>,
    baseline: Arc<MeetPreservationBaseline>,
    policy: PreservationPolicy,
    certificates: Certificates,
    misses: RequestCache<ProjectionMissReason>,
    #[cfg(feature = "cuda")]
    device: OnceLock<Result<super::cuda::DeviceNetwork, String>>,
    // Rejection proofs use a CPU-captured baseline: production's clustering
    // and slack are discrete, and GPU capture parity cannot be inferred from
    // numerical closeness near its identify threshold.
    #[cfg(feature = "cuda")]
    proof_network: Option<Network>,
    #[cfg(feature = "cuda")]
    proof_device: OnceLock<Result<super::cuda::DeviceNetwork, String>>,
    #[cfg(feature = "cuda")]
    arrangement_refutations: super::certificate::ArrangementRefutations,
    /// In-budget arrangement proofs run for this episode, and how many refuted.
    #[cfg(feature = "cuda")]
    proof_runs: std::sync::atomic::AtomicU64,
    #[cfg(feature = "cuda")]
    proof_refuted: std::sync::atomic::AtomicU64,
    #[cfg(feature = "cuda")]
    parity: OnceLock<bool>,
    #[cfg(feature = "cuda")]
    failed: AtomicBool,
    #[cfg(all(test, feature = "cuda"))]
    pub(super) control: control::Verification,
}

/// CPU-captured travel allowances stay independent of the residual network.
#[derive(Clone)]
struct TurnBaseline {
    scale: f64,
    width: f64,
    half_length: f64,
    reaches: Vec<Option<f64>>,
}

impl TurnBaseline {
    fn capture(network: &Network, width: f64) -> Self {
        Self {
            scale: network.scale,
            width,
            half_length: network.half_length,
            reaches: network.reaches.clone(),
        }
    }

    fn travel(&self, original: &Design, candidate: &Design) -> f64 {
        pleochroma_cut_core::meet_preservation::tangent_changes(original, candidate)
            .into_iter()
            .enumerate()
            .filter(|&(_, change)| change > 0.0)
            .map(|(index, change)| {
                self.reaches
                    .get(index)
                    .copied()
                    .flatten()
                    .unwrap_or(self.half_length)
                    * change
            })
            .fold(0.0, f64::max)
    }
}

#[derive(Clone, Copy)]
struct TrustRegion<'a> {
    bounds: &'a BTreeMap<usize, (f64, f64)>,
    legal: &'a [(f64, f64)],
}

impl std::fmt::Debug for Projection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Projection")
            .field("junctions", &self.network.junctions.len())
            .field("variables", &(self.free.len() + self.masts.len()))
            .finish_non_exhaustive()
    }
}

/// Inputs for one immutable episode projection; prepared once per episode.
pub struct PrepareParams<'a> {
    pub original: &'a Design,
    pub free: &'a [usize],
    pub anchors: &'a BTreeSet<usize>,
    pub vary_anchored: bool,
    pub only_tiers: Option<&'a BTreeSet<usize>>,
    pub baseline: Arc<MeetPreservationBaseline>,
    pub policy: PreservationPolicy,
    pub backend: Arc<GpuGeometry>,
    pub original_solved: Option<&'a [SolvedTier]>,
}

fn mast_indices(
    original: &Design,
    anchors: &BTreeSet<usize>,
    vary_anchored: bool,
    only_tiers: Option<&BTreeSet<usize>>,
) -> Vec<usize> {
    (0..original.tiers.len())
        .filter(|&i| {
            vary_anchored
                && original.tier_target(i).is_none()
                && matches!(
                    original.tiers[i].constraint,
                    MeetConstraint::ScaleReference(_)
                )
                && (anchors.contains(&i) || original.tiers[i].angle_deg.abs() < 1e-8)
                && only_tiers.is_none_or(|set| set.contains(&i))
                && original.tiers[i].angle_deg.abs() < 89.999
        })
        .collect()
}

impl Projection {
    pub(crate) fn prepare(params: PrepareParams<'_>) -> Option<Arc<Self>> {
        let PrepareParams {
            original,
            free,
            anchors,
            vary_anchored,
            only_tiers,
            baseline,
            policy,
            backend,
            original_solved,
        } = params;
        if backend.check_work().is_err() {
            return None;
        }
        if !original.concave_tiers.is_empty() {
            backend.unsupported("concave authored tiers require the original geometry projection");
            return None;
        }
        let solid = backend.solid.as_deref();
        let prepared = match original_solved.map_or_else(
            || Network::capture_with_solid(original, solid),
            |solved| Network::capture_prepared(original, solid, solved),
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                if error != crate::gpu_solid::ENUMERATION_CANCELLED {
                    backend.fail(format!("CUDA preservation network capture failed: {error}"));
                }
                return None;
            }
        };
        let Some(network) = prepared else {
            backend.unsupported(
                "canonical network preparation failed for the original authored solve",
            );
            return None;
        };
        // A residual network captured with GPU clustering is unsuitable for
        // measuring the seed or repair's turn. Reuse an existing CPU capture
        // when possible, and use that same CPU capture for interval proof parity.
        #[cfg(feature = "cuda")]
        let cpu_network = if solid.is_some() {
            Network::capture_with_solid(original, None).ok().flatten()
        } else {
            Some(network.clone())
        };
        #[cfg(feature = "cuda")]
        let turn = cpu_network
            .as_ref()
            .map(|cpu| TurnBaseline::capture(cpu, baseline.width()));
        #[cfg(not(feature = "cuda"))]
        let turn = Some(TurnBaseline::capture(&network, baseline.width()));
        if policy.bounds_follow_turn && turn.is_none() {
            backend.unsupported("authoritative turn metadata could not be captured");
            return None;
        }
        if scratch_per_probe(&network) > 4 * 1024 * 1024 {
            backend.unsupported("one geometry probe exceeds the 32 MiB CUDA scratch budget");
            return None;
        }
        let masts = mast_indices(original, anchors, vary_anchored, only_tiers);
        backend.counters.prepared.fetch_add(1, Ordering::Relaxed);
        Some(Arc::new(Self {
            backend,
            network,
            turn,
            original: original.clone(),
            free: free.to_vec(),
            masts,
            baseline,
            policy,
            certificates: Certificates::default(),
            misses: RequestCache::default(),
            #[cfg(feature = "cuda")]
            device: OnceLock::new(),
            #[cfg(feature = "cuda")]
            proof_network: cpu_network,
            #[cfg(feature = "cuda")]
            proof_device: OnceLock::new(),
            #[cfg(feature = "cuda")]
            arrangement_refutations: super::certificate::ArrangementRefutations::default(),
            #[cfg(feature = "cuda")]
            proof_runs: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "cuda")]
            proof_refuted: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "cuda")]
            parity: OnceLock::new(),
            #[cfg(feature = "cuda")]
            failed: AtomicBool::new(false),
            #[cfg(all(test, feature = "cuda"))]
            control: control::Verification::default(),
        }))
    }

    fn materialize(
        &self,
        base: &Design,
        values: &[f64],
        bounds: &BTreeMap<usize, (f64, f64)>,
    ) -> Option<Design> {
        if values.len() != self.free.len() + self.masts.len() {
            return None;
        }
        let mut candidate = base.clone();
        for (&i, &angle) in self.free.iter().zip(values) {
            let old = self.original.tiers[i].angle_deg;
            if !angle.is_finite()
                || angle == 0.0
                || angle.abs() > pleochroma_cut_core::optimize::MAX_SAFE_CANDIDATE_ANGLE_DEG
                || old.is_sign_negative() != angle.is_sign_negative()
                || bounds.get(&i).is_some_and(|&(lo, hi)| {
                    !lo.is_finite() || !hi.is_finite() || lo > hi || angle < lo || angle > hi
                })
            {
                return None;
            }
            candidate.tiers[i].angle_deg = angle;
        }
        for (&i, &mast) in self.masts.iter().zip(&values[self.free.len()..]) {
            if !mast.is_finite() || mast <= 1e-9 {
                return None;
            }
            if let MeetConstraint::ScaleReference(current) = candidate.tiers[i].constraint
                && (current / self.network.scale).to_bits() == mast.to_bits()
            {
                continue;
            }
            candidate.tiers[i].constraint =
                MeetConstraint::ScaleReference(mast * self.network.scale);
        }
        for (i, angle) in candidate.evaluate_relations().ok()? {
            let tier = candidate.tiers.get_mut(i)?;
            if tier.angle_deg.to_bits() == angle.to_bits() {
                continue;
            }
            if !angle.is_finite()
                || angle == 0.0
                || angle.abs() > pleochroma_cut_core::optimize::MAX_SAFE_CANDIDATE_ANGLE_DEG
                || tier.angle_deg.is_sign_negative() != angle.is_sign_negative()
            {
                return None;
            }
            tier.angle_deg = angle;
        }
        Some(candidate)
    }

    fn effective_policy(&self, candidate: &Design, requested_travel: f64) -> PreservationPolicy {
        // Match core assess(Some(requested_turn)): a repair's own turn cannot buy
        // more travel than the seed requested. Freeze that exact allowance before
        // using the public gate so its default own-turn allowance cannot widen it.
        let mut policy = self.policy;
        if policy.bounds_follow_turn {
            let turn = self
                .turn
                .as_ref()
                .expect("turn policy requires CPU capture");
            let travel = requested_travel.min(turn.travel(&self.original, candidate));
            policy = policy.for_turn(travel / turn.width, travel / turn.scale);
            policy.bounds_follow_turn = false;
        }
        policy
    }

    fn original_facts(
        &self,
        candidate: &Design,
    ) -> Result<PreservationFacts, (ProjectionMissReason, String)> {
        self.original_facts_at(candidate, GatePhase::ExplicitCertification)
    }

    fn original_facts_at(
        &self,
        candidate: &Design,
        phase: GatePhase,
    ) -> Result<PreservationFacts, (ProjectionMissReason, String)> {
        self.backend
            .check_work()
            .map_err(|error| (ProjectionMissReason::ExecutionFailure, error))?;
        // One authoritative original-policy gate supplies both the certificate and
        // the exact authored solve consumed by subsequent optical evaluation.
        if let Some(facts) = self.certified_facts(candidate) {
            return Ok(facts);
        }
        if let Some(error) = self.certificates.rejection(candidate) {
            self.backend
                .counters
                .negative_hits
                .fetch_add(1, Ordering::Relaxed);
            return Err((ProjectionMissReason::OriginalGateRejected, error));
        }
        #[cfg(feature = "cuda")]
        if self.arrangement_enabled() {
            self.check_arrangement(candidate)?;
        }
        let started = std::time::Instant::now();
        let result = self
            .baseline
            .validate_and_solve_with(candidate, self.policy, None);
        self.backend
            .record_cpu_gate(started, phase, result.as_ref().err());
        match result {
            Ok((facts, solved)) => {
                self.certificates.insert(candidate, facts, solved);
                Ok(facts)
            }
            Err(error) => {
                let kind = error.kind();
                let reason = if super::cacheable_violation(kind) {
                    self.certificates
                        .insert_rejection(candidate, error.to_string());
                    ProjectionMissReason::OriginalGateRejected
                } else if kind == "cancelled" {
                    ProjectionMissReason::Cancelled
                } else {
                    ProjectionMissReason::UnclassifiedGateFailure
                };
                Err((reason, error.to_string()))
            }
        }
    }

    #[cfg(test)]
    fn valid(&self, candidate: &Design, requested_travel: f64) -> Result<(), ProjectionMissReason> {
        self.valid_at(
            candidate,
            requested_travel,
            GatePhase::ExplicitCertification,
        )
    }

    fn valid_at(
        &self,
        candidate: &Design,
        requested_travel: f64,
        phase: GatePhase,
    ) -> Result<(), ProjectionMissReason> {
        let result = self
            .original_facts_at(candidate, phase)
            .map_err(|(reason, _)| reason)
            .and_then(|facts| {
                if requested_shape_holds(
                    self.baseline.shape(),
                    facts,
                    self.effective_policy(candidate, requested_travel),
                ) {
                    Ok(())
                } else {
                    self.backend.record_requested_limit(phase);
                    Err(ProjectionMissReason::RequestedLimitsRejected)
                }
            });
        if result.is_err() {
            self.backend
                .counters
                .refusals
                .fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    pub(crate) fn certify(&self, candidate: &Design) -> Result<PreservationFacts, String> {
        self.original_facts(candidate).map_err(|(_, error)| error)
    }

    pub(crate) fn certified_facts(&self, design: &Design) -> Option<PreservationFacts> {
        let result = self.certificates.facts(design);
        if result.is_some() {
            self.backend
                .counters
                .cache_hits
                .fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    pub(crate) fn certified_solve(&self, design: &Design) -> Option<Vec<SolvedTier>> {
        let result = self.certificates.solved(design);
        if result.is_some() {
            self.backend
                .counters
                .cache_hits
                .fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    /// Return only a fully certified state, or refuse this accelerated correction.
    #[cfg(test)]
    pub(crate) fn project(
        &self,
        proposal: &Design,
        bounds: &BTreeMap<usize, (f64, f64)>,
    ) -> Option<Design> {
        self.project_classified(proposal, bounds).ok()
    }

    pub(crate) fn project_classified(
        &self,
        proposal: &Design,
        bounds: &BTreeMap<usize, (f64, f64)>,
    ) -> Result<Design, ProjectionMissReason> {
        let started = std::time::Instant::now();
        self.backend
            .counters
            .projections
            .fetch_add(1, Ordering::Relaxed);
        let result = if self.backend.check_work().is_err() {
            Err(ProjectionMissReason::ExecutionFailure)
        } else if let Some(reason) = self.misses.get(proposal, bounds) {
            self.backend
                .counters
                .projection_miss_hits
                .fetch_add(1, Ordering::Relaxed);
            Err(reason)
        } else {
            let result = self.project_inner(proposal, bounds);
            if self.backend.check_work().is_err() {
                Err(ProjectionMissReason::ExecutionFailure)
            } else {
                if let Err(reason) = result.as_ref()
                    && reason.cacheable()
                {
                    self.misses.insert(proposal, bounds, *reason);
                }
                result
            }
        };
        super::elapsed(&self.backend.counters.projection_ns, started);
        if let Err(reason) = &result {
            self.backend.record_miss(*reason);
        }
        result
    }

    fn project_inner(
        &self,
        proposal: &Design,
        bounds: &BTreeMap<usize, (f64, f64)>,
    ) -> Result<Design, ProjectionMissReason> {
        self.backend
            .check_work()
            .map_err(|_| ProjectionMissReason::ExecutionFailure)?;
        if proposal.tiers.len() != self.original.tiers.len() {
            return Err(ProjectionMissReason::InvalidSeed);
        }
        let mut seed = proposal.clone();
        for (i, tier) in seed.tiers.iter_mut().enumerate() {
            let original = &self.original.tiers[i];
            if !self.free.contains(&i)
                && !seed.tier_relations.contains_key(
                    &self
                        .original
                        .tier_id_at(i)
                        .unwrap_or(pleochroma_cut_core::TierId(i as u64)),
                )
            {
                tier.angle_deg = original.angle_deg;
            }
            if !self.masts.contains(&i) {
                tier.constraint = original.constraint.clone();
            }
        }
        let mut origin: Vec<_> = self.free.iter().map(|&i| seed.tiers[i].angle_deg).collect();
        for &i in &self.masts {
            let MeetConstraint::ScaleReference(mast) = seed.tiers[i].constraint else {
                return Err(ProjectionMissReason::InvalidSeed);
            };
            origin.push(mast / self.network.scale);
        }
        let seed = self
            .materialize(&seed, &origin, bounds)
            .ok_or(ProjectionMissReason::InvalidSeed)?;
        let requested_travel = self
            .turn
            .as_ref()
            .map_or(0.0, |turn| turn.travel(&self.original, &seed));
        let cached_rejection = if self.certificates.facts(&seed).is_some() {
            match self.valid_at(&seed, requested_travel, GatePhase::Seed) {
                Ok(()) => return Ok(seed),
                Err(reason @ ProjectionMissReason::RequestedLimitsRejected) => Some(reason),
                Err(reason) => return Err(reason),
            }
        } else {
            None
        };
        let mut first_batch = self.batch(std::slice::from_ref(&seed), Some(requested_travel))?;
        let first = first_batch
            .pop()
            .ok_or(ProjectionMissReason::UnusableSeedResidual)?;
        let rejection = if cached_rejection.is_some() {
            cached_rejection
        } else {
            match self.gate_probe(&seed, requested_travel, &first, GatePhase::Seed)? {
                GateProbe::Accepted => return Ok(seed),
                GateProbe::Rejected(reason) => Some(reason),
                GateProbe::Impossible => Some(ProjectionMissReason::IntervalRefuted),
            }
        };
        if first.rows.is_none() {
            return Err(
                if Network::surfaces_for_probe(&seed)
                    .is_some_and(|planes| planes.len() != self.network.surfaces)
                {
                    ProjectionMissReason::PlaneProvenanceChanged
                } else {
                    ProjectionMissReason::UnusableSeedResidual
                },
            );
        }
        self.correct(&seed, &origin, first, rejection, requested_travel, bounds)
    }

    fn gate_probe(
        &self,
        candidate: &Design,
        requested_travel: f64,
        probe: &Probe,
        phase: GatePhase,
    ) -> Result<GateProbe, ProjectionMissReason> {
        let result = self.gate_probe_result(candidate, requested_travel, probe, phase);
        #[cfg(all(test, feature = "cuda"))]
        self.control
            .record(candidate, requested_travel, phase, result);
        result
    }

    fn gate_probe_result(
        &self,
        candidate: &Design,
        requested_travel: f64,
        probe: &Probe,
        phase: GatePhase,
    ) -> Result<GateProbe, ProjectionMissReason> {
        if !probe.possible {
            self.backend
                .counters
                .prefilter
                .fetch_add(1, Ordering::Relaxed);
            return Ok(GateProbe::Impossible);
        }
        match self.valid_at(candidate, requested_travel, phase) {
            Ok(()) => Ok(GateProbe::Accepted),
            Err(
                reason @ (ProjectionMissReason::OriginalGateRejected
                | ProjectionMissReason::RequestedLimitsRejected),
            ) => Ok(GateProbe::Rejected(reason)),
            Err(reason) => Err(reason),
        }
    }
}

#[derive(Clone, Copy)]
enum GateProbe {
    Accepted,
    Rejected(ProjectionMissReason),
    Impossible,
}
