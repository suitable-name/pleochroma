//! Native GPU tests of what happens between a chunk's preflight and the completion of its
//! readback map: the deadline that map obeys and the classification of a failure recorded there.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use std::{
    pin::pin,
    sync::mpsc,
    task::{Context, Waker},
};

use glam::Vec3;

use super::{EventWavefrontRenderer, EwError, LivePassRequest, compare::compare_frames, readback};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{adaptive::LiveTiles, frame_scene::FrameScene, gpu::test_support::context_or_skip},
};

/// Side of the square test frame: one chunk, one map.
const SIDE: u32 = 4;
const PIXELS: usize = (SIDE * SIDE) as usize;
const SENTINEL: Vec3 = Vec3::new(1.0, 2.0, 3.0);

/// One ordinary pass into `sum`, or one live pass over every tile into `sum` and `half_b`.
async fn pass(
    renderer: &mut EventWavefrontRenderer,
    live: bool,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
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
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    if live {
        let tiles = LiveTiles::all(SIDE, SIDE, SIDE);
        renderer
            .accumulate_live_with_tools(
                LivePassRequest {
                    scene: &scene,
                    tools: &[],
                    live: &tiles,
                    sample_offset: 1,
                    spp: 1,
                },
                sum,
                half_b,
            )
            .await
    } else {
        renderer.accumulate(&scene, 1, 1, sum).await
    }
}

/// The waits the maps of `renderer` applied since the last call.
fn take_waits(renderer: &EventWavefrontRenderer) -> Vec<f64> {
    std::mem::take(
        &mut *renderer
            .test_map_probe
            .waits_ms
            .lock()
            .expect("the probe is not poisoned"),
    )
}

fn assert_wait(renderer: &EventWavefrontRenderer, expected_ms: f64, what: &str) {
    let waits = take_waits(renderer);
    assert!(
        waits.len() == 1 && (waits[0] - expected_ms).abs() < 1e-6,
        "{what}: waits {waits:?}, expected one of {expected_ms} ms"
    );
}

/// Gives `renderer` a timing estimate for this kind of pass, so its next chunk of 16 rays has
/// the floor deadline (2 s, which the native wait raises to 4 s).
fn seed_estimate(renderer: &mut EventWavefrontRenderer, live: bool) {
    whole_pass(renderer, live);
    // A failure only raises an estimate, and a measured chunk on a busy device can exceed the
    // seeded value: drop the measurement, so the estimate is the seeded one.
    renderer.forget_timing_estimate();
    renderer.note_chunk_failure(&EwError::ChunkTimeout, 100.0 * PIXELS as f64, PIXELS);
    let _ = take_waits(renderer);
}

/// One whole pass of `renderer` on this thread.
fn whole_pass(renderer: &mut EventWavefrontRenderer, live: bool) {
    let (mut sum, mut half_b) = ([Vec3::ZERO; PIXELS], [Vec3::ZERO; PIXELS]);
    pollster::block_on(pass(renderer, live, (&mut sum, &mut half_b))).expect("a whole pass");
}

/// A pass of `renderer` that stops with its map registered while `between` runs.
fn paused_pass(renderer: &mut EventWavefrontRenderer, live: bool, between: impl FnOnce()) {
    let (mut sum, mut half_b) = ([Vec3::ZERO; PIXELS], [Vec3::ZERO; PIXELS]);
    readback::pause_next_map_for_test();
    let mut pending = pin!(pass(renderer, live, (&mut sum, &mut half_b)));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    assert!(readback::map_was_registered_for_test());
    between();
    pollster::block_on(pending).expect("the paused pass completes");
}

/// Pauses the map of `paused`, runs the whole pass of `other` and resumes, on one thread or
/// with each renderer on its own.
fn interleave(
    paused: &mut EventWavefrontRenderer,
    other: &mut EventWavefrontRenderer,
    live: bool,
    threads: bool,
) {
    if !threads {
        paused_pass(paused, live, || whole_pass(other, live));
        return;
    }
    let (registered_tx, registered_rx) = mpsc::channel::<()>();
    let (finished_tx, finished_rx) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            paused_pass(paused, live, || {
                registered_tx.send(()).expect("the other thread listens");
                finished_rx.recv().expect("the other pass finished");
            });
        });
        scope.spawn(move || {
            registered_rx.recv().expect("the map is registered");
            whole_pass(other, live);
            finished_tx.send(()).expect("the paused thread listens");
        });
    });
}

/// A chunk's map obeys the deadline of its own submission, also when another
/// renderer submits a chunk before that map is waited for: in both orders, on one thread and on
/// two, for ordinary and live passes. A process-wide or per-thread deadline gives the paused
/// renderer the other one's wait.
#[test]
fn ew_each_chunk_waits_for_its_own_deadline() {
    let name = "ew_each_chunk_waits_for_its_own_deadline";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut measured = EventWavefrontRenderer::new(ctx);
    for live in [false, true] {
        for threads in [false, true] {
            for first_is_paused in [true, false] {
                // A renderer without a timing estimate: its chunk's deadline is 10 s.
                let Some(ctx) = context_or_skip(name) else {
                    return;
                };
                let mut first = EventWavefrontRenderer::new(ctx);
                seed_estimate(&mut measured, live);
                if first_is_paused {
                    interleave(&mut first, &mut measured, live, threads);
                } else {
                    interleave(&mut measured, &mut first, live, threads);
                }
                let what = format!("live {live}, threads {threads}, first {first_is_paused}");
                assert_wait(&first, 10_000.0, &what);
                assert_wait(&measured, 4000.0, &what);
            }
        }
    }
}

/// A failure the device records between a chunk's preflight and the completion of its
/// map decides the pass's error, for ordinary and live passes: a validation error and an
/// out-of-memory are a decline with their own text, leave the caller's buffers and the context
/// clean and let the same renderer render the frame; a loss stays a loss.
#[test]
fn ew_a_fault_between_preflight_and_map_completion_is_classified() {
    let name = "ew_a_fault_between_preflight_and_map_completion_is_classified";
    let cases = [
        (
            "request rejected: refused bind group",
            Some("refused bind group"),
        ),
        (
            "request rejected: [out of memory] chunk",
            Some("[out of memory] chunk"),
        ),
        ("device lost (Unknown): test", None),
    ];
    for live in [false, true] {
        for (record, decline) in cases {
            let Some(ctx) = context_or_skip(name) else {
                return;
            };
            let mut renderer = EventWavefrontRenderer::new(ctx);
            let (mut want, mut want_half) = ([SENTINEL; PIXELS], [SENTINEL; PIXELS]);
            pollster::block_on(pass(&mut renderer, live, (&mut want, &mut want_half)))
                .expect("the reference pass");
            assert!(want.iter().any(|p| *p != SENTINEL), "the pass adds light");

            let device = renderer.context().clone();
            *renderer
                .test_map_probe
                .fault
                .lock()
                .expect("the probe is not poisoned") = Some(Box::new(move || {
                device.record_test_failure(record.to_owned());
            }));
            let (mut sum, mut half_b) = ([SENTINEL; PIXELS], [SENTINEL; PIXELS]);
            let failed = pollster::block_on(pass(&mut renderer, live, (&mut sum, &mut half_b)));
            assert_eq!(sum, [SENTINEL; PIXELS], "live {live}: a failed pass wrote");
            assert_eq!(
                half_b, [SENTINEL; PIXELS],
                "live {live}: a failed pass wrote"
            );

            if let Some(reason) = decline {
                assert!(
                    matches!(failed, Err(EwError::Declined(ref text)) if text == reason),
                    "live {live}: {failed:?}"
                );
                assert_eq!(renderer.context().failure(), None);
                pollster::block_on(pass(&mut renderer, live, (&mut sum, &mut half_b)))
                    .expect("the same context renders after a decline");
                for (got, expected) in [(&sum, &want), (&half_b, &want_half)] {
                    let diff = compare_frames(got, expected, 1);
                    assert_eq!(diff.differing_pixels, 0, "live {live}: {diff:?}");
                }
            } else {
                assert!(
                    matches!(failed, Err(EwError::DeviceLost(ref text)) if text.starts_with(record)),
                    "live {live}: {failed:?}"
                );
                let again = pollster::block_on(pass(&mut renderer, live, (&mut sum, &mut half_b)));
                assert!(
                    matches!(again, Err(EwError::DeviceLost(_))),
                    "live {live}: a loss was forgotten: {again:?}"
                );
            }
        }
    }
}
