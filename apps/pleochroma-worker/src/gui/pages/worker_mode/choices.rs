//! The saved choices of the Help another coordinator page: slots, mode, threads and the
//! certificate folder, how they are shown, and how a change is saved off the UI thread.

use super::{Ctx, with_ctx};
use crate::{
    gui::{
        app::WorkerModeState,
        pages::{
            picker::{self, Kind, Request},
            render_rows::{mode_from_index, mode_index},
            worker_support::{MAX_SLOTS, cert_dir_for, folder_change_refusal, saved_text},
        },
        util::work::{could_not_start, off_ui_thread},
    },
    settings::{self, CoordinatorSettings, RunMode},
};
use slint::{ComponentHandle, SharedString};
use std::{path::PathBuf, rc::Rc};

impl Ctx {
    /// Shows the saved choices: slots, mode, threads, the certificate folder, the saved
    /// connection and whether this computer is set to help.
    pub(super) fn load_choices(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let saved = settings::current();
        let state = window.global::<WorkerModeState>();
        state.set_slots(
            i32::try_from(saved.worker_slots)
                .unwrap_or(2)
                .clamp(1, MAX_SLOTS),
        );
        state.set_mode(mode_index(saved.worker_mode.into()));
        state.set_threads(i32::try_from(saved.worker_threads).unwrap_or(0));
        let folder = cert_dir_for(&saved);
        state.set_cert_folder(folder.display().to_string().into());
        state.set_cert_custom(saved.worker_cert_dir.is_some());
        state.set_run_worker(saved.run == RunMode::Worker);
        // The saved connection is shown only when its certificate is there: that reads the
        // folder, so it is looked at off the UI thread.
        let started = off_ui_thread(
            &self.window,
            "worker-mode-saved",
            move || saved_text(&saved, &folder),
            |window, text| {
                window
                    .global::<WorkerModeState>()
                    .set_saved_text(text.into());
            },
        );
        if let Err(e) = started {
            self.show_page_error(could_not_start(&e));
        }
    }

    pub(super) fn set_slots(&self, slots: i32) {
        let slots = slots.clamp(1, MAX_SLOTS);
        let wanted = u32::try_from(slots).unwrap_or(2);
        self.save(move |s| s.worker_slots = wanted);
        if let Some(window) = self.window.upgrade() {
            window.global::<WorkerModeState>().set_slots(slots);
        }
    }

    pub(super) fn set_mode(&self, index: i32) {
        let mode = mode_from_index(index);
        self.save(move |s| s.worker_mode = mode.into());
        if let Some(window) = self.window.upgrade() {
            window
                .global::<WorkerModeState>()
                .set_mode(mode_index(mode));
        }
    }

    pub(super) fn set_threads(&self, threads: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<WorkerModeState>();
        let threads = threads.clamp(0, state.get_max_threads());
        let wanted = u32::try_from(threads).unwrap_or(0);
        self.save(move |s| s.worker_threads = wanted);
        state.set_threads(threads);
    }

    /// Saves a change of the settings off the UI thread (the settings file is written); a
    /// refusal shows as the page's problem and `after` runs on the UI thread when it was saved.
    pub(super) fn save_then(
        &self,
        change: impl FnOnce(&mut CoordinatorSettings) + Send + 'static,
        after: impl FnOnce(&Rc<Self>) + Send + 'static,
    ) {
        self.save_then_or(change, after, |_| {});
    }

    /// [`Self::save_then`] that also runs `refused` on the UI thread, after the page's problem
    /// is shown, when the change was not saved (or no thread could save it).
    pub(super) fn save_then_or(
        &self,
        change: impl FnOnce(&mut CoordinatorSettings) + Send + 'static,
        after: impl FnOnce(&Rc<Self>) + Send + 'static,
        refused: impl FnOnce(&Rc<Self>) + Send + 'static,
    ) {
        let started = self.writes.run(
            &self.window,
            move || settings::update(change),
            move |_window, result| match result {
                Ok(()) => with_ctx(after),
                Err(reason) => with_ctx(|ctx| {
                    ctx.show_page_error(reason);
                    refused(ctx);
                }),
            },
        );
        if let Err(e) = started {
            self.show_page_error(could_not_start(&e));
        }
    }

    /// [`Self::save_then`] with nothing to do afterwards.
    pub(super) fn save(&self, change: impl FnOnce(&mut CoordinatorSettings) + Send + 'static) {
        self.save_then(change, |_| {});
    }

    /// Shows the page's own problem (outside the status card).
    pub(super) fn show_page_error(&self, text: impl Into<SharedString>) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<WorkerModeState>()
                .set_page_error(text.into());
        }
    }

    /// "Choose folder…": the owner picks where the certificate lives.
    pub(super) fn choose_folder(&self) {
        // The dialog runs on a helper thread; the choice comes back to the UI thread.
        let request = Request::new(Kind::Folder, "Choose the certificate folder");
        let started = picker::pick(&self.window, &request, |_window, path| {
            with_ctx(|ctx| ctx.change_folder(Some(path)));
        });
        if let Err(reason) = started {
            self.show_page_error(reason);
        }
    }

    /// Uses `folder` (or the per-user default for `None`) for the certificate.
    ///
    /// A folder chosen while a join runs (the picker has no parent window, so the page stays
    /// usable behind it) is refused: the join keeps the folder it started with.
    pub(super) fn change_folder(&self, folder: Option<PathBuf>) {
        let busy = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<WorkerModeState>().get_busy());
        let active = self.inner.borrow().handle.is_some();
        if let Some(reason) = folder_change_refusal(active, busy) {
            self.show_page_error(reason);
            return;
        }
        // A claim that was cancelled but is still out saves into the folder it began with,
        // and Connect may join it again.
        if !self.inner.borrow().claiming.is_empty() {
            self.show_page_error(
                "The coordinator has not answered the last link yet. Choose the folder in a \
                 moment.",
            );
            return;
        }
        self.save_then(|s| s.worker_cert_dir = folder, |ctx| ctx.load_choices());
    }
}
