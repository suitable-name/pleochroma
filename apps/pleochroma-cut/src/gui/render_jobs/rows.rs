//! The Jobs window's rows: each database row, with the facts it does not hold, handed to the
//! shared row rules.
//!
//! Every text and button flag is worked out by [`pleochroma_render_jobs::rows`], which the
//! browser's still queue uses too; the Slint side only lays them out (`RenderJobRow` in
//! `ui/models/render_jobs.slint`). Here is what is the desktop's: the compute badge, the
//! written file that can be shown, and Load Job View's pick mode.

use super::convert::job_state;
use pleochroma_render_jobs::{
    ComputeChoice,
    rows::{self, LiveProgress, QueueView, ResultAccess, RowJob, RowKind},
};
use pleochroma_vault::model::render_job::{RenderJobKind, RenderJobMeta};
use std::{collections::BTreeMap, path::Path};

/// The two facts of a job that its row needs and the database row does not hold: where it
/// computes and whether it is Ray-Traced. The controller reads them once per job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobFacts {
    /// Which computers render the job.
    pub compute: ComputeChoice,
    /// Whether the job is Ray-Traced.
    pub is_ray: bool,
}

/// The facts of the listed jobs, by job id.
pub type FactsMap = BTreeMap<i64, JobFacts>;

/// The badge words of a compute choice.
#[must_use]
pub const fn compute_words(choice: ComputeChoice) -> &'static str {
    match choice {
        ComputeChoice::Local => "Local Only",
        ComputeChoice::Remote => "Remote Only",
        ComputeChoice::Both => "Local + Remote",
    }
}

/// What the shared row rules read of the database row `meta`. `facts` are the job's compute
/// and engine, when the controller has read them.
fn row_job(meta: &RenderJobMeta, facts: Option<JobFacts>) -> RowJob<'_> {
    RowJob {
        id: meta.job_id,
        label: &meta.label,
        summary: &meta.summary,
        kind: match meta.kind {
            RenderJobKind::Still => RowKind::Still,
            RenderJobKind::TiltVideo => RowKind::TiltVideo,
        },
        is_ray: facts.is_some_and(|f| f.is_ray),
        // The vault refuses a stored word it does not know when it reads the row, so every
        // row here has a state this version knows.
        state: job_state(meta.state),
        frames_done: meta.frames_done,
        frames_total: meta.frames_total,
        result_name: result_name(meta),
        error_text: meta.error_text.as_deref(),
        result_access: ResultAccess::Show {
            written: meta.result_path.is_some(),
        },
        compute_label: facts.map_or("", |f| compute_words(f.compute)),
    }
}

/// The file or folder name of what a finished job wrote.
fn result_name(meta: &RenderJobMeta) -> Option<String> {
    let path = meta.result_path.as_deref().unwrap_or(&meta.output_path);
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// The whole window for the database rows `metas` (in queue order). `live` belongs to the
/// running job and is ignored for any other row. `facts` holds what the controller has read
/// of each job's compute and engine.
pub fn queue_view(
    metas: &[RenderJobMeta],
    queue_running: bool,
    live: Option<&LiveProgress>,
    facts: &FactsMap,
) -> QueueView {
    let jobs: Vec<RowJob<'_>> = metas
        .iter()
        .map(|meta| row_job(meta, facts.get(&meta.job_id).copied()))
        .collect();
    rows::queue_view(&jobs, queue_running, live)
}

/// Whether Load Job View's pick mode goes on after the rows were shown: it ends when no
/// job is left to pick, and when the window is closed.
#[must_use]
pub const fn pick_mode_after_publish(pick_mode: bool, has_jobs: bool, panel_open: bool) -> bool {
    pick_mode && has_jobs && panel_open
}
