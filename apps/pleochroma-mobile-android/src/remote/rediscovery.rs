//! Finding the paired computer again on the local network.

use super::{
    RUNTIME, bridge, inbox, local_network::local_network_for_background,
    pairing::set_address_from_app, record_render_connection,
};
use crate::{AppWindow, RemoteModel, push::toast};
use pleochroma_mobile_core::{
    remote::{self, ConnectionReport},
    remote_discovery::{self, Announcement},
};
use slint::ComponentHandle;
use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool},
};

/// What a browse for the paired computer knows. Present from [`begin_rediscovery`] until the
/// computer is found or [`stop_rediscovery`]; it is shared with the JNI thread that reports
/// the services, so it sits in a static.
struct Rediscovery {
    /// The tags of the saved CA; empty until the worker has read them (nothing matches then).
    tags: Vec<String>,
    /// A matching announcement is being connected to; others wait in `waiting`.
    verifying: bool,
    /// Matching announcements that arrived while one was being connected to. The next one
    /// is tried when the current one fails, so a fake announcement cannot hide the real one.
    waiting: VecDeque<Announcement>,
    /// Kotlin ended the browse (time ran out, the app stopped) while a connection to an
    /// announcement was still being tried. The session stays until that is settled, so a
    /// computer that answers is still saved; nothing new is found meanwhile.
    ended: bool,
}
static REDISCOVERY: Mutex<Option<Rediscovery>> = Mutex::new(None);

/// How many announcements wait for their turn.
const MAX_WAITING: usize = 8;

fn rediscovery() -> MutexGuard<'static, Option<Rediscovery>> {
    REDISCOVERY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A render, an export or a jobs request failed with `message`. When the message says that
/// no saved address answered, the app looks for the computer on the network. Safe from any
/// place on the UI thread: the work is queued, because the caller may still hold its own
/// state.
pub fn connect_failed(window: &AppWindow, message: &str) {
    if !remote::is_unreachable(message) {
        return;
    }
    let weak = window.as_weak();
    let _queued = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            begin_rediscovery(&window);
        }
    });
}

/// Starts looking for the paired computer on the local network, because none of its saved
/// addresses answered (on the UI thread). Does nothing for a phone that is not paired, while
/// credentials are being changed, or while a browse already runs. The browse ends by itself
/// after 30 seconds, when the computer is found, or when the pairing changes; Kotlin then
/// calls [`rediscovery_ended`], so a later failure can start another browse. The browse needs
/// local network access: it is asked for first, once, and not again after a refusal until
/// the user touches the picture.
pub fn begin_rediscovery(window: &AppWindow) {
    // A phone that is not paired has no computer to look for: no question either.
    let paired = RUNTIME.with(|value| {
        value
            .borrow()
            .as_ref()
            .is_some_and(|runtime| runtime.state.borrow().settings.remote.enrolled)
    });
    if paired && local_network_for_background(window, begin_browse) {
        begin_browse(window);
    }
}

/// Opens the session for a browse and reads the saved CA on the worker (on the UI thread,
/// with the local network access in hand).
fn begin_browse(window: &AppWindow) {
    let Some(state) = RUNTIME.with(|value| {
        let guard = value.borrow();
        let runtime = guard.as_ref()?;
        if runtime.installing || runtime.forgetting || runtime.pairing {
            return None;
        }
        Some(Rc::clone(&runtime.state))
    }) else {
        return;
    };
    if !state.borrow().settings.remote.enrolled {
        return;
    }
    {
        let mut session = rediscovery();
        if session.is_some() {
            return;
        }
        *session = Some(Rediscovery {
            tags: Vec::new(),
            verifying: false,
            waiting: VecDeque::new(),
            ended: false,
        });
    }
    let platform = Arc::clone(state.borrow().platform());
    let weak = window.as_weak();
    RUNTIME.with(|value| {
        if let Some(runtime) = value.borrow_mut().as_mut() {
            runtime.queue.submit(move || {
                let tags = remote::saved_ca_tags(platform.as_ref());
                let _queued = weak.upgrade_in_event_loop(move |window| browse(&window, tags));
            });
        }
    });
}

/// The saved CA is known: starts the Kotlin browse (on the UI thread).
fn browse(window: &AppWindow, tags: Result<Vec<String>, String>) {
    let Ok(tags) = tags else {
        *rediscovery() = None;
        return;
    };
    let stored = rediscovery().as_mut().is_some_and(|session| {
        session.tags = tags;
        true
    });
    if !stored {
        // Stopped while the worker read the credentials.
        return;
    }
    if let Err(error) = bridge::start_rediscovery() {
        tracing::warn!(%error, "could not browse for the computer");
        *rediscovery() = None;
        return;
    }
    let model = window.global::<RemoteModel>();
    let current = model.get_status();
    if !current.ends_with(LOOKING) {
        let status = if current.is_empty() {
            LOOKING.to_owned()
        } else {
            format!("{current} {LOOKING}")
        };
        model.set_status(status.as_str().into());
    }
}

/// What the Remote page adds to its status while a browse runs.
const LOOKING: &str = "Looking for the computer on this network...";

/// Ends a browse and releases the multicast lock; safe to call at any time.
pub fn stop_rediscovery() {
    let was_running = rediscovery().take().is_some();
    if was_running && let Err(error) = bridge::stop_rediscovery() {
        tracing::warn!(%error, "could not stop browsing for the computer");
    }
}

/// Kotlin ended the browse by itself (its 30 seconds ran out, the app went to the
/// background, or the browse failed) and released the multicast lock. The session is
/// cleared, so the next failed connection starts a new browse, unless an announcement is
/// being connected to: that attempt may still find the computer, so the session stays until
/// it is settled ([`verification_failed`] or [`finish_rediscovery`]). A failure still on
/// show is looked at again when the app comes back to the foreground
/// ([`crate::design::render::forget_failure`], called from the lifecycle handler), not on a
/// timeout, so a computer that is away does not keep the network browse running forever.
/// Nothing is called back into Kotlin: this runs on its UI thread.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn rediscovery_ended() {
    let mut guard = rediscovery();
    if let Some(session) = guard.as_mut()
        && session.verifying
    {
        session.ended = true;
    } else {
        *guard = None;
    }
}

/// One service resolved by the Kotlin browse (any thread): the TXT values `v` and `ca`, and
/// its IPv4 addresses as a comma-separated `ip:port` list. Only an announcement of the
/// paired CA is looked at further, and even that is only a hint: its addresses are saved
/// after a real connection with the saved credentials succeeded ([`finish_rediscovery`]).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn service_found(name: &str, version: &str, ca: &str, addresses: &str) {
    let Some(announcement) = remote_discovery::read_announcement(name, version, ca, addresses)
    else {
        return;
    };
    // No session (the browse was stopped) or another CA's announcement: nothing to start.
    let start_now = rediscovery().as_mut().is_some_and(|session| {
        if !remote_discovery::belongs_to(&announcement, &session.tags) {
            return false;
        }
        if session.verifying {
            // Another one is being connected to: this one waits for its turn, and is tried
            // when that one fails.
            if session.waiting.len() < MAX_WAITING && !session.waiting.contains(&announcement) {
                session.waiting.push_back(announcement.clone());
            }
            false
        } else {
            session.verifying = true;
            true
        }
    });
    if start_now {
        dispatch_verification(announcement);
    }
}

/// Hands an announcement to the UI thread to be connected to. The session already says that
/// one is being verified.
fn dispatch_verification(announcement: Announcement) {
    let window = inbox().window.clone();
    let queued = window.is_some_and(|window| {
        window
            .upgrade_in_event_loop(move |window| verify_announcement(&window, announcement))
            .is_ok()
    });
    if !queued {
        verification_failed();
    }
}

/// The announcement being verified came to nothing: the next waiting one is tried.
fn verification_failed() {
    let next = {
        let mut guard = rediscovery();
        let Some(session) = guard.as_mut() else {
            return;
        };
        let next = session.waiting.pop_front();
        session.verifying = next.is_some();
        if next.is_none() && session.ended {
            // The browse is over and nothing is left to try: the session ends here.
            *guard = None;
        }
        next
    };
    if let Some(next) = next {
        dispatch_verification(next);
    }
}

/// Connects to the announced addresses with the saved credentials (on the UI thread; the
/// handshake runs on the worker). A computer that is not the paired one fails here.
fn verify_announcement(window: &AppWindow, announcement: Announcement) {
    let submitted = RUNTIME.with(|value| {
        let guard = value.borrow();
        let runtime = guard.as_ref()?;
        let platform = Arc::clone(runtime.state.borrow().platform());
        let weak = window.as_weak();
        runtime.queue.submit(move || {
            let cancelled = AtomicBool::new(false);
            let result =
                remote::test_connection_any(platform.as_ref(), &announcement.addresses, &cancelled);
            let _queued = weak.upgrade_in_event_loop(move |window| {
                finish_rediscovery(&window, &announcement, result);
            });
        });
        Some(())
    });
    if submitted.is_none() {
        verification_failed();
    }
}

/// The announced addresses were tried (on the UI thread). On success they replace the saved
/// ones, the user is told and a failed remote render starts over; otherwise the next
/// waiting announcement is tried and the browse goes on.
fn finish_rediscovery(
    window: &AppWindow,
    announcement: &Announcement,
    result: Result<ConnectionReport, String>,
) {
    // Stopped meanwhile (forgotten, re-paired, left): the result is dropped.
    let stopped = rediscovery().is_none();
    if stopped {
        return;
    }
    let Ok(report) = result else {
        verification_failed();
        return;
    };
    let Some(state) = RUNTIME.with(|value| value.borrow().as_ref().map(|r| Rc::clone(&r.state)))
    else {
        return;
    };
    let moved = {
        let mut app = state.borrow_mut();
        let mut moved = None;
        app.update_settings(|settings| {
            moved = remote_discovery::apply(&mut settings.remote, announcement);
            // The computer answered with the saved credentials: what it shares is known.
            settings.remote.serves_library = Some(report.library);
        });
        record_render_connection(&app, report.render.is_some());
        moved
    };
    stop_rediscovery();
    let message = moved.as_ref().map_or_else(
        || "The computer is reachable again.".to_owned(),
        remote_discovery::moved_message,
    );
    let model = window.global::<RemoteModel>();
    if moved.is_some()
        && let Some(first) = announcement.addresses.first()
    {
        // The page does not add its "Address changed" note for a write by the app.
        set_address_from_app(&model, first);
    }
    model.set_status(message.as_str().into());
    model.set_identity(report.certificate_identity.as_str().into());
    toast::show(window, &message);
    // A remote render that failed on the old address starts over at the saved one.
    crate::design::render::restart_after_move();
    // The Library page reads what the computer shares, and a computer view that showed an
    // error asks again.
    crate::design::refresh(window, &state);
    crate::library::computer_found_again(window);
}
