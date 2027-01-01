//! Native GPU tests of chunk failures on the event wavefront renderer, driven through the fault
//! seams of the chunk loops (`test_timeout_at_chunk`).
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{
    BYTES_PER_RAY, EventWavefrontRenderer, EwError, compare::compare_frames, next_chunk_pixels,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{frame_scene::FrameScene, gpu::test_support::context_or_skip},
};

/// Side of the square test frame: its first chunk holds the whole frame, and the chunk-size floor
/// (`MIN_CHUNK_TUPLES`) sits far below the frame's ray count, so a smaller chunk is visible.
pub(super) const SIDE: u32 = 128;
/// Samples per pixel of the test passes.
pub(super) const SPP: u32 = 2;
/// The cost per ray tuple the injected timeout reports, in nanoseconds: far above the chunk
/// target, so the sized chunk falls to the floor.
pub(super) const SLOW_NS_PER_TUPLE: f64 = 1.0e6;

/// Pixels of the test frame.
pub(super) const fn frame_pixels() -> usize {
    (SIDE * SIDE) as usize
}

/// One ordinary Spinel pass of the test frame into `accum`.
fn spinel_pass(renderer: &mut EventWavefrontRenderer, accum: &mut [Vec3]) -> Result<(), EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    pollster::block_on(renderer.accumulate(&scene, 0, SPP, accum))
}

/// The bits of every component of `pixels`.
fn bits(pixels: &[Vec3]) -> Vec<[u32; 3]> {
    pixels
        .iter()
        .map(|p| p.to_array().map(f32::to_bits))
        .collect()
}

/// An ordinary pass whose second of at least three chunks times out dispatches no
/// third chunk and leaves every component of the caller's buffer as it was; the retry adds
/// exactly what an uninterrupted pass adds, in smaller chunks. Committing each chunk as it
/// finishes changes the buffer of the failed call.
#[test]
fn ew_a_failed_later_chunk_commits_nothing_of_an_ordinary_pass() {
    let name = "ew_a_failed_later_chunk_commits_nothing_of_an_ordinary_pass";
    let (Some(ctx), Some(control_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let mut control = EventWavefrontRenderer::new(control_ctx);
    // A quarter of the frame's rays per chunk.
    let budget = BYTES_PER_RAY * frame_pixels() * SPP as usize / 4;
    renderer.set_chunk_budget_bytes(budget);
    control.set_chunk_budget_bytes(budget);
    let start: Vec<Vec3> = (0..frame_pixels())
        .map(|i| Vec3::new(i as f32, -(i as f32), 0.5 + i as f32))
        .collect();

    let mut clean = start.clone();
    spinel_pass(&mut control, &mut clean).expect("the uninterrupted pass");
    let chunks = control.test_chunk_pixels.clone();
    assert!(chunks.len() >= 3, "{chunks:?}");
    assert_ne!(bits(&clean), bits(&start), "the pass adds light");

    let reported_ns = SLOW_NS_PER_TUPLE * (chunks[1] * SPP as usize) as f64;
    renderer.test_timeout_at_chunk = Some((1, reported_ns));
    let mut accum = start.clone();
    let failed = spinel_pass(&mut renderer, &mut accum);
    assert!(matches!(failed, Err(EwError::ChunkTimeout)), "{failed:?}");
    assert_eq!(
        renderer.test_chunk_pixels,
        chunks[..2],
        "one chunk ran, the second failed and no third was dispatched"
    );
    assert_eq!(
        bits(&accum),
        bits(&start),
        "a failed pass committed a chunk"
    );

    spinel_pass(&mut renderer, &mut accum).expect("the retry");
    assert!(
        renderer.test_chunk_pixels[0] < chunks[1],
        "the retry did not shrink its chunks: {:?}",
        renderer.test_chunk_pixels
    );
    assert_eq!(bits(&accum), bits(&clean));
}

/// A chunk of an ordinary pass that times out seeds the timing estimate through the
/// production failure hook, the failed call leaves the caller's buffer as it was, and the next
/// call's first chunk is smaller than the one that timed out and still renders the same frame.
/// Deleting the `note_chunk_failure` call of the ordinary chunk loop leaves the estimate `None`.
#[test]
fn ew_a_timed_out_chunk_seeds_the_estimate_and_the_next_chunk_is_smaller() {
    let name = "ew_a_timed_out_chunk_seeds_the_estimate_and_the_next_chunk_is_smaller";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let mut reference = vec![Vec3::ZERO; frame_pixels()];
    spinel_pass(&mut renderer, &mut reference).expect("the first pass renders");
    assert_eq!(
        renderer.test_chunk_pixels.len(),
        1,
        "the test frame must be one chunk"
    );
    let first_chunk = renderer.test_chunk_pixels[0];
    assert_eq!(first_chunk, frame_pixels());
    assert_eq!(renderer.ns_per_tuple_ema(), None);

    let rays = first_chunk * SPP as usize;
    let reported_ns = SLOW_NS_PER_TUPLE * rays as f64;
    let seeded = reported_ns / rays as f64;
    assert!(
        next_chunk_pixels(Some(seeded), first_chunk, SPP, first_chunk) < first_chunk,
        "the sizing function must shrink the chunk for this estimate"
    );

    renderer.test_timeout_at_chunk = Some((0, reported_ns));
    let pattern = Vec3::new(1.0, 2.0, 3.0);
    let mut accum = vec![pattern; frame_pixels()];
    let failed = spinel_pass(&mut renderer, &mut accum);
    assert!(matches!(failed, Err(EwError::ChunkTimeout)), "{failed:?}");
    assert_eq!(accum, vec![pattern; frame_pixels()], "a failed pass wrote");
    assert_eq!(renderer.ns_per_tuple_ema(), Some(seeded));

    let mut retry = vec![Vec3::ZERO; frame_pixels()];
    spinel_pass(&mut renderer, &mut retry).expect("the pass after a timeout renders");
    assert!(
        renderer.test_chunk_pixels[0] < first_chunk,
        "the chunk after a timeout was {} pixels, the one that timed out {first_chunk}",
        renderer.test_chunk_pixels[0]
    );
    let diff = compare_frames(&reference, &retry, SPP);
    assert_eq!(
        diff.differing_pixels, 0,
        "chunking changed the image: {diff:?}"
    );
}
