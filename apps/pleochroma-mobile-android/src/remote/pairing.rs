//! Pairing by link: the confirm sheet, the claim and the install of the new credentials.

use super::{
    PostPair, RUNTIME, ask_render_remote, bridge, connection::start, interrupt,
    local_network::{local_network_granted, with_local_network},
    record_render_connection, rediscovery::stop_rediscovery, should_ask_render_remote,
};
use crate::{AppWindow, JobRow, RemoteModel, Shell, push::toast};
use pleochroma_mobile_core::{
    layout::Destination,
    remote::{self, PairedServer},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use zeroize::Zeroizing;

/// Connects the pairing callbacks: the pasted link, the scanner and the confirm sheet.
pub(super) fn wire_pairing(window: &AppWindow) {
    let model = window.global::<RemoteModel>();
    let weak = window.as_weak();
    model.on_pair_from_text(move || {
        if let Some(window) = weak.upgrade() {
            let model = window.global::<RemoteModel>();
            let text = Zeroizing::new(model.get_link_text().to_string());
            model.set_link_text("".into());
            begin_pairing(&window, &text);
        }
    });
    let weak = window.as_weak();
    model.on_scan_qr(move || {
        if let Some(window) = weak.upgrade() {
            // The camera permission is asked inside the scanner, at this tap.
            if let Err(message) = bridge::start_qr_scan() {
                toast::show(&window, &message);
            }
        }
    });
    let weak = window.as_weak();
    model.on_pair_confirm(move || {
        if let Some(window) = weak.upgrade() {
            if !local_network_granted() {
                // The sheet waits for the system dialog; a second tap does nothing.
                window.global::<RemoteModel>().set_pair_busy(true);
            }
            with_local_network(&window, confirm_pairing);
        }
    });
    let weak = window.as_weak();
    model.on_pair_cancel(move || {
        if let Some(window) = weak.upgrade() {
            dismiss_pairing(&window);
        }
    });
}

/// Shows the sheet's plain-word error (the sheet's question is replaced by it).
pub(super) fn show_pair_error(model: &RemoteModel<'_>, message: &str) {
    model.set_pair_busy(false);
    model.set_pair_name("".into());
    model.set_pair_address("".into());
    model.set_pair_replaces("".into());
    model.set_pair_error(message.into());
    model.set_pair_open(true);
}

/// Reads a pairing link and opens the confirm sheet for it (on the UI thread). Nothing
/// connects until the user taps Pair. A link that cannot be used, or one that is for a
/// render computer, opens the sheet with a plain sentence instead.
pub(super) fn begin_pairing(window: &AppWindow, text: &str) {
    let shell = window.global::<Shell>();
    shell.set_destination(3);
    shell.set_more_page(4);
    let model = window.global::<RemoteModel>();
    // The core's destination follows the shell's (the navigation bar sets both).
    if let Some(state) = RUNTIME.with(|value| {
        value
            .borrow()
            .as_ref()
            .map(|runtime| Rc::clone(&runtime.state))
    }) && let Ok(mut app) = state.try_borrow_mut()
    {
        app.set_destination(Destination::More);
    }
    let state = RUNTIME.with(|value| {
        let guard = value.borrow();
        let runtime = guard.as_ref()?;
        if runtime.installing || runtime.forgetting || runtime.pairing {
            return None;
        }
        Some(Rc::clone(&runtime.state))
    });
    let Some(state) = state else {
        show_pair_error(
            &model,
            "Credentials are being changed. Open the link again in a moment.",
        );
        return;
    };
    match remote::read_pairing_link(text) {
        Ok(offer) => {
            let replaces = {
                let app = state.borrow();
                let remote = &app.settings.remote;
                if !remote.enrolled {
                    String::new()
                } else if remote.name.trim().is_empty() {
                    "the computer this phone is paired with".to_owned()
                } else {
                    remote.name.trim().to_owned()
                }
            };
            model.set_pair_error("".into());
            model.set_pair_busy(false);
            model.set_pair_name(offer.name().as_str().into());
            model.set_pair_address(offer.address_summary().as_str().into());
            model.set_pair_replaces(replaces.as_str().into());
            model.set_pair_open(true);
            RUNTIME.with(|value| {
                if let Some(runtime) = value.borrow_mut().as_mut() {
                    runtime.offer = Some(offer);
                }
            });
        }
        Err(message) => {
            RUNTIME.with(|value| {
                if let Some(runtime) = value.borrow_mut().as_mut() {
                    runtime.offer = None;
                }
            });
            show_pair_error(&model, &message);
        }
    }
}

/// Closes the confirm sheet and drops the link it held; a pairing in flight is cancelled
/// and its result discarded. Returns false while the credentials are being installed,
/// which cannot be stopped (the sheet then stays until it finishes).
pub(super) fn dismiss_pairing(window: &AppWindow) -> bool {
    let model = window.global::<RemoteModel>();
    let outcome = RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return Some(false);
        };
        if runtime.installing && runtime.pairing {
            return None;
        }
        runtime.offer = None;
        let was_pairing = runtime.pairing;
        if was_pairing {
            runtime.pairing = false;
            if let Some((_, cancel)) = runtime.active.take() {
                cancel.store(true, Ordering::Release);
            }
        }
        Some(was_pairing)
    });
    let Some(was_pairing) = outcome else {
        return false;
    };
    if was_pairing {
        model.set_busy(false);
        model.set_status("Pairing cancelled.".into());
    }
    model.set_pair_open(false);
    model.set_pair_busy(false);
    model.set_pair_error("".into());
    model.set_pair_name("".into());
    model.set_pair_address("".into());
    model.set_pair_replaces("".into());
    true
}

/// The user tapped Pair or Replace and pair: claims the certificate over every address of
/// the link on a worker. The old pairing stays untouched until the new credentials are
/// installed.
fn confirm_pairing(window: &AppWindow) {
    let model = window.global::<RemoteModel>();
    // Server work that uses the old credentials stops first, as when forgetting a server.
    interrupt();
    stop_rediscovery();
    crate::design::render::cancel_remote_export();
    // The old computer's library goes with its pairing: a running sync stops first.
    crate::library::remote_changed(window);
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        if runtime.installing || runtime.forgetting || runtime.pairing {
            return;
        }
        let Some(offer) = runtime.offer.take() else {
            return;
        };
        runtime.post_pair = None;
        runtime.next = runtime.next.wrapping_add(1);
        let id = runtime.next;
        let cancelled = Arc::new(AtomicBool::new(false));
        runtime.active = Some((id, Arc::clone(&cancelled)));
        runtime.pairing = true;
        model.set_busy(true);
        model.set_pair_busy(true);
        model.set_status("Pairing...".into());
        let weak = window.as_weak();
        runtime.queue.submit(move || {
            let outcome = remote::pair(&offer, &cancelled);
            drop(offer);
            let _queued = weak.upgrade_in_event_loop(move |window| {
                finish_pairing(&window, id, outcome);
            });
        });
    });
}

/// The claim ended (on the UI thread). A failure shows its plain sentence in the sheet; a
/// success installs the credentials on the worker and goes on in [`finish_install`].
fn finish_pairing(
    window: &AppWindow,
    id: u64,
    outcome: Result<(remote::Enrollment, PairedServer), String>,
) {
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        if !runtime
            .active
            .as_ref()
            .is_some_and(|(run, cancel)| *run == id && !cancel.load(Ordering::Acquire))
        {
            // Cancelled or replaced: the claimed credentials are dropped (and wiped) here.
            return;
        }
        let model = window.global::<RemoteModel>();
        match outcome {
            Err(message) => {
                runtime.active = None;
                runtime.pairing = false;
                model.set_busy(false);
                model.set_status("Pairing did not finish.".into());
                show_pair_error(&model, &message);
            }
            Ok((enrollment, server)) => {
                // UI acceptance is the commit boundary, as for hand enrollment.
                runtime.installing = true;
                model.set_installing(true);
                model.set_status("Installing encrypted credentials...".into());
                let platform = Arc::clone(runtime.state.borrow().platform());
                let weak = window.as_weak();
                runtime.queue.submit(move || {
                    let result = enrollment.install(platform.as_ref());
                    let _queued = weak.upgrade_in_event_loop(move |window| {
                        finish_install(&window, &server, result);
                    });
                });
            }
        }
    });
}

/// The credentials of a pairing are installed or not (on the UI thread). On success the
/// settings remember the computer, the sheet closes and the connection is tested at once.
fn finish_install(window: &AppWindow, server: &PairedServer, result: Result<(), String>) {
    let model = window.global::<RemoteModel>();
    let state = RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let runtime = guard.as_mut()?;
        runtime.installing = false;
        runtime.pairing = false;
        runtime.active = None;
        Some(Rc::clone(&runtime.state))
    });
    model.set_installing(false);
    model.set_busy(false);
    let Some(state) = state else {
        return;
    };
    if let Err(error) = result {
        model.set_status("Pairing did not finish.".into());
        show_pair_error(&model, &format!("{error} The old pairing was not changed."));
        return;
    }
    let (replaced, stop_render, already_remote) = {
        let mut app = state.borrow_mut();
        record_render_connection(&app, false);
        let replaced = app.settings.remote.enrolled;
        let mut remote_backend = false;
        app.update_settings(|settings| {
            remote_backend = remote::remember_paired(settings, server);
        });
        if remote_backend && replaced {
            // A render that talked to the computer just replaced must not go on.
            app.render.set_user_paused(false);
            app.render.stop();
        }
        (replaced, remote_backend && replaced, remote_backend)
    };
    model.set_name(server.name.as_str().into());
    set_address_from_app(&model, server.addresses.first().map_or("", String::as_str));
    model.set_enrollment_address("".into());
    model.set_token("".into());
    model.set_identity("".into());
    model.set_paired(true);
    crate::remote_jobs::clear();
    model.set_jobs(ModelRc::new(VecModel::from(Vec::<JobRow>::new())));
    model.set_jobs_status("Refresh to see the server jobs of this computer.".into());
    model.set_pair_open(false);
    model.set_pair_error("".into());
    model.set_pair_name("".into());
    model.set_pair_address("".into());
    model.set_pair_replaces("".into());
    crate::design::refresh(window, &state);
    let message = match (replaced, stop_render) {
        (_, true) => format!(
            "Paired with {}. Rendering restarts on request.",
            server.name
        ),
        (true, false) => format!("Paired with {}. The old pairing was replaced.", server.name),
        (false, false) => format!("Paired with {}.", server.name),
    };
    toast::show(window, &message);
    let ask_render = should_ask_render_remote(already_remote);
    RUNTIME.with(|value| {
        if let Some(runtime) = value.borrow_mut().as_mut() {
            runtime.announce = Some(server.name.clone());
            runtime.post_pair = Some(PostPair::new(&server.name, ask_render));
        }
    });
    if ask_render {
        ask_render_remote(window, &server.name);
    }
    // The first test proves the new pairing works and fills in the certificate identity.
    start(window, false);
}

/// Writes the address field on behalf of the app (a pairing, a computer found again). The
/// page's `changed address` handler leaves its "Address changed" note and its identity reset
/// alone for such a write; the flag is only set when the text really changes, so it can
/// never wait for a change that does not come.
pub(super) fn set_address_from_app(model: &RemoteModel<'_>, address: &str) {
    if model.get_address().as_str() != address {
        model.set_address_set_by_app(true);
        model.set_address(address.into());
    }
}
