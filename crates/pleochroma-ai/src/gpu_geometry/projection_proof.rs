//! Optional arrangement certificate in front of the authoritative CPU gate.
use super::{Design, Projection, ProjectionMissReason};
use std::sync::atomic::Ordering;

#[cfg(feature = "cuda")]
const ARRANGEMENT_REFUSAL: &str =
    "An original junction has no possible candidate arrangement point.";

/// Completed arrangement proofs an episode runs before judging whether they pay off.
#[cfg(feature = "cuda")]
const PROOF_TRIAL_RUNS: u64 = 64;

/// Proofs keep running only while at least one in this many refutes. A refutation
/// saves a ~50 ms CPU gate; a witnessed proof only adds its round trip.
#[cfg(feature = "cuda")]
const PROOF_MIN_REFUTATION_RATIO: u64 = 32;

impl Projection {
    pub(super) fn arrangement_enabled(&self) -> bool {
        #[cfg(test)]
        if self.control.unscreened() {
            return false;
        }
        true
    }

    pub(super) fn check_arrangement(
        &self,
        candidate: &Design,
    ) -> Result<(), (ProjectionMissReason, String)> {
        let started = std::time::Instant::now();
        // A completed refutation depends on exact ordered production planes,
        // not the authored f64 state that may sit on the same f32 plateau.
        let over_budget = self
            .proof_network
            .as_ref()
            .is_some_and(|network| network.arrangement_triples_within_budget().is_none());
        // An episode whose proofs keep witnessing stops proving: each proof is a
        // synchronous CUDA round trip in front of a CPU gate that then runs anyway.
        // Its completed refutations stay in the cache below only while proving.
        let unproductive = !over_budget && self.proofs_unproductive();
        if unproductive {
            self.backend
                .counters
                .arrangement_unproductive
                .fetch_add(1, Ordering::Relaxed);
        }
        // This immutable network cannot have completed proof-cache entries
        // when over budget; skip the extra authored solve/plane packing too.
        let planes = self
            .proof_network
            .as_ref()
            .filter(|_| !over_budget && !unproductive)
            .and_then(|_| super::super::network::production_surfaces(candidate));
        if let Some(planes) = &planes
            && self.arrangement_refutations.contains(planes)
        {
            self.certificates
                .insert_rejection(candidate, ARRANGEMENT_REFUSAL.into());
            self.backend
                .counters
                .negative_hits
                .fetch_add(1, Ordering::Relaxed);
            super::super::elapsed(&self.backend.counters.arrangement_ns, started);
            return Err((
                ProjectionMissReason::OriginalGateRejected,
                ARRANGEMENT_REFUSAL.into(),
            ));
        }
        self.backend
            .counters
            .arrangement_probes
            .fetch_add(1, Ordering::Relaxed);
        let mut work = super::super::cuda::ArrangementWork::default();
        let proof = self.run_arrangement(over_budget || unproductive, planes.as_deref(), &mut work);
        self.record_arrangement_work(started, work, proof.is_ok());
        match proof {
            Ok(super::super::cuda::ArrangementOutcome::Refuted) => {
                self.backend
                    .check_work()
                    .map_err(|error| (ProjectionMissReason::ExecutionFailure, error))?;
                self.proof_refuted.fetch_add(1, Ordering::Relaxed);
                if let Some(planes) = &planes {
                    self.arrangement_refutations.insert_refuted(planes);
                }
                self.certificates
                    .insert_rejection(candidate, ARRANGEMENT_REFUSAL.into());
                self.backend
                    .counters
                    .arrangement_refusals
                    .fetch_add(1, Ordering::Relaxed);
                return Err((
                    ProjectionMissReason::OriginalGateRejected,
                    ARRANGEMENT_REFUSAL.into(),
                ));
            }
            Ok(super::super::cuda::ArrangementOutcome::Uncertain) => {
                self.backend
                    .counters
                    .arrangement_uncertain
                    .fetch_add(1, Ordering::Relaxed);
            }
            Ok(super::super::cuda::ArrangementOutcome::Capacity) => {
                if !unproductive {
                    self.backend
                        .counters
                        .arrangement_capacity_bypasses
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
            Ok(super::super::cuda::ArrangementOutcome::Witnessed) => {
                self.backend
                    .counters
                    .arrangement_witnessed
                    .fetch_add(1, Ordering::Relaxed);
            }
            Err(error) => {
                self.backend.fail(error.clone());
                return Err((ProjectionMissReason::ExecutionFailure, error));
            }
        }
        Ok(())
    }

    fn record_arrangement_work(
        &self,
        started: std::time::Instant,
        work: super::super::cuda::ArrangementWork,
        completed: bool,
    ) {
        super::super::elapsed(&self.backend.counters.arrangement_ns, started);
        self.backend
            .counters
            .arrangement_tiles
            .fetch_add(work.tiles, Ordering::Relaxed);
        self.backend
            .counters
            .arrangement_triples
            .fetch_add(work.triples, Ordering::Relaxed);
        if work.tiles > 0 && completed {
            self.proof_runs.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn run_arrangement(
        &self,
        skipped: bool,
        planes: Option<&[super::Plane]>,
        work: &mut super::super::cuda::ArrangementWork,
    ) -> Result<super::super::cuda::ArrangementOutcome, String> {
        use super::super::cuda::ArrangementOutcome;
        if skipped {
            return Ok(ArrangementOutcome::Capacity);
        }
        let (Some(network), Some(planes)) = (&self.proof_network, planes) else {
            return Ok(ArrangementOutcome::Uncertain);
        };
        // Only an in-budget search prepares immutable proof buffers.
        let device = self
            .proof_device
            .get_or_init(|| self.backend.runtime.prepare(network));
        match device {
            Ok(device) => {
                self.backend
                    .runtime
                    .arrangement_proof(network, device, planes, work, &|| self.backend.check_work())
            }
            Err(error) => Err(error.clone()),
        }
    }

    /// Whether this episode's arrangement proofs have earned their round trips: after
    /// [`PROOF_TRIAL_RUNS`] completed proofs, at least one in
    /// [`PROOF_MIN_REFUTATION_RATIO`] must have refuted. Skipping a proof never
    /// changes an outcome; the CPU gate then decides alone, as for large networks.
    #[cfg(feature = "cuda")]
    fn proofs_unproductive(&self) -> bool {
        let runs = self.proof_runs.load(Ordering::Relaxed);
        runs >= PROOF_TRIAL_RUNS
            && self
                .proof_refuted
                .load(Ordering::Relaxed)
                .saturating_mul(PROOF_MIN_REFUTATION_RATIO)
                < runs
    }
}
