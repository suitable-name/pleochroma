//! Finding a paired coordinator again after it moved to another address.
//!
//! A remote paired through a link is accepted under the fixed coordinator certificate name at
//! any address, so it is still the same coordinator at a new IP. When no saved address answers as the paired
//! coordinator, [`notify_unreachable`]
//! (called by the connection code) starts one background search of the local network
//! ([`pleochroma_net::discovery::browse`], matched by the saved certificate authority's
//! fingerprint) and hands the result to the handler `gui::remote` installed with
//! [`set_handler`]. The search never blocks the connection that triggered it, runs at most
//! one at a time and at most once a minute.
//!
//! Every announced address is dialed. A saved address that answers means the coordinator did
//! not move; else the address that answered leads the new saved list.

use crate::{
    bridge::remote::{remote_render::Answer, route},
    gui::{background::guarded, thread_start::start_thread},
};
use pleochroma_net::{
    discovery::{self, Found},
    tls,
};
use std::{
    io,
    net::Ipv4Addr,
    path::Path,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How long one search accepts new announcements; the checks of the last ones can end a few
/// seconds later.
pub const SEARCH_TIME: Duration = Duration::from_secs(20);

/// How many announced addresses one check dials at most: a foreign announcement must not make
/// this computer dial without limit.
const MAX_ANNOUNCED_ADDRESSES: usize = 8;

/// How many announcements wait while one is checked.
const QUEUED_ANNOUNCEMENTS: usize = 8;

/// The shortest time between two searches, so an offline coordinator is not searched for on
/// every failed connection.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// What runs on the search thread: it gets the certificate folder of the unreachable remote.
type Handler = Box<dyn Fn(&str) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();
/// One search for the whole program, whatever window asked.
static GATE: SearchGate = SearchGate::new();

/// Lets one search run at a time and at most one start per `RETRY_AFTER`.
struct SearchGate {
    searching: AtomicBool,
    last: Mutex<Option<Instant>>,
}

/// The right to search; ends when it is dropped, also in a panic.
struct SearchTurn<'a>(&'a SearchGate);

impl SearchGate {
    const fn new() -> Self {
        Self {
            searching: AtomicBool::new(false),
            last: Mutex::new(None),
        }
    }

    /// A turn that starts at `now`, or `None` while one is alive or the last start is
    /// younger than `RETRY_AFTER`.
    fn begin(&self, now: Instant) -> Option<SearchTurn<'_>> {
        if self.searching.swap(true, Ordering::AcqRel) {
            return None;
        }
        // From here on every return drops the turn, which lowers the flag.
        let turn = SearchTurn(self);
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|at| now.saturating_duration_since(at) < RETRY_AFTER) {
            return None;
        }
        *last = Some(now);
        drop(last);
        Some(turn)
    }

    /// Forgets the last start, for a search that never began.
    fn forget_start(&self) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Drop for SearchTurn<'_> {
    fn drop(&mut self) {
        self.0.searching.store(false, Ordering::Release);
    }
}

/// Installs the function that searches and saves the result. Returns `false` when one is
/// installed already (the first one stays).
pub fn set_handler(handler: impl Fn(&str) + Send + Sync + 'static) -> bool {
    HANDLER.set(Box::new(handler)).is_ok()
}

/// Starts a background search for the remote whose certificates live in `cert_dir`, unless
/// no handler is installed, a search is running or one ran in the last minute.
pub fn notify_unreachable(cert_dir: &str) {
    let Some(handler) = HANDLER.get() else {
        return;
    };
    let Some(turn) = GATE.begin(Instant::now()) else {
        return;
    };
    if let Err(error) = start_search(turn, cert_dir.to_owned(), move |dir| handler(dir)) {
        tracing::warn!("Could not start the coordinator search: {error}");
    }
}

/// Runs `handler` on the search thread. The turn ends with the thread, also after a panic;
/// a refused start ends it at once and does not count as a search.
fn start_search(
    turn: SearchTurn<'static>,
    cert_dir: String,
    handler: impl FnOnce(&str) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let gate = turn.0;
    start_thread("remote-rediscover", move || {
        let _turn = turn;
        let _ = guarded("the coordinator search", || handler(&cert_dir));
    })
    // The refused closure is dropped already, and the turn with it.
    .inspect_err(|_| gate.forget_start())
}

/// A verified announcement and the address (`host:port`) that answered.
#[derive(Debug)]
pub struct Located {
    /// The announcement.
    pub found: Found,
    /// The address that completed the handshake.
    pub answered: String,
}

/// The fingerprint of the certificate authority saved in `cert_dir`: the identity of a paired
/// coordinator, which its addresses are not.
///
/// # Errors
///
/// A plain sentence when `ca.pem` cannot be read or holds no certificate.
pub fn saved_authority(cert_dir: &str) -> Result<tls::Fingerprint, String> {
    let ca_path = Path::new(cert_dir).join("ca.pem");
    let certs = tls::load_certs(&ca_path)
        .map_err(|_| "The saved certificate authority could not be read.".to_owned())?;
    let ca = certs
        .first()
        .ok_or_else(|| "The saved certificate authority is empty.".to_owned())?;
    Ok(tls::fingerprint(ca))
}

/// Listens on the local network for the coordinator of the certificate authority saved in
/// `cert_dir` and returns the first announcement that `verify` accepts, or an error after
/// `timeout`. `verify` returns the address that completed the handshake. An announcement it
/// rejects is skipped, is not checked again in this search, and the search goes on.
///
/// An announcement only carries the fingerprint of a public certificate authority, which anyone
/// on the network can copy. `verify` must therefore prove the announcer holds a certificate of
/// that authority (a real handshake with the saved certificates, as
/// [`crate::bridge::remote::remote_render::verify_announced`] does) before the result is used.
///
/// Blocking: call it from a background thread. Dropping the browser at the end stops the
/// search.
///
/// # Errors
///
/// A plain sentence when the saved certificate authority cannot be read, the discovery service
/// cannot start, or no announcement is verified in time.
pub fn find(
    cert_dir: &str,
    timeout: Duration,
    verify: impl Fn(&Found) -> Option<String>,
) -> Result<Located, String> {
    let fingerprint = saved_authority(cert_dir)?;
    let (sender, receiver) = mpsc::sync_channel(QUEUED_ANNOUNCEMENTS);
    let browser = discovery::browse(&fingerprint, move |found| deliver(&sender, found))?;
    let result = first_verified(&receiver, timeout, Instant::now, verify);
    drop(browser);
    result.ok_or_else(|| "The coordinator was not found on this network.".to_owned())
}

/// Queues an announcement for the search.
fn deliver(sender: &mpsc::SyncSender<Found>, found: Found) {
    // A full queue drops it (mDNS repeats a real one), and the receiver is gone once a
    // result was taken. It never blocks: this runs on the browse thread.
    let _ = sender.try_send(found);
}

/// The first announcement `verify` accepts that arrives on `receiver` before `timeout` is
/// over, or that already waits when it is.
fn first_verified(
    receiver: &mpsc::Receiver<Found>,
    timeout: Duration,
    now: impl Fn() -> Instant,
    verify: impl Fn(&Found) -> Option<String>,
) -> Option<Located> {
    let deadline = now() + timeout;
    let mut rejected: Vec<(Vec<Ipv4Addr>, u16)> = Vec::new();
    let mut check = |found: Found| {
        let key = (found.addrs.clone(), found.port);
        if rejected.contains(&key) {
            return None;
        }
        if let Some(answered) = verify(&found) {
            return Some(Located { found, answered });
        }
        rejected.push(key);
        None
    };
    while let Some(left) = deadline.checked_duration_since(now()) {
        match receiver.recv_timeout(left) {
            Ok(found) => {
                if let Some(located) = check(found) {
                    return Some(located);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    // One look only: while the queue is emptied a flood would fill it again.
    queued(receiver).into_iter().find_map(check)
}

/// The announcements that wait now, at most a queue full of them.
fn queued(receiver: &mpsc::Receiver<Found>) -> Vec<Found> {
    receiver.try_iter().take(QUEUED_ANNOUNCEMENTS).collect()
}

/// Every announced address as `host:port` with the announced port.
fn host_ports(found: &Found) -> Vec<String> {
    found
        .addrs
        .iter()
        .map(|ip| format!("{ip}:{}", found.port))
        .collect()
}

fn is_saved(address: &str, saved: &[String]) -> bool {
    saved.iter().any(|entry| entry.trim() == address.trim())
}

/// The addresses of `found` to dial, the saved ones first, the others in their order.
#[must_use]
pub fn candidates_for(found: &Found, saved: &[String]) -> Vec<String> {
    let mut candidates = host_ports(found);
    candidates.sort_by_key(|address| !is_saved(address, saved));
    candidates.truncate(MAX_ANNOUNCED_ADDRESSES);
    candidates
}

/// The first answer of a saved address, else the quickest one.
#[must_use]
pub fn best_answer(answers: &[Answer], saved: &[String]) -> Option<String> {
    answers
        .iter()
        .find(|answer| is_saved(&answer.address, saved))
        .or_else(|| answers.iter().min_by_key(|answer| answer.took))
        .map(|answer| answer.address.clone())
}

/// The address list to save, the one that answered first; `None` when it is saved already.
#[must_use]
pub fn moved_addresses(located: &Located, saved: &[String]) -> Option<Vec<String>> {
    if is_saved(&located.answered, saved) {
        return None;
    }
    let mut addresses = vec![located.answered.clone()];
    addresses.extend(
        host_ports(&located.found)
            .into_iter()
            .filter(|address| *address != located.answered),
    );
    addresses.truncate(route::MAX_DIALED_ADDRESSES);
    Some(addresses)
}

/// The sentence shown after a coordinator was found at a new address, for example
/// "Studio PC moved to 192.168.1.40." `name` may be empty.
#[must_use]
pub fn moved_status(name: &str, addresses: &[String]) -> String {
    let who = if name.trim().is_empty() {
        "The coordinator"
    } else {
        name.trim()
    };
    let host = addresses
        .first()
        .and_then(|address| tls::host_for_server_name(address))
        .unwrap_or("a new address");
    format!("{who} moved to {host}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn found(addrs: &[Ipv4Addr]) -> Found {
        Found {
            name: "Studio PC".to_owned(),
            addrs: addrs.to_vec(),
            port: 7878,
        }
    }

    #[test]
    fn the_address_that_answered_is_saved_first_also_when_it_sorts_fourth() {
        let four = found(&[
            Ipv4Addr::new(10, 8, 0, 2),
            Ipv4Addr::new(172, 17, 0, 1),
            Ipv4Addr::new(172, 28, 48, 1),
            Ipv4Addr::new(192, 168, 1, 40),
        ]);
        let saved = ["192.168.1.20:7878".to_owned()];
        assert_eq!(
            candidates_for(&four, &saved),
            [
                "10.8.0.2:7878",
                "172.17.0.1:7878",
                "172.28.48.1:7878",
                "192.168.1.40:7878"
            ]
        );
        let located = Located {
            found: four,
            answered: "192.168.1.40:7878".to_owned(),
        };
        assert_eq!(
            moved_addresses(&located, &saved).expect("it moved"),
            ["192.168.1.40:7878", "10.8.0.2:7878", "172.17.0.1:7878"]
        );
    }

    fn answer(address: &str, ms: u64) -> Answer {
        Answer {
            address: address.to_owned(),
            took: Duration::from_millis(ms),
        }
    }

    #[test]
    fn a_coordinator_that_answers_at_a_saved_address_did_not_move() {
        let saved = [
            "192.168.1.40:7878".to_owned(),
            "10.0.0.5:7878".to_owned(),
        ];
        let at_saved = [
            answer("172.28.48.1:7878", 1),
            answer("192.168.1.40:7878", 40),
        ];
        let lan = Some("192.168.1.40:7878".to_owned());
        assert_eq!(best_answer(&at_saved, &saved), lan);
        let elsewhere = [
            answer("172.28.48.1:7878", 9),
            answer("172.17.0.1:7878", 3),
        ];
        assert_eq!(
            best_answer(&elsewhere, &saved),
            Some("172.17.0.1:7878".to_owned())
        );
        assert_eq!(best_answer(&[], &saved), None);
        assert_eq!(
            best_answer(&at_saved, &[" 192.168.1.40:7878 ".to_owned()]),
            lan
        );
        let located = Located {
            found: found(&[
                Ipv4Addr::new(10, 0, 0, 5),
                Ipv4Addr::new(172, 28, 48, 1),
                Ipv4Addr::new(192, 168, 1, 40),
            ]),
            answered: "192.168.1.40:7878".to_owned(),
        };
        assert_eq!(moved_addresses(&located, &saved), None);
    }

    #[test]
    fn at_most_eight_addresses_are_dialed_and_a_saved_one_is_among_them() {
        let saved = ["10.0.0.10:7878".to_owned()];
        let candidates = |n: u8| {
            let addrs: Vec<Ipv4Addr> = (1..=n).map(|i| Ipv4Addr::new(10, 0, 0, i)).collect();
            candidates_for(&found(&addrs), &saved)
        };
        let numbered = |last: u8| -> Vec<String> {
            (1..=last).map(|i| format!("10.0.0.{i}:7878")).collect()
        };
        assert_eq!(candidates(7), numbered(7));
        assert_eq!(candidates(8), numbered(8));
        let mut expected = saved.to_vec();
        expected.extend(numbered(7));
        assert_eq!(candidates(10), expected);
    }

    #[test]
    fn an_announcement_that_waits_at_the_deadline_is_still_checked() {
        let clock = Cell::new(Instant::now());
        let (sender, receiver) = mpsc::sync_channel(8);
        let mut fake = found(&[Ipv4Addr::new(10, 9, 9, 9)]);
        fake.port = 1;
        sender.send(fake).expect("open channel");
        sender
            .send(found(&[Ipv4Addr::new(192, 168, 1, 40)]))
            .expect("open channel");
        let located = first_verified(
            &receiver,
            Duration::from_secs(20),
            || clock.get(),
            |f| {
                if f.port == 1 {
                    clock.set(clock.get() + Duration::from_secs(30));
                    None
                } else {
                    Some("192.168.1.40:7878".to_owned())
                }
            },
        )
        .expect("the waiting announcement is checked");
        assert_eq!(located.answered, "192.168.1.40:7878");
        assert_eq!(located.found.port, 7878);
    }

    #[test]
    fn a_rejected_announcement_is_checked_once_however_often_it_is_repeated() {
        for jump in [Duration::ZERO, Duration::from_secs(30)] {
            let clock = Cell::new(Instant::now());
            let calls = Cell::new(0_u32);
            let (sender, receiver) = mpsc::sync_channel(8);
            for port in [1, 1, 1, 1, 1, 2, 7878] {
                let mut announced = found(&[Ipv4Addr::new(10, 9, 9, 9)]);
                announced.port = port;
                sender.send(announced).expect("open channel");
            }
            let located = first_verified(
                &receiver,
                Duration::from_secs(20),
                || clock.get(),
                |f| {
                    calls.set(calls.get() + 1);
                    if calls.get() == 1 {
                        clock.set(clock.get() + jump);
                    }
                    (f.port == 7878).then(|| "10.9.9.9:7878".to_owned())
                },
            )
            .expect("the real one");
            assert_eq!(located.found.port, 7878);
            assert_eq!(calls.get(), 3, "jump {jump:?}");
        }
    }

    #[test]
    fn a_full_queue_drops_announcements_and_never_blocks_the_browser() {
        let (sender, receiver) = mpsc::sync_channel(QUEUED_ANNOUNCEMENTS);
        for _ in 0..100 {
            deliver(&sender, found(&[Ipv4Addr::new(10, 9, 9, 9)]));
        }
        assert_eq!(receiver.try_iter().count(), 8);
        drop(receiver);
        deliver(&sender, found(&[Ipv4Addr::new(10, 9, 9, 9)]));
    }

    #[test]
    fn a_search_that_panics_ends_its_turn() {
        let gate = SearchGate::new();
        let start = Instant::now();
        let turn = gate.begin(start).expect("a first turn");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _turn = turn;
            panic!("search failed");
        }));
        assert!(result.is_err());
        assert!(gate.begin(start + RETRY_AFTER).is_some());
    }

    #[test]
    fn a_refused_start_does_not_block_the_next_search() {
        let second = Duration::from_secs(1);
        let t = Instant::now();
        let gate = SearchGate::new();
        let turn = gate.begin(t).expect("a first turn");
        assert!(gate.begin(t + RETRY_AFTER * 2).is_none());
        drop(turn);
        assert!(gate.begin(t + Duration::from_secs(59)).is_none());
        assert!(gate.begin(t + RETRY_AFTER).is_some());

        let gate = SearchGate::new();
        drop(gate.begin(t));
        gate.forget_start();
        assert!(gate.begin(t + second).is_some());

        let gate = SearchGate::new();
        drop(gate.begin(t));
        assert!(gate.begin(t + second).is_none());
        assert!(gate.begin(t + RETRY_AFTER).is_some());
    }

    #[test]
    fn a_refused_direct_start_leaves_its_place_ready_for_the_next_try() {
        let gate: &'static SearchGate = Box::leak(Box::new(SearchGate::new()));
        let t = Instant::now();

        let fault = crate::harness_support::refuse_next_thread("remote-rediscover");
        let turn = gate.begin(t).expect("a first turn");
        assert!(start_search(turn, "dir".to_owned(), |_| {}).is_err());
        assert!(fault.reached());

        let (sender, receiver) = mpsc::channel();
        let turn = gate.begin(t).expect("flag and time are free again");
        let handle = start_search(turn, "dir".to_owned(), move |dir| {
            sender.send(dir.to_owned()).expect("open channel");
        })
        .expect("the thread starts");
        handle.join().expect("the thread ends");
        assert_eq!(receiver.try_recv().expect("the handler ran"), "dir");

        let turn = gate.begin(t + RETRY_AFTER).expect("a minute later");
        let handle = start_search(turn, "dir".to_owned(), |_| panic!("boom"))
            .expect("the thread starts");
        handle.join().expect("the panic is caught");
        assert!(gate.begin(t + RETRY_AFTER * 2).is_some());
    }

    #[test]
    fn a_search_ends_at_its_deadline_and_with_its_browser() {
        let start = Instant::now();
        let refuse = |_: &Found| None;

        let (sender, receiver) = mpsc::sync_channel(8);
        sender
            .send(found(&[Ipv4Addr::new(10, 9, 9, 9)]))
            .expect("open channel");
        assert!(first_verified(&receiver, Duration::ZERO, || start, refuse).is_none());
        assert!(first_verified(&receiver, Duration::ZERO, || start, refuse).is_none());
        drop(sender);
        assert!(first_verified(&receiver, Duration::from_secs(20), || start, refuse).is_none());
    }

    #[test]
    fn the_status_names_the_coordinator_and_its_new_host_without_a_port() {
        let list = ["192.168.1.40:7878".to_owned()];
        assert_eq!(
            moved_status("Studio PC", &list),
            "Studio PC moved to 192.168.1.40."
        );
        assert_eq!(
            moved_status("  ", &list),
            "The coordinator moved to 192.168.1.40."
        );
    }

    #[test]
    fn a_folder_without_a_certificate_authority_is_reported_in_plain_words() {
        let error = find(
            "Z:/this/folder/does/not/exist",
            Duration::from_millis(10),
            |_| None,
        )
        .expect_err("no ca.pem there");
        assert!(error.contains("certificate authority"), "{error}");
    }

    #[test]
    fn a_folder_without_a_readable_authority_has_no_identity() {
        let empty = tempfile::tempdir().expect("a temporary folder");
        std::fs::write(empty.path().join("ca.pem"), "").expect("an empty file");
        for folder in [
            "Z:/this/folder/does/not/exist",
            empty.path().to_str().expect("a UTF-8 path"),
        ] {
            let error = saved_authority(folder).expect_err("no authority there");
            assert!(error.contains("certificate authority"), "{error}");
        }
        let paired = tempfile::tempdir().expect("a temporary folder");
        let _server = tls::test_pki::loopback_mtls(paired.path());
        let folder = paired.path().to_str().expect("a UTF-8 path");
        let fingerprint = saved_authority(folder).expect("an authority");
        assert_eq!(saved_authority(folder), Ok(fingerprint));
    }

    /// A fake announcement (the public authority tag, but no handshake with the saved
    /// certificates) is skipped, and the search keeps listening for the real one.
    #[test]
    fn a_rejected_announcement_is_skipped_and_the_real_one_is_taken() {
        let (sender, receiver) = mpsc::channel();
        let mut fake = found(&[Ipv4Addr::new(10, 9, 9, 9)]);
        fake.port = 1;
        sender.send(fake).expect("open channel");
        sender
            .send(found(&[Ipv4Addr::new(192, 168, 1, 40)]))
            .expect("open channel");
        let accepted = first_verified(&receiver, Duration::from_secs(2), Instant::now, |f| {
            (f.port == 7878).then(|| "192.168.1.40:7878".to_owned())
        })
        .expect("the real announcement is accepted");
        assert_eq!(accepted.answered, "192.168.1.40:7878");
    }

    /// When nothing passes verification nothing is returned, so nothing is ever saved.
    #[test]
    fn nothing_is_returned_when_every_announcement_fails_verification() {
        let (sender, receiver) = mpsc::channel();
        sender
            .send(found(&[Ipv4Addr::new(10, 9, 9, 9)]))
            .expect("open channel");
        let start = Instant::now();
        assert!(
            first_verified(&receiver, Duration::from_millis(100), Instant::now, |_| None).is_none()
        );
        assert!(start.elapsed() >= Duration::from_millis(100));
    }
}
