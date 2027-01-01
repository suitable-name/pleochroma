//! The accept loop every listener of the worker uses.
//!
//! A bare `for stream in listener.incoming()` spins when `accept` keeps failing (`EMFILE`, a
//! full descriptor table) and logs every failure. [`run_accept_loop`] instead
//!
//! - waits between failed tries, the wait growing to a cap ([`AcceptTiming::backoff_for`]) and
//!   starting over after the next good connection,
//! - logs one line per error kind and interval, with the number of lines it held back,
//! - ends on the stop signal, or on an error that says the listener itself is broken (reported
//!   in one line); no other error ends it, and
//! - hands each good connection to the caller's `serve` step; [`start_connection_thread`] is the
//!   step's helper that starts the connection's thread and refuses that one connection when the
//!   system refuses the thread.
//!
//! The listener, the clock, the sleep and the log line are parameters, so a test runs the whole
//! loop with a listener double that fails `n` times and a clock it drives by hand.

use std::{
    fmt::Display,
    io,
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

use super::{
    clock::{Clock, SystemClock},
    thread_start::ThreadStarter,
};
use crate::control::shutdown::{ConnectionGuard, ConnectionSet};

/// Something connections are accepted from: a `TcpListener`, or a double in a test.
pub trait Acceptor {
    /// What one accepted connection is.
    type Conn;

    /// Waits for the next connection.
    ///
    /// # Errors
    ///
    /// The error of the underlying accept.
    fn accept(&self) -> io::Result<Self::Conn>;
}

impl Acceptor for TcpListener {
    type Conn = TcpStream;

    /// A non-blocking accept: `WouldBlock` means "nobody is waiting", and the loop looks at its
    /// stop signal between two tries, so stopping never depends on a connection arriving.
    fn accept(&self) -> io::Result<TcpStream> {
        self.set_nonblocking(true)?;
        let (stream, _peer) = Self::accept(self)?;
        // Whether an accepted socket inherits the listener's mode depends on the system. A
        // failure here is one of this connection, whatever its code says.
        stream
            .set_nonblocking(false)
            .map_err(|error| io::Error::new(io::ErrorKind::ConnectionAborted, error))?;
        Ok(stream)
    }
}

/// How long the loop rests when no connection is waiting. It bounds how late a stop is seen
/// and how late a new connection is taken.
const IDLE_POLL: Duration = Duration::from_millis(20);

/// How long the loop waits after failed accepts and how often it logs the same error kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceptTiming {
    /// The wait after the first failed accept.
    pub initial_backoff: Duration,
    /// The wait never grows past this.
    pub max_backoff: Duration,
    /// One log line per error kind per this interval.
    pub log_interval: Duration,
}

impl Default for AcceptTiming {
    fn default() -> Self {
        Self {
            initial_backoff: Duration::from_millis(50),
            max_backoff: Duration::from_secs(1),
            log_interval: Duration::from_secs(30),
        }
    }
}

impl AcceptTiming {
    /// The wait after `consecutive_failures` failed accepts in a row: nothing for 0, then
    /// `initial_backoff` doubling per further failure, never past `max_backoff`.
    #[must_use]
    pub fn backoff_for(&self, consecutive_failures: u32) -> Duration {
        let Some(doublings) = consecutive_failures.checked_sub(1) else {
            return Duration::ZERO;
        };
        let factor = 1_u32.checked_shl(doublings).unwrap_or(u32::MAX);
        self.initial_backoff
            .saturating_mul(factor)
            .min(self.max_backoff)
    }
}

/// The outside world of the loop: time, waiting and the log line.
pub struct AcceptEnv<'a> {
    clock: Box<dyn Clock + 'a>,
    sleep: Box<dyn Fn(Duration) + 'a>,
    log: Box<dyn Fn(&str) + 'a>,
}

impl AcceptEnv<'static> {
    /// The real clock, `std::thread::sleep` and a `tracing` warning per line.
    #[must_use]
    pub fn system() -> Self {
        Self {
            clock: Box::new(SystemClock),
            sleep: Box::new(std::thread::sleep),
            log: Box::new(|line| tracing::warn!("{line}")),
        }
    }
}

impl<'a> AcceptEnv<'a> {
    /// An environment with the given clock, sleep and log step (tests).
    #[must_use]
    pub fn new(
        clock: impl Clock + 'a,
        sleep: impl Fn(Duration) + 'a,
        log: impl Fn(&str) + 'a,
    ) -> Self {
        Self {
            clock: Box::new(clock),
            sleep: Box::new(sleep),
            log: Box::new(log),
        }
    }
}

/// When each error kind was last logged and how many lines were held back since.
#[derive(Default)]
struct ErrorLog {
    kinds: Vec<(io::ErrorKind, Instant, u64)>,
}

impl ErrorLog {
    /// `Some(held_back)` when a line for `kind` is due now, `None` when it is held back.
    fn due(&mut self, kind: io::ErrorKind, now: Instant, interval: Duration) -> Option<u64> {
        let Some(entry) = self.kinds.iter_mut().find(|(seen, ..)| *seen == kind) else {
            self.kinds.push((kind, now, 0));
            return Some(0);
        };
        if now.saturating_duration_since(entry.1) >= interval {
            let held_back = entry.2;
            entry.1 = now;
            entry.2 = 0;
            Some(held_back)
        } else {
            entry.2 = entry.2.saturating_add(1);
            None
        }
    }
}

/// Errors of one connection that never made it out of the queue: no reason to wait.
const fn is_per_connection(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
    )
}

/// The system codes of an accept on a listener that can never accept again: its handle is
/// closed (`EBADF`), it does not listen (`EINVAL`) or it is no socket (`ENOTSOCK`).
#[cfg(windows)]
const BROKEN_LISTENER_CODES: [i32; 3] = [10_009, 10_022, 10_038];
#[cfg(any(target_os = "linux", target_os = "android"))]
const BROKEN_LISTENER_CODES: [i32; 3] = [9, 22, 88];
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
const BROKEN_LISTENER_CODES: [i32; 3] = [9, 22, 38];

/// Whether `error` says the listener itself is unusable.
fn is_broken_listener(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| BROKEN_LISTENER_CODES.contains(&code))
}

/// Accepts connections from `listener` and hands each to `serve` until `stop` returns true.
///
/// `name` leads every log line. `stop` is read before every accept and right after every
/// accept returns, before the connection is looked at, so a connection that arrives together
/// with the stop is dropped unserved. A `WouldBlock` answer (the listener has nothing waiting)
/// rests for [`IDLE_POLL`] and tries again, so the loop sees `stop` within that time whatever
/// the network does. An error that says the listener is broken (closed, not listening or no
/// socket) is logged and ends the loop. No other error does:
/// an interrupted accept is retried at once, a connection that died in the queue is logged and
/// skipped, any other error waits [`AcceptTiming::backoff_for`] before the next try.
pub fn run_accept_loop<A: Acceptor>(
    name: &str,
    listener: &A,
    stop: &dyn Fn() -> bool,
    timing: &AcceptTiming,
    env: &AcceptEnv<'_>,
    mut serve: impl FnMut(A::Conn),
) {
    let mut failures: u32 = 0;
    let mut log = ErrorLog::default();
    loop {
        if stop() {
            return;
        }
        let error = match listener.accept() {
            Ok(connection) => {
                if stop() {
                    return;
                }
                failures = 0;
                serve(connection);
                continue;
            }
            Err(error) => error,
        };
        if stop() {
            return;
        }
        let kind = error.kind();
        if kind == io::ErrorKind::Interrupted {
            continue;
        }
        if kind == io::ErrorKind::WouldBlock {
            // Nobody is waiting: not a failure, so no back-off and no log line.
            (env.sleep)(IDLE_POLL);
            continue;
        }
        if is_broken_listener(&error) {
            (env.log)(&format!(
                "{name}: the listener is broken and takes no more connections ({kind:?}): {error}"
            ));
            return;
        }
        failures = failures.saturating_add(1);
        let delay = if is_per_connection(kind) {
            Duration::ZERO
        } else {
            timing.backoff_for(failures)
        };
        if let Some(held_back) = log.due(kind, env.clock.now(), timing.log_interval) {
            let waiting = if delay.is_zero() {
                String::new()
            } else {
                format!("; waiting {delay:?} before the next try")
            };
            let held = if held_back > 0 {
                format!(" ({held_back} similar errors since the last line were not logged)")
            } else {
                String::new()
            };
            (env.log)(&format!(
                "{name}: accept failed ({kind:?}): {error}{waiting}{held}"
            ));
        }
        if !delay.is_zero() {
            (env.sleep)(delay);
        }
    }
}

/// Starts the thread of one accepted connection through `starter`.
///
/// `label` names the connection in the log (the peer address). When the system refuses the
/// thread, this one connection is refused: `body`, and with it the connection it owns, is
/// dropped, one line is logged, and `false` comes back. The listener goes on.
pub fn start_connection_thread<S: ThreadStarter>(
    starter: &S,
    thread_name: &str,
    label: &dyn Display,
    body: impl FnOnce() + Send + 'static,
) -> bool {
    match starter.start(thread_name, body) {
        Ok(handle) => {
            // The connection thread runs on its own; the loop never joins it.
            drop(handle);
            true
        }
        Err(error) => {
            tracing::warn!("connection {label}: refused, the thread could not be started: {error}");
            false
        }
    }
}

/// Tracks one accepted `stream` in `connections` so shutdown can close it, for every port's accept
/// step (the viewer, administration and worker ports share it, so one test covers the order).
///
/// The order is register first, then serve: a connection that arrives after `close_all` is shut
/// down on arrival by [`ConnectionSet::register`] and comes back `None` here (as does one whose
/// handle cannot be duplicated), so nothing is served after shutdown began. One line is logged
/// naming `port` and `label`; the caller drops the connection.
#[must_use]
pub fn track_connection(
    connections: &ConnectionSet,
    stream: &TcpStream,
    (port, label): (&str, &dyn Display),
) -> Option<ConnectionGuard> {
    let tracked = connections.register(stream);
    if tracked.is_none() {
        tracing::warn!("{port}: connection {label} refused, it cannot be tracked for shutdown");
    }
    tracked
}

#[cfg(test)]
pub mod test_double;

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
        io,
        sync::mpsc,
        time::{Duration, Instant},
    };

    use super::{
        AcceptEnv, AcceptTiming, Acceptor, run_accept_loop, start_connection_thread,
        track_connection,
    };
    use crate::{
        blocks::{clock::Clock, thread_start::RefusingThreads},
        control::shutdown::ConnectionSet,
    };

    /// A connection that arrives after the listener's set was closed is not tracked and is
    /// shut down on arrival (the peer reads end-of-file), while one that arrives before is
    /// tracked; this is the step the viewer, administration and worker ports all take, so
    /// swapping its order (serve first, track after) fails here for every port.
    #[test]
    fn a_connection_arriving_after_shutdown_began_is_not_tracked_and_is_closed() {
        use std::{
            io::Read,
            net::{TcpListener, TcpStream},
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let connect = || {
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            (client, server)
        };
        let set = ConnectionSet::new();

        let (_open_client, open_server) = connect();
        let guard = track_connection(&set, &open_server, ("test port", &"peer"));
        assert!(guard.is_some());
        assert_eq!(set.len(), 1);

        set.close_all();
        let (mut late_client, late_server) = connect();
        assert!(track_connection(&set, &late_server, ("test port", &"peer")).is_none());
        let mut byte = [0_u8; 1];
        assert_eq!(late_client.read(&mut byte).unwrap(), 0, "closed on arrival");
        assert_eq!(set.len(), 1, "the late connection is not in the set");
    }

    /// A clock the test advances by hand.
    struct FakeClock {
        base: Instant,
        elapsed: Cell<Duration>,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
                elapsed: Cell::new(Duration::ZERO),
            }
        }

        fn advance(&self, by: Duration) {
            self.elapsed.set(self.elapsed.get() + by);
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            self.base + self.elapsed.get()
        }
    }

    /// Plays a script of accept results, then raises the stop flag.
    struct ScriptedListener<'a> {
        script: RefCell<VecDeque<io::Result<u32>>>,
        stop: &'a Cell<bool>,
    }

    impl<'a> ScriptedListener<'a> {
        fn new(script: Vec<io::Result<u32>>, stop: &'a Cell<bool>) -> Self {
            Self {
                script: RefCell::new(script.into()),
                stop,
            }
        }
    }

    impl Acceptor for ScriptedListener<'_> {
        type Conn = u32;

        fn accept(&self) -> io::Result<u32> {
            let next = self.script.borrow_mut().pop_front();
            next.unwrap_or_else(|| {
                self.stop.set(true);
                Err(io::Error::other("script over"))
            })
        }
    }

    fn failure(kind: io::ErrorKind) -> io::Result<u32> {
        Err(io::Error::new(kind, "too many open files"))
    }

    /// Everything one run of the loop did.
    struct Outcome {
        served: Vec<u32>,
        sleeps: Vec<Duration>,
        lines: Vec<String>,
    }

    fn run(script: Vec<io::Result<u32>>, timing: &AcceptTiming) -> Outcome {
        let stop = Cell::new(false);
        let clock = FakeClock::new();
        let sleeps = RefCell::new(Vec::new());
        let lines = RefCell::new(Vec::new());
        let listener = ScriptedListener::new(script, &stop);
        let env = AcceptEnv::new(
            &clock,
            |wait| {
                sleeps.borrow_mut().push(wait);
                clock.advance(wait);
            },
            |line| lines.borrow_mut().push(line.to_owned()),
        );
        let mut served = Vec::new();
        run_accept_loop(
            "test listener",
            &listener,
            &|| stop.get(),
            timing,
            &env,
            |connection| served.push(connection),
        );
        drop(env);
        Outcome {
            served,
            sleeps: sleeps.into_inner(),
            lines: lines.into_inner(),
        }
    }

    #[test]
    fn the_wait_grows_to_the_cap_and_the_next_good_connection_is_served() {
        let timing = AcceptTiming {
            initial_backoff: Duration::from_millis(50),
            max_backoff: Duration::from_millis(300),
            log_interval: Duration::from_secs(3600),
        };
        let mut script: Vec<io::Result<u32>> =
            (0..5).map(|_| failure(io::ErrorKind::Other)).collect();
        script.push(Ok(7));
        let outcome = run(script, &timing);
        assert_eq!(outcome.served, vec![7]);
        let expected: Vec<Duration> = [50, 100, 200, 300, 300]
            .into_iter()
            .map(Duration::from_millis)
            .collect();
        assert_eq!(outcome.sleeps[..5], expected[..]);
    }

    #[test]
    fn a_run_of_equal_errors_logs_one_line_per_interval() {
        let timing = AcceptTiming {
            initial_backoff: Duration::from_millis(400),
            max_backoff: Duration::from_millis(400),
            log_interval: Duration::from_secs(1),
        };
        // Failures at 0.0 s (logged), 0.4 s and 0.8 s (held back), 1.2 s (logged again).
        let script = (0..4).map(|_| failure(io::ErrorKind::Other)).collect();
        let outcome = run(script, &timing);
        assert_eq!(outcome.lines.len(), 2, "lines: {:?}", outcome.lines);
        assert!(outcome.lines[0].contains("test listener"));
        assert!(outcome.lines[1].contains("2 similar errors"));
    }

    #[test]
    fn each_error_kind_gets_its_own_line() {
        let script = vec![
            failure(io::ErrorKind::Other),
            failure(io::ErrorKind::PermissionDenied),
            failure(io::ErrorKind::Other),
        ];
        let outcome = run(script, &AcceptTiming::default());
        assert_eq!(outcome.lines.len(), 2, "lines: {:?}", outcome.lines);
    }

    /// An accept error is logged once per kind and interval.
    #[test]
    fn an_error_is_logged_once_for_each_kind_and_interval() {
        a_run_of_equal_errors_logs_one_line_per_interval();
        each_error_kind_gets_its_own_line();

        // Both rules in one run: a line for each kind at 0.0 s and 0.4 s, the first kind held
        // back at 0.8 s and due again at 1.2 s. One line per kind without the interval gives
        // four lines, one interval for all kinds gives two.
        let timing = AcceptTiming {
            initial_backoff: Duration::from_millis(400),
            max_backoff: Duration::from_millis(400),
            log_interval: Duration::from_secs(1),
        };
        let script = [
            io::ErrorKind::Other,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::Other,
            io::ErrorKind::Other,
        ];
        let outcome = run(script.into_iter().map(failure).collect(), &timing);
        assert_eq!(outcome.lines.len(), 3, "lines: {:?}", outcome.lines);
    }

    #[test]
    fn an_interrupted_accept_is_retried_at_once_without_a_line() {
        let script = vec![failure(io::ErrorKind::Interrupted), Ok(3)];
        let outcome = run(script, &AcceptTiming::default());
        assert_eq!(outcome.served, vec![3]);
        assert_eq!(outcome.sleeps, Vec::<Duration>::new());
        assert_eq!(outcome.lines, Vec::<String>::new());
    }

    #[test]
    fn an_idle_listener_rests_a_short_poll_without_a_line_or_a_back_off() {
        let script = vec![
            failure(io::ErrorKind::WouldBlock),
            failure(io::ErrorKind::WouldBlock),
            Ok(5),
        ];
        let outcome = run(script, &AcceptTiming::default());
        assert_eq!(outcome.served, vec![5]);
        assert_eq!(outcome.sleeps[..2], [super::IDLE_POLL, super::IDLE_POLL]);
        assert!(outcome.lines.is_empty(), "lines: {:?}", outcome.lines);
    }

    #[test]
    fn a_real_listener_ends_on_the_stop_signal_without_any_connection() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let polls = Cell::new(0_u32);
        let mut served = 0_u32;
        let env = AcceptEnv::new(FakeClock::new(), |_| polls.set(polls.get() + 1), |_| {});
        run_accept_loop(
            "real listener",
            &listener,
            // Raised by the third look: nothing ever connects, so the loop must come back by
            // itself instead of waiting in accept.
            &|| polls.get() >= 2,
            &AcceptTiming::default(),
            &env,
            |_| served += 1,
        );
        assert_eq!(served, 0);
        assert_eq!(polls.get(), 2);
    }

    #[test]
    fn a_connection_that_died_in_the_queue_is_logged_and_not_waited_for() {
        let script = vec![failure(io::ErrorKind::ConnectionAborted), Ok(4)];
        let outcome = run(script, &AcceptTiming::default());
        assert_eq!(outcome.served, vec![4]);
        assert_eq!(outcome.sleeps, Vec::<Duration>::new());
        assert_eq!(outcome.lines.len(), 1);
    }

    #[test]
    fn the_wait_starts_over_after_a_good_connection() {
        let timing = AcceptTiming::default();
        let script = vec![
            failure(io::ErrorKind::Other),
            failure(io::ErrorKind::Other),
            Ok(1),
            failure(io::ErrorKind::Other),
        ];
        let outcome = run(script, &timing);
        assert_eq!(outcome.served, vec![1]);
        assert_eq!(outcome.sleeps[0], timing.initial_backoff);
        assert_eq!(outcome.sleeps[2], timing.initial_backoff);
    }

    #[test]
    fn the_loop_ends_on_the_stop_signal_without_accepting() {
        let stop = Cell::new(true);
        let listener = ScriptedListener::new(vec![Ok(1)], &stop);
        let env = AcceptEnv::new(FakeClock::new(), |_| {}, |_| {});
        let mut served = Vec::new();
        run_accept_loop(
            "stopped",
            &listener,
            &|| stop.get(),
            &AcceptTiming::default(),
            &env,
            |connection| served.push(connection),
        );
        assert_eq!(served, Vec::<u32>::new());
        assert_eq!(listener.script.borrow().len(), 1);
    }

    /// A listener that can never accept again ends the loop with one line that says so: no
    /// wait and no further accept. Fails when the loop backs off and tries for ever.
    #[test]
    fn a_broken_listener_ends_the_loop_and_is_reported() {
        for code in super::BROKEN_LISTENER_CODES {
            let script = vec![Err(io::Error::from_raw_os_error(code)), Ok(9)];
            let outcome = run(script, &AcceptTiming::default());
            assert_eq!(outcome.served, Vec::<u32>::new(), "code {code}");
            assert_eq!(outcome.sleeps, Vec::<Duration>::new(), "code {code}");
            assert_eq!(outcome.lines.len(), 1, "lines: {:?}", outcome.lines);
            assert!(outcome.lines[0].contains("the listener is broken"));
        }
    }

    /// The real accept of a socket that never listened is such an error on this system. A
    /// back-off here (the code is not recognised) fails in the sleeper instead of looping.
    #[test]
    fn a_real_socket_that_does_not_listen_ends_the_loop() {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("a socket");
        let address: std::net::SocketAddr = "127.0.0.1:0".parse().expect("an address");
        socket.bind(&address.into()).expect("bound");
        let listener = std::net::TcpListener::from(socket);
        let lines = RefCell::new(Vec::new());
        let env = AcceptEnv::new(
            FakeClock::new(),
            |wait| panic!("a broken listener is not waited for: {wait:?}"),
            |line| lines.borrow_mut().push(line.to_owned()),
        );
        run_accept_loop(
            "not listening",
            &listener,
            &|| false,
            &AcceptTiming::default(),
            &env,
            |_| panic!("nothing can be accepted"),
        );
        drop(env);
        let lines = lines.into_inner();
        assert_eq!(lines.len(), 1, "lines: {lines:?}");
        assert!(lines[0].contains("the listener is broken"), "{lines:?}");
    }

    #[test]
    fn the_backoff_never_passes_the_cap() {
        let timing = AcceptTiming::default();
        assert_eq!(timing.backoff_for(0), Duration::ZERO);
        assert_eq!(timing.backoff_for(1), timing.initial_backoff);
        assert_eq!(timing.backoff_for(500), timing.max_backoff);
        assert_eq!(timing.backoff_for(u32::MAX), timing.max_backoff);
    }

    #[test]
    fn a_refused_thread_start_refuses_that_one_connection_and_the_loop_goes_on() {
        let starter = RefusingThreads::first(1);
        let stop = Cell::new(false);
        let listener = ScriptedListener::new(vec![Ok(10), Ok(11)], &stop);
        let env = AcceptEnv::new(FakeClock::new(), |_| {}, |_| {});
        let (sender, receiver) = mpsc::channel();
        let mut start_results = Vec::new();
        run_accept_loop(
            "test listener",
            &listener,
            &|| stop.get(),
            &AcceptTiming::default(),
            &env,
            |connection| {
                let sender = sender.clone();
                start_results.push(start_connection_thread(
                    &starter,
                    "test-connection",
                    &connection,
                    move || sender.send(connection).expect("the test listens"),
                ));
            },
        );
        drop(sender);
        assert_eq!(start_results, vec![false, true]);
        // Only the second connection got a thread; the first was refused and dropped.
        assert_eq!(receiver.iter().collect::<Vec<_>>(), vec![11]);
    }
}
