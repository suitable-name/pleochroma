//! The viewer's own share of a `FinalImageRequest`, held in a [`ContributionSlot`].
//!
//! The slot is the rendezvous between the connection thread (which reads the `CONTRIBUTION`
//! off the wire, see [`ContributionSlot::receive`]) and the job's producer thread (which
//! waits for it once its own lanes finish, see [`ContributionSlot::await_until`]).
//!
//! # Why a rendezvous, not a channel
//!
//! Both directions need more than "hand over a value": the producer thread must be able
//! to give up after a bounded wait (reclaiming the range itself) while still never
//! reclaiming mid-upload, and the connection thread must know whether a contribution
//! that finishes arriving late is still wanted at all. A `Mutex<SlotState>` plus
//! `Condvar` gives both sides that visibility into the other's progress; a plain
//! one-shot channel would not.

use super::TimeoutCache;
use crate::{
    blocks::{
        clock::{Clock, SystemClock},
        deadline_stream::{DeadlineStream, SocketTimeouts},
    },
    stream_emit::TimeoutRead,
};
use glam::Vec3;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::{
    ContributionError, ContributionHeader, ExpectedContribution, NetError,
};
use std::{
    io::Read,
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

/// The default wait for a reserved viewer contribution once the server's own lanes finish,
/// unless a request overrides it (see `JobConfig::contribution_wait`).
pub const DEFAULT_CONTRIBUTION_WAIT: Duration = Duration::from_secs(30);

/// Per-read timeout while a `CONTRIBUTION` payload streams in -- mirrors
/// `crate::assets::fetch`'s own asset-payload read timeout.
pub const CONTRIBUTION_PAYLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The total time a `CONTRIBUTION` payload of `payload_len` bytes (on the wire, as declared in
/// its header) may take to arrive: [`pleochroma_net::framing::PAYLOAD_TIME_BASE`] plus the time
/// at [`pleochroma_net::framing::PAYLOAD_MIN_RATE`] (bytes per second, 2 Mbit/s). The per-read timeout restarts with every read, so a peer that
/// sends one byte per interval would otherwise hold the job (its memory reservation and its
/// merger) for ever; past this budget the connection is dropped and the producer reclaims the
/// range.
#[must_use]
pub fn contribution_upload_budget(payload_len: u32) -> Duration {
    pleochroma_net::framing::payload_time_budget(payload_len)
}

/// The socket of one `CONTRIBUTION` upload as a [`DeadlineStream`] wants it: a read timeout to set
/// (through the request's [`TimeoutCache`], and never above [`CONTRIBUTION_PAYLOAD_READ_TIMEOUT`],
/// so a silent peer is dropped after that long even when the total budget is larger) and no
/// write timeout, since nothing is written while the payload arrives.
struct UploadSocket<'a, S> {
    stream: &'a mut S,
    timeouts: &'a mut TimeoutCache,
}

impl<S: Read> Read for UploadSocket<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(buf)
    }
}

impl<S: TimeoutRead> SocketTimeouts for UploadSocket<'_, S> {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.timeouts.apply(
            &mut *self.stream,
            timeout.map(|left| left.min(CONTRIBUTION_PAYLOAD_READ_TIMEOUT)),
        )
    }

    fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// What [`ContributionSlot::await_until`] returned.
pub enum Awaited {
    /// The contribution arrived, was valid, and is ready to fold in.
    Arrived(Vec<Vec3>),
    /// No usable contribution: the wait elapsed, or what arrived was invalid. `reason`
    /// is logged by the caller and never sent to the viewer.
    Reclaim {
        /// Human-readable reason, for a `tracing::info!` at the call site.
        reason: String,
    },
    /// The request was cancelled while waiting.
    Cancelled,
}

/// The slot's internal state, guarded by [`ContributionSlot::state`].
enum SlotState {
    /// Nothing has arrived yet.
    Waiting,
    /// The connection thread is mid-read of the payload frame -- never reclaimed while
    /// in this state (see [`ContributionSlot::await_until`]).
    Receiving,
    /// A valid contribution, ready to be taken exactly once.
    Arrived(Vec<Vec3>),
    /// What arrived did not decode, or didn't match the expected request/range/size.
    Invalid(String),
    /// [`ContributionSlot::await_until`] gave up (timeout, or an invalid arrival) and
    /// the server is tracing this range itself; a contribution that arrives after this
    /// is dropped (see [`ContributionSlot::receive`]).
    Reclaimed,
    /// [`ContributionSlot::await_until`] already returned [`Awaited::Arrived`]; the
    /// slot is spent.
    Taken,
}

/// The rendezvous for one `FinalImageRequest`'s reserved viewer range -- see the module
/// doc comment.
pub struct ContributionSlot {
    reserved: SampleRange,
    width: u32,
    height: u32,
    state: Mutex<SlotState>,
    changed: Condvar,
}

impl std::fmt::Debug for ContributionSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContributionSlot")
            .field("reserved", &self.reserved)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl ContributionSlot {
    /// A fresh slot for `reserved` (the viewer's tail of a `width x height` picture),
    /// nothing arrived yet.
    #[must_use]
    pub const fn new(reserved: SampleRange, width: u32, height: u32) -> Self {
        Self {
            reserved,
            width,
            height,
            state: Mutex::new(SlotState::Waiting),
            changed: Condvar::new(),
        }
    }

    /// The reserved range this slot answers for.
    #[must_use]
    pub const fn reserved(&self) -> SampleRange {
        self.reserved
    }

    /// The connection thread's side: `header` has already been read off the wire (its
    /// `ClientMessage::Contribution` envelope), so this reads and validates the
    /// payload frame that follows, bounded exactly like `messages::contribution`
    /// documents.
    ///
    /// Marks the slot `Receiving` before reading (so [`Self::await_until`] never
    /// reclaims mid-upload), then `Arrived`/`Invalid` once the read finishes -- unless
    /// the slot was already `Reclaimed`/`Taken` by then, in which case the bytes are
    /// simply dropped with an info log (the producer thread has moved on).
    ///
    /// # Errors
    ///
    /// [`NetError`] only for [`ContributionError::TooLarge`]/[`ContributionError::Framing`]
    /// (the connection is out of sync and must be dropped); every other outcome
    /// (including an invalid contribution) is `Ok(())`.
    ///
    /// The whole upload is bounded by [`contribution_upload_budget`]: a peer that trickles
    /// bytes past it gets a `TimedOut` error (the connection is dropped) and the slot turns
    /// `Invalid`, so the producer reclaims the range instead of waiting on it.
    pub(crate) fn receive<S: Read + TimeoutRead>(
        &self,
        stream: &mut S,
        header: &ContributionHeader,
        request_id: u32,
        timeouts: &mut TimeoutCache,
    ) -> Result<(), NetError> {
        self.receive_with_clock(stream, header, request_id, timeouts, &SystemClock)
    }

    /// [`Self::receive`] with the clock the upload budget is read from.
    pub(crate) fn receive_with_clock<S: Read + TimeoutRead, C: Clock>(
        &self,
        stream: &mut S,
        header: &ContributionHeader,
        request_id: u32,
        timeouts: &mut TimeoutCache,
        clock: &C,
    ) -> Result<(), NetError> {
        // A slot that has already answered (Reclaimed/Taken, or an earlier upload's
        // Arrived/Invalid) stays exactly there -- overwriting it with `Receiving` would erase
        // the very fact `finish_receive` needs to recognise this arrival as late or repeated.
        self.set_unless_spent(SlotState::Receiving);
        // One deadline for the whole upload: every read is bounded by the time left of it.
        let mut upload = DeadlineStream::with_clock(
            UploadSocket { stream, timeouts },
            clock.now() + contribution_upload_budget(header.payload_len),
            clock,
        )
        .labelled("CONTRIBUTION upload");

        let expect = ExpectedContribution {
            request_id,
            first_sample: self.reserved.first_sample(),
            samples: self.reserved.samples(),
            width: self.width,
            height: self.height,
        };
        let mut decoder = pleochroma_net::radiance::PayloadDecoder::new();
        let outcome = pleochroma_net::messages::read_contribution_payload(
            &mut upload,
            header,
            expect,
            &mut decoder,
        );
        self.finish_receive(request_id, outcome)
    }

    /// Sets `state` and wakes [`Self::await_until`], unless the slot has already answered: the
    /// producer moved past it (`Reclaimed`/`Taken`), or an earlier upload ended it (`Arrived`
    /// holds the viewer's one sum, `Invalid` the reason to reclaim). The check and the change are
    /// one lock hold, so the producer cannot reclaim between them and have its decision
    /// overwritten, and a second `CONTRIBUTION` never replaces the first. Returns whether the
    /// state was set.
    fn set_unless_spent(&self, state: SlotState) -> bool {
        let mut guard = crate::blocks::lock::lock(&self.state);
        if matches!(
            *guard,
            SlotState::Reclaimed | SlotState::Taken | SlotState::Arrived(_) | SlotState::Invalid(_)
        ) {
            return false;
        }
        *guard = state;
        drop(guard);
        self.changed.notify_all();
        true
    }

    /// The second half of [`Self::receive`]: turns the decode outcome into the slot's
    /// next state (or a hard [`NetError`]), split out so `receive` stays short.
    fn finish_receive(
        &self,
        request_id: u32,
        outcome: Result<Vec<Vec3>, ContributionError>,
    ) -> Result<(), NetError> {
        match outcome {
            Ok(sum) => {
                if !self.set_unless_spent(SlotState::Arrived(sum)) {
                    tracing::info!(
                        request_id,
                        "a CONTRIBUTION arrived after its slot was already answered (reclaimed, \
                         taken, or filled by an earlier upload); dropping it"
                    );
                }
                Ok(())
            }
            Err(ContributionError::TooLarge {
                payload_len,
                raw_len,
            }) => Err(NetError::Framing(
                pleochroma_net::framing::FramingError::FrameTooLarge {
                    len: u64::from(payload_len),
                    max: raw_len,
                },
            )),
            Err(ContributionError::Framing(e)) => {
                // The payload did not arrive (a read failed or ran past the upload budget):
                // the connection is dropped, and the producer must not keep waiting on a
                // slot nobody is filling.
                self.set_unless_spent(SlotState::Invalid(format!("the upload failed: {e}")));
                Err(NetError::Framing(e))
            }
            Err(e @ (ContributionError::Mismatch(_) | ContributionError::Radiance(_))) => {
                let reason = e.to_string();
                if !self.set_unless_spent(SlotState::Invalid(reason.clone())) {
                    tracing::info!(
                        request_id,
                        "an invalid CONTRIBUTION arrived after its slot was already answered \
                         (reclaimed, taken, or filled by an earlier upload); dropping it: {reason}"
                    );
                }
                Ok(())
            }
            // A failure this build does not know: the stream may be out of step, so the
            // producer stops waiting and the connection ends with the error's own words.
            Err(e) => {
                let reason = e.to_string();
                self.set_unless_spent(SlotState::Invalid(format!("the upload failed: {reason}")));
                Err(NetError::Framing(
                    pleochroma_net::framing::FramingError::Io(std::io::Error::other(reason)),
                ))
            }
        }
    }

    /// The producer thread's side: waits for the contribution to arrive.
    ///
    /// Waits up to `wait`, extended while a receive is in flight, in 50 ms slices. It also
    /// returns early when `cancelled` reports the request has ended.
    ///
    /// Returns [`Awaited::Arrived`] immediately once the slot holds one (marking it
    /// `Taken`); [`Awaited::Reclaim`] immediately once it holds an invalid one (marking
    /// it `Reclaimed`, no wait), or once `wait` elapses with nothing usable (also
    /// `Reclaimed`); [`Awaited::Cancelled`] as soon as `cancelled()` says so.
    pub fn await_until(&self, wait: Duration, cancelled: impl Fn() -> bool) -> Awaited {
        let mut deadline = Instant::now() + wait;
        let mut guard = crate::blocks::lock::lock(&self.state);
        loop {
            match &*guard {
                SlotState::Arrived(_) => {
                    let SlotState::Arrived(sum) = std::mem::replace(&mut *guard, SlotState::Taken)
                    else {
                        unreachable!("just matched SlotState::Arrived");
                    };
                    return Awaited::Arrived(sum);
                }
                SlotState::Invalid(reason) => {
                    let reason = reason.clone();
                    *guard = SlotState::Reclaimed;
                    return Awaited::Reclaim { reason };
                }
                // An upload is in flight: never reclaim mid-read -- keep pushing the
                // deadline out for as long as it continues.
                SlotState::Receiving => deadline = Instant::now() + wait,
                SlotState::Waiting | SlotState::Reclaimed | SlotState::Taken => {}
            }
            if cancelled() {
                return Awaited::Cancelled;
            }
            if Instant::now() >= deadline {
                *guard = SlotState::Reclaimed;
                return Awaited::Reclaim {
                    reason: format!("no contribution within {wait:?}"),
                };
            }
            guard =
                crate::blocks::lock::wait_timeout(&self.changed, guard, Duration::from_millis(50))
                    .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::{messages::PayloadEncoding, radiance::PayloadEncoder};
    use std::{
        cell::Cell,
        io::Cursor,
        sync::{Arc, mpsc},
    };

    /// A `Read + TimeoutRead` double over an in-memory buffer -- timeouts are a no-op,
    /// exactly enough for these single-threaded/scoped-thread tests.
    struct MockStream(Cursor<Vec<u8>>);

    impl Read for MockStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl TimeoutRead for MockStream {
        fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn contribution_wire(
        request_id: u32,
        range: SampleRange,
        width: u32,
        height: u32,
        value: f32,
    ) -> Vec<u8> {
        let sum = vec![Vec3::splat(value); (width * height) as usize];
        let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
        let mut buf = Vec::new();
        pleochroma_net::messages::write_contribution_message(
            &mut buf,
            request_id,
            (range.first_sample(), range.samples()),
            width,
            height,
            &sum,
            &mut encoder,
        )
        .unwrap();
        buf
    }

    fn header_and_stream(wire: Vec<u8>) -> (ContributionHeader, MockStream) {
        let mut cursor = Cursor::new(wire);
        let msg: pleochroma_net::messages::ClientMessage =
            pleochroma_net::messages::read_message(&mut cursor).unwrap();
        let pleochroma_net::messages::ClientMessage::Contribution(header) = msg else {
            panic!("expected ClientMessage::Contribution");
        };
        (header, MockStream(cursor))
    }

    /// An arrival already sitting in the slot is returned immediately, without waiting.
    #[test]
    fn an_arrival_before_the_wait_is_returned_immediately() {
        let range = SampleRange::new(10, 4).unwrap();
        let slot = ContributionSlot::new(range, 2, 2);
        let wire = contribution_wire(7, range, 2, 2, 3.0);
        let (header, mut stream) = header_and_stream(wire);
        slot.receive(&mut stream, &header, 7, &mut TimeoutCache::new())
            .unwrap();

        // `cancelled` is only consulted when the wait goes round again, so an immediate return
        // never calls it.
        let Awaited::Arrived(sum) = slot.await_until(Duration::from_secs(30), || {
            panic!("an arrival already in the slot must not wait")
        }) else {
            panic!("expected Arrived");
        };
        assert_eq!(sum, vec![Vec3::splat(3.0); 4]);
    }

    /// Nothing ever arrives: the wait elapses and the slot reclaims. A contribution
    /// that shows up afterward is silently dropped (proven by `receive` still
    /// returning `Ok(())` and not panicking on an already-Reclaimed slot).
    #[test]
    fn a_timeout_reclaims_and_a_late_arrival_is_dropped() {
        let range = SampleRange::new(0, 2).unwrap();
        let slot = ContributionSlot::new(range, 1, 1);
        // A wait of nothing has elapsed at the first look.
        let outcome = slot.await_until(Duration::ZERO, || false);
        assert!(matches!(outcome, Awaited::Reclaim { .. }));

        let wire = contribution_wire(1, range, 1, 1, 9.0);
        let (header, mut stream) = header_and_stream(wire);
        slot.receive(&mut stream, &header, 1, &mut TimeoutCache::new())
            .unwrap();
        // Still reclaimed -- the late arrival must not resurrect it.
        assert!(matches!(*slot.state.lock().unwrap(), SlotState::Reclaimed));
    }

    /// A contribution with the wrong range reclaims immediately, no wait needed.
    #[test]
    fn an_invalid_contribution_reclaims_without_waiting() {
        let range = SampleRange::new(0, 2).unwrap();
        let slot = ContributionSlot::new(range, 1, 1);
        // Built for a different range than the slot expects.
        let wire = contribution_wire(1, SampleRange::new(5, 2).unwrap(), 1, 1, 1.0);
        let (header, mut stream) = header_and_stream(wire);
        slot.receive(&mut stream, &header, 1, &mut TimeoutCache::new())
            .unwrap();

        let outcome = slot.await_until(Duration::from_secs(30), || {
            panic!("an invalid arrival reclaims without waiting")
        });
        assert!(matches!(outcome, Awaited::Reclaim { .. }));
    }

    /// Once the producer has reclaimed (or taken) the slot, a late arrival neither
    /// changes the state nor reports that it did; the check and the change are one step.
    #[test]
    fn a_spent_slot_is_never_overwritten() {
        let range = SampleRange::new(0, 2).unwrap();
        for spent in [SlotState::Reclaimed, SlotState::Taken] {
            let slot = ContributionSlot::new(range, 1, 1);
            *slot.state.lock().unwrap() = spent;
            assert!(!slot.set_unless_spent(SlotState::Receiving));
            assert!(!slot.set_unless_spent(SlotState::Arrived(vec![Vec3::ONE])));
            assert!(!slot.set_unless_spent(SlotState::Invalid("late".to_owned())));
            assert!(matches!(
                *slot.state.lock().unwrap(),
                SlotState::Reclaimed | SlotState::Taken
            ));
        }
        let live = ContributionSlot::new(range, 1, 1);
        assert!(live.set_unless_spent(SlotState::Receiving));
        assert!(matches!(*live.state.lock().unwrap(), SlotState::Receiving));
    }

    /// A slot an upload already answered (`Arrived` or `Invalid`) is spent too: a
    /// second upload neither replaces the sum nor turns the verdict, whatever it carries.
    #[test]
    fn an_answered_slot_is_not_overwritten_by_a_second_upload() {
        let range = SampleRange::new(0, 2).unwrap();
        let first = Vec3::splat(1.0);
        let slot = ContributionSlot::new(range, 1, 1);
        *slot.state.lock().unwrap() = SlotState::Arrived(vec![first]);
        assert!(!slot.set_unless_spent(SlotState::Receiving));
        assert!(!slot.set_unless_spent(SlotState::Arrived(vec![Vec3::splat(2.0)])));
        assert!(!slot.set_unless_spent(SlotState::Invalid("second".to_owned())));
        let Awaited::Arrived(sum) = slot.await_until(Duration::from_secs(30), || false) else {
            panic!("expected the first sum");
        };
        assert_eq!(sum, vec![first]);

        let invalid = ContributionSlot::new(range, 1, 1);
        *invalid.state.lock().unwrap() = SlotState::Invalid("first".to_owned());
        assert!(!invalid.set_unless_spent(SlotState::Arrived(vec![Vec3::ONE])));
        let Awaited::Reclaim { reason } = invalid.await_until(Duration::from_secs(30), || false)
        else {
            panic!("expected the first verdict");
        };
        assert_eq!(reason, "first");
    }

    /// Two `CONTRIBUTION`s for one slot, the second carrying a
    /// different value; the producer takes the first.
    #[test]
    fn a_second_contribution_never_replaces_the_first_arrival() {
        let range = SampleRange::new(10, 4).unwrap();
        let slot = ContributionSlot::new(range, 2, 2);
        for value in [3.0, 7.0] {
            let (header, mut stream) = header_and_stream(contribution_wire(7, range, 2, 2, value));
            slot.receive(&mut stream, &header, 7, &mut TimeoutCache::new())
                .unwrap();
        }
        let Awaited::Arrived(sum) = slot.await_until(Duration::from_secs(30), || false) else {
            panic!("expected Arrived");
        };
        assert_eq!(sum, vec![Vec3::splat(3.0); 4]);
    }

    /// While a receive is genuinely in flight, the wait must not expire out from under
    /// it -- proven with a short configured wait that a slower (but still eventually
    /// successful) receive still lands as `Arrived`.
    ///
    /// The waiter reports every pass of its wait loop through `cancelled()`, so the slot
    /// is only completed after the waiter has provably looped well past its 60 ms wait
    /// (one pass per 50 ms slice; without the extension it returns after about three),
    /// however late the thread was scheduled.
    #[test]
    fn a_receiving_upload_extends_the_deadline() {
        /// Wait passes that must be seen: at 50 ms per pass, far beyond the 60 ms wait.
        const PASSES: usize = 6;
        let range = SampleRange::new(0, 2).unwrap();
        let slot = Arc::new(ContributionSlot::new(range, 1, 1));
        // Mark `Receiving` up front, exactly like `receive` does before it blocks on
        // I/O, and hold it there past the short wait below.
        slot.set_unless_spent(SlotState::Receiving);

        let (pass_tx, pass_rx) = mpsc::channel();
        let waiter = {
            let slot = Arc::clone(&slot);
            crate::blocks::thread_start::spawn_named("test-contribution-waiter", move || {
                slot.await_until(Duration::from_millis(60), || {
                    let _ = pass_tx.send(());
                    false
                })
            })
            .expect("the waiter thread starts")
        };
        for pass in 1..=PASSES {
            pass_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|_| {
                    panic!(
                        "the waiter stopped after {} of {PASSES} wait passes: its 60 ms wait \
                         expired while an upload was still being received",
                        pass - 1
                    )
                });
        }
        slot.set_unless_spent(SlotState::Arrived(vec![Vec3::ONE]));
        let outcome = waiter.join().unwrap();
        assert!(matches!(outcome, Awaited::Arrived(_)));
    }

    /// A hand-driven clock: the upload tests move time without any waiting.
    struct ManualClock(Cell<Instant>);

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            self.0.get()
        }
    }

    /// A peer that sends one byte per read and lets `step` of clock time pass with each.
    struct Trickle<'a> {
        wire: Cursor<Vec<u8>>,
        clock: &'a ManualClock,
        step: Duration,
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.clock.0.set(self.clock.0.get() + self.step);
            let one = buf.len().min(1);
            self.wire.read(&mut buf[..one])
        }
    }

    impl TimeoutRead for Trickle<'_> {
        fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The trickle fixture: a 1x1 contribution whose payload header was already read.
    fn trickle_of(
        clock: &ManualClock,
        step: Duration,
    ) -> (ContributionSlot, ContributionHeader, Trickle<'_>) {
        let range = SampleRange::new(0, 2).unwrap();
        let slot = ContributionSlot::new(range, 1, 1);
        let (header, stream) = header_and_stream(contribution_wire(1, range, 1, 1, 5.0));
        let trickle = Trickle {
            wire: stream.0,
            clock,
            step,
        };
        (slot, header, trickle)
    }

    /// A peer that sends one byte per read, each well inside the per-read timeout, ends
    /// at the total budget of the upload: the read fails with `TimedOut` and the slot turns
    /// `Invalid`, so the producer reclaims the range instead of waiting on it.
    #[test]
    fn a_trickled_upload_ends_at_its_total_time_budget() {
        let clock = ManualClock(Cell::new(Instant::now()));
        // 10 s a byte against a budget of 31 s: the fifth read is past it.
        let (slot, header, mut stream) = trickle_of(&clock, Duration::from_secs(10));
        assert_eq!(
            contribution_upload_budget(header.payload_len),
            Duration::from_secs(31)
        );

        let error = slot
            .receive_with_clock(&mut stream, &header, 1, &mut TimeoutCache::new(), &clock)
            .expect_err("the upload must not complete");
        let NetError::Framing(pleochroma_net::framing::FramingError::Io(io)) = error else {
            panic!("expected a framing I/O error, got {error:?}");
        };
        assert_eq!(io.kind(), std::io::ErrorKind::TimedOut);
        assert!(matches!(*slot.state.lock().unwrap(), SlotState::Invalid(_)));
        assert!(matches!(
            slot.await_until(Duration::from_secs(30), || false),
            Awaited::Reclaim { .. }
        ));
    }

    /// Records the read timeouts set on it.
    struct Recording(Vec<Option<Duration>>);

    impl Read for Recording {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    impl TimeoutRead for Recording {
        fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
            self.0.push(duration);
            Ok(())
        }
    }

    /// However much of the budget is left, one read of the upload never waits longer than the
    /// per-read cap; a shorter time left is applied as it is.
    #[test]
    fn the_read_timeout_of_an_upload_is_capped_per_read() {
        let mut stream = Recording(Vec::new());
        let mut timeouts = TimeoutCache::new();
        let mut socket = UploadSocket {
            stream: &mut stream,
            timeouts: &mut timeouts,
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(3600)))
            .unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(
            stream.0,
            vec![
                Some(CONTRIBUTION_PAYLOAD_READ_TIMEOUT),
                Some(Duration::from_secs(2))
            ]
        );
    }

    /// The same trickle that stays inside its budget arrives intact.
    #[test]
    fn a_slow_upload_inside_its_budget_arrives() {
        let clock = ManualClock(Cell::new(Instant::now()));
        let (slot, header, mut stream) = trickle_of(&clock, Duration::from_millis(100));
        slot.receive_with_clock(&mut stream, &header, 1, &mut TimeoutCache::new(), &clock)
            .unwrap();
        let Awaited::Arrived(sum) = slot.await_until(Duration::from_secs(30), || false) else {
            panic!("expected Arrived");
        };
        assert_eq!(sum, vec![Vec3::splat(5.0)]);
    }

    /// The budget is the base plus the time at the minimum rate, rounded up to whole seconds.
    #[test]
    fn the_upload_budget_grows_with_the_declared_size() {
        use pleochroma_net::framing::{PAYLOAD_MIN_RATE, PAYLOAD_TIME_BASE};

        let rate = u32::try_from(PAYLOAD_MIN_RATE).unwrap();
        assert_eq!(contribution_upload_budget(0), PAYLOAD_TIME_BASE);
        assert_eq!(
            contribution_upload_budget(rate),
            PAYLOAD_TIME_BASE + Duration::from_secs(1)
        );
        assert_eq!(
            contribution_upload_budget(10 * rate + 1),
            PAYLOAD_TIME_BASE + Duration::from_secs(11)
        );
    }

    /// `cancelled()` ends the wait right away, even with time left.
    #[test]
    fn cancel_ends_the_wait() {
        let range = SampleRange::new(0, 2).unwrap();
        let slot = ContributionSlot::new(range, 1, 1);
        // The outcome is the assertion: a wait that ignored `cancelled()` would run its whole
        // 30 s and end as `Reclaim`, not `Cancelled`, so no clock is read here.
        let outcome = slot.await_until(Duration::from_secs(30), || true);
        assert!(matches!(outcome, Awaited::Cancelled));
    }
}
