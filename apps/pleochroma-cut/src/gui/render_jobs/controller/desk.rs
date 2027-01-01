//! The queue's reads and writes over the vault desk, and the watch for abandoned runs.
//!
//! A change and the listing after it are one library job, so the window never shows a list
//! from before its own change.

use super::{
    JobController,
    facts::read_facts,
    ownership::{Look, recover_abandoned},
    with_controller,
};
use crate::gui::{
    background::{Asked, Lost, Question},
    render_jobs::{rows::JobFacts, view::update::follow_list},
    vault_desk,
};
use pleochroma_vault::{
    db::sqlite::{Database, RenderJobState},
    model::render_job::RenderJobMeta,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    time::Duration,
};

/// How long after a listing with a foreign running job its claim is asked again.
pub(super) const ABANDONED_LOOK: Duration = Duration::from_secs(10);

/// The queue as one library job read it.
pub(super) struct Listing {
    pub(super) metas: Vec<RenderJobMeta>,
    /// The facts of the rows that were read, with the revision each was read at.
    pub(super) facts: Vec<(i64, u32, Option<JobFacts>)>,
}

/// The rows, and the facts of every row whose revision `known` does not hold.
pub(super) fn read_listing(db: &Database, known: &HashMap<i64, u32>) -> anyhow::Result<Listing> {
    let metas = db.list_render_jobs()?;
    let mut facts = Vec::new();
    for meta in &metas {
        if known.get(&meta.job_id) == Some(&meta.revision) {
            continue;
        }
        match db.get_render_job(meta.job_id) {
            Ok(Some(row)) => facts.push((
                row.meta.job_id,
                row.meta.revision,
                read_facts(&row.snapshot),
            )),
            // Deleted since the list was read.
            Ok(None) => {}
            // It is not noted as known, so it is asked again.
            Err(error) => tracing::warn!(
                "Render job {} could not be read for its row: {error}",
                meta.job_id
            ),
        }
    }
    Ok(Listing { metas, facts })
}

/// Which answer of a plain read may still be shown. A change brings its own list, which is
/// newer.
#[derive(Default)]
pub(super) struct Reads {
    question: Question,
    waiting: Cell<bool>,
}

impl Reads {
    /// A read starts.
    fn ask(&self) -> Asked {
        self.waiting.set(true);
        self.question.ask()
    }

    /// It was shown, or it was lost.
    fn read_landed(&self) {
        self.waiting.set(false);
    }

    /// A change landed: an older read is not wanted any more. `true`: one was waiting, so ask
    /// again.
    fn change_landed(&self) -> bool {
        self.question.withdraw();
        self.waiting.replace(false)
    }
}

/// Whether a listed job runs that is not the own one, so its claim is worth asking.
pub(super) fn needs_watch(metas: &[RenderJobMeta], own: Option<i64>) -> bool {
    metas
        .iter()
        .any(|meta| meta.state == RenderJobState::Running && Some(meta.job_id) != own)
}

impl JobController {
    /// Reads the jobs again and shows them. It does not wait for a write.
    pub fn refresh(&self) {
        let known = self.facts.borrow().known();
        let Some(ui) = self.ui.upgrade() else {
            #[cfg(test)]
            self.land_listing(Ok(self.on_own_library(|db| read_listing(db, &known))));
            return;
        };
        vault_desk::read(
            &ui,
            self.reads.ask(),
            move |vault| vault.read(|db| read_listing(db, &known)),
            |_, answer| {
                with_controller(|controller| controller.land_listing(answer));
            },
        );
    }

    /// Runs `change` and reads the queue in the same library job; then `done`, then the window.
    pub(super) fn change<T: Send + 'static>(
        &self,
        change: impl FnOnce(&Database) -> T + Send + 'static,
        done: impl FnOnce(&Self, Result<T, Lost>) + 'static,
    ) {
        let known = self.facts.borrow().known();
        let Some(ui) = self.ui.upgrade() else {
            #[cfg(test)]
            {
                let answer = self.on_own_library(|db| {
                    let value = change(db);
                    (value, read_listing(db, &known))
                });
                self.land_change(Ok(answer), done);
            }
            return;
        };
        let origin = std::sync::Arc::clone(&self.pending_claim);
        vault_desk::write(
            &ui,
            move |vault| vault.write(|db| (change(db), read_listing(db, &known))),
            move |_, answer| {
                with_controller(|controller| {
                    if std::sync::Arc::ptr_eq(&controller.pending_claim, &origin) && !origin.closed()
                    {
                        controller.land_change(answer, done);
                    }
                });
            },
        );
    }

    /// Without a window the library job runs at once, on the calling thread.
    #[cfg(test)]
    fn on_own_library<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        work(&self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn land_listing(&self, answer: Result<anyhow::Result<Listing>, Lost>) {
        self.reads.read_landed();
        match answer {
            Ok(Ok(listing)) => self.take_listing(listing),
            Ok(Err(error)) => tracing::warn!("The render job list could not be read: {error}"),
            Err(lost) => {
                tracing::warn!("{}", lost.sentence("The render job list could not be read"));
            }
        }
        self.show();
    }

    pub(super) fn land_change<T>(
        &self,
        answer: Result<(T, anyhow::Result<Listing>), Lost>,
        done: impl FnOnce(&Self, Result<T, Lost>),
    ) {
        let again = self.reads.change_landed();
        match answer {
            Ok((value, listing)) => {
                match listing {
                    Ok(listing) => self.take_listing(listing),
                    Err(error) => {
                        tracing::warn!("The render job list could not be read: {error}");
                    }
                }
                done(self, Ok(value));
            }
            Err(lost) => done(self, Err(lost)),
        }
        self.show();
        if again {
            self.refresh();
        }
        self.go_on();
    }

    /// Makes `listing` the rows the controller works on.
    pub(super) fn take_listing(&self, listing: Listing) {
        let Listing { metas, facts } = listing;
        let listed: HashMap<_, _> = metas
            .iter()
            .map(|meta| (meta.job_id, meta.revision))
            .collect();
        self.facts.borrow_mut().take(&listed, facts);
        // A refused start is remembered while the job still waits or runs.
        let eligible: HashSet<_> = metas
            .iter()
            .filter(|meta| matches!(meta.state, RenderJobState::Queued | RenderJobState::Running))
            .map(|meta| meta.job_id)
            .collect();
        self.elsewhere
            .borrow_mut()
            .retain(|id| eligible.contains(id));
        *self.metas.borrow_mut() = metas;
        if let Some(ui) = self.ui.upgrade() {
            // A copy: a view that ends calls back into the window.
            let listed = self.metas.borrow().clone();
            follow_list(&ui, &listed);
        }
    }

    /// Pauses the running jobs whose window is gone.
    pub(super) fn look_for_abandoned(&self) {
        self.change(
            |db| recover_abandoned(db, Look::WhileRunning),
            |_, answer| match answer {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::warn!("Render jobs left running could not be paused: {error}");
                }
                Err(lost) => tracing::warn!(
                    "{}",
                    lost.sentence("Render jobs left running could not be paused")
                ),
            },
        );
    }

    /// The Jobs window opens: reads the queue, and asks for abandoned runs when one could be.
    pub(in crate::gui::render_jobs) fn opened(&self) {
        self.refresh();
        let own = self.state.borrow().current.as_ref().map(|run| run.owner.id);
        if needs_watch(&self.metas.borrow(), own) {
            self.look_for_abandoned();
        }
    }

    /// The start of the program: pauses the jobs the last session left running and lists.
    pub(in crate::gui::render_jobs) fn recover_and_list(&self) {
        self.change(
            |db| recover_abandoned(db, Look::AtStart),
            |_, answer| match answer {
                Ok(Ok(0)) => {}
                Ok(Ok(count)) => {
                    tracing::info!("{count} render job(s) were running when the app closed");
                }
                Ok(Err(error)) => {
                    tracing::warn!("Render jobs left running could not be paused: {error}");
                }
                Err(lost) => tracing::warn!(
                    "{}",
                    lost.sentence("Render jobs left running could not be paused")
                ),
            },
        );
    }

    /// Keeps the next look for abandoned runs due while a foreign run is listed. A timer that
    /// runs already is not started anew, or progress of the own run would push it back.
    pub(super) fn watch_foreign_runs(&self) {
        let own = self.state.borrow().current.as_ref().map(|run| run.owner.id);
        if !needs_watch(&self.metas.borrow(), own) {
            self.watch.stop();
        } else if !self.watch.running() {
            self.watch
                .start(slint::TimerMode::SingleShot, ABANDONED_LOOK, || {
                    with_controller(Self::look_for_abandoned);
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::render_jobs::controller::{
        facts::FactsCache,
        ownership_tests::{external_edit, insert, queue, vaults},
    };
    use pleochroma_cut_test_support::markdown::Page;
    use pleochroma_vault::db::sqlite::RenderJobKind;
    use std::rc::Rc;

    #[test]
    fn a_change_brings_its_own_list_and_an_older_read_is_asked_again() {
        let reads = Reads::default();
        let read = reads.ask();
        assert!(reads.change_landed());
        assert!(!read.still_wanted());
        assert!(!reads.change_landed());
        let _ = reads.ask();
        reads.read_landed();
        assert!(!reads.change_landed());

        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        queue(&b, "first");
        let old_listing = read_listing(&a.db.lock().expect("library"), &HashMap::new())
            .expect("listing");
        let _ = a.reads.ask();
        queue(&b, "second");
        a.land_change(Ok(((), Ok(old_listing))), |_, _| {});
        assert_eq!(a.metas.borrow().len(), 2, "the waiting read was asked again");

        let seen = Rc::new(Cell::new(None));
        let noted = Rc::clone(&seen);
        a.land_change(Ok((5, Err(anyhow::anyhow!("no")))), move |_, answer| {
            noted.set(answer.ok());
        });
        assert_eq!(seen.get(), Some(5));
        assert_eq!(a.metas.borrow().len(), 2);

        let lost = Rc::new(Cell::new(false));
        let noted = Rc::clone(&lost);
        a.land_change::<i32>(Err(Lost::Panicked), move |_, answer| {
            noted.set(answer.is_err());
        });
        assert!(lost.get());
        assert_eq!(a.metas.borrow().len(), 2);

        let _ = a.reads.ask();
        a.land_listing(Err(Lost::Closed));
        assert_eq!(a.metas.borrow().len(), 2);
        assert!(!a.reads.waiting.get());
    }

    #[test]
    fn a_revision_is_read_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        let first = queue(&b, "first");
        insert(&b, "broken", "not a job");
        let third = queue(&b, "third");
        let db = a.db.lock().expect("library");
        let listed = |listing: &Listing| -> HashMap<i64, u32> {
            listing
                .metas
                .iter()
                .map(|meta| (meta.job_id, meta.revision))
                .collect()
        };
        let mut cache = FactsCache::new();

        let listing = read_listing(&db, &HashMap::new()).expect("listing");
        assert_eq!(listing.facts.len(), 3);
        assert_eq!(
            listing.facts.iter().filter(|(.., facts)| facts.is_none()).count(),
            1
        );
        cache.take(&listed(&listing), listing.facts);

        let listing = read_listing(&db, &cache.known()).expect("listing");
        assert_eq!(listing.facts.len(), 0);

        external_edit(&b, first, None, false);
        let listing = read_listing(&db, &cache.known()).expect("listing");
        drop(db);
        let read: Vec<_> = listing.facts.iter().map(|&(id, revision, _)| (id, revision)).collect();
        assert_eq!(read, [(first, 1)]);

        let new = listed(&listing);
        cache.take(&new, vec![(first, 0, None)]);
        assert!(!cache.known().contains_key(&first), "an older fact is not stored");

        let mut without_third = new;
        without_third.remove(&third);
        cache.take(&without_third, Vec::new());
        assert!(!cache.map().contains_key(&third));
        assert!(!cache.known().contains_key(&third));
    }

    fn meta(job_id: i64, state: RenderJobState) -> RenderJobMeta {
        RenderJobMeta {
            job_id,
            position: job_id,
            kind: RenderJobKind::Still,
            label: "gem".to_owned(),
            summary: String::new(),
            state,
            frames_done: 0,
            frames_total: 1,
            output_path: "gem.png".to_owned(),
            result_path: None,
            error_text: None,
            created_at: 1,
            updated_at: 1,
            started_at: None,
            finished_at: None,
            revision: 0,
        }
    }

    #[test]
    fn the_watch_runs_only_while_a_foreign_run_is_listed() {
        use RenderJobState::{Done, Queued, Running};
        let cases = [
            (vec![], None, false),
            (vec![meta(1, Queued), meta(2, Done)], None, false),
            (vec![meta(3, Running)], Some(3), false),
            (vec![meta(3, Running)], None, true),
            (vec![meta(3, Running), meta(4, Running)], Some(3), true),
        ];
        for (metas, own, expected) in cases {
            assert_eq!(needs_watch(&metas, own), expected, "{own:?}");
        }
        assert_eq!(ABANDONED_LOOK, Duration::from_secs(10));
        let section = Page::topic("23-render-jobs#closing-the-program-while-a-job-renders");
        assert!(section.contains("this one notices within a few seconds and lists its job as Paused"));
    }
}
