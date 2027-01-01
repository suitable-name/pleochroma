//! What the job list shows: the shared rows, queue line and chip, without Show and without a
//! compute badge.

use pleochroma_render_jobs::{
    rows::{
        LiveProgress, QueueView, ResultAccess, RowFlag, RowFlags, RowJob, RowKind, RowView,
        mark_held_elsewhere, queue_view,
    },
    state::JobState,
};

use super::{
    queue::{StillQueue, UnreadableRow},
    record::{Delivery, StillMeta, Unread},
};

/// The notice of a tab that does not hold the queue.
pub const HELD_ELSEWHERE_NOTICE: &str = "Another tab is rendering the queue.";
/// The row text of a running job another tab renders.
pub const HELD_ELSEWHERE_ROW: &str = "Another tab is rendering this job";

/// The job list of the browser.
#[derive(Debug, Clone, PartialEq)]
pub struct StillView {
    /// The rows, the queue line and the header chip.
    pub list: QueueView,
    /// What the list says above its rows.
    pub notice: Option<&'static str>,
}

impl StillQueue {
    /// The list now. `live` is the progress of the job this page renders.
    #[must_use]
    pub fn view(&self, live: Option<&LiveProgress>, owned_elsewhere: bool) -> StillView {
        let jobs: Vec<RowJob<'_>> = self
            .rows()
            .iter()
            .map(|row| self.row_job(row, owned_elsewhere))
            .collect();
        let mut list = queue_view(&jobs, self.is_running(), live);
        if owned_elsewhere {
            mark_held_elsewhere(&mut list.rows, &[], None, HELD_ELSEWHERE_ROW);
            list.can_start_queue = false;
        }
        for unread in self.unreadable() {
            list.rows.push(unreadable_row(unread));
        }
        StillView {
            list,
            notice: owned_elsewhere.then_some(HELD_ELSEWHERE_NOTICE),
        }
    }

    fn row_job<'a>(&self, row: &'a StillMeta, owned_elsewhere: bool) -> RowJob<'a> {
        let state = row.job_state();
        // A pending hand-over is this page's own right after the run, or another tab's; found
        // after a reload it was never confirmed.
        let unconfirmed = row.delivery == Delivery::Pending
            && !owned_elsewhere
            && self.delivering() != Some((row.id, row.attempt));
        RowJob {
            id: row.id,
            label: &row.label,
            summary: &row.summary,
            kind: RowKind::Still,
            is_ray: row.ray,
            state,
            frames_done: u32::from(state == JobState::Done),
            frames_total: 1,
            result_name: Some(row.file_name.clone()),
            error_text: row.error_text.as_deref(),
            result_access: if unconfirmed {
                ResultAccess::DownloadUnconfirmed
            } else {
                ResultAccess::Download
            },
            compute_label: "",
        }
    }
}

/// The one line of a record that is not read: it can only be deleted.
fn unreadable_row(unread: &UnreadableRow) -> RowView {
    let label = match unread.unread {
        Unread::Newer => "Saved by a newer version",
        Unread::Damaged(_) => "This job could not be read",
    };
    RowView {
        id: i32::try_from(unread.id).unwrap_or(i32::MAX),
        label: label.to_string(),
        kind_text: String::new(),
        state_word: String::new(),
        state_text: String::new(),
        summary: String::new(),
        progress: -1.0,
        progress_text: String::new(),
        error_text: String::new(),
        flags: RowFlags::default().with(RowFlag::CanDelete, true),
        compute_label: String::new(),
        primary_action: 0,
        label_tooltip: label.to_string(),
    }
}
