//! What a test needs to drive one listener's accept loop with failing accepts: a scripted accept
//! source, a clock and a sleeper it moves by hand, and the checks every listener's loop must
//! pass.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io,
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

use super::{AcceptEnv, AcceptTiming, Acceptor};
use crate::blocks::clock::Clock;

/// An accept source that plays a script of results and, when the script is over, calls `stop`
/// and fails once more.
pub struct ScriptedAccept<'a> {
    script: RefCell<VecDeque<io::Result<TcpStream>>>,
    stop: &'a dyn Fn(),
}

impl Acceptor for ScriptedAccept<'_> {
    type Conn = TcpStream;

    fn accept(&self) -> io::Result<TcpStream> {
        let next = self.script.borrow_mut().pop_front();
        next.unwrap_or_else(|| {
            (self.stop)();
            Err(io::Error::other("script over"))
        })
    }
}

/// A clock the sleeper advances.
struct HandClock {
    base: Instant,
    elapsed: Cell<Duration>,
}

impl Clock for HandClock {
    fn now(&self) -> Instant {
        self.base + self.elapsed.get()
    }
}

/// Checks what a listener's accept loop does with three failures of one kind, one of another kind
/// and a good connection.
///
/// The good connection is served, the waits grow as [`AcceptTiming::backoff_for`] says, and exactly
/// one line per error kind is logged, each led by `name`.
///
/// `run` receives the scripted source, the default timing, the environment and the serve step to
/// pass to the listener's loop; `stop` is raised by the source when its script is over, so the
/// loop under test must read the same flag. Fails when the loop ends on an error, spins without
/// waiting, or logs every failure.
///
/// # Panics
///
/// When the loop misbehaves in one of those ways, or the loopback socket for the good connection
/// cannot be set up.
pub fn assert_loop_backs_off_logs_once_per_kind_and_keeps_serving(
    name: &str,
    stop: &dyn Fn(),
    run: impl FnOnce(&ScriptedAccept<'_>, &AcceptTiming, &AcceptEnv<'_>, &mut dyn FnMut(TcpStream)),
) {
    let side = TcpListener::bind("127.0.0.1:0").expect("bind");
    let _client = TcpStream::connect(side.local_addr().expect("addr")).expect("connect");
    let (good, _) = side.accept().expect("accept");
    let fail = |kind| Err(io::Error::new(kind, "too many open files"));
    let source = ScriptedAccept {
        script: RefCell::new(VecDeque::from(vec![
            fail(io::ErrorKind::Other),
            fail(io::ErrorKind::Other),
            fail(io::ErrorKind::Other),
            fail(io::ErrorKind::PermissionDenied),
            Ok(good),
        ])),
        stop,
    };
    let clock = HandClock {
        base: Instant::now(),
        elapsed: Cell::new(Duration::ZERO),
    };
    let sleeps = RefCell::new(Vec::new());
    let lines = RefCell::new(Vec::new());
    let env = AcceptEnv::new(
        &clock,
        |wait| {
            sleeps.borrow_mut().push(wait);
            clock.elapsed.set(clock.elapsed.get() + wait);
        },
        |line| lines.borrow_mut().push(line.to_owned()),
    );
    let timing = AcceptTiming::default();
    let mut served = 0_u32;
    run(&source, &timing, &env, &mut |_| served += 1);
    drop(env);
    assert_eq!(served, 1, "the good connection after the errors is served");
    let waits = sleeps.into_inner();
    assert_eq!(
        waits[..3],
        [
            timing.backoff_for(1),
            timing.backoff_for(2),
            timing.backoff_for(3)
        ],
        "the wait grows with every failure in a row"
    );
    let lines = lines.into_inner();
    assert_eq!(lines.len(), 2, "one line per error kind: {lines:?}");
    assert!(
        lines.iter().all(|line| line.starts_with(name)),
        "every line is led by the listener's name {name:?}: {lines:?}"
    );
}
