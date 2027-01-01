//! The code half of the pairing dialog's driver: asking for a code on a helper thread, showing
//! the one that came back, and giving it up again.

use super::{
    Ctx, Failed, Made, Msg, Run,
    helpers::{draw_qr, validity_text},
    machine::Event,
    make_code, phase,
};
use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::backend::CoordinatorBackend,
    gui::{
        app::{AppWindow, PairState, ShellState},
        util::{
            clock_text,
            code_life::{LiveCode, clipboard_line, code_lifetime},
            mask_link,
        },
    },
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::sync::Arc;

impl Ctx {
    /// Runs `job` on a helper thread named `thread`, against `backend`, and sends the message
    /// it returns to the dialog. When the thread cannot start, `failed` makes the message.
    pub(super) fn send_from_thread(
        &self,
        thread: &str,
        backend: Arc<dyn CoordinatorBackend>,
        job: impl FnOnce(&dyn CoordinatorBackend) -> Msg + Send + 'static,
        failed: impl FnOnce(Arc<dyn CoordinatorBackend>, String) -> Msg,
    ) {
        self.send_from_thread_with(&SystemThreads, thread, backend, job, failed);
    }

    /// [`Self::send_from_thread`] with the step that starts the thread given: a refused start
    /// puts the `failed` message in the dialog's queue before this returns, and `job` never runs.
    pub(super) fn send_from_thread_with(
        &self,
        starter: &impl ThreadStarter,
        thread: &str,
        backend: Arc<dyn CoordinatorBackend>,
        job: impl FnOnce(&dyn CoordinatorBackend) -> Msg + Send + 'static,
        failed: impl FnOnce(Arc<dyn CoordinatorBackend>, String) -> Msg,
    ) {
        let tx = self.tx.clone();
        let for_thread = Arc::clone(&backend);
        let spawned = starter.start(thread, move || {
            let _ = tx.send(job(for_thread.as_ref()));
        });
        if let Err(error) = spawned {
            let _ = self.tx.send(failed(
                backend,
                format!("Could not start the work: {error}"),
            ));
        }
    }

    /// Shows "Making a code…" and asks for the code of request `generation`.
    pub(super) fn request_code(&self, win: Option<&AppWindow>, generation: u64) {
        let mode = self.state.borrow().machine.mode;
        let local = win.is_some_and(|win| !win.global::<ShellState>().get_remote());
        if let Some(win) = win {
            let st = win.global::<PairState>();
            st.set_phase(phase::MAKING);
            st.set_qr(Image::default());
            st.set_link_shown(SharedString::new());
            st.set_copied(false);
        }
        self.start_request(mode, generation, local);
    }

    /// Starts the helper thread that makes a code. Returns at once: the device list, the code
    /// and the adapter scan all run on the thread, and the answer comes back as a message.
    pub(super) fn start_request(&self, mode: i32, generation: u64, local: bool) {
        let backend = self.backend.get();
        let asked = Arc::clone(&backend);
        self.send_from_thread(
            "pair-issue-code",
            backend,
            move |b| Msg::Issued {
                generation,
                backend: asked,
                result: make_code(b, mode, local),
            },
            |backend, error| Msg::Issued {
                generation,
                backend,
                result: Err(Failed::text(error)),
            },
        );
    }

    /// Asks the shown coordinator for its name on a helper thread.
    pub(super) fn ask_name(&self) {
        let backend = self.backend.get();
        let asked = Arc::clone(&backend);
        self.send_from_thread(
            "pair-coordinator-name",
            backend,
            move |b| Msg::Named {
                backend: asked,
                name: b.status().name,
            },
            |backend, _| Msg::Named {
                backend,
                name: String::new(),
            },
        );
    }

    /// Asks the shown coordinator which codes still wait, after events were lost.
    pub(super) fn ask_pending(&self) {
        let backend = self.backend.get();
        let asked = Arc::clone(&backend);
        self.send_from_thread(
            "pair-pending-codes",
            backend,
            move |b| Msg::Pending {
                backend: asked,
                pending: Some(b.status().pending_tokens),
            },
            |backend, _| Msg::Pending {
                backend,
                pending: None,
            },
        );
    }

    /// Shows a code that was just made by `backend`.
    pub(super) fn show_code(
        &self,
        win: &AppWindow,
        backend: Arc<dyn CoordinatorBackend>,
        made: Made,
    ) {
        let Made { issued, chips } = made;
        // The reply carries the lifetime that is left, counted by the coordinator when it
        // answered: no clock of this computer is compared with the coordinator's. From
        // `LiveCode::new` on every path that drops the link (the QR failing included) wipes it,
        // and the answer carries the name the coordinator stored for the code.
        let remaining = code_lifetime(issued.expires_in_secs);
        let (live, default_name) = LiveCode::new(backend, issued);
        let tab_mode = self.state.borrow().machine.mode;
        let st = win.global::<PairState>();

        let live = if tab_mode == 0 {
            match draw_qr(live) {
                Ok((live, image)) => {
                    st.set_qr(image);
                    st.set_link_shown(SharedString::new());
                    live
                }
                Err(failed) => {
                    let run = Run {
                        problem: Some(failed),
                        ..Run::default()
                    };
                    self.feed_run(Some(win), Event::ShowFailed, run);
                    return;
                }
            }
        } else {
            st.set_qr(Image::default());
            st.set_link_shown(SharedString::from(mask_link(live.link())));
            live
        };
        st.set_addresses(ModelRc::new(VecModel::from(
            chips
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
        st.set_fraction(1.0);
        st.set_remaining_text(SharedString::from(clock_text(remaining)));
        st.set_validity_text(SharedString::from(validity_text(remaining)));
        st.set_copied(false);
        st.set_clipboard_line(SharedString::from(clipboard_line(false, false)));
        st.set_phase(phase::WAITING);

        let mut s = self.state.borrow_mut();
        s.live = Some(live);
        s.live_name = default_name;
    }

    /// Cancels the live code, if any, and clears the clipboard if it still holds its link. When
    /// `asked` (the user ended the code) a coordinator that refuses the cancel is told to the
    /// dialog as a [`Msg::CancelFailed`]; otherwise a refusal is only logged.
    pub(super) fn release_code(&self, asked: bool) {
        let live = self.state.borrow_mut().live.take();
        if let Some(live) = live {
            if asked {
                let tx = self.tx.clone();
                live.cancel_reporting("pair-cancel-code", move |text| {
                    let _ = tx.send(Msg::CancelFailed { text });
                });
            } else {
                live.cancel("pair-cancel-code");
            }
        }
    }
}
