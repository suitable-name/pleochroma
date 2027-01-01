//! The detail loads of one window: its two load workers, and the one guard every answer lands
//! through.

use super::{
    local_load::{self, LocalLoad},
    remote_load::{self, RemoteLoad},
    shared::clear_current_detail_display,
    target::DetailRequest,
};
#[cfg(test)]
use crate::gui::latest_worker::Turn;
use crate::{
    LibraryModel, MainWindow,
    gui::latest_worker::{LatestWorker, Refused},
};
use slint::ComponentHandle;
use std::rc::Rc;

/// Where the answer of a load goes: the window and the request it belongs to.
#[derive(Clone)]
pub(super) struct Answer {
    ui_weak: slint::Weak<MainWindow>,
    target: DetailRequest,
}

impl Answer {
    /// The answer to `target`, asked by the window `ui`.
    pub(super) fn new(ui: &MainWindow, target: DetailRequest) -> Self {
        Self {
            ui_weak: ui.as_weak(),
            target,
        }
    }

    /// The library row of the request.
    pub(super) const fn entry_id(&self) -> i64 {
        self.target.entry_id
    }

    /// Runs `apply` on the window thread, unless the window asks for something else by then.
    pub(super) fn post(self, apply: impl FnOnce(&MainWindow, DetailRequest) + Send + 'static) {
        let Self { ui_weak, target } = self;
        let _ = ui_weak.upgrade_in_event_loop(move |ui| land(&ui, target, apply));
    }

    /// Ends the load with `sentence`.
    pub(super) fn fail(self, sentence: String) {
        self.post(move |ui, target| load_failed(ui, target, &sentence));
    }
}

/// Calls `apply` only while `target` is what the window asks for.
fn land(ui: &MainWindow, target: DetailRequest, apply: impl FnOnce(&MainWindow, DetailRequest)) {
    if target.is_current(ui) {
        apply(ui, target);
    }
}

/// Reports that the design of `target` could not be loaded: the selection made at the click is
/// dropped, the pane is cleared and shows `sentence`. A design that is gone or unreadable never
/// stays "selected".
pub(super) fn load_failed(ui: &MainWindow, target: DetailRequest, sentence: &str) {
    crate::gui::editor::planned_stone::selection_failed(ui, target.entry_id);
    clear_current_detail_display(ui);
    crate::gui::library::status::set(
        ui,
        crate::gui::library::status::StatusOwner::Detail,
        sentence,
    );
}

/// The sentence for a load that panicked with `text`.
fn panicked_sentence(text: &str) -> String {
    format!("The design could not be loaded: {text}")
}

/// The detail loads of one window.
///
/// The window's selection callback owns it (an `Rc` it captures), so it lives and is released
/// with the window, and it is handed to the loads explicitly. It has one worker for the local
/// library and one for a remote one, so a local design never waits for the network. Each runs one
/// load at a time with at most one waiting, so clicking through many rows never starts many
/// threads, and a load of one library cancels the load of the other. Whether an answer is still
/// wanted is decided on the window thread, by the pane's request number.
pub(in crate::gui::library) struct DetailLoader {
    local: LatestWorker<LocalLoad>,
    remote: LatestWorker<RemoteLoad>,
}

impl DetailLoader {
    /// A new loader. Each worker thread starts with its first load.
    pub(in crate::gui::library) fn new() -> Rc<Self> {
        Rc::new(Self {
            local: LatestWorker::new(
                "library-detail",
                |load: &LocalLoad| load.answer.clone(),
                local_load::run,
                |answer: Answer, text: &str| answer.fail(panicked_sentence(text)),
            ),
            remote: LatestWorker::new(
                "library-detail-remote",
                |load: &RemoteLoad| load.answer.clone(),
                remote_load::run,
                |answer: Answer, text: &str| answer.fail(panicked_sentence(text)),
            ),
        })
    }

    /// A loader whose workers run the closures of a test.
    #[cfg(test)]
    fn with_handlers(
        local: impl FnMut(LocalLoad, &Turn) + Send + 'static,
        remote: impl FnMut(RemoteLoad, &Turn) + Send + 'static,
        failed: impl FnMut(Answer, &str) + Send + Clone + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            local: LatestWorker::new(
                "test-detail-local",
                |load: &LocalLoad| load.answer.clone(),
                local,
                failed.clone(),
            ),
            remote: LatestWorker::new(
                "test-detail-remote",
                |load: &RemoteLoad| load.answer.clone(),
                remote,
                failed,
            ),
        })
    }

    /// Cancels the remote load and hands `load` to the local worker. `Ok(Some(old))` is the
    /// waiting load it replaced.
    pub(super) fn submit_local(
        &self,
        load: LocalLoad,
    ) -> Result<Option<LocalLoad>, Refused<LocalLoad>> {
        self.remote.cancel();
        self.local.submit(load)
    }

    /// Cancels the local load and hands `load` to the remote worker. `Ok(Some(old))` is the
    /// waiting load it replaced.
    pub(super) fn submit_remote(
        &self,
        load: RemoteLoad,
    ) -> Result<Option<RemoteLoad>, Refused<RemoteLoad>> {
        self.local.cancel();
        self.remote.submit(load)
    }

    /// The window's id (`LibraryModel.detail_loader_owner`): the loader's own address, which no
    /// other live window's loader shares.
    pub(in crate::gui::library) fn window_id(self: &Rc<Self>) -> u64 {
        u64::try_from(Rc::as_ptr(self).addr()).unwrap_or_default()
    }
}

/// Makes the window's loader and records its id on `ui`; the caller keeps the `Rc`.
pub(in crate::gui::library) fn new_detail_loader(ui: &MainWindow) -> Rc<DetailLoader> {
    let loader = DetailLoader::new();
    ui.global::<LibraryModel>()
        .set_detail_loader_owner(loader.window_id().to_string().into());
    loader
}

#[cfg(test)]
mod tests {
    use super::{
        Answer, DetailLoader, DetailRequest, LocalLoad, MainWindow, RemoteLoad, Turn,
        clear_current_detail_display, land, load_failed, new_detail_loader, panicked_sentence,
    };
    use crate::{
        FileItem, LibraryModel,
        bridge::{library::source::LibrarySource, render_thread::RenderContext},
        gui::{
            batch::test_records::store_design_file,
            library::detail::local_load::load_diagram_detail,
            library::detail::target::CommittedDetail,
            solid_preview::preview_state::{NullSink, SolidPreviewState},
        },
        harness_support::refuse_next_thread,
        settings::WorkerSettings,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_library_mirror::MirrorHandle;
    use pleochroma_vault::db::sqlite::Database;
    use slint::{ComponentHandle, Model, ModelRc, VecModel};
    use std::{
        rc::Rc,
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    fn library() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory database opens"),
        ))
    }

    /// An answer whose window is gone, so nothing lands.
    fn unheard_answer() -> Answer {
        Answer {
            ui_weak: slint::Weak::default(),
            target: CommittedDetail::for_test(1, "1", "x").request,
        }
    }

    /// A remote load whose empty worker address ends it before any connection is tried.
    fn remote_load() -> RemoteLoad {
        RemoteLoad {
            answer: unheard_answer(),
            worker: WorkerSettings::default(),
            source: Arc::new(Mutex::new(LibrarySource::Local)),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            preview_state: SolidPreviewState::new(Arc::new(NullSink)),
        }
    }

    fn local_load() -> LocalLoad {
        LocalLoad {
            entry_id: 1,
            db: library(),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            preview_state: SolidPreviewState::new(Arc::new(NullSink)),
            answer: unheard_answer(),
        }
    }

    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_refused_remote_load_is_handed_back() {
        let loader = DetailLoader::new();

        let fault = refuse_next_thread("library-detail-remote");
        assert!(loader.submit_remote(remote_load()).is_err());
        assert!(fault.reached());

        assert!(matches!(loader.submit_remote(remote_load()), Ok(None)));
    }

    #[test]
    fn a_load_from_the_other_library_is_cancelled() {
        let (local_started_tx, local_started) = mpsc::channel();
        let (local_gate, local_wait) = mpsc::channel::<()>();
        let (local_seen_tx, local_seen) = mpsc::channel();
        let (remote_started_tx, remote_started) = mpsc::channel();
        let (remote_gate, remote_wait) = mpsc::channel::<()>();
        let (remote_seen_tx, remote_seen) = mpsc::channel();
        let loader = DetailLoader::with_handlers(
            move |_: LocalLoad, turn: &Turn| {
                local_started_tx.send(()).expect("the test listens");
                local_wait.recv_timeout(WAIT).expect("the gate opens");
                local_seen_tx
                    .send(turn.superseded())
                    .expect("the test listens");
            },
            move |_: RemoteLoad, turn: &Turn| {
                remote_started_tx.send(()).expect("the test listens");
                remote_wait.recv_timeout(WAIT).expect("the gate opens");
                remote_seen_tx
                    .send(turn.superseded())
                    .expect("the test listens");
            },
            |_: Answer, _: &str| {},
        );

        loader.submit_remote(remote_load()).expect("it starts");
        remote_started.recv_timeout(WAIT).expect("the load runs");
        loader.submit_local(local_load()).expect("it starts");
        remote_gate.send(()).expect("the load waits");
        assert_eq!(remote_seen.recv_timeout(WAIT), Ok(true));

        local_started.recv_timeout(WAIT).expect("the load runs");
        loader.submit_remote(remote_load()).expect("it starts");
        local_gate.send(()).expect("the load waits");
        assert_eq!(local_seen.recv_timeout(WAIT), Ok(true));

        remote_started.recv_timeout(WAIT).expect("the load runs");
        remote_gate.send(()).expect("the load waits");
        assert_eq!(remote_seen.recv_timeout(WAIT), Ok(false));
    }

    #[test]
    fn the_flag_of_a_turn_ends_the_request_of_its_session() {
        let (number_tx, numbers) = mpsc::channel();
        let (ended_tx, ended) = mpsc::channel();
        let mut count = 0_u32;
        let loader = DetailLoader::with_handlers(
            |_: LocalLoad, _: &Turn| {},
            move |_: RemoteLoad, turn: &Turn| {
                let handle = MirrorHandle::from(turn.shared());
                count += 1;
                number_tx.send(count).expect("the test listens");
                if count == 1 {
                    // As a request does that gets no answer.
                    while !handle.is_cancelled() {
                        std::thread::yield_now();
                    }
                    ended_tx.send(()).expect("the test listens");
                }
            },
            |_: Answer, _: &str| {},
        );

        loader.submit_remote(remote_load()).expect("it starts");
        assert_eq!(numbers.recv_timeout(WAIT), Ok(1));
        loader.submit_remote(remote_load()).expect("it waits");

        assert_eq!(numbers.recv_timeout(WAIT), Ok(2));
        assert_eq!(ended.recv_timeout(WAIT), Ok(()));
    }

    #[test]
    fn a_panicking_load_ends_with_a_sentence() {
        assert_eq!(
            panicked_sentence("index out of bounds"),
            "The design could not be loaded: index out of bounds"
        );
        let (failed_tx, failed) = mpsc::channel();
        let (ran_tx, ran) = mpsc::channel();
        let mut first = true;
        let loader = DetailLoader::with_handlers(
            |_: LocalLoad, _: &Turn| {},
            move |_: RemoteLoad, _: &Turn| {
                assert!(!std::mem::take(&mut first), "index out of bounds");
                ran_tx.send(()).expect("the test listens");
            },
            move |_: Answer, text: &str| {
                failed_tx
                    .send(panicked_sentence(text))
                    .expect("the test listens");
            },
        );

        loader.submit_remote(remote_load()).expect("it starts");
        let told = failed.recv_timeout(WAIT).expect("the panic is told");
        assert!(
            told.starts_with("The design could not be loaded: ")
                && told.contains("index out of bounds"),
            "{told}"
        );
        loader.submit_remote(remote_load()).expect("it starts");
        assert_eq!(ran.recv_timeout(WAIT), Ok(()));
        assert!(failed.try_recv().is_err());
    }

    #[test]
    fn an_answer_lands_only_for_the_request_on_screen() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let mut seen = Vec::new();
            let mut answer = |target: DetailRequest| {
                land(&ui, target, |_, target| seen.push(target.entry_id));
                seen.clone()
            };

            let first = DetailRequest::begin(&ui, 7);
            assert_eq!(answer(first), [7]);
            // The same row again.
            let second = DetailRequest::begin(&ui, 7);
            assert_eq!(answer(first), [7]);
            assert_eq!(answer(second), [7, 7]);
            clear_current_detail_display(&ui);
            assert_eq!(answer(second), [7, 7]);
        });
    }

    #[test]
    fn a_failed_load_empties_the_pane_and_says_why() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let target = DetailRequest::begin(&ui, 7);
            let model = ui.global::<LibraryModel>();
            model.set_selected_entry_id(7);
            model.set_current_files(ModelRc::new(VecModel::from(vec![FileItem::default()])));

            load_failed(&ui, target, "The design could not be loaded: x");

            assert_eq!(model.get_selected_entry_id(), -1);
            assert_eq!(model.get_requested_entry_id(), -1);
            assert_eq!(model.get_current_files().row_count(), 0);
            assert_eq!(
                model.get_detail_status().as_str(),
                "The design could not be loaded: x"
            );
        });
    }

    #[test]
    fn a_refused_load_is_told_and_never_runs_in_the_click() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let db = library();
            let id = {
                let guard = db.lock().expect("the library");
                store_design_file(&guard, "one.psdd", b"a design".to_vec())
            };
            let loader = new_detail_loader(&ui);
            let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
            let preview_state = SolidPreviewState::new(Arc::new(NullSink));
            let click = || {
                load_diagram_detail(&ui, &loader, &db, &render_ctx, &preview_state, id);
            };
            let model = ui.global::<LibraryModel>();

            let fault = refuse_next_thread("library-detail");
            // A load inside the click would wait for this guard for ever.
            let guard = db.lock().expect("the library");
            click();
            drop(guard);
            assert!(fault.reached());
            assert_eq!(
                model.get_detail_status().as_str(),
                "The design could not be loaded: the worker thread could not be created (refused by the UI harness)."
            );
            assert_eq!(model.get_requested_entry_id(), -1);

            click();
            assert_eq!(i64::from(model.get_requested_entry_id()), id);
        });
    }

    #[test]
    fn the_detail_loader_belongs_to_its_window_and_is_released_with_it() {
        let first = DetailLoader::new();
        let second = DetailLoader::new();
        assert_ne!(first.window_id(), second.window_id());

        let released = Rc::downgrade(&first);
        drop(first);
        assert!(
            released.upgrade().is_none(),
            "the loader outlived its window"
        );
    }

    #[test]
    fn a_load_that_panics_reaches_the_failure_handler_with_its_text() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let (ran_tx, ran) = mpsc::channel();
            let (failed_tx, failed) = mpsc::channel();
            let loader = DetailLoader::with_handlers(
                move |load: LocalLoad, _: &Turn| {
                    ran_tx.send(load.entry_id).expect("the test listens");
                    panic!("boom");
                },
                |_: RemoteLoad, _: &Turn| {},
                move |_: Answer, text: &str| {
                    failed_tx
                        .send(panicked_sentence(text))
                        .expect("the test listens");
                },
            );
            let load = LocalLoad {
                entry_id: 7,
                db: library(),
                render_ctx: Arc::new(Mutex::new(RenderContext::default())),
                preview_state: SolidPreviewState::new(Arc::new(NullSink)),
                answer: Answer::new(&ui, DetailRequest::begin(&ui, 7)),
            };

            let replaced = loader.submit_local(load).expect("the worker starts");

            assert!(replaced.is_none());
            let wait = Duration::from_secs(10);
            assert_eq!(ran.recv_timeout(wait), Ok(7));
            assert_eq!(
                failed.recv_timeout(wait),
                Ok("The design could not be loaded: boom".to_owned())
            );
        });
    }
}
