//! The pairing dialog's answers: what the driver does with the messages of its helper threads
//! (a code, a removal, a rename, the pending codes, the coordinator's name), the paired screen
//! and the clipboard. Every answer names the coordinator it was asked of and, where it is about
//! one device, that device; it is applied only while that is still what the dialog shows.

use super::{
    Ctx, Failed, Made, Msg, Run, helpers::certificate_text, is_focused, machine::Event, phase,
};
use crate::{
    control::backend::{CoordinatorBackend, Fingerprint, TokenId},
    gui::{
        app::{AppWindow, PairState},
        util::{
            clipboard::ClipboardError,
            clipboard_thread,
            code_life::{Look, show_in_banner, verdict},
            work::could_not_start,
        },
    },
};
use pleochroma_net::{admin::status::PendingToken, tls::fingerprint_from_hex};
use slint::{ComponentHandle, Image, SharedString};
use std::sync::Arc;

/// The coordinator refused the cancel of a code the user ended: the sentence goes to the
/// dialog's status line while the dialog is open, else to the window's banner, where the
/// dialog was.
fn on_cancel_failed(win: Option<&AppWindow>, text: &str) {
    let Some(win) = win else {
        return;
    };
    let st = win.global::<PairState>();
    if st.get_open() {
        st.set_notice(SharedString::from(text));
    } else {
        show_in_banner(win, text);
    }
}

impl Ctx {
    /// Applies every answer the helper threads have sent since the last tick.
    pub(super) fn drain_messages(&self) {
        while let Ok(msg) = self.rx.try_recv() {
            let win = self.window.upgrade();
            match msg {
                Msg::Issued {
                    generation,
                    backend,
                    result,
                } => self.on_issued(win.as_ref(), generation, backend, result),
                Msg::Revoked {
                    fingerprint,
                    backend,
                    result,
                } => self.on_revoked(win.as_ref(), &fingerprint, &backend, result),
                Msg::Renamed {
                    fingerprint,
                    backend,
                    result,
                } => self.on_renamed(win.as_ref(), &fingerprint, &backend, result),
                Msg::Pending { backend, pending } => {
                    self.on_pending(win.as_ref(), &backend, pending);
                }
                Msg::Named { backend, name } => self.on_named(win.as_ref(), &backend, &name),
                Msg::CancelFailed { text } => on_cancel_failed(win.as_ref(), &text),
            }
        }
    }

    /// A code was made by `backend` for request `generation`.
    pub(super) fn on_issued(
        &self,
        win: Option<&AppWindow>,
        generation: u64,
        backend: Arc<dyn CoordinatorBackend>,
        result: Result<Made, Failed>,
    ) {
        let current_backend = Arc::ptr_eq(&backend, &self.backend.get());
        let code = result.as_ref().ok().map(|made| made.issued.id);
        let mut run = Run::default();
        match result {
            Ok(made) => run.made = Some((backend, made)),
            Err(failed) => run.problem = Some(failed),
        }
        let event = Event::Issued {
            generation,
            current_backend,
            code,
        };
        self.feed_run(win, event, run);
    }

    /// The codes `backend` still lists, after events were lost.
    fn on_pending(
        &self,
        win: Option<&AppWindow>,
        backend: &Arc<dyn CoordinatorBackend>,
        pending: Option<Vec<PendingToken>>,
    ) {
        let Some(pending) = pending else {
            return;
        };
        if !Arc::ptr_eq(backend, &self.backend.get()) {
            return;
        }
        let (id, left) = {
            let s = self.state.borrow();
            let Some(live) = s.live.as_ref() else {
                return;
            };
            (live.id(), live.countdown().left())
        };
        let listed: Vec<TokenId> = pending.iter().map(|token| token.id).collect();
        // Events were lost: a code the coordinator no longer lists is over (the same verdict
        // the other code dialogs reach).
        if verdict(id, Vec::new(), true, move || listed, left) == Look::Ended {
            let event = Event::CodeEnded {
                id,
                focused: is_focused(win),
            };
            self.feed_run(win, event, Run::default());
        }
    }

    /// The name of the coordinator shown at the top of the dialog.
    fn on_named(&self, win: Option<&AppWindow>, backend: &Arc<dyn CoordinatorBackend>, name: &str) {
        if name.is_empty() || !Arc::ptr_eq(backend, &self.backend.get()) {
            return;
        }
        if let Some(win) = win {
            win.global::<PairState>()
                .set_coordinator_name(SharedString::from(name));
        }
    }

    /// Whether `fingerprint` on `backend` is the device the dialog shows now.
    fn is_target(&self, fingerprint: &str, backend: &Arc<dyn CoordinatorBackend>) -> bool {
        self.state.borrow().fingerprint.as_deref() == Some(fingerprint)
            && Arc::ptr_eq(backend, &self.backend.get())
    }

    /// The answer to "remove access" for `fingerprint`.
    pub(super) fn on_revoked(
        &self,
        win: Option<&AppWindow>,
        fingerprint: &str,
        backend: &Arc<dyn CoordinatorBackend>,
        result: Result<(), String>,
    ) {
        if !self.is_target(fingerprint, backend) {
            return;
        }
        let error_after_success = {
            let mut s = self.state.borrow_mut();
            s.removing = false;
            let failed = result.is_err();
            if !failed {
                s.removed = true;
            }
            failed && s.removed
        };
        let Some(win) = win else {
            return;
        };
        let st = win.global::<PairState>();
        match result {
            Ok(()) => {
                st.set_removed(true);
                st.set_notice(SharedString::new());
            }
            // A second click that failed must not put its error under a removal that worked.
            Err(_) if error_after_success => {}
            Err(error) => st.set_notice(SharedString::from(error)),
        }
    }

    /// What the answer to a rename of `fingerprint` puts under the dialog: the coordinator's
    /// reason when the rename failed for the device and the coordinator shown now, else nothing
    /// (a late answer for another device or coordinator is not this dialog's).
    pub(super) fn rename_notice(
        &self,
        fingerprint: &str,
        backend: &Arc<dyn CoordinatorBackend>,
        result: Result<(), String>,
    ) -> Option<String> {
        if !self.is_target(fingerprint, backend) {
            return None;
        }
        result.err()
    }

    /// The answer to a rename of `fingerprint`.
    pub(super) fn on_renamed(
        &self,
        win: Option<&AppWindow>,
        fingerprint: &str,
        backend: &Arc<dyn CoordinatorBackend>,
        result: Result<(), String>,
    ) {
        if let (Some(error), Some(win)) = (self.rename_notice(fingerprint, backend, result), win) {
            win.global::<PairState>()
                .set_notice(SharedString::from(error));
        }
    }

    // ---------------------------------------------------------------- paired

    /// The live code was claimed by `fingerprint` from `address`.
    pub(super) fn show_paired(&self, win: &AppWindow, fingerprint: &str, address: &str) {
        let Some(live) = self.state.borrow_mut().live.take() else {
            return;
        };
        // Used: nothing to cancel (the clipboard was cleared by the machine's action).
        live.release_claimed();
        let default_name = self.state.borrow().live_name.clone();
        {
            let mut s = self.state.borrow_mut();
            s.fingerprint = Some(fingerprint.to_owned());
            s.applied_name.clone_from(&default_name);
            s.removed = false;
            s.removing = false;
        }
        let st = win.global::<PairState>();
        st.set_qr(Image::default());
        st.set_link_shown(SharedString::new());
        st.set_device_ip(SharedString::from(address));
        st.set_device_name(SharedString::from(default_name.as_str()));
        st.set_device_certificate(SharedString::from(certificate_text(fingerprint)));
        st.set_device_access(SharedString::from("Viewer"));
        st.set_removed(false);
        st.set_notice(SharedString::new());
        st.set_phase(phase::PAIRED);
    }

    /// Applies the typed name to the paired device (a no-op when it did not change).
    pub(super) fn commit_name(&self, typed: &str) {
        let typed = typed.trim();
        let (fingerprint, applied, removed) = {
            let s = self.state.borrow();
            (s.fingerprint.clone(), s.applied_name.clone(), s.removed)
        };
        let Some(hex) = fingerprint else {
            return;
        };
        if removed {
            return;
        }
        let Some(win) = self.window.upgrade() else {
            return;
        };
        if typed.is_empty() {
            // An empty name is not a name: put the applied one back.
            win.global::<PairState>()
                .set_device_name(SharedString::from(applied));
            return;
        }
        if typed == applied {
            return;
        }
        let Some(fp) = fingerprint_from_hex(&hex) else {
            return;
        };
        self.state.borrow_mut().applied_name = typed.to_string();
        let name = typed.to_string();
        let backend = self.backend.get();
        let asked = Arc::clone(&backend);
        let target = hex.clone();
        self.send_from_thread(
            "pair-rename-device",
            backend,
            move |b| Msg::Renamed {
                fingerprint: hex,
                backend: asked,
                result: b.rename(&fp, &name),
            },
            |backend, error| Msg::Renamed {
                fingerprint: target,
                backend,
                result: Err(error),
            },
        );
    }

    /// "Not my device — remove access".
    pub(super) fn remove_device(&self) {
        let hex = {
            let s = self.state.borrow();
            // One request at a time: a second click waits for the answer of the first.
            if s.removing || s.removed {
                return;
            }
            s.fingerprint.clone()
        };
        let Some(hex) = hex else {
            return;
        };
        let Some(fp): Option<Fingerprint> = fingerprint_from_hex(&hex) else {
            if let Some(win) = self.window.upgrade() {
                win.global::<PairState>().set_notice(SharedString::from(
                    "This device's certificate could not be read. Remove it in Devices.",
                ));
            }
            return;
        };
        self.state.borrow_mut().removing = true;
        let backend = self.backend.get();
        let asked = Arc::clone(&backend);
        let target = hex.clone();
        self.send_from_thread(
            "pair-remove-device",
            backend,
            move |b| Msg::Revoked {
                fingerprint: hex,
                backend: asked,
                result: b.revoke(&fp),
            },
            |backend, error| Msg::Revoked {
                fingerprint: target,
                backend,
                result: Err(error),
            },
        );
    }

    // ---------------------------------------------------------------- the clipboard

    /// Copies the link of the live code. Only the computer tab has the button.
    pub(super) fn copy_link(&self) {
        let Some(win) = self.window.upgrade() else {
            return;
        };
        let link = {
            let mut s = self.state.borrow_mut();
            if s.machine.mode != 1 {
                return;
            }
            let Some(live) = s.live.as_mut() else {
                return;
            };
            let Some(link) = live.copy_source() else {
                return;
            };
            // Marked before the copy happens, so a close in between still clears the clipboard.
            live.mark_copied(true);
            link
        };
        // The clipboard is used on the clipboard thread; the notice appears when the copy has
        // happened.
        let started = clipboard_thread::copy_secret(&win.as_weak(), link, |win, result| {
            let st = win.global::<PairState>();
            match result {
                Ok(()) => {
                    st.set_copied(true);
                    st.set_notice(SharedString::new());
                }
                Err(error) => {
                    super::set_copied(false);
                    st.set_notice(match &error {
                        ClipboardError::Unavailable => SharedString::from(error.to_string()),
                        ClipboardError::Failed(_) => {
                            SharedString::from("The link could not be copied.")
                        }
                    });
                }
            }
        });
        if let Err(e) = started {
            super::set_copied(false);
            win.global::<PairState>()
                .set_notice(SharedString::from(could_not_start(&e)));
        }
    }

    /// Empties the clipboard if it still holds the link this dialog copied (the copy flag is
    /// the live code's own, as in the two other code dialogs).
    pub(super) fn clear_clipboard(&self) {
        if let Some(live) = self.state.borrow_mut().live.as_mut() {
            live.clear_clipboard();
        }
    }
}
