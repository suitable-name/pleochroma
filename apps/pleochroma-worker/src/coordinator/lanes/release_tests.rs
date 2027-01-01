//! What an ended joined lane gives back besides its connection.

use super::{JobLanes, JoinedWorkerLane, LaneNeed, LaneTimeouts, fixtures};
use glam::Vec3;
use pleochroma_net::{
    messages::PayloadEncoding,
    radiance::{PayloadEncoder, as_bytes},
};
use std::sync::Arc;

/// An ended lane's object stays in the pool until the run returns while its
/// memory reservation goes back at once, so its decoder's frame-sized plane buffer must be
/// freed with it. Fails when `free_buffers` keeps the decoder.
#[test]
fn an_ended_lane_frees_its_decoder_buffer() {
    let (handle, _far, registry) = fixtures::checked_out_handle();
    let job = Arc::new(JobLanes::new(
        LaneNeed::pixels(1),
        None,
        LaneTimeouts::default(),
    ));
    let lane = JoinedWorkerLane::new(handle, registry, job);
    // 64 x 64 pixels of 12 bytes, compressible, so the payload goes through the planes.
    let frame = vec![Vec3::ONE; 64 * 64];
    let mut encoder = PayloadEncoder::new(PayloadEncoding::ShuffleLz4);
    let payload = encoder.encode(as_bytes(&frame));
    let mut sum = vec![Vec3::ZERO; 64 * 64];
    crate::blocks::lock::lock(&lane.decoder)
        .decode_and_add(
            payload.encoding,
            payload.raw_len,
            payload.bytes,
            64,
            64,
            &mut sum,
        )
        .expect("the payload decodes");
    let scratch = || format!("{:?}", crate::blocks::lock::lock(&lane.decoder));
    assert!(
        scratch().contains("scratch_bytes: 49152"),
        "control: one frame of planes: {}",
        scratch()
    );
    lane.free_buffers();
    assert!(scratch().contains("scratch_bytes: 0"), "{}", scratch());
}
