//! The tilt run of the metrics strip: the progress it posts to the UI thread and the outcome
//! it returns.
//!
//! Slint-free, like `super`. The request and the outcome are the editor crate's. The tilt
//! average traces 2 x 721 poses and hands back the four 181-point profiles of each side (the
//! mean over the chosen range is taken when they are shown), so `super::host` runs it on a
//! thread of its own that the cutter can cancel.

use pleochroma::color::metrics::{
    AxisProfile, FinishedStone, SweepProgress, WorkerSpawnError, total_evaluations,
};
use pleochroma_editor::{
    compare_view::strip::{TiltOutcome, TiltRequest, TiltSide},
    metric_deltas::measure_tilt_profiles_finished,
};
use std::sync::atomic::Ordering;

/// A progress report goes to the UI thread every this many evaluations (of 1442 poses), so the
/// bar moves smoothly without flooding the event loop.
const PROGRESS_EVERY: usize = 16;

/// How far a tilt run is, tagged with the session and run it belongs to.
#[derive(Clone, Copy)]
pub(in crate::gui::editor::compare) struct TiltReport {
    /// The compare session that asked.
    pub(in crate::gui::editor::compare) session_id: u64,
    /// The run within that session.
    pub(in crate::gui::editor::compare) run: u64,
    /// Evaluations finished over both sides.
    pub(in crate::gui::editor::compare) done: usize,
}

/// The sentence for the strip when a pose worker thread could not be started.
fn worker_failure_sentence(error: &WorkerSpawnError) -> String {
    format!("The tilt average could not run: {error}. Press Tilt Average to try again.")
}

/// One side's axis profiles. Progress is reported over both sides' evaluations; `Ok(None)`
/// when the run was cancelled.
fn tilt_side(
    session_id: u64,
    request: &TiltRequest,
    side: usize,
    post: fn(TiltReport),
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    let TiltSide {
        stone,
        finishes,
        material,
    } = &request.sides[side];
    let offset = side * total_evaluations();
    let mut step = |progress: SweepProgress| {
        if request.cancel.load(Ordering::Relaxed) {
            return false;
        }
        if progress.done.is_multiple_of(PROGRESS_EVERY) {
            post(TiltReport {
                session_id,
                run: request.run,
                done: offset + progress.done,
            });
        }
        true
    };
    // The editor scores the tilt rows under the tilt standard (the grading tray), as the Tilt
    // Performance chart and the library are, whatever lights the viewport.
    measure_tilt_profiles_finished(
        FinishedStone::new(stone.as_geometry(), finishes),
        material,
        &mut step,
    )
}

/// The tilt run: both sides in turn, and how it ended. `post` hands the progress to the UI
/// thread (see `super::super::host`).
pub(in crate::gui::editor::compare) fn run_tilt(
    session_id: u64,
    request: &TiltRequest,
    post: fn(TiltReport),
) -> TiltOutcome {
    let before = match tilt_side(session_id, request, 0, post) {
        Ok(Some(before)) => before,
        Ok(None) => return TiltOutcome::Stopped,
        Err(error) => return TiltOutcome::Failed(worker_failure_sentence(&error)),
    };
    let after = match tilt_side(session_id, request, 1, post) {
        Ok(Some(after)) => after,
        Ok(None) => return TiltOutcome::Stopped,
        Err(error) => return TiltOutcome::Failed(worker_failure_sentence(&error)),
    };
    TiltOutcome::Profiles { before, after }
}
