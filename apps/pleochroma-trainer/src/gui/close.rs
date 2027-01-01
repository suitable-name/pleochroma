//! Closing the window without ever blocking the UI thread.
//!
//! A close request while training or with unsaved weights raises `close_prompt`. Closing for
//! real signals Shutdown, shows "Stopping" and keeps the window until the worker thread
//! has ended (the timer polls it); a second close request while stopping quits at once.

use std::rc::Rc;

use slint::{CloseRequestResponse, ComponentHandle};

use super::{
    Gui,
    worker_handle::{CloseAction, ClosePhase, close_action},
};
use crate::AppWindow;

impl Gui {
    pub(super) fn install_close_handler(self: &Rc<Self>, window: &AppWindow) {
        let gui = self.clone();
        window
            .window()
            .on_close_requested(move || gui.on_close_requested());
    }

    fn on_close_requested(&self) -> CloseRequestResponse {
        self.poll_import_export();
        if self.import_export.borrow().is_some() {
            self.notify("Wait for the run export to finish before closing.", false);
            return CloseRequestResponse::KeepWindowShown;
        }
        let (training, dirty) = self
            .with_c(|c| (c.get_is_training(), c.get_weights_dirty()))
            .unwrap_or((false, false));
        let finished = self.worker.borrow().is_finished();
        if self.database.get().is_some() && !finished {
            self.notify("Finish or cancel the library change before closing.", false);
            return CloseRequestResponse::KeepWindowShown;
        }
        if self.checkpoint.get().is_some() && !finished {
            self.notify(
                "Finish or cancel the checkpoint selection before closing.",
                false,
            );
            return CloseRequestResponse::KeepWindowShown;
        }
        if finished
            && matches!(
                self.phase.get(),
                ClosePhase::ChoosingFile(_) | ClosePhase::SavingFirst(_)
            )
        {
            self.tick();
            if matches!(
                self.phase.get(),
                ClosePhase::ChoosingFile(_) | ClosePhase::SavingFirst(_)
            ) {
                self.restore_close_prompt();
            }
        }
        match close_action(
            training || self.run_pending.get().is_some(),
            dirty,
            finished,
            self.phase.get(),
        ) {
            CloseAction::Hide => {
                self.remember_window_size();
                CloseRequestResponse::HideWindow
            }
            CloseAction::Prompt => {
                self.with_c(|c| c.set_close_prompt(true));
                CloseRequestResponse::KeepWindowShown
            }
            CloseAction::BeginStop => {
                self.begin_stop();
                CloseRequestResponse::KeepWindowShown
            }
            CloseAction::Wait => CloseRequestResponse::KeepWindowShown,
        }
    }

    /// Asks the worker to stop; the window closes from the timer when its thread has ended.
    pub(super) fn begin_stop(&self) {
        self.phase.set(ClosePhase::Stopping);
        self.clear_checkpoint_request();
        self.remember_window_size();
        self.worker.borrow().begin_shutdown();
        self.with_c(|c| {
            c.set_close_prompt(false);
            c.set_is_training(false);
            c.set_status("Stopping".into());
            c.set_busy_text(
                "Stopping the trainer… (close the window again to quit at once)".into(),
            );
        });
    }

    /// "Save and Close": choose a file, write the checkpoint, then stop.
    pub(super) fn close_save(self: &Rc<Self>) {
        self.save_weights(true);
    }

    pub(super) fn restore_close_prompt(&self) {
        self.phase.set(ClosePhase::Open);
        self.set_file_pending(false);
        self.with_c(|c| c.set_close_prompt(true));
    }

    pub(super) fn close_discard(&self) {
        if self.phase.get() == ClosePhase::Open {
            self.begin_stop();
        }
    }

    pub(super) fn close_cancel(&self) {
        if self.phase.get() == ClosePhase::Open {
            self.with_c(|c| c.set_close_prompt(false));
        }
    }
}
