//! The test seams of [`build_result`](super::build_result): the lines it writes into the test
//! record, and the faults a test injects into one `Full` measurement.

use super::{
    Baseline, Design, Rival, ScoredState, SearchHooks, ToneGoal, angle_changes, tone_gate_passes,
};
use crate::optimize::tests::trace;
use pleochroma::color::metrics::WorkerSpawnError;
use std::{cell::Cell, sync::atomic::Ordering};

/// What goes wrong in the `Full` measurement of one scoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// A pose worker of the sweep cannot be started.
    Spawn,
    /// The cancel flag rises after the validating solve, before the sweep.
    CancelBeforeSweep,
    /// The cancel flag rises when the sweep is done, before the pattern trace.
    CancelAfterSweep,
}

thread_local! {
    /// How many scorings still pass untouched, and what hits the one after them.
    static FAULT: Cell<Option<(usize, Fault)>> = const { Cell::new(None) };
}

/// Arms `fault` for the `Full` measurement number `scoring` (from zero) of this thread.
pub(super) fn arm_fault(scoring: usize, fault: Fault) {
    FAULT.set(Some((scoring, fault)));
}

/// Counts one `Full` measurement as it starts and returns the fault that hits it.
pub(super) fn start_full_fault(hooks: &SearchHooks<'_>) -> Option<Fault> {
    let (left, fault) = FAULT.get()?;
    if let Some(left) = left.checked_sub(1) {
        FAULT.set(Some((left, fault)));
        return None;
    }
    FAULT.set(None);
    if fault == Fault::CancelBeforeSweep {
        raise(hooks);
    }
    Some(fault)
}

/// `measured` as the fault of this measurement leaves it.
pub(super) fn end_full_fault<T>(
    fault: Option<Fault>,
    hooks: &SearchHooks<'_>,
    measured: Result<T, WorkerSpawnError>,
) -> Result<T, WorkerSpawnError> {
    match fault {
        Some(Fault::Spawn) => Err(WorkerSpawnError {
            kind: std::io::ErrorKind::WouldBlock,
            message: "injected pose worker startup failure".to_owned(),
        }),
        Some(Fault::CancelAfterSweep) => {
            raise(hooks);
            measured
        }
        Some(Fault::CancelBeforeSweep) | None => measured,
    }
}

fn raise(hooks: &SearchHooks<'_>) {
    if let Some(flag) = hooks.cancel {
        flag.store(true, Ordering::Relaxed);
    }
}

/// The opening lines of the test record: what the end of the search starts from.
pub(super) fn trace_start(
    design: &Design,
    current: &Design,
    rivals: &[Rival],
    keep: usize,
    baseline: &Baseline,
    tone_gate: Option<ToneGoal>,
) {
    trace::note(&format!(
        "build_result: keep {keep}; baseline Full score {:.9}, tone before {:?}, tone gate \
         {tone_gate:?}; {} rival(s); the end point changes {:?}",
        baseline.before_score,
        baseline.tone_before,
        rivals.len(),
        angle_changes(design, current)
    ));
    for (position, rival) in rivals.iter().enumerate() {
        trace::note(&format!(
            "build_result: rival {position} (start {}) changes {:?}",
            rival.start,
            angle_changes(design, &rival.design)
        ));
    }
}

/// One line of the test record for a state measured at `Full`: its score against the
/// baseline's and the tone gate, the two halves of the gate.
pub(super) fn gate_line(
    state: &ScoredState,
    baseline: &Baseline,
    tone_gate: Option<ToneGoal>,
) -> String {
    let tone_ok = tone_gate_passes(tone_gate, baseline.tone_before, state.tone);
    format!(
        "build_result gate: Full score {:.9} against baseline {:.9} (difference {:+.9}, score \
         clears {}); tone before {:?}, after {:?}, tone clears {tone_ok}",
        state.score,
        baseline.before_score,
        state.score - baseline.before_score,
        state.score <= baseline.before_score,
        baseline.tone_before,
        state.tone
    )
}
