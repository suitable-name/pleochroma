//! Per-connection adaptive compression through the real emitter: one [`PeerLink`] shared by
//! consecutive requests on a "connection" whose writes are throttled (or not).
//!
//! A slow peer must push the sender to the slow-link codec from the next frame on; a fast peer must
//! stay on its tier; a pinned link must not move at all.

use crate::stream_emit::{
    Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite,
    run_stream_with,
};
use glam::Vec3;
use pleochroma_net::messages::{
    PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
    adaptive::{BandwidthTier, PayloadChoice, PeerLink},
    read_stream_event,
};
use std::{
    io::{Read, Write},
    sync::Arc,
    time::Duration,
};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 256;

/// A connection double that never has anything to read. Everything written is kept. Writes
/// are not slowed: the link's measurements are fed in directly (`PeerLink::record_write`).
struct Wire {
    written: Vec<u8>,
}

impl Wire {
    const fn new() -> Self {
        Self {
            written: Vec::new(),
        }
    }
}

impl Read for Wire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Wire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Wire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A radiance sum of the test frame size that compresses to about half (a smooth gradient
/// with random low mantissa bits), so even compressed it stays far above the estimator's
/// minimum sample size.
fn smooth_sum() -> Vec<Vec3> {
    let mut state = 0x9e37_79b9_u32;
    let mut noisy = |base: f32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f32::from_bits(base.to_bits() ^ (state & 0xffff))
    };
    (0..WIDTH * HEIGHT)
        .map(|i| {
            let base = 1.0 + (i % 97) as f32 / 97.0;
            Vec3::new(noisy(base), noisy(base * 0.5), noisy(base * 0.25))
        })
        .collect()
}

/// Streams one `FinalOnly` request (one `FRAME` of the whole picture) over `wire` through
/// `link` and returns the encoding that frame's header named.
fn stream_one_frame(wire: &mut Wire, link: &Arc<PeerLink>, request_id: u32) -> PayloadEncoding {
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id,
        scene: crate::test_support::scene(WIDTH, HEIGHT),
        first_sample: 0,
        samples: 1,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 100,
            preview: None,
        },
    };
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: Some(link),
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    let data = smooth_sum();
    let before = wire.written.len();
    let (outcome, _) = run_stream_with(wire, &spec, move |sink: ProducerSink| {
        sink.add_chunk(1, &data, pleochroma_net::messages::LostLight::NONE);
        sink.finish(ProducerOutcome::Complete {
            final_total: None,
            reclaimed_samples: 0,
        });
    })
    .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);

    let mut cursor = &wire.written[before..];
    while !cursor.is_empty() {
        let (event, _payload) = read_stream_event(&mut cursor).expect("well-formed event");
        if let StreamEvent::Frame(header) = event {
            return header.encoding;
        }
    }
    panic!("request {request_id} wrote no FRAME");
}

fn adaptive_link(peer: &str) -> Arc<PeerLink> {
    Arc::new(PeerLink::new(
        peer,
        PayloadChoice::Auto.policy(&PayloadEncoding::default_accept_list(), false),
    ))
}

#[test]
fn a_slow_peer_moves_the_sender_to_the_slow_link_codec_from_the_next_frame() {
    let link = adaptive_link("adaptive-link-test:slow");
    assert_eq!(link.tier(), BandwidthTier::DEFAULT);
    let mut wire = Wire::new();

    // Before anything is measured the default tier (300 Mbit/s) uses zstd level 1. This frame is
    // streamed on a link of its own: its in-memory write is timed by the real clock, and that
    // measurement must not decide the estimate the rest of this test counts on.
    let first = stream_one_frame(&mut wire, &adaptive_link("adaptive-link-test:first"), 1);
    assert_eq!(first, PayloadEncoding::ShuffleZstd { level: 1 });

    // The first measured write of a link raises the estimate only a capped step: twice the
    // default tier, 600 Mbit/s, however fast it was. Fed in directly, it is the same on every
    // machine. Measured 20 Mbit/s writes (1 MB in 400 ms), fed in without any waiting, pull it
    // down with the fast downward smoothing (0.6): 600 -> 252 -> 112.8 -> 53.1 Mbit/s. The third
    // one moves the connection to the slowest tier (zstd level 3) before the next frame is
    // encoded.
    link.record_write(1_000_000_000, Duration::from_millis(1));
    let seeded = link.estimate().expect("the first write was measured");
    assert!((seeded - 600.0).abs() < 1e-6, "seeded {seeded} Mbit/s");
    link.record_write(1_000_000, Duration::from_millis(400));
    link.record_write(1_000_000, Duration::from_millis(400));
    assert_eq!(
        link.tier(),
        BandwidthTier::from_index(1),
        "two slow writes reach the 100 Mbit/s tier"
    );
    link.record_write(1_000_000, Duration::from_millis(400));
    assert_eq!(link.tier(), BandwidthTier::LOWEST);
    let estimate = link.estimate().expect("the write was measured");
    assert!(
        estimate < 100.0,
        "estimated {estimate} Mbit/s after a 20 Mbit/s write"
    );
    let second = stream_one_frame(&mut wire, &link, 2);
    assert_eq!(second, PayloadEncoding::ShuffleZstd { level: 3 });
}

/// An unthrottled wire writes every frame at memory speed, far past the cap on one sample
/// (twice the current estimate, or twice the default tier's 300 Mbit/s before there is one).
/// So however fast the machine is, the estimate is at most 600 Mbit/s after the first frame (the
/// default tier), 690 after the second and 793.5 after the third, and the tier never moves up
/// by more than one step: a fast link climbs a step at a time and never reaches the `Raw`
/// tiers from one write.
///
/// Only upper bounds are asserted: a write the scheduler happens to preempt measures slower and
/// only lowers the estimate, so these hold on any machine, loaded or not.
#[test]
fn a_fast_peer_never_climbs_more_than_one_step_from_capped_samples() {
    let link = adaptive_link("adaptive-link-test:fast");
    let mut wire = Wire::new();
    let default_tier_encoding = PayloadEncoding::ShuffleZstd { level: 1 };

    for (id, cap) in [(1, 600.0), (2, 690.0), (3, 793.5)] {
        let encoding = stream_one_frame(&mut wire, &link, id);
        assert_eq!(encoding, default_tier_encoding, "frame {id}");
        let estimate = link.estimate().expect("the writes were measured");
        assert!(
            estimate <= cap + 1e-6,
            "frame {id}: estimated {estimate} Mbit/s, above the cap of {cap}"
        );
        assert!(
            link.tier().index() <= BandwidthTier::DEFAULT.index() + 1,
            "frame {id}: climbed more than one step to tier {}",
            link.tier().index()
        );
        assert!(link.tier_switches() <= 1, "frame {id}: flapped");
    }
}

#[test]
fn a_pinned_link_never_adapts_whatever_the_wire_does() {
    let link = Arc::new(PeerLink::new(
        "adaptive-link-test:pinned",
        PayloadChoice::Fixed(PayloadEncoding::ShuffleLz4)
            .policy(&PayloadEncoding::default_accept_list(), false),
    ));
    let mut wire = Wire::new();

    link.record_write(1_000_000, Duration::from_millis(400));
    let encodings: Vec<_> = (1..=3)
        .map(|id| stream_one_frame(&mut wire, &link, id))
        .collect();

    assert!(
        encodings
            .iter()
            .all(|e| *e == PayloadEncoding::ShuffleLz4
                || !PayloadEncoding::ShuffleLz4.is_supported()),
        "{encodings:?}"
    );
    assert!(!link.is_tracking());
    assert_eq!(link.estimate(), None);
    assert_eq!(link.tier(), BandwidthTier::DEFAULT);
}

#[test]
fn a_loopback_peer_gets_raw_frames_under_auto() {
    let link = Arc::new(PeerLink::new(
        "adaptive-link-test:loopback",
        PayloadChoice::Auto.policy(&PayloadEncoding::default_accept_list(), true),
    ));
    let mut wire = Wire::new();
    for id in 1..=2 {
        assert_eq!(stream_one_frame(&mut wire, &link, id), PayloadEncoding::Raw);
    }
    assert_eq!(link.estimate(), None);
}
