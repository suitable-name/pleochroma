//! Test-only differential control. Disables both optional proofs while leaving
//! materialization, residuals, numerical ordering and authoritative limits intact.
use super::{Design, GatePhase, GateProbe, ProjectionMissReason};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(in crate::gpu_geometry) struct Verification {
    unscreened: AtomicBool,
    trace: Mutex<Option<Vec<Trial>>>,
}

pub(in crate::gpu_geometry) struct Trial {
    pub candidate: Design,
    pub phase: &'static str,
    pub requested_travel: f64,
    pub outcome: &'static str,
}

impl Verification {
    pub fn enable(&self, unscreened: bool) {
        self.unscreened.store(unscreened, Ordering::Relaxed);
        *self.trace.lock().unwrap() = Some(Vec::new());
    }

    pub fn unscreened(&self) -> bool {
        self.unscreened.load(Ordering::Relaxed)
    }

    pub fn record(
        &self,
        candidate: &Design,
        requested_travel: f64,
        phase: GatePhase,
        result: Result<GateProbe, ProjectionMissReason>,
    ) {
        if let Some(trace) = self.trace.lock().unwrap().as_mut() {
            let outcome = match result {
                Ok(GateProbe::Accepted) => "accepted",
                Ok(GateProbe::Impossible) => "interval_refuted",
                Ok(GateProbe::Rejected(reason)) | Err(reason) => reason.label(),
            };
            trace.push(Trial {
                candidate: candidate.clone(),
                phase: phase.label(),
                requested_travel,
                outcome,
            });
        }
    }

    pub fn take_trace(&self) -> Vec<Trial> {
        self.trace.lock().unwrap().take().unwrap_or_default()
    }
}

/// P1-11: a one-bit disagreement between the probe planes and the production
/// planes must disable the interval precheck so the original CPU gate decides.
#[test]
#[ignore = "requires CUDA and NVRTC; one-bit plane mismatch keeps the original gate mandatory"]
fn one_bit_plane_mismatch_keeps_the_original_gate_mandatory() {
    use pleochroma_cut_core::meet_preservation::{MeetPreservationBaseline, PreservationPolicy};
    use std::{collections::BTreeSet, sync::Arc};

    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    let baseline = Arc::new(MeetPreservationBaseline::capture(&design).expect("valid fixture"));
    let backend = super::super::GpuGeometry::new_cuda(0).expect("CUDA and NVRTC");
    let solved = design.solve().expect("authored fixture");
    let projection = super::Projection::prepare(super::PrepareParams {
        original: &design,
        free: &[2],
        anchors: &BTreeSet::new(),
        vary_anchored: false,
        only_tiers: None,
        baseline,
        policy: PreservationPolicy::RETARGET,
        backend: backend.clone(),
        original_solved: Some(&solved),
    })
    .expect("supported fixture");
    // A fractional gear offset that is not exact in f32 makes the production
    // schedule take its wide path while the direct probe planes keep the f32 sum.
    let mut candidate = design.clone();
    candidate.meta.gear_index_offset = -15.2;
    candidate.tiers[0].indices[0] = 15.3;
    let fast = super::Network::surfaces_for_probe(&candidate).expect("direct planes");
    let exact =
        super::super::network::production_surfaces(&candidate).expect("solved production planes");
    assert_eq!(fast.len(), projection.network.surfaces);
    assert!(
        !super::batches::same_plane_bits(&exact, &fast),
        "the fractional gear index must separate the two plane builds by a bit"
    );
    let before = backend.diagnostics().cpu_gate_calls;
    let probe = projection
        .batch(std::slice::from_ref(&candidate), Some(0.0))
        .expect("residual batch")
        .pop()
        .expect("one probe");
    assert!(
        probe.possible,
        "a one-bit plane mismatch must disable the interval precheck"
    );
    assert!(probe.rows.is_some(), "the numeric rows remain available");
    let outcome = projection.gate_probe(&candidate, 0.0, &probe, GatePhase::LineTrial);
    assert!(!matches!(outcome, Ok(GateProbe::Impossible)));
    assert_eq!(backend.diagnostics().cpu_gate_calls, before + 1);
}
