//! Saving the connection settings, the connection test and hand enrollment.

use super::{
    RUNTIME, Runtime, queue_library_known, record_render_connection,
    rediscovery::{begin_rediscovery, stop_rediscovery},
};
use crate::{AppWindow, RemoteModel, Shell};
use pleochroma_mobile_core::{
    remote::{self, ConnectionReport},
    settings::RemoteTransfer,
};
use slint::ComponentHandle;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

pub(super) fn save(window: &AppWindow) {
    let model = window.global::<RemoteModel>();
    RUNTIME.with(|value| {
        let guard = value.borrow();
        let Some(runtime) = guard.as_ref() else {
            return;
        };
        let address_changed =
            runtime.state.borrow().settings.remote.address.trim() != model.get_address().trim();
        if address_changed {
            record_render_connection(&runtime.state.borrow(), false);
        }
        runtime.state.borrow_mut().update_settings(|settings| {
            model
                .get_name()
                .trim()
                .clone_into(&mut settings.remote.name);
            model
                .get_address()
                .trim()
                .clone_into(&mut settings.remote.address);
            if address_changed {
                // A hand-typed address replaces the list a pairing link brought.
                settings.remote.addresses.clear();
            }
            settings.remote.transfer = if model.get_transfer() == 1 {
                RemoteTransfer::FullData
            } else {
                RemoteTransfer::DisplayOnly
            };
            settings.remote.cadence_ms = u32::try_from(model.get_cadence())
                .unwrap_or(500)
                .clamp(100, 10000);
            settings.remote.allow_metered = model.get_allow_metered();
        });
        model.set_status("Connection settings saved. No design was uploaded.".into());
    });
}

enum Outcome {
    Claimed(remote::Enrollment),
    Enrolled,
    Tested(ConnectionReport),
}
pub(super) fn start(window: &AppWindow, enrollment: bool) {
    save(window);
    let model = window.global::<RemoteModel>();
    let address = if enrollment {
        model.get_enrollment_address()
    } else {
        model.get_address()
    }
    .trim()
    .to_owned();
    let token = Zeroizing::new(model.get_token().to_string());
    model.set_token("".into());
    model.set_identity("".into());
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        if runtime.installing || runtime.forgetting {
            return;
        }
        if let Some((_, old)) = runtime.active.take() {
            old.store(true, Ordering::Release);
        }
        runtime.next = runtime.next.wrapping_add(1);
        let id = runtime.next;
        let cancelled = Arc::new(AtomicBool::new(false));
        runtime.active = Some((id, Arc::clone(&cancelled)));
        let platform = Arc::clone(runtime.state.borrow().platform());
        // A test dials every saved address of a paired computer; a hand-typed one stands alone.
        let addresses = {
            let app = runtime.state.borrow();
            if address == app.settings.remote.address.trim() {
                app.settings.remote.endpoint_addresses()
            } else {
                vec![address.clone()]
            }
        };
        model.set_busy(true);
        let status = match (&runtime.announce, enrollment) {
            (_, true) => "Redeeming the enrollment code...".to_owned(),
            (Some(name), false) => format!("Connecting to {name}..."),
            (None, false) => "Checking the connection...".to_owned(),
        };
        model.set_status(status.as_str().into());
        let weak = window.as_weak();
        runtime.queue.submit(move || {
            let outcome = if enrollment {
                remote::enroll(&token, &address, &cancelled).map(Outcome::Claimed)
            } else {
                remote::test_connection_any(platform.as_ref(), &addresses, &cancelled)
                    .map(Outcome::Tested)
            };
            let _queued = weak.upgrade_in_event_loop(move |window| {
                finish(&window, id, address, enrollment, outcome);
            });
        });
    });
}

/// Whether a finished connection attempt still matches the page. When it does not (Remote was
/// left, or the address changed) the attempt is dropped and the page says so; returns `false`.
fn result_still_wanted(
    window: &AppWindow,
    runtime: &mut Runtime,
    address: &str,
    enrollment: bool,
) -> bool {
    let model = window.global::<RemoteModel>();
    if runtime.installing {
        runtime.installing = false;
        model.set_installing(false);
        return true;
    }
    let shell = window.global::<Shell>();
    if shell.get_destination() != 3 || shell.get_more_page() != 4 {
        runtime.active = None;
        runtime.post_pair = None;
        model.set_busy(false);
        model.set_status("Connection interrupted when leaving Remote.".into());
        return false;
    }
    let current = if enrollment {
        model.get_enrollment_address()
    } else {
        model.get_address()
    };
    if current.trim() != address {
        runtime.active = None;
        runtime.post_pair = None;
        model.set_busy(false);
        model.set_status("Address changed; connection result discarded.".into());
        return false;
    }
    true
}

fn finish(
    window: &AppWindow,
    id: u64,
    address: String,
    enrollment: bool,
    outcome: Result<Outcome, String>,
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
            return;
        }
        let announce = runtime.announce.take();
        let model = window.global::<RemoteModel>();
        if !result_still_wanted(window, runtime, &address, enrollment) {
            return;
        }
        if let Ok(Outcome::Claimed(bundle)) = outcome {
            // UI acceptance is the commit boundary. Cancellation before this point
            // drops the claim; afterward the atomic install is allowed to finish.
            runtime.installing = true;
            model.set_installing(true);
            model.set_status("Installing encrypted credentials...".into());
            let platform = Arc::clone(runtime.state.borrow().platform());
            let weak = window.as_weak();
            runtime.queue.submit(move || {
                let result = bundle
                    .install(platform.as_ref())
                    .map(|()| Outcome::Enrolled);
                let _queued = weak.upgrade_in_event_loop(move |window| {
                    finish(&window, id, address, true, result);
                });
            });
            return;
        }
        runtime.active = None;
        model.set_busy(false);
        match outcome {
            Ok(Outcome::Claimed(_)) => unreachable!("claim handled above"),
            Ok(Outcome::Enrolled) => {
                record_render_connection(&runtime.state.borrow(), false);
                runtime.state.borrow_mut().update_settings(|settings| {
                    settings.remote.enrolled = true;
                    // Hand enrollment names one address; a list from an earlier link is stale.
                    settings.remote.addresses.clear();
                });
                model.set_paired(true);
                model.set_status(
                    "Credentials encrypted and installed. Test the rendering address next.".into(),
                );
            }
            Ok(Outcome::Tested(report)) => {
                // The computer answers at a saved address: nothing to look for.
                stop_rediscovery();
                record_render_connection(&runtime.state.borrow(), report.render.is_some());
                // Right after a pairing the plain sentence says it all.
                let status = announce
                    .map_or_else(|| report.summary(), |name| format!("Connected to {name}."));
                model.set_status(status.as_str().into());
                // The test is the moment the phone learns whether the computer shares a
                // design library (the Library page offers it only then).
                let serves = report.library;
                let known = runtime.state.borrow().settings.remote.serves_library;
                if known != Some(serves) {
                    runtime
                        .state
                        .borrow_mut()
                        .update_settings(|settings| settings.remote.serves_library = Some(serves));
                }
                if let Some(post) = runtime.post_pair.as_mut() {
                    post.library = Some(serves);
                }
                // Queued: this code still holds the runtime, and the page and the offer
                // read it.
                queue_library_known(window);
                model.set_identity(report.certificate_identity.into());
            }
            Err(error) => {
                runtime.post_pair = None;
                record_render_connection(&runtime.state.borrow(), false);
                model.set_status(format!("Connection unavailable: {error}").into());
                if !enrollment {
                    // No saved address answered: look for the computer on this network. Queued,
                    // because this code still holds the runtime.
                    let weak = window.as_weak();
                    let _queued = slint::invoke_from_event_loop(move || {
                        if let Some(window) = weak.upgrade() {
                            begin_rediscovery(&window);
                        }
                    });
                }
            }
        }
    });
}
