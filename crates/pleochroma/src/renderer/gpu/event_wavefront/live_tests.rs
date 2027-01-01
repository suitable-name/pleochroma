//! Native GPU tests of adaptive (live-tile) passes on the event wavefront renderer.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set. The
//! pass contract under test (`renderer::adaptive`): samples `sample_offset..sample_offset + spp`
//! are added to every pixel of the live tiles, into the summed accumulator and into half-buffer
//! B, which receives only the samples with an odd absolute index; other pixels are untouched.
//! GPU-vs-GPU comparisons use the golden tolerance (`compare_frames`), never bit-exactness.

use glam::Vec3;

use super::{
    BYTES_PER_RAY, EventWavefrontRenderer, EwError, LivePassRequest,
    chunk_fault_tests::{SIDE, SLOW_NS_PER_TUPLE, SPP, frame_pixels},
    compare::compare_frames,
    diagnostics::probe,
    next_chunk_pixels,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{adaptive::LiveTiles, frame_scene::FrameScene, gpu::frame::live_pixel_indices},
};

const FRAME: (u32, u32) = (40, 36);
const TILE: u32 = 16;
const SENTINEL: Vec3 = Vec3::new(7.25, -3.5, 1.0e-3);

fn renderer_or_skip(test: &str) -> Option<EventWavefrontRenderer> {
    crate::renderer::gpu::test_support::context_or_skip(test).map(EventWavefrontRenderer::new)
}

/// Four tiles of a 40 x 36 frame at tile 16, three of them clipped at the right or bottom edge.
fn partial_tiles() -> LiveTiles {
    LiveTiles::from_indices(FRAME.0, FRAME.1, TILE, vec![1, 5, 7, 8])
}

const fn frame_len() -> usize {
    (FRAME.0 * FRAME.1) as usize
}

/// One live pass into buffers pre-filled with `fill`.
fn live_pass(
    renderer: &mut EventWavefrontRenderer,
    live: &LiveTiles,
    range: (u32, u32),
    fill: Vec3,
) -> Result<(Vec<Vec3>, Vec<Vec3>), EwError> {
    let mut sum = vec![fill; frame_len()];
    let mut half_b = vec![fill; frame_len()];
    live_pass_into(renderer, live, range, (&mut sum, &mut half_b))?;
    Ok((sum, half_b))
}

/// One live pass into the caller's `sum` and `half_b`.
fn live_pass_into(
    renderer: &mut EventWavefrontRenderer,
    live: &LiveTiles,
    (sample_offset, spp): (u32, u32),
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
) -> Result<(), EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    pollster::block_on(renderer.accumulate_live_with_tools(
        LivePassRequest {
            scene: &scene,
            tools: &[],
            live,
            sample_offset,
            spp,
        },
        sum,
        half_b,
    ))
}

/// `LiveTiles::all` over a range equals the ordinary accumulation over the same range.
#[test]
fn ew_all_tiles_equal_the_ordinary_accumulation() {
    let Some(mut renderer) = renderer_or_skip("ew_all_tiles_equal_the_ordinary_accumulation")
    else {
        return;
    };
    let (offset, spp) = (3, 4);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let (live_sum, _) =
        live_pass(&mut renderer, &live, (offset, spp), Vec3::ZERO).expect("live pass");

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut ordinary = vec![Vec3::ZERO; frame_len()];
    pollster::block_on(renderer.accumulate(&scene, offset, spp, &mut ordinary))
        .expect("ordinary pass");
    let diff = compare_frames(&live_sum, &ordinary, spp);
    println!("event wavefront, all tiles vs ordinary: {diff:?}");
    assert!(
        diff.tol_passed(ordinary.len()),
        "the live pass differs from the ordinary accumulation: {diff:?}"
    );
}

/// Pixels outside the live tiles keep their values bit for bit in both buffers.
#[test]
fn ew_pixels_outside_the_live_tiles_are_untouched() {
    let Some(mut renderer) = renderer_or_skip("ew_pixels_outside_the_live_tiles_are_untouched")
    else {
        return;
    };
    let live = partial_tiles();
    let (sum, half_b) = live_pass(&mut renderer, &live, (0, 2), SENTINEL).expect("live pass");
    let inside: std::collections::BTreeSet<u32> = live_pixel_indices(&live).into_iter().collect();
    let same = |p: Vec3| p.to_array().map(f32::to_bits) == SENTINEL.to_array().map(f32::to_bits);
    for (pixel, (a, b)) in sum.iter().zip(&half_b).enumerate() {
        let live_pixel = inside.contains(&u32::try_from(pixel).expect("a test frame is small"));
        if !live_pixel {
            assert!(same(*a), "sum pixel {pixel} was touched");
            assert!(same(*b), "half B pixel {pixel} was touched");
        }
    }
    assert!(
        inside.iter().any(|&p| !same(sum[p as usize])),
        "no live pixel received a sample"
    );
}

/// A single sample lands in half-buffer B exactly when its absolute index is odd, including for
/// a pass that starts at an odd `sample_offset`.
#[test]
fn ew_half_buffer_b_holds_exactly_the_odd_absolute_samples() {
    let Some(mut renderer) =
        renderer_or_skip("ew_half_buffer_b_holds_exactly_the_odd_absolute_samples")
    else {
        return;
    };
    let live = partial_tiles();
    let (even_sum, even_half) =
        live_pass(&mut renderer, &live, (2, 1), Vec3::ZERO).expect("even sample");
    assert!(
        even_sum.iter().any(|p| p.length_squared() > 0.0),
        "the probe must see light"
    );
    assert!(
        even_half.iter().all(|p| *p == Vec3::ZERO),
        "an even sample leaked into half-buffer B"
    );
    for offset in [1, 3] {
        let (odd_sum, odd_half) =
            live_pass(&mut renderer, &live, (offset, 1), Vec3::ZERO).expect("odd sample");
        let bits = |pixels: &[Vec3]| -> Vec<[u32; 3]> {
            pixels
                .iter()
                .map(|p| p.to_array().map(f32::to_bits))
                .collect()
        };
        assert_eq!(bits(&odd_half), bits(&odd_sum), "offset {offset}");
    }
}

/// Two identical live passes agree within the GPU-vs-GPU tolerance.
#[test]
fn ew_two_identical_live_passes_agree() {
    let Some(mut renderer) = renderer_or_skip("ew_two_identical_live_passes_agree") else {
        return;
    };
    let live = partial_tiles();
    let first = live_pass(&mut renderer, &live, (6, 8), Vec3::ZERO).expect("first pass");
    let second = live_pass(&mut renderer, &live, (6, 8), Vec3::ZERO).expect("second pass");
    for (label, a, b) in [
        ("sum", &first.0, &second.0),
        ("half B", &first.1, &second.1),
    ] {
        let diff = compare_frames(a, b, 8);
        assert!(
            diff.tol_passed(a.len()),
            "{label} differs between runs: {diff:?}"
        );
    }
}

/// The diagnostic renderer runs its raw-sample validation on a live pass too (counted by
/// the test probe; the ordinary renderer runs none), both build the kernels first, and the
/// validation does not change the pass.
#[test]
fn ew_diagnostic_renderer_validates_a_live_pass_without_changing_it() {
    let test = "ew_diagnostic_renderer_validates_a_live_pass_without_changing_it";
    let Some(mut plain) = renderer_or_skip(test) else {
        return;
    };
    let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(test) else {
        return;
    };
    let mut diagnostic = EventWavefrontRenderer::new_diagnostic(ctx);
    let live = partial_tiles();
    probe::reset();
    let want = live_pass(&mut plain, &live, (0, 2), Vec3::ZERO).expect("plain live pass");
    assert_eq!(probe::validations(), 0, "the ordinary renderer validated");
    assert!(
        probe::compilations() > 0,
        "the live pass skipped the kernel build step"
    );
    probe::reset();
    let got = live_pass(&mut diagnostic, &live, (0, 2), Vec3::ZERO).expect("validated live pass");
    assert!(
        probe::validations() > 0,
        "the diagnostic live pass did not validate its raw samples"
    );
    assert!(
        probe::compilations() > 0,
        "the live pass skipped the kernel build step"
    );
    for (label, a, b) in [("sum", &want.0, &got.0), ("half B", &want.1, &got.1)] {
        let diff = compare_frames(a, b, 2);
        assert_eq!(
            diff.differing_pixels, 0,
            "validation changed the {label}: {diff:?}"
        );
    }
}

/// The first live chunk of a session carries warm-up cost and does not seed the timing
/// estimate; the next one does.
#[test]
fn ew_the_first_live_chunk_does_not_seed_the_timing_estimate() {
    let Some(mut renderer) =
        renderer_or_skip("ew_the_first_live_chunk_does_not_seed_the_timing_estimate")
    else {
        return;
    };
    let live = partial_tiles();
    live_pass(&mut renderer, &live, (0, 1), Vec3::ZERO).expect("first live pass");
    assert_eq!(renderer.ns_per_tuple_ema(), None);
    live_pass(&mut renderer, &live, (1, 1), Vec3::ZERO).expect("second live pass");
    assert!(renderer.ns_per_tuple_ema().is_some_and(|ns| ns > 0.0));
}

/// One live pass over every tile of the fault-test frame into `sum` and `half_b`.
fn fault_frame_pass(
    renderer: &mut EventWavefrontRenderer,
    sum: &mut [Vec3],
    half_b: &mut [Vec3],
) -> Result<(), EwError> {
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
    let live = LiveTiles::all(SIDE, SIDE, TILE);
    pollster::block_on(renderer.accumulate_live_with_tools(
        LivePassRequest {
            scene: &scene,
            tools: &[],
            live: &live,
            sample_offset: 0,
            spp: SPP,
        },
        sum,
        half_b,
    ))
}

/// A chunk of a live pass that times out seeds the timing estimate through the production
/// failure hook, the failed call leaves both caller buffers as they were, and the next call's first
/// chunk is smaller than the one that timed out and renders the same frame. Deleting the
/// `note_chunk_failure` call of the live chunk loop leaves the estimate `None`.
#[test]
fn ew_a_timed_out_live_chunk_seeds_the_estimate_and_the_next_chunk_is_smaller() {
    let name = "ew_a_timed_out_live_chunk_seeds_the_estimate_and_the_next_chunk_is_smaller";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let n = frame_pixels();
    let (mut ref_sum, mut ref_half) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    fault_frame_pass(&mut renderer, &mut ref_sum, &mut ref_half).expect("the first live pass");
    assert_eq!(
        renderer.test_chunk_pixels.len(),
        1,
        "the test frame must be one chunk"
    );
    let first_chunk = renderer.test_chunk_pixels[0];
    assert_eq!(renderer.ns_per_tuple_ema(), None);

    let rays = first_chunk * SPP as usize;
    let reported_ns = SLOW_NS_PER_TUPLE * rays as f64;
    let seeded = reported_ns / rays as f64;
    assert!(
        next_chunk_pixels(Some(seeded), first_chunk, SPP, first_chunk) < first_chunk,
        "the sizing function must shrink the chunk for this estimate"
    );

    renderer.test_timeout_at_chunk = Some((0, reported_ns));
    let (mut sum, mut half_b) = (vec![SENTINEL; n], vec![SENTINEL; n]);
    let failed = fault_frame_pass(&mut renderer, &mut sum, &mut half_b);
    assert!(matches!(failed, Err(EwError::ChunkTimeout)), "{failed:?}");
    assert!(
        sum.iter().chain(&half_b).all(|p| *p == SENTINEL),
        "a failed live pass wrote"
    );
    assert_eq!(renderer.ns_per_tuple_ema(), Some(seeded));

    let (mut retry_sum, mut retry_half) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    fault_frame_pass(&mut renderer, &mut retry_sum, &mut retry_half)
        .expect("the live pass after a timeout renders");
    assert!(
        renderer.test_chunk_pixels[0] < first_chunk,
        "the chunk after a timeout was {} pixels, the one that timed out {first_chunk}",
        renderer.test_chunk_pixels[0]
    );
    for (label, a, b) in [
        ("sum", &ref_sum, &retry_sum),
        ("half B", &ref_half, &retry_half),
    ] {
        let diff = compare_frames(a, b, SPP);
        assert_eq!(
            diff.differing_pixels, 0,
            "chunking changed the {label}: {diff:?}"
        );
    }
}

/// The sums and half-B sums of `a` and `b` agree pixel for pixel (golden comparison, no pixel
/// differs).
fn assert_same_passes(
    label: &str,
    a: &(Vec<Vec3>, Vec<Vec3>),
    b: &(Vec<Vec3>, Vec<Vec3>),
    spp: u32,
) {
    for (part, x, y) in [("sum", &a.0, &b.0), ("half B", &a.1, &b.1)] {
        let diff = compare_frames(x, y, spp);
        assert_eq!(
            diff.differing_pixels, 0,
            "{label}: {part} differs: {diff:?}"
        );
    }
}

/// Live passes keep their pixel-list buffer and both live bind
/// groups. The buffer only grows: a pass over fewer tiles writes into the front of the same
/// buffer and never reads its stale tail, a pass whose list exceeds the capacity replaces it
/// once, and going back to the small list keeps the larger buffer. A new buffer on every pass
/// would rebuild the bind groups each time (4 builds after step 3).
#[test]
fn ew_live_passes_keep_their_pixel_list_buffer_and_bind_groups() {
    let name = "ew_live_passes_keep_their_pixel_list_buffer_and_bind_groups";
    let (Some(mut renderer), Some(mut fresh_small), Some(mut fresh_all)) = (
        renderer_or_skip(name),
        renderer_or_skip(name),
        renderer_or_skip(name),
    ) else {
        return;
    };
    assert_eq!(renderer.live_bind_builds(), 0);
    let spp = 2;
    let tiles = partial_tiles();
    live_pass(&mut renderer, &tiles, (0, spp), Vec3::ZERO).expect("the first live pass");
    assert_eq!(renderer.live_bind_builds(), 1);
    let (buffer, capacity) = renderer.live_list().expect("a live pass holds its list");

    for offset in [2, 4, 6] {
        live_pass(&mut renderer, &tiles, (offset, spp), Vec3::ZERO).expect("a live pass");
        assert_eq!(renderer.live_bind_builds(), 1, "offset {offset}");
        let (held, _) = renderer.live_list().expect("the list stays");
        assert!(held == buffer, "offset {offset}: a new list buffer");
    }

    let subset = LiveTiles::from_indices(FRAME.0, FRAME.1, TILE, vec![1]);
    let got = live_pass(&mut renderer, &subset, (8, spp), SENTINEL).expect("a subset pass");
    assert_eq!(renderer.live_bind_builds(), 1);
    assert!(renderer.live_list().is_some_and(|(held, _)| held == buffer));
    let want = live_pass(&mut fresh_small, &subset, (8, spp), SENTINEL).expect("fresh subset");
    assert_same_passes("subset on a used buffer", &got, &want, spp);
    let inside: std::collections::BTreeSet<u32> = live_pixel_indices(&subset).into_iter().collect();
    for (pixel, value) in got.0.iter().enumerate() {
        let pixel_id = u32::try_from(pixel).expect("a test frame is small");
        assert!(
            inside.contains(&pixel_id) || *value == SENTINEL,
            "pixel {pixel} outside the subset was touched"
        );
    }

    let all = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    assert!(
        live_pixel_indices(&all).len() > capacity,
        "the full list must exceed the capacity {capacity}"
    );
    let got = live_pass(&mut renderer, &all, (10, spp), Vec3::ZERO).expect("the full pass");
    assert_eq!(renderer.live_bind_builds(), 2);
    let (grown, grown_capacity) = renderer.live_list().expect("the list stays");
    assert!(grown != buffer, "the list buffer was not replaced");
    assert!(grown_capacity >= live_pixel_indices(&all).len());
    let want = live_pass(&mut fresh_all, &all, (10, spp), Vec3::ZERO).expect("fresh full pass");
    assert_same_passes("the full pass after growing", &got, &want, spp);

    live_pass(&mut renderer, &tiles, (12, spp), Vec3::ZERO).expect("the small list again");
    assert_eq!(renderer.live_bind_builds(), 2);
    assert!(renderer.live_list().is_some_and(|(held, _)| held == grown));
}

/// A live pass whose second chunk fails leaves both caller buffers bit for bit as they
/// were (nothing of the first chunk is committed); the pass after it adds exactly what a fresh
/// renderer's pass adds. A commit per chunk, or before the last chunk returned, fails the
/// first comparison.
#[test]
fn ew_a_failed_live_chunk_leaves_both_live_buffers_untouched() {
    let name = "ew_a_failed_live_chunk_leaves_both_live_buffers_untouched";
    let (Some(mut renderer), Some(mut fresh)) = (renderer_or_skip(name), renderer_or_skip(name))
    else {
        return;
    };
    // 64 rays per chunk: 32 pixels at spp 2, so the 480 live pixels need many chunks.
    renderer.set_chunk_budget_bytes(BYTES_PER_RAY * 64);
    fresh.set_chunk_budget_bytes(BYTES_PER_RAY * 64);
    let live = partial_tiles();
    let want = live_pass(&mut fresh, &live, (0, 2), Vec3::ZERO).expect("the fresh pass");
    assert!(
        fresh.test_chunk_pixels.len() >= 2,
        "the pass ran {} chunks",
        fresh.test_chunk_pixels.len()
    );

    let pattern: Vec<Vec3> = (0..frame_len()).map(|i| Vec3::splat(i as f32)).collect();
    let (mut sum, mut half_b) = (pattern.clone(), pattern.clone());
    renderer.test_timeout_at_chunk = Some((1, 1.0e6));
    let failed = live_pass_into(&mut renderer, &live, (0, 2), (&mut sum, &mut half_b));
    assert!(matches!(failed, Err(EwError::ChunkTimeout)), "{failed:?}");
    let bits = |pixels: &[Vec3]| -> Vec<[u32; 3]> {
        pixels
            .iter()
            .map(|p| p.to_array().map(f32::to_bits))
            .collect()
    };
    assert_eq!(bits(&sum), bits(&pattern), "the sum buffer was written");
    assert_eq!(bits(&half_b), bits(&pattern), "half buffer B was written");

    live_pass_into(&mut renderer, &live, (0, 2), (&mut sum, &mut half_b))
        .expect("the pass after the failure");
    for (label, got, added) in [("sum", &sum, &want.0), ("half B", &half_b, &want.1)] {
        let expected: Vec<Vec3> = pattern.iter().zip(added).map(|(p, a)| *p + *a).collect();
        let diff = compare_frames(got, &expected, 2);
        assert_eq!(
            diff.differing_pixels, 0,
            "{label} after the retry: {diff:?}"
        );
    }
}

/// A live pass of several chunks builds the scene key once, not once per chunk.
#[test]
fn ew_the_scene_key_is_built_once_per_live_call_not_per_chunk() {
    let name = "ew_the_scene_key_is_built_once_per_live_call_not_per_chunk";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_chunk_budget_bytes(BYTES_PER_RAY * 64);
    assert_eq!(renderer.scene_key_builds(), 0);
    live_pass(&mut renderer, &partial_tiles(), (0, 2), Vec3::ZERO).expect("the live pass");
    assert!(
        renderer.test_chunk_pixels.len() >= 2,
        "the pass ran {} chunks",
        renderer.test_chunk_pixels.len()
    );
    assert_eq!(
        renderer.scene_key_builds(),
        1,
        "the key was built per chunk"
    );
}

/// One live pass of one sample over `live` with a square frame of side `live.width()`.
fn square_pass(
    renderer: &mut EventWavefrontRenderer,
    live: &LiveTiles,
) -> Result<(Vec<Vec3>, Vec<Vec3>), EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: live.width(),
        height: live.height(),
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let pixels = (live.width() * live.height()) as usize;
    let (mut sum, mut half_b) = (vec![SENTINEL; pixels], vec![SENTINEL; pixels]);
    pollster::block_on(renderer.accumulate_live_with_tools(
        LivePassRequest {
            scene: &scene,
            tools: &[],
            live,
            sample_offset: 1,
            spp: 1,
        },
        &mut sum,
        &mut half_b,
    ))?;
    Ok((sum, half_b))
}

/// On a device that binds 12288 bytes (3072 list entries) a live pass over 2304
/// pixels keeps its list buffer inside the binding limit and renders what an unrestricted device
/// renders. Rounding the list against the buffer limit binds 16384 bytes, which the device
/// refuses.
#[test]
fn ew_the_live_list_stays_inside_a_small_binding_limit() {
    use crate::renderer::gpu::test_support::{context_or_skip, low_limit_context};

    let name = "ew_the_live_list_stays_inside_a_small_binding_limit";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let low = low_limit_context(&ctx, 12_288);
    let mut small = EventWavefrontRenderer::new(low);
    let mut normal = EventWavefrontRenderer::new(ctx);
    let live = LiveTiles::all(48, 48, TILE);
    assert_eq!(live_pixel_indices(&live).len(), 2304);

    let want = square_pass(&mut normal, &live).expect("the unrestricted pass");
    let got = square_pass(&mut small, &live).expect("the restricted pass");
    assert_same_passes("a 12288 byte binding", &got, &want, 1);
    assert!(
        got.0.iter().any(|p| *p != SENTINEL),
        "no pixel received a sample"
    );
    let (buffer, capacity) = small.live_list().expect("a live pass holds its list");
    assert!((2304..=3072).contains(&capacity), "{capacity} entries");
    assert!(
        (9216..=12_288).contains(&buffer.size()),
        "{} bytes",
        buffer.size()
    );
    assert_eq!(
        normal.live_list().map(|(_, capacity)| capacity),
        Some(4096),
        "control: without the limit the list is rounded up"
    );

    let subset = LiveTiles::from_indices(48, 48, TILE, vec![4]);
    square_pass(&mut small, &subset).expect("a smaller list");
    assert!(small.live_list().is_some_and(|(held, _)| held == buffer));

    let error = small
        .ensure_live_buffers(&[0; 3073], 1)
        .expect_err("one entry more than a binding holds");
    assert!(
        matches!(error, EwError::LivePassUnavailable(_)),
        "{error:?}"
    );
    let error =
        square_pass(&mut small, &LiveTiles::all(56, 56, TILE)).expect_err("3136 pixels do not fit");
    assert!(
        matches!(error, EwError::LivePassUnavailable(_)),
        "{error:?}"
    );
    assert!(small.live_list().is_some_and(|(held, _)| held == buffer));
    assert!(small.check_uncaptured_error().is_ok(), "no refused binding");

    // The last entry of a list that fills the binding exactly is written and accepted.
    small
        .ensure_live_buffers(&[7; 3072], 1)
        .expect("an exact fit");
    assert_eq!(small.live_list().map(|(held, _)| held.size()), Some(12_288));
    assert!(small.check_uncaptured_error().is_ok());
}

/// Buffers of the wrong size and tiles of another frame are refused before anything is traced.
#[test]
fn ew_live_pass_refuses_mismatched_sizes() {
    let Some(mut renderer) = renderer_or_skip("ew_live_pass_refuses_mismatched_sizes") else {
        return;
    };
    let other_frame = LiveTiles::all(FRAME.0 + 8, FRAME.1, TILE);
    let error = live_pass(&mut renderer, &other_frame, (0, 1), Vec3::ZERO)
        .expect_err("tiles of another frame size");
    assert!(
        matches!(error, EwError::InvalidBufferSize { .. }),
        "{error:?}"
    );
}
