//! The worker-thread wrapper ([`spawn_mirror_sync`]) the UI actually calls. The algorithm
//! itself is `pleochroma_library_mirror::run_mirror_sync`; see that crate's doc comment for the
//! full design.

use super::options::{
    MirrorEnd, MirrorHandle, MirrorOptions, MirrorOutcome, MirrorProgress, mirror_source_id,
};
use crate::{
    bridge::library::client::LibrarySession,
    gui::background::{Lost, run_in_background},
    settings::WorkerSettings,
};
use pleochroma_library_mirror::run_mirror_sync;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The newest progress of a sync, on its way to the window at most once.
#[derive(Clone, Default)]
struct NewestProgress(Arc<Mutex<Option<MirrorProgress>>>);

impl NewestProgress {
    /// Stores `progress` in place of an older one that is still on its way. Only when none is,
    /// `post` gets the slot to deliver from.
    fn offer(&self, progress: MirrorProgress, post: impl FnOnce(Self)) {
        let on_its_way = self.slot().replace(progress).is_some();
        if !on_its_way {
            post(self.clone());
        }
    }

    /// The newest progress; the slot is empty afterwards, so the next [`Self::offer`] posts
    /// again.
    fn take(&self) -> Option<MirrorProgress> {
        self.slot().take()
    }

    /// The slot, also after a panic elsewhere poisoned it.
    fn slot(&self) -> MutexGuard<'_, Option<MirrorProgress>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a posted delivery shows: the newest progress, unless the sync was cancelled meanwhile.
fn newest_wanted(newest: &NewestProgress, handle: &MirrorHandle) -> Option<MirrorProgress> {
    newest.take().filter(|_| !handle.is_cancelled())
}

/// Spawns the mirror-sync worker thread against `worker`'s design library, writing into
/// `db`. `on_progress` runs on the event loop with the newest state; states in between may be
/// left out. `on_done` is invoked exactly once while the window lives: when the sync completes,
/// is cancelled, loses its connection or fails. It gets every entry the sync wrote, also those
/// whose progress never reached the window.
///
/// `db` is locked only for each individual database call inside the sync loop (see
/// `pleochroma_library_mirror::run_mirror_sync`), never for the whole sync, so the local library
/// UI stays responsive on the same database during a multi-minute sync.
///
/// The sync runs over one [`LibrarySession`], built here from `worker` and held for the whole
/// sync. A real catalogue thus costs one handshake instead of thousands. See
/// [`LibrarySession`] for what happens when that connection drops mid-sync.
pub fn spawn_mirror_sync<T, P, D>(
    ui: &T,
    db: Arc<Mutex<Database>>,
    worker: WorkerSettings,
    options: MirrorOptions,
    on_progress: P,
    on_done: D,
) -> MirrorHandle
where
    T: ComponentHandle + 'static,
    P: Fn(&T, MirrorProgress) + Send + 'static + Clone,
    D: FnOnce(&T, MirrorEnd) + 'static,
{
    let handle = MirrorHandle::new();
    let job = handle.clone();
    let progress_ui = ui.as_weak();
    // Kept outside the job's answer, so a sync that panics still names what it wrote.
    let written = Arc::new(Mutex::new(Vec::new()));
    let writes = Arc::clone(&written);

    let work = move || {
        let source_id = match mirror_source_id(&worker) {
            Ok(id) => id,
            Err(reason) => return MirrorOutcome::Failed(reason),
        };
        let session = LibrarySession::new(worker, job.clone());
        let newest = NewestProgress::default();
        run_mirror_sync(
            &db,
            &session,
            &source_id,
            options,
            job.flag(),
            |progress| {
                // Before anything else: progress may be left out, a write may not.
                if let Some(id) = progress.written {
                    writes
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(id);
                }
                if job.is_cancelled() {
                    return;
                }
                newest.offer(progress, |newest| {
                    let on_progress = on_progress.clone();
                    let handle = job.clone();
                    // A window that is gone needs no progress.
                    let _ = progress_ui.upgrade_in_event_loop(move |ui| {
                        if let Some(progress) = newest_wanted(&newest, &handle) {
                            on_progress(&ui, progress);
                        }
                    });
                });
            },
        )
    };
    run_in_background("mirror-sync", ui, work, move |ui, answer| {
        on_done(ui, end_of(answer, &written));
    });

    handle
}

/// The end of a sync whose thread answered `answer`: its outcome and the entries in `written`,
/// which is left empty. A poisoned list is read through.
fn end_of(answer: Result<MirrorOutcome, Lost>, written: &Mutex<Vec<i64>>) -> MirrorEnd {
    let written = std::mem::take(&mut *written.lock().unwrap_or_else(PoisonError::into_inner));
    MirrorEnd {
        outcome: outcome_of(answer),
        written,
    }
}

/// The outcome of a sync whose thread answered `answer`: a refused thread and a panic are a
/// failed sync.
fn outcome_of(answer: Result<MirrorOutcome, Lost>) -> MirrorOutcome {
    answer.unwrap_or_else(|lost| {
        MirrorOutcome::Failed(lost.sentence("The sync could not be finished"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_library_mirror::MirrorCounts;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    fn progress(processed: usize) -> MirrorProgress {
        MirrorProgress {
            processed,
            counts: MirrorCounts::default(),
            current_title: "x".to_string(),
            written: None,
        }
    }

    #[test]
    fn a_burst_of_progress_is_posted_once_with_the_newest_state() {
        let newest = NewestProgress::default();
        let mut posted: Vec<NewestProgress> = Vec::new();
        for n in 1..=10_000 {
            newest.offer(progress(n), |slot| posted.push(slot));
        }
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].take().map(|p| p.processed), Some(10_000));

        newest.offer(progress(10_001), |slot| posted.push(slot));
        assert_eq!(posted.len(), 2);
        assert_eq!(posted[1].take().map(|p| p.processed), Some(10_001));
        assert!(posted[1].take().is_none());
    }

    #[test]
    fn the_last_progress_comes_before_the_outcome() {
        let queue = RefCell::new(VecDeque::<Box<dyn FnOnce()>>::new());
        let log = Rc::new(RefCell::new(Vec::new()));
        let newest = NewestProgress::default();
        for n in 1..=3 {
            newest.offer(progress(n), |slot| {
                let log = Rc::clone(&log);
                queue.borrow_mut().push_back(Box::new(move || {
                    if let Some(latest) = slot.take() {
                        log.borrow_mut()
                            .push(format!("progress {}", latest.processed));
                    }
                }));
            });
        }
        let outcome_log = Rc::clone(&log);
        queue.borrow_mut().push_back(Box::new(move || {
            outcome_log.borrow_mut().push("outcome".to_string());
        }));

        loop {
            let next = queue.borrow_mut().pop_front();
            let Some(job) = next else {
                break;
            };
            job();
        }

        assert_eq!(*log.borrow(), ["progress 3", "outcome"]);
    }

    #[test]
    fn a_cancelled_sync_reports_no_more_progress() {
        let newest = NewestProgress::default();
        let handle = MirrorHandle::new();

        newest.offer(progress(1), drop);
        let shown = newest_wanted(&newest, &handle);
        assert_eq!(shown.map(|p| p.processed), Some(1));

        newest.offer(progress(2), drop);
        handle.cancel();
        assert!(newest_wanted(&newest, &handle).is_none());
        assert!(newest_wanted(&newest, &handle).is_none());
    }

    #[test]
    fn a_lost_sync_still_names_what_it_wrote() {
        let list = || Mutex::new(vec![4_i64, 9]);

        let written = list();
        let done = MirrorOutcome::Completed(MirrorCounts::default());
        let end = end_of(Ok(done), &written);
        assert_eq!(end.written, [4, 9]);
        assert!(matches!(end.outcome, MirrorOutcome::Completed(_)));

        let written = list();
        let end = end_of(Err(Lost::Panicked), &written);
        assert_eq!(end.written, [4, 9]);
        assert!(matches!(end.outcome, MirrorOutcome::Failed(_)));

        let written = list();
        let poisoned = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _held = written.lock();
                    assert!(std::hint::black_box(false), "poison the list");
                })
                .join()
        });
        assert!(poisoned.is_err());
        assert!(written.is_poisoned());
        let done = MirrorOutcome::Completed(MirrorCounts::default());
        assert_eq!(end_of(Ok(done), &written).written, [4, 9]);
    }

    #[test]
    fn a_sync_whose_thread_is_lost_has_failed() {
        let answered = outcome_of(Ok(MirrorOutcome::Failed("x".to_owned())));
        assert!(matches!(&answered, MirrorOutcome::Failed(text) if text == "x"));

        for lost in [
            Lost::NotStarted("no".to_owned()),
            Lost::Panicked,
            Lost::Closed,
        ] {
            let expected = lost.sentence("The sync could not be finished");
            assert!(
                expected.starts_with("The sync could not be finished: "),
                "{expected}"
            );
            let outcome = outcome_of(Err(lost));
            assert!(
                matches!(&outcome, MirrorOutcome::Failed(text) if *text == expected),
                "{outcome:?}"
            );
        }
    }
}
