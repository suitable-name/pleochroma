//! Own a job until rendering stops and its last database write completes.

use super::{plan::after_finish, unix_now};
use crate::gui::render_jobs::convert::vault_state;
use anyhow::Result;
use pleochroma_render_jobs::{
    JobOutcome,
    state::{APP_CLOSING_NOTE, INTERRUPTED_NOTE, StopReason, StopRequest},
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobClaim, RenderJobEnd, RenderJobState, UpdatedJob},
    model::render_job::RenderJob,
};
use rusqlite::{Error, ErrorCode};
use std::{
    collections::HashSet,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

type MemoryClaim = (usize, i64);

static MEMORY_CLAIMS: LazyLock<Mutex<HashSet<MemoryClaim>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(in crate::gui::render_jobs) struct JobClaim {
    _file: RenderJobClaim,
    memory: Option<MemoryClaim>,
}

impl Drop for JobClaim {
    fn drop(&mut self) {
        if let Some(key) = self.memory {
            MEMORY_CLAIMS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&key);
        }
    }
}

pub(in crate::gui::render_jobs) fn claim_job(db: &Database, id: i64) -> Result<Option<JobClaim>> {
    let Some(file) = db.claim_render_job(id)? else {
        return Ok(None);
    };
    // These vaults have no OS lock. Controllers sharing the same live Database need a
    // process-local claim with the same lifetime as the worker's file-backed claim.
    let memory = db
        .path()
        .is_none()
        .then(|| (std::ptr::from_ref(db).addr(), id));
    if let Some(key) = memory
        && !MEMORY_CLAIMS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key)
    {
        return Ok(None);
    }
    Ok(Some(JobClaim {
        _file: file,
        memory,
    }))
}

pub(super) enum ClaimedRow {
    Held,
    Missing,
    Acquired(JobClaim, Box<RenderJob>),
}

pub(super) fn claim_row(db: &Database, id: i64) -> Result<ClaimedRow> {
    let Some(claim) = claim_job(db, id)? else {
        return Ok(ClaimedRow::Held);
    };
    Ok(db.get_render_job(id)?.map_or(ClaimedRow::Missing, |row| {
        ClaimedRow::Acquired(claim, Box::new(row))
    }))
}

/// When abandoned runs are looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// The start of the program.
    AtStart,
    /// While it runs.
    WhileRunning,
}

/// Whether a row whose claim was granted may be paused: at the start always, later only on a
/// drive whose locks keep others out, where a granted claim means that nobody renders it.
fn may_pause(look: Look, excludes: impl FnOnce() -> Result<bool>) -> Result<bool> {
    match look {
        Look::AtStart => Ok(true),
        Look::WhileRunning => excludes(),
    }
}

/// Pauses the running jobs that nobody holds and says how many.
pub(super) fn recover_abandoned(db: &Database, look: Look) -> Result<usize> {
    let mut paused = 0;
    let mut asked = false;
    for meta in db
        .list_render_jobs()?
        .into_iter()
        .filter(|meta| meta.state == RenderJobState::Running)
    {
        let ClaimedRow::Acquired(_claim, row) = claim_row(db, meta.job_id)? else {
            continue;
        };
        if row.meta.state != RenderJobState::Running {
            continue;
        }
        if !asked {
            if !may_pause(look, || db.render_job_claims_exclude())? {
                return Ok(0);
            }
            asked = true;
        }
        let end = RenderJobEnd {
            state: RenderJobState::Paused,
            frames_done: row.meta.frames_done,
            error: Some(INTERRUPTED_NOTE),
            result: None,
        };
        let expected = ExpectedRow::from_meta(&row.meta);
        if db.end_render_job_run(row.meta.job_id, &expected, &end, unix_now())? {
            paused += 1;
        }
    }
    Ok(paused)
}

pub(super) fn rewrite_state(
    db: &Database,
    row: RenderJob,
    state: RenderJobState,
    reset_progress: bool,
    now: i64,
) -> Result<bool> {
    let expected = ExpectedRow::from_meta(&row.meta);
    let updated = UpdatedJob {
        label: row.meta.label,
        summary: row.meta.summary,
        output_path: row.meta.output_path,
        frames_total: row.meta.frames_total,
        snapshot_version: row.snapshot_version,
        snapshot: row.snapshot,
        new_state: Some(state),
        reset_progress,
    };
    db.update_render_job_at(row.meta.job_id, &expected, &updated, now)
}

/// Whether waiting can help: another process writes, or the drive has a passing problem.
fn is_passing(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Error>(),
        Some(Error::SqliteFailure(code, _))
            if matches!(
                code.code,
                ErrorCode::DatabaseBusy
                    | ErrorCode::DatabaseLocked
                    | ErrorCode::DiskFull
                    | ErrorCode::SystemIoFailure
                    | ErrorCode::CannotOpen
            )
    )
}

/// Writes the end of a run, as often as it takes.
///
/// `wait(n)` pauses after the n-th failure and answers whether to go on; after `false` one
/// last try is made. An answer, `Ok(false)` included, and an error that waiting cannot cure
/// end it at once.
pub(super) fn store_outcome(
    mut write: impl FnMut() -> Result<bool>,
    mut wait: impl FnMut(u32) -> bool,
) -> Result<bool> {
    let mut failures = 0_u32;
    loop {
        match write() {
            Err(error) if is_passing(&error) => {
                failures = failures.saturating_add(1);
                if !wait(failures) {
                    return write();
                }
            }
            answer => return answer,
        }
    }
}

struct OwnedState {
    expected: Option<ExpectedRow>,
}

/// A run of one job: its claim, the row it writes over, and what was asked of it.
///
/// Lock order: the library, then `state`. `stop` is taken alone.
pub(super) struct RunOwner {
    pub(super) id: i64,
    pub(super) label: String,
    frames_total: u32,
    pub(super) cancel: AtomicBool,
    state: Mutex<OwnedState>,
    stop: Mutex<StopRequest>,
    db: Arc<Mutex<Database>>,
    _claim: JobClaim,
}

impl RunOwner {
    /// Marks the row as running. `db` takes the first write, so a caller that holds the
    /// library does not lock it again; `library` is what the render thread writes to.
    pub(super) fn new(
        db: &Database,
        library: Arc<Mutex<Database>>,
        claim: JobClaim,
        row: RenderJob,
    ) -> Result<Self> {
        anyhow::ensure!(
            row.meta.state == RenderJobState::Queued,
            "The render job is not queued"
        );
        let mut expected = ExpectedRow::from_meta(&row.meta);
        // Reserve the start, an optional app-close checkpoint and the final outcome.
        anyhow::ensure!(
            expected.revision <= u32::MAX - 3,
            "The job revision is exhausted"
        );
        expected.revision += 1;
        expected.state = RenderJobState::Running;
        let id = row.meta.job_id;
        let label = row.meta.label.clone();
        let frames_total = row.meta.frames_total;
        let changed = rewrite_state(db, row, RenderJobState::Running, false, unix_now())?;
        anyhow::ensure!(changed, "The job changed before it could be started");
        Ok(Self {
            id,
            label,
            frames_total,
            cancel: AtomicBool::new(false),
            state: Mutex::new(OwnedState {
                expected: Some(expected),
            }),
            stop: Mutex::new(StopRequest::default()),
            db: library,
            _claim: claim,
        })
    }

    fn state(&self) -> MutexGuard<'_, OwnedState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn asked(&self) -> MutexGuard<'_, StopRequest> {
        self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Everything that was asked of this run.
    pub(super) fn stop_request(&self) -> StopRequest {
        *self.asked()
    }

    /// Asks the run to stop. It takes no lock that is held during a library write.
    pub(super) fn request_stop(&self, reason: StopReason) {
        let mut stop = self.asked();
        *stop = stop.with(reason);
        drop(stop);
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Writes the row of a run that a closing program interrupts. It waits for the library.
    pub(super) fn store_closing_state(&self) {
        let library = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.state();
        let Some(expected) = state.expected.clone() else {
            return;
        };
        if expected.state != RenderJobState::Running {
            return;
        }
        let (left, note) = if self.stop_request().cancels() {
            (RenderJobState::Cancelled, None)
        } else {
            (RenderJobState::Paused, Some(APP_CLOSING_NOTE))
        };
        let end = RenderJobEnd {
            state: left,
            frames_done: expected.frames_done,
            error: note,
            result: None,
        };
        let written = library.end_render_job_run(self.id, &expected, &end, unix_now());
        drop(library);
        match written {
            Ok(true) => {
                // The owner can still record a result that finished before cancellation.
                state.expected = Some(ExpectedRow {
                    state: left,
                    revision: expected.revision + 1,
                    ..expected
                });
            }
            Ok(false) => state.expected = None,
            Err(error) => tracing::warn!(
                "Render job {} could not be stored on close: {error:#}",
                self.id
            ),
        }
        drop(state);
    }

    pub(super) fn record_frame(&self, frames: u32) -> Result<bool> {
        let library = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.state();
        let Some(cursor) = state.expected.as_mut() else {
            return Ok(false);
        };
        let written = library.record_render_job_frame(self.id, cursor, frames, unix_now())?;
        drop(library);
        if written {
            cursor.frames_done = frames;
            return Ok(true);
        }
        state.expected = None;
        drop(state);
        self.cancel.store(true, Ordering::Relaxed);
        Ok(false)
    }

    /// Waits before the end of the run is written again; `false` at once when the program
    /// closes, so one last try is made.
    pub(super) fn wait_for_library(&self) -> bool {
        for _ in 0..20 {
            if self.stop_request().closing() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }

    pub(super) fn finish(&self, outcome: &JobOutcome) -> Result<bool> {
        let library = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        self.finish_on(&library, outcome)
    }

    /// [`Self::finish`] for a caller that holds the library already.
    pub(super) fn finish_on(&self, library: &Database, outcome: &JobOutcome) -> Result<bool> {
        let mut state = self.state();
        let plan = after_finish(outcome, self.stop_request(), false, self.frames_total);
        // Without a cursor `finish_write` stores nothing, so the 0 is never written.
        let kept = state.expected.as_ref().map_or(0, |row| row.frames_done);
        let result = self.finish_write(
            library,
            &mut state,
            &RenderJobEnd {
                state: vault_state(plan.new_state),
                frames_done: plan.frames_done.unwrap_or(kept),
                error: plan.error_text.as_deref(),
                result: plan.result_path.as_deref(),
            },
        );
        drop(state);
        result
    }

    fn finish_write(
        &self,
        library: &Database,
        state: &mut OwnedState,
        end: &RenderJobEnd<'_>,
    ) -> Result<bool> {
        let Some(expected) = &state.expected else {
            return Ok(false);
        };
        let wrote = library.end_render_job_run(self.id, expected, end, unix_now())?;
        state.expected = None;
        Ok(wrote)
    }

    pub(super) const fn frames_total(&self) -> u32 {
        self.frames_total
    }
}

#[cfg(test)]
mod tests {
    use super::super::ownership_tests::{external_edit, outcome, queue, row, start, vaults};
    use super::*;
    use anyhow::Context as _;
    use pleochroma_render_jobs::FailureKind;
    use rusqlite::ffi;
    use std::sync::mpsc;

    fn sqlite(code: std::ffi::c_int) -> anyhow::Error {
        Error::SqliteFailure(ffi::Error::new(code), None).into()
    }

    #[test]
    fn only_a_passing_problem_is_waited_for() {
        let passing = [
            ffi::SQLITE_BUSY,
            ffi::SQLITE_LOCKED,
            ffi::SQLITE_FULL,
            ffi::SQLITE_IOERR,
            ffi::SQLITE_CANTOPEN,
        ];
        for code in passing {
            assert!(is_passing(&sqlite(code)), "{code}");
            let wrapped = Err::<(), _>(sqlite(code))
                .context("Failed to end render job 1")
                .expect_err("an error");
            assert!(is_passing(&wrapped), "{code}");
        }
        for code in [
            ffi::SQLITE_CONSTRAINT,
            ffi::SQLITE_CORRUPT,
            ffi::SQLITE_READONLY,
        ] {
            assert!(!is_passing(&sqlite(code)), "{code}");
        }
        assert!(!is_passing(&anyhow::anyhow!("The job revision is exhausted")));

        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        let id = queue(&b, "picture");
        let (owner, _) = start(&a, id).expect("start").expect("owner");
        owner.request_stop(StopReason::AppClosing);
        assert!(!owner.wait_for_library());
    }

    #[test]
    fn an_end_inside_a_library_job_needs_no_second_lock() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        let id = queue(&b, "picture");
        let (owner, _) = start(&a, id).expect("start").expect("owner");
        let library = a.db.lock().unwrap_or_else(PoisonError::into_inner);
        let failed = JobOutcome::Failed {
            kind: FailureKind::Render,
            message: "no thread".into(),
            frames_done: None,
        };
        assert!(owner.finish_on(&library, &failed).expect("store"));
        drop(library);
        let stored = row(&b, id).meta;
        assert_eq!(stored.state, RenderJobState::Failed);
        assert_eq!(stored.error_text.as_deref(), Some("no thread"));
        assert!(!owner.finish(&outcome()).expect("ended"));
    }

    #[test]
    fn a_drive_without_locks_is_not_searched_while_the_program_runs() {
        let at_start = may_pause(Look::AtStart, || panic!("not asked"));
        assert!(at_start.expect("start"));
        assert!(may_pause(Look::WhileRunning, || Ok(true)).expect("locks"));
        assert!(!may_pause(Look::WhileRunning, || Ok(false)).expect("no locks"));
        assert!(may_pause(Look::WhileRunning, || Err(anyhow::anyhow!("drive"))).is_err());
    }

    #[test]
    fn a_stop_does_not_wait_for_the_rows_lock() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        let id = queue(&b, "picture");
        let (owner, _) = start(&a, id).expect("start").expect("owner");
        let library = a.db.lock().unwrap_or_else(PoisonError::into_inner);
        let held = owner.state();
        let (send, receive) = mpsc::channel();
        let arrived = std::thread::scope(|scope| {
            scope.spawn(|| {
                owner.request_stop(StopReason::Pause);
                owner.request_stop(StopReason::Cancel);
                owner.request_stop(StopReason::AppClosing);
                let _ = send.send(owner.stop_request());
            });
            let arrived = receive.recv_timeout(Duration::from_secs(60));
            drop(held);
            drop(library);
            arrived
        });
        let asked = arrived.expect("a stop answers while the row and the library are held");
        assert!(asked.is_asked() && asked.cancels() && asked.closing());
        assert!(owner.cancel.load(Ordering::Relaxed));
        assert_eq!(row(&b, id).meta.state, RenderJobState::Running);
    }

    #[test]
    fn a_closing_run_that_lost_its_row_writes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());

        let changed = queue(&b, "changed");
        let (lost, _) = start(&a, changed).expect("start").expect("owner");
        external_edit(&b, changed, None, false);
        lost.request_stop(StopReason::AppClosing);
        lost.store_closing_state();
        assert!(!lost.finish(&outcome()).expect("finish"));
        let kept = row(&b, changed).meta;
        assert_eq!(kept.label, "second window");
        assert_eq!(kept.state, RenderJobState::Running);

        let ended = queue(&b, "ended");
        let (finished, _) = start(&a, ended).expect("start").expect("owner");
        assert!(finished.finish(&outcome()).expect("finish"));
        finished.store_closing_state();
        assert_eq!(row(&b, ended).meta.state, RenderJobState::Done);

        let twice = queue(&b, "twice");
        let (closing, _) = start(&a, twice).expect("start").expect("owner");
        let before = row(&b, twice).meta.revision;
        closing.store_closing_state();
        closing.store_closing_state();
        let paused = row(&b, twice).meta;
        assert_eq!(paused.state, RenderJobState::Paused);
        assert_eq!(paused.revision, before + 1);
    }
}
