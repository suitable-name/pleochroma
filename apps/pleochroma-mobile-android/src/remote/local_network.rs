//! Local network access.
//!
//! Android 17 (API 37) blocks every connection to a device on the local network until the
//! user allows it (`android.permission.ACCESS_LOCAL_NETWORK`, a runtime permission). Older
//! versions never block, and Kotlin answers "granted" without a dialog. Everything that
//! reaches the computer asks first through [`with_local_network`]: a pairing, a connection
//! test, an enrollment, a server job request, a picture export, the live remote render and
//! the network browse. A refusal is not remembered as final: the next attempt asks again.

use super::{RUNTIME, bridge, inbox};
use crate::{AppWindow, RemoteModel, push::toast};
use slint::ComponentHandle;
use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU8, Ordering},
};

/// The answer is not known yet (or a refusal may be asked again).
const LAN_UNKNOWN: u8 = 0;
/// The app may use the local network; it stays so until the process ends.
const LAN_GRANTED: u8 = 1;
/// The system dialog is open.
const LAN_ASKING: u8 = 2;
/// The user refused the last ask.
const LAN_DENIED: u8 = 3;
static LOCAL_NETWORK: AtomicU8 = AtomicU8::new(LAN_UNKNOWN);

/// What the user sees when the local network is refused.
pub const LOCAL_NETWORK_DENIED: &str =
    "Pleochroma needs access to devices on your local network to reach your computer.";

/// What waits for the answer of the system dialog.
type AfterAccess = Box<dyn FnOnce(&AppWindow) + Send>;
static AFTER_ACCESS: Mutex<Vec<AfterAccess>> = Mutex::new(Vec::new());

fn after_access() -> MutexGuard<'static, Vec<AfterAccess>> {
    AFTER_ACCESS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the app may use the local network now.
#[must_use]
pub fn local_network_granted() -> bool {
    LOCAL_NETWORK.load(Ordering::Acquire) == LAN_GRANTED
}

/// Runs `then` (on the UI thread) once the app may use the local network. With the access
/// already there it runs at once; otherwise the system dialog opens first, and a refusal
/// shows [`LOCAL_NETWORK_DENIED`] and drops `then`. Several waiting calls share one dialog.
/// Call it before any state of the action changes, so a refusal leaves nothing half done.
pub fn with_local_network(window: &AppWindow, then: impl FnOnce(&AppWindow) + Send + 'static) {
    if local_network_granted() {
        then(window);
        return;
    }
    // Queued before the dialog opens, so an answer can never arrive ahead of it.
    after_access().push(Box::new(then));
    // Move to "asking" unless a dialog is already open or access is granted; only the call that
    // made the move opens the dialog. (A compare-exchange loop: `fetch_update` is deprecated.)
    let owns_the_ask = {
        let mut state = LOCAL_NETWORK.load(Ordering::Acquire);
        loop {
            if state == LAN_ASKING || state == LAN_GRANTED {
                break Err(state);
            }
            match LOCAL_NETWORK.compare_exchange_weak(
                state,
                LAN_ASKING,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(previous) => break Ok(previous),
                Err(current) => state = current,
            }
        }
    };
    match owns_the_ask {
        Ok(_) => match bridge::ensure_local_network() {
            Ok(false) => {}
            // Kotlin said yes without a dialog (older Android, or allowed before).
            Ok(true) => local_network_answered(true),
            Err(error) => {
                // Not being able to ask must not lock the user out: try the connection.
                tracing::warn!(%error, "could not ask for local network access");
                LOCAL_NETWORK.store(LAN_UNKNOWN, Ordering::Release);
                release_waiting(true);
            }
        },
        Err(LAN_GRANTED) => release_waiting(true),
        // The dialog is open: its answer runs this call too.
        Err(_) => {}
    }
}

/// For starts the user did not just ask for (the live remote render, the network browse):
/// true when the access is there. While it is unknown the dialog opens once and `then`
/// runs after a yes; after a refusal nothing asks again until [`local_network_retry`].
#[must_use]
pub fn local_network_for_background(
    window: &AppWindow,
    then: impl FnOnce(&AppWindow) + Send + 'static,
) -> bool {
    match LOCAL_NETWORK.load(Ordering::Acquire) {
        LAN_GRANTED => true,
        LAN_UNKNOWN => {
            with_local_network(window, then);
            false
        }
        _ => false,
    }
}

/// The user touched the picture again: a refusal stands no longer, the next remote start
/// asks again.
pub fn local_network_retry() {
    let _swapped = LOCAL_NETWORK.compare_exchange(
        LAN_DENIED,
        LAN_UNKNOWN,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}

/// The system dialog was answered (any thread). A yes lets everything that waited go on; a
/// no tells the user once and drops it.
pub(super) fn local_network_answered(granted: bool) {
    LOCAL_NETWORK.store(
        if granted { LAN_GRANTED } else { LAN_DENIED },
        Ordering::Release,
    );
    release_waiting(granted);
}

/// Lets what waited for the dialog go on (`granted`) or tells the user it did not (on any
/// thread; the work itself runs on the UI thread).
fn release_waiting(granted: bool) {
    let queued = std::mem::take(&mut *after_access());
    if queued.is_empty() {
        return;
    }
    let window = inbox().window.clone();
    let Some(window) = window else {
        return;
    };
    let _queued = window.upgrade_in_event_loop(move |window| {
        if granted {
            for then in queued {
                then(&window);
            }
        } else {
            local_network_refused(&window);
        }
    });
}

/// The user refused (on the UI thread): says why nothing happened and frees the sheet.
fn local_network_refused(window: &AppWindow) {
    let model = window.global::<RemoteModel>();
    let pairing = RUNTIME.with(|value| {
        value
            .borrow()
            .as_ref()
            .is_some_and(|runtime| runtime.pairing)
    });
    if !pairing {
        model.set_pair_busy(false);
    }
    model.set_status(LOCAL_NETWORK_DENIED.into());
    toast::show(window, LOCAL_NETWORK_DENIED);
}
