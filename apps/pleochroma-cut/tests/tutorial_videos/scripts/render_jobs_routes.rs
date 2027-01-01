//! What filming adds around the shared render job routes (`harness_routes::render`) of the
//! lessons `output-render-jobs` and `output-render-jobs-queue`.
//!
//! The rows that call these are in `script_table/viewing_actions.rs`.
//!
//! A video must not wait for a full render. The job is queued at the dialog's own size and
//! samples and started for a moment only: the wait for its first progress is a time-lapse
//! ([`DebugRec::wait_while_recording`](crate::debug_rec::DebugRec::wait_while_recording), cut once the video budget is used), and Pause Queue stops it at the
//! next sample batch, so nothing renders to the end. The job is left queued, never run to
//! completion, and the profile is thrown away with the scenario.
//!
//! The library copy starts with an empty queue (`library_source::copy_database`), and the routes
//! read its first row.
//!
//! Between Start Queue and Pause Queue the app holds the job after its first progress
//! (`harness_support::hold_render_jobs`, set by the shared route). A recorded hold takes far
//! longer than its video time, because every frame is captured, so a fast computer can finish
//! the picture before the cursor reaches Pause Queue, and the button turns back into Start
//! Queue. A debug run, whose reading holds are short, does not show it.

use crate::{director::Film, pacing};
use pleochroma_cut::{
    RenderJobsModel,
    harness_effects::video_rules::queue_is_empty,
    harness_routes::table::Key,
    harness_support,
};
use pleochroma_editor::guide::viewing_events::{
    RENDER_EXPORT_OPENED, RENDER_JOB_ADDED, RENDER_JOB_RESUMED, RENDER_JOBS_OPENED,
    RENDER_QUEUE_PAUSED, RENDER_QUEUE_STARTED, RENDER_SCRIPT_EXPORTED,
};
use slint::{ComponentHandle, Model};

/// How long the first job may take to show its first progress, real time. Its first batch
/// waits for the same Path-Traced frame preparation as a live render, so the cap is the same;
/// the wait is a time-lapse of at most a few seconds of video and the rest is cut.
const FIRST_PROGRESS: std::time::Duration = pacing::RENDER_CAP;

impl Film<'_> {
    /// Runs the shared route of `event` as step `index` of the lesson and holds on the result.
    pub(super) fn film_render_route(
        &mut self,
        event: &'static str,
        index: usize,
    ) -> Result<(), String> {
        self.run_shared(Key::Event(event), index)?;
        self.hold(pacing::RESULT_HOLD)
    }

    /// The state word of the first row of the Render Jobs window (`"queued"`, `"running"`,
    /// `"paused"`, ...), or `None` while the list is empty.
    fn first_job_state(&self) -> Option<String> {
        self.ui
            .global::<RenderJobsModel>()
            .get_rows()
            .row_data(0)
            .map(|row| row.state_word.to_string())
    }

    /// Step "Open the export dialog".
    pub(super) fn film_render_export_open(&mut self) -> Result<(), String> {
        queue_is_empty(self.ui.global::<RenderJobsModel>().get_rows().row_count())?;
        self.film_render_route(RENDER_EXPORT_OPENED, 1)
    }

    /// Step "Add it to the queue".
    pub(super) fn film_render_job_add(&mut self) -> Result<(), String> {
        self.film_render_route(RENDER_JOB_ADDED, 2)
    }

    /// Step "Queue a picture" of the queue lesson: the shared route opens the export dialog,
    /// adds the job and closes the dialog.
    pub(super) fn film_render_job_queue_picture(&mut self) -> Result<(), String> {
        queue_is_empty(self.ui.global::<RenderJobsModel>().get_rows().row_count())?;
        self.film_render_route(RENDER_JOB_ADDED, 0)
    }

    /// Step "Open the Render Jobs window".
    pub(super) fn film_render_jobs_open(&mut self) -> Result<(), String> {
        self.film_render_route(RENDER_JOBS_OPENED, 1)
    }

    /// Step "Start the queue": Start Queue, then a time-lapse of the job's first progress. The
    /// job then waits, still running, until the next step pauses it (see the module notes).
    pub(super) fn film_render_queue_start(&mut self) -> Result<(), String> {
        if let Err(error) = self.film_render_route(RENDER_QUEUE_STARTED, 2) {
            harness_support::let_render_jobs_go();
            return Err(error);
        }
        // The render may need a while to show its first batch; that wait is cut from the video.
        // The hold stays only after real first progress: a job that never progresses is a failed
        // lesson, and the hold is released on that exit too.
        let model = self.ui.global::<RenderJobsModel>();
        let progressed = self.rec.wait_while_recording(FIRST_PROGRESS, || {
            model
                .get_rows()
                .row_data(0)
                .is_some_and(|row| row.progress > 0.0)
        });
        match progressed {
            Ok(true) => Ok(()),
            Ok(false) => {
                harness_support::let_render_jobs_go();
                Err(format!(
                    "render jobs: the job showed no progress within {} s (first job {:?})",
                    FIRST_PROGRESS.as_secs(),
                    self.first_job_state()
                ))
            }
            Err(error) => {
                harness_support::let_render_jobs_go();
                Err(error)
            }
        }
    }

    /// Step "Pause the queue".
    pub(super) fn film_render_queue_pause(&mut self) -> Result<(), String> {
        self.film_render_route(RENDER_QUEUE_PAUSED, 3)
    }

    /// Step "Resume the job".
    pub(super) fn film_render_job_resume(&mut self) -> Result<(), String> {
        self.film_render_route(RENDER_JOB_RESUMED, 4)
    }

    /// Step "Export a script".
    pub(super) fn film_render_script_export(&mut self) -> Result<(), String> {
        self.film_render_route(RENDER_SCRIPT_EXPORTED, 6)
    }
}
