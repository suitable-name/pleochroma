//! Cancellation and one absolute deadline across a whole one-shot remote request:
//! connect, handshake, send and reply.
//!
//! [`watched`] runs the request with a watcher thread that shuts the request's socket down as
//! soon as the batch's cancel flag is raised or the deadline has passed, whichever phase the
//! request is in. The request hands its socket over with [`Phases::adopt`] the moment it exists
//! (before the handshake), and asks [`Phases::interrupted`] between phases. A socket adopted after
//! the stop is shut down at once.

use super::remote_peer::Shortfall;
use crate::{
    bridge::remote::remote_render::{self, RemoteError, RemoteStream},
    gui::thread_start::start_scoped,
    settings::WorkerSettings,
};
use pleochroma_net::messages::Welcome;
use std::{
    io,
    net::{Shutdown, TcpStream},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// How often the watcher looks at the cancel flag and the clock.
const WATCH_SLICE: Duration = Duration::from_millis(50);

/// A cancel hook that reads `flag`, for a batch whose cancel is an atomic flag.
pub(super) fn raised(flag: &AtomicBool) -> impl Fn() -> bool + Sync + '_ {
    move || flag.load(Ordering::Relaxed)
}

/// What the request and its watcher share.
pub(super) struct Phases<'a> {
    cancel: &'a (dyn Fn() -> bool + Sync),
    deadline: Instant,
    socket: Mutex<Option<TcpStream>>,
    finished: AtomicBool,
}

impl Phases<'_> {
    /// Whether the batch cancelled or the request's deadline has passed.
    pub(super) fn interrupted(&self) -> bool {
        (self.cancel)() || Instant::now() >= self.deadline
    }

    /// Whether the batch cancelled (the deadline aside).
    pub(super) fn cancelled(&self) -> bool {
        (self.cancel)()
    }

    /// `short`, a step's own failure, as the request ends with it: `None` when the batch cancelled
    /// (the watcher shut the socket down); past the deadline the reason says so.
    pub(super) fn ended_by(&self, short: Shortfall) -> Option<Shortfall> {
        if self.cancelled() {
            None
        } else if self.interrupted() {
            Some(Shortfall::Lost(format!(
                "the request ran past its deadline ({})",
                short.why()
            )))
        } else {
            Some(short)
        }
    }

    /// Puts `tcp` (the request's connection, as soon as it is connected) under the watcher: it is
    /// shut down when the request is interrupted, now if it already is.
    pub(super) fn adopt(&self, tcp: &TcpStream) {
        *self.socket.lock().unwrap_or_else(PoisonError::into_inner) = tcp.try_clone().ok();
        if self.interrupted() {
            self.trip();
        }
    }

    /// Shuts the adopted socket down, ending any blocked connect step, read or write on it.
    fn trip(&self) {
        if let Some(socket) = &*self.socket.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

/// Connects to `worker` over mutual TLS with the socket under `phases` from the moment it
/// exists, and stops dialing once the request is interrupted: the connect step of every
/// one-shot batch request.
///
/// # Errors
///
/// As [`remote_render::connect_interruptible`].
pub(super) fn connect(
    worker: &WorkerSettings,
    phases: &Phases<'_>,
) -> Result<(RemoteStream, Welcome), RemoteError> {
    remote_render::connect_interruptible(worker, || !phases.interrupted(), &|tcp| {
        phases.adopt(tcp);
    })
}

/// Ends the watcher when dropped, however the request ended (an unwind included), so the scope's
/// join cannot wait for it for good.
struct StopWatcher<'a> {
    finished: &'a AtomicBool,
    watcher: &'a thread::Thread,
}

impl Drop for StopWatcher<'_> {
    fn drop(&mut self) {
        self.finished.store(true, Ordering::Relaxed);
        self.watcher.unpark();
    }
}

/// Runs `request` with the cancel flag and the absolute `deadline` watched for its whole length.
///
/// # Errors
///
/// If the watcher cannot start, the request is dropped unrun.
pub(super) fn watched<R>(
    cancel: &(dyn Fn() -> bool + Sync),
    deadline: Instant,
    request: impl FnOnce(&Phases<'_>) -> R,
) -> io::Result<R> {
    let phases = Phases {
        cancel,
        deadline,
        socket: Mutex::new(None),
        finished: AtomicBool::new(false),
    };
    thread::scope(|scope| {
        let watcher = start_scoped("remote-watch", scope, || {
            while !phases.finished.load(Ordering::Relaxed) {
                if phases.interrupted() {
                    phases.trip();
                    return;
                }
                thread::park_timeout(WATCH_SLICE);
            }
        })?;
        let _stop = StopWatcher {
            finished: &phases.finished,
            watcher: watcher.thread(),
        };
        Ok(request(&phases))
    })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) mod tls_peer;
