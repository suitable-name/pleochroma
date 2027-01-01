//! What the program does after its event loop has ended: the quit sequence, and what a start
//! does about a window that is still in it.
//!
//! [`shut_down`] is the one place that lists what quitting stops, in order, so a test can run it
//! with a live pairing code and see the cancel reach the coordinator that issued it.
//! [`claim_window`] is the other end: a start during the quit waits for it.

use crate::{
    gui::{
        local::LocalBackend,
        pages::{pair, render_add, settings_remote_admin, worker_mode},
        util::{
            claims::CLAIM_CLOSE_WAIT, clipboard_thread, timer, window_worker,
            write_queue::WindowWrites,
        },
    },
    platform::instance::{self, Claim, InstanceGuard, InstanceHandle},
};
use std::{path::Path, time::Duration};

/// How long quitting waits for the clipboard thread to drain its queue and end.
const CLIPBOARD_SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// What a quit may take before its lock is free beyond the claim it waits for: cancelling the
/// live codes (seconds each) and the writes still queued, which are local files and registry
/// entries.
const CLOSING_ALLOWANCE: Duration = Duration::from_secs(30);

/// The longest a start waits for a window that said it is closing.
///
/// That covers the claim on the network ([`CLAIM_CLOSE_WAIT`]) and the rest of the quit up to
/// the last write. A quit that takes longer keeps its lock and loses nothing; the start gives
/// up with [`STILL_CLOSING`].
pub const CLOSING_HOLDER_LIMIT: Duration = CLAIM_CLOSE_WAIT.saturating_add(CLOSING_ALLOWANCE);

/// What a start says when the closing window did not let go within the bound.
pub const STILL_CLOSING: &str =
    "The previous Pleochroma window has not closed yet. Start Pleochroma again in a moment.";

/// What a start does.
#[derive(Debug)]
pub enum Startup {
    /// Opens the window as the instance; `None` when the single-instance check is skipped.
    Open(Option<InstanceGuard>),
    /// Leaves: another window runs and has been told (or only asked).
    Leave,
}

/// Finds out, before any setting is read, whether this start opens a window on `data_dir`.
///
/// `activate` is as for [`instance::claim`]. A window that is closing is waited for, at most
/// `limit`, so its last writes are on disk before this start reads them.
///
/// # Errors
///
/// [`STILL_CLOSING`] when that window still holds the lock after `limit`.
pub fn claim_window(
    data_dir: &Path,
    activate: bool,
    limit: Duration,
) -> Result<Startup, &'static str> {
    match instance::claim(data_dir, activate).after_closing(limit) {
        Claim::First(guard) => Ok(Startup::Open(Some(guard))),
        Claim::Unavailable => Ok(Startup::Open(None)),
        Claim::Existing => Ok(Startup::Leave),
        Claim::Closing(_) | Claim::StillClosing => Err(STILL_CLOSING),
    }
}

/// Ends everything the window started. Call it on the user-interface thread, after the event
/// loop has returned.
///
/// In this order:
/// 1. This instance says that it is closing ([`InstanceHandle::announce_closing`]): a second
///    start from now on waits for the lock instead of leaving ([`claim_window`]).
/// 2. The pairing dialog cancels its live code on the coordinator that issued it and clears the
///    clipboard if it still holds the copied link ([`pair::shutdown`]); the coordinator must
///    still run for that, so it comes before the coordinator stops. The Add a render computer
///    dialog and the access code dialog of Settings do the same with their codes
///    ([`render_add::shutdown`], [`settings_remote_admin::shutdown`]).
/// 3. A join of this computer to another coordinator is stopped ([`worker_mode::shutdown`]).
///    A claim of a pairing link that is on the network is waited for, at most
///    [`CLAIM_CLOSE_WAIT`](crate::gui::util::claims::CLAIM_CLOSE_WAIT), so a code it redeems
///    is saved; a claim that has not redeemed yet redeems nothing
///    ([`Claims::close`](crate::gui::util::claims::Claims::close)).
/// 4. Every write of this computer's settings still queued is done
///    ([`WindowWrites::close_local`]), while the coordinator that takes some of them runs. A
///    restore that still waits for the coordinator to stop is not queued yet: it changes
///    nothing.
///    Then the single-instance lock is let go of (`instance`): the waiting start becomes the
///    instance and reads these settings. It waits for the coordinator's port if the
///    coordinator below still holds it.
///    Then the helper threads the window owned (the Render computers page's job thread) are stopped
///    and joined ([`window_worker::shutdown_all`]); the window object is still alive here, so
///    closing it did not end them.
/// 5. The status feed, which lives for the life of the program, is shut down: its timer stops,
///    a status-snapshot request still running is joined and its receivers are released
///    ([`timer::shutdown`]).
/// 6. The clipboard thread, which also lives for the life of the program, is asked to end and
///    waited for briefly ([`clipboard_thread::shutdown`]).
/// 7. The coordinator in this process is stopped, up to the shutdown deadline
///    ([`LocalBackend::shutdown_blocking`]).
/// 8. The changes of a remote coordinator's settings still queued are sent, for at most
///    [`REMOTE_CLOSE_WAIT`](crate::gui::util::write_queue::REMOTE_CLOSE_WAIT)
///    ([`WindowWrites::close_remote`]) - the last thing before the process ends.
pub fn shut_down(instance: Option<InstanceHandle>, local: &LocalBackend, writes: &WindowWrites) {
    if let Some(handle) = &instance {
        handle.announce_closing();
    }
    pair::shutdown();
    render_add::shutdown();
    settings_remote_admin::shutdown();
    worker_mode::shutdown();
    let _ = writes.claims().close();
    writes.close_local();
    if let Some(handle) = instance {
        handle.release();
    }
    window_worker::shutdown_all();
    timer::shutdown();
    let _ = clipboard_thread::shutdown(CLIPBOARD_SHUTDOWN_WAIT);
    local.shutdown_blocking();
    writes.close_remote();
}
