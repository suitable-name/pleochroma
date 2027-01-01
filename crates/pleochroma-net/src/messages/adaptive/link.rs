//! [`PeerLink`]: what a sender keeps per peer CONNECTION to adapt its compression.
//!
//! It bundles the bandwidth estimator and tier selector ([`LinkAdapter`]), the encoder
//! ([`AdaptiveEncoder`]), the small-write aggregator and the hand-over to the process-wide
//! peer book.
//!
//! # What is timed
//!
//! Only the blocking socket write of one frame: [`PeerLink::send_payload`] and
//! [`PeerLink::send_display`] encode first (compression time is never part of the
//! sample), start the clock, run the caller's write closure and stop the clock when it
//! returns. The closure must write straight to the socket (a `TcpStream`, or the TLS
//! stream on top of one), so its duration is what the kernel send buffer let through. A
//! write through a channel or a `BufWriter` would time the enqueue, not the socket, so the
//! closure must not buffer.
//!
//! The wire bytes passed to the estimator are the encoded payload plus
//! [`FRAME_OVERHEAD_BYTES`] for the header and the length prefixes.

use super::{
    aggregate::{WriteAggregator, WriteSample},
    bandwidth::MIN_SAMPLE_BYTES,
    peers::{recall_peer_bandwidth, remember_peer_bandwidth},
    policy::{AdaptiveEncoder, AdaptiveEncoderPolicy},
    tier::{BandwidthTier, LinkAdapter},
};
use crate::{
    display::{DisplayError, encode_rgba8},
    messages::{DisplayEncoding, PayloadEncoding},
    radiance::{EncodedPayload, PayloadEncoder},
};
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Bytes a frame's header and length prefixes add to its payload on the wire.
pub const FRAME_OVERHEAD_BYTES: usize = 64;

/// After this many payloads in a row went out `Raw`, the encoder's scratch buffers are
/// released (a link in the `Raw` tiers, or an incompressible stream, does not need them).
const RELEASE_AFTER_RAW_FRAMES: u32 = 8;

/// The adaptive-compression state of one peer connection.
///
/// Cheap to share by reference: the methods take `&self` and lock a private mutex that only
/// the connection's own emitter thread ever contends for.
#[derive(Debug)]
pub struct PeerLink {
    peer: String,
    remember: bool,
    state: Mutex<LinkState>,
}

#[derive(Debug)]
struct LinkState {
    adapter: LinkAdapter,
    encoder: AdaptiveEncoder,
    aggregate: WriteAggregator,
    track: bool,
    raw_streak: u32,
    last_raw_len: usize,
}

impl PeerLink {
    /// A link to `peer` (the key of the process-wide bandwidth book and the name in log
    /// lines) following `policy`. An adaptive, non-loopback policy starts from the last
    /// bandwidth the book knows for `peer`, if any; the estimator corrects a stale value.
    /// Logs the mode once at `info`.
    #[must_use]
    pub fn new(peer: &str, policy: AdaptiveEncoderPolicy) -> Self {
        let track = policy.is_adaptive() && !policy.is_loopback();
        let mut adapter = LinkAdapter::default();
        let seeded = recall_peer_bandwidth(peer).filter(|_| track);
        if let Some(mbps) = seeded {
            adapter.seed(mbps);
        }
        if policy.is_adaptive() && policy.is_loopback() {
            tracing::info!(peer, "payload compression: raw (loopback peer)");
        } else if track {
            tracing::info!(
                peer,
                seeded_mbps = ?seeded,
                tier = adapter.tier().index(),
                "payload compression: adaptive to the measured link speed"
            );
        } else {
            tracing::info!(peer, mode = ?policy.mode(), "payload compression: fixed");
        }
        Self {
            peer: peer.to_string(),
            remember: track,
            state: Mutex::new(LinkState {
                adapter,
                encoder: AdaptiveEncoder::new(policy),
                aggregate: WriteAggregator::new(),
                track,
                raw_streak: 0,
                last_raw_len: 0,
            }),
        }
    }

    /// A link pinned to `encoding`, with no adaptation: never measures, never touches the
    /// peer book.
    #[must_use]
    pub fn fixed(encoding: crate::messages::PayloadEncoding) -> Self {
        let policy = AdaptiveEncoderPolicy::fixed(&[encoding], &[encoding]);
        let state = LinkState {
            adapter: LinkAdapter::default(),
            encoder: AdaptiveEncoder::new(policy),
            aggregate: WriteAggregator::new(),
            track: false,
            raw_streak: 0,
            last_raw_len: 0,
        };
        Self {
            peer: String::new(),
            remember: false,
            state: Mutex::new(state),
        }
    }

    fn lock(&self) -> MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The tier the next frame is encoded for.
    #[must_use]
    pub fn tier(&self) -> BandwidthTier {
        self.lock().adapter.tier()
    }

    /// The bandwidth estimate in Mbit/s, if the link has one.
    #[must_use]
    pub fn estimate(&self) -> Option<f64> {
        self.lock().adapter.estimate()
    }

    /// How many times the tier changed after its first placement.
    #[must_use]
    pub fn tier_switches(&self) -> u32 {
        self.lock().adapter.tier_switches()
    }

    /// Whether this link measures and adapts (an adaptive, non-loopback policy).
    #[must_use]
    pub fn is_tracking(&self) -> bool {
        self.lock().track
    }

    /// The `FRAME`/`PREVIEW` encoding a payload of `raw_bytes` would use right now.
    #[must_use]
    pub fn chosen_payload_encoding(&self, raw_bytes: usize) -> crate::messages::PayloadEncoding {
        let state = self.lock();
        state
            .encoder
            .policy()
            .choose_payload(raw_bytes, state.adapter.tier())
    }

    /// Encodes `raw` for the current tier and hands it to `write`, which must write it to
    /// the socket and return; only that call is timed. A failed write is not measured.
    ///
    /// # Errors
    ///
    /// Whatever `write` returns.
    pub fn send_payload<E>(
        &self,
        raw: &[u8],
        write: impl FnOnce(&EncodedPayload<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let origin = Instant::now();
        self.send_payload_clocked(raw, write, || origin.elapsed())
    }

    /// [`Self::send_payload`] with its clock passed in: `clock` is read once right before
    /// `write` and once right after it (never during encoding), and the difference is the
    /// timed duration. Production passes the time since a fixed `Instant`; a test passes a
    /// scripted clock so the measured duration is exact.
    pub(crate) fn send_payload_clocked<E>(
        &self,
        raw: &[u8],
        write: impl FnOnce(&EncodedPayload<'_>) -> Result<(), E>,
        mut clock: impl FnMut() -> Duration,
    ) -> Result<(), E> {
        let mut guard = self.lock();
        let state = &mut *guard;
        let tier = state.adapter.tier();
        let encoded = state.encoder.encode(raw, tier);
        let wire = encoded.bytes.len() + FRAME_OVERHEAD_BYTES;
        let raw_fallback = encoded.encoding == crate::messages::PayloadEncoding::Raw;
        let started = clock();
        let result = write(&encoded);
        let elapsed = clock().saturating_sub(started);
        state.last_raw_len = raw.len();
        state.note_encoding(raw_fallback);
        let tier_changed = result.is_ok() && state.record(&self.peer, wire, elapsed);
        drop(guard);
        if tier_changed {
            self.remember_estimate_if_tracking();
        }
        result
    }

    /// Encodes the remaining preview and frame, then asks `may_write` once before
    /// either goes out. Each payload carries its caller's header information in `T`.
    /// Only successful socket writes are measured, each with its own byte count and
    /// duration. Both callbacks run under the encoder lock and must not reenter this link.
    ///
    /// # Errors
    ///
    /// Propagates a gate or write error without attempting any remaining writes.
    pub fn send_final_payloads<S, T, E>(
        &self,
        stream: &mut S,
        preview: Option<(&[u8], T)>,
        frame: Option<(&[u8], T)>,
        may_write: impl FnOnce(&mut S) -> Result<bool, E>,
        write: impl FnMut(&mut S, T, &EncodedPayload<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let start = Instant::now();
        self.send_final_payloads_clocked(stream, preview, frame, may_write, write, || {
            start.elapsed()
        })
    }

    fn send_final_payloads_clocked<S, T, E>(
        &self,
        stream: &mut S,
        preview: Option<(&[u8], T)>,
        frame: Option<(&[u8], T)>,
        may_write: impl FnOnce(&mut S) -> Result<bool, E>,
        mut write: impl FnMut(&mut S, T, &EncodedPayload<'_>) -> Result<(), E>,
        mut clock: impl FnMut() -> Duration,
    ) -> Result<(), E> {
        let mut state = self.lock();
        let tier = state.adapter.tier();
        // Keep the frame in the link's reusable scratch and the optional preview in
        // separate scratch. Raw payloads borrow their inputs without a copy.
        let mut encoder;
        let preview = if let Some((raw, tag)) = preview {
            encoder = PayloadEncoder::new(state.encoder.policy().choose_payload(raw.len(), tier));
            Some((tag, encoder.encode(raw)))
        } else {
            None
        };
        let frame_encoder = &mut state.encoder;
        let frame = frame.map(move |(raw, tag)| (tag, frame_encoder.encode(raw, tier)));
        if !may_write(stream)? {
            return Ok(());
        }

        // Updating the raw streak can release encoder scratch. Wait until both borrows
        // have ended and keep a successful preview sample even if the frame failed.
        let mut samples = [None; 2];
        let mut result = Ok(());
        for ((tag, encoded), sample) in [preview, frame].into_iter().flatten().zip(&mut samples) {
            let started = clock();
            result = write(stream, tag, &encoded);
            let elapsed = clock().saturating_sub(started);
            if result.is_err() {
                break;
            }
            *sample = Some((
                encoded.raw_len as usize,
                encoded.encoding == PayloadEncoding::Raw,
                encoded.bytes.len() + FRAME_OVERHEAD_BYTES,
                elapsed,
            ));
        }
        let mut tier_changed = false;
        for (raw_len, sent_raw, wire, elapsed) in samples.into_iter().flatten() {
            state.last_raw_len = raw_len;
            state.note_encoding(sent_raw);
            tier_changed |= state.record(&self.peer, wire, elapsed);
        }
        drop(state);
        if tier_changed {
            self.remember_estimate_if_tracking();
        }
        result
    }

    /// Encodes a `width x height` RGBA8 picture for the current tier and hands the
    /// encoding and bytes to `write` (timed like [`Self::send_payload`]). `final_picture`
    /// is the one `FINAL_IMAGE`: the export's product, always a PNG whatever the link (its
    /// write is still timed, a large and useful sample); a `DISPLAY_FRAME` follows the
    /// matrix instead.
    ///
    /// Returns `Ok(false)` (logged, nothing written) if the encoder refuses the picture,
    /// `Ok(true)` once written.
    ///
    /// # Errors
    ///
    /// Whatever `write` returns.
    pub fn send_display<E>(
        &self,
        (width, height): (u32, u32),
        rgba: &[u8],
        final_picture: bool,
        write: impl FnOnce(DisplayEncoding, &[u8]) -> Result<(), E>,
    ) -> Result<bool, E> {
        let mut guard = self.lock();
        let state = &mut *guard;
        let encoded = state.encode_picture(width, height, rgba, final_picture);
        let (encoding, bytes) = match encoded {
            Ok(picture) => picture,
            Err(e) => {
                tracing::warn!(peer = %self.peer, "could not encode a {width}x{height} picture: {e}");
                return Ok(false);
            }
        };
        self.write_display(guard, bytes.len(), || write(encoding, &bytes))
            .map(|()| true)
    }

    /// Measures the write of an already encoded final PNG. This lets the caller check
    /// for cancellation after encoding without including that check in the bandwidth sample.
    ///
    /// # Errors
    ///
    /// Propagates the transport error from `write` without recording a sample.
    pub fn send_final_png<E>(
        &self,
        png: &[u8],
        write: impl FnOnce(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.write_display(self.lock(), png.len(), || write(png))
    }

    fn write_display<E>(
        &self,
        mut guard: MutexGuard<'_, LinkState>,
        payload_len: usize,
        write: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let wire = payload_len + FRAME_OVERHEAD_BYTES;
        let started = Instant::now();
        let result = write();
        let elapsed = started.elapsed();
        let tier_changed = result.is_ok() && guard.record(&self.peer, wire, elapsed);
        drop(guard);
        if tier_changed {
            self.remember_estimate_if_tracking();
        }
        result
    }

    /// Feeds one blocking write measured by the caller (`wire_bytes` written to the
    /// socket in `elapsed`), as the `send_*` closures do.
    ///
    /// Test hook: compiled for this crate's tests and under the `test-support` feature, so a
    /// caller's test can feed durations without sleeping.
    #[cfg(any(test, feature = "test-support"))]
    pub fn record_write(&self, wire_bytes: usize, elapsed: Duration) {
        let tier_changed = self.lock().record(&self.peer, wire_bytes, elapsed);
        if tier_changed {
            self.remember_estimate_if_tracking();
        }
    }

    /// Releases the encoder's scratch buffers; call when a request ends.
    pub fn release_buffers(&self) {
        let mut state = self.lock();
        state.encoder.release_buffers();
        state.raw_streak = 0;
    }

    /// Stores the current estimate in the process-wide peer book (a new connection to the
    /// same peer starts from it).
    pub fn remember_estimate_if_tracking(&self) {
        if !self.remember {
            return;
        }
        let estimate = self.lock().adapter.estimate();
        if let Some(mbps) = estimate {
            remember_peer_bandwidth(&self.peer, mbps);
        }
    }
}

impl Drop for PeerLink {
    fn drop(&mut self) {
        if !self.remember {
            return;
        }
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(mbps) = state.adapter.estimate() {
            remember_peer_bandwidth(&self.peer, mbps);
        }
    }
}

impl LinkState {
    /// Counts consecutive `Raw` payloads and frees the scratch buffers once there are
    /// enough of them.
    fn note_encoding(&mut self, sent_raw: bool) {
        if !sent_raw {
            self.raw_streak = 0;
            return;
        }
        self.raw_streak = self.raw_streak.saturating_add(1);
        if self.raw_streak == RELEASE_AFTER_RAW_FRAMES {
            self.encoder.release_buffers();
        }
    }

    /// The picture's encoding and bytes: PNG for the `FINAL_IMAGE`, else the policy's choice
    /// for the current tier.
    fn encode_picture(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        final_picture: bool,
    ) -> Result<(DisplayEncoding, Vec<u8>), DisplayError> {
        if final_picture {
            let bytes = encode_rgba8(DisplayEncoding::Png, width, height, rgba)?;
            return Ok((DisplayEncoding::Png, bytes));
        }
        self.encoder
            .encode_display(width, height, rgba, self.adapter.tier())
    }

    /// Feeds one measured write to the estimator (when this link measures), logging a
    /// tier change. Returns whether the tier changed.
    fn record(&mut self, peer: &str, wire_bytes: usize, elapsed: Duration) -> bool {
        if !self.track {
            return false;
        }
        let Some(sample) = self.aggregate.add(wire_bytes, elapsed) else {
            return false;
        };
        if self.discard_flattering(&sample) {
            return false;
        }
        let before = self.adapter.tier();
        let after = self.adapter.observe(sample.bytes, sample.elapsed);
        if after != before {
            let estimate = self.adapter.estimate();
            tracing::debug!(
                peer,
                estimate_mbps = ?estimate,
                old_tier = before.index(),
                new_tier = after.index(),
                chosen = ?self
                    .encoder
                    .policy()
                    .choose_payload(self.last_raw_len.max(MIN_SAMPLE_BYTES), after),
                "payload compression: bandwidth tier switched"
            );
        }
        after != before
    }

    /// An aggregate of small writes can only lower an existing estimate and never starts
    /// one: each part may have fitted in the send buffer, so a fast result says nothing
    /// about the link, while a slow one is real evidence against an estimate that is there.
    fn discard_flattering(&self, sample: &WriteSample) -> bool {
        if !sample.aggregated || sample.elapsed.is_zero() {
            return false;
        }
        let Some(estimate) = self.adapter.estimate() else {
            return true;
        };
        let mbps = sample.bytes as f64 * 8.0 / 1.0e6 / sample.elapsed.as_secs_f64();
        mbps >= estimate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepts() -> Vec<PayloadEncoding> {
        PayloadEncoding::default_accept_list()
    }

    fn adaptive(peer: &str) -> PeerLink {
        PeerLink::new(peer, AdaptiveEncoderPolicy::adaptive(&accepts(), false))
    }

    const BIG: usize = 1 << 20;

    #[test]
    fn slow_measured_writes_move_the_tier_down_and_fast_ones_up() {
        let link = adaptive("link-test:tiers");
        assert_eq!(link.tier(), BandwidthTier::DEFAULT);
        link.record_write(BIG, Duration::from_millis(500)); // ~17 Mbit/s
        assert_eq!(link.tier(), BandwidthTier::LOWEST);
        // 1 MiB in 200 microseconds is ~42 Gbit/s: far past the cap, and one such write
        // is not proof of a fast link, so the first sample leaves the tier at the default.
        let fast = adaptive("link-test:tiers-fast");
        fast.record_write(BIG, Duration::from_micros(200));
        assert!(fast.tier() <= BandwidthTier::DEFAULT);
    }

    /// a 100 Mbit/s link whose send buffer absorbs each 1 MiB frame at memory speed:
    /// the tier must not climb to the `Raw` tiers on those flattering writes (counted as
    /// measurements, three of them would move the estimate from 100 to about 8,000 Mbit/s,
    /// tier 5).
    #[test]
    fn writes_the_send_buffer_absorbed_do_not_move_a_slow_link_to_raw() {
        let seeded = adaptive("link-test:absorbed");
        seeded.record_write(BIG, Duration::from_millis(84)); // ~100 Mbit/s
        let before = seeded.tier();
        for _ in 0..3 {
            seeded.record_write(BIG, Duration::from_micros(400));
        }
        assert!(
            seeded.tier().index() <= before.index() + 1,
            "tier {} after three absorbed writes from {}",
            seeded.tier().index(),
            before.index()
        );
        assert!(seeded.tier().index() <= 2);
    }

    #[test]
    fn loopback_and_fixed_links_never_measure_or_remember() {
        let loopback = PeerLink::new(
            "link-test:loopback",
            AdaptiveEncoderPolicy::adaptive(&accepts(), true),
        );
        loopback.record_write(BIG, Duration::from_secs(5));
        assert_eq!(loopback.estimate(), None);
        let fixed = PeerLink::fixed(PayloadEncoding::ShuffleLz4);
        fixed.record_write(BIG, Duration::from_secs(5));
        assert_eq!(fixed.estimate(), None);
        assert!(!fixed.is_tracking());
        drop((loopback, fixed));
        assert_eq!(recall_peer_bandwidth("link-test:loopback"), None);
    }

    #[test]
    fn a_new_connection_is_seeded_from_the_peer_book_and_dropping_stores_the_estimate() {
        let first = adaptive("link-test:seed");
        first.record_write(BIG, Duration::from_millis(500));
        let estimate = first.estimate().unwrap();
        drop(first);
        assert_eq!(recall_peer_bandwidth("link-test:seed"), Some(estimate));
        let second = adaptive("link-test:seed");
        assert_eq!(second.tier(), BandwidthTier::LOWEST);
        assert_eq!(second.estimate(), Some(estimate));
    }

    /// the process-wide book is written on a tier change and on drop, not on every
    /// measured write.
    #[test]
    fn the_peer_book_is_stored_on_a_tier_change_and_on_drop_only() {
        let link = adaptive("link-test:store-points");
        link.record_write(BIG, Duration::from_millis(500)); // tier change to LOWEST
        let stored = recall_peer_bandwidth("link-test:store-points").unwrap();
        assert_eq!(Some(stored), link.estimate());
        link.record_write(BIG, Duration::from_millis(520)); // same tier, new estimate
        let latest = link.estimate().unwrap();
        assert_ne!(latest, stored, "the estimate moved");
        assert_eq!(
            recall_peer_bandwidth("link-test:store-points"),
            Some(stored),
            "no tier change: the book is not touched"
        );
        drop(link);
        assert_eq!(
            recall_peer_bandwidth("link-test:store-points"),
            Some(latest)
        );
    }

    /// an aggregate of small writes can only lower an estimate; a fast aggregate leaves
    /// a low estimate (for example a low seed) where it is.
    #[test]
    fn small_writes_are_aggregated_and_may_only_lower_the_estimate() {
        let link = adaptive("link-test:aggregate");
        link.record_write(BIG, Duration::from_millis(100)); // ~84 Mbit/s -> tier 1
        let before = link.estimate().unwrap();
        // Fast aggregate (fits the send buffer): ignored.
        for _ in 0..8 {
            link.record_write(MIN_SAMPLE_BYTES / 8, Duration::from_micros(20));
        }
        assert_eq!(link.estimate(), Some(before));
        // Slow aggregate: counts.
        for _ in 0..8 {
            link.record_write(MIN_SAMPLE_BYTES / 8, Duration::from_millis(100));
        }
        assert!(link.estimate().unwrap() < before);
    }

    /// with no estimate yet, an aggregate of absorbed small writes must not seed the
    /// estimate or place the tier.
    #[test]
    fn an_aggregate_of_small_writes_does_not_start_the_estimate() {
        let link = adaptive("link-test:aggregate-seed");
        for _ in 0..8 {
            link.record_write(MIN_SAMPLE_BYTES / 8, Duration::from_micros(20));
        }
        assert_eq!(link.estimate(), None);
        assert_eq!(link.tier(), BandwidthTier::DEFAULT);
    }

    /// the successful write is measured (an estimate appears from incompressible
    /// bytes above the sample threshold) and a failed write leaves it unchanged.
    #[test]
    fn send_payload_times_only_the_write_and_skips_failed_ones() {
        let link = adaptive("link-test:send");
        // Incompressible bytes: the encoded payload stays above the sample threshold.
        let mut state = 0x9E37_79B9_u32;
        let raw: Vec<u8> = (0..3 * BIG)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect();
        // A scripted clock: the write below "takes" exactly `write_time`, whatever the machine
        // does, and the clock is read exactly twice, with the write between the two reads
        // (the encoding is done before the first read, so it is never part of the sample).
        let reads = std::cell::Cell::new(0_u32);
        let scripted = |write_time: Duration| {
            let reads = &reads;
            move || {
                reads.set(reads.get() + 1);
                if reads.get() % 2 == 1 {
                    Duration::from_secs(10)
                } else {
                    Duration::from_secs(10) + write_time
                }
            }
        };
        let mut seen = None;
        link.send_payload_clocked(
            &raw,
            |encoded| -> Result<(), ()> {
                assert_eq!(reads.get(), 1, "the clock was started before the write");
                seen = Some(encoded.raw_len);
                Ok(())
            },
            scripted(Duration::from_millis(500)),
        )
        .unwrap();
        assert_eq!(
            reads.get(),
            2,
            "the clock was stopped right after the write"
        );
        assert_eq!(seen.map(|len| len as usize), Some(raw.len()));
        let measured = link.estimate().expect("the successful write was measured");

        // A failed write that "took" a very different time must leave the estimate alone.
        reads.set(0);
        let failed = link.send_payload_clocked(
            &raw,
            |_| Err::<(), _>("broken pipe"),
            scripted(Duration::from_micros(500)),
        );
        assert_eq!(failed, Err("broken pipe"));
        assert_eq!(
            link.estimate(),
            Some(measured),
            "a failed write is not measured"
        );

        // The probe is sensitive: the same duration on a successful write does move it.
        reads.set(0);
        link.send_payload_clocked(
            &raw,
            |_| Ok::<(), ()>(()),
            scripted(Duration::from_micros(500)),
        )
        .unwrap();
        assert_ne!(
            link.estimate(),
            Some(measured),
            "a successful write is measured"
        );
    }

    #[test]
    fn final_payloads_measure_each_successful_socket_write_separately() {
        use std::cell::Cell;

        // Both raw payloads are above the sample threshold. Each gets one observation.
        let preview = vec![1; 2 * MIN_SAMPLE_BYTES];
        let frame = vec![2; 4 * MIN_SAMPLE_BYTES];
        let policy = || AdaptiveEncoderPolicy::adaptive(&[PayloadEncoding::Raw], false);
        for (case, allowed, failure, completed) in [
            ("veto", false, None, 0),
            ("preview-error", true, Some("preview"), 0),
            ("frame-error", true, Some("frame"), 1),
            ("both", true, None, 2),
        ] {
            let link = PeerLink::new(&format!("link-test:final-{case}"), policy());
            let expected = PeerLink::new(&format!("link-test:expected-{case}"), policy());
            let reads = Cell::new(0);
            let mut gates = 0;
            let mut writes = Vec::new();
            let result = link.send_final_payloads_clocked(
                &mut writes,
                Some((&preview, "preview")),
                Some((&frame, "frame")),
                |output| {
                    gates += 1;
                    assert_eq!(*output, [] as [&str; 0]);
                    assert_eq!(reads.get(), 0, "the gate is outside both measurements");
                    Ok(allowed)
                },
                |output, kind, encoded| {
                    assert_eq!(reads.get(), 2 * output.len() + 1);
                    let input = if kind == "preview" { &preview } else { &frame };
                    assert_eq!(encoded.bytes.as_ptr(), input.as_ptr());
                    assert_eq!(encoded.bytes.len(), input.len());
                    output.push(kind);
                    if failure == Some(kind) {
                        return Err(kind);
                    }
                    Ok(())
                },
                || {
                    let i = reads.get();
                    reads.set(i + 1);
                    Duration::from_millis([10, 410, 2000, 2080][i])
                },
            );
            assert_eq!(gates, 1);
            assert_eq!(result.err(), failure);
            let attempted = completed + usize::from(failure.is_some());
            assert_eq!(writes, ["preview", "frame"][..attempted]);
            assert_eq!(reads.get(), 2 * attempted);
            if completed >= 1 {
                expected.record_write(
                    preview.len() + FRAME_OVERHEAD_BYTES,
                    Duration::from_millis(400),
                );
            }
            if completed == 2 {
                expected.record_write(
                    frame.len() + FRAME_OVERHEAD_BYTES,
                    Duration::from_millis(80),
                );
            }
            assert_eq!(link.estimate(), expected.estimate(), "{case}");
            assert_eq!(link.tier(), expected.tier(), "{case}");
            assert_eq!(link.lock().raw_streak as usize, completed, "{case}");
        }
    }
}
