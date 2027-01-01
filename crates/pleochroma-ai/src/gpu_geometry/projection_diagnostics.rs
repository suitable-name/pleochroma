//! Classified host projection work. Timings are summed service time, not utilization.
use pleochroma_cut_core::meet_preservation::PreservationViolation;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
pub enum GatePhase {
    Seed,
    LineTrial,
    /// A non-improving line trial certified after its search stalled.
    DeferredTrial,
    ExplicitCertification,
    FallbackCacheCertification,
}

impl GatePhase {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::LineTrial => "line_trial",
            Self::DeferredTrial => "deferred_trial",
            Self::ExplicitCertification => "explicit_certification",
            Self::FallbackCacheCertification => "fallback_cache_certification",
        }
    }
}

/// Completed original CPU gate work by caller phase; cached reads are excluded.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ProjectionGateDiagnostics {
    /// Actual completed calls to the original gate.
    pub cpu_calls: u64,
    /// Calls whose original gate returned a violation.
    pub refused: u64,
    /// Summed wall service time inside those calls.
    pub service_ms: f64,
    /// Certified facts that failed the request's stricter limits, including cache reads.
    pub requested_limit_refusals: u64,
}

/// Short diagnostic text without authored surface-name lists or complete designs.
pub fn diagnostic_reason(error: &PreservationViolation) -> String {
    let text = match error {
        PreservationViolation::AtSurfaces { inner, .. } => inner.to_string(),
        _ => error.to_string(),
    };
    text.split_once(" Affected surfaces:")
        .map_or(text.as_str(), |(reason, _)| reason)
        .chars()
        .take(384)
        .collect()
}

fn refusal(
    kinds: &mut BTreeMap<String, u64>,
    examples: &mut BTreeMap<String, String>,
    error: &PreservationViolation,
) {
    let kind = error.kind();
    *kinds.entry(kind.into()).or_default() += 1;
    if examples.len() < 4 && !examples.contains_key(kind) {
        examples.insert(kind.into(), diagnostic_reason(error));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectionMissReason {
    UnsupportedNetwork,
    InvalidSeed,
    PlaneProvenanceChanged,
    UnusableSeedResidual,
    InvalidLinearization,
    InvalidCorrection,
    StationaryLinearization,
    CorrectionNonconvergence,
    CorrectionIterationLimit,
    ProjectionIterationLimit,
    DeferredBudgetExhausted,
    IntervalRefuted,
    NoFeasibleCandidate,
    NoResidualProgress,
    OriginalGateRejected,
    RequestedLimitsRejected,
    ExecutionFailure,
    Cancelled,
    UnclassifiedGateFailure,
}

impl ProjectionMissReason {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::UnsupportedNetwork => "unsupported_network",
            Self::InvalidSeed => "invalid_seed",
            Self::PlaneProvenanceChanged => "plane_provenance_changed",
            Self::UnusableSeedResidual => "unusable_seed_residual",
            Self::InvalidLinearization => "invalid_linearization",
            Self::InvalidCorrection => "invalid_correction",
            Self::StationaryLinearization => "stationary_linearization",
            Self::CorrectionNonconvergence => "correction_nonconvergence",
            Self::CorrectionIterationLimit => "correction_iteration_limit",
            Self::ProjectionIterationLimit => "projection_iteration_limit",
            Self::DeferredBudgetExhausted => "deferred_budget_exhausted",
            Self::IntervalRefuted => "interval_refuted",
            Self::NoFeasibleCandidate => "no_feasible_candidate",
            Self::NoResidualProgress => "no_residual_progress",
            Self::OriginalGateRejected => "original_gate_rejected",
            Self::RequestedLimitsRejected => "requested_limits_rejected",
            Self::ExecutionFailure => "execution_failure",
            Self::Cancelled => "cancelled",
            Self::UnclassifiedGateFailure => "unclassified_gate_failure",
        }
    }

    pub(crate) const fn cacheable(self) -> bool {
        // This cache is for the whole exact request. Refusals of individual
        // candidates belong to the separate authoritative certificate caches.
        matches!(self, Self::InvalidSeed)
    }
}

/// Only known deterministic preservation failures may enter a negative cache.
/// Unknown future kinds and cancellation retain their original retry semantics.
pub fn cacheable_violation(kind: &str) -> bool {
    matches!(
        kind,
        "invalid_baseline"
            | "relation"
            | "candidate_topology"
            | "stale_candidate"
            | "detached_junction"
            | "lost_facet"
            | "collapsed_edge"
            | "shape_limit"
            | "girdle_gauge"
            | "unrepresentable"
            | "projection_failed"
    )
}

#[derive(Debug, Clone, Copy)]
pub enum FallbackCacheBypass {
    UnencodableProposal,
    UncertifiedRefusal,
    UncertifiedResult,
    RequestLimits,
    Cancelled,
    ServiceFailure,
}

impl FallbackCacheBypass {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::UnencodableProposal => "unencodable_proposal",
            Self::UncertifiedRefusal => "uncertified_refusal",
            Self::UncertifiedResult => "uncertified_result",
            Self::RequestLimits => "request_limits",
            Self::Cancelled => "cancelled",
            Self::ServiceFailure => "service_failure",
        }
    }
}

/// CPU fallback work grouped by the accelerated projection's reason for stopping.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ProjectionFallbackDiagnostics {
    /// Actual calls to the original CPU projection, including currently active calls.
    pub calls: u64,
    /// Completed original CPU projections that returned a candidate.
    pub succeeded: u64,
    /// Completed original CPU projections that returned a preservation violation.
    pub refused: u64,
    /// Completed fallback service time; different workers' intervals can overlap.
    pub service_ms: f64,
    /// Portion of service time in completed calls that returned a candidate.
    pub succeeded_service_ms: f64,
    /// Portion of service time in completed calls that returned a refusal.
    pub refused_service_ms: f64,
    /// Exact request cache hits returning a previously certified CPU result.
    pub cached_successes: u64,
    /// Legacy diagnostic. Uncertified CPU projection refusals are never reused.
    pub cached_refusals: u64,
    /// Eligible request keys looked up while the service was healthy.
    pub cache_lookups: u64,
    /// Lookups that required another CPU projection.
    pub cache_misses: u64,
    /// Completed CPU projections that satisfied the request and independent gate.
    pub cache_eligible_results: u64,
    /// Older entries displaced when admitting an independently certified result.
    pub cache_evictions: u64,
    /// Explicit invalidations when replacing an episode's existing geometry service.
    pub cache_invalidations: u64,
    /// Reasons a request or completed result could not use the fallback cache.
    pub cache_bypasses_by_reason: BTreeMap<String, u64>,
}

#[derive(Clone, Default)]
pub(super) struct ClassifiedCounts {
    pub misses: BTreeMap<String, u64>,
    pub fallbacks: BTreeMap<String, ProjectionFallbackDiagnostics>,
    pub original_gate_rejection_kinds: BTreeMap<String, u64>,
    pub original_gate_rejection_examples: BTreeMap<String, String>,
    pub fallback_rejection_kinds: BTreeMap<String, u64>,
    pub fallback_rejection_examples: BTreeMap<String, String>,
    pub fallback_failure_stages: BTreeMap<String, u64>,
    pub gate_phases: BTreeMap<String, ProjectionGateDiagnostics>,
}

impl ClassifiedCounts {
    pub fn miss(&mut self, reason: ProjectionMissReason) {
        *self.misses.entry(reason.label().into()).or_default() += 1;
    }

    pub fn fallback(&mut self, reason: ProjectionMissReason) -> &mut ProjectionFallbackDiagnostics {
        self.fallbacks.entry(reason.label().into()).or_default()
    }

    pub fn gate(&mut self, phase: GatePhase, ms: f64, error: Option<&PreservationViolation>) {
        let work = self.gate_phases.entry(phase.label().into()).or_default();
        work.cpu_calls += 1;
        work.service_ms += ms;
        if let Some(error) = error {
            work.refused += 1;
            refusal(
                &mut self.original_gate_rejection_kinds,
                &mut self.original_gate_rejection_examples,
                error,
            );
        }
    }

    pub fn requested_limit(&mut self, phase: GatePhase) {
        self.gate_phases
            .entry(phase.label().into())
            .or_default()
            .requested_limit_refusals += 1;
    }

    pub fn fallback_refusal(&mut self, error: &PreservationViolation) {
        refusal(
            &mut self.fallback_rejection_kinds,
            &mut self.fallback_rejection_examples,
            error,
        );
        if let PreservationViolation::ProjectionFailed { stage, .. } = error {
            *self
                .fallback_failure_stages
                .entry(stage.chars().take(128).collect())
                .or_default() += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ClassifiedCounts, ProjectionMissReason};

    #[test]
    fn fallback_outcomes_keep_the_original_miss_reason() {
        let mut counts = ClassifiedCounts::default();
        let reason = ProjectionMissReason::StationaryLinearization;
        counts.miss(reason);
        counts.fallback(reason).calls += 1;
        counts.fallback(reason).refused += 1;
        counts.fallback(reason).service_ms += 12.5;
        counts.miss(reason);
        assert_eq!(counts.misses["stationary_linearization"], 2);
        let work = &counts.fallbacks["stationary_linearization"];
        assert_eq!((work.calls, work.refused, work.cached_refusals), (1, 1, 0));
        assert_eq!(work.service_ms, 12.5);
        assert!(!ProjectionMissReason::ExecutionFailure.cacheable());
        assert!(!super::cacheable_violation("cancelled"));
        assert!(!super::cacheable_violation("future_backend_failure"));
        assert!(super::cacheable_violation("shape_limit"));
    }

    /// `PreservationViolation::kind()` never yields `at_surfaces` (an
    /// `AtSurfaces` annotation reports the kind of the failure it wraps), so
    /// `cacheable_violation` accepts exactly the kinds a producer can emit and not that word.
    #[test]
    fn cacheable_violation_accepts_only_kinds_a_producer_emits() {
        use pleochroma_cut_core::meet_preservation::PreservationViolation;
        let annotated = PreservationViolation::AtSurfaces {
            inner: Box::new(PreservationViolation::DetachedJunction(2)),
            surfaces: vec!["a".into()],
        };
        assert_eq!(annotated.kind(), "detached_junction");
        assert!(super::cacheable_violation(annotated.kind()));
        assert!(!super::cacheable_violation("at_surfaces"));
        for kind in [
            "invalid_baseline",
            "relation",
            "candidate_topology",
            "stale_candidate",
            "detached_junction",
            "lost_facet",
            "collapsed_edge",
            "shape_limit",
            "girdle_gauge",
            "unrepresentable",
            "projection_failed",
        ] {
            assert!(super::cacheable_violation(kind), "{kind}");
        }
        assert!(!super::cacheable_violation("cancelled"));
    }

    #[test]
    fn gate_kinds_phases_and_fallback_failures_are_separate_and_examples_are_bounded() {
        use pleochroma_cut_core::meet_preservation::PreservationViolation;
        let mut counts = ClassifiedCounts::default();
        let annotated = PreservationViolation::AtSurfaces {
            inner: Box::new(PreservationViolation::DetachedJunction(2)),
            surfaces: vec!["authored name deliberately omitted from sample".into()],
        };
        counts.gate(super::GatePhase::LineTrial, 2.5, Some(&annotated));
        counts.gate(super::GatePhase::Seed, 1.0, None);
        counts.requested_limit(super::GatePhase::Seed);
        counts.fallback_refusal(&PreservationViolation::ProjectionFailed {
            stage: "line search".into(),
            reason: "x".repeat(1000),
        });
        assert_eq!(counts.original_gate_rejection_kinds["detached_junction"], 1);
        assert_eq!(counts.gate_phases["line_trial"].cpu_calls, 1);
        assert_eq!(counts.gate_phases["line_trial"].service_ms, 2.5);
        assert_eq!(counts.gate_phases["seed"].requested_limit_refusals, 1);
        assert_eq!(counts.fallback_rejection_kinds["projection_failed"], 1);
        assert_eq!(counts.fallback_failure_stages["line search"], 1);
        assert!(
            !counts.original_gate_rejection_examples["detached_junction"].contains("authored name")
        );
        assert_eq!(
            counts.fallback_rejection_examples["projection_failed"]
                .chars()
                .count(),
            384
        );
        for error in [
            PreservationViolation::ShapeLimit,
            PreservationViolation::Unrepresentable,
            PreservationViolation::StaleCandidate,
            PreservationViolation::Cancelled,
        ] {
            counts.gate(super::GatePhase::ExplicitCertification, 0.0, Some(&error));
        }
        assert_eq!(counts.original_gate_rejection_examples.len(), 4);
    }
}
