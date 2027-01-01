//! The queue's pure decisions: what a finished run leaves behind, and which job runs next.
//! Free functions, so they are tested without a window.

use pleochroma_render_jobs::{
    JobOutcome,
    order::{QueueEntry, next_to_run},
    run::finish_rule,
    state::{JobState, StopRequest},
};
use pleochroma_vault::model::render_job::RenderJobMeta;

use super::super::convert::job_state;

/// What a finished run leaves behind, and whether the queue goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishPlan {
    /// The state to write.
    pub new_state: JobState,
    /// Frames finished (all of them after a finished run).
    ///
    /// `None`: the run did not get far enough to know; the row keeps its count.
    pub frames_done: Option<u32>,
    /// What was written, for a finished run.
    pub result_path: Option<String>,
    /// The failure sentence, or the note a closing app leaves.
    pub error_text: Option<String>,
    /// Whether the queue goes on with the next job (a queue with nothing left stops itself).
    pub queue_running: bool,
}

/// What to write and do after a run ended with `outcome`, after `stop` (everything the
/// person asked of it), on a queue that was `queue_running`.
pub fn after_finish(
    outcome: &JobOutcome,
    stop: StopRequest,
    queue_running: bool,
    frames_total: u32,
) -> FinishPlan {
    let rule = finish_rule(outcome, stop, queue_running);
    let result_path = match outcome {
        JobOutcome::Done { result, .. } => Some(result.to_string_lossy().into_owned()),
        _ => None,
    };
    FinishPlan {
        new_state: rule.new_state,
        frames_done: outcome.frames_done(frames_total),
        result_path,
        error_text: rule.error_text,
        queue_running: rule.queue_goes_on,
    }
}

/// The job a queue run takes next: the first waiting one in list order.
pub fn next_job(metas: &[RenderJobMeta]) -> Option<i64> {
    let entries: Vec<QueueEntry> = metas
        .iter()
        .map(|meta| QueueEntry {
            id: meta.job_id,
            state: job_state(meta.state),
        })
        .collect();
    next_to_run(&entries)
}
