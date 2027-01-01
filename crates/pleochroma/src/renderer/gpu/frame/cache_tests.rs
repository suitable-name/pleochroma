//! Tests of the frame renderer's caches and chunk timing: the HDR upload kept across two scenes
//! that take turns, the drain-to-drain chunk timing and the zero-filled buffer allocation.
//!
//! Each test needs an adapter: it skips with a note without one, or fails under
//! `PLEOCHROMA_REQUIRE_GPU=1`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use glam::Vec3;

use super::{FLOATS_PER_TUPLE, GpuFrameScene, live_hardware_tests::run_pass, readback::DrainClock};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset},
    },
    renderer::{
        env_map::EnvironmentMap,
        gpu::{
            compute,
            merge_tests::{context_or_skip, renderer_or_skip},
        },
    },
};

/// Two scenes lit by different HDR maps that take turns (A, B, A) upload each panorama once:
/// the third frame binds the very upload the first one did, and the second one's differs.
///
/// The device's shared cache (`HdrEnvCache`) keeps the `SLOT_CAPACITY` most recently used uploads,
/// so the third frame finds map A there. The test observes that cache through the upload the
/// renderer's scene buffers bind after each frame.
#[test]
fn two_scenes_with_different_hdr_maps_taking_turns_upload_each_map_once() {
    let name = "two_scenes_with_different_hdr_maps_taking_turns_upload_each_map_once";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let map_b = EnvironmentMap::uniform(32, 16, [1.5, 1.5, 1.5]);
    let mut accum = vec![Vec3::ZERO; 64];
    let mut upload_of = |map: &EnvironmentMap| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 2,
            environment: EnvironmentSource::hdr(map),
        };
        renderer
            .accumulate(&scene, 0, 1, &mut accum)
            .expect("the HDR frame renders");
        Arc::clone(
            &renderer
                .scene_buffers
                .as_ref()
                .expect("the turn keeps its scene buffers")
                .hdr_env,
        )
    };
    let first_a = upload_of(&map_a);
    let b = upload_of(&map_b);
    let second_a = upload_of(&map_a);
    assert!(!Arc::ptr_eq(&first_a, &b), "two maps shared one upload");
    assert!(
        Arc::ptr_eq(&first_a, &second_a),
        "the swap back to map A uploaded it again"
    );
}

/// Three scenes lit by different HDR maps that take turns (A, B, C, A, B, C) upload each
/// panorama once: the second round binds the very uploads the first one did.
#[test]
fn three_scenes_with_different_hdr_maps_taking_turns_upload_each_map_once() {
    let name = "three_scenes_with_different_hdr_maps_taking_turns_upload_each_map_once";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let maps = [0.5_f32, 1.0, 1.5].map(|v| EnvironmentMap::uniform(32, 16, [v, v, v]));
    let mut accum = vec![Vec3::ZERO; 64];
    let mut first_round = Vec::new();
    for round in 0..2 {
        for (index, map) in maps.iter().enumerate() {
            let scene = GpuFrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 2,
                environment: EnvironmentSource::hdr(map),
            };
            renderer
                .accumulate(&scene, 0, 1, &mut accum)
                .expect("the HDR frame renders");
            let upload = Arc::clone(
                &renderer
                    .scene_buffers
                    .as_ref()
                    .expect("the turn keeps its scene buffers")
                    .hdr_env,
            );
            if round == 0 {
                first_round.push(upload);
            } else {
                assert!(
                    Arc::ptr_eq(&first_round[index], &upload),
                    "map {index} was uploaded again on the second round"
                );
            }
        }
    }
    assert!(!Arc::ptr_eq(&first_round[0], &first_round[1]));
    assert!(!Arc::ptr_eq(&first_round[1], &first_round[2]));
}

/// A drained frame chunk sets the renderer's last read-back instant (the begin of the next
/// queued chunk's timing, see `readback::DrainClock`) and feeds the estimate, over a frame of
/// several pipelined chunks.
#[test]
fn a_drained_chunk_sets_the_last_drain_instant_and_feeds_the_estimate() {
    let name = "a_drained_chunk_sets_the_last_drain_instant_and_feeds_the_estimate";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = GpuFrameScene {
        camera: &camera,
        width: 32,
        height: 32,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    assert!(renderer.drain_clock.last_read_done().is_none());
    assert!(renderer.ns_per_tuple_ema.is_none());
    renderer.set_chunk_budget_bytes(700 * FLOATS_PER_TUPLE * size_of::<f32>());
    let before_chunks = renderer.chunks_dispatched();
    let began = Instant::now();
    let mut accum = vec![Vec3::ZERO; 32 * 32];
    renderer
        .accumulate(&scene, 0, 2, &mut accum)
        .expect("the frame renders");
    assert!(
        renderer.chunks_dispatched() - before_chunks >= 2,
        "the frame must be pipelined chunks"
    );
    let drained = renderer
        .drain_clock
        .last_read_done()
        .expect("a drained chunk records its read-back instant");
    assert!(drained >= began && drained <= Instant::now());
    assert!(renderer.measured_chunk_tuples.is_some());
    assert!(renderer.ns_per_tuple_ema.is_some_and(|ns| ns >= 0.0));
}

/// `compute::zeroed_buffer` is sized `count * size_of::<T>()` rounded up to the copy
/// alignment, and reads back as zeros (no host vector of zeros is uploaded any more).
#[test]
fn a_zeroed_buffer_has_the_aligned_size_and_reads_back_zeros() {
    let name = "a_zeroed_buffer_has_the_aligned_size_and_reads_back_zeros";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
    // Three 3-byte elements are 9 bytes, rounded up to 12.
    let odd = compute::zeroed_buffer::<[u8; 3]>(&ctx.device, "zeroed odd", 3, usage);
    assert_eq!(odd.size(), 12);
    let floats = compute::zeroed_buffer::<f32>(&ctx.device, "zeroed floats", 1000, usage);
    assert_eq!(floats.size(), 4000);
    let read = ctx
        .checked_readback::<f32>(&floats, 1000, name)
        .expect("the cached floats read back");
    assert_eq!(read.len(), 1000);
    assert!(read.iter().all(|value| value.to_bits() == 0));
}

/// The drain clock books a chunk from the previous chunk's read-back, or from its own
/// submission when that is later, and remembers each read-back.
#[test]
fn the_drain_clock_books_a_chunk_from_the_previous_read_back() {
    let t0 = Instant::now();
    let after = |ms: u64| t0 + Duration::from_millis(ms);
    let mut clock = DrainClock::default();
    // The first chunk has no previous read-back: it is booked from its submission.
    assert_eq!(clock.busy_ns(t0, after(100)), 100e6);
    // The second chunk was queued at 50 ms behind the first, which was read at 100 ms.
    assert_eq!(clock.busy_ns(after(50), after(180)), 80e6);
    // The third chunk was submitted after the last read-back.
    assert_eq!(clock.busy_ns(after(200), after(230)), 30e6);
    assert_eq!(clock.last_read_done(), Some(after(230)));
}

/// Two live passes of the same tile set on one renderer read their chunks back through
/// one staging buffer; no chunk makes a new one.
#[test]
fn two_live_chunks_keep_one_staging_buffer() {
    let name = "two_live_chunks_keep_one_staging_buffer";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    // 64 tuples a chunk: the live set takes dozens of chunks per pass.
    renderer.set_chunk_budget_bytes(12 * 64);
    run_pass(&mut renderer, usize::MAX, (0, 4)).expect("the first live pass renders");
    let first = renderer
        .live
        .staging_buffer()
        .expect("a live chunk is read back through a staging buffer");
    run_pass(&mut renderer, usize::MAX, (4, 4)).expect("the second live pass renders");
    let second = renderer
        .live
        .staging_buffer()
        .expect("the staging buffer is kept");
    assert!(
        first == second,
        "a live chunk made a new staging buffer instead of reusing the kept one"
    );
}

/// A renderer in the state a scene change leaves: an estimate of 1000 ns per tuple taken over
/// from another picture of the same cost class, not yet measured by its owner.
fn inherited_renderer(name: &str) -> Option<super::GpuFrameRenderer> {
    let mut renderer = renderer_or_skip(name)?;
    renderer.last_scene_key = Some(5);
    renderer.timing_owner = Some(1);
    renderer.ns_per_tuple_ema = Some(1000.0);
    renderer.measured_chunk_tuples = Some(500_000);
    renderer.timing_inherited = true;
    Some(renderer)
}

/// A live chunk books its measurement like a frame chunk: an estimate inherited
/// from another picture is replaced by the owner's first measurement (not blended with the seed),
/// the estimate is then no longer inherited, and the next measurement blends. A frame chunk
/// booked with the same value gives the same estimate bit for bit.
#[test]
fn a_live_chunk_replaces_an_inherited_timing_seed_like_a_megakernel_chunk() {
    let name = "a_live_chunk_replaces_an_inherited_timing_seed_like_a_megakernel_chunk";
    let Some(mut live) = inherited_renderer(name) else {
        return;
    };
    let Some(mut frame) = inherited_renderer(name) else {
        return;
    };
    let tuples = 1_000_000_000_usize;
    // A chunk that began 10 s ago measures a little over 10 ns per tuple.
    let began = Instant::now()
        .checked_sub(Duration::from_secs(10))
        .expect("the clock reaches back 10 s");
    live.record_live_chunk_timing(began, tuples);
    let first = live.ns_per_tuple_ema.expect("the chunk was measured");
    assert!(
        (10.0..10.5).contains(&first),
        "the inherited seed was blended in: {first}"
    );
    assert!(
        !live.timing_inherited,
        "the first own chunk ends the inheritance"
    );
    assert_eq!(live.measured_chunk_tuples, Some(tuples));

    frame.record_chunk_timing(frame.last_scene_key, frame.timing_owner, tuples, first);
    assert_eq!(
        frame.ns_per_tuple_ema.map(f64::to_bits),
        Some(first.to_bits())
    );
    assert_eq!(frame.timing_inherited, live.timing_inherited);
    assert_eq!(frame.measured_chunk_tuples, live.measured_chunk_tuples);

    // 20 ns per tuple now blends with the estimate instead of replacing it.
    let began = Instant::now()
        .checked_sub(Duration::from_secs(20))
        .expect("the clock reaches back 20 s");
    live.record_live_chunk_timing(began, tuples);
    let second = live.ns_per_tuple_ema.expect("the estimate stays");
    assert!(
        second > first && second < 20.0,
        "an ordinary measurement blends: {first} then {second}"
    );
}

/// The text of the item that starts at `marker` in `source`, up to the first following line that
/// starts with `}`.
fn item_text<'a>(source: &'a str, marker: &str) -> &'a str {
    let start = source.find(marker).expect("the item exists");
    let rest = &source[start..];
    let end = rest
        .find("\n}")
        .expect("the item ends with a closing brace");
    &rest[..end]
}

/// `zeroed_buffer` allocates its zero-filled buffer on the device and builds no
/// host vector of zeros, which the read-back test cannot tell from an upload of one.
#[test]
fn zeroed_buffer_allocates_on_the_device_without_a_host_vector() {
    let body = item_text(include_str!("../compute.rs"), "fn zeroed_buffer");
    assert!(body.contains("device.create_buffer(&wgpu::BufferDescriptor"));
    assert!(body.contains("mapped_at_creation: false"));
    assert!(
        !body.contains("create_buffer_init") && !body.contains("vec!["),
        "zeroed_buffer uploads a host vector: {body}"
    );
}

/// The doc of `TARGET_CHUNK_MS` says the time of a chunk is booked from the previous
/// read-back to its own.
#[test]
fn the_chunk_target_doc_names_read_back_to_read_back() {
    let source = include_str!("mod.rs");
    let head = &source[..source
        .find("const TARGET_CHUNK_MS")
        .expect("the constant exists")];
    let mut doc: Vec<&str> = head
        .lines()
        .rev()
        .take_while(|line| line.starts_with("///"))
        .map(|line| line.trim_start_matches('/').trim())
        .collect();
    doc.reverse();
    let doc = doc.join(" ");
    assert!(
        doc.contains(
            "The time of a chunk is booked from the previous read-back (or its own submission, \
             when later) to its own read-back."
        ),
        "the doc of TARGET_CHUNK_MS reads: {doc}"
    );
}
