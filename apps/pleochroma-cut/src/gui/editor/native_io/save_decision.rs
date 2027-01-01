//! What a Save does once it has landed, carried through every stage of the Save.

use super::{AfterSave, notify_close_save_receipt};
use crate::{MainWindow, gui::background::Reply};
use std::rc::Rc;

/// What a Save does when it has landed, asked for by the close prompt or the unsaved-changes
/// prompt. Dropped unanswered, it tells the close prompt that nothing was saved.
pub(super) struct SaveDecision {
    action: Rc<AfterSave>,
    load_request: u64,
    /// Set for the close prompt only, which waits for an answer.
    receipt: Option<Reply<bool>>,
}

impl SaveDecision {
    /// Takes over what was asked for, and the load request it belongs to. The answer reaches the
    /// close prompt in a later turn of the event loop, never inside a drop.
    #[must_use]
    pub(super) fn claim(ui: &MainWindow, claimed: (Rc<AfterSave>, u64)) -> Self {
        Self::with_receipt(claimed, |request| {
            Reply::expect(ui, move |ui: &MainWindow, saved| {
                notify_close_save_receipt(ui, request, saved.unwrap_or(false));
            })
        })
    }

    /// [`Self::claim`] with the reply made by `expect`, which is asked for the close prompt only.
    #[must_use]
    pub(super) fn with_receipt(
        claimed: (Rc<AfterSave>, u64),
        expect: impl FnOnce(u64) -> Reply<bool>,
    ) -> Self {
        let (action, load_request) = claimed;
        let receipt = match action.as_ref() {
            AfterSave::CloseWindow(request) => Some(expect(*request)),
            AfterSave::Resume(_) => None,
        };
        Self {
            action,
            load_request,
            receipt,
        }
    }

    /// What was asked for.
    #[must_use]
    pub(super) const fn action(&self) -> &Rc<AfterSave> {
        &self.action
    }

    /// The load request the decision belongs to.
    #[must_use]
    pub(super) const fn load_request(&self) -> u64 {
        self.load_request
    }

    /// Tells the close prompt, if it asked, whether its design was saved.
    pub(super) fn answer(self, saved: bool) {
        if let Some(receipt) = self.receipt {
            receipt.send(saved);
        }
    }
}

/// Whether what waited for a Save may go on: `current` says that the saved revision is still the
/// present one, without unsaved changes, and `allowed` that the decision still belongs to it.
#[must_use]
pub(super) const fn saved_for_the_prompt(current: bool, allowed: bool) -> bool {
    current && allowed
}

#[cfg(test)]
mod tests {
    use super::{SaveDecision, saved_for_the_prompt};
    use crate::gui::{
        background::{Lost, Posted, Reply},
        editor::{native_io::AfterSave, state::PendingUnsavedAction},
    };
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_save_that_is_dropped_answers_the_close_prompt() {
        let posted = Posted::default();
        let asked = RefCell::new(Vec::new());
        let heard = Rc::new(RefCell::new(Vec::<Result<bool, Lost>>::new()));
        let claim = |action: AfterSave| {
            SaveDecision::with_receipt((Rc::new(action), 3), |request| {
                asked.borrow_mut().push(request);
                let heard = Rc::clone(&heard);
                Reply::expect_with(posted.poster(), move |saved| heard.borrow_mut().push(saved))
            })
        };
        // What the prompt heard since the last look, then nothing more.
        let said = || {
            posted.land();
            let said: Vec<bool> = heard
                .take()
                .into_iter()
                .map(|saved| saved.unwrap_or(false))
                .collect();
            assert_eq!(posted.land(), 0);
            said
        };

        let decision = claim(AfterSave::CloseWindow(7));
        assert!(matches!(
            decision.action().as_ref(),
            AfterSave::CloseWindow(7)
        ));
        assert_eq!(decision.load_request(), 3);
        drop(decision);
        assert_eq!(said(), [false]);
        assert_eq!(asked.take(), [7]);

        claim(AfterSave::CloseWindow(7)).answer(true);
        assert_eq!(said(), [true]);
        assert_eq!(asked.take(), [7]);

        claim(AfterSave::CloseWindow(7)).answer(false);
        assert_eq!(said(), [false]);
        assert_eq!(asked.take(), [7]);

        let held = claim(AfterSave::CloseWindow(7));
        let carried = move || held.load_request();
        drop(carried);
        assert_eq!(said(), [false]);
        assert_eq!(asked.take(), [7]);

        let resume = || claim(AfterSave::Resume(PendingUnsavedAction::OpenNative));
        let decision = resume();
        assert!(matches!(
            decision.action().as_ref(),
            AfterSave::Resume(PendingUnsavedAction::OpenNative)
        ));
        assert_eq!(decision.load_request(), 3);
        drop(decision);
        resume().answer(true);
        assert_eq!(said(), [false; 0]);
        assert!(asked.borrow().is_empty());
    }

    #[test]
    fn the_prompt_hears_whether_its_own_design_was_saved() {
        for (current, allowed, expected) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            assert_eq!(
                saved_for_the_prompt(current, allowed),
                expected,
                "{current} {allowed}"
            );
        }
    }
}
