//! What a picture's layout and sample range ask of the stream before any chunk is traced.

use glam::Vec3;

use super::{
    Fake, SAMPLES, StreamItem, StreamOutcome, TrySubmitError, collect, id_of, item, picture, start,
    try_picture,
};

#[test]
fn stream_validates_layout_and_sample_ranges_before_requesting_scratch() {
    assert!(try_picture(524_288, 524_288).is_err());
    let mut fake = Fake::new(3);
    fake.max_scratch = 64;
    let log = fake.log.clone();
    let stream = start(fake, 8, Some((u32::MAX, u32::MAX, u32::MAX)));
    stream
        .submit(StreamItem::new(10, picture(2, 2), 0, u32::MAX))
        .expect("open");
    stream
        .submit(StreamItem::new(11, picture(2, 2), u32::MAX, 2))
        .expect("open");
    stream.submit(item(12, 32, 32)).expect("open");
    stream.submit(item(13, 4, 4)).expect("open");
    let outcomes = collect(&stream, 4);
    assert!(matches!(
        outcomes[0],
        StreamOutcome::Declined { id: 10, .. }
    ));
    assert!(matches!(
        outcomes[1],
        StreamOutcome::Declined { id: 11, .. }
    ));
    assert!(matches!(
        outcomes[2],
        StreamOutcome::Declined { id: 12, .. }
    ));
    assert!(matches!(outcomes[3], StreamOutcome::Done { id: 13, .. }));
    let log = log.lock().expect("recorded allocation requests");
    assert_eq!(log.scratch_requests, [1024, 16]);
    assert_eq!(log.grows, [(16, 32)]);
}

/// The frame-layout limits reach the stream's real allocation seam. A picture whose layout
/// the admission refuses (raster precision, more than `u32::MAX` pixels) never builds, so no
/// scratch is requested for it; every admitted picture asks the seam for exactly its pixel count
/// (a recording seam, [`Fake::scratch`], in submission order), and a refusal of that request
/// declines the picture instead of reaching a chunk. The seam is the stream's own, so a layout
/// that skips or doubles the request is seen.
#[test]
fn admitted_frame_layouts_request_exactly_their_pixels_from_the_scratch_seam() {
    let cases: [(u32, u32); 9] = [
        (1, 1),
        (16_777_216, 1),
        (16_777_217, 1),
        (16_777_216, 10),
        (16_777_216, 11),
        (16_777_216, 255),
        (16_777_216, 256),
        (524_288, 524_288),
        (u32::MAX, u32::MAX),
    ];
    let mut fake = Fake::new(3);
    fake.max_scratch = 1024;
    let log = fake.log.clone();
    let stream = start(fake, 16, None);
    let mut requested = Vec::new();
    for (width, height) in cases {
        let area = u64::from(width) * u64::from(height);
        let admitted = u32::try_from(area).is_ok() && width.max(height) <= 16_777_216;
        let built = try_picture(width, height);
        assert_eq!(built.is_ok(), admitted, "{width} x {height}");
        if let Ok(built) = built {
            let pixels = usize::try_from(area).expect("an admitted area fits the host word");
            let id = id_of(requested.len());
            let submitted = stream.submit(StreamItem::new(id, built, 0, SAMPLES));
            // The stream's accumulation budget refuses a picture whose sums
            // exceed `MAX_PICTURE_ACCUM_BYTES` at submit (`TooLarge`), before any scratch
            // request; only the pictures inside it reach the seam.
            let in_budget = pixels.checked_mul(size_of::<Vec3>()).is_some_and(|bytes| {
                bytes <= crate::renderer::gpu_backend::MAX_PICTURE_ACCUM_BYTES
            });
            if in_budget {
                submitted.expect("open");
                requested.push(pixels);
            } else {
                assert!(
                    matches!(submitted, Err(TrySubmitError::TooLarge(_))),
                    "{width} x {height} is over the stream budget"
                );
            }
        }
    }
    let outcomes = collect(&stream, requested.len());
    for (outcome, &pixels) in outcomes.iter().zip(&requested) {
        if pixels <= 1024 {
            assert!(
                matches!(outcome, StreamOutcome::Done { .. }),
                "{pixels} pixels: {outcome:?}"
            );
        } else {
            assert!(
                matches!(outcome, StreamOutcome::Declined { .. }),
                "{pixels} pixels: {outcome:?}"
            );
        }
    }
    let log = log.lock().expect("recorded allocation requests");
    assert_eq!(log.scratch_requests, requested);
}
