//! The solve threads of the compare host, one per surface: the latest proposal of a surface
//! wins.
//!
//! A proposal replaces whatever still waits for its surface's thread, so a burst of proposals
//! runs at most the build in progress and the newest one, and the build in progress stops at
//! its next check.

use super::{COMPARE, Surface, on_session_built, on_session_failed};
use crate::gui::{
    editor::compare::{
        render::LatestWorker,
        session::{CompareSession, SideInput, build_session_until},
    },
    latest_worker::{Refused, Turn},
    solid_preview::preview_state::CameraPose,
};
use pleochroma_editor::compare_view::{
    session::{CompareOrigin, SolveFailure},
    strip::SessionMetrics,
};

/// What one solve needs.
pub(in crate::gui::editor::compare) struct SolveJob {
    /// The session that asked.
    pub(in crate::gui::editor::compare) id: u64,
    /// The `(before, after)` sides; `None` for one that does not exist.
    pub(in crate::gui::editor::compare) sides: (Option<SideInput>, Option<SideInput>),
    /// Which feature asked.
    pub(in crate::gui::editor::compare) origin: CompareOrigin,
    /// The camera the session starts at.
    pub(in crate::gui::editor::compare) pose: CameraPose,
}

/// The solve worker of one surface.
pub(super) struct Solver(pub(super) LatestWorker<SolveJob>);

impl Default for Solver {
    fn default() -> Self {
        Self(solve_worker())
    }
}

/// The solve worker; its thread starts with the first job. A solve that panics ends its own
/// session with a status that says so, so the pane does not stay on "Solving...".
fn solve_worker() -> LatestWorker<SolveJob> {
    LatestWorker::new(
        "compare-solve",
        |job: &SolveJob| job.id,
        run_solve,
        |id, _| {
            let _ = slint::invoke_from_event_loop(move || {
                on_session_failed(id, SolveFailure::Stopped);
            });
        },
    )
}

/// Solves and measures `job`, or `None` as soon as `cancelled` says it is no longer wanted:
/// such a job reports nothing (its surface belongs to a newer session, or to none).
pub(super) fn build_job(
    job: SolveJob,
    cancelled: &dyn Fn() -> bool,
) -> Option<(CompareSession, SessionMetrics)> {
    let SolveJob {
        sides: (before, after),
        origin,
        pose,
        ..
    } = job;
    if cancelled() {
        return None;
    }
    let session = build_session_until(before, after, origin, pose, cancelled)?;
    if cancelled() {
        return None;
    }
    let metrics = SessionMetrics::measure(&session);
    Some((session, metrics))
}

/// The solve thread's handler.
fn run_solve(job: SolveJob, turn: &Turn) {
    let id = job.id;
    let Some((session, metrics)) = build_job(job, &|| turn.superseded()) else {
        return;
    };
    let _ = slint::invoke_from_event_loop(move || on_session_built(id, session, metrics));
}

/// Queues `job` on the solve thread of `surface`; a job still waiting there is dropped.
///
/// # Errors
///
/// When the thread cannot be started the job comes back with the reason.
pub(in crate::gui::editor::compare) fn submit_solve(
    surface: Surface,
    job: SolveJob,
) -> Result<(), Refused<SolveJob>> {
    COMPARE.with(|host| host.place(surface).solver.0.submit(job).map(drop))
}
