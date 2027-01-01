//! [`SocketWatch`]: a watcher thread turns "the peer sent something" into a wake-up, so the
//! owner of a connection can sleep on one wait for data, for its own events and for its next
//! deadline.
//!
//! # Why a thread
//!
//! The stream the owner reads is a `TcpStream` or a TLS stream over one, behind wrappers. It
//! cannot be split between a reader thread and the writing owner, and a blocking read cannot
//! be woken from outside. The watcher holds a second handle of the raw socket and parks in
//! `peek` on it (which consumes nothing). Once the socket is readable (bytes, end of file or
//! an error), it sets the flag [`SocketWatch::take_ready`] reads and calls `wake`. It then
//! waits for the owner's acknowledgement before it peeks again, so a message the owner has
//! not read yet does not wake it over and over.
//!
//! Bytes TLS has already decrypted are invisible to `peek`; the owner asks its TLS session
//! before it waits.
//!
//! # The watcher ends with its request
//!
//! It has no stop flag of its own. It exits when `wake` says nobody listens any more or the
//! acknowledgement sender is gone. One parked in `peek` on a socket without a read timeout
//! exits at the connection's next byte or its close, so a connection keeps at most one such
//! thread. On a socket with a read timeout it also looks, after each timeout, whether the
//! acknowledgement sender is gone and ends then: on Windows a closed socket does not end a
//! waiting `peek` of another handle.

use crate::framing;
use std::{
    io,
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// The owner's end of a socket watcher.
pub struct SocketWatch {
    ready: Arc<AtomicBool>,
    ack: mpsc::Sender<()>,
    /// The watcher reported readiness and waits for [`Self::acknowledge`].
    owes_ack: bool,
}

impl SocketWatch {
    /// Starts the watcher of `socket` on the thread `spawn` makes for it. The watcher calls
    /// `wake` when the socket became readable; `wake` returns `false` when nobody listens any
    /// more, and the thread ends then.
    ///
    /// # Errors
    ///
    /// The error of `spawn`: no watcher runs.
    pub fn start(
        socket: TcpStream,
        wake: impl Fn() -> bool + Send + 'static,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
    ) -> io::Result<Self> {
        let ready = Arc::new(AtomicBool::new(false));
        let (ack, acknowledged) = mpsc::channel::<()>();
        let flag = Arc::clone(&ready);
        spawn(Box::new(move || {
            watch(&socket, &flag, &wake, &acknowledged);
        }))?;
        Ok(Self {
            ready,
            ack,
            owes_ack: false,
        })
    }

    /// Whether the socket became readable since the last call (and clears it).
    pub fn take_ready(&mut self) -> bool {
        let ready = self.ready.swap(false, Ordering::AcqRel);
        self.owes_ack |= ready;
        ready
    }

    /// Tells the watcher the owner has read what made the socket readable, so it peeks again;
    /// a no-op when the watcher reported nothing since the last call.
    pub fn acknowledge(&mut self) {
        if std::mem::take(&mut self.owes_ack) {
            let _ = self.ack.send(());
        }
    }
}

/// The watcher thread: peek, report readiness, wait for the acknowledgement, repeat.
fn watch(
    socket: &TcpStream,
    ready: &AtomicBool,
    wake: &dyn Fn() -> bool,
    acknowledged: &mpsc::Receiver<()>,
) {
    let mut probe = [0_u8; 1];
    loop {
        match socket.peek(&mut probe) {
            // A read timeout on the shared socket ended this peek: not readiness.
            Err(e) if framing::is_read_timeout(&e) => {
                if matches!(acknowledged.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                    return;
                }
                std::thread::yield_now();
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            // Data, end of file (`Ok(0)`) or a failure: the owner reads and finds out which.
            Ok(_) | Err(_) => ready.store(true, Ordering::Release),
        }
        if !wake() || acknowledged.recv().is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write as _, net::TcpListener, thread, time::Duration};

    /// A connected loopback pair `(server side, client side)` on a port the system chose.
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = listener.local_addr().expect("an address");
        let client = TcpStream::connect(address).expect("connects");
        let (server, _) = listener.accept().expect("accepts");
        (server, client)
    }

    fn spawn(work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        thread::Builder::new().spawn(work).map(drop)
    }

    #[test]
    fn a_parked_watcher_ends_with_its_connection() {
        let (server, mut client) = pair();
        server
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("the timeout is set");
        let handle = || server.try_clone().expect("a second handle");

        let (alive, alive_rx) = mpsc::channel::<()>();
        let watch = SocketWatch::start(
            handle(),
            move || {
                drop(alive.clone());
                true
            },
            spawn,
        )
        .expect("the watcher starts");
        drop(watch);
        assert!(alive_rx.recv().is_err(), "the thread ended with its closure");

        let refused = SocketWatch::start(
            handle(),
            || true,
            |_| Err(io::Error::other("no thread")),
        );
        assert_eq!(
            refused.err().map(|error| error.to_string()),
            Some("no thread".to_owned())
        );

        let (alive, alive_rx) = mpsc::channel::<()>();
        client.write_all(b"x").expect("the byte is sent");
        let mut watch = SocketWatch::start(
            handle(),
            move || {
                drop(alive.clone());
                false
            },
            spawn,
        )
        .expect("the watcher starts");
        assert!(alive_rx.recv().is_err(), "nobody listens, so it ended");
        assert!(watch.take_ready());
    }
}
