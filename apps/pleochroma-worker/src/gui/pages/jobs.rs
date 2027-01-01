//! The Jobs page.
//!
//! Fills `JobsState` from the coordinator status once a second and answers its callbacks (filter,
//! Cancel, Delete, Open jobs folder) through the
//! [`CoordinatorBackend`](crate::control::backend::CoordinatorBackend).
//!
//! The status carries every job with its live state and progress, so the one-second refresh
//! is all the "live" the page needs; rows are updated in place so an open confirmation
//! survives. Times are relative ("12 min ago"), so no time zone is needed.
//!
//! Cancelling a running job throws its rendered work away, so the page asks first
//! (`JobsState.cancel-id`). The question is bound to the job's id, not to a row: it closes by
//! itself when that job leaves the list or reaches an end state and when the window switches
//! to another coordinator, so a stale question can never cancel a different job. A waiting
//! job has no work to lose and is cancelled at once.

use crate::{
    control::backend::{CoordinatorBackend, CoordinatorStatus, JobId},
    gui::{
        app::{ActiveBackend, AppWindow, JobRowData, JobsState, ShellState},
        pages,
        util::{
            action::{ActionAnswer, run_action},
            rows::sync_rows,
            shown::ShownCoordinator,
            text::{
                ago_at, coordinator_now, dimensions_text, percent_text, sentence_case, size_text,
            },
            timer,
        },
    },
};
use pleochroma_net::admin::status::{JobState, JobStatus, JobsSummary};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

/// `JobsState.filter` value: running jobs only (0 is All).
const FILTER_RUNNING: i32 = 1;
/// Queued jobs only.
const FILTER_QUEUED: i32 = 2;
/// Finished jobs only.
const FILTER_DONE: i32 = 3;
/// Failed jobs only.
const FILTER_FAILED: i32 = 4;

/// `JobRowData.state` of a waiting job.
const ROW_QUEUED: i32 = 0;
/// A running job.
const ROW_RUNNING: i32 = 1;
/// A finished job.
const ROW_DONE: i32 = 2;
/// A failed job.
const ROW_FAILED: i32 = 3;
/// A cancelled job.
const ROW_CANCELLED: i32 = 4;

thread_local! {
    /// The coordinator the page showed at its last refresh.
    static SHOWN: RefCell<ShownCoordinator> = const { RefCell::new(ShownCoordinator::new()) };
}

/// Connects the Jobs page of `window` to `backend`: shows the current jobs at once, refreshes
/// them every second, and wires the filter, Cancel, Delete and Open jobs folder.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<JobsState>();
    // The jobs matching the filter, and the running jobs.
    let jobs = Rc::new(VecModel::<JobRowData>::default());
    let running = Rc::new(VecModel::<JobRowData>::default());
    state.set_jobs(ModelRc::from(Rc::clone(&jobs)));
    state.set_running(ModelRc::from(Rc::clone(&running)));

    state.on_filter_changed({
        let weak = window.as_weak();
        let backend = backend.clone();
        let (jobs, running) = (Rc::clone(&jobs), Rc::clone(&running));
        move |filter| {
            if let Some(window) = weak.upgrade() {
                window.global::<JobsState>().set_filter(filter);
                if !timer::refresh_now() {
                    refresh(&window, &backend, &jobs, &running);
                }
            }
        }
    });
    state.on_cancel({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |id| cancel_requested(&weak, &backend, id.as_str())
    });
    state.on_cancel_confirmed({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |id| cancel_confirmed(&weak, &backend, id.as_str())
    });
    state.on_delete({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |id| start_job_action(&weak, &backend, "jobs-delete-job", id.as_str(), delete_job)
    });
    state.on_open_folder({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            // The folder is on the coordinator's own computer: a remote one is not opened here.
            let remote = weak
                .upgrade()
                .is_none_or(|window| window.global::<ShellState>().get_remote());
            if remote {
                return;
            }
            let folder = backend.get().status().jobs_summary.folder;
            if !folder.is_empty() {
                let dir = std::path::Path::new(&folder);
                crate::gui::util::open_folder(dir);
            }
        }
    });

    refresh(window, backend, &jobs, &running);
    // The one status feed hands the page a snapshot, and only while the page is shown.
    let weak = window.as_weak();
    let backend = backend.clone();
    timer::register_page(
        pages::JOBS,
        Rc::new(move |status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                refresh_with(&window, &backend, status, &jobs, &running);
            }
        }),
    );
}

/// Cancels `job` on `backend`.
fn cancel_job(backend: &dyn CoordinatorBackend, job: JobId) -> Result<(), String> {
    backend.cancel_job(job)
}

/// Deletes `job` on `backend`.
fn delete_job(backend: &dyn CoordinatorBackend, job: JobId) -> Result<(), String> {
    backend.delete_job(job)
}

/// Whether Cancel on a row in `state` asks first: a running job holds rendered work that a
/// cancel throws away, a waiting job holds none.
const fn asks_before_cancel(state: i32) -> bool {
    state == ROW_RUNNING
}

/// The row of job `id` on the page (the running list first, then the filtered one).
fn find_row(state: &JobsState<'_>, id: &str) -> Option<JobRowData> {
    let (running, jobs) = (state.get_running(), state.get_jobs());
    running.iter().chain(jobs.iter()).find(|row| row.id == id)
}

/// The owner pressed Cancel on job `id`: a waiting job is cancelled at once, a running one
/// raises the question first.
fn cancel_requested(weak: &slint::Weak<AppWindow>, backend: &ActiveBackend, id: &str) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let state = window.global::<JobsState>();
    match find_row(&state, id) {
        Some(row) if asks_before_cancel(row.state) => {
            state.set_cancel_name(row.label);
            state.set_cancel_id(SharedString::from(id));
        }
        _ => start_job_action(weak, backend, "jobs-cancel-job", id, cancel_job),
    }
}

/// The owner confirmed the question for job `id`: it is cancelled only if it is still running.
fn cancel_confirmed(weak: &slint::Weak<AppWindow>, backend: &ActiveBackend, id: &str) {
    let running = {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let state = window.global::<JobsState>();
        state.set_cancel_id(SharedString::new());
        find_row(&state, id).is_some_and(|row| row.state == ROW_RUNNING)
    };
    if running {
        start_job_action(weak, backend, "jobs-cancel-job", id, cancel_job);
    }
}

/// Runs `action` for job `id` on the coordinator that is shown, off the UI thread, and shows
/// the outcome when it arrives (or drops it when the owner switched coordinator meanwhile).
fn start_job_action(
    weak: &slint::Weak<AppWindow>,
    backend: &ActiveBackend,
    thread: &'static str,
    id: &str,
    action: fn(&dyn CoordinatorBackend, JobId) -> Result<(), String>,
) {
    let job = match parse_id(id) {
        Ok(job) => job,
        Err(reason) => {
            if let Some(window) = weak.upgrade() {
                window
                    .global::<JobsState>()
                    .set_error(SharedString::from(reason));
            }
            return;
        }
    };
    let target = weak
        .upgrade()
        .and_then(|window| find_row(&window.global::<JobsState>(), id))
        .map_or_else(String::new, |row| row.label.to_string());
    let active = backend.clone();
    run_action(
        weak,
        backend,
        thread,
        target,
        move |b| action(b, job),
        move |window, answer| finish_action(window, &active, &answer),
    );
}

/// Shows the outcome of Cancel or Delete: an error in plain words, or none, and the new list
/// at once. An answer from another coordinator than the one shown now is not shown.
fn finish_action(window: &AppWindow, active: &ActiveBackend, answer: &ActionAnswer) {
    let Some(text) = answer.text_for(active) else {
        return;
    };
    let state = window.global::<JobsState>();
    state.set_error(SharedString::from(text));
    // The row models are the ones `wire` put into the page.
    let (jobs, running) = (state.get_jobs(), state.get_running());
    // The feed takes the new snapshot off the UI thread; without a feed (a test window) the
    // page reads it itself.
    if !timer::refresh_now()
        && let (Some(jobs), Some(running)) = (
            jobs.as_any().downcast_ref::<VecModel<JobRowData>>(),
            running.as_any().downcast_ref::<VecModel<JobRowData>>(),
        )
    {
        refresh(window, active, jobs, running);
    }
}

/// Parses the 32-character hex job id a row carries.
fn parse_id(hex: &str) -> Result<JobId, String> {
    JobId::from_hex(hex).ok_or_else(|| "That job's id is not valid.".to_string())
}

/// Whether the question about job `id` still holds: that job is in `running` and running.
fn question_holds(id: &str, running: &[JobRowData]) -> bool {
    running
        .iter()
        .any(|row| row.id == id && row.state == ROW_RUNNING)
}

/// Reads the status and permissions and updates the page state and rows.
fn refresh(
    window: &AppWindow,
    backend: &ActiveBackend,
    jobs: &VecModel<JobRowData>,
    running_jobs: &VecModel<JobRowData>,
) {
    let status = backend.get().status();
    refresh_with(window, backend, &status, jobs, running_jobs);
}

/// [`refresh`] with a status the one feed (or the caller) already took.
fn refresh_with(
    window: &AppWindow,
    backend: &ActiveBackend,
    status: &CoordinatorStatus,
    jobs: &VecModel<JobRowData>,
    running_jobs: &VecModel<JobRowData>,
) {
    let backend = backend.get();
    let caps = backend.capabilities();
    let now = coordinator_now(status.now);

    let state = window.global::<JobsState>();
    if SHOWN.with(|shown| shown.borrow_mut().changed(&backend)) {
        // Another coordinator: an old error or question is not about this one.
        state.set_error(SharedString::new());
        state.set_cancel_id(SharedString::new());
    }
    let filter = state.get_filter();
    let ordered = ordered_jobs(&status.jobs);
    let count = |keep: fn(JobState) -> bool| {
        i32::try_from(ordered.iter().filter(|job| keep(job.state)).count()).unwrap_or(i32::MAX)
    };
    state.set_count_all(i32::try_from(ordered.len()).unwrap_or(i32::MAX));
    state.set_count_running(count(|s| s == JobState::Running));
    state.set_count_queued(count(|s| s == JobState::Queued));
    state.set_count_done(count(|s| s == JobState::Done));
    state.set_count_failed(count(|s| s == JobState::Failed));

    let rows: Vec<JobRowData> = ordered
        .iter()
        .filter(|job| matches_filter(filter, job.state))
        .map(|job| row_for(job, now))
        .collect();
    let running: Vec<JobRowData> = ordered
        .iter()
        .filter(|job| job.state == JobState::Running)
        .map(|job| row_for(job, now))
        .collect();

    // The question closes when its job is no longer running (finished, cancelled, gone).
    let asked = state.get_cancel_id();
    if !asked.is_empty() && !question_holds(asked.as_str(), &running) {
        state.set_cancel_id(SharedString::new());
    }

    state.set_storage_text(storage_text(&status.jobs_summary).into());
    state.set_has_folder(!status.jobs_summary.folder.is_empty());
    state.set_can_cancel(caps.cancel_jobs());
    state.set_can_delete(caps.delete_jobs());
    state.set_denied_reason(if caps.cancel_jobs() && caps.delete_jobs() {
        SharedString::new()
    } else {
        caps.denied_reason().into()
    });
    sync_rows(jobs, rows, |row| row.id.clone());
    sync_rows(running_jobs, running, |row| row.id.clone());
}

/// The jobs in display order: running, then queued (oldest first, the queue order), then the
/// finished ones, newest first.
fn ordered_jobs(jobs: &[JobStatus]) -> Vec<&JobStatus> {
    let rank = |state: JobState| match state {
        JobState::Running => 0,
        JobState::Queued => 1,
        JobState::Done | JobState::Failed | JobState::Cancelled => 2,
    };
    let mut ordered: Vec<&JobStatus> = jobs.iter().collect();
    ordered.sort_by(|a, b| {
        rank(a.state).cmp(&rank(b.state)).then_with(|| {
            if a.state.is_terminal() {
                b.created.cmp(&a.created)
            } else {
                a.created.cmp(&b.created)
            }
        })
    });
    ordered
}

/// Whether a job in `state` belongs under `filter`. Cancelled jobs show only under All.
fn matches_filter(filter: i32, state: JobState) -> bool {
    match filter {
        FILTER_RUNNING => state == JobState::Running,
        FILTER_QUEUED => state == JobState::Queued,
        FILTER_DONE => state == JobState::Done,
        FILTER_FAILED => state == JobState::Failed,
        _ => true,
    }
}

/// One table row for `job`.
fn row_for(job: &JobStatus, now: u64) -> JobRowData {
    let label = if job.label.is_empty() {
        "Untitled render".to_string()
    } else {
        job.label.clone()
    };
    // A finished job's note says what its picture leaves out; a failed or cancelled job's says why.
    let note_shown = job.state.is_terminal() && !job.note.is_empty();
    let detail = if note_shown {
        job.note.clone()
    } else {
        job.design_name.clone()
    };
    let (state, state_text) = match job.state {
        JobState::Queued => (ROW_QUEUED, "Queued"),
        JobState::Running => (ROW_RUNNING, "Running"),
        JobState::Done => (ROW_DONE, "Done"),
        JobState::Failed => (ROW_FAILED, "Failed"),
        JobState::Cancelled => (ROW_CANCELLED, "Cancelled"),
    };
    let progress = if job.state == JobState::Done {
        1.0
    } else {
        job.progress.clamp(0.0, 1.0)
    };
    // One rounding rule for the whole window: only a finished job reads 100 %.
    let progress_text = if job.state == JobState::Queued {
        "waiting".to_string()
    } else {
        percent_text(progress, job.state == JobState::Done)
    };
    JobRowData {
        id: job.id.to_hex().into(),
        owner: job.owner.clone().into(),
        label: label.into(),
        detail: detail.into(),
        detail_bad: note_shown && job.state == JobState::Failed,
        size: dimensions_text(job.width, job.height).into(),
        samples: samples_text(job.samples_done, job.samples_total).into(),
        state,
        state_text: state_text.into(),
        progress,
        progress_text: progress_text.into(),
        created: sentence_case(&ago_at(now, job.created)).into(),
        finished: match job.finished {
            Some(at) if job.state.is_terminal() => format!("Finished {}", ago_at(now, at)).into(),
            _ => SharedString::new(),
        },
        route: job.route.clone().into(),
        can_cancel: matches!(job.state, JobState::Queued | JobState::Running),
        can_delete: job.state.is_terminal(),
    }
}

/// "645 / 1024" samples per pixel.
fn samples_text(done: u32, total: u32) -> String {
    format!("{done} / {total}")
}

/// How long results are kept: whole days from one day up, hours (rounded up) below one day, so a
/// retention under 24 hours never reads "0 days".
fn kept_text(summary: &JobsSummary) -> String {
    match (summary.retention_secs, summary.retention_days) {
        (Some(secs), _) if secs < 86_400 => match secs.div_ceil(3600).max(1) {
            1 => "Results are kept 1 hour".to_string(),
            hours => format!("Results are kept {hours} hours"),
        },
        (_, Some(1)) => "Results are kept 1 day".to_string(),
        (_, Some(days)) => format!("Results are kept {days} days"),
        (Some(secs), None) => format!("Results are kept {} days", secs / 86_400),
        (None, None) => "Results are kept until you delete them".to_string(),
    }
}

/// The storage line: "Results are kept 7 days · 4 of 256 jobs · 412 MB of 8.0 GB".
fn storage_text(summary: &JobsSummary) -> String {
    let kept = kept_text(summary);
    let jobs = if summary.max_jobs > 0 {
        format!("{} of {} jobs", summary.stored, summary.max_jobs)
    } else if summary.stored == 1 {
        "1 job".to_string()
    } else {
        format!("{} jobs", summary.stored)
    };
    let used = summary.limit_bytes.map_or_else(
        || format!("{} used", size_text(summary.used_bytes)),
        |limit| format!("{} of {}", size_text(summary.used_bytes), size_text(limit)),
    );
    format!("{kept} \u{b7} {jobs} \u{b7} {used}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(state: JobState, created: u64) -> JobStatus {
        JobStatus {
            id: JobId([created.to_le_bytes()[0]; 16]),
            owner: "Niklas's S23".to_string(),
            owner_fingerprint: String::new(),
            state,
            progress: 0.41,
            samples_done: 840,
            samples_total: 2048,
            width: 4096,
            height: 2304,
            label: "Final render".to_string(),
            design_name: "Ring".to_string(),
            route: String::new(),
            created,
            finished: None,
            result_len: None,
            note: String::new(),
        }
    }

    #[test]
    fn jobs_are_ordered_running_queued_then_newest_finished() {
        let jobs = vec![
            job(JobState::Done, 10),
            job(JobState::Queued, 30),
            job(JobState::Running, 20),
            job(JobState::Failed, 40),
            job(JobState::Queued, 25),
        ];
        let order: Vec<u64> = ordered_jobs(&jobs).iter().map(|j| j.created).collect();
        assert_eq!(order, vec![20, 25, 30, 40, 10]);
    }

    #[test]
    fn filters_pick_their_states() {
        assert!(matches_filter(0, JobState::Cancelled));
        assert!(matches_filter(FILTER_RUNNING, JobState::Running));
        assert!(!matches_filter(FILTER_RUNNING, JobState::Queued));
        assert!(matches_filter(FILTER_QUEUED, JobState::Queued));
        assert!(matches_filter(FILTER_DONE, JobState::Done));
        assert!(matches_filter(FILTER_FAILED, JobState::Failed));
        assert!(!matches_filter(FILTER_FAILED, JobState::Cancelled));
    }

    // The shared rule of the window: a percentage reads "45 %" with a space; the old
    // page copy wrote "41%". The shared rule is the decided one, so the expectation moved.
    #[test]
    fn rows_say_what_can_be_done() {
        let running = row_for(&job(JobState::Running, 5), 100);
        assert!(running.can_cancel && !running.can_delete);
        assert_eq!(running.progress_text.as_str(), "41 %");
        assert_eq!(running.size.as_str(), "4096 \u{d7} 2304");
        assert_eq!(running.samples.as_str(), "840 / 2048");

        let queued = row_for(&job(JobState::Queued, 5), 100);
        assert!(queued.can_cancel);
        assert_eq!(queued.progress_text.as_str(), "waiting");

        let mut failed = job(JobState::Failed, 5);
        failed.note = "The graphics card ran out of memory".to_string();
        failed.finished = Some(90);
        let failed = row_for(&failed, 100);
        assert!(failed.can_delete && !failed.can_cancel && failed.detail_bad);
        assert_eq!(
            failed.detail.as_str(),
            "The graphics card ran out of memory"
        );
        assert_eq!(failed.finished.as_str(), "Finished just now");

        let done = row_for(&job(JobState::Done, 5), 100);
        assert_eq!(done.progress_text.as_str(), "100 %");
        assert_eq!(done.detail.as_str(), "Ring");
    }

    /// The Ray-Traced notice reaches this front end: the job list shows the note of a
    /// finished job, and the design name when there is none.
    #[test]
    fn the_worker_job_list_shows_the_note_of_a_finished_job() {
        let mut done = job(JobState::Done, 5);
        done.note = "Ray-Traced leaves out: edge rounding".to_string();
        let row = row_for(&done, 100);
        assert!(row.detail.as_str().contains(&done.note), "{}", row.detail);
        assert!(!row.detail_bad, "a notice is not an error");
        done.note.clear();
        assert_eq!(row_for(&done, 100).detail.as_str(), "Ring");
    }

    // The percentage comes from the shared helper, so a running job never reads 100 %.
    #[test]
    fn a_running_job_never_shows_a_finished_looking_percentage() {
        let mut nearly = job(JobState::Running, 5);
        nearly.progress = 0.9996;
        assert_eq!(row_for(&nearly, 100).progress_text.as_str(), "99 %");
        nearly.progress = 7.0;
        assert_eq!(row_for(&nearly, 100).progress_text.as_str(), "99 %");
        nearly.progress = -1.0;
        assert_eq!(row_for(&nearly, 100).progress_text.as_str(), "0 %");
    }

    #[test]
    fn times_are_relative() {
        let created = |now: u64, then: u64| row_for(&job(JobState::Queued, then), now).created;
        assert_eq!(created(1_000, 990).as_str(), "Just now");
        assert_eq!(created(1_000, 1_000 - 12 * 60).as_str(), "12 min ago");
        assert_eq!(created(100_000, 100_000 - 3 * 3600).as_str(), "3 h ago");
        assert_eq!(created(200_000, 200_000 - 30 * 3600).as_str(), "Yesterday");
        assert_eq!(
            created(1_000_000, 1_000_000 - 4 * 86_400).as_str(),
            "4 days ago"
        );
    }

    // The sizes come from the shared helper: below 10 of a unit one decimal, so "2.0 KB".
    #[test]
    fn storage_line_reads_in_plain_words() {
        let summary = JobsSummary {
            retention_days: Some(7),
            retention_secs: Some(7 * 86_400),
            max_active_per_owner: 4,
            stored: 4,
            max_jobs: 256,
            used_bytes: 412 * 1024 * 1024,
            limit_bytes: Some(8 * 1024 * 1024 * 1024),
            folder: String::new(),
        };
        assert_eq!(
            storage_text(&summary),
            "Results are kept 7 days \u{b7} 4 of 256 jobs \u{b7} 412 MB of 8.0 GB"
        );
        let open_ended = JobsSummary {
            retention_days: None,
            retention_secs: None,
            max_active_per_owner: 0,
            stored: 1,
            max_jobs: 0,
            used_bytes: 2048,
            limit_bytes: None,
            folder: String::new(),
        };
        assert_eq!(
            storage_text(&open_ended),
            "Results are kept until you delete them \u{b7} 1 job \u{b7} 2.0 KB used"
        );
    }

    #[test]
    fn a_retention_under_one_day_reads_in_hours_not_zero_days() {
        let mut summary = JobsSummary {
            retention_days: Some(0),
            retention_secs: Some(3600),
            max_active_per_owner: 4,
            stored: 0,
            max_jobs: 256,
            used_bytes: 0,
            limit_bytes: None,
            folder: String::new(),
        };
        let text = storage_text(&summary);
        assert!(text.starts_with("Results are kept 1 hour \u{b7}"), "{text}");
        assert!(!text.contains("0 days"), "{text}");
        summary.retention_secs = Some(5 * 3600 + 1);
        assert!(storage_text(&summary).starts_with("Results are kept 6 hours "));
        summary.retention_secs = Some(86_400);
        summary.retention_days = Some(1);
        assert!(storage_text(&summary).starts_with("Results are kept 1 day "));
    }

    /// The texts the lossy casts made are pinned: a percentage of a row and sizes in
    /// gigabytes. Fails when either is rounded another way.
    #[test]
    fn percent_and_gigabytes_are_pinned() {
        let mut half = job(JobState::Running, 5);
        half.progress = 0.506;
        assert_eq!(row_for(&half, 100).progress_text.as_str(), "51 %");
        let summary = JobsSummary {
            retention_days: None,
            retention_secs: None,
            max_active_per_owner: 0,
            stored: 2,
            max_jobs: 0,
            used_bytes: 1_610_612_736,
            limit_bytes: Some(12 * 1024 * 1024 * 1024),
            folder: String::new(),
        };
        let line = storage_text(&summary);
        assert!(line.ends_with("1.5 GB of 12 GB"), "{line}");
    }

    #[test]
    fn a_bad_id_is_an_error_not_a_panic() {
        assert!(parse_id("abcd").is_err());
        assert!(parse_id(&"ab".repeat(16)).is_ok());
    }

    // Only a running job asks first; a waiting job (no work to lose) is cancelled
    // at once, and so is a row in any other state.
    #[test]
    fn only_a_running_job_asks_before_it_is_cancelled() {
        assert!(asks_before_cancel(
            row_for(&job(JobState::Running, 1), 9).state
        ));
        for state in [
            JobState::Queued,
            JobState::Done,
            JobState::Failed,
            JobState::Cancelled,
        ] {
            assert!(
                !asks_before_cancel(row_for(&job(state, 1), 9).state),
                "{state:?} must not ask"
            );
        }
    }

    // The question is about one job id; it holds only while that job is running.
    #[test]
    fn the_question_holds_only_while_its_job_runs() {
        let running = row_for(&job(JobState::Running, 1), 9);
        let other = row_for(&job(JobState::Running, 2), 9);
        let id = running.id.to_string();
        assert!(question_holds(&id, &[other.clone(), running.clone()]));
        assert!(!question_holds(&id, &[other]), "the job left the list");
        let mut finished = running;
        finished.state = ROW_DONE;
        assert!(!question_holds(&id, &[finished]), "the job ended");
        assert!(!question_holds("", &[]));
    }
}
