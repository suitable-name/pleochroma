//! Running a page's action (Cancel, Delete, Rename, ...) on the coordinator that is shown.
//!
//! A remote coordinator can take seconds to answer, so the action runs on a helper thread and
//! the answer comes back to the UI thread. The answer names its target and the backend it was
//! asked of: when the user switched coordinator meanwhile, the page can tell the answer is
//! for another coordinator and must not show it (or refresh) as if it were its own.

use crate::{
    blocks::thread_start::spawn_named,
    control::backend::CoordinatorBackend,
    gui::app::{ActiveBackend, AppWindow},
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
};

/// The outcome of one action, with what it was about and who it was asked of.
pub struct ActionAnswer {
    /// What the action was about, in words for the user ("Studio PC", "Render 3"); empty
    /// when the action has no single target.
    pub target: String,
    /// The coordinator the action was asked of.
    pub backend: Arc<dyn CoordinatorBackend>,
    /// Whether it worked; the error is plain words, never a token or a link.
    pub result: Result<(), String>,
}

impl ActionAnswer {
    /// Whether the page still shows the coordinator this answer comes from.
    #[must_use]
    pub fn is_for(&self, active: &ActiveBackend) -> bool {
        Arc::ptr_eq(&self.backend, &active.get())
    }

    /// The error line for the page: empty on success, else the reason led by the target
    /// ("Render 3: The coordinator did not answer.").
    #[must_use]
    pub fn error_text(&self) -> String {
        match &self.result {
            Ok(()) => String::new(),
            Err(reason) if self.target.is_empty() => reason.clone(),
            Err(reason) => format!("{}: {reason}", self.target),
        }
    }

    /// What the page shows for this answer: `None` when the user has switched to another
    /// coordinator since (leave the page alone), else the [`Self::error_text`] (empty on
    /// success, which clears an old error).
    #[must_use]
    pub fn text_for(&self, active: &ActiveBackend) -> Option<String> {
        self.is_for(active).then(|| self.error_text())
    }
}

/// Runs `action` on `backend` and wraps the outcome. A panic in the action becomes an error
/// instead of an answer that never comes.
fn execute<F>(backend: Arc<dyn CoordinatorBackend>, target: String, action: F) -> ActionAnswer
where
    F: FnOnce(&dyn CoordinatorBackend) -> Result<(), String>,
{
    let result = catch_unwind(AssertUnwindSafe(|| action(backend.as_ref())))
        .unwrap_or_else(|_| Err("The action stopped unexpectedly.".to_owned()));
    ActionAnswer {
        target,
        backend,
        result,
    }
}

/// The answer for an action whose thread could not start.
fn spawn_failure(
    backend: Arc<dyn CoordinatorBackend>,
    target: String,
    error: &std::io::Error,
) -> ActionAnswer {
    ActionAnswer {
        target,
        backend,
        result: Err(format!("Could not start the work: {error}")),
    }
}

/// Takes the finish handler out of its slot; it runs at most once.
fn take_done<D>(slot: &Mutex<Option<D>>) -> Option<D> {
    crate::blocks::lock::lock(slot).take()
}

/// Runs `action` on the shown coordinator on a helper thread, then calls `done` on the UI thread.
///
/// The thread is named `thread`. `done` gets the [`ActionAnswer`] (also when the thread could
/// not start; then at once). `done` is not called when the window is gone.
///
/// `target` is what the action is about, for the answer's error text.
pub fn run_action<F, D>(
    weak: &slint::Weak<AppWindow>,
    active: &ActiveBackend,
    thread: &'static str,
    target: impl Into<String>,
    action: F,
    done: D,
) where
    F: FnOnce(&dyn CoordinatorBackend) -> Result<(), String> + Send + 'static,
    D: FnOnce(&AppWindow, ActionAnswer) + Send + 'static,
{
    let target = target.into();
    let shown = active.get();
    let slot = Arc::new(Mutex::new(Some(done)));
    let spawned = spawn_named(thread, {
        let (slot, weak) = (Arc::clone(&slot), weak.clone());
        let (backend, target) = (Arc::clone(&shown), target.clone());
        move || {
            let answer = execute(backend, target, action);
            let Some(done) = take_done(&slot) else {
                return;
            };
            let _ = weak.upgrade_in_event_loop(move |window| done(&window, answer));
        }
    });
    if let Err(error) = spawned {
        let answer = spawn_failure(shown, target, &error);
        if let (Some(done), Some(window)) = (take_done(&slot), weak.upgrade()) {
            done(&window, answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::backend::{
        Capabilities, CoordinatorState, CoordinatorStatus, EventReceiver, Fingerprint, IssuedToken,
        JobId, LogLine, PeerRole, SettingsPatch, TokenId,
    };

    /// A backend that only needs to exist: two of them are two coordinators.
    struct Stub(u8);

    impl CoordinatorBackend for Stub {
        fn status(&self) -> CoordinatorStatus {
            CoordinatorStatus::minimal("Test", "0", 45, CoordinatorState::Stopped)
        }
        fn events(&self) -> EventReceiver {
            crate::control::events::event_channel().1
        }
        fn logs(&self, _min: tracing::Level, _limit: usize) -> Vec<LogLine> {
            Vec::new()
        }
        fn issue_token(&self, _role: PeerRole, _name: &str) -> Result<IssuedToken, String> {
            Err("not in this test".to_owned())
        }
        fn cancel_token(&self, _id: TokenId) -> Result<(), String> {
            Ok(())
        }
        fn revoke(&self, _fp: &Fingerprint) -> Result<(), String> {
            Ok(())
        }
        fn rename(&self, _fp: &Fingerprint, _name: &str) -> Result<(), String> {
            Ok(())
        }
        fn cancel_job(&self, _id: JobId) -> Result<(), String> {
            if self.0 == 0 {
                Ok(())
            } else {
                Err("The coordinator did not answer.".to_owned())
            }
        }
        fn delete_job(&self, _id: JobId) -> Result<(), String> {
            Ok(())
        }
        fn disconnect_worker(&self, _fp: &Fingerprint) -> Result<(), String> {
            Ok(())
        }
        fn apply_settings(&self, _patch: &SettingsPatch) -> Result<(), String> {
            Ok(())
        }
        fn restart(&self) -> Result<(), String> {
            Ok(())
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::monitor()
        }
    }

    fn backend(id: u8) -> Arc<dyn CoordinatorBackend> {
        Arc::new(Stub(id))
    }

    fn job() -> JobId {
        JobId::from_hex("00000000000000000000000000000001").expect("valid id")
    }

    #[test]
    fn the_answer_carries_target_backend_and_result() {
        let shown = backend(1);
        let answer = execute(Arc::clone(&shown), "Render 3".to_owned(), |b| {
            b.cancel_job(job())
        });
        assert_eq!(answer.target, "Render 3");
        assert!(Arc::ptr_eq(&answer.backend, &shown));
        assert_eq!(
            answer.result,
            Err("The coordinator did not answer.".to_owned())
        );
        assert_eq!(
            answer.error_text(),
            "Render 3: The coordinator did not answer."
        );
    }

    #[test]
    fn success_has_no_error_text() {
        let answer = execute(backend(0), "Render 3".to_owned(), |b| b.cancel_job(job()));
        assert_eq!(answer.result, Ok(()));
        assert_eq!(answer.error_text(), "");
    }

    #[test]
    fn an_error_without_a_target_is_the_bare_reason() {
        let answer = execute(backend(1), String::new(), |b| b.cancel_job(job()));
        assert_eq!(answer.error_text(), "The coordinator did not answer.");
    }

    #[test]
    fn a_panicking_action_becomes_an_error_answer() {
        let answer = execute(backend(0), "x".to_owned(), |_| panic!("boom"));
        assert_eq!(answer.error_text(), "x: The action stopped unexpectedly.");
    }

    #[test]
    fn a_failed_thread_start_names_its_reason() {
        let error = std::io::Error::other("no threads left");
        let answer = spawn_failure(backend(0), "Render 3".to_owned(), &error);
        assert_eq!(
            answer.error_text(),
            "Render 3: Could not start the work: no threads left"
        );
    }

    #[test]
    fn an_answer_is_dropped_once_another_coordinator_is_shown() {
        let first = backend(1);
        let active = ActiveBackend::new(Arc::clone(&first));
        let answer = execute(Arc::clone(&first), "Render 3".to_owned(), |b| {
            b.cancel_job(job())
        });
        assert!(answer.is_for(&active));
        assert_eq!(
            answer.text_for(&active).as_deref(),
            Some("Render 3: The coordinator did not answer.")
        );
        active.set(backend(2));
        assert!(!answer.is_for(&active));
        assert_eq!(answer.text_for(&active), None);
    }

    #[test]
    fn the_finish_handler_runs_at_most_once() {
        let slot = Mutex::new(Some(7_u8));
        assert_eq!(take_done(&slot), Some(7));
        assert_eq!(take_done(&slot), None);
    }
}
