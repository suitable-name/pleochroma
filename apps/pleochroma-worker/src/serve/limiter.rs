//! The connection caps: [`ConnectionLimiter`] (`--max-connections`, one instance per listener role
//! -- viewers and joined workers are counted separately) and its RAII [`ConnectionSlot`].
//!
//! See `crate::serve`'s "Robustness" section.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A client certificate's SHA-256 fingerprint, the key of the per-certificate count. The same
/// type as `pleochroma_net::tls::Fingerprint`, spelled here so the limiter builds without the
/// `render` feature of that crate.
pub type Fingerprint = [u8; 32];

/// The share of `--max-connections` (one in this many, rounded down) kept back for monitor and
/// administrator sessions: ordinary connections never take these slots, so a flood of viewers
/// cannot lock the operator out of the administration session that ends it.
const RESERVE_DIVISOR: usize = 8;

/// The share of `--max-connections` (one in this many, never below [`MIN_PER_CERTIFICATE`])
/// one certificate may hold: a single stolen or misbehaving certificate cannot take every slot.
const PER_CERTIFICATE_DIVISOR: usize = 4;

/// The least one certificate may hold (and never more than the cap itself): the peak of one
/// Pleochroma Cut against one coordinator plus one for a reconnect overlap.
///
/// The peak, counted from the places Cut opens connections (every one goes through
/// `connect_and_handshake` in `apps/pleochroma-cut/src/bridge/remote/remote_render/connection/
/// handshake.rs`, one connection per call):
/// 1. the persistent live render connection (`persistent.rs`);
/// 2. the design-library session (`bridge/library/client.rs`, one per library session);
/// 3. one render lane of an export or batch (`batch_client.rs`, `export_thread/remote/`);
/// 4. one lane each of the pattern score, the RI range and the tilt sweep (`gui/batch/`),
///    which a user can run at the same time;
/// 5. one short-lived capability probe, one-shot preview or "Test connection".
///
/// That is 1 + 1 + 1 + 3 + 1 = 7 at once, plus one while a connection is being replaced = 8.
/// A monitor or the administration window holds one session and one reachability probe (2),
/// well under it. (This counting is a reading of the client code, listed for the owner.)
const MIN_PER_CERTIFICATE: usize = 8;

/// Who asks for a slot with [`ConnectionLimiter::try_acquire_for`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotClass {
    /// A viewer or worker connection: takes none of the reserved slots.
    Ordinary,
    /// A monitor or administrator session: may also take the reserved slots.
    Privileged,
    /// A joining worker: the worker port keeps no slots back, so it may take every slot.
    #[cfg(feature = "worker")]
    Worker,
}

/// Why [`ConnectionLimiter::try_acquire_for`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotRefusal {
    /// The cap (for this class) is reached; carries the active count seen.
    AtCapacity(usize),
    /// This certificate holds as many connections as one certificate may; carries what it
    /// holds and the per-certificate cap.
    CertificateCap {
        /// The connections the certificate holds now.
        held: usize,
        /// The most one certificate may hold.
        cap: usize,
    },
}

/// Caps how many connections this worker handles at once (`--max-connections`, default 64).
///
/// One instance per listener ROLE, created by [`super::start`]: the viewer listener's is
/// shared by every accepted viewer connection regardless of transport (TLS or
/// `--insecure-no-tls`) or build mode (library-only or `worker`); the coordinator's
/// worker port gets a second, separate instance (separate pools for viewers and
/// workers), held for as long as a joined worker stays registered.
///
/// `Clone` (cheap: `active` is already an `Arc`) so a listener's own accept loop and its
/// spawned connection threads can share one counter. The enrollment listener (`crate::enroll`)
/// builds its own pair instead of sharing the viewer or worker one: an unauthenticated flood
/// of bare TCP connects to the enrollment port must not exhaust slots meant for
/// authenticated viewers and workers on other ports.
#[derive(Debug, Clone)]
pub struct ConnectionLimiter {
    active: Arc<AtomicUsize>,
    max: usize,
    /// Slots only [`SlotClass::Privileged`] connections may take.
    reserve: usize,
    /// The most connections one certificate may hold (through [`Self::try_acquire_for`]).
    per_certificate: usize,
    /// The connections each certificate fingerprint holds now.
    holders: Arc<Mutex<HashMap<Fingerprint, usize>>>,
}

impl ConnectionLimiter {
    /// `pub(crate)` so other listeners' tests (such as `crate::enroll`'s) can build one
    /// without a full `serve` startup.
    #[must_use]
    pub(crate) fn new(max: usize) -> Self {
        Self {
            active: Arc::new(AtomicUsize::new(0)),
            max,
            reserve: max / RESERVE_DIVISOR,
            per_certificate: (max / PER_CERTIFICATE_DIVISOR)
                .max(MIN_PER_CERTIFICATE)
                .min(max),
            holders: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// The cap the limiter was built with.
    #[cfg(test)]
    pub(super) const fn max(&self) -> usize {
        self.max
    }

    /// The slots kept back for monitor and administrator sessions.
    #[must_use]
    pub const fn reserve(&self) -> usize {
        self.reserve
    }

    /// The most connections one certificate may hold.
    #[must_use]
    pub const fn per_certificate(&self) -> usize {
        self.per_certificate
    }

    /// Reserves a slot for an authenticated connection of the certificate `fingerprint`.
    ///
    /// The certificate may hold at most [`Self::per_certificate`] connections, and an
    /// [`SlotClass::Ordinary`] connection never takes the [`Self::reserve`] slots that
    /// monitors and administrators keep. A refused attempt changes no count.
    ///
    /// # Errors
    ///
    /// [`SlotRefusal::CertificateCap`] when the certificate is at its own cap, else
    /// [`SlotRefusal::AtCapacity`] when the cap for `class` is reached.
    pub fn try_acquire_for(
        &self,
        fingerprint: &Fingerprint,
        class: SlotClass,
    ) -> Result<ConnectionSlot, SlotRefusal> {
        let mut holders = crate::blocks::lock::lock(&self.holders);
        let held = holders.get(fingerprint).copied().unwrap_or(0);
        if held >= self.per_certificate {
            return Err(SlotRefusal::CertificateCap {
                held,
                cap: self.per_certificate,
            });
        }
        let cap = match class {
            SlotClass::Ordinary => self.max - self.reserve,
            SlotClass::Privileged => self.max,
            #[cfg(feature = "worker")]
            SlotClass::Worker => self.max,
        };
        self.active
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |active| {
                (active < cap).then_some(active + 1)
            })
            .map_err(SlotRefusal::AtCapacity)?;
        *holders.entry(*fingerprint).or_insert(0) += 1;
        drop(holders);
        Ok(ConnectionSlot {
            active: Arc::clone(&self.active),
            holder: Some((Arc::clone(&self.holders), *fingerprint)),
        })
    }

    /// Attempts to reserve one connection slot for a just-accepted socket.
    ///
    /// `Ok` hands back a [`ConnectionSlot`] that releases the slot when dropped --
    /// including when the connection thread's `catch_unwind`-wrapped handler panics:
    /// `Drop::drop` still runs while a panic unwinds (just not through an `abort`), and
    /// nothing in the connection-handling path aborts. `Err` carries the active count seen
    /// when the attempt was refused, which [`super::connection::refuse_for_capacity`] reports
    /// (never more than the cap). A refused attempt does not change the count at all.
    ///
    /// # Errors
    ///
    /// `Err(active)` when this cap is already reached, carrying the active count
    /// observed at the moment of refusal -- not a "hard" error, just this call's own
    /// verdict for the caller to act on (typically [`super::connection::refuse_for_capacity`]).
    pub fn try_acquire(&self) -> Result<ConnectionSlot, usize> {
        // Only counts up while below the cap: a refused attempt never raises the counter, so it
        // cannot make a concurrent attempt see a count past the cap and be refused while a slot
        // is free.
        self.active
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |active| {
                (active < self.max).then_some(active + 1)
            })
            .map(|_| ConnectionSlot {
                active: Arc::clone(&self.active),
                holder: None,
            })
    }
}

/// How many bare, not-yet-authenticated connections the accept loop may have in flight, as a
/// multiple of `--max-connections`.
///
/// [`super::start`] builds a second, separate [`ConnectionLimiter`] with this larger cap.
///
/// The real slot is reserved only after `accept_tls` succeeds, not in the accept loop before
/// it: reserving earlier would let bare TCP connects that never send a `ClientHello` hold every
/// slot for up to [`super::HANDSHAKE_TIMEOUT`], locking out authenticated viewers. Such a peer
/// can still pin a thread until that timeout, so the wider cap bounds those threads. Four times
/// the real cap leaves room for a burst of viewers reconnecting at once.
pub const PRE_AUTH_HANDSHAKE_MULTIPLIER: usize = 4;

/// RAII handle for one reserved [`ConnectionLimiter`] slot.
///
/// Moved into the connection thread with everything else that connection needs, and held
/// for the connection handler's lifetime. [`Drop::drop`] releases the slot however that call
/// returns: normally, via `?`, or via a caught panic.
#[derive(Debug)]
pub struct ConnectionSlot {
    active: Arc<AtomicUsize>,
    /// The certificate this slot is counted under (slots from `try_acquire_for`).
    holder: Option<SlotHolder>,
}

/// The per-certificate holder table and the certificate a slot is counted under.
type SlotHolder = (Arc<Mutex<HashMap<Fingerprint, usize>>>, Fingerprint);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        if let Some((holders, fingerprint)) = self.holder.take() {
            let mut holders = crate::blocks::lock::lock(&holders);
            if let Some(held) = holders.get_mut(&fingerprint) {
                *held -= 1;
                if *held == 0 {
                    holders.remove(&fingerprint);
                }
            }
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Unit tests for [`ConnectionLimiter`]/[`ConnectionSlot`] and
/// [`super::connection::refuse_for_capacity`]. Not gated on `feature = "worker"`, since the
/// connection cap applies to a library-only build too. No real sockets or threads:
/// [`ConnectionLimiter`] is tested as counter logic and `refuse_for_capacity` against an
/// in-memory buffer. The real-socket, real-TLS tests are in `serve::tests` and
/// `serve::tests::mtls`, both `worker`-only.
#[cfg(test)]
mod limiter_tests {
    use super::{ConnectionLimiter, Fingerprint, SlotClass, SlotRefusal};
    use crate::serve::connection;
    use std::sync::atomic::Ordering;

    /// A fixed fingerprint of 32 bytes of `byte`.
    const fn fp(byte: u8) -> Fingerprint {
        [byte; 32]
    }

    #[test]
    fn acquires_up_to_max_and_refuses_the_next() {
        let limiter = ConnectionLimiter::new(2);
        let a = limiter
            .try_acquire()
            .expect("1st connection is under the cap");
        let b = limiter
            .try_acquire()
            .expect("2nd connection is exactly at the cap");
        let refused = limiter
            .try_acquire()
            .expect_err("3rd connection is over the cap");
        assert_eq!(
            refused, 2,
            "the refusal should report the active count that caused it"
        );

        drop(a);
        let c = limiter
            .try_acquire()
            .expect("a slot freed by drop can be reacquired");
        drop(b);
        drop(c);
        assert_eq!(limiter.active.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_refused_attempt_never_permanently_eats_into_the_cap() {
        let limiter = ConnectionLimiter::new(1);
        let _held = limiter.try_acquire().unwrap();
        for _ in 0..5 {
            limiter.try_acquire().unwrap_err();
        }
        // Each refusal above released the slot it provisionally reserved to observe the
        // count -- the active count must still read exactly 1 (`_held`), not 6.
        assert_eq!(limiter.active.load(Ordering::SeqCst), 1);
    }

    /// Refused attempts racing each other never see, or report, a count past the cap.
    /// A refusal that raised the counter first would let a concurrent refusal report
    /// `max + 1` or more (and refuse an attempt that a free slot was waiting for).
    #[test]
    fn concurrent_refusals_never_report_a_count_past_the_cap() {
        let limiter = ConnectionLimiter::new(1);
        let held = limiter.try_acquire().expect("the one slot");
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..20_000 {
                        let seen = limiter
                            .try_acquire()
                            .expect_err("the only slot is held for the whole test");
                        assert_eq!(seen, 1, "a refusal reports the cap, never more");
                    }
                });
            }
        });
        assert_eq!(limiter.active.load(Ordering::SeqCst), 1);
        drop(held);
        assert_eq!(limiter.active.load(Ordering::SeqCst), 0);
    }

    /// A slot freed by its holder is available to the next attempt, also right after
    /// a burst of refusals.
    #[test]
    fn a_slot_freed_after_a_burst_of_refusals_is_granted() {
        let limiter = ConnectionLimiter::new(1);
        let held = limiter.try_acquire().expect("the one slot");
        for _ in 0..100 {
            limiter.try_acquire().expect_err("at the cap");
        }
        drop(held);
        limiter.try_acquire().expect("the freed slot is granted");
    }

    #[test]
    fn the_slot_releases_its_count_even_when_the_holder_panics() {
        let limiter = ConnectionLimiter::new(1);
        let slot = limiter.try_acquire().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _slot = slot; // moved in; dropped while unwinding out of this closure
            panic!("simulated connection-thread panic while holding a ConnectionSlot");
        }));
        assert!(result.is_err());
        // `Drop::drop` runs while a panic unwinds (this is what `serve::start`'s real
        // connection threads rely on -- see `ConnectionLimiter::try_acquire`'s doc
        // comment) -- the slot must be released exactly as if the closure had returned
        // normally instead of panicking.
        assert_eq!(limiter.active.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn refuse_for_capacity_writes_a_decodable_error_naming_the_capacity_code() {
        let mut buf: Vec<u8> = Vec::new();
        connection::refuse_for_capacity(
            &mut buf,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            None,
            64,
            64,
        );

        let mut cursor = std::io::Cursor::new(buf);
        let err: pleochroma_net::messages::ErrorMsg =
            pleochroma_net::messages::read_message(&mut cursor).unwrap();
        assert_eq!(err.code, connection::CONNECTION_LIMIT_REACHED_CODE);
        assert!(err.message.contains("64"), "{}", err.message);

        // The shape `pleochroma_net::client::handshake` falls back to: an `ErrorMsg` with
        // no `Welcome` before it (see `refuse_for_capacity`).
    }

    /// One certificate holds at most its own cap; the others are unaffected, and a
    /// released connection frees its place (and the book entry at zero).
    #[test]
    fn one_certificate_cannot_take_more_than_its_share() {
        let limiter = ConnectionLimiter::new(32);
        assert_eq!(limiter.per_certificate(), 8);
        let mut first: Vec<_> = (0..8)
            .map(|_| {
                limiter
                    .try_acquire_for(&fp(0xaa), SlotClass::Ordinary)
                    .unwrap()
            })
            .collect();
        assert_eq!(
            limiter
                .try_acquire_for(&fp(0xaa), SlotClass::Ordinary)
                .unwrap_err(),
            SlotRefusal::CertificateCap { held: 8, cap: 8 }
        );
        assert_eq!(
            limiter.active.load(Ordering::SeqCst),
            8,
            "a refusal counts nothing"
        );
        let other = limiter
            .try_acquire_for(&fp(0xbb), SlotClass::Privileged)
            .unwrap();
        drop(first.pop());
        let again = limiter
            .try_acquire_for(&fp(0xaa), SlotClass::Ordinary)
            .unwrap();
        drop((first, again, other));
        assert_eq!(limiter.active.load(Ordering::SeqCst), 0);
        assert!(
            limiter.holders.lock().unwrap().is_empty(),
            "no entry stays at zero"
        );
    }

    /// Ordinary connections stop short of the reserve; a monitor or administrator may
    /// still take it, up to the real cap.
    #[test]
    fn ordinary_connections_leave_the_reserve_to_monitors_and_administrators() {
        let limiter = ConnectionLimiter::new(16);
        assert_eq!(limiter.reserve(), 2);
        let mut held = Vec::new();
        for n in 0..14 {
            held.push(
                limiter
                    .try_acquire_for(&fp(n), SlotClass::Ordinary)
                    .unwrap(),
            );
        }
        assert_eq!(
            limiter
                .try_acquire_for(&fp(14), SlotClass::Ordinary)
                .unwrap_err(),
            SlotRefusal::AtCapacity(14)
        );
        held.push(
            limiter
                .try_acquire_for(&fp(0xa1), SlotClass::Privileged)
                .unwrap(),
        );
        held.push(
            limiter
                .try_acquire_for(&fp(0xa2), SlotClass::Privileged)
                .unwrap(),
        );
        assert_eq!(
            limiter
                .try_acquire_for(&fp(0xa3), SlotClass::Privileged)
                .unwrap_err(),
            SlotRefusal::AtCapacity(16)
        );
        assert_eq!(limiter.active.load(Ordering::SeqCst), 16);
        drop(held);
    }

    /// Small caps keep no reserve and let one certificate use the whole cap of 1, so a
    /// cap that small still serves a connection.
    #[test]
    fn a_small_cap_keeps_no_reserve_and_never_caps_a_certificate_below_one() {
        let one = ConnectionLimiter::new(1);
        assert_eq!((one.reserve(), one.per_certificate()), (0, 1));
        let held = one.try_acquire_for(&fp(0xaa), SlotClass::Ordinary).unwrap();
        assert_eq!(
            one.try_acquire_for(&fp(0xbb), SlotClass::Ordinary)
                .unwrap_err(),
            SlotRefusal::AtCapacity(1)
        );
        drop(held);
        let two = ConnectionLimiter::new(2);
        assert_eq!((two.reserve(), two.per_certificate()), (0, 2));
        assert_eq!(ConnectionLimiter::new(8).reserve(), 1);
        let default = ConnectionLimiter::new(64);
        assert_eq!((default.reserve(), default.per_certificate()), (8, 16));
    }

    /// The per-certificate floor is the counted peak of one Cut (7) plus one reconnect
    /// overlap, whatever a small `--max-connections` says; above it a quarter of the cap rules.
    #[test]
    fn the_per_certificate_cap_never_falls_below_a_cuts_peak_plus_one() {
        assert_eq!(super::MIN_PER_CERTIFICATE, 7 + 1);
        for (max, expected) in [
            (1, 1),
            (4, 4),
            (8, 8),
            (16, 8),
            (32, 8),
            (64, 16),
            (200, 50),
        ] {
            assert_eq!(
                ConnectionLimiter::new(max).per_certificate(),
                expected,
                "max {max}"
            );
        }
    }

    /// The refusal of a certificate at its cap is a decodable capacity error that names
    /// the certificate cap, not the whole server's.
    #[test]
    fn the_certificate_cap_refusal_is_a_capacity_error_naming_the_certificate() {
        let mut buf: Vec<u8> = Vec::new();
        crate::serve::handshake::refuse_for_certificate_cap(
            &mut buf,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            None,
            2,
            2,
        );
        let err: pleochroma_net::messages::ErrorMsg =
            pleochroma_net::messages::read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(err.code, connection::CONNECTION_LIMIT_REACHED_CODE);
        assert!(err.message.contains("certificate"), "{}", err.message);
    }
}
