//! Long jobs a scenario holds by hand, and the names of the ones that run.

use crate::{
    MainWindow,
    gui::long_jobs::{self, JobSpec, JobTicket},
};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle as _;

/// A job that runs until this value is dropped, which ends it at once.
#[must_use = "dropping the value ends the job"]
pub struct HeldJob {
    ui: MainWindow,
    job: LongJob,
    /// Taken when the job ends.
    ticket: Option<JobTicket>,
}

impl HeldJob {
    /// The job this value keeps running.
    pub(super) const fn job(&self) -> LongJob {
        self.job
    }
}

impl Drop for HeldJob {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            ticket.finish(&self.ui);
        }
    }
}

/// Starts `job` in `ui`, whatever else runs, with no row on the status strip.
pub fn hold_long_job(ui: &MainWindow, job: LongJob) -> HeldJob {
    HeldJob {
        ui: ui.clone_strong(),
        job,
        ticket: Some(long_jobs::enter(ui, JobSpec::plain(job))),
    }
}

/// The ids of the running jobs, in start order.
#[must_use]
pub fn running_jobs() -> Vec<&'static str> {
    long_jobs::running().into_iter().map(LongJob::id).collect()
}
