//! The exclusion thread: reads and writes of the designs excluded from the planner, one job
//! at a time, in the order they were asked for, off the UI thread.
//!
//! A write takes the library database lock, which a batch may be using, and a restore of
//! many designs is one transaction; either on the UI thread would freeze the window, at the
//! moment it opens or the moment a pill is clicked. A job queue (and not one thread per
//! job) keeps a read asked for after a write from overtaking it, so the answers arrive in
//! the order of the jobs and the last one is what the library holds.

use crate::{
    RoughPlannerWindow,
    gui::{
        background::{Lost, OrderedWorker, Reply},
        library::own_writes,
        rough_plan::host::on_host,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::Weak;
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

/// What a write changed, for the words said once it is done.
pub(super) use pleochroma_editor::rough_planner::exclusions::Change;

/// One request to the exclusion thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Job {
    /// Read the excluded designs.
    Read,
    /// Mark (`excluded`) or unmark `ids`, then read the excluded designs.
    Write {
        /// The designs to mark.
        ids: Vec<i64>,
        /// Whether to exclude them or to restore them.
        excluded: bool,
        /// What to say when it is done.
        change: Change,
    },
}

impl Job {
    /// Whether the job writes.
    #[must_use]
    pub(super) const fn is_write(&self) -> bool {
        matches!(self, Self::Write { .. })
    }
}

/// The excluded designs with their titles, or why they could not be read.
pub(super) type Listed = Result<BTreeMap<i64, String>, String>;

/// What a job found: the library's state after it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Answer {
    /// For a write job, what it did (the change) or why it could not (the message for the
    /// error line); `None` for a read.
    pub(super) write: Option<Result<Change, String>>,
    /// The excluded designs after the job, with their titles.
    pub(super) listed: Listed,
}

/// The message for a write that failed.
fn write_failure(detail: &str) -> String {
    format!("Could not change the planner exclusion: {detail}")
}

/// The excluded designs with their titles, as the library database has them now. Every
/// design can be excluded, so both queries go through a connection of their own to
/// `read_path` (one snapshot) and do not hold the shared lock.
fn read_excluded(read_path: Option<&str>, db: &Mutex<Database>) -> Listed {
    Database::with_read_connection_for(read_path, db, |library| {
        library.in_read_snapshot(|library| -> Listed {
            let ids: Vec<i64> = library
                .planner_excluded_ids()
                .map_err(|e| format!("{e:#}"))?
                .into_iter()
                .collect();
            library.entry_titles_for(&ids).map_err(|e| format!("{e:#}"))
        })
    })
    .map_err(|e| format!("{e:#}"))?
}

/// The fault the UI harness armed for the next write.
#[cfg(feature = "ui-harness")]
fn injected_fault() -> Option<&'static str> {
    crate::harness_support::take_exclusion_write_fault()
        .then_some("the write was interrupted (injected)")
}

/// Without the harness there is nothing to inject.
#[cfg(not(feature = "ui-harness"))]
const fn injected_fault() -> Option<&'static str> {
    None
}

/// Writes the mark of every design in `ids` under one database lock, released on return.
fn write_marks(db: &Mutex<Database>, ids: &[i64], excluded: bool) -> Result<(), String> {
    if let Some(detail) = injected_fault() {
        return Err(write_failure(detail));
    }
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    // One transaction: a failure part way leaves every mark as it was, so the list the window shows is never half restored.
    // The mark does not touch the designs, so the open design's results stay storable.
    own_writes::keeping_design(&db, ids, || db.set_planner_excluded_many(ids, excluded))
        .map_err(|e| write_failure(&format!("{e:#}")))
}

/// Runs `job` against the library: the write, if it is one, then the read of the list. The
/// list is read after a failed write too, so the window shows what the library holds.
pub(super) fn run_job(db: &Mutex<Database>, job: Job) -> Answer {
    let write = match job {
        Job::Read => None,
        Job::Write {
            ids,
            excluded,
            change,
        } => Some(write_marks(db, &ids, excluded).map(|()| change)),
    };
    Answer {
        write,
        listed: read_excluded(crate::gui::reader_path().as_deref(), db)
            .map_err(|detail| format!("Could not read the excluded designs: {detail}")),
    }
}

/// The answer of a job as it arrived: its own, or why the worker gave none.
fn landed(was_write: bool, answer: Result<Answer, Lost>) -> Answer {
    answer.unwrap_or_else(|lost| lost_answer(was_write, &lost))
}

/// The answer for a job the worker lost: it says so, so the window does not wait for a write
/// that never finishes.
fn lost_answer(was_write: bool, lost: &Lost) -> Answer {
    Answer {
        write: was_write.then(|| Err(lost.sentence("Could not change the planner exclusion"))),
        listed: Err(lost.sentence("The excluded designs could not be read")),
    }
}

/// The queue the planner window sends its exclusion jobs to.
pub(in crate::gui::rough_plan) struct ExclusionWorker {
    /// Runs the jobs one at a time, in the order they were asked for.
    worker: OrderedWorker,
    db: Arc<Mutex<Database>>,
    window: Weak<RoughPlannerWindow>,
    /// Writes sent whose answers have not arrived yet.
    pending_writes: Cell<usize>,
}

impl ExclusionWorker {
    /// The answers are applied on `window`'s UI thread, through `on_host`, in the order of the
    /// jobs. The thread starts with the first job.
    #[must_use]
    pub(in crate::gui::rough_plan) fn new(
        window: Weak<RoughPlannerWindow>,
        db: Arc<Mutex<Database>>,
    ) -> Self {
        Self {
            worker: OrderedWorker::new("rough-exclusions"),
            db,
            window,
            pending_writes: Cell::new(0),
        }
    }

    /// Queues `job`; every job is answered, also when its thread is refused or it panics.
    pub(super) fn submit(&self, job: Job) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let was_write = job.is_write();
        let reply = Reply::expect(&window, move |_window, answer| {
            on_host(|host| super::apply_answer(host, landed(was_write, answer)));
        });
        self.submit_with(reply, job);
    }

    /// [`Self::submit`] with the reply to answer.
    fn submit_with(&self, reply: Reply<Answer>, job: Job) {
        if job.is_write() {
            self.pending_writes.set(self.pending_writes.get() + 1);
        }
        let db = Arc::clone(&self.db);
        self.worker.submit(reply, move || run_job(&db, job));
    }

    /// Whether a write was sent and its answer has not arrived yet.
    #[must_use]
    pub(in crate::gui::rough_plan) const fn writes_pending(&self) -> bool {
        self.pending_writes.get() > 0
    }

    /// The answer of a write arrived.
    pub(super) fn write_answered(&self) {
        self.pending_writes
            .set(self.pending_writes.get().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::background::Posted, harness_support::refuse_next_thread};
    use pleochroma_vault::model::entry::FacetingDiagramEntry;
    use std::{cell::RefCell, rc::Rc};

    /// An in-memory library with one design per title; their ids, in order.
    fn library(titles: &[&str]) -> (Arc<Mutex<Database>>, Vec<i64>) {
        let db = Database::new(Some(":memory:")).expect("an in-memory library opens");
        let ids = titles
            .iter()
            .enumerate()
            .map(|(index, title)| {
                db.save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: (*title).to_string(),
                        url: format!("local://{title}-{index}.asc"),
                        design_id: String::new(),
                    },
                    "local-import",
                )
                .expect("the design is saved")
            })
            .collect();
        (Arc::new(Mutex::new(db)), ids)
    }

    fn one(id: i64, excluded: bool) -> Change {
        Change::One {
            id,
            before: format!("Design #{id}"),
            excluded,
        }
    }

    fn write(ids: &[i64], excluded: bool, change: Change) -> Job {
        Job::Write {
            ids: ids.to_vec(),
            excluded,
            change,
        }
    }

    #[test]
    fn a_read_lists_the_excluded_designs_with_their_titles() {
        let (db, ids) = library(&["Oval", "Round"]);
        assert_eq!(
            run_job(&db, Job::Read),
            Answer {
                write: None,
                listed: Ok(BTreeMap::new()),
            }
        );
        db.lock()
            .expect("lock")
            .set_planner_excluded(ids[1], true)
            .expect("excluded");
        let answer = run_job(&db, Job::Read);
        assert_eq!(answer.write, None);
        assert_eq!(
            answer.listed,
            Ok(BTreeMap::from([(ids[1], "Round".to_string())]))
        );
    }

    /// The design library's lock: the list of excluded designs is read through a
    /// connection of its own, so it arrives while another holder keeps the shared lock. It
    /// fails (no answer while the lock is held) when the read takes that lock.
    #[test]
    fn the_excluded_list_is_read_without_the_library_lock() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let path = path.to_str().expect("a UTF-8 path");
        let library = Database::new(Some(path)).expect("the library opens");
        let id = library
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Oval".to_string(),
                    url: "local://oval.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the design is saved");
        library.set_planner_excluded(id, true).expect("excluded");
        let db = Mutex::new(library);
        let expected: Listed = Ok(BTreeMap::from([(id, "Oval".to_string())]));

        let found = crate::gui::answer_while_locked(&db, || read_excluded(Some(path), &db));
        assert_eq!(found, Some(expected.clone()));
        // Control: the same list through the shared handle.
        assert_eq!(read_excluded(None, &db), expected);
    }

    #[test]
    fn a_write_marks_the_designs_and_answers_with_the_list_after_it() {
        let (db, ids) = library(&["Oval", "Round", "Cushion"]);
        let change = one(ids[0], true);
        let answer = run_job(&db, write(&[ids[0]], true, change.clone()));
        assert_eq!(answer.write, Some(Ok(change)));
        assert_eq!(
            answer.listed,
            Ok(BTreeMap::from([(ids[0], "Oval".to_string())]))
        );
        // Restoring all takes every mark off in one job.
        run_job(&db, write(&[ids[1]], true, one(ids[1], true)));
        let answer = run_job(&db, write(&[ids[0], ids[1]], false, Change::All));
        assert_eq!(answer.write, Some(Ok(Change::All)));
        assert_eq!(answer.listed, Ok(BTreeMap::new()));
    }

    /// The Rough Planner's mark and unmark are this window's own writes, so
    /// a result for the revision loaded before them is still stored; another window's mark
    /// ends that. Fails when the exclusion job does not record its write.
    #[test]
    fn the_planner_window_mark_keeps_the_loaded_revision_storable() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Marked".to_string(),
                    url: "local://marked.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the design is saved");
        let from = own_writes::loaded(&db, id);
        let db = Mutex::new(db);
        for excluded in [true, false] {
            run_job(&db, write(&[id], excluded, one(id, excluded)));
            assert!(own_writes::takes_a_result(&db.lock().expect("lock"), &from));
        }
        // The other window's mark is the ignore mark: its planner mark would put the row back
        // into the state this window's own mark left, which is that revision.
        Database::new(path.to_str())
            .expect("another window opens it")
            .set_diagram_ignored(id, true)
            .expect("ignores");
        assert!(!own_writes::takes_a_result(
            &db.lock().expect("lock"),
            &from
        ));
    }

    #[test]
    fn a_failed_write_says_so_and_the_list_is_still_read() {
        let (db, ids) = library(&["Oval"]);
        run_job(&db, write(&[ids[0]], true, one(ids[0], true)));
        // A design the library does not have cannot be excluded.
        let answer = run_job(&db, write(&[ids[0] + 100], true, one(ids[0] + 100, true)));
        let message = answer
            .write
            .expect("a write job answers")
            .expect_err("the library refuses a design it does not have");
        assert!(
            message.starts_with("Could not change the planner exclusion:"),
            "{message}"
        );
        assert_eq!(
            answer.listed,
            Ok(BTreeMap::from([(ids[0], "Oval".to_string())])),
            "the mark that is there stays in the list"
        );
    }

    /// A batch write is one transaction; when one design fails, no
    /// mark of the batch changes.
    #[test]
    fn a_batch_write_that_fails_part_way_changes_no_mark() {
        let (db, ids) = library(&["Oval", "Round"]);
        let answer = run_job(
            &db,
            write(&[ids[0], ids[1], ids[1] + 100], true, Change::All),
        );
        assert!(answer.write.expect("a write answers").is_err());
        assert_eq!(
            answer.listed,
            Ok(BTreeMap::new()),
            "the marks written before the failing one are rolled back"
        );
    }

    /// Pins: a lost job is a failed write or a failed read in words, and an answer that
    /// arrived is left as it is.
    #[test]
    fn a_lost_exclusion_job_is_a_failed_write_or_a_failed_read() {
        let failed_write = lost_answer(true, &Lost::Panicked);
        assert_eq!(
            failed_write.write,
            Some(Err("Could not change the planner exclusion: the work stopped because of \
                      an internal error."
                .to_owned()))
        );
        let listed = failed_write.listed.expect_err("nothing was read");
        assert!(
            listed.starts_with("The excluded designs could not be read:"),
            "{listed}"
        );
        let read = lost_answer(false, &Lost::Panicked);
        assert_eq!(read.write, None);
        assert!(read.listed.is_err());
        let answer = Answer {
            write: Some(Ok(Change::All)),
            listed: Ok(BTreeMap::new()),
        };
        assert_eq!(
            landed(true, Ok(answer)),
            Answer {
                write: Some(Ok(Change::All)),
                listed: Ok(BTreeMap::new()),
            }
        );
    }

    /// Pins: a refused exclusions thread answers its job as lost, and the next job starts it.
    #[test]
    fn a_refused_exclusion_job_is_answered_as_lost() {
        let (db, _) = library(&["Oval"]);
        let posted = Posted::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        let reply = || {
            let log = Rc::clone(&log);
            Reply::expect_with(posted.poster(), move |answer| {
                log.borrow_mut().push(landed(false, answer));
            })
        };
        let next = || {
            posted.wait_for(1);
            assert_eq!(posted.land(), 1);
            log.borrow_mut().pop().expect("an answer").listed
        };
        let worker = ExclusionWorker::new(Weak::default(), db);

        let fault = refuse_next_thread("rough-exclusions");
        worker.submit_with(reply(), Job::Read);
        assert!(fault.reached());
        assert_eq!(
            next(),
            Err("The excluded designs could not be read: the worker thread could not be \
                 created (refused by the UI harness)."
                .to_owned())
        );
        worker.submit_with(reply(), Job::Read);
        assert_eq!(next(), Ok(BTreeMap::new()));
    }

    #[test]
    fn jobs_are_answered_in_the_order_they_were_asked_for() {
        let (db, ids) = library(&["Oval", "Round"]);
        let posted = Posted::default();
        let sizes = Rc::new(RefCell::new(Vec::new()));
        let worker = ExclusionWorker::new(Weak::default(), db);
        // Exclude, read, restore, read: a read never overtakes the write before it.
        for job in [
            write(&[ids[0]], true, one(ids[0], true)),
            Job::Read,
            write(&[ids[0]], false, one(ids[0], false)),
            Job::Read,
        ] {
            let sizes = Rc::clone(&sizes);
            let reply = Reply::expect_with(posted.poster(), move |answer| {
                let listed = landed(false, answer).listed.expect("readable");
                sizes.borrow_mut().push(listed.len());
            });
            worker.submit_with(reply, job);
        }
        posted.wait_for(4);
        assert_eq!(posted.land(), 4);
        assert_eq!(*sizes.borrow(), [1, 1, 0, 0]);
    }

    #[test]
    fn a_write_is_pending_until_its_answer_arrives() {
        let (db, ids) = library(&["Oval"]);
        let posted = Posted::default();
        let reply = || Reply::expect_with(posted.poster(), |_| {});
        let worker = ExclusionWorker::new(Weak::default(), db);
        worker.submit_with(reply(), Job::Read);
        assert!(!worker.writes_pending(), "a read is not a write");
        worker.submit_with(reply(), write(&[ids[0]], true, one(ids[0], true)));
        assert!(worker.writes_pending());
        posted.wait_for(2);
        assert_eq!(posted.land(), 2);
        worker.write_answered();
        assert!(!worker.writes_pending());
        worker.write_answered();
        assert!(
            !worker.writes_pending(),
            "an extra answer does not go below none"
        );
    }
}
