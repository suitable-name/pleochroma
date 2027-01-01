//! A job list's rows as plain data: every text and button flag of a job row, the queue line
//! and the header chip, without a window.
//!
//! The one definition for the desktop's Jobs window and the browser's still queue. What differs
//! between the two is data in [`RowJob`]: whether a written file can be shown or was handed to
//! the browser ([`ResultAccess`]), and the compute badge (empty where there is no choice).
//! The buttons come from the state machine ([`crate::state::row_actions`]), so a button shows
//! exactly when its command applies.

use crate::{
    edit::edit_rule,
    run::{JobProgress, JobStage, format_eta},
    state::{JobCommand, JobState, row_actions},
};

#[cfg(test)]
mod tests;

/// The progress line of a finished job whose download was never confirmed.
pub const UNCONFIRMED_DOWNLOAD: &str =
    "Finished, but the download was not confirmed. Use Restart to render it again.";

/// What a job renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// One picture.
    Still,
    /// A tilt video.
    TiltVideo,
}

/// How the person reaches what a finished job wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultAccess {
    /// The app can show the written file: "Saved: name", with a Show button when `written`.
    Show {
        /// Whether a written file is recorded.
        written: bool,
    },
    /// The file was handed to the browser: "Downloaded: name", and Restart is the big button.
    Download,
    /// Finished, but the hand-over to the browser was never confirmed.
    DownloadUnconfirmed,
}

/// What a row shows of one job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowJob<'a> {
    /// The job id.
    pub id: i64,
    /// The one-line name in the list.
    pub label: &'a str,
    /// The detail line.
    pub summary: &'a str,
    /// What the job renders.
    pub kind: RowKind,
    /// Whether the job is Ray-Traced.
    pub is_ray: bool,
    /// The job's state.
    pub state: JobState,
    /// Frames finished.
    pub frames_done: u32,
    /// Frames in the job (1 for a still).
    pub frames_total: u32,
    /// The file or folder name of what a finished job wrote.
    pub result_name: Option<String>,
    /// The failure sentence, or the note of a paused job.
    pub error_text: Option<&'a str>,
    /// How a finished result is reached.
    pub result_access: ResultAccess,
    /// Where the job computes, in words; empty when there is no choice or it is unknown.
    pub compute_label: &'a str,
}

/// The word of a job kind for its row: a Ray-Traced job says so.
const fn kind_words(kind: RowKind, is_ray: bool) -> &'static str {
    match (kind, is_ray) {
        (RowKind::Still, false) => "Still Image",
        (RowKind::TiltVideo, false) => "Tilt Video",
        (RowKind::Still, true) => "Still Image \u{b7} Ray-Traced",
        (RowKind::TiltVideo, true) => "Tilt Video \u{b7} Ray-Traced",
    }
}

/// One job row, as the job list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    /// The job's id. It is the number every text uses; the place in the list is not a number of
    /// the job.
    pub id: i32,
    pub label: String,
    pub kind_text: String,
    pub state_word: String,
    pub state_text: String,
    pub summary: String,
    /// `0.0..=1.0`, or `-1.0` for "no bar".
    pub progress: f32,
    pub progress_text: String,
    pub error_text: String,
    /// The yes/no facts of the row, each one a [`RowFlag`] (mirrors the Slint job-row model).
    pub flags: RowFlags,
    /// "Local Only", "Remote Only" or "Local + Remote"; empty when unknown.
    pub compute_label: String,
    /// The row's one big button: 0 none, 1 Pause, 2 Resume, 3 Show, 4 Restart.
    pub primary_action: i32,
    /// The whole label, for the tooltip of its elided form.
    pub label_tooltip: String,
}

/// One yes/no fact of a job row: an action that is offered, or a property of the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowFlag {
    CanPause,
    CanResume,
    CanRestart,
    CanCancel,
    CanDelete,
    CanRunNext,
    CanMoveUp,
    CanMoveDown,
    CanShow,
    /// Edit... is offered (every known state but running).
    CanEdit,
    /// The row's "..." menu has at least one item.
    HasMenu,
    /// A still picture, not a tilt video.
    IsStill,
    /// Cancel shows as a button of its own (a running job).
    ShowCancel,
    CanDuplicate,
    CanCopy,
    CanLoadView,
}

/// The [`RowFlag`]s of a row, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowFlags(u32);

impl RowFlags {
    /// These flags with `flag` set to `on`.
    #[must_use]
    pub const fn with(self, flag: RowFlag, on: bool) -> Self {
        let bit = 1_u32 << (flag as u32);
        Self(if on { self.0 | bit } else { self.0 & !bit })
    }

    /// Whether `flag` is set.
    #[must_use]
    pub const fn has(self, flag: RowFlag) -> bool {
        self.0 & (1_u32 << (flag as u32)) != 0
    }
}

impl RowView {
    /// Whether `flag` is set on this row.
    #[must_use]
    pub const fn has(&self, flag: RowFlag) -> bool {
        self.flags.has(flag)
    }

    const fn set(&mut self, flag: RowFlag, on: bool) {
        self.flags = self.flags.with(flag, on);
    }
}

/// The progress of the job that is rendering now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveProgress {
    pub job_id: i64,
    pub progress: JobProgress,
}

/// The whole list: the rows, the queue line, and the header chip.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueView {
    pub rows: Vec<RowView>,
    /// Whether a started queue is running (the window shows Pause Queue instead of Start).
    pub queue_running: bool,
    /// Whether Start Queue can do anything: a job is waiting.
    pub can_start_queue: bool,
    /// "3 waiting · 1 done", empty with no jobs.
    pub queue_status: String,
    pub chip_visible: bool,
    pub chip_text: String,
    /// `0.0..=1.0` while a job runs, else `-1.0`.
    pub chip_progress: f32,
}

impl QueueView {
    /// At least one job exists.
    #[must_use]
    pub const fn has_jobs(&self) -> bool {
        !self.rows.is_empty()
    }
}

/// The row of `job`, which is `index` of `count` in the list. `live` is the running job's
/// progress, used only when the row is running.
#[must_use]
pub fn row_view(
    job: &RowJob<'_>,
    index: usize,
    count: usize,
    live: Option<&JobProgress>,
) -> RowView {
    let mut view = RowView {
        id: i32::try_from(job.id).unwrap_or(i32::MAX),
        label: job.label.to_string(),
        kind_text: kind_words(job.kind, job.is_ray).to_string(),
        state_word: job.state.as_str().to_string(),
        state_text: job.state.label().to_string(),
        summary: job.summary.to_string(),
        progress: -1.0,
        progress_text: String::new(),
        error_text: String::new(),
        flags: RowFlags::default()
            .with(RowFlag::HasMenu, true)
            .with(RowFlag::IsStill, job.kind == RowKind::Still),
        compute_label: job.compute_label.to_string(),
        primary_action: 0,
        label_tooltip: job.label.to_string(),
    };

    let state = job.state;
    let actions = row_actions(state, index == 0, index + 1 >= count);
    for (flag, command) in [
        (RowFlag::CanPause, JobCommand::Pause),
        (RowFlag::CanResume, JobCommand::Resume),
        (RowFlag::CanRestart, JobCommand::Restart),
        (RowFlag::CanCancel, JobCommand::Cancel),
        (RowFlag::CanDelete, JobCommand::Delete),
        (RowFlag::CanRunNext, JobCommand::RunNext),
        (RowFlag::CanMoveUp, JobCommand::MoveUp),
        (RowFlag::CanMoveDown, JobCommand::MoveDown),
    ] {
        view.set(flag, actions.shows(command));
    }
    let can_show = state == JobState::Done
        && matches!(job.result_access, ResultAccess::Show { written: true });
    view.set(RowFlag::CanShow, can_show);
    view.set(RowFlag::CanEdit, edit_rule(state).is_ok());
    view.primary_action = primary_action_of(state, job.result_access);
    view.set(RowFlag::ShowCancel, state == JobState::Running);
    view.set(RowFlag::CanDuplicate, true);
    view.set(RowFlag::CanCopy, true);
    view.set(RowFlag::CanLoadView, true);

    let (progress, text) = progress_of(job, live);
    view.progress = progress;
    view.progress_text = text;
    if state == JobState::Failed {
        view.error_text = job
            .error_text
            .filter(|text| !text.is_empty())
            .unwrap_or("The job failed.")
            .to_string();
    }
    view
}

/// The row's one big button: Pause while waiting or running, Resume when paused or failed,
/// Restart when cancelled. A done job shows its file when one is recorded, offers Restart when
/// it was a download, and has no button otherwise.
const fn primary_action_of(state: JobState, access: ResultAccess) -> i32 {
    match state {
        JobState::Queued | JobState::Running => 1,
        JobState::Paused | JobState::Failed => 2,
        JobState::Done => match access {
            ResultAccess::Show { written: true } => 3,
            ResultAccess::Show { written: false } => 0,
            ResultAccess::Download | ResultAccess::DownloadUnconfirmed => 4,
        },
        JobState::Cancelled => 4,
    }
}

/// The progress bar fraction (`-1.0` for none) and the progress words of a row.
fn progress_of(job: &RowJob<'_>, live: Option<&JobProgress>) -> (f32, String) {
    let total = job.frames_total.max(1);
    let video = job.frames_total > 1;
    let done = job.frames_done.min(total);
    let share = |done: u32| done as f32 / total as f32;
    // The frame a video is on, or goes on with: the first one not finished.
    let frame_text = |done: u32| format!("frame {} of {total}", (done + 1).min(total));
    let note = job.error_text.filter(|text| !text.is_empty());
    match job.state {
        JobState::Running => {
            let fraction = live.map_or(0.0, |p| p.fraction.clamp(0.0, 1.0));
            let eta = live
                .and_then(|p| p.eta_secs)
                .filter(|secs| secs.is_finite())
                .map(format_eta);
            let stage = live.and_then(|p| p.stage).map(JobStage::text);
            let head = match (video, live, stage) {
                (true, Some(p), Some(stage)) => {
                    format!("{} \u{b7} {stage}", capitalise(&frame_text(p.frames_done)))
                }
                (false, Some(_), Some(stage)) => stage,
                (true, Some(p), _) => capitalise(&frame_text(p.frames_done)),
                (true, None, _) => capitalise(&frame_text(done)),
                (false, Some(_), _) => format!("{}%", percent(fraction)),
                (false, None, _) => "Starting".to_string(),
            };
            (fraction, join(head, eta.as_deref()))
        }
        JobState::Queued => {
            if video && done > 0 {
                (
                    share(done),
                    format!("Waiting \u{b7} {done} of {total} frames done"),
                )
            } else {
                (-1.0, "Waiting".to_string())
            }
        }
        JobState::Paused => {
            let head = if video {
                format!("Paused at {}", frame_text(done))
            } else {
                "Paused \u{b7} starts again from the beginning".to_string()
            };
            let bar = if video && done > 0 { share(done) } else { -1.0 };
            (bar, join(head, note))
        }
        JobState::Done => (1.0, done_text(job)),
        JobState::Failed => {
            if video && done > 0 {
                (share(done), format!("{done} of {total} frames done"))
            } else {
                (-1.0, String::new())
            }
        }
        JobState::Cancelled => (-1.0, "Cancelled".to_string()),
    }
}

/// The progress words of a finished job.
fn done_text(job: &RowJob<'_>) -> String {
    let name = job.result_name.as_deref().unwrap_or_default();
    match job.result_access {
        ResultAccess::Show { .. } => format!("Saved: {name}"),
        ResultAccess::Download => format!("Downloaded: {name}"),
        ResultAccess::DownloadUnconfirmed => UNCONFIRMED_DOWNLOAD.to_string(),
    }
}

fn percent(fraction: f32) -> u32 {
    // The rounded percent (halves up) without a float cast: the largest whole percent whose
    // lower rounding edge is at or below the scaled value.
    let scaled = fraction.clamp(0.0, 1.0) * 100.0;
    (0..=100_u16)
        .rev()
        .find(|n| f32::from(*n) - 0.5 <= scaled)
        .map_or(0, u32::from)
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// `head`, then ` · tail` when there is one.
fn join(head: String, tail: Option<&str>) -> String {
    match tail {
        Some(tail) => format!("{head} \u{b7} {tail}"),
        None => head,
    }
}

/// The whole list for `jobs` (in queue order). `live` belongs to the running job and is
/// ignored for any other row.
#[must_use]
pub fn queue_view(
    jobs: &[RowJob<'_>],
    queue_running: bool,
    live: Option<&LiveProgress>,
) -> QueueView {
    let count = jobs.len();
    let rows = jobs
        .iter()
        .enumerate()
        .map(|(index, job)| {
            let own_live = live.filter(|l| l.job_id == job.id).map(|l| &l.progress);
            row_view(job, index, count, own_live)
        })
        .collect();

    let number_in = |wanted: JobState| jobs.iter().filter(|job| job.state == wanted).count();
    let waiting = number_in(JobState::Queued);
    let running = number_in(JobState::Running);
    let status_parts = [
        (running, "running"),
        (waiting, "waiting"),
        (number_in(JobState::Paused), "paused"),
        (number_in(JobState::Failed), "failed"),
        (number_in(JobState::Done), "done"),
    ];
    let queue_status = status_parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| format!("{n} {word}"))
        .collect::<Vec<_>>()
        .join(" \u{b7} ");

    let paused = number_in(JobState::Paused);
    let running_index = jobs.iter().position(|job| job.state == JobState::Running);
    let (chip_text, chip_progress) = running_index.map_or_else(
        || {
            // The chip also shows while a started queue has nothing left but the job that
            // just finished.
            let text = if waiting > 0 {
                format!("Jobs: {waiting} waiting")
            } else if paused > 0 {
                // A paused job stays on the chip, so the way back to the window is not lost.
                format!("Jobs: {paused} paused")
            } else {
                "Jobs".to_string()
            };
            (text, -1.0)
        },
        |at| {
            // "2 of 5": the running job's place among the jobs that are waiting, running or
            // done (the ones a queue run goes through).
            let in_run = |job: &&RowJob<'_>| {
                matches!(
                    job.state,
                    JobState::Queued | JobState::Running | JobState::Done
                )
            };
            let total = jobs.iter().filter(in_run).count();
            let place = jobs[..=at].iter().filter(in_run).count();
            let fraction = live
                .filter(|l| l.job_id == jobs[at].id)
                .map_or(0.0, |l| l.progress.fraction.clamp(0.0, 1.0));
            (
                format!("Rendering {place} of {total} \u{b7} {}%", percent(fraction)),
                fraction,
            )
        },
    );
    QueueView {
        rows,
        queue_running,
        can_start_queue: waiting > 0,
        queue_status,
        chip_visible: running > 0 || waiting > 0 || paused > 0 || queue_running,
        chip_text,
        chip_progress,
    }
}

/// Puts `note` on the rows of jobs that somebody else renders.
///
/// Those are a job whose start was refused (`elsewhere`), and a running job that is not this
/// window's own run (`own_job`), which would otherwise read as a generic "Starting".
pub fn mark_held_elsewhere(
    rows: &mut [RowView],
    elsewhere: &[i64],
    own_job: Option<i64>,
    note: &str,
) {
    for row in rows {
        let id = i64::from(row.id);
        let foreign_run = row.state_word == JobState::Running.as_str() && own_job != Some(id);
        if foreign_run || elsewhere.contains(&id) {
            note.clone_into(&mut row.progress_text);
        }
    }
}
