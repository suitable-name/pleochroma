//! One save at a time per document: a press during a running save waits for it as one follow-up.

use super::{AfterSave, recovery::DocumentEpoch, save_decision::SaveDecision};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// The saves of this window that have not landed yet, and the one that waits for them.
#[derive(Default)]
pub(super) struct SavePipeline(RefCell<Inner>);

#[derive(Default)]
struct Inner {
    next: u64,
    running: Vec<(u64, Arc<DocumentEpoch>)>,
    waiting: Option<Waiting>,
    wake: Option<Rc<dyn Fn()>>,
}

struct Waiting {
    epoch: Arc<DocumentEpoch>,
    decision: Option<SaveDecision>,
}

impl Inner {
    fn runs(&self, epoch: &Arc<DocumentEpoch>) -> bool {
        self.running
            .iter()
            .any(|(_, running)| Arc::ptr_eq(running, epoch))
    }
}

/// One running save. Dropping it ends the save, whatever the reason: landed, failed, declined,
/// or the window is gone.
pub(super) struct SaveTicket {
    pipeline: Rc<SavePipeline>,
    number: u64,
}

impl SavePipeline {
    /// Counts a save of the document `epoch` as running while the returned ticket lives.
    #[must_use]
    pub(super) fn begin(self: &Rc<Self>, epoch: &Arc<DocumentEpoch>) -> SaveTicket {
        let mut inner = self.0.borrow_mut();
        inner.next += 1;
        let number = inner.next;
        inner.running.push((number, Arc::clone(epoch)));
        SaveTicket {
            pipeline: Rc::clone(self),
            number,
        }
    }

    /// Whether a save of the document `epoch` has not ended yet.
    #[must_use]
    pub(super) fn is_running(&self, epoch: &Arc<DocumentEpoch>) -> bool {
        self.0.borrow().runs(epoch)
    }

    /// Keeps one follow-up for the document `epoch` and returns the decision it replaced. The
    /// newest decision counts; a press without one leaves a waiting [`AfterSave::Resume`] of the
    /// same document in place. A follow-up of another document is replaced with its decision.
    #[must_use]
    pub(super) fn wait(
        &self,
        epoch: &Arc<DocumentEpoch>,
        decision: Option<SaveDecision>,
    ) -> Option<SaveDecision> {
        let mut inner = self.0.borrow_mut();
        let older = inner.waiting.take();
        let same = older
            .as_ref()
            .is_some_and(|waiting| Arc::ptr_eq(&waiting.epoch, epoch));
        let (kept, replaced) = match older.and_then(|waiting| waiting.decision) {
            Some(old)
                if same
                    && decision.is_none()
                    && matches!(old.action().as_ref(), AfterSave::Resume(_)) =>
            {
                (Some(old), None)
            }
            old => (decision, old),
        };
        inner.waiting = Some(Waiting {
            epoch: Arc::clone(epoch),
            decision: kept,
        });
        replaced
    }

    /// Takes the follow-up once no save of its document runs; until then it stays.
    #[must_use]
    pub(super) fn take_waiting(&self) -> Option<(Arc<DocumentEpoch>, Option<SaveDecision>)> {
        let mut inner = self.0.borrow_mut();
        if inner
            .waiting
            .as_ref()
            .is_some_and(|waiting| inner.runs(&waiting.epoch))
        {
            return None;
        }
        inner
            .waiting
            .take()
            .map(|waiting| (waiting.epoch, waiting.decision))
    }

    /// Sets what is called when the last save of a document with a waiting follow-up ends. It is
    /// called while a ticket drops, so it must only schedule its work.
    pub(super) fn set_wake(&self, wake: impl Fn() + 'static) {
        self.0.borrow_mut().wake = Some(Rc::new(wake));
    }
}

impl Drop for SaveTicket {
    fn drop(&mut self) {
        let wake = {
            let mut inner = self.pipeline.0.borrow_mut();
            let Some(at) = inner
                .running
                .iter()
                .position(|(number, _)| *number == self.number)
            else {
                return;
            };
            let (_, epoch) = inner.running.remove(at);
            let waits = inner
                .waiting
                .as_ref()
                .is_some_and(|waiting| Arc::ptr_eq(&waiting.epoch, &epoch));
            (waits && !inner.runs(&epoch))
                .then(|| inner.wake.clone())
                .flatten()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// What becomes of the follow-up once the save before it has ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FollowUp {
    /// Nothing is saved.
    Nothing,
    /// The design still has unsaved changes.
    SaveAgain,
    /// The file is saved already, so what waited for it goes on.
    AnswerDecision,
}

/// `installed`: the document that waits is still the open one. `asked`: a decision waits with it.
#[must_use]
pub(super) const fn follow_up_of(installed: bool, dirty: bool, asked: bool) -> FollowUp {
    match (installed, dirty, asked) {
        (true, true, _) => FollowUp::SaveAgain,
        (true, false, true) => FollowUp::AnswerDecision,
        (true, false, false) | (false, _, _) => FollowUp::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::{FollowUp, SaveDecision, SavePipeline, follow_up_of};
    use crate::gui::{
        background::{Posted, Reply},
        editor::{
            native_io::{AfterSave, recovery::DocumentEpoch},
            state::PendingUnsavedAction,
        },
    };
    use std::{cell::Cell, rc::Rc, sync::Arc};

    /// A decision whose answer nobody looks at.
    fn decision(action: AfterSave, load_request: u64) -> SaveDecision {
        SaveDecision::with_receipt((Rc::new(action), load_request), |_| {
            Reply::expect_with(Posted::default().poster(), |_| {})
        })
    }

    fn close() -> SaveDecision {
        decision(AfterSave::CloseWindow(7), 1)
    }

    fn resume() -> SaveDecision {
        decision(AfterSave::Resume(PendingUnsavedAction::OpenNative), 2)
    }

    fn name(decision: Option<&SaveDecision>) -> &'static str {
        match decision.map(|decision| (decision.action().as_ref(), decision.load_request())) {
            None => "none",
            Some((AfterSave::CloseWindow(7), 1)) => "close",
            Some((AfterSave::Resume(PendingUnsavedAction::OpenNative), 2)) => "resume",
            Some(_) => "another",
        }
    }

    #[test]
    fn a_second_save_waits_and_the_newest_decision_counts() {
        type Row = (
            Vec<(bool, Option<SaveDecision>)>,
            &'static [&'static str],
            &'static str,
            bool,
        );
        // (waits: of document `b`?, decision), returned decisions, waiting decision, waiting for `b`.
        let rows: Vec<Row> = vec![
            (vec![(false, None)], &["none"], "none", false),
            (
                vec![(false, None), (false, Some(close()))],
                &["none", "none"],
                "close",
                false,
            ),
            (
                vec![(false, Some(close())), (false, None)],
                &["none", "close"],
                "none",
                false,
            ),
            (
                vec![(false, Some(resume())), (false, None)],
                &["none", "none"],
                "resume",
                false,
            ),
            (
                vec![(false, Some(close())), (false, Some(resume()))],
                &["none", "close"],
                "resume",
                false,
            ),
            (
                vec![(false, Some(resume())), (false, Some(close()))],
                &["none", "resume"],
                "close",
                false,
            ),
            (
                vec![(true, Some(resume())), (false, None)],
                &["none", "resume"],
                "none",
                false,
            ),
        ];
        for (row, (waits, returned, kept, for_b)) in rows.into_iter().enumerate() {
            let pipeline = Rc::new(SavePipeline::default());
            let a = Arc::new(DocumentEpoch::default());
            let b = Arc::new(DocumentEpoch::default());
            let ticket = pipeline.begin(&a);
            let got: Vec<&str> = waits
                .into_iter()
                .map(|(of_b, decision)| {
                    let replaced = pipeline.wait(if of_b { &b } else { &a }, decision);
                    name(replaced.as_ref())
                })
                .collect();
            assert_eq!(got, returned, "row {row}");
            assert!(pipeline.is_running(&a), "row {row}");
            assert!(!pipeline.is_running(&b), "row {row}");
            assert!(pipeline.take_waiting().is_none(), "row {row}");
            drop(ticket);
            let (epoch, decision) = pipeline.take_waiting().expect("a follow-up");
            assert!(Arc::ptr_eq(&epoch, if for_b { &b } else { &a }), "row {row}");
            assert_eq!(name(decision.as_ref()), kept, "row {row}");
        }
    }

    fn counting() -> (Rc<SavePipeline>, Rc<Cell<u32>>) {
        let pipeline = Rc::new(SavePipeline::default());
        let woken = Rc::new(Cell::new(0));
        let counter = Rc::clone(&woken);
        pipeline.set_wake(move || counter.set(counter.get() + 1));
        (pipeline, woken)
    }

    #[test]
    fn the_follow_up_wakes_once_when_the_last_save_ends() {
        let (pipeline, woken) = counting();
        let a = Arc::new(DocumentEpoch::default());
        let b = Arc::new(DocumentEpoch::default());

        let first = pipeline.begin(&a);
        let second = pipeline.begin(&a);
        assert!(pipeline.wait(&a, None).is_none());
        drop(first);
        assert_eq!(woken.get(), 0);
        drop(second);
        assert_eq!(woken.get(), 1);
        assert!(!pipeline.is_running(&a));
        assert!(pipeline.take_waiting().is_some());

        drop(pipeline.begin(&a));
        assert_eq!(woken.get(), 1);

        let first = pipeline.begin(&a);
        let other = pipeline.begin(&b);
        assert!(pipeline.wait(&a, None).is_none());
        drop(other);
        assert_eq!(woken.get(), 1);
        drop(first);
        assert_eq!(woken.get(), 2);
        assert!(pipeline.take_waiting().is_some());

        let ticket = pipeline.begin(&a);
        assert!(pipeline.wait(&a, None).is_none());
        drop(ticket);
        assert_eq!(woken.get(), 3);
        let again = pipeline.begin(&a);
        assert!(pipeline.take_waiting().is_none());
        drop(again);
        assert_eq!(woken.get(), 4);
        assert!(pipeline.take_waiting().is_some());
        assert!(pipeline.take_waiting().is_none());

        let silent = Rc::new(SavePipeline::default());
        let ticket = silent.begin(&a);
        assert!(silent.wait(&a, None).is_none());
        drop(ticket);
        assert!(!silent.is_running(&a));
    }

    #[test]
    fn a_follow_up_saves_only_what_is_still_unsaved() {
        for dirty in [false, true] {
            for asked in [false, true] {
                assert_eq!(follow_up_of(false, dirty, asked), FollowUp::Nothing);
            }
        }
        assert_eq!(follow_up_of(true, true, false), FollowUp::SaveAgain);
        assert_eq!(follow_up_of(true, true, true), FollowUp::SaveAgain);
        assert_eq!(follow_up_of(true, false, true), FollowUp::AnswerDecision);
        assert_eq!(follow_up_of(true, false, false), FollowUp::Nothing);
    }
}
