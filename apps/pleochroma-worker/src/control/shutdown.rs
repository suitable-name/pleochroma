//! The pieces `serve` uses to stop what it started.
//!
//! One stop mechanism for every accept loop ([`ListenerStop`]), a registry of live sockets that can
//! all be closed at once ([`ConnectionSet`]) and a one-shot signal a thread raises when it ends
//! ([`Latch`]).
//!
//! # How an accept loop is stopped
//!
//! [`ListenerStop::stop`] raises a shared flag and nothing else. Every accept loop polls a
//! non-blocking listener (see `blocks::accept_loop`) and reads [`ListenerStop::is_stopped`]
//! between two tries, so stopping does not depend on the network: no wake-up connection that
//! a vanished interface or a firewall rule could swallow. The thread then drops the listener,
//! which frees the port, before its exit [`Latch`] is raised: whoever saw the latch may reuse
//! the port at once. Every accept loop in the worker (viewer, worker port, enrollment) stops
//! this way.
//!
//! # Closing connections
//!
//! Connection threads are not asked to stop through a flag: a thread blocked reading a
//! socket never looks at one. [`ConnectionSet`] keeps a second handle to every accepted
//! socket and [`ConnectionSet::close_all`] shuts all of them down at the operating-system
//! level, which makes every blocked read or write return an error, so the thread unwinds
//! and its guard removes the entry.

use std::{
    collections::HashMap,
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Stops one accept loop: a shared flag the loop reads between two accepts.
///
/// Clones share the flag. The loop owner keeps one clone and reads
/// [`Self::is_stopped`]; whoever stops the listener keeps another and calls [`Self::stop`].
#[derive(Debug, Clone, Default)]
pub struct ListenerStop {
    /// Raised by [`Self::stop`]; the accept loop returns when it sees it set.
    flag: Arc<AtomicBool>,
}

impl ListenerStop {
    /// A new, not yet raised stop.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether [`Self::stop`] has been called on this stop or any clone of it.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// Raises the flag; the loop sees it within one poll of its listener. Safe to call more
    /// than once and when the loop is gone already.
    pub fn stop(&self) {
        self.flag.store(true, Ordering::Release);
    }
}

/// What a [`ConnectionSet`] knows about its live sockets.
#[derive(Debug, Default)]
struct SetState {
    /// The key of the next registration.
    next: u64,
    /// Set by [`ConnectionSet::close_all`]; later registrations are closed on arrival.
    closed: bool,
    /// One extra handle per live connection.
    streams: HashMap<u64, TcpStream>,
}

/// The shared half of a [`ConnectionSet`] and its guards.
#[derive(Debug, Default)]
struct SetShared {
    state: Mutex<SetState>,
    /// Notified when the last entry leaves.
    emptied: Condvar,
}

impl SetShared {
    fn lock(&self) -> MutexGuard<'_, SetState> {
        crate::blocks::lock::lock(&self.state)
    }
}

/// The live sockets of one listener, so all of them can be closed together.
///
/// Clones share the set. See the module doc comment for why sockets are closed rather than
/// asked to stop.
#[derive(Debug, Clone, Default)]
pub struct ConnectionSet {
    shared: Arc<SetShared>,
}

/// Keeps one connection in its [`ConnectionSet`] while it is alive; dropping it removes the
/// entry (and the extra socket handle with it).
#[derive(Debug)]
#[must_use = "dropping the guard removes the connection from its set at once"]
pub struct ConnectionGuard {
    shared: Arc<SetShared>,
    id: u64,
}

impl ConnectionSet {
    /// An empty, open set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `stream` and returns the guard that removes it again.
    ///
    /// `None` means the connection must not be served: its handle cannot be duplicated (the
    /// system is out of handles), so shutdown could not close it and would report the set empty
    /// while its thread still runs; or the set was closed by [`Self::close_all`] already, and
    /// the stream is shut down here at once. The caller drops the connection.
    #[must_use]
    pub fn register(&self, stream: &TcpStream) -> Option<ConnectionGuard> {
        self.track(stream.try_clone().ok())
    }

    /// [`Self::register`] with the second handle already made (`None` when it could not be).
    fn track(&self, extra: Option<TcpStream>) -> Option<ConnectionGuard> {
        let extra = extra?;
        let mut state = self.shared.lock();
        if state.closed {
            let _ = extra.shutdown(Shutdown::Both);
            return None;
        }
        let id = state.next;
        state.next += 1;
        state.streams.insert(id, extra);
        drop(state);
        Some(ConnectionGuard {
            shared: Arc::clone(&self.shared),
            id,
        })
    }

    /// How many connections are live.
    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.shared.lock().streams.len()
    }

    /// Whether no connection is live.
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Shuts every live socket down in both directions and refuses later registrations.
    /// Threads blocked on them return an I/O error and end.
    pub fn close_all(&self) {
        let mut state = self.shared.lock();
        state.closed = true;
        for stream in state.streams.values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Waits until the set is empty or `deadline` passes. Returns whether it is empty.
    #[must_use]
    pub fn wait_empty(&self, deadline: Instant) -> bool {
        let mut state = self.shared.lock();
        loop {
            if state.streams.is_empty() {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = crate::blocks::lock::wait_timeout(&self.shared.emptied, state, left).0;
        }
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        let now_empty = {
            let mut state = self.shared.lock();
            state.streams.remove(&self.id);
            state.streams.is_empty()
        };
        if now_empty {
            self.shared.emptied.notify_all();
        }
    }
}

/// What a [`Latch`] holds.
#[derive(Debug, Default)]
struct LatchState {
    set: bool,
}

/// A signal that is raised once and never lowered: a thread raises it when it ends, any
/// number of others wait for it. Clones share the signal.
#[derive(Debug, Clone, Default)]
pub struct Latch {
    inner: Arc<(Mutex<LatchState>, Condvar)>,
}

/// Raises its [`Latch`] when dropped, so the signal also fires when the thread panics.
#[derive(Debug)]
#[must_use = "the latch is raised when this guard is dropped"]
pub struct LatchGuard {
    latch: Latch,
}

impl Latch {
    /// A latch that is not raised yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, LatchState> {
        crate::blocks::lock::lock(&self.inner.0)
    }

    /// Raises the latch and wakes every waiter.
    pub fn set(&self) {
        self.lock().set = true;
        self.inner.1.notify_all();
    }

    /// Whether the latch has been raised.
    #[cfg(test)]
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.lock().set
    }

    /// Blocks until the latch is raised.
    pub fn wait(&self) {
        let mut state = self.lock();
        while !state.set {
            state = crate::blocks::lock::wait(&self.inner.1, state);
        }
        drop(state);
    }

    /// Blocks until the latch is raised or `deadline` passes. Returns whether it is raised.
    #[must_use]
    pub fn wait_until(&self, deadline: Instant) -> bool {
        let mut state = self.lock();
        loop {
            if state.set {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = crate::blocks::lock::wait_timeout(&self.inner.1, state, left).0;
        }
    }

    /// A guard that raises this latch when it is dropped; hold it for a thread's whole
    /// body.
    pub fn exit_guard(&self) -> LatchGuard {
        LatchGuard {
            latch: self.clone(),
        }
    }
}

impl Drop for LatchGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            tracing::error!("a pleochroma-worker serve thread panicked");
        }
        self.latch.set();
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectionSet, Latch, ListenerStop};
    use crate::blocks::{
        accept_loop::{AcceptEnv, AcceptTiming, run_accept_loop},
        thread_start::spawn_named,
    };
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        time::{Duration, Instant},
    };

    /// Runs the real accept loop on `listener`: it ends when the stop is raised and closes the
    /// listener before its latch is raised.
    fn spawn_loop(listener: TcpListener, stop: &ListenerStop) -> Latch {
        let ended = Latch::new();
        let guard = ended.exit_guard();
        let stop = stop.clone();
        spawn_named("test-accept-loop", move || {
            let _guard = guard;
            run_accept_loop(
                "test listener",
                &listener,
                &|| stop.is_stopped(),
                &AcceptTiming::default(),
                &AcceptEnv::system(),
                drop,
            );
            drop(listener);
        })
        .expect("the test thread starts");
        ended
    }

    /// The stop reaches no network at all: no connection arrives, and the loop still ends. A
    /// listener on an address that cannot be reached any more is stopped the same way.
    #[test]
    fn stop_ends_an_accept_loop_without_any_connection_and_frees_the_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = ListenerStop::new();
        let ended = spawn_loop(listener, &stop);
        assert!(!stop.is_stopped());
        assert!(!ended.is_set(), "the loop runs until stopped");

        stop.stop();
        assert!(stop.is_stopped());
        assert!(
            ended.wait_until(Instant::now() + Duration::from_secs(5)),
            "the accept loop must end within the deadline"
        );
        TcpListener::bind(addr).expect("the port is free once the loop has ended");
    }

    #[test]
    fn stop_reaches_a_listener_bound_to_the_unspecified_address() {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let stop = ListenerStop::new();
        let ended = spawn_loop(listener, &stop);
        stop.stop();
        assert!(ended.wait_until(Instant::now() + Duration::from_secs(5)));
    }

    #[test]
    fn a_clone_shares_the_flag_and_a_second_stop_is_harmless() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stop = ListenerStop::new();
        let other = stop.clone();
        let ended = spawn_loop(listener, &stop);
        other.stop();
        assert!(stop.is_stopped());
        assert!(ended.wait_until(Instant::now() + Duration::from_secs(5)));
        // The loop is gone; a second stop changes nothing.
        stop.stop();
        assert!(stop.is_stopped());
    }

    /// The stop flag is raised and read through the methods only: no field of [`ListenerStop`]
    /// is visible outside this module. Fails when one is made `pub` or `pub(crate)`.
    #[test]
    fn the_stop_flag_is_reachable_only_through_its_methods() {
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/control/shutdown.rs"
        ))
        .expect("this module's source");
        let fields = source
            .split_once("pub struct ListenerStop {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .expect("the struct")
            .0;
        assert!(
            fields.contains("flag:") && !fields.contains("pub ") && !fields.contains("pub("),
            "{fields}"
        );
    }

    #[test]
    fn close_all_ends_a_blocked_read_and_the_guard_empties_the_set() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();

        let set = ConnectionSet::new();
        let guard = set.register(&server).expect("a live stream is tracked");
        assert_eq!(set.len(), 1);

        let (started, reading) = std::sync::mpsc::channel();
        let reader = spawn_named("test-reader", move || {
            let mut server = server;
            let mut byte = [0_u8; 1];
            started.send(()).expect("the test listens");
            // Blocks: the client never writes.
            let result = server.read(&mut byte);
            drop(guard);
            result
        })
        .expect("the test thread starts");
        // `close_all` also ends a read that has not begun yet, so no wait is needed beyond this.
        reading.recv().expect("the reader starts");
        set.close_all();
        let outcome = reader.join().unwrap();
        assert!(
            matches!(outcome, Ok(0) | Err(_)),
            "a closed socket never delivers data: {outcome:?}"
        );
        assert!(set.wait_empty(Instant::now() + Duration::from_secs(5)));
        assert!(set.is_empty());
        drop(client);
    }

    #[test]
    fn a_connection_registered_after_close_all_is_closed_on_arrival() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();

        let set = ConnectionSet::new();
        set.close_all();
        assert!(
            set.register(&server).is_none(),
            "a late registration is refused"
        );
        assert!(set.is_empty(), "a late registration is not kept");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut byte = [0_u8; 1];
        assert!(matches!(client.read(&mut byte), Ok(0) | Err(_)));
    }

    #[test]
    fn wait_empty_times_out_while_a_connection_lives() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let set = ConnectionSet::new();
        let _guard = set.register(&server).expect("a live stream is tracked");
        assert!(!set.wait_empty(Instant::now() + Duration::from_millis(50)));
    }

    /// A socket whose handle cannot be duplicated is not tracked, so it must not be
    /// served: shutdown could neither close it nor see its thread.
    #[test]
    fn a_stream_that_cannot_be_duplicated_is_refused_not_served_untracked() {
        let set = ConnectionSet::new();
        assert!(set.track(None).is_none());
        assert!(set.is_empty());
        assert!(set.wait_empty(Instant::now()));
    }

    #[test]
    fn a_latch_guard_raises_the_latch_even_when_the_thread_panics() {
        let latch = Latch::new();
        let guard = latch.exit_guard();
        let worker = spawn_named("test-panicking", move || {
            let _guard = guard;
            // Panics on purpose: the guard must still raise the latch.
            panic!("test panic inside a guarded thread");
        })
        .expect("the test thread starts");
        assert!(worker.join().is_err());
        assert!(latch.is_set());
        latch.wait();
    }
}
